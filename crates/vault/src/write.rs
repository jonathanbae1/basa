//! The coordinated write path and the
//! daily note (`spec/FORMAT.md` DAY-1 to DAY-8). New in Basa.
//!
//! `write` is `Vault::write`: eleven steps around one commit point, the rename of the page file
//! (or of its conflict copy). Before the rename every failure is `rejected` and no vault file has
//! changed; after it the outcome stands and later failures are `warnings` (`dir_sync`, `journal`,
//! `cleanup`, `history`). The lock is held from reading the current file until the
//! maintenance after the commit is done; the index is refreshed after it is released.
//!
//! Where this file deviates from or adds to the documents, it says so next to the code:
//! the base-missing conflict flag for a deleted page, the trash of a subpage folder and of conflict
//! copies, and the failure points that only tests use (`Fault`).

use crate::lock::{LockError, LockGuard};
use crate::ops as vault_ops;
use crate::paths;
use crate::read;
use crate::scan::is_temp_file_name;
use crate::session::{DailyNote, PageRef, Vault, VaultError};
use basa_core::daily::{self, Date};
use basa_core::envelope::{self, LIMITS, MAX_INPUT_BYTES, MAX_PAGE_BYTES, Page, SpanKind};
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::load::IndexResolver;
use basa_core::markdown::NoNamer;
use basa_core::merge::{MergeResult, Version, merge};
use basa_core::model::{PageKind, PageMeta};
use basa_core::ops::{
    ApplyContext, BaseStore, BlockOp, Change, ConflictInfo, OnConflict, Outcome, Region,
    RejectCode, Snapshot, WriteOutcome, WriteRequest, WriterClass, apply_change, check_result,
    daily_note_bytes, ensure_id, journal_bytes, revision_of,
};
use basa_core::page_file::is_valid_id;
use basa_core::vault_paths;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use unicode_normalization::UnicodeNormalization;

use crate::journal::{self, Change as JournalChange, Kind};

/// A `.basa-tmp-*` file older than this is stale.
const STALE_TEMP: Duration = Duration::from_hours(1);
const TRASH_DIR: &str = ".trash";
/// How often `today` retries after losing a creation race (DAY-8).
const TODAY_ATTEMPTS: usize = 8;

// ---------------------------------------------------------------------------------------------
// Failure points (tests only)
// ---------------------------------------------------------------------------------------------

/// A step after the commit point that a test makes fail, to see its warning. In a normal build
/// `fail_point` is `Ok(())`; only the unit tests set a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Fault {
    /// The directory fsync after the rename.
    DirSync,
    /// The journal `commit` line.
    JournalCommit,
    /// Pruning history.
    HistoryPrune,
}

#[cfg(test)]
thread_local! {
    static FAULTS: std::cell::RefCell<HashSet<Fault>> = std::cell::RefCell::new(HashSet::new());
}

#[cfg(test)]
pub(crate) fn fail_point(fault: Fault) -> io::Result<()> {
    if FAULTS.with(|f| f.borrow().contains(&fault)) {
        return Err(io::Error::other(format!("injected failure: {fault:?}")));
    }
    Ok(())
}

/// Runs `f` with `fault` failing, for the tests of the steps after a commit point.
#[cfg(test)]
pub(crate) fn with_fault<T>(fault: Fault, f: impl FnOnce() -> T) -> T {
    FAULTS.with(|faults| faults.borrow_mut().insert(fault));
    let out = f();
    FAULTS.with(|faults| faults.borrow_mut().remove(&fault));
    out
}

#[cfg(not(test))]
#[inline(always)]
pub(crate) fn fail_point(_fault: Fault) -> io::Result<()> {
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Entry points (the two delegations of session.rs)
// ---------------------------------------------------------------------------------------------

/// How a write treats its request, beside the eleven steps.
#[derive(Clone, Copy, Default)]
struct Mode {
    /// The page is under `.trash/`, which only sync writes.
    in_trash: bool,
    /// The bytes are the hub's file, adopted by sync: the identity step does not run, and an
    /// `id:` in them is not held against this vault's id for the page. The file wins (FORMAT DUP
    /// step 4), so the refresh after the write takes the hub's id.
    replica: bool,
}

/// `Vault::write`: the eleven steps of ARCHITECTURE "Write path".
pub(crate) fn write(vault: &mut Vault, request: WriteRequest) -> WriteOutcome {
    write_checked(vault, request, Mode::default())
}

impl Vault {
    /// `Vault::write` for a page file under `.trash/`, which sync alone writes:
    /// a `Change::Replace` that replaces the page or creates it, under the same lock, journal, base
    /// store, merge, `on_conflict` and `conflict_name` as any write. Nothing is moved, restored or
    /// renamed: it is the page file that is written, in the place where it already is. Any other
    /// change, and a path outside `.trash/`, is `invalid`.
    pub fn write_in_trash(&mut self, request: WriteRequest) -> WriteOutcome {
        write_checked(
            self,
            request,
            Mode {
                in_trash: true,
                replica: false,
            },
        )
    }

    /// A device's adopt of a page as the hub holds it, in the trash or
    /// out of it: `Vault::write` (or `write_in_trash` for a path under `.trash/`) that stores the
    /// hub's bytes as they are. No `id:` is added, and the hub's `id:` replaces an id this vault
    /// had only in its index; only the hub gives a page its id.
    pub fn sync_adopt_page(&mut self, request: WriteRequest) -> WriteOutcome {
        let in_trash = vault_paths::is_in_trash(&request.path);
        write_checked(
            self,
            request,
            Mode {
                in_trash,
                replica: true,
            },
        )
    }

    /// The hub writes its id into every page file that has none, so a device never
    /// adopts a page without one and never gives it an id of its own. Each is a write by `writer`
    /// of the file's own bytes, so the identity step adds the `id:` (ID-4) and the history and
    /// journal record it. A folder-only page has no file and is left alone (ID-5), and so is a
    /// conflict copy, an opaque file; a read-only page is refused by the write and stays
    /// without one. Returns the outcome of every page tried.
    pub fn write_lazy_ids(&mut self, writer: &str) -> Vec<WriteOutcome> {
        let pending: Vec<String> = self
            .index
            .state
            .pages
            .values()
            .filter(|meta| {
                !meta.id_stored
                    && vault_paths::is_page_file(&meta.path)
                    && !vault_paths::is_conflict_copy(&meta.path)
            })
            .map(|meta| meta.path.clone())
            .collect();
        let mut outcomes = Vec::with_capacity(pending.len());
        for path in pending {
            let Ok(bytes) = fs::read(self.root.join(&path)) else {
                continue; // gone since the index read it; the next refresh drops it
            };
            let in_trash = vault_paths::is_in_trash(&path);
            let request = WriteRequest {
                path,
                base: Some(revision_of(&bytes)),
                change: Change::Replace { bytes },
                writer: writer.to_owned(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::Reject,
                tag: None,
                conflict_name: None,
            };
            outcomes.push(write_checked(
                self,
                request,
                Mode {
                    in_trash,
                    replica: false,
                },
            ));
        }
        outcomes
    }
}

fn write_checked(vault: &mut Vault, request: WriteRequest, mode: Mode) -> WriteOutcome {
    let fresh_id = vault.next_page_id();
    let mut done = execute(vault, &request, &fresh_id, mode);
    if !done.moved.is_empty() {
        // A page without an `id:` in its file has its id in the path index by path: follow the
        // move, or the index would give the trashed page a new id.
        if !crate::trash::remap_path_index(vault, &done.moved) {
            done.outcome.warnings.push("index".to_owned());
        }
    }
    if !done.changed.is_empty() {
        // The journal `commit` line is already written, so the refresh finds the new bytes
        // explained by a coordinated record and does not mark them direct.
        vault.refresh(&done.changed, &[]);
    }
    done.outcome
}

/// What `execute` returns: the outcome and the vault paths that changed.
pub(crate) struct Done {
    pub(crate) outcome: WriteOutcome,
    pub(crate) changed: Vec<String>,
    /// The files and folders a trash moved, as `(from, to)` (empty for every other change).
    pub(crate) moved: Vec<(String, String)>,
}

impl From<WriteOutcome> for Done {
    fn from(outcome: WriteOutcome) -> Done {
        Done {
            outcome,
            changed: Vec::new(),
            moved: Vec::new(),
        }
    }
}

fn execute(vault: &Vault, req: &WriteRequest, fresh_id: &str, mode: Mode) -> Done {
    // Step 1, without the lock.
    let abs = match check_request(vault, req, mode.in_trash) {
        Ok(abs) => abs,
        Err(outcome) => return (*outcome).into(),
    };
    // Step 2: the lock, then the state directory.
    let guard = match LockGuard::acquire(&vault.root) {
        Ok(guard) => guard,
        Err(LockError::Timeout { .. }) => {
            return reject(
                req,
                None,
                RejectCode::LockTimeout,
                "lock_timeout",
                "the workspace lock stayed held by another writer for 10 seconds",
            )
            .into();
        }
        Err(error @ LockError::Io { .. }) => {
            return reject(req, None, RejectCode::Io, "lock", error.to_string()).into();
        }
        Err(error @ LockError::AlreadyHeld) => {
            return reject(req, None, RejectCode::Internal, "lock", error.to_string()).into();
        }
    };
    if !vault.state_dir.is_dir() {
        return reject(
            req,
            None,
            RejectCode::Io,
            "state_dir",
            format!(
                "the state directory {} no longer exists",
                vault.state_dir.display()
            ),
        )
        .into();
    }
    run_locked(vault, req, fresh_id, &guard, abs, mode.replica)
}

/// Steps 1 and 3 to 10 for a caller that already holds the vault lock and has checked that the
/// state directory exists (`Vault::rename_page` writes several pages under one lock). The
/// vault index is not refreshed: the caller does that.
pub(crate) fn execute_locked(
    vault: &Vault,
    req: &WriteRequest,
    fresh_id: &str,
    guard: &LockGuard,
) -> Done {
    match check_request(vault, req, false) {
        Ok(abs) => run_locked(vault, req, fresh_id, guard, abs, false),
        Err(outcome) => (*outcome).into(),
    }
}

fn run_locked(
    vault: &Vault,
    req: &WriteRequest,
    fresh_id: &str,
    guard: &LockGuard,
    abs: PathBuf,
    replica: bool,
) -> Done {
    let dir = req.path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut run = Run {
        vault,
        req,
        guard,
        abs,
        dir,
        fresh_id,
        replica,
        now_ms: journal::unix_ms(),
        warnings: Vec::new(),
        new_segment: false,
        changed: Vec::new(),
        moved: Vec::new(),
    };
    let outcome = run.run();
    // Step 10 for every outcome that read the file: maintenance under the lock.
    if outcome.outcome != Outcome::Rejected {
        run.maintain();
    }
    let mut outcome = outcome;
    if outcome.outcome != Outcome::Rejected {
        outcome.warnings = std::mem::take(&mut run.warnings);
    }
    Done {
        outcome,
        changed: run.changed,
        moved: run.moved,
    }
}

// ---------------------------------------------------------------------------------------------
// Outcomes
// ---------------------------------------------------------------------------------------------

fn base_outcome(req: &WriteRequest, outcome: Outcome) -> WriteOutcome {
    WriteOutcome {
        outcome,
        path: req.path.clone(),
        revision: None,
        base: req.base.clone(),
        against: None,
        against_class: None,
        noop: false,
        cleared: Vec::new(),
        conflict: None,
        code: None,
        message: None,
        results: Vec::new(),
        detail: None,
        warnings: Vec::new(),
    }
}

/// A rejection with `detail.reason`. `revision` is the current file's revision when the call
/// read it.
fn reject(
    req: &WriteRequest,
    revision: Option<&str>,
    code: RejectCode,
    reason: &str,
    message: impl Into<String>,
) -> WriteOutcome {
    reject_with(req, revision, code, json!({ "reason": reason }), message)
}

fn reject_with(
    req: &WriteRequest,
    revision: Option<&str>,
    code: RejectCode,
    detail: Value,
    message: impl Into<String>,
) -> WriteOutcome {
    let mut out = WriteOutcome::rejected(&req.path, code, message);
    out.base.clone_from(&req.base);
    out.revision = revision.map(str::to_owned);
    out.detail = Some(detail);
    out
}

/// `name` folded the way one filesystem entry compares on macOS: Unicode-normalized to NFC and
/// lowercased. Two names that fold alike are one file there, so collision checks compare folds.
pub(crate) fn fold_name(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    name.nfc().collect::<String>().to_lowercase()
}

/// `[A-Za-z0-9_-]{1,32}`.
pub(crate) fn is_writer_name(writer: &str) -> bool {
    (1..=32).contains(&writer.len())
        && writer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_revision(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn push_warning(warnings: &mut Vec<String>, code: &str) {
    if !warnings.iter().any(|w| w == code) {
        warnings.push(code.to_owned());
    }
}

// ---------------------------------------------------------------------------------------------
// Step 1
// ---------------------------------------------------------------------------------------------

/// The names of the conflict copies of page `path` that `resolves` may name: files in the page's
/// directory whose stem is `<page stem> (conflict ...)`.
pub(crate) fn copy_belongs_to(path: &str, name: &str) -> bool {
    if name.contains('/') || !vault_paths::is_conflict_copy(name) {
        return false;
    }
    let stem = vault_paths::strip_extension(vault_paths::basename(path));
    name.strip_suffix(".md")
        .and_then(|copy| copy.rsplit_once(" (conflict "))
        .is_some_and(|(original, _)| original == stem)
}

/// Path inside the vault, input limits and the shape of the request (step 1). Returns the
/// absolute path of the page file. A page under `.trash/` is refused unless `in_trash`, which
/// accepts only that, and only for a `Replace`.
fn check_request(
    vault: &Vault,
    req: &WriteRequest,
    in_trash: bool,
) -> Result<PathBuf, Box<WriteOutcome>> {
    let invalid = |reason: &str, message: String| {
        Err(Box::new(reject(
            req,
            None,
            RejectCode::Invalid,
            reason,
            message,
        )))
    };
    if !is_writer_name(&req.writer) {
        return invalid(
            "bad_writer",
            format!("writer {:?} is not [A-Za-z0-9_-]{{1,32}}", req.writer),
        );
    }
    if !vault_paths::is_page_file(&req.path)
        || vault_paths::is_hidden_path(&req.path)
        || vault_paths::is_in_trash(&req.path) != in_trash
    {
        return invalid(
            "bad_path",
            format!("{:?} is not the path of a page file", req.path),
        );
    }
    if in_trash && !matches!(req.change, Change::Replace { .. }) {
        return invalid(
            "bad_change",
            "a page under .trash/ is written whole; nothing else changes it here".into(),
        );
    }
    let abs = match paths::resolve_entry(&vault.root, &req.path) {
        Ok(abs) => abs,
        Err(error @ (paths::Error::Invalid { .. } | paths::Error::Outside { .. })) => {
            return invalid("bad_path", error.to_string());
        }
        Err(error) => {
            return Err(Box::new(reject(
                req,
                None,
                RejectCode::Io,
                "path",
                error.to_string(),
            )));
        }
    };
    if let Some(base) = &req.base
        && !is_revision(base)
    {
        return invalid("bad_revision", format!("{base:?} is not a revision"));
    }
    if let Some(name) = &req.conflict_name
        && !copy_belongs_to(&req.path, name)
    {
        return invalid(
            "bad_conflict_name",
            format!("{name:?} is not a conflict copy name for {}", req.path),
        );
    }
    let mut seen = HashSet::new();
    for name in &req.resolves {
        if !copy_belongs_to(&req.path, name) {
            return invalid(
                "bad_resolves",
                format!("{name:?} is not a conflict copy of {}", req.path),
            );
        }
        if !seen.insert(name) {
            return invalid("bad_resolves", format!("{name:?} is named twice"));
        }
    }
    let over = |reason: &str, limit: usize, actual: usize, argument: Option<String>| {
        let mut detail = json!({ "reason": reason, "limit_bytes": limit, "actual_bytes": actual });
        if let Some(argument) = argument {
            detail["argument"] = Value::String(argument);
        }
        Err(Box::new(reject_with(
            req,
            None,
            RejectCode::OverLimit,
            detail,
            format!("{actual} bytes is over the limit of {limit} bytes"),
        )))
    };
    match &req.change {
        Change::BlockOps { ops } => {
            if ops.is_empty() {
                return invalid(
                    "empty_ops",
                    "a block operation write needs at least one operation".into(),
                );
            }
            for (i, op) in ops.iter().enumerate() {
                let markdown = match op {
                    BlockOp::Replace { markdown, .. }
                    | BlockOp::InsertBefore { markdown, .. }
                    | BlockOp::InsertAfter { markdown, .. }
                    | BlockOp::Append { markdown, .. } => Some(markdown),
                    BlockOp::Delete { .. } | BlockOp::AssignId { .. } => None,
                };
                if let Some(markdown) = markdown
                    && markdown.len() > MAX_INPUT_BYTES
                {
                    return over(
                        "input_too_large",
                        MAX_INPUT_BYTES,
                        markdown.len(),
                        Some(format!("ops[{i}].markdown")),
                    );
                }
            }
        }
        Change::FrontmatterPatch { set } => {
            if set.contains_key("id") {
                return invalid(
                    "managed_key",
                    "a caller never changes a page's id (ID-5)".into(),
                );
            }
        }
        Change::Replace { bytes } => {
            if bytes.len() > MAX_PAGE_BYTES {
                return over("file_too_large", MAX_PAGE_BYTES, bytes.len(), None);
            }
        }
        Change::Restore { revision } => {
            if !is_revision(revision) {
                return invalid("bad_revision", format!("{revision:?} is not a revision"));
            }
        }
        Change::Trash => {}
    }
    if req.base.is_none() && matches!(req.change, Change::Trash | Change::Restore { .. }) {
        return invalid(
            "base_required",
            "this change needs the revision it was built on".into(),
        );
    }
    Ok(abs)
}

// ---------------------------------------------------------------------------------------------
// The run under the lock
// ---------------------------------------------------------------------------------------------

struct Run<'a> {
    vault: &'a Vault,
    req: &'a WriteRequest,
    guard: &'a LockGuard,
    abs: PathBuf,
    /// The page's folder, `""` for the vault root.
    dir: &'a str,
    /// A new page id (ID-2), used only when the page needs one the index does not hold.
    fresh_id: &'a str,
    /// `Mode::replica`: a sync adopt of the hub's bytes.
    replica: bool,
    now_ms: u64,
    warnings: Vec<String>,
    /// A journal line started a new segment: delete segments older than 7 days.
    new_segment: bool,
    changed: Vec<String>,
    /// What a trash moved, `(from, to)` (`Done::moved`).
    moved: Vec<(String, String)>,
}

/// The incoming version, and how it came to exist.
enum Incoming {
    /// Built from the base by `apply_change`.
    Built { bytes: Vec<u8>, results: Vec<Value> },
    /// The base is not stored: only the request can be kept, rendered.
    Rendered(Vec<u8>),
}

/// How the base was found.
enum Base {
    /// The bytes and their parsed page, kept in memory until the write ends.
    Found(Vec<u8>, Box<Page>),
    Missing,
}

/// Why the incoming version cannot become the page.
enum Conflicted {
    Regions(Vec<Region>),
    /// Repeated identical blocks with no `^id` leave more than one alignment of the base with the
    /// current file; the write does not guess which block it meant.
    Ambiguous,
    /// A violation only the merge created (R4): the check that failed.
    MergedInvalid(&'static str),
    /// The page was deleted since the read.
    Deleted,
    /// The base is not stored.
    BaseMissing,
}

impl Run<'_> {
    fn parse(&self, bytes: &[u8], dir: &str) -> Page {
        envelope::parse_page(bytes, &IndexResolver::new(&self.vault.index, dir), LIMITS)
    }

    fn journal_change(
        &self,
        path: &str,
        old: Option<&str>,
        new: Option<&str>,
        kind: Kind,
    ) -> JournalChange {
        JournalChange {
            path: path.to_owned(),
            old: old.map(str::to_owned),
            new: new.map(str::to_owned),
            kind,
            writer: self.req.writer.clone(),
            op: self.req.tag.clone(),
        }
    }

    fn intent(&mut self, change: &JournalChange) -> io::Result<()> {
        let appended = self.vault.journal.intent(self.guard, change)?;
        self.new_segment |= appended.new_segment;
        Ok(())
    }

    /// The `commit` line; a failure is a `journal` warning.
    fn commit(&mut self, change: &JournalChange) {
        match fail_point(Fault::JournalCommit)
            .and_then(|()| self.vault.journal.commit(self.guard, change))
        {
            Ok(appended) => self.new_segment |= appended.new_segment,
            Err(_) => push_warning(&mut self.warnings, "journal"),
        }
    }

    fn class_of(&self, path: &str, revision: &str) -> Option<WriterClass> {
        self.vault
            .journal
            .class_of(path, Some(revision))
            .ok()
            .flatten()
    }

    fn io_reject(
        &self,
        revision: Option<&str>,
        reason: &str,
        error: impl std::fmt::Display,
    ) -> WriteOutcome {
        reject(
            self.req,
            revision,
            RejectCode::Io,
            reason,
            error.to_string(),
        )
    }

    /// Steps 3 to 9.
    fn run(&mut self) -> WriteOutcome {
        let req = self.req;
        // Step 3: the current file.
        let current = match self.read_current() {
            Ok(current) => current,
            Err(outcome) => return outcome,
        };
        let cur_rev = current.as_deref().map(revision_of);
        let rev = cur_rev.as_deref();

        let cur_page = current.as_deref().map(|bytes| self.parse(bytes, self.dir));
        if let Some(reason) = cur_page.as_ref().and_then(|p| p.read_only) {
            return reject(
                req,
                rev,
                RejectCode::ReadOnly,
                &read_only_reason(reason),
                format!("the page is read-only ({})", read_only_reason(reason)),
            );
        }
        if let Some(current) = &current {
            // The revision of the current file leaves in this reply, so it must be stored.
            if let Err(error) = self.vault.base.put(current) {
                return self.io_reject(rev, "base_store", error);
            }
        }

        match (&req.base, &current) {
            (None, Some(_)) => {
                return reject(
                    req,
                    rev,
                    RejectCode::Exists,
                    "file",
                    format!("{} already exists", req.path),
                );
            }
            (Some(_), None) if matches!(req.change, Change::Trash) => {
                return reject(
                    req,
                    None,
                    RejectCode::NotFound,
                    "page",
                    format!("{} does not exist", req.path),
                );
            }
            _ => {}
        }

        // Trash never merges and keeps no copy: a stale base is a conflict without a file.
        if matches!(req.change, Change::Trash) {
            let (Some(base), Some(cur_rev), Some(current)) = (&req.base, &cur_rev, &current) else {
                unreachable!("trash with a base and a current file");
            };
            if base != cur_rev {
                if req.on_conflict == OnConflict::Reject {
                    return self.conflict_rejected(Some(cur_rev), "stale_trash", None);
                }
                return self.conflict_outcome(
                    Some(cur_rev),
                    ConflictInfo {
                        file: None,
                        base_missing: false,
                        regions: Vec::new(),
                    },
                    None,
                );
            }
            return self.trash(current, cur_rev);
        }

        // Step 4: the base bytes.
        let base = match (&req.base, &current, &cur_rev) {
            (None, ..) => {
                let empty: &[u8] = &[];
                Base::Found(Vec::new(), Box::new(self.parse(empty, self.dir)))
            }
            (Some(base), Some(current), Some(cur_rev)) if base == cur_rev => Base::Found(
                current.clone(),
                Box::new(cur_page.clone().expect("parsed current")),
            ),
            (Some(base), ..) => match self.vault.base.get(base) {
                Ok(Some(bytes)) => {
                    let page = self.parse(&bytes, self.dir);
                    Base::Found(bytes, Box::new(page))
                }
                Ok(None) => Base::Missing,
                Err(error) => return self.io_reject(rev, "base_store", error),
            },
        };

        // The change to apply; a restore reads its bytes first.
        let mut change = req.change.clone();
        let mut snapshot = req.snapshot;
        if let Change::Restore { revision } = &req.change {
            match self.restored_bytes(revision, current.as_deref()) {
                Ok(bytes) => change = Change::Replace { bytes },
                Err(outcome) => return outcome,
            }
            snapshot = Snapshot::Always;
        }

        // Step 5: the incoming version.
        let incoming = match &base {
            Base::Found(base_bytes, base_page) => {
                let namer = NoNamer;
                let new_block_id = random_block_id;
                let resolver = IndexResolver::new(&self.vault.index, self.dir);
                let ctx = ApplyContext {
                    resolver: &resolver,
                    namer: &namer,
                    new_block_id: &new_block_id,
                };
                match apply_change(base_bytes, base_page, &change, &ctx) {
                    Ok(applied) => Incoming::Built {
                        bytes: applied.bytes,
                        results: applied.results,
                    },
                    Err(rejection) => {
                        let mut out = rejection.into_outcome(&req.path);
                        out.base.clone_from(&req.base);
                        out.revision.clone_from(&cur_rev);
                        return out;
                    }
                }
            }
            Base::Missing => Incoming::Rendered(render_request(&change)),
        };

        let create = req.base.is_none();
        let (theirs, results) = match incoming {
            Incoming::Rendered(bytes) => {
                // Only a write with a base can get here. The page is gone, or it moved on, and
                // the base is not stored: what is left to keep is the request itself.
                return match &cur_rev {
                    Some(rev) => self.conflict_copy(Some(rev), bytes, Conflicted::BaseMissing),
                    None => reject(
                        req,
                        None,
                        RejectCode::NotFound,
                        "base",
                        "the file is absent and its base is not stored",
                    ),
                };
            }
            Incoming::Built { bytes, results } => (bytes, results),
        };
        let Base::Found(base_bytes, base_page) = &base else {
            unreachable!("incoming was built from a found base")
        };
        if !self.replica
            && let Some(outcome) = self.id_change(base_page, &theirs, cur_rev.as_deref())
        {
            return outcome;
        }

        // Step 6: applied, or merged. A page deleted since the read is a conflict.
        let (mut result, kind) = match (&current, &cur_page, &cur_rev) {
            (None, ..) if create => (theirs.clone(), Outcome::Applied),
            (None, ..) => return self.conflict_copy(None, theirs, Conflicted::Deleted),
            (Some(current), Some(cur_page), Some(cur_rev)) => {
                if req.base.as_deref() == Some(cur_rev.as_str()) {
                    (theirs.clone(), Outcome::Applied)
                } else {
                    // A patch that changes nothing in its own base but asks for a value the page
                    // no longer has is not "no change": merging it away would drop the request.
                    if let Change::FrontmatterPatch { set } = &change
                        && theirs == *base_bytes
                    {
                        let regions = dropped_patch_keys(set, base_bytes, current, cur_page);
                        if !regions.is_empty() {
                            return self.conflict_copy(
                                Some(cur_rev),
                                theirs,
                                Conflicted::Regions(regions),
                            );
                        }
                    }
                    let theirs_page = self.parse(&theirs, self.dir);
                    for page in [&**base_page, cur_page, &theirs_page] {
                        if let Some(reason) = page.read_only {
                            return reject(
                                req,
                                Some(cur_rev),
                                RejectCode::ReadOnly,
                                &read_only_reason(reason),
                                "a version that would be merged is read-only",
                            );
                        }
                    }
                    let merged = merge(
                        &Version {
                            bytes: base_bytes,
                            page: base_page,
                        },
                        &Version {
                            bytes: current,
                            page: cur_page,
                        },
                        &Version {
                            bytes: &theirs,
                            page: &theirs_page,
                        },
                    );
                    match merged {
                        MergeResult::Clean { bytes } => (bytes, Outcome::Merged),
                        MergeResult::Conflict { regions } => {
                            let why = if is_ambiguous(&regions, base_bytes, base_page) {
                                Conflicted::Ambiguous
                            } else {
                                Conflicted::Regions(block_regions(
                                    regions,
                                    base_page,
                                    cur_page,
                                    &theirs_page,
                                ))
                            };
                            return self.conflict_copy(Some(cur_rev), theirs, why);
                        }
                    }
                }
            }
            _ => unreachable!("a current file has a revision and a parse"),
        };

        // Step 7: identity, then the whole result once more. A replica keeps the hub's bytes.
        let identity = if self.replica {
            None
        } else {
            self.identity(&result)
        };
        let identity_wrote = match identity {
            Some(id) => {
                let patched = ensure_id(&result, &id);
                let changed = patched != result;
                result = patched;
                changed
            }
            None => false,
        };
        if (kind == Outcome::Merged || identity_wrote)
            && let Err(violation) = check_result(
                base_page,
                &result,
                &IndexResolver::new(&self.vault.index, self.dir),
            )
        {
            return if kind == Outcome::Merged {
                self.conflict_copy(rev, theirs, Conflicted::MergedInvalid(violation.check()))
            } else {
                let mut out = violation.into_rejection().into_outcome(&req.path);
                out.base.clone_from(&req.base);
                out.revision.clone_from(&cur_rev);
                out
            };
        }
        // Nothing to write.
        if current.as_deref() == Some(result.as_slice()) {
            if let Some(doc) = cur_page.as_ref().and_then(|page| page.doc.as_ref()) {
                self.warnings.extend(basa_core::rich_blocks::warnings(doc));
            }
            let mut out = base_outcome(req, kind);
            out.revision.clone_from(&cur_rev);
            out.noop = true;
            out.results = results;
            if kind == Outcome::Merged {
                out.against.clone_from(&cur_rev);
                out.against_class = cur_rev.as_deref().and_then(|r| self.class_of(&req.path, r));
            }
            out.cleared = self.clear_copies();
            return out;
        }
        // Validate the history lookup's parse of the final bytes, not the incoming side of a merge.
        let page_id = {
            let page = self.parse(&result, self.dir);
            if let Some(doc) = &page.doc {
                self.warnings.extend(basa_core::rich_blocks::warnings(doc));
            }
            page_id_in(&page)
                .or_else(|| cur_page.as_ref().and_then(page_id_in))
                .or_else(|| self.indexed_page().map(|meta| meta.id.clone()))
        };
        if let (Some(id), Some(current)) = (&page_id, &current)
            && let Err(error) = self.snapshot(id, current, snapshot)
        {
            return self.io_reject(rev, "history", error);
        }

        // Step 8: store, intent, temp file, fsync, rename.
        let new_rev = match self.vault.base.put(&result) {
            Ok(rev) => rev,
            Err(error) => return self.io_reject(rev, "base_store", error),
        };
        let change = self.journal_change(
            &req.path,
            rev,
            Some(&new_rev),
            match (kind, create) {
                (Outcome::Merged, _) => Kind::Merged,
                (_, true) => Kind::Created,
                _ => Kind::Applied,
            },
        );
        if let Err(error) = self.intent(&change) {
            return self.io_reject(rev, "journal", error);
        }
        if let Err(error) = self.rename_into_place(&req.path.clone(), &result, &new_rev) {
            return self.io_reject(rev, "write", error);
        }
        // The rename was the commit point: nothing below can reject.
        self.changed.push(req.path.clone());
        self.commit(&change);
        self.after_page_commit(page_id.as_deref());

        let mut out = base_outcome(req, kind);
        out.revision = Some(new_rev);
        out.results = results;
        if kind == Outcome::Merged {
            out.against.clone_from(&cur_rev);
            out.against_class = cur_rev.as_deref().and_then(|r| self.class_of(&req.path, r));
        }
        out.cleared = self.clear_copies();
        out
    }

    /// Step 3: the current file. Absent is `None`.
    // The `Err` is the finished `WriteOutcome` the run returns at once; it is built only on a refusal.
    #[allow(clippy::result_large_err)]
    fn read_current(&self) -> Result<Option<Vec<u8>>, WriteOutcome> {
        let req = self.req;
        match fs::symlink_metadata(&self.abs) {
            Ok(meta) if meta.is_dir() => {
                return Err(reject(
                    req,
                    None,
                    RejectCode::Invalid,
                    "bad_path",
                    "the path names a folder",
                ));
            }
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(self.io_reject(None, "read", e)),
        }
        match read::read_file(&self.vault.root, &req.path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(paths::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Ok(None)
            }
            Err(paths::Error::TooLarge { size, limit, .. }) => Err(reject_with(
                req,
                None,
                RejectCode::ReadOnly,
                json!({ "reason": "over_limit", "limit_bytes": limit, "actual_bytes": size }),
                "the page file is larger than the workspace layer reads",
            )),
            Err(error) => Err(self.io_reject(None, "read", error)),
        }
    }

    /// The bytes of a stored revision for a restore: this page's history, then the base store.
    // The `Err` is the finished `WriteOutcome` the run returns at once, as `read_current`'s is.
    #[allow(clippy::result_large_err)]
    fn restored_bytes(
        &self,
        revision: &str,
        current: Option<&[u8]>,
    ) -> Result<Vec<u8>, WriteOutcome> {
        let req = self.req;
        let rev = current.map(revision_of);
        let rev = rev.as_deref();
        if let Some(id) = self.current_page_id(current)
            && let Ok(snapshots) = self.vault.history.snapshots(&id)
        {
            for snapshot in snapshots.iter().rev() {
                if revision.starts_with(&snapshot.revision12)
                    && let Ok(bytes) = self.vault.history.read(snapshot)
                    && revision_of(&bytes) == revision
                {
                    return Ok(bytes);
                }
            }
        }
        match self.vault.base.get(revision) {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => Err(reject(
                req,
                rev,
                RejectCode::NotFound,
                "revision",
                format!("revision {revision} is neither in the page's history nor stored"),
            )),
            Err(error) => Err(self.io_reject(rev, "base_store", error)),
        }
    }

    /// The index's page at this path, or the folder-only page whose `Folder.md` this is.
    fn indexed_page(&self) -> Option<&PageMeta> {
        let by_path = self.vault.resolve(&PageRef::Path(self.req.path.clone()));
        let id = by_path.or_else(|| {
            let folder = vault_paths::strip_extension(&self.req.path);
            self.vault
                .index
                .folder_only
                .iter()
                .find(|id| {
                    self.vault
                        .index
                        .state
                        .pages
                        .get(*id)
                        .is_some_and(|meta| meta.path == folder)
                })
                .cloned()
        })?;
        self.vault.index.state.pages.get(&id)
    }

    /// Step 7, identity (ID-5, DUP step 5): the id this write must set, if any. A page with
    /// no valid `id:` gets the id the index holds for it, or a new one. A page whose index id
    /// replaced a duplicate gets it only while the result still carries the duplicated value;
    /// a page whose `id:` has changed since keeps the one it has.
    fn identity(&self, result: &[u8]) -> Option<String> {
        let page = self.parse(result, self.dir);
        if page.read_only.is_some() {
            return None;
        }
        let file_id = page_id_in(&page);
        let meta = self.indexed_page();
        let Some(file_id) = file_id else {
            // No usable `id:` (none, or one that failed ID-1): the index's id, or a new one.
            return Some(meta.map_or_else(|| self.fresh_id.to_owned(), |m| m.id.clone()));
        };
        let meta = meta?;
        if meta.id_stored || meta.id == file_id {
            return None;
        }
        // The index gave this page `meta.id` because its file's id was a duplicate; the write
        // replaces the offending value, and only while the file still holds it (DUP step 5).
        let held = page
            .frontmatter
            .as_ref()
            .and_then(|fm| fm.get("id"))
            .map(|value| {
                value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned)
            });
        let replaces = self.vault.index.path_index.replaces.get(&self.req.path);
        (held.as_ref() == replaces && replaces.is_some()).then(|| meta.id.clone())
    }

    /// A caller never changes the id of a page: the incoming version may not carry a valid
    /// `id:` other than the page's, which is the base's `id:` or, for a base without one, the id
    /// the index holds for the page.
    fn id_change(
        &self,
        base: &Page,
        theirs: &[u8],
        revision: Option<&str>,
    ) -> Option<WriteOutcome> {
        let wanted = page_id_in(&self.parse(theirs, self.dir))?;
        let page_id =
            page_id_in(base).or_else(|| self.indexed_page().map(|meta| meta.id.clone()))?;
        (wanted != page_id).then(|| {
            reject(
                self.req,
                revision,
                RejectCode::Invalid,
                "managed_key",
                format!("the write would change the page's id from {page_id} to {wanted}"),
            )
        })
    }

    fn current_page_id(&self, current: Option<&[u8]>) -> Option<String> {
        current
            .and_then(|bytes| page_id_in(&self.parse(bytes, self.dir)))
            .or_else(|| self.indexed_page().map(|meta| meta.id.clone()))
    }

    /// Save the bytes about to be replaced. A failure rejects the write.
    fn snapshot(&self, id: &str, pre_image: &[u8], snapshot: Snapshot) -> io::Result<()> {
        match snapshot {
            Snapshot::IfDue => self
                .vault
                .history
                .save_if_due(self.guard, id, pre_image)
                .map(|_| ()),
            Snapshot::Always => self
                .vault
                .history
                .save(self.guard, id, pre_image)
                .map(|_| ()),
        }
    }

    /// Temp file, fsync, rename, directory fsync, for `rel`. `Err` only when the rename did not
    /// happen; a failure of the directory fsync after it is a `dir_sync` warning.
    fn rename_into_place(&mut self, rel: &str, bytes: &[u8], new_rev: &str) -> io::Result<()> {
        let outcome = vault_ops::write_atomic(&self.vault.root, rel, bytes)
            .and_then(|()| fail_point(Fault::DirSync));
        match outcome {
            Ok(()) => Ok(()),
            Err(error) => {
                // `write_atomic` reports the directory fsync after the rename as an error too:
                // look at the file to tell whether the commit point was passed.
                let landed = fs::read(self.vault.root.join(rel))
                    .is_ok_and(|now| revision_of(&now) == new_rev);
                if landed {
                    push_warning(&mut self.warnings, "dir_sync");
                    Ok(())
                } else {
                    Err(error)
                }
            }
        }
    }

    /// Step 10 for an `applied` or `merged` outcome: delete the conflict copies the request
    /// resolves, under the lock. Only the copies actually deleted are listed.
    fn clear_copies(&mut self) -> Vec<String> {
        let mut cleared = Vec::new();
        for name in &self.req.resolves {
            let rel = vault_paths::join_path(&[self.dir, name]);
            let abs = self.vault.root.join(&rel);
            let old = match fs::symlink_metadata(&abs) {
                Ok(_) => read::read_file(&self.vault.root, &rel)
                    .ok()
                    .map(|b| revision_of(&b)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => None,
            };
            let change = old
                .as_deref()
                .map(|old| self.journal_change(&rel, Some(old), None, Kind::Deleted));
            if let Some(change) = &change
                && self.intent(change).is_err()
            {
                push_warning(&mut self.warnings, "cleanup");
                continue;
            }
            match fs::remove_file(&abs) {
                Ok(()) => {
                    self.changed.push(rel);
                    if let Some(change) = &change {
                        self.commit(change);
                    }
                    cleared.push(name.clone());
                }
                Err(_) => push_warning(&mut self.warnings, "cleanup"),
            }
        }
        cleared
    }

    /// After the commit of a page (or a trash): prune its history.
    fn after_page_commit(&mut self, page_id: Option<&str>) {
        if let Some(id) = page_id {
            let pruned = fail_point(Fault::HistoryPrune)
                .and_then(|()| self.vault.history.prune(self.guard, id));
            if pruned.is_err() {
                push_warning(&mut self.warnings, "history");
            }
        }
    }

    /// The daily maintenance and the stale temp files of the directory; a failure
    /// is a `cleanup` warning.
    fn maintain(&mut self) {
        if self.vault.base.sweep(self.guard).is_err() {
            push_warning(&mut self.warnings, "cleanup");
        }
        if self.new_segment
            && (self.vault.journal.prune(self.guard).is_err()
                || crate::batch::prune(&self.vault.state_dir).is_err())
        {
            push_warning(&mut self.warnings, "cleanup");
        }
        let folder = if self.dir.is_empty() {
            self.vault.root.clone()
        } else {
            self.vault.root.join(self.dir)
        };
        let now = SystemTime::now();
        let Ok(entries) = fs::read_dir(&folder) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !is_temp_file_name(name) {
                continue;
            }
            let stale = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| now.duration_since(t).unwrap_or_default() > STALE_TEMP);
            if stale && fs::remove_file(entry.path()).is_err() {
                push_warning(&mut self.warnings, "cleanup");
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Conflicts (step 9)
    // -----------------------------------------------------------------------------------------

    /// The conflict outcome once the copy (if any) is committed.
    fn conflict_outcome(
        &self,
        revision: Option<&str>,
        info: ConflictInfo,
        detail: Option<Value>,
    ) -> WriteOutcome {
        let mut out = base_outcome(self.req, Outcome::Conflict);
        out.revision = revision.map(str::to_owned);
        out.against = revision.map(str::to_owned);
        out.against_class = revision.and_then(|rev| self.class_of(&self.req.path, rev));
        out.conflict = Some(info);
        out.detail = detail;
        out
    }

    /// `OnConflict::Reject`: the conflict is a rejection and nothing is written.
    fn conflict_rejected(
        &self,
        revision: Option<&str>,
        why: &str,
        regions: Option<&[Region]>,
    ) -> WriteOutcome {
        let mut detail = json!({ "reason": "conflict", "why": why });
        if let Some(regions) = regions {
            detail["regions"] = serde_json::to_value(regions).unwrap_or(Value::Null);
        }
        reject_with(
            self.req,
            revision,
            RejectCode::Conflict,
            detail,
            "the write conflicts with the page as it is now and on_conflict is reject: nothing was written",
        )
    }

    /// Write the incoming version beside the page and report the conflict. The page file
    /// is not touched; the copy's rename is the commit point.
    fn conflict_copy(
        &mut self,
        current_rev: Option<&str>,
        bytes: Vec<u8>,
        why: Conflicted,
    ) -> WriteOutcome {
        let req = self.req;
        if req.on_conflict == OnConflict::Reject {
            let (reason, regions) = match &why {
                Conflicted::Regions(regions) => ("regions", Some(regions.as_slice())),
                Conflicted::Ambiguous => ("ambiguous_alignment", None),
                Conflicted::MergedInvalid(_) => ("merged_result_invalid", None),
                Conflicted::Deleted => ("deleted", None),
                Conflicted::BaseMissing => ("base_missing", None),
            };
            return self.conflict_rejected(current_rev, reason, regions);
        }
        let name = match self.copy_name() {
            Ok(name) => name,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return reject(
                    req,
                    current_rev,
                    RejectCode::Exists,
                    "conflict_name",
                    error.to_string(),
                );
            }
            Err(error) => return self.io_reject(current_rev, "conflict_copy", error),
        };
        let rel = vault_paths::join_path(&[self.dir, &name]);
        let rev = match self.vault.base.put(&bytes) {
            Ok(rev) => rev,
            Err(error) => return self.io_reject(current_rev, "base_store", error),
        };
        let change = self.journal_change(&rel, None, Some(&rev), Kind::ConflictCopy);
        if let Err(error) = self.intent(&change) {
            return self.io_reject(current_rev, "journal", error);
        }
        if let Err(error) = self.rename_into_place(&rel, &bytes, &rev) {
            return self.io_reject(current_rev, "write", error);
        }
        self.changed.push(rel);
        self.commit(&change);
        let (regions, base_missing, detail) = match why {
            Conflicted::Regions(regions) => (regions, false, None),
            Conflicted::Ambiguous => (
                Vec::new(),
                false,
                Some(json!({ "reason": "ambiguous_alignment" })),
            ),
            Conflicted::MergedInvalid(check) => (
                Vec::new(),
                false,
                Some(json!({ "reason": "merged_result_invalid", "check": check })),
            ),
            // The flag follows `spec/AGENT-API.md` 3.3: true when the page was deleted since the read.
            Conflicted::Deleted | Conflicted::BaseMissing => (Vec::new(), true, None),
        };
        let mut out = self.conflict_outcome(
            current_rev,
            ConflictInfo {
                file: Some(name),
                base_missing,
                regions,
            },
            detail,
        );
        out.base.clone_from(&req.base);
        out
    }

    /// `<stem> (conflict <writer> <date> <time>).md`, with ` 2`, ` 3` before the closing
    /// parenthesis when the name exists. UTC.
    fn copy_name(&self) -> io::Result<String> {
        if let Some(name) = &self.req.conflict_name {
            // The name is fixed by the caller: never altered, never numbered.
            let folder = self.abs.parent().map(Path::to_path_buf).unwrap_or_default();
            return match fs::symlink_metadata(folder.join(name)) {
                Ok(_) => Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("the conflict copy {name:?} already exists"),
                )),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(name.clone()),
                Err(e) => Err(e),
            };
        }
        let folder = self.abs.parent().map(Path::to_path_buf).unwrap_or_default();
        free_copy_name(&folder, &self.req.path, &self.req.writer, self.now_ms)
    }

    // -----------------------------------------------------------------------------------------
    // Trash
    // -----------------------------------------------------------------------------------------

    /// Move the page file (the commit point), its subpage folder and its conflict copies into
    /// `.trash/` (`spec/AGENT-API.md` 4.7). The file's bytes are unchanged. Folder and copies
    /// move after the commit point; a failure there is a `cleanup` warning.
    fn trash(&mut self, current: &[u8], cur_rev: &str) -> WriteOutcome {
        let req = self.req;
        let root = self.vault.root.clone();
        let page_id = self.current_page_id(Some(current));
        if let Some(id) = &page_id
            && let Err(error) = self.snapshot(id, current, req.snapshot)
        {
            return self.io_reject(Some(cur_rev), "history", error);
        }
        let file_name = vault_paths::basename(&req.path).to_owned();
        let stem = vault_paths::strip_extension(&file_name);
        let extension = &file_name[stem.len()..];
        let destination = match page_trash_stem(&root, stem) {
            Ok(chosen) => format!("{chosen}{extension}"),
            Err(error) => return self.io_reject(Some(cur_rev), "trash", error),
        };
        let trashed = format!("{TRASH_DIR}/{destination}");
        let deleted = self.journal_change(&req.path, Some(cur_rev), None, Kind::Deleted);
        let created = self.journal_change(&trashed, None, Some(cur_rev), Kind::Created);
        for change in [&deleted, &created] {
            if let Err(error) = self.intent(change) {
                return self.io_reject(Some(cur_rev), "journal", error);
            }
        }
        let moved = vault_ops::apply(
            &root,
            &[vault_ops::VaultOp::Remove {
                path: req.path.clone(),
            }],
        )
        .and_then(|()| {
            fail_point(Fault::DirSync).map_err(|e| vault_ops::OpError {
                index: 0,
                op: "remove",
                path: req.path.clone(),
                cause: vault_ops::OpCause::Io(e),
            })
        });
        if let Err(error) = moved {
            // As for a page write: the move may have happened and only its directory fsync failed.
            let moved_anyway = fs::symlink_metadata(&self.abs).is_err()
                && fs::read(root.join(&trashed)).is_ok_and(|b| revision_of(&b) == cur_rev);
            if !moved_anyway {
                return self.io_reject(Some(cur_rev), "trash", error);
            }
            push_warning(&mut self.warnings, "dir_sync");
        }
        // Commit point passed.
        self.changed.push(req.path.clone());
        self.changed.push(trashed.clone());
        self.moved.push((req.path.clone(), trashed.clone()));
        for change in [&deleted, &created] {
            self.commit(change);
        }
        let trashed_stem = vault_paths::strip_extension(vault_paths::basename(&trashed)).to_owned();
        self.trash_companions(&trashed_stem);
        self.after_page_commit(page_id.as_deref());

        let mut out = base_outcome(req, Outcome::Applied);
        out.path = trashed;
        out.revision = Some(cur_rev.to_owned());
        out
    }

    /// The subpage folder and the conflict copies follow the page into the trash, under
    /// the name the page got there (`trashed_stem`), so that `A 2.md` has the folder `A 2` and the
    /// copies `A 2 (conflict ...)` and a restore finds them by the page's name.
    fn trash_companions(&mut self, trashed_stem: &str) {
        let root = self.vault.root.clone();
        let stem = vault_paths::strip_extension(&self.req.path).to_owned();
        let stem_name = vault_paths::basename(&stem).to_owned();
        let mut moves: Vec<(String, bool)> = Vec::new();
        if fs::metadata(root.join(&stem)).is_ok_and(|m| m.is_dir()) {
            moves.push((stem, true));
        }
        let copies = fs::read_dir(if self.dir.is_empty() {
            root.clone()
        } else {
            root.join(self.dir)
        });
        if let Ok(entries) = copies {
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                .filter(|name| copy_belongs_to(&self.req.path, name))
                .collect();
            names.sort();
            moves.extend(
                names
                    .into_iter()
                    .map(|n| (vault_paths::join_path(&[self.dir, &n]), false)),
            );
        }
        for (rel, is_dir) in moves {
            let name = vault_paths::basename(&rel).to_owned();
            let result = (|| -> io::Result<()> {
                let wanted = if is_dir {
                    trashed_stem.to_owned()
                } else {
                    format!("{trashed_stem}{}", &name[stem_name.len()..])
                };
                // The folder shares the name the page got; `page_trash_stem` chose a stem free for both.
                let destination = if is_dir {
                    wanted
                } else {
                    trash_name(&root, &wanted, false)?
                };
                let destination_path = format!("{TRASH_DIR}/{destination}");
                let change = if is_dir {
                    None
                } else {
                    let bytes = read::read_file(&root, &rel).map_err(io::Error::other)?;
                    let rev = revision_of(&bytes);
                    let trashed = destination_path.clone();
                    Some((
                        self.journal_change(&rel, Some(&rev), None, Kind::Deleted),
                        self.journal_change(&trashed, None, Some(&rev), Kind::Created),
                    ))
                };
                if let Some((deleted, created)) = &change {
                    self.intent(deleted)?;
                    self.intent(created)?;
                }
                vault_ops::apply(
                    &root,
                    &[vault_ops::VaultOp::Rename {
                        from: rel.clone(),
                        to: destination_path.clone(),
                    }],
                )
                .map_err(io::Error::other)?;
                self.moved.push((rel.clone(), destination_path));
                self.changed.push(rel.clone());
                if let Some((deleted, created)) = &change {
                    self.commit(deleted);
                    self.commit(created);
                }
                Ok(())
            })();
            if result.is_err() {
                push_warning(&mut self.warnings, "cleanup");
            }
        }
    }
}

/// The merge units of a page, as the half-open range of block indexes each covers: a `Block` span
/// is one block, a `Group` span all the blocks of its construct.
fn unit_blocks(page: &Page) -> Vec<(usize, usize)> {
    page.spans
        .iter()
        .filter_map(|span| match &span.kind {
            SpanKind::Block(i) => Some((*i, *i + 1)),
            SpanKind::Group(blocks) => Some((*blocks.iter().min()?, *blocks.iter().max()? + 1)),
            _ => None,
        })
        .collect()
}

/// The merge reports `blocks` regions in units; the API reports the block indexes of `read_page`
/// (`spec/AGENT-API.md` 3.3), which differ where a group holds several blocks.
fn block_regions(regions: Vec<Region>, base: &Page, ours: &Page, theirs: &Page) -> Vec<Region> {
    let [base, ours, theirs] = [base, ours, theirs].map(unit_blocks);
    let convert = |units: &[(usize, usize)], (a, z): (usize, usize)| {
        let start = units
            .get(a)
            .map_or_else(|| units.last().map_or(0, |u| u.1), |u| u.0);
        let end = if z > a {
            units.get(z - 1).map_or(start, |u| u.1)
        } else {
            start
        };
        (start, end)
    };
    regions
        .into_iter()
        .map(|region| {
            if region.unit != "blocks" {
                return region;
            }
            Region {
                base: convert(&base, region.base),
                ours: convert(&ours, region.ours),
                theirs: convert(&theirs, region.theirs),
                unit: region.unit,
            }
        })
        .collect()
}

/// A conflict whose base stretch holds two units with the same content is the ambiguous alignment
/// of `spec/AGENT-API.md` 3.4: nothing says which of the repeated blocks a change meant, so the
/// write reports it as such instead of as a region. Contents are compared without
/// the tail, CRLF read as LF. The merge does not mark ambiguous stretches in its
/// result; this reads the same fact off the base.
fn is_ambiguous(regions: &[Region], base_bytes: &[u8], base: &Page) -> bool {
    let units: Vec<&std::ops::Range<usize>> = base
        .spans
        .iter()
        .filter(|span| matches!(span.kind, SpanKind::Block(_) | SpanKind::Group(_)))
        .map(|span| &span.range)
        .collect();
    let content = |range: &std::ops::Range<usize>| {
        let mut bytes = base_bytes[range.clone()].to_vec();
        while matches!(bytes.last(), Some(b'\r' | b'\n')) {
            bytes.pop();
        }
        let mut out = Vec::with_capacity(bytes.len());
        for (i, b) in bytes.iter().enumerate() {
            if !(*b == b'\r' && bytes.get(i + 1) == Some(&b'\n')) {
                out.push(*b);
            }
        }
        out
    };
    regions.iter().filter(|r| r.unit == "blocks").any(|region| {
        let (a, z) = region.base;
        let mut seen = HashSet::new();
        (a..z.min(units.len())).any(|i| !seen.insert(content(units[i])))
    })
}

/// The valid `id:` a page file carries (ID-1).
fn page_id_in(page: &Page) -> Option<String> {
    page.frontmatter
        .as_ref()
        .and_then(|fm| fm.get("id"))
        .and_then(Value::as_str)
        .filter(|id| is_valid_id(id))
        .map(str::to_owned)
}

fn read_only_reason(reason: basa_core::report::ReadOnlyReason) -> String {
    serde_json::to_value(reason)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{reason:?}"))
}

// ---------------------------------------------------------------------------------------------
// Trash names, rendered requests, random block ids
// ---------------------------------------------------------------------------------------------

/// The base name of a page in `.trash/`: `wanted`, or `wanted 2`, ... while an entry of `.trash/`
/// is a folder of that name or a file whose name without its extension is it. A page, its folder
/// and its conflict copies share that stem and a restore pairs them by it, so a stem already used
/// by either kind cannot be reused.
pub(crate) fn page_trash_stem(root: &Path, wanted: &str) -> io::Result<String> {
    let mut used = HashSet::new();
    match fs::read_dir(root.join(TRASH_DIR)) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let stem = if entry.file_type()?.is_dir() {
                    name
                } else {
                    vault_paths::strip_extension(&name).to_owned()
                };
                used.insert(fold_name(&stem));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut candidate = wanted.to_owned();
    let mut number = 2;
    while used.contains(&fold_name(&candidate)) {
        candidate = format!("{wanted} {number}");
        number += 1;
    }
    Ok(candidate)
}

/// The name `ops::apply(Remove)` will give `name` inside `.trash/`: `name`, then `stem 2.ext`,
/// `stem 3.ext`, compared case-insensitively (what `ops::apply(Remove)` uses, so the two cannot differ).
pub(crate) fn trash_name(root: &Path, name: &str, is_dir: bool) -> io::Result<String> {
    let used: HashSet<String> = match fs::read_dir(root.join(TRASH_DIR)) {
        Ok(entries) => entries
            .flatten()
            .map(|e| fold_name(&e.file_name().to_string_lossy()))
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => HashSet::new(),
        Err(e) => return Err(e),
    };
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if !is_dir && dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    let mut candidate = name.to_owned();
    let mut number = 2;
    while used.contains(&fold_name(&candidate)) {
        candidate = format!("{stem} {number}{extension}");
        number += 1;
    }
    Ok(candidate)
}

/// The keys a `FrontmatterPatch` names with a value other than the page has now, as `frontmatter:`
/// regions, for a patch that changed nothing in its own base (the base already holds the asked
/// value): the merge would treat it as "ours did not change", and the current value would win silently.
/// A key whose current value is the asked one drops nothing.
fn dropped_patch_keys(
    set: &Map<String, Value>,
    base_bytes: &[u8],
    current_bytes: &[u8],
    current: &Page,
) -> Vec<Region> {
    let Some(current_map) = &current.frontmatter else {
        return Vec::new();
    };
    let null = Value::Null;
    set.iter()
        .filter(|(key, asked)| current_map.get(*key).unwrap_or(&null) != *asked)
        .map(|(key, _)| {
            let base_at = frontmatter_key_range(base_bytes, key);
            Region {
                unit: format!("frontmatter:{key}"),
                base: base_at,
                ours: base_at,
                theirs: frontmatter_key_range(current_bytes, key),
            }
        })
        .collect()
}

/// The byte range of a key's text in the frontmatter of `bytes`, or the empty range where the key
/// would go (the closing line); the start of the file when there is no frontmatter block.
fn frontmatter_key_range(bytes: &[u8], key: &str) -> (usize, usize) {
    let Some(block) = basa_core::frontmatter::split_frontmatter_bytes(bytes) else {
        return (0, 0);
    };
    let head = &bytes[block.clone()];
    let Some(opener_end) = head.iter().position(|&b| b == b'\n').map(|i| i + 1) else {
        return (block.start, block.start);
    };
    let mut end = head.len();
    while end > 0 && matches!(head[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    let closer_start = head[..end]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(head.len(), |i| i + 1);
    let gap = (block.start + closer_start, block.start + closer_start);
    let Some(yaml) = head
        .get(opener_end..closer_start)
        .and_then(|y| std::str::from_utf8(y).ok())
    else {
        return gap;
    };
    basa_core::frontmatter_patch::split_frontmatter_keys(yaml)
        .and_then(|entries| entries.into_iter().find(|(k, _)| k == key))
        .map_or(gap, |(_, r)| {
            (
                block.start + opener_end + r.start,
                block.start + opener_end + r.end,
            )
        })
}

/// The conflict copy of a request whose base is not stored: the replacement bytes of a
/// whole-page write, otherwise a frontmatter block holding the keys the request sets and, for
/// each block operation, `<!-- basa: <operation> <address as sent> -->` and its Markdown.
fn render_request(change: &Change) -> Vec<u8> {
    match change {
        Change::Replace { bytes } => bytes.clone(),
        Change::FrontmatterPatch { set } => {
            let set: Map<String, Value> = set
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            patch_frontmatter(b"", &set).bytes
        }
        Change::BlockOps { ops } => {
            let mut out = String::new();
            for op in ops {
                let value = serde_json::to_value(op).unwrap_or(Value::Null);
                let name = value["op"].as_str().unwrap_or("op").to_owned();
                let address = match op {
                    BlockOp::Replace { target, .. }
                    | BlockOp::InsertBefore { target, .. }
                    | BlockOp::InsertAfter { target, .. }
                    | BlockOp::Delete { target }
                    | BlockOp::AssignId { target } => serde_json::to_string(target),
                    BlockOp::Append { target, .. } => serde_json::to_string(target),
                }
                .unwrap_or_default()
                // The address may hold `-->`: keep the comment closed by JSON-escaping `>`.
                .replace("-->", "--\\u003e");
                out.push_str(&format!("<!-- basa: {name} {address} -->\n"));
                if let Some(markdown) = value["markdown"].as_str() {
                    out.push_str(markdown);
                    if !markdown.ends_with('\n') {
                        out.push('\n');
                    }
                }
                out.push('\n');
            }
            out.into_bytes()
        }
        Change::Restore { revision } => format!("<!-- basa: restore {revision} -->\n").into_bytes(),
        Change::Trash => Vec::new(),
    }
}

/// `<stem> (conflict <writer> <date> <time>).md` for the page at `path`, with ` 2`, ` 3` before the closing
/// parenthesis when a name exists in `folder`. UTC.
pub(crate) fn free_copy_name(
    folder: &Path,
    path: &str,
    writer: &str,
    now_ms: u64,
) -> io::Result<String> {
    let stem = vault_paths::strip_extension(vault_paths::basename(path));
    let secs = now_ms / 1000 % 86_400;
    let stamp = format!(
        "{} {:02}{:02}{:02}",
        journal::utc_date(now_ms),
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    );
    for n in 1..=10_000u32 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let name = format!("{stem} (conflict {writer} {stamp}{suffix}).md");
        match fs::symlink_metadata(folder.join(&name)) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(name),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free conflict copy name"))
}

/// A block id for `assign_id`: 8 characters of `[a-z0-9]` from the operating system's CSPRNG
/// (BID-4); core checks it against the ids of the page and asks again on a clash.
fn random_block_id() -> String {
    const ALPHABET: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0u8; 8];
    let from_os = crate::os_random::fill(&mut bytes).is_ok();
    if !from_os {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos()));
        hasher.write_u32(std::process::id());
        bytes = hasher.finish().to_le_bytes();
    }
    // 256 = 7 * 36 + 4: bytes at or above 252 are rare enough that the bias is negligible for
    // an identifier that is checked for clashes anyway.
    bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// today (DAY-1 to DAY-8)
// ---------------------------------------------------------------------------------------------

fn parse_gregorian(date: &str) -> Option<Date> {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    if !b
        .iter()
        .enumerate()
        .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return None;
    }
    let parsed = Date::new(
        date[0..4].parse().ok()?,
        date[5..7].parse().ok()?,
        date[8..10].parse().ok()?,
    );
    let real = (1..=9999).contains(&parsed.year)
        && (1..=12).contains(&parsed.month)
        && parsed.day >= 1
        && Date::from_days(parsed.days()) == parsed;
    real.then_some(parsed)
}

fn write_failure(path: &str, out: &WriteOutcome) -> VaultError {
    VaultError::Io {
        path: PathBuf::from(path),
        source: io::Error::other(format!(
            "{:?}: {}",
            out.code
                .map_or_else(|| format!("{:?}", out.outcome), |c| format!("{c:?}")),
            out.message.clone().unwrap_or_default()
        )),
    }
}

/// What `today` creates for a missing journal (DAY-7).
struct JournalTarget {
    path: String,
    /// `Journal N.md` carries `title: Journal`, because its name no longer implies it.
    titled: bool,
    /// The id of the folder-only page `Journal` whose file this is, when there is one.
    id: Option<String>,
}

/// Which file a new journal takes (DAY-7): `Journal.md` when the name is free or is the
/// folder-only page `Journal` (a), else the first free `Journal N.md` with a title (c).
fn journal_target(vault: &Vault) -> JournalTarget {
    let index = &vault.index;
    let root_name = |meta: &PageMeta| !meta.path.contains('/');
    let folder_only = index
        .state
        .pages
        .values()
        .find(|meta| {
            root_name(meta)
                && index.folder_only.contains(&meta.id)
                && meta.path.eq_ignore_ascii_case(daily::JOURNAL_TITLE)
        })
        .map(|meta| meta.id.clone());
    if folder_only.is_some() {
        return JournalTarget {
            path: format!("{}.md", daily::JOURNAL_TITLE),
            titled: false,
            id: folder_only,
        };
    }
    let taken = |name: &str| {
        let file = format!("{name}.md").to_lowercase();
        index
            .state
            .pages
            .values()
            .any(|meta| root_name(meta) && meta.path.to_lowercase() == file)
            || index
                .reserved
                .iter()
                .any(|r| r.to_lowercase() == file || r.to_lowercase() == name.to_lowercase())
    };
    if !taken(daily::JOURNAL_TITLE) {
        return JournalTarget {
            path: format!("{}.md", daily::JOURNAL_TITLE),
            titled: false,
            id: None,
        };
    }
    let n = (2..).find(|n| !taken(&format!("{} {n}", daily::JOURNAL_TITLE)));
    JournalTarget {
        path: format!("{} {}.md", daily::JOURNAL_TITLE, n.unwrap_or(2)),
        titled: true,
        id: None,
    }
}

/// A creation write with `base: None` (DAY-7, DAY-8).
fn create(vault: &mut Vault, path: &str, bytes: Vec<u8>, writer: &str) -> WriteOutcome {
    write(
        vault,
        WriteRequest {
            path: path.to_owned(),
            base: None,
            change: Change::Replace { bytes },
            writer: writer.to_owned(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: OnConflict::default(),
            tag: None,
            conflict_name: None,
        },
    )
}

/// `Vault::today`: the daily note for `date`, creating `Journal.md` and then the note when they
/// are missing. Every step re-reads the vault and creates under the lock (a creation write with
/// `base: None` refuses an existing file), so concurrent callers converge on one journal and one
/// note (DAY-8).
pub(crate) fn today(vault: &mut Vault, date: &str, writer: &str) -> Result<DailyNote, VaultError> {
    let Some(parsed) = parse_gregorian(date) else {
        return Err(VaultError::NotFound(format!(
            "{date:?} is not a real date of the form YYYY-MM-DD"
        )));
    };
    let key = daily::date_key(parsed);
    for _ in 0..TODAY_ATTEMPTS {
        vault.refresh(&[], &[]);
        if let Some(meta) = daily::find_daily_note(&vault.index.state, &key) {
            let id = meta.id.clone();
            let read = vault.read_page(&PageRef::Id(id.clone()))?;
            return Ok(DailyNote {
                id,
                path: read.path,
                created: false,
                revision: read.revision,
            });
        }
        let journal = daily::find_journal(&vault.index.state)
            .filter(|meta| meta.kind == PageKind::Journal)
            .map(|meta| meta.id.clone());
        let Some(journal) = journal else {
            let target = journal_target(vault);
            let path = target.path;
            let id = match target.id {
                Some(id) => id,
                None => vault.next_page_id(),
            };
            let out = create(vault, &path, journal_bytes(&id, target.titled), writer);
            match out.outcome {
                Outcome::Applied => {}
                // Lost the race, or a name we did not see is taken: look again.
                _ if out.code == Some(RejectCode::Exists) => {}
                _ => return Err(write_failure(&path, &out)),
            }
            continue;
        };
        let folder = vault
            .index
            .layout
            .get(&journal)
            .map(|placement| placement.folder.clone())
            .unwrap_or_default();
        let path = vault_paths::join_path(&[&folder, &format!("{key}.md")]);
        let id = vault.next_page_id();
        let out = create(vault, &path, daily_note_bytes(&id), writer);
        match out.outcome {
            Outcome::Applied => {
                let revision = out.revision.clone().unwrap_or_default();
                vault.refresh(&[], &[]);
                let id = vault.resolve(&PageRef::Path(path.clone())).unwrap_or(id);
                return Ok(DailyNote {
                    id,
                    path,
                    created: true,
                    revision,
                });
            }
            _ if out.code == Some(RejectCode::Exists) => {}
            _ => return Err(write_failure(&path, &out)),
        }
    }
    Err(VaultError::NotFound(format!(
        "the daily note for {key} could not be created after {TODAY_ATTEMPTS} attempts"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use crate::session::OpenOptions;
    use basa_core::report::Report;
    use std::process::{Command, Stdio};

    const PAGE: &[u8] = b"---\nid: \"page-a\"\n---\nalpha one\n\nbeta two\n\ngamma three\n";

    struct Fx {
        outer: TempDir,
    }

    impl Fx {
        fn new(files: &[(&str, &[u8])]) -> Fx {
            let outer = TempDir::new("write");
            std::fs::create_dir_all(outer.path().join("vault")).unwrap();
            for (rel, bytes) in files {
                outer.write(&format!("vault/{rel}"), bytes);
            }
            Fx { outer }
        }

        fn root(&self) -> PathBuf {
            self.outer.path().join("vault")
        }

        fn options(&self) -> OpenOptions {
            OpenOptions {
                state_root: Some(self.outer.path().join("state")),
            }
        }

        fn open(&self) -> Vault {
            Vault::open(&self.root(), self.options()).unwrap()
        }

        fn read(&self, rel: &str) -> Vec<u8> {
            std::fs::read(self.root().join(rel)).unwrap()
        }

        fn exists(&self, rel: &str) -> bool {
            std::fs::symlink_metadata(self.root().join(rel)).is_ok()
        }

        fn names(&self, dir: &str) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.root().join(dir))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    fn request(path: &str, base: Option<&str>, change: Change) -> WriteRequest {
        WriteRequest {
            path: path.into(),
            base: base.map(str::to_owned),
            change,
            writer: "tester".into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: OnConflict::default(),
            tag: None,
            conflict_name: None,
        }
    }

    fn replace(path: &str, base: Option<&str>, bytes: &[u8]) -> WriteRequest {
        request(
            path,
            base,
            Change::Replace {
                bytes: bytes.to_vec(),
            },
        )
    }

    fn read_rev(vault: &Vault, path: &str) -> String {
        vault
            .read_page(&PageRef::Path(path.into()))
            .unwrap()
            .revision
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    // ---- applied, created, noop -------------------------------------------------------------

    #[test]
    fn applied_replaces_the_page_and_stores_journals_and_snapshots() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let new = b"---\nid: \"page-a\"\n---\nalpha ONE\n\nbeta two\n\ngamma three\n";
        let out = vault.write(replace("A.md", Some(&base), new));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(fx.read("A.md"), new);
        assert_eq!(out.revision.as_deref(), Some(revision_of(new).as_str()));
        assert_eq!(out.base.as_deref(), Some(base.as_str()));
        assert!(!out.noop && out.warnings.is_empty() && out.cleared.is_empty());
        // the revision of the reply is stored.
        assert_eq!(
            vault
                .read_revision(out.revision.as_ref().unwrap())
                .as_deref(),
            Some(&new[..])
        );
        // coordinated, and the refresh did not call it direct.
        assert_eq!(
            vault.class_of("A.md", out.revision.as_ref().unwrap()),
            Some(WriterClass::Coordinated)
        );
        // the replaced bytes are saved under the page's id.
        let snapshots = vault.history.snapshots("page-a").unwrap();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(vault.history.read(&snapshots[0]).unwrap(), PAGE);
        // No temp file is left behind.
        assert_eq!(fx.names(""), ["A.md"]);
    }

    #[test]
    fn a_write_that_changes_no_byte_is_a_noop_that_writes_nothing() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let before = std::fs::metadata(fx.root().join("A.md"))
            .unwrap()
            .modified()
            .unwrap();
        let out = vault.write(replace("A.md", Some(&base), PAGE));
        assert_eq!(out.outcome, Outcome::Applied);
        assert!(out.noop);
        assert_eq!(out.revision.as_deref(), Some(base.as_str()));
        assert_eq!(
            std::fs::metadata(fx.root().join("A.md"))
                .unwrap()
                .modified()
                .unwrap(),
            before
        );
        assert!(vault.history.snapshots("page-a").unwrap().is_empty());
    }

    #[test]
    fn creating_a_page_writes_its_id_and_refuses_an_existing_file() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let out = vault.write(replace("Notes/New.md", None, b"# New\n\nhello\n"));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        let written = text(&fx.read("Notes/New.md"));
        assert!(written.starts_with("---\nid: \""), "{written}");
        assert!(written.ends_with("---\n# New\n\nhello\n"), "{written}");
        let id = written.split('"').nth(1).unwrap();
        assert_eq!(id.len(), 16);
        assert_eq!(
            out.revision.as_deref(),
            Some(revision_of(written.as_bytes()).as_str())
        );
        // The index sees the new page.
        assert!(
            vault
                .resolve(&PageRef::Path("Notes/New.md".into()))
                .is_some()
        );
        // Create over an existing file.
        let again = vault.write(replace("Notes/New.md", None, b"other\n"));
        assert_eq!(again.outcome, Outcome::Rejected);
        assert_eq!(again.code, Some(RejectCode::Exists));
        assert_eq!(fx.read("Notes/New.md"), written.as_bytes());
        // A page with its id already in the bytes keeps it.
        let with_id = vault.write(replace("Own.md", None, b"---\nid: \"mine\"\n---\nx\n"));
        assert_eq!(with_id.outcome, Outcome::Applied);
        assert_eq!(fx.read("Own.md"), b"---\nid: \"mine\"\n---\nx\n");
    }

    #[test]
    fn a_page_without_an_id_gets_the_one_the_index_holds_on_its_first_write() {
        let fx = Fx::new(&[("Plain.md", b"plain one\n\nplain two\n")]);
        let mut vault = fx.open();
        let indexed = vault.resolve(&PageRef::Path("Plain.md".into())).unwrap();
        assert!(!vault.index().state.pages[&indexed].id_stored);
        let base = read_rev(&vault, "Plain.md");
        let out = vault.write(replace(
            "Plain.md",
            Some(&base),
            b"plain ONE\n\nplain two\n",
        ));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            text(&fx.read("Plain.md")),
            format!("---\nid: \"{indexed}\"\n---\nplain ONE\n\nplain two\n")
        );
    }

    // ---- merged and conflict ----------------------------------------------------------------

    #[test]
    fn a_stale_base_that_touches_other_blocks_merges() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let first = b"---\nid: \"page-a\"\n---\nalpha ONE\n\nbeta two\n\ngamma three\n";
        let a = vault.write(replace("A.md", Some(&base), first));
        assert_eq!(a.outcome, Outcome::Applied);
        let second = b"---\nid: \"page-a\"\n---\nalpha one\n\nbeta two\n\ngamma THREE\n";
        let b = vault.write(replace("A.md", Some(&base), second));
        assert_eq!(b.outcome, Outcome::Merged, "{b:?}");
        let merged = b"---\nid: \"page-a\"\n---\nalpha ONE\n\nbeta two\n\ngamma THREE\n";
        assert_eq!(fx.read("A.md"), merged);
        assert_eq!(b.against, a.revision);
        assert_eq!(b.against_class, Some(WriterClass::Coordinated));
        assert_eq!(b.revision.as_deref(), Some(revision_of(merged).as_str()));
        assert_eq!(b.base.as_deref(), Some(base.as_str()));
    }

    #[test]
    fn the_same_block_conflicts_and_the_page_is_untouched() {
        let fx = Fx::new(&[("Notes/A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "Notes/A.md");
        let ours = b"---\nid: \"page-a\"\n---\nalpha OURS\n\nbeta two\n\ngamma three\n";
        let a = vault.write(replace("Notes/A.md", Some(&base), ours));
        assert_eq!(a.outcome, Outcome::Applied);
        let theirs = b"---\nid: \"page-a\"\n---\nalpha THEIRS\n\nbeta two\n\ngamma three\n";
        let b = vault.write(replace("Notes/A.md", Some(&base), theirs));
        assert_eq!(b.outcome, Outcome::Conflict, "{b:?}");
        assert_eq!(fx.read("Notes/A.md"), ours, "the page is not changed");
        assert_eq!(b.revision, a.revision);
        assert_eq!(b.against, a.revision);
        let conflict = b.conflict.clone().unwrap();
        assert!(!conflict.base_missing);
        assert!(!conflict.regions.is_empty());
        let file = conflict.file.unwrap();
        assert!(vault_paths::is_conflict_copy(&file), "{file}");
        assert!(file.starts_with("A (conflict tester "), "{file}");
        assert_eq!(
            fx.read(&format!("Notes/{file}")),
            theirs,
            "the copy is theirs"
        );
        // The copy is stored, journaled and found beside the page.
        assert_eq!(
            vault.read_revision(&revision_of(theirs)).as_deref(),
            Some(&theirs[..])
        );
        let page = vault
            .read_page(&PageRef::Path("Notes/A.md".into()))
            .unwrap();
        assert_eq!(page.conflict_copies, std::slice::from_ref(&file));
        // A second conflict in the same second gets a numbered name.
        let again = vault.write(replace("Notes/A.md", Some(&base), theirs));
        assert_eq!(again.outcome, Outcome::Conflict);
        let second = again.conflict.unwrap().file.unwrap();
        assert_ne!(second, file);
        assert!(vault_paths::is_conflict_copy(&second));
    }

    #[test]
    fn resolves_deletes_the_named_copies_after_an_applied_write() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let a = vault.write(replace(
            "A.md",
            Some(&base),
            b"---\nid: \"page-a\"\n---\nalpha OURS\n\nbeta two\n\ngamma three\n",
        ));
        let conflict = vault.write(replace(
            "A.md",
            Some(&base),
            b"---\nid: \"page-a\"\n---\nalpha THEIRS\n\nbeta two\n\ngamma three\n",
        ));
        let copy = conflict.conflict.unwrap().file.unwrap();
        assert!(fx.exists(&copy));
        let mut resolve = replace(
            "A.md",
            a.revision.as_deref(),
            b"---\nid: \"page-a\"\n---\nalpha BOTH\n\nbeta two\n\ngamma three\n",
        );
        resolve.resolves = vec![copy.clone()];
        let out = vault.write(resolve);
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.cleared, std::slice::from_ref(&copy));
        assert!(!fx.exists(&copy));
        assert!(out.warnings.is_empty());
        assert_eq!(
            vault.class_of(&copy, &revision_of(b"anything")),
            None,
            "a deleted copy is not a revision"
        );
    }

    #[test]
    fn a_base_that_was_never_stored_is_kept_as_a_rendered_copy() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let unknown = revision_of(b"never handed out");
        let mut set = Map::new();
        set.insert("status".into(), Value::String("done".into()));
        let out = vault.write(request(
            "A.md",
            Some(&unknown),
            Change::FrontmatterPatch { set },
        ));
        assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
        let conflict = out.conflict.unwrap();
        assert!(conflict.base_missing);
        assert!(conflict.regions.is_empty());
        assert_eq!(fx.read("A.md"), PAGE);
        let copy = text(&fx.read(&conflict.file.unwrap()));
        assert_eq!(
            copy,
            "---\nstatus: \"done\"\n---\n".replace("\"done\"", "done"),
            "{copy}"
        );
        // The block-operation form is a comment per operation followed by its Markdown.
        let ops = vec![BlockOp::Append {
            target: None,
            markdown: "appended".into(),
        }];
        let out = vault.write(request("A.md", Some(&unknown), Change::BlockOps { ops }));
        let copy = text(&fx.read(&out.conflict.unwrap().file.unwrap()));
        assert_eq!(copy, "<!-- basa: append null -->\nappended\n\n");
    }

    fn patch(key: &str, value: Value) -> Change {
        let mut set = Map::new();
        set.insert(key.into(), value);
        Change::FrontmatterPatch { set }
    }

    #[test]
    fn a_patch_that_asks_for_the_base_value_after_another_write_changed_it_is_a_conflict() {
        let page = b"---\nid: \"page-a\"\nstatus: todo\nowner: me\n---\nbody\n";
        let fx = Fx::new(&[("A.md", page)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        // a first edit changes the property; a second one, built on the same base, sets it back
        let first = vault.write(request("A.md", Some(&base), patch("status", json!("done"))));
        assert_eq!(first.outcome, Outcome::Applied, "{first:?}");
        let after_first = fx.read("A.md");
        let second = vault.write(request("A.md", Some(&base), patch("status", json!("todo"))));
        assert_eq!(second.outcome, Outcome::Conflict, "{second:?}");
        let conflict = second.conflict.expect("a conflict");
        assert!(!conflict.base_missing);
        assert_eq!(conflict.regions.len(), 1, "{:?}", conflict.regions);
        let region = &conflict.regions[0];
        assert_eq!(region.unit, "frontmatter:status");
        assert_eq!(&page[region.base.0..region.base.1], b"status: todo");
        assert_eq!(
            &after_first[region.theirs.0..region.theirs.1],
            b"status: done"
        );
        assert_eq!(fx.read("A.md"), after_first, "the page is not touched");
        // the copy holds what the second edit asked for
        let copy = text(&fx.read(&conflict.file.unwrap()));
        assert!(copy.contains("status: todo"), "{copy}");

        // asking for the value the page has now is not a conflict: nothing to change
        let same = vault.write(request("A.md", Some(&base), patch("status", json!("done"))));
        assert_eq!(same.outcome, Outcome::Merged, "{same:?}");
        assert!(same.noop);
        // a patch that names a key nobody else touched merges as before
        let other = vault.write(request("A.md", Some(&base), patch("owner", json!("you"))));
        assert_eq!(other.outcome, Outcome::Merged, "{other:?}");
        let now = text(&fx.read("A.md"));
        assert!(
            now.contains("status: done") && now.contains("owner: you"),
            "{now}"
        );
        // a removal that the base already holds (the key is absent there) is dropped the same way
        let base2 = read_rev(&vault, "A.md");
        let added = vault.write(request("A.md", Some(&base2), patch("note", json!("x"))));
        assert_eq!(added.outcome, Outcome::Applied, "{added:?}");
        let removal = vault.write(request("A.md", Some(&base2), patch("note", Value::Null)));
        assert_eq!(removal.outcome, Outcome::Conflict, "{removal:?}");
    }

    #[test]
    fn a_page_deleted_since_the_read_is_a_conflict_and_is_not_recreated() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        std::fs::remove_file(fx.root().join("A.md")).unwrap();
        let new = b"---\nid: \"page-a\"\n---\nalpha ONE\n\nbeta two\n\ngamma three\n";
        let out = vault.write(replace("A.md", Some(&base), new));
        assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
        assert_eq!(out.revision, None);
        assert!(!fx.exists("A.md"));
        let file = out.conflict.unwrap().file.unwrap();
        assert_eq!(fx.read(&file), new);
        // Absent and not stored: rejected `not_found`.
        let out = vault.write(replace("A.md", Some(&revision_of(b"zzz")), new));
        assert_eq!(out.outcome, Outcome::Rejected);
        assert_eq!(out.code, Some(RejectCode::NotFound));
        assert!(!fx.exists("A.md"));
    }

    #[test]
    fn repeated_identical_blocks_make_an_ambiguous_conflict_without_regions() {
        let base = b"---\nid: \"log\"\n---\n# Log\n\nsame line\n\nsame line\n\nsame line\n";
        let fx = Fx::new(&[("Log.md", base)]);
        let mut vault = fx.open();
        let rev = read_rev(&vault, "Log.md");
        let ours =
            b"---\nid: \"log\"\n---\n# Log\n\nsame line\n\nsame line\n\nsame line\n\nsame line\n";
        assert_eq!(
            vault.write(replace("Log.md", Some(&rev), ours)).outcome,
            Outcome::Applied
        );
        let theirs = b"---\nid: \"log\"\n---\n# Log\n\nsame line\n\nchanged line\n\nsame line\n";
        let out = vault.write(replace("Log.md", Some(&rev), theirs));
        assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
        assert_eq!(
            out.detail.as_ref().and_then(|d| d["reason"].as_str()),
            Some("ambiguous_alignment")
        );
        let conflict = out.conflict.unwrap();
        assert!(conflict.regions.is_empty() && !conflict.base_missing);
        assert_eq!(fx.read("Log.md"), ours);
        assert_eq!(fx.read(&conflict.file.unwrap()), theirs);
    }

    #[test]
    fn a_region_over_a_group_names_the_block_indexes_of_read_page() {
        // `- plain` and `- [ ] task` are two blocks (bulletList, taskList) of one group span.
        let base: &[u8] = b"---\nid: \"g\"\n---\n# G\n\n- plain\n- [ ] task\n\nafter\n";
        let fx = Fx::new(&[("G.md", base)]);
        let mut vault = fx.open();
        let rev = read_rev(&vault, "G.md");
        let page = vault.read_page(&PageRef::Path("G.md".into())).unwrap().page;
        assert_eq!(
            unit_blocks(&page),
            [(0, 1), (1, 3), (3, 4)],
            "{:?}",
            page.spans
        );
        let first = b"---\nid: \"g\"\n---\n# G\n\n- plain edited\n- [ ] task\n\nafter\n";
        assert_eq!(
            vault.write(replace("G.md", Some(&rev), first)).outcome,
            Outcome::Applied
        );
        let second = b"---\nid: \"g\"\n---\n# G\n\n- plain\n- [ ] task edited\n\nafter\n";
        let out = vault.write(replace("G.md", Some(&rev), second));
        assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
        let regions = out.conflict.unwrap().regions;
        assert_eq!(regions.len(), 1, "{regions:?}");
        assert_eq!(regions[0].unit, "blocks");
        assert_eq!(
            regions[0].base,
            (1, 3),
            "the region covers both blocks of the group"
        );
        assert_eq!(regions[0].ours, (1, 3));
        assert_eq!(regions[0].theirs, (1, 3));
    }

    #[test]
    fn block_operations_are_applied_to_the_base_and_a_bad_address_is_rejected() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let ops = vec![BlockOp::Append {
            target: None,
            markdown: "delta four".into(),
        }];
        let out = vault.write(request("A.md", Some(&base), Change::BlockOps { ops }));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.results.len(), 1);
        assert_eq!(
            text(&fx.read("A.md")),
            "---\nid: \"page-a\"\n---\nalpha one\n\nbeta two\n\ngamma three\n\ndelta four\n"
        );
        let now = out.revision.unwrap();
        let ops = vec![BlockOp::Delete {
            target: basa_core::ops::Address::HeadingPath {
                heading_path: vec!["No such heading".into()],
                index: Some(0),
                occurrence: None,
            },
        }];
        let bad = vault.write(request("A.md", Some(&now), Change::BlockOps { ops }));
        assert_eq!(bad.outcome, Outcome::Rejected, "{bad:?}");
        assert_eq!(bad.code, Some(RejectCode::Address));
        assert_eq!(bad.revision.as_deref(), Some(now.as_str()));
        assert_eq!(fx.names(""), ["A.md"], "a rejection leaves no copy");
    }

    // ---- rejections ------------------------------------------------------------------------

    fn assert_rejected(out: &WriteOutcome, code: RejectCode, reason: &str) {
        assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
        assert_eq!(out.code, Some(code), "{out:?}");
        assert_eq!(
            out.detail.as_ref().and_then(|d| d["reason"].as_str()),
            Some(reason),
            "{out:?}"
        );
    }

    #[test]
    fn requests_that_are_not_well_formed_are_rejected_before_anything_is_read() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let mut bad_writer = replace("A.md", Some(&base), PAGE);
        bad_writer.writer = "has space".into();
        assert_rejected(&vault.write(bad_writer), RejectCode::Invalid, "bad_writer");
        for path in [
            "../Out.md",
            "/abs.md",
            "A.txt",
            ".hidden/x.md",
            ".trash/x.md",
            "A (conflict bob 2026-11-12 093015).md",
        ] {
            assert_rejected(
                &vault.write(replace(path, None, b"x\n")),
                RejectCode::Invalid,
                "bad_path",
            );
        }
        assert_rejected(
            &vault.write(replace("A.md", Some("abc"), PAGE)),
            RejectCode::Invalid,
            "bad_revision",
        );
        let mut set = Map::new();
        set.insert("id".into(), Value::String("other".into()));
        assert_rejected(
            &vault.write(request(
                "A.md",
                Some(&base),
                Change::FrontmatterPatch { set },
            )),
            RejectCode::Invalid,
            "managed_key",
        );
        assert_rejected(
            &vault.write(request("A.md", None, Change::Trash)),
            RejectCode::Invalid,
            "base_required",
        );
        assert_rejected(
            &vault.write(request(
                "A.md",
                Some(&base),
                Change::BlockOps { ops: vec![] },
            )),
            RejectCode::Invalid,
            "empty_ops",
        );
        let mut resolves = replace("A.md", Some(&base), PAGE);
        resolves.resolves = vec!["B (conflict bob 2026-11-12 093015).md".into()];
        assert_rejected(&vault.write(resolves), RejectCode::Invalid, "bad_resolves");
        // A change of the page's id in the incoming version.
        let renamed = b"---\nid: \"other\"\n---\nalpha one\n\nbeta two\n\ngamma three\n";
        assert_rejected(
            &vault.write(replace("A.md", Some(&base), renamed)),
            RejectCode::Invalid,
            "managed_key",
        );
        assert_eq!(fx.read("A.md"), PAGE);
        assert_eq!(fx.names(""), ["A.md"], "a rejection writes no file");
    }

    // ---- a page under .trash/ (sync only) ---------------------------------------------------

    const OLD: &[u8] = b"---\nid: \"old\"\n---\nalpha one\n\nbeta two\n\ngamma three\n";

    #[test]
    fn only_write_in_trash_writes_a_page_under_the_trash() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        assert_rejected(
            &vault.write(replace(".trash/Old.md", None, OLD)),
            RejectCode::Invalid,
            "bad_path",
        );
        assert!(!fx.exists(".trash"), "the refused write made nothing");

        let out = vault.write_in_trash(replace(".trash/Old.md", None, OLD));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, ".trash/Old.md");
        assert_eq!(fx.read(".trash/Old.md"), OLD);
        assert_eq!(
            fx.names(".trash"),
            ["Old.md"],
            "no side effect: no copy, no renamed page"
        );
        assert_eq!(fx.names(""), [".trash", "A.md"]);
        // the base store holds the revision and the index sees the page
        assert_eq!(out.revision.as_deref(), Some(revision_of(OLD).as_str()));
        assert!(vault.read_revision(&revision_of(OLD)).is_some());
        assert_eq!(read_rev(&vault, ".trash/Old.md"), revision_of(OLD));

        // a replacement that names its base
        let newer = b"---\nid: \"old\"\n---\nalpha ONE\n\nbeta two\n\ngamma three\n";
        let out = vault.write_in_trash(replace(".trash/Old.md", Some(&revision_of(OLD)), newer));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(fx.read(".trash/Old.md"), newer);
        // in a folder of the trash, created on the way
        let deep: &[u8] = b"---\nid: \"deep\"\n---\ndeep\n";
        let out = vault.write_in_trash(replace(".trash/Folder/Deep.md", None, deep));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(fx.read(".trash/Folder/Deep.md"), deep);
    }

    #[test]
    fn write_in_trash_merges_rejects_and_copies_like_any_write() {
        let fx = Fx::new(&[(".trash/Old.md", OLD)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, ".trash/Old.md");
        // the base store knows the file only once a write has stored it
        assert!(
            vault
                .write_in_trash(replace(".trash/Old.md", Some(&base), OLD))
                .noop
        );
        // an edit outside the vault, then a write built on the base: different blocks merge
        let outside = b"---\nid: \"old\"\n---\nalpha one\n\nbeta two\n\ngamma OUTSIDE\n";
        fx.outer.write("vault/.trash/Old.md", outside);
        let incoming = b"---\nid: \"old\"\n---\nalpha INCOMING\n\nbeta two\n\ngamma three\n";
        let out = vault.write_in_trash(replace(".trash/Old.md", Some(&base), incoming));
        assert_eq!(out.outcome, Outcome::Merged, "{out:?}");
        assert_eq!(
            text(&fx.read(".trash/Old.md")),
            "---\nid: \"old\"\n---\nalpha INCOMING\n\nbeta two\n\ngamma OUTSIDE\n"
        );

        // the same block on both sides: `Reject` changes nothing and says conflict
        let current = fx.read(".trash/Old.md");
        let clash = b"---\nid: \"old\"\n---\nalpha THEIRS\n\nbeta two\n\ngamma three\n";
        let mut reject = replace(".trash/Old.md", Some(&base), clash);
        reject.on_conflict = OnConflict::Reject;
        let out = vault.write_in_trash(reject);
        assert_rejected(&out, RejectCode::Conflict, "conflict");
        assert_eq!(fx.read(".trash/Old.md"), current);
        assert_eq!(fx.names(".trash"), ["Old.md"], "a rejection writes no copy");

        // `Copy` writes the named copy beside the page, inside the trash
        let mut copy = replace(".trash/Old.md", Some(&base), clash);
        copy.conflict_name = Some("Old (conflict sync 2026-11-14 100000).md".into());
        let out = vault.write_in_trash(copy);
        assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
        assert_eq!(fx.read(".trash/Old.md"), current);
        assert_eq!(
            fx.read(".trash/Old (conflict sync 2026-11-14 100000).md"),
            clash
        );
    }

    #[test]
    fn write_in_trash_refuses_what_is_not_a_whole_page_in_the_trash() {
        let fx = Fx::new(&[(".trash/Old.md", OLD), ("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, ".trash/Old.md");
        for path in [
            "A.md",
            "Folder/B.md",
            ".hidden/x.md",
            ".trash/.hidden/x.md",
            ".trash/Old.txt",
            "../Out.md",
        ] {
            assert_rejected(
                &vault.write_in_trash(replace(path, None, b"x\n")),
                RejectCode::Invalid,
                "bad_path",
            );
        }
        for change in [
            Change::Trash,
            Change::Restore {
                revision: base.clone(),
            },
            Change::BlockOps { ops: vec![] },
            Change::FrontmatterPatch { set: Map::new() },
        ] {
            assert_rejected(
                &vault.write_in_trash(request(".trash/Old.md", Some(&base), change)),
                RejectCode::Invalid,
                "bad_change",
            );
        }
        assert_eq!(fx.read(".trash/Old.md"), OLD);
        assert_eq!(fx.read("A.md"), PAGE);
        assert_eq!(fx.names(".trash"), ["Old.md"]);
    }

    #[test]
    fn a_sync_adopt_stores_the_hub_s_bytes_and_takes_the_hub_s_id() {
        // the bytes are the hub's file. A write would add this vault's id to a page without one,
        // and would refuse an `id:` other than the index's; an adopt does neither.
        let fx = Fx::new(&[("Plain.md", b"plain\n")]);
        let mut vault = fx.open();
        let out = vault.sync_adopt_page(replace("New.md", None, b"new\n"));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            fx.read("New.md"),
            b"new\n",
            "no id of this vault's was added"
        );

        let lazy = vault.resolve(&PageRef::Path("Plain.md".into())).unwrap();
        let base = read_rev(&vault, "Plain.md");
        let hub: &[u8] = b"---\nid: \"hubid\"\n---\nplain\n";
        assert_rejected(
            &vault.write(replace("Plain.md", Some(&base), hub)),
            RejectCode::Invalid,
            "managed_key",
        );
        let out = vault.sync_adopt_page(replace("Plain.md", Some(&base), hub));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(fx.read("Plain.md"), hub);
        assert_ne!(lazy, "hubid");
        assert_eq!(
            vault.resolve(&PageRef::Path("Plain.md".into())).unwrap(),
            "hubid",
            "the file's id won"
        );

        let out = vault.sync_adopt_page(replace(".trash/Gone.md", None, b"gone\n"));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(fx.read(".trash/Gone.md"), b"gone\n");
    }

    #[test]
    fn write_lazy_ids_writes_the_index_id_into_every_page_file_without_one() {
        let fx = Fx::new(&[
            ("Plain.md", b"plain\n"),
            ("Plain (conflict mac 2026-11-14 100000).md", b"copy\n"),
            ("Stored.md", b"---\nid: \"kept\"\n---\nx\n"),
            (".trash/Old.md", b"old\n"),
            ("Folder/Child.md", b"---\nid: \"child\"\n---\nc\n"),
        ]);
        let mut vault = fx.open();
        let plain = vault.resolve(&PageRef::Path("Plain.md".into())).unwrap();
        let outcomes = vault.write_lazy_ids("hub");
        assert_eq!(outcomes.len(), 2, "{outcomes:?}");
        assert!(
            outcomes
                .iter()
                .all(|o| o.outcome == Outcome::Applied && !o.noop),
            "{outcomes:?}"
        );
        assert_eq!(
            text(&fx.read("Plain.md")),
            format!("---\nid: \"{plain}\"\n---\nplain\n")
        );
        assert!(text(&fx.read(".trash/Old.md")).starts_with("---\nid: \""));
        assert_eq!(fx.read("Stored.md"), b"---\nid: \"kept\"\n---\nx\n");
        assert_eq!(
            fx.read("Plain (conflict mac 2026-11-14 100000).md"),
            b"copy\n",
            "a conflict copy is opaque (D25)"
        );
        assert!(
            !fx.exists("Folder.md"),
            "a folder-only page gets no file (ID-5)"
        );
        assert!(
            vault.write_lazy_ids("hub").is_empty(),
            "every page file now holds its id"
        );
    }

    #[test]
    fn input_over_the_limit_is_rejected_without_touching_the_page() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let ops = vec![BlockOp::Append {
            target: None,
            markdown: "x".repeat(MAX_INPUT_BYTES + 1),
        }];
        let out = vault.write(request("A.md", Some(&base), Change::BlockOps { ops }));
        assert_rejected(&out, RejectCode::OverLimit, "input_too_large");
        let detail = out.detail.unwrap();
        assert_eq!(detail["argument"], "ops[0].markdown");
        assert_eq!(detail["limit_bytes"], MAX_INPUT_BYTES);
        let big = vec![b'y'; MAX_PAGE_BYTES + 1];
        let out = vault.write(replace("A.md", Some(&base), &big));
        assert_rejected(&out, RejectCode::OverLimit, "file_too_large");
        assert_eq!(fx.read("A.md"), PAGE);
    }

    #[test]
    fn a_read_only_page_refuses_every_write() {
        let invalid: &[u8] = b"---\nid: \"bad\"\n---\ncaf\xE9 \xFF\n";
        let fx = Fx::new(&[("Bad.md", invalid)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "Bad.md");
        for change in [
            Change::Replace {
                bytes: b"x\n".to_vec(),
            },
            Change::Trash,
            Change::FrontmatterPatch { set: Map::new() },
        ] {
            let out = vault.write(request("Bad.md", Some(&base), change));
            assert_rejected(&out, RejectCode::ReadOnly, "invalid_utf8");
            assert_eq!(out.revision.as_deref(), Some(base.as_str()));
        }
        assert_eq!(fx.read("Bad.md"), invalid);
        assert!(!fx.exists(".trash"));
    }

    #[test]
    fn a_result_over_the_page_limit_is_rejected_and_a_page_over_it_is_read_only() {
        let big = vec![b'z'; MAX_PAGE_BYTES + 10];
        let fx = Fx::new(&[("Big.md", &big)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "Big.md");
        let out = vault.write(replace("Big.md", Some(&base), b"small\n"));
        assert_rejected(&out, RejectCode::ReadOnly, "over_limit");
        assert_eq!(fx.read("Big.md"), big);
    }

    #[test]
    fn a_failed_snapshot_rejects_the_write_and_changes_no_file() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        // `history` is a file, so no snapshot directory can be made (reject, change nothing).
        std::fs::write(vault.state_dir().join("history"), b"in the way").unwrap();
        let out = vault.write(replace(
            "A.md",
            Some(&base),
            b"---\nid: \"page-a\"\n---\nchanged\n",
        ));
        assert_rejected(&out, RejectCode::Io, "history");
        assert_eq!(out.revision.as_deref(), Some(base.as_str()));
        assert_eq!(fx.read("A.md"), PAGE);
        assert_eq!(fx.names(""), ["A.md"]);
    }

    #[test]
    fn a_missing_state_directory_is_rejected_with_io() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        std::fs::remove_dir_all(vault.state_dir()).unwrap();
        let out = vault.write(replace(
            "A.md",
            Some(&base),
            b"---\nid: \"page-a\"\n---\nx\n",
        ));
        assert_rejected(&out, RejectCode::Io, "state_dir");
        assert_eq!(fx.read("A.md"), PAGE);
    }

    #[test]
    fn a_lock_held_elsewhere_times_out_as_lock_timeout() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let root = fx.root();
        let (held, release) = std::sync::mpsc::channel::<()>();
        let (locked, wait_locked) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            let guard = LockGuard::acquire(&root).unwrap();
            locked.send(()).unwrap();
            let _ = release.recv();
            drop(guard);
        });
        wait_locked.recv().unwrap();
        let started = std::time::Instant::now();
        let out = vault.write(replace(
            "A.md",
            Some(&base),
            b"---\nid: \"page-a\"\n---\nx\n",
        ));
        assert!(
            started.elapsed() >= Duration::from_secs(9),
            "{:?}",
            started.elapsed()
        );
        assert_rejected(&out, RejectCode::LockTimeout, "lock_timeout");
        assert_eq!(out.revision, None, "the call never read the file");
        assert_eq!(fx.read("A.md"), PAGE);
        held.send(()).unwrap();
        holder.join().unwrap();
    }

    // ---- identity (DUP step 5) ---------------------------------------------------------

    fn duplicate_fixture() -> Fx {
        let fx = Fx::new(&[
            ("A.md", b"---\nid: \"dup1\"\n---\noriginal\n"),
            ("A copy.md", b"---\nid: \"dup1\"\n---\ncopy\n"),
        ]);
        let set = |name: &str, secs: u64| {
            let file = std::fs::File::options()
                .write(true)
                .open(fx.root().join(name))
                .unwrap();
            file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs))
                .unwrap();
        };
        set("A.md", 1000);
        set("A copy.md", 2000);
        fx
    }

    #[test]
    fn a_duplicate_is_repaired_by_the_next_write_of_the_copy_only() {
        let fx = duplicate_fixture();
        let mut vault = fx.open();
        let copy_id = vault.resolve(&PageRef::Path("A copy.md".into())).unwrap();
        assert_ne!(copy_id, "dup1");
        let keeper_before = fx.read("A.md");
        let base = read_rev(&vault, "A copy.md");
        let out = vault.write(replace(
            "A copy.md",
            Some(&base),
            b"---\nid: \"dup1\"\n---\nEdited copy.\n",
        ));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            text(&fx.read("A copy.md")),
            format!("---\nid: \"{copy_id}\"\n---\nEdited copy.\n")
        );
        assert_eq!(fx.read("A.md"), keeper_before);
        let reopened = fx.open();
        assert!(
            !reopened
                .reports()
                .iter()
                .any(|r| matches!(r, Report::DuplicateId { .. }))
        );
        assert_eq!(
            reopened
                .resolve(&PageRef::Path("A copy.md".into()))
                .as_deref(),
            Some(copy_id.as_str())
        );
    }

    #[test]
    fn a_duplicate_is_still_repaired_when_the_write_comes_from_a_later_process() {
        let fx = duplicate_fixture();
        let first = fx.open();
        let copy_id = first.resolve(&PageRef::Path("A copy.md".into())).unwrap();
        drop(first);
        // A second open reads the saved path index: the duplicate is no longer reported, but the
        // index still holds the id it assigned and the value it replaces (DUP step 5).
        let mut vault = fx.open();
        assert!(
            !vault
                .reports()
                .iter()
                .any(|r| matches!(r, Report::DuplicateId { .. }))
        );
        let base = read_rev(&vault, "A copy.md");
        let out = vault.write(replace(
            "A copy.md",
            Some(&base),
            b"---\nid: dup1\n---\nEdited copy.\n",
        ));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            text(&fx.read("A copy.md")),
            format!("---\nid: \"{copy_id}\"\n---\nEdited copy.\n")
        );
    }

    #[test]
    fn a_page_whose_id_changed_meanwhile_keeps_it() {
        let fx = duplicate_fixture();
        let mut vault = fx.open();
        let before = read_rev(&vault, "A copy.md");
        // Another program gave the copy a valid unique id after this process indexed it.
        std::fs::write(
            fx.root().join("A copy.md"),
            b"---\nid: \"chosen\"\n---\ncopy\n",
        )
        .unwrap();
        let out = vault.write(replace(
            "A copy.md",
            Some(&before),
            b"---\nid: \"dup1\"\n---\nEdited copy.\n",
        ));
        // Applied to the stale base the incoming version carries the old id, but the file now has
        // `chosen`: the merge keeps ours' id and the identity step leaves it alone.
        assert_eq!(out.outcome, Outcome::Merged, "{out:?}");
        assert!(text(&fx.read("A copy.md")).starts_with("---\nid: \"chosen\"\n---\n"));
    }

    // ---- warnings after the commit point (R2) ----------------------------------------------

    #[test]
    fn a_failed_directory_sync_is_a_warning_on_a_write_that_happened() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let new = b"---\nid: \"page-a\"\n---\nalpha ONE\n\nbeta two\n\ngamma three\n";
        let out = with_fault(Fault::DirSync, || {
            vault.write(replace("A.md", Some(&base), new))
        });
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.warnings, ["dir_sync"]);
        assert_eq!(fx.read("A.md"), new);
        assert_eq!(out.revision.as_deref(), Some(revision_of(new).as_str()));
    }

    #[test]
    fn a_missing_journal_commit_is_a_warning_and_reads_as_direct_elsewhere() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let new = b"---\nid: \"page-a\"\n---\nalpha ONE\n\nbeta two\n\ngamma three\n";
        let out = with_fault(Fault::JournalCommit, || {
            vault.write(replace("A.md", Some(&base), new))
        });
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.warnings, ["journal"]);
        assert_eq!(fx.read("A.md"), new);
        // Only the intent line exists, which proves nothing.
        assert_eq!(
            vault.class_of("A.md", out.revision.as_ref().unwrap()),
            Some(WriterClass::Direct)
        );
    }

    #[test]
    fn a_failed_history_prune_is_a_warning() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let out = with_fault(Fault::HistoryPrune, || {
            vault.write(replace(
                "A.md",
                Some(&base),
                b"---\nid: \"page-a\"\n---\nx\n",
            ))
        });
        assert_eq!(out.outcome, Outcome::Applied);
        assert_eq!(out.warnings, ["history"]);
    }

    #[test]
    fn a_copy_that_cannot_be_deleted_stays_and_is_a_cleanup_warning() {
        let copy = "A (conflict bob 2026-11-12 093015).md";
        let fx = Fx::new(&[("A.md", PAGE), (&format!("{copy}/inner.txt"), b"x")]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let mut request = replace("A.md", Some(&base), b"---\nid: \"page-a\"\n---\nx\n");
        request.resolves = vec![copy.into()];
        let out = vault.write(request);
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.warnings, ["cleanup"]);
        assert!(
            out.cleared.is_empty(),
            "cleared lists only what was deleted"
        );
        assert!(fx.exists(copy));
    }

    #[test]
    fn a_stale_temp_file_beside_the_target_is_removed_and_a_fresh_one_is_not() {
        let fx = Fx::new(&[
            ("A.md", PAGE),
            (".basa-tmp-0123456789ab", b"old"),
            (".basa-tmp-ba9876543210", b"new"),
        ]);
        let old = std::fs::File::options()
            .write(true)
            .open(fx.root().join(".basa-tmp-0123456789ab"))
            .unwrap();
        old.set_modified(SystemTime::now() - Duration::from_hours(2))
            .unwrap();
        drop(old);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let out = vault.write(replace(
            "A.md",
            Some(&base),
            b"---\nid: \"page-a\"\n---\nx\n",
        ));
        assert_eq!(out.outcome, Outcome::Applied);
        assert!(out.warnings.is_empty());
        assert!(!fx.exists(".basa-tmp-0123456789ab"));
        assert!(fx.exists(".basa-tmp-ba9876543210"));
    }

    // ---- restore ------------------------------------------------------------------------

    #[test]
    fn a_restore_writes_a_snapshot_back_and_always_keeps_the_current_version() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let first = read_rev(&vault, "A.md");
        let edited = b"---
id: \"page-a\"\n---\nedited\n";
        let a = vault.write(replace("A.md", Some(&first), edited));
        let current = a.revision.unwrap();
        // The pre-image of the first write is in history; the second restore snapshot is `Always`.
        let out = vault.write(request(
            "A.md",
            Some(&current),
            Change::Restore {
                revision: first.clone(),
            },
        ));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(fx.read("A.md"), PAGE);
        let kept: Vec<Vec<u8>> = vault
            .history
            .snapshots("page-a")
            .unwrap()
            .iter()
            .map(|s| vault.history.read(s).unwrap())
            .collect();
        assert_eq!(
            kept,
            [PAGE.to_vec(), edited.to_vec()],
            "the version replaced by the restore is kept"
        );
        let missing = vault.write(request(
            "A.md",
            out.revision.as_deref(),
            Change::Restore {
                revision: revision_of(b"no such version"),
            },
        ));
        assert_rejected(&missing, RejectCode::NotFound, "revision");
    }

    // ---- trash ------------------------------------------------------------------------------

    #[test]
    fn trash_moves_the_page_its_folder_and_its_copies_and_keeps_the_bytes() {
        let copy = "A (conflict bob 2026-11-12 093015).md";
        let fx = Fx::new(&[
            ("A.md", PAGE),
            ("A/Child.md", b"child\n"),
            (copy, b"theirs\n"),
            ("B.md", b"b\n"),
        ]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let out = vault.write(request("A.md", Some(&base), Change::Trash));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, ".trash/A.md");
        assert_eq!(out.revision.as_deref(), Some(base.as_str()));
        assert_eq!(fx.read(".trash/A.md"), PAGE);
        assert_eq!(fx.read(".trash/A/Child.md"), b"child\n");
        assert_eq!(fx.read(&format!(".trash/{copy}")), b"theirs\n");
        assert_eq!(fx.names(""), [".trash", "B.md"]);
        // two changes, deleted at the old path and created at the new one.
        assert_eq!(
            vault.class_of("A.md", &base),
            None,
            "the old path holds no such revision"
        );
        assert_eq!(
            vault.journal.class_of("A.md", None).unwrap(),
            Some(WriterClass::Coordinated)
        );
        assert_eq!(
            vault.journal.class_of(".trash/A.md", Some(&base)).unwrap(),
            Some(WriterClass::Coordinated)
        );
        // Trashing an absent page is `not_found`; a second page of the same name is numbered.
        let again = vault.write(request("A.md", Some(&base), Change::Trash));
        assert_rejected(&again, RejectCode::NotFound, "page");
        let created = vault.write(replace("A.md", None, b"new a\n"));
        assert_eq!(created.outcome, Outcome::Applied);
        let rev = created.revision.unwrap();
        let second = vault.write(request("A.md", Some(&rev), Change::Trash));
        assert_eq!(second.path, ".trash/A 2.md");
    }

    #[test]
    fn a_stale_trash_is_a_conflict_without_a_copy_and_moves_nothing() {
        let fx = Fx::new(&[("A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "A.md");
        let newer = b"---\nid: \"page-a\"\n---\nchanged\n";
        let a = vault.write(replace("A.md", Some(&base), newer));
        let out = vault.write(request("A.md", Some(&base), Change::Trash));
        assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
        let conflict = out.conflict.unwrap();
        assert_eq!(conflict.file, None);
        assert!(!conflict.base_missing && conflict.regions.is_empty());
        assert_eq!(out.revision, a.revision);
        assert_eq!(out.against, a.revision);
        assert_eq!(fx.read("A.md"), newer);
        assert_eq!(fx.names(""), ["A.md"]);
    }

    // ---- on_conflict, conflict_name, tag -----------------------------------------------

    const OURS: &[u8] = b"---\nid: \"page-a\"\n---\nalpha OURS\n\nbeta two\n\ngamma three\n";
    const THEIRS: &[u8] = b"---\nid: \"page-a\"\n---\nalpha THEIRS\n\nbeta two\n\ngamma three\n";

    /// A page that `OURS` replaced, and the stale base a second writer still holds.
    fn diverged(fx: &Fx) -> (Vault, String, WriteOutcome) {
        let mut vault = fx.open();
        let base = read_rev(&vault, "Notes/A.md");
        let a = vault.write(replace("Notes/A.md", Some(&base), OURS));
        assert_eq!(a.outcome, Outcome::Applied, "{a:?}");
        (vault, base, a)
    }

    fn journal_text(vault: &Vault) -> String {
        std::fs::read_dir(vault.state_dir().join("journal"))
            .unwrap()
            .flatten()
            .map(|e| std::fs::read_to_string(e.path()).unwrap())
            .collect()
    }

    #[test]
    fn reject_writes_no_copy_and_changes_nothing() {
        let fx = Fx::new(&[("Notes/A.md", PAGE)]);
        let (mut vault, base, a) = diverged(&fx);
        let journal_before = journal_text(&vault);
        let mut req = replace("Notes/A.md", Some(&base), THEIRS);
        req.on_conflict = OnConflict::Reject;
        req.tag = Some("dev:1".into());
        let out = vault.write(req);
        assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
        assert_eq!(out.code, Some(RejectCode::Conflict));
        assert_eq!(out.detail.as_ref().unwrap()["reason"], "conflict");
        assert!(out.conflict.is_none(), "no copy is reported");
        assert_eq!(out.revision, a.revision);
        assert_eq!(out.base.as_deref(), Some(base.as_str()));
        assert_eq!(fx.read("Notes/A.md"), OURS, "the page is not changed");
        assert_eq!(
            fx.names("Notes"),
            ["A.md"],
            "no conflict copy, no temp file"
        );
        assert_eq!(
            journal_text(&vault),
            journal_before,
            "nothing was journaled"
        );
        assert!(vault.journal.intents_with_op("dev:1").unwrap().is_empty());
        // The same request in `Copy` mode does write the copy: the mode is what differs.
        let copy = vault.write(replace("Notes/A.md", Some(&base), THEIRS));
        assert_eq!(copy.outcome, Outcome::Conflict);
        assert_eq!(fx.names("Notes").len(), 2);
    }

    #[test]
    fn reject_covers_a_stale_trash_and_a_page_deleted_since_the_read() {
        let fx = Fx::new(&[("Notes/A.md", PAGE)]);
        let (mut vault, base, _) = diverged(&fx);
        let mut trash = request("Notes/A.md", Some(&base), Change::Trash);
        trash.on_conflict = OnConflict::Reject;
        let out = vault.write(trash);
        assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
        assert_eq!(out.code, Some(RejectCode::Conflict));
        assert_eq!(fx.read("Notes/A.md"), OURS);
        assert!(!fx.exists(".trash"));

        std::fs::remove_file(fx.root().join("Notes/A.md")).unwrap();
        let mut late = replace("Notes/A.md", Some(&base), THEIRS);
        late.on_conflict = OnConflict::Reject;
        let out = vault.write(late);
        assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
        assert_eq!(out.code, Some(RejectCode::Conflict));
        assert_eq!(out.detail.as_ref().unwrap()["why"], "deleted");
        assert!(fx.names("Notes").is_empty());
    }

    #[test]
    fn a_clean_write_is_unaffected_by_reject() {
        let fx = Fx::new(&[("Notes/A.md", PAGE)]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "Notes/A.md");
        let mut req = replace("Notes/A.md", Some(&base), OURS);
        req.on_conflict = OnConflict::Reject;
        assert_eq!(vault.write(req).outcome, Outcome::Applied);
        assert_eq!(fx.read("Notes/A.md"), OURS);
    }

    #[test]
    fn conflict_name_is_used_exactly() {
        let fx = Fx::new(&[("Notes/A.md", PAGE)]);
        let (mut vault, base, _) = diverged(&fx);
        let name = "A (conflict hub 2026-11-14 101500).md";
        let mut req = replace("Notes/A.md", Some(&base), THEIRS);
        req.conflict_name = Some(name.into());
        let out = vault.write(req);
        assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
        assert_eq!(out.conflict.unwrap().file.as_deref(), Some(name));
        assert_eq!(fx.read(&format!("Notes/{name}")), THEIRS);
        assert_eq!(fx.names("Notes"), [name, "A.md"]);

        // The name is never altered: a taken name is a rejection, and nothing changes.
        let mut again = replace("Notes/A.md", Some(&base), THEIRS);
        again.conflict_name = Some(name.into());
        let out = vault.write(again);
        assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
        assert_eq!(out.code, Some(RejectCode::Exists));
        assert_eq!(fx.names("Notes"), [name, "A.md"]);

        // A name that is not a conflict copy of this page is invalid.
        for bad in [
            "Other (conflict hub 2026-11-14 101500).md",
            "A.md",
            "../A (conflict hub 2026-11-14 101500).md",
        ] {
            let mut req = replace("Notes/A.md", Some(&base), THEIRS);
            req.conflict_name = Some(bad.into());
            assert_rejected(&vault.write(req), RejectCode::Invalid, "bad_conflict_name");
        }
    }

    #[test]
    fn the_tag_is_the_op_of_the_intent_and_the_commit_line_of_every_change() {
        let fx = Fx::new(&[("Notes/A.md", PAGE), ("Notes/B.md", b"b\n")]);
        let mut vault = fx.open();
        let base = read_rev(&vault, "Notes/A.md");

        // An applied write: one change, both phases tagged.
        let mut req = replace("Notes/A.md", Some(&base), OURS);
        req.tag = Some("dev:7".into());
        let a = vault.write(req);
        assert_eq!(a.outcome, Outcome::Applied, "{a:?}");
        let commits = vault.journal.commits_with_op("dev:7").unwrap();
        let intents = vault.journal.intents_with_op("dev:7").unwrap();
        assert_eq!(commits.len(), 1, "{commits:?}");
        assert_eq!(intents.len(), 1, "{intents:?}");
        assert_eq!(commits[0].path, "Notes/A.md");
        assert_eq!(commits[0].new, a.revision);
        assert_eq!(commits[0].old.as_deref(), Some(base.as_str()));
        assert_eq!(commits[0].phase, crate::journal::Phase::Commit);
        assert_eq!(intents[0].phase, crate::journal::Phase::Intent);
        assert_eq!(intents[0].path, "Notes/A.md");
        assert_eq!(intents[0].new, a.revision);

        // The raw lines carry `"op"`; the lines of an untagged write have no such key.
        let raw = journal_text(&vault);
        let tagged: Vec<&str> = raw
            .lines()
            .filter(|l| l.contains("\"op\":\"dev:7\""))
            .collect();
        assert_eq!(tagged.len(), 2, "{raw}");
        assert!(tagged.iter().any(|l| l.contains("\"phase\":\"intent\"")));
        assert!(tagged.iter().any(|l| l.contains("\"phase\":\"commit\"")));

        let b_base = read_rev(&vault, "Notes/B.md");
        let untagged = vault.write(replace("Notes/B.md", Some(&b_base), b"b2\n"));
        assert_eq!(untagged.outcome, Outcome::Applied);
        let raw = journal_text(&vault);
        let b_lines: Vec<&str> = raw.lines().filter(|l| l.contains("Notes/B.md")).collect();
        assert_eq!(b_lines.len(), 2);
        assert!(b_lines.iter().all(|l| !l.contains("\"op\"")));

        // A conflicting tagged write: the copy's two lines carry the tag too.
        let mut stale = replace("Notes/A.md", Some(&base), THEIRS);
        stale.tag = Some("dev:8".into());
        let c = vault.write(stale);
        assert_eq!(c.outcome, Outcome::Conflict, "{c:?}");
        let copy = c.conflict.unwrap().file.unwrap();
        for lines in [
            vault.journal.commits_with_op("dev:8").unwrap(),
            vault.journal.intents_with_op("dev:8").unwrap(),
        ] {
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert_eq!(lines[0].path, format!("Notes/{copy}"));
            assert_eq!(lines[0].kind, crate::journal::Kind::ConflictCopy);
        }
        assert!(vault.journal.commits_with_op("dev:9").unwrap().is_empty());
    }

    // ---- today ------------------------------------------------------------------------------

    #[test]
    fn today_creates_the_journal_and_the_note_once() {
        let fx = Fx::new(&[("Other.md", b"x\n")]);
        let mut vault = fx.open();
        let first = vault.today("2026-11-12", "tester").unwrap();
        assert!(first.created);
        assert_eq!(first.path, "Journal/2026-11-12.md");
        let note = text(&fx.read(&first.path));
        assert_eq!(note, format!("---\nid: \"{}\"\n---\n", first.id));
        let journal = text(&fx.read("Journal.md"));
        assert!(
            journal.starts_with("---\nkind: journal\nid: \""),
            "{journal}"
        );
        assert!(journal.ends_with("\"\n---\n"), "{journal}");
        assert_eq!(first.revision, revision_of(note.as_bytes()));
        let before = fx.names("Journal");
        let second = vault.today("2026-11-12", "tester").unwrap();
        assert!(!second.created);
        assert_eq!(
            (&second.id, &second.path, &second.revision),
            (&first.id, &first.path, &first.revision)
        );
        assert_eq!(fx.names("Journal"), before);
        // Another day goes to the same journal.
        let other = vault.today("2026-11-13", "tester").unwrap();
        assert!(other.created);
        assert_eq!(other.path, "Journal/2026-11-13.md");
        assert_eq!(fx.names(""), ["Journal", "Journal.md", "Other.md"]);
        assert!(vault.today("2026-02-30", "tester").is_err());
        assert!(vault.today("0000-01-01", "tester").is_err());
    }

    #[test]
    fn a_taken_journal_name_gets_a_titled_journal_beside_it() {
        let fx = Fx::new(&[("Journal.md", b"just a page called Journal\n")]);
        let mut vault = fx.open();
        let note = vault.today("2026-11-12", "tester").unwrap();
        assert_eq!(note.path, "Journal 2/2026-11-12.md");
        let journal = text(&fx.read("Journal 2.md"));
        assert!(
            journal.starts_with("---\ntitle: Journal\nkind: journal\nid: \""),
            "{journal}"
        );
        assert_eq!(fx.read("Journal.md"), b"just a page called Journal\n");
    }

    #[test]
    fn a_folder_only_journal_gets_its_file() {
        let fx = Fx::new(&[("Journal/2026-01-01.md", b"old note\n")]);
        let mut vault = fx.open();
        let note = vault.today("2026-11-12", "tester").unwrap();
        assert!(note.created);
        assert_eq!(note.path, "Journal/2026-11-12.md");
        assert!(text(&fx.read("Journal.md")).starts_with("---\nkind: journal\nid: \""));
        assert_eq!(fx.read("Journal/2026-01-01.md"), b"old note\n");
    }

    #[test]
    fn concurrent_callers_converge_on_one_journal_and_one_note() {
        let fx = Fx::new(&[("Other.md", b"x\n")]);
        let (root, options) = (fx.root(), fx.options());
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (root, options) = (root.clone(), options.clone());
                std::thread::spawn(move || {
                    let mut vault = Vault::open(&root, options).unwrap();
                    vault.today("2026-11-12", "racer").unwrap()
                })
            })
            .collect();
        let notes: Vec<DailyNote> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(notes.iter().filter(|n| n.created).count(), 1, "{notes:?}");
        assert!(
            notes
                .iter()
                .all(|n| n.path == notes[0].path && n.id == notes[0].id)
        );
        assert_eq!(fx.names(""), ["Journal", "Journal.md", "Other.md"]);
        assert_eq!(fx.names("Journal"), ["2026-11-12.md"]);
    }

    // ---- two processes ----------------------------------------------------------------------

    const ROOT_ENV: &str = "BASA_TEST_WRITE_ROOT";
    const STATE_ENV: &str = "BASA_TEST_WRITE_STATE";
    const MARK_ENV: &str = "BASA_TEST_WRITE_MARK";
    const COUNT_ENV: &str = "BASA_TEST_WRITE_COUNT";
    const CHILD_TEST: &str = "write::tests::child_writer";

    /// Runs only when the parent spawned this binary with the environment set: appends `COUNT`
    /// marker paragraphs to `Shared.md`, each by a read, an edit and a write on the revision it
    /// read, so every write races the other process's.
    #[test]
    fn child_writer() {
        let Ok(root) = std::env::var(ROOT_ENV) else {
            return;
        };
        let state = std::env::var(STATE_ENV).unwrap();
        let mark = std::env::var(MARK_ENV).unwrap();
        let count: usize = std::env::var(COUNT_ENV).unwrap().parse().unwrap();
        let mut vault = Vault::open(
            Path::new(&root),
            OpenOptions {
                state_root: Some(PathBuf::from(state)),
            },
        )
        .unwrap();
        let (mut applied, mut merged) = (0, 0);
        for i in 0..count {
            let read = vault.read_page(&PageRef::Path("Shared.md".into())).unwrap();
            let mut bytes = read.bytes.clone();
            bytes.extend_from_slice(format!("\nmarker-{mark}-{i}\n").as_bytes());
            let out = vault.write(replace("Shared.md", Some(&read.revision), &bytes));
            match out.outcome {
                Outcome::Applied => applied += 1,
                Outcome::Merged => merged += 1,
                other => panic!("{mark} write {i}: {other:?} {out:?}"),
            }
        }
        println!("CHILD-DONE {mark} applied={applied} merged={merged}");
    }

    #[test]
    fn two_processes_writing_one_page_lose_no_edit() {
        let fx = Fx::new(&[
            ("Shared.md", b"---\nid: \"shared\"\n---\nstart\n"),
            ("Other.md", b"x\n"),
        ]);
        let state = fx.outer.path().join("state");
        let count = 30;
        let spawn = |mark: &str| {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
                .env(ROOT_ENV, fx.root())
                .env(STATE_ENV, &state)
                .env(MARK_ENV, mark)
                .env(COUNT_ENV, count.to_string())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap()
        };
        let children = [spawn("p1"), spawn("p2")];
        for child in children {
            let out = child.wait_with_output().unwrap();
            let stdout = text(&out.stdout);
            assert!(out.status.success(), "{stdout}");
            assert!(
                stdout.contains("CHILD-DONE"),
                "a child did not run: {stdout}"
            );
        }
        let shared = text(&fx.read("Shared.md"));
        for mark in ["p1", "p2"] {
            for i in 0..count {
                assert!(
                    shared.contains(&format!("marker-{mark}-{i}\n")),
                    "lost marker-{mark}-{i}:\n{shared}"
                );
            }
        }
        assert_eq!(shared.matches("marker-").count(), 2 * count);
        assert_eq!(
            fx.names(""),
            ["Other.md", "Shared.md"],
            "no copy, no temp file"
        );
    }
}
