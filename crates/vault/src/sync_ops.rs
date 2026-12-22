//! What the hub and a syncing device need from the vault beyond `Vault::write`:
//! `sync_move_group`, `sync_put_file` and `sync_delete`. Each runs under the vault
//! lock, journals its changes with the op's tag on both the `intent` and the `commit` line, and
//! returns write outcomes. None of them rewrites a link or a page's content: a move is a plain
//! rename, a file is copied byte for byte, a delete removes one file.

use crate::journal::{self, Change as JournalChange, Kind};
use crate::lock::{LockError, LockGuard};
use crate::ops::{self, VaultOp};
use crate::paths;
use crate::read;
use crate::scan::is_temp_file_name;
use crate::session::Vault;
use crate::sync_walk::{hash_file, page_id_of_bytes};
use crate::write::is_writer_name;
use basa_core::model::PageId;
use basa_core::ops::{ConflictInfo, OnConflict, Outcome, RejectCode, Revision, WriteOutcome};
use basa_core::page_file::is_valid_id;
use basa_core::vault_paths::{self, is_hidden_path, is_page_file};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

const TRASH_DIR: &str = ".trash";
/// The hidden name a page waits under while a cycle of moves is broken.
const PARK_PREFIX: &str = ".basa-sync-";

// ---------------------------------------------------------------------------------------------
// Shared pieces
// ---------------------------------------------------------------------------------------------

fn is_revision(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn push_warning(warnings: &mut Vec<String>, code: &str) {
    if !warnings.iter().any(|w| w == code) {
        warnings.push(code.to_owned());
    }
}

/// Why a call could not start: the code and `detail.reason` of the rejection it becomes.
struct Refusal {
    code: RejectCode,
    reason: &'static str,
    message: String,
}

impl Refusal {
    fn new(code: RejectCode, reason: &'static str, message: impl Into<String>) -> Refusal {
        Refusal {
            code,
            reason,
            message: message.into(),
        }
    }

    fn invalid(reason: &'static str, message: impl Into<String>) -> Refusal {
        Refusal::new(RejectCode::Invalid, reason, message)
    }

    fn io(reason: &'static str, error: impl std::fmt::Display) -> Refusal {
        Refusal::new(RejectCode::Io, reason, error.to_string())
    }
}

/// The vault lock, or the refusal that `write` would give for failing to take it.
fn acquire(vault: &Vault) -> Result<LockGuard, Refusal> {
    let guard = match LockGuard::acquire(&vault.root) {
        Ok(guard) => guard,
        Err(LockError::Timeout { .. }) => {
            return Err(Refusal::new(
                RejectCode::LockTimeout,
                "lock_timeout",
                "the workspace lock stayed held by another writer for 10 seconds",
            ));
        }
        Err(error @ LockError::Io { .. }) => return Err(Refusal::io("lock", error)),
        Err(error @ LockError::AlreadyHeld) => {
            return Err(Refusal::new(
                RejectCode::Internal,
                "lock",
                error.to_string(),
            ));
        }
    };
    if !vault.state_dir.is_dir() {
        return Err(Refusal::io(
            "state_dir",
            format!(
                "the state directory {} no longer exists",
                vault.state_dir.display()
            ),
        ));
    }
    Ok(guard)
}

fn rejected(path: &str, base: Option<&str>, refusal: Refusal) -> WriteOutcome {
    let mut out = WriteOutcome::rejected(path, refusal.code, refusal.message);
    out.base = base.map(str::to_owned);
    out.detail = Some(json!({ "reason": refusal.reason }));
    out
}

fn outcome(path: &str, base: Option<&str>, outcome: Outcome) -> WriteOutcome {
    WriteOutcome {
        outcome,
        path: path.to_owned(),
        revision: None,
        base: base.map(str::to_owned),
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

/// A vault-relative path that sync may name: canonical form, not hidden (`.trash/` excepted), not a
/// temporary name.
fn check_path(path: &str) -> Result<(), Refusal> {
    if let Err(error) = paths::validate_relative(path) {
        return Err(Refusal::invalid("bad_path", error.to_string()));
    }
    if is_hidden_path(path) || is_temp_file_name(vault_paths::basename(path)) {
        return Err(Refusal::invalid(
            "bad_path",
            format!("{path:?} is hidden or a temporary name"),
        ));
    }
    Ok(())
}

struct Journaling<'a> {
    vault: &'a Vault,
    guard: &'a LockGuard,
    writer: &'a str,
    tag: Option<&'a str>,
    new_segment: bool,
}

impl Journaling<'_> {
    fn change(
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
            writer: self.writer.to_owned(),
            op: self.tag.map(str::to_owned),
        }
    }

    fn intent(&mut self, change: &JournalChange) -> io::Result<()> {
        self.new_segment |= self.vault.journal.intent(self.guard, change)?.new_segment;
        Ok(())
    }

    /// A failure after the commit point is a `journal` warning, never a rejection.
    fn commit(&mut self, change: &JournalChange, warnings: &mut Vec<String>) {
        match self.vault.journal.commit(self.guard, change) {
            Ok(appended) => self.new_segment |= appended.new_segment,
            Err(_) => push_warning(warnings, "journal"),
        }
    }

    /// The daily maintenance a write does under the lock: the base-store sweep (which reads the
    /// sync pins) and the journal prune.
    fn maintain(&self, warnings: &mut Vec<String>) {
        if self.vault.base.sweep(self.guard).is_err() {
            push_warning(warnings, "cleanup");
        }
        if self.new_segment && self.vault.journal.prune(self.guard).is_err() {
            push_warning(warnings, "cleanup");
        }
    }
}

/// `Absent`, or a regular file with its revision and size. A folder, a link or anything else is an
/// error: sync never replaces or removes those.
fn file_state(abs: &Path) -> io::Result<Option<(Revision, u64)>> {
    match fs::symlink_metadata(abs) {
        Ok(meta) if meta.is_file() => hash_file(abs).map(Some),
        Ok(_) => Err(io::Error::other("not a regular file")),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// Remove `dir` (vault-relative) and each parent in turn while it is empty, never the root or
/// `.trash/` itself. A directory that is not empty, or cannot be removed, ends
/// the walk up quietly.
fn prune_empty_dirs(root: &Path, mut dir: &str) {
    while !dir.is_empty() && dir != TRASH_DIR {
        if fs::remove_dir(root.join(dir)).is_err() {
            return;
        }
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
}

/// The key two paths are the same item by: Unicode NFC, then case-folded.
fn path_key(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

// ---------------------------------------------------------------------------------------------
// sync_put_file
// ---------------------------------------------------------------------------------------------

/// Copy `source` into `dest` while hashing it, then flush: the revision and size of what was
/// written.
fn copy_hashed(source: &Path, dest: &mut File) -> io::Result<(Revision, u64)> {
    use sha2::{Digest, Sha256};
    let mut input = File::open(source)?;
    if !input.metadata()?.is_file() {
        return Err(io::Error::other("the source is not a regular file"));
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        dest.write_all(&buffer[..n])?;
        size += n as u64;
    }
    dest.sync_all()?;
    Ok((basa_core::ops::hex(&hasher.finalize()), size))
}

/// `<stem> (conflict <writer> <date>).<ext>`, with ` 2`, ` 3` before the closing parenthesis
/// when the name exists. A `.md` file gets the time too, making it a conflict copy.
fn default_copy_name(
    folder: &Path,
    file_name: &str,
    writer: &str,
    now_ms: u64,
) -> io::Result<String> {
    let (stem, extension) = match file_name.rfind('.') {
        Some(dot) if dot > 0 => file_name.split_at(dot),
        _ => (file_name, ""),
    };
    let stamp = if extension == ".md" {
        let secs = now_ms / 1000 % 86_400;
        format!(
            "{} {:02}{:02}{:02}",
            journal::utc_date(now_ms),
            secs / 3600,
            secs / 60 % 60,
            secs % 60
        )
    } else {
        journal::utc_date(now_ms)
    };
    for n in 1..=10_000u32 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let name = format!("{stem} (conflict {writer} {stamp}{suffix}){extension}");
        match fs::symlink_metadata(folder.join(&name)) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(name),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free conflict copy name"))
}

fn check_copy_name(path: &str, name: &str) -> Result<(), Refusal> {
    let bad = name.is_empty()
        || name.len() > 255
        || name.contains(['/', '\\', '\0'])
        || name.starts_with('.')
        || is_temp_file_name(name)
        || name == vault_paths::basename(path);
    if bad {
        return Err(Refusal::invalid(
            "bad_conflict_name",
            format!("{name:?} cannot name a conflict copy of {path}"),
        ));
    }
    Ok(())
}

pub(crate) struct PutFile<'a> {
    pub path: &'a str,
    pub base: Option<&'a str>,
    pub source: &'a Path,
    pub writer: &'a str,
    pub tag: Option<&'a str>,
    pub on_conflict: OnConflict,
    pub conflict_name: Option<&'a str>,
}

/// `Vault::sync_put_file_with`.
pub(crate) fn put_file(vault: &mut Vault, request: &PutFile<'_>) -> WriteOutcome {
    let (path, base) = (request.path, request.base);
    let mut warnings = Vec::new();
    let done = match put_file_locked(vault, request, &mut warnings) {
        Ok(done) => done,
        Err(refusal) => return rejected(path, base, refusal),
    };
    let (mut out, changed) = done;
    out.warnings = warnings;
    if !changed.is_empty() {
        vault.refresh(&changed, &[]);
    }
    out
}

fn put_file_locked(
    vault: &Vault,
    request: &PutFile<'_>,
    warnings: &mut Vec<String>,
) -> Result<(WriteOutcome, Vec<String>), Refusal> {
    let PutFile {
        path,
        base,
        source,
        writer,
        tag,
        on_conflict,
        conflict_name,
    } = *request;
    if !is_writer_name(writer) {
        return Err(Refusal::invalid(
            "bad_writer",
            format!("writer {writer:?} is not [A-Za-z0-9_-]{{1,32}}"),
        ));
    }
    check_path(path)?;
    if is_page_file(path) {
        return Err(Refusal::invalid(
            "bad_path",
            format!("{path:?} is a page: pages are written with `write`, not as files"),
        ));
    }
    if let Some(base) = base
        && !is_revision(base)
    {
        return Err(Refusal::invalid(
            "bad_revision",
            format!("{base:?} is not a revision"),
        ));
    }
    if let Some(name) = conflict_name {
        check_copy_name(path, name)?;
    }
    let abs = paths::resolve_entry(&vault.root, path)
        .map_err(|e| Refusal::invalid("bad_path", e.to_string()))?;
    let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);

    let guard = acquire(vault)?;
    let mut journaling = Journaling {
        vault,
        guard: &guard,
        writer,
        tag,
        new_segment: false,
    };
    let current = file_state(&abs).map_err(|e| Refusal::io("read", e))?;
    let current_rev = current.as_ref().map(|(rev, _)| rev.as_str());

    // What the base and the current file say about the incoming bytes.
    enum Case {
        /// Nothing there and nothing expected, or the file was deleted since the base: write it.
        Write { restored: bool },
        /// The file is still the base: replace it.
        Replace,
        /// Both sides changed (or both created): not merged.
        Divergent,
    }
    let case = match (base, current_rev) {
        (None, None) => Case::Write { restored: false },
        (Some(_), None) => Case::Write { restored: true },
        (Some(base), Some(current)) if base == current => Case::Replace,
        _ => Case::Divergent,
    };

    let mut changed = Vec::new();
    let mut out = match case {
        Case::Write { restored } => {
            let (rev, _size) = install(&mut journaling, &abs, path, source, current_rev, warnings)?
                .ok_or_else(|| Refusal::io("write", "nothing was written"))?;
            changed.push(path.to_owned());
            let mut out = outcome(path, base, Outcome::Applied);
            out.revision = Some(rev);
            if restored {
                out.detail = Some(json!({ "restored": true }));
            }
            out
        }
        Case::Replace => {
            if let Some((rev, _size)) =
                install(&mut journaling, &abs, path, source, current_rev, warnings)?
            {
                changed.push(path.to_owned());
                let mut out = outcome(path, base, Outcome::Applied);
                out.revision = Some(rev);
                out
            } else {
                // The incoming bytes are the current bytes.
                let mut out = outcome(path, base, Outcome::Applied);
                out.revision = current_rev.map(str::to_owned);
                out.noop = true;
                out
            }
        }
        Case::Divergent => {
            let (incoming, _) = hash_file(source).map_err(|e| Refusal::io("source", e))?;
            if Some(incoming.as_str()) == current_rev {
                let mut out = outcome(path, base, Outcome::Applied);
                out.revision = Some(incoming);
                out.noop = true;
                out
            } else if on_conflict == OnConflict::Reject {
                let mut out = outcome(path, base, Outcome::Rejected);
                out.code = Some(RejectCode::Conflict);
                out.message = Some(
                    "the file changed since the base and on_conflict is reject: nothing was written"
                        .to_owned(),
                );
                out.detail = Some(json!({ "reason": "conflict" }));
                out.revision = current_rev.map(str::to_owned);
                out
            } else {
                let folder = abs.parent().map(Path::to_path_buf).unwrap_or_default();
                let name = match conflict_name {
                    Some(name) => match fs::symlink_metadata(folder.join(name)) {
                        Ok(_) => {
                            return Err(Refusal::new(
                                RejectCode::Exists,
                                "conflict_name",
                                format!("the conflict copy {name:?} already exists"),
                            ));
                        }
                        Err(e) if e.kind() == io::ErrorKind::NotFound => name.to_owned(),
                        Err(e) => return Err(Refusal::io("conflict_copy", e)),
                    },
                    None => default_copy_name(
                        &folder,
                        vault_paths::basename(path),
                        writer,
                        journal::unix_ms(),
                    )
                    .map_err(|e| Refusal::io("conflict_copy", e))?,
                };
                let copy_rel = vault_paths::join_path(&[dir, &name]);
                let copy_abs = paths::resolve_entry(&vault.root, &copy_rel)
                    .map_err(|e| Refusal::invalid("bad_conflict_name", e.to_string()))?;
                let installed = install_as(
                    &mut journaling,
                    &copy_abs,
                    &copy_rel,
                    source,
                    None,
                    Kind::ConflictCopy,
                    warnings,
                )?;
                if installed.is_some() {
                    changed.push(copy_rel);
                }
                let mut out = outcome(path, base, Outcome::Conflict);
                out.revision = current_rev.map(str::to_owned);
                out.against = current_rev.map(str::to_owned);
                out.conflict = Some(ConflictInfo {
                    file: Some(name),
                    base_missing: false,
                    regions: Vec::new(),
                });
                out
            }
        }
    };
    if out.outcome != Outcome::Rejected {
        journaling.maintain(warnings);
    }
    out.warnings = Vec::new();
    Ok((out, changed))
}

/// Install `source` at `abs` for a page-or-file write: `Created` when nothing was there, `Applied`
/// when it replaced a file. `None` when the bytes equal `current` (nothing was written).
fn install(
    journaling: &mut Journaling<'_>,
    abs: &Path,
    rel: &str,
    source: &Path,
    current: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<Option<(Revision, u64)>, Refusal> {
    let kind = if current.is_none() {
        Kind::Created
    } else {
        Kind::Applied
    };
    install_as(journaling, abs, rel, source, current, kind, warnings)
}

/// Stream `source` into a `.basa-tmp-` file beside `abs`, then `intent`, rename, directory flush and
/// `commit`. The rename is the commit point; before it every failure leaves the vault as it was.
fn install_as(
    journaling: &mut Journaling<'_>,
    abs: &Path,
    rel: &str,
    source: &Path,
    old: Option<&str>,
    kind: Kind,
    warnings: &mut Vec<String>,
) -> Result<Option<(Revision, u64)>, Refusal> {
    let parent = abs
        .parent()
        .ok_or_else(|| Refusal::invalid("bad_path", "the path has no folder"))?;
    // A source that cannot be read fails before any folder is created.
    match fs::metadata(source) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(Refusal::io("source", "the source is not a regular file")),
        Err(e) => return Err(Refusal::io("source", e)),
    }
    // Created before the temp file, and left behind when the write turns out to be a no-op:
    // an empty folder is invisible to sync.
    fs::create_dir_all(parent).map_err(|e| Refusal::io("write", e))?;
    let (temp, mut file) = ops::create_temp(parent).map_err(|e| Refusal::io("write", e))?;
    let copied = copy_hashed(source, &mut file);
    drop(file);
    let (rev, size) = match copied {
        Ok(copied) => copied,
        Err(error) => {
            let _ = fs::remove_file(&temp);
            return Err(Refusal::io("source", error));
        }
    };
    if Some(rev.as_str()) == old {
        let _ = fs::remove_file(&temp);
        return Ok(None);
    }
    let change = journaling.change(rel, old, Some(&rev), kind);
    if let Err(error) = journaling.intent(&change) {
        let _ = fs::remove_file(&temp);
        return Err(Refusal::io("journal", error));
    }
    if let Err(error) = fs::rename(&temp, abs) {
        let _ = fs::remove_file(&temp);
        return Err(Refusal::io("write", error));
    }
    // The rename was the commit point: nothing below can reject.
    if ops::sync_dir(parent).is_err() {
        push_warning(warnings, "dir_sync");
    }
    journaling.commit(&change, warnings);
    Ok(Some((rev, size)))
}

// ---------------------------------------------------------------------------------------------
// sync_delete
// ---------------------------------------------------------------------------------------------

/// `Vault::sync_delete`.
pub(crate) fn delete(
    vault: &mut Vault,
    path: &str,
    base: &str,
    writer: &str,
    tag: Option<&str>,
) -> WriteOutcome {
    let mut warnings = Vec::new();
    match delete_locked(vault, path, base, writer, tag, &mut warnings) {
        Ok((mut out, changed)) => {
            out.warnings = warnings;
            if changed {
                vault.refresh(&[path.to_owned()], &[]);
            }
            out
        }
        Err(refusal) => rejected(path, Some(base), refusal),
    }
}

fn delete_locked(
    vault: &Vault,
    path: &str,
    base: &str,
    writer: &str,
    tag: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<(WriteOutcome, bool), Refusal> {
    if !is_writer_name(writer) {
        return Err(Refusal::invalid(
            "bad_writer",
            format!("writer {writer:?} is not [A-Za-z0-9_-]{{1,32}}"),
        ));
    }
    check_path(path)?;
    if !is_revision(base) {
        return Err(Refusal::invalid(
            "bad_revision",
            format!("{base:?} is not a revision"),
        ));
    }
    let abs = paths::resolve_entry(&vault.root, path)
        .map_err(|e| Refusal::invalid("bad_path", e.to_string()))?;
    let guard = acquire(vault)?;
    let mut journaling = Journaling {
        vault,
        guard: &guard,
        writer,
        tag,
        new_segment: false,
    };
    let Some((current, _)) = file_state(&abs).map_err(|e| Refusal::io("read", e))? else {
        // Already gone: the state the caller wants.
        let mut out = outcome(path, Some(base), Outcome::Applied);
        out.noop = true;
        return Ok((out, false));
    };
    if current != base {
        // Edited since the base: the edit wins and nothing is removed.
        // No copy: there is no incoming version to keep.
        let mut out = outcome(path, Some(base), Outcome::Conflict);
        out.revision = Some(current.clone());
        out.against = Some(current);
        out.conflict = Some(ConflictInfo {
            file: None,
            base_missing: false,
            regions: Vec::new(),
        });
        return Ok((out, false));
    }
    let change = journaling.change(path, Some(&current), None, Kind::Deleted);
    journaling
        .intent(&change)
        .map_err(|e| Refusal::io("journal", e))?;
    fs::remove_file(&abs).map_err(|e| Refusal::io("delete", e))?;
    // The commit point is passed.
    let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    if let Some(parent) = abs.parent()
        && ops::sync_dir(parent).is_err()
    {
        push_warning(warnings, "dir_sync");
    }
    journaling.commit(&change, warnings);
    prune_empty_dirs(&vault.root, dir);
    journaling.maintain(warnings);
    Ok((outcome(path, Some(base), Outcome::Applied), true))
}

// ---------------------------------------------------------------------------------------------
// sync_move_group
// ---------------------------------------------------------------------------------------------

/// One move of a group. A page move (`id` is `Some`) needs the page with that id at `from`; its
/// content may differ from `base` (it follows the id, and the device's edit arrives as a separate
/// `put` that the hub merges), so `base` is not checked, except for a move into
/// `.trash/`, which needs the page to still hold `base` (an edit wins over a trash). A
/// file move (`id` is `None`) is keyed by path: the file at `from` must hold revision `base`, else
/// the group fails.
/// Either may already be at `to` (a replay, or the same rename on both sides).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncMove {
    pub id: Option<PageId>,
    pub from: String,
    pub to: String,
    pub base: Revision,
}

/// What became of one move of a group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncMoveResult {
    pub id: Option<PageId>,
    pub from: String,
    pub to: String,
    /// `applied` (moved, or already at `to`: then `noop`), `conflict` (the item is somewhere else, or
    /// the file changed) or `rejected`.
    pub outcome: Outcome,
    /// Where the item is now: `to` when it moved or already was there; for a `conflict` over a page
    /// that moved concurrently, the path the vault has for its id; otherwise `from`.
    pub path: String,
    /// The revision of the file at `path`, when the call read it.
    pub revision: Option<Revision>,
    pub noop: bool,
    pub code: Option<RejectCode>,
    /// `detail.reason` of a rejection or conflict: `bad_path`, `bad_writer`, `duplicate`,
    /// `destination_exists`, `not_found`, `moved_elsewhere`, `changed`, `group_aborted`, `io`, ...
    pub reason: Option<String>,
    pub message: Option<String>,
    /// Maintenance warnings of the call (`dir_sync`, `journal`, `cleanup`, `index`), on every result of
    /// a group that moved.
    pub warnings: Vec<String>,
}

impl SyncMoveResult {
    fn new(mv: &SyncMove, outcome: Outcome) -> SyncMoveResult {
        SyncMoveResult {
            id: mv.id.clone(),
            from: mv.from.clone(),
            to: mv.to.clone(),
            outcome,
            path: mv.from.clone(),
            revision: None,
            noop: false,
            code: None,
            reason: None,
            message: None,
            warnings: Vec::new(),
        }
    }

    fn refused(mv: &SyncMove, code: RejectCode, reason: &str, message: impl Into<String>) -> Self {
        let mut result = SyncMoveResult::new(mv, Outcome::Rejected);
        result.code = Some(code);
        result.reason = Some(reason.to_owned());
        result.message = Some(message.into());
        result
    }

    fn aborted(mv: &SyncMove) -> Self {
        SyncMoveResult::refused(
            mv,
            RejectCode::Conflict,
            "group_aborted",
            "not moved: another move of the group could not be made, so none was",
        )
    }
}

/// The file name a move waits under: `.basa-sync-<id>` for a page, `.basa-sync-<hash of the path
/// key>` for a file.
fn park_token(mv: &SyncMove) -> String {
    match &mv.id {
        Some(id) => id.clone(),
        None => read::sha256_hex(path_key(&mv.from).as_bytes())[..16].to_owned(),
    }
}

/// What the file at one path is, for the precondition of a move: its revision and, for a page, its id.
struct Identity {
    rev: Revision,
    id: Option<String>,
}

fn identity(root: &Path, rel: &str, page: bool) -> io::Result<Option<Identity>> {
    let abs = paths::resolve_entry(root, rel).map_err(io::Error::other)?;
    match fs::symlink_metadata(&abs) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(io::Error::other(format!("{rel} is not a regular file"))),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    }
    if page && let Ok(bytes) = read::read_file(root, rel) {
        return Ok(Some(Identity {
            rev: read::sha256_hex(&bytes),
            id: page_id_of_bytes(&bytes),
        }));
    }
    let (rev, _) = hash_file(&abs)?;
    Ok(Some(Identity { rev, id: None }))
}

/// How one move stands before anything is done.
enum Probe {
    /// The item is at `from`: it can move.
    Ready {
        rev: Revision,
    },
    /// The item is already at `to`.
    There {
        rev: Revision,
    },
    /// A page that is somewhere else.
    Elsewhere {
        at: String,
    },
    /// A file that is no longer what the device synced, or a page edited since its base that
    /// would go into `.trash/`.
    Changed {
        rev: Revision,
    },
    Missing,
    Failed(String),
}

/// Whether `path` is `.trash` or below it, by path key (case and NFC/NFD spellings match).
fn into_trash(path: &str) -> bool {
    let key = path_key(path);
    key == TRASH_DIR || key.starts_with(".trash/")
}

fn probe(vault: &Vault, mv: &SyncMove) -> Probe {
    let page = mv.id.is_some();
    let root = &vault.root;
    let (from, to) = match (identity(root, &mv.from, page), identity(root, &mv.to, page)) {
        (Ok(from), Ok(to)) => (from, to),
        (Err(e), _) | (_, Err(e)) => return Probe::Failed(e.to_string()),
    };
    // A page is the item when its id matches, whatever it holds now (its content follows the id,
    // and a file when its revision is the base.
    let is_item = |found: &Identity| match &mv.id {
        Some(id) => found.id.as_deref() == Some(id.as_str()),
        None => found.rev == mv.base,
    };
    if let Some(found) = &from
        && is_item(found)
    {
        // A move into `.trash/` is refused when the page was edited since the base: the edit
        // wins over a trash, like a stale `Change::Trash`.
        if mv.id.is_some() && mv.from != mv.to && found.rev != mv.base && into_trash(&mv.to) {
            return Probe::Changed {
                rev: found.rev.clone(),
            };
        }
        return if mv.from == mv.to {
            Probe::There {
                rev: found.rev.clone(),
            }
        } else {
            Probe::Ready {
                rev: found.rev.clone(),
            }
        };
    }
    if let Some(found) = &to {
        // At `to` already: a page whatever it holds now (it may have been merged since), a file
        // only while it is still the base.
        if is_item(found) {
            return Probe::There {
                rev: found.rev.clone(),
            };
        }
    }
    if let Some(id) = &mv.id {
        let known = vault
            .index
            .state
            .pages
            .get(id)
            .map(|meta| meta.path.clone());
        if let Some(at) = known.filter(|at| *at != mv.from) {
            return Probe::Elsewhere { at };
        }
    }
    match from {
        Some(found) => Probe::Changed { rev: found.rev },
        None => Probe::Missing,
    }
}

/// `Vault::sync_move_group`.
pub(crate) fn move_group(
    vault: &mut Vault,
    moves: &[SyncMove],
    writer: &str,
    tag: Option<&str>,
) -> Vec<SyncMoveResult> {
    if moves.is_empty() {
        return Vec::new();
    }
    let mut settled: Vec<Option<SyncMoveResult>> = vec![None; moves.len()];
    let abort = |settled: Vec<Option<SyncMoveResult>>| -> Vec<SyncMoveResult> {
        settled
            .into_iter()
            .zip(moves)
            .map(|(result, mv)| result.unwrap_or_else(|| SyncMoveResult::aborted(mv)))
            .collect()
    };

    // Everything that needs no file: the writer, the paths, and two moves that clash.
    if !is_writer_name(writer) {
        let refused = |mv| {
            SyncMoveResult::refused(
                mv,
                RejectCode::Invalid,
                "bad_writer",
                format!("writer {writer:?} is not [A-Za-z0-9_-]{{1,32}}"),
            )
        };
        return moves.iter().map(refused).collect();
    }
    let mut froms = HashSet::new();
    let mut tos = HashSet::new();
    for (i, mv) in moves.iter().enumerate() {
        let page = mv.id.is_some();
        let refusal = if mv.id.as_deref().is_some_and(|id| !is_valid_id(id)) {
            Some(("bad_id", format!("{:?} is not a page id", mv.id)))
        } else if !is_revision(&mv.base) {
            Some(("bad_revision", format!("{:?} is not a revision", mv.base)))
        } else if let Err(e) = check_path(&mv.from).and_then(|()| check_path(&mv.to)) {
            Some(("bad_path", e.message))
        } else if page && !(is_page_file(&mv.from) && is_page_file(&mv.to)) {
            Some((
                "bad_path",
                format!("a page moves between page files: {} to {}", mv.from, mv.to),
            ))
        } else if !froms.insert(path_key(&mv.from)) {
            Some((
                "duplicate",
                format!("{} is the source of two moves", mv.from),
            ))
        } else if !tos.insert(path_key(&mv.to)) {
            Some((
                "duplicate",
                format!("{} is the destination of two moves", mv.to),
            ))
        } else {
            None
        };
        if let Some((reason, message)) = refusal {
            settled[i] = Some(SyncMoveResult::refused(
                mv,
                RejectCode::Invalid,
                reason,
                message,
            ));
        }
    }
    if settled.iter().any(Option::is_some) {
        return abort(settled);
    }

    // The index answers "where is this page now" for a page that is not at `from`.
    vault.refresh(&[], &[]);
    let guard = match acquire(vault) {
        Ok(guard) => guard,
        Err(refusal) => {
            return moves
                .iter()
                .map(|mv| {
                    SyncMoveResult::refused(
                        mv,
                        refusal.code,
                        refusal.reason,
                        refusal.message.clone(),
                    )
                })
                .collect();
        }
    };

    // A group that an earlier process left half done is finished (or undone) before anything else
    // is judged: its parked pages would otherwise be invisible to the preconditions below.
    let mut recovered_cleanup = false;
    if recovery::pending(&vault.root, &vault.state_dir) {
        let recovery = recovery::recover(&vault.root, &vault.state_dir);
        recovered_cleanup = !recovery.notes.is_empty();
        if recovery.changed {
            vault.refresh(&[], &[]);
        }
    }

    // The precondition of every move, before any is made (all or nothing).
    let mut ready: Vec<(usize, Revision)> = Vec::new();
    for (i, mv) in moves.iter().enumerate() {
        match probe(vault, mv) {
            Probe::Ready { rev } => ready.push((i, rev)),
            Probe::There { rev } => {
                let mut result = SyncMoveResult::new(mv, Outcome::Applied);
                result.path.clone_from(&mv.to);
                result.revision = Some(rev);
                result.noop = true;
                settled[i] = Some(result);
            }
            Probe::Elsewhere { at } => {
                let mut result = SyncMoveResult::new(mv, Outcome::Conflict);
                result.path.clone_from(&at);
                result.reason = Some("moved_elsewhere".into());
                result.message = Some(format!("the page is at {at}, not at {}", mv.from));
                settled[i] = Some(result);
            }
            Probe::Changed { rev } => {
                let mut result = SyncMoveResult::new(mv, Outcome::Conflict);
                result.revision = Some(rev);
                result.reason = Some("changed".into());
                result.message = Some(format!("{} is no longer the item that was synced", mv.from));
                settled[i] = Some(result);
            }
            Probe::Missing => {
                settled[i] = Some(SyncMoveResult::refused(
                    mv,
                    RejectCode::NotFound,
                    "not_found",
                    format!("neither {} nor {} holds the item", mv.from, mv.to),
                ));
            }
            Probe::Failed(message) => {
                settled[i] = Some(SyncMoveResult::refused(mv, RejectCode::Io, "io", message));
            }
        }
    }
    let blocked = settled
        .iter()
        .flatten()
        .any(|r| r.outcome != Outcome::Applied);
    if blocked {
        return abort(settled);
    }
    if ready.is_empty() {
        return abort(settled); // every move was already in place
    }

    // Every destination is free, or is the place a move of the group leaves.
    if let Some(result) = check_destinations(vault, moves, &ready) {
        let (i, result) = result;
        settled[i] = Some(result);
        return abort(settled);
    }

    // Journal first, then the renames, then the commit lines (a rename is a `deleted` at the old
    // path and a `created` at the new one).
    let mut warnings = Vec::new();
    if recovered_cleanup {
        push_warning(&mut warnings, "cleanup");
    }
    let mut journaling = Journaling {
        vault,
        guard: &guard,
        writer,
        tag,
        new_segment: false,
    };
    let pairs: Vec<(JournalChange, JournalChange)> = ready
        .iter()
        .map(|(i, rev)| {
            let mv = &moves[*i];
            (
                journaling.change(&mv.from, Some(rev), None, Kind::Deleted),
                journaling.change(&mv.to, None, Some(rev), Kind::Created),
            )
        })
        .collect();
    for (deleted, created) in &pairs {
        for change in [deleted, created] {
            if let Err(error) = journaling.intent(change) {
                let message = format!("journal: {error}");
                return moves
                    .iter()
                    .map(|mv| {
                        SyncMoveResult::refused(mv, RejectCode::Io, "journal", message.clone())
                    })
                    .collect();
            }
        }
    }
    if let Err(message) = perform(&vault.root, &vault.state_dir, tag, moves, &ready) {
        return moves
            .iter()
            .map(|mv| SyncMoveResult::refused(mv, RejectCode::Io, "io", message.clone()))
            .collect();
    }
    // The commit point is passed.
    for (deleted, created) in &pairs {
        for change in [deleted, created] {
            journaling.commit(change, &mut warnings);
        }
    }
    for (i, _) in &ready {
        let dir = moves[*i].from.rsplit_once('/').map_or("", |(dir, _)| dir);
        prune_empty_dirs(&vault.root, dir);
    }
    journaling.maintain(&mut warnings);

    let renamed: Vec<(String, String)> = ready
        .iter()
        .map(|(i, _)| (moves[*i].from.clone(), moves[*i].to.clone()))
        .collect();
    if !crate::trash::remap_path_index(vault, &renamed) {
        push_warning(&mut warnings, "index");
    }
    drop(guard);
    let changed: Vec<String> = renamed
        .iter()
        .flat_map(|(from, to)| [from.clone(), to.clone()])
        .collect();
    vault.refresh(&changed, &[]);

    for (i, rev) in ready {
        let mv = &moves[i];
        let mut result = SyncMoveResult::new(mv, Outcome::Applied);
        result.path.clone_from(&mv.to);
        result.revision = Some(rev);
        settled[i] = Some(result);
    }
    settled
        .into_iter()
        .flatten()
        .map(|mut result| {
            result.warnings.clone_from(&warnings);
            result
        })
        .collect()
}

/// The destination of every ready move is free, or is the place another move of the group leaves
/// (or, on a case-insensitive volume, the source itself). The first move that cannot be made, with
/// its result.
fn check_destinations(
    vault: &Vault,
    moves: &[SyncMove],
    ready: &[(usize, Revision)],
) -> Option<(usize, SyncMoveResult)> {
    let root = &vault.root;
    let sources: Vec<(usize, std::path::PathBuf)> = ready
        .iter()
        .filter_map(|(i, _)| {
            paths::resolve_entry(root, &moves[*i].from)
                .ok()
                .map(|abs| (*i, abs))
        })
        .collect();
    for (i, _) in ready {
        let mv = &moves[*i];
        let exists_error = |message: String| {
            Some((
                *i,
                SyncMoveResult::refused(mv, RejectCode::Exists, "destination_exists", message),
            ))
        };
        let Ok(dest) = paths::resolve_entry(root, &mv.to) else {
            return Some((
                *i,
                SyncMoveResult::refused(mv, RejectCode::Invalid, "bad_path", mv.to.clone()),
            ));
        };
        match fs::symlink_metadata(&dest) {
            Ok(_) => {
                let leaves = sources
                    .iter()
                    .any(|(_, source)| ops::same_file(&dest, source).unwrap_or(false));
                if !leaves {
                    return exists_error(format!("{} already exists", mv.to));
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                // The nearest folder that exists must be one.
                let mut ancestor = dest.parent();
                while let Some(folder) = ancestor {
                    match fs::symlink_metadata(folder) {
                        Ok(meta) if meta.is_dir() => break,
                        Ok(_) => {
                            return exists_error(format!(
                                "{} is a file, not a folder, in the path {}",
                                folder.display(),
                                mv.to
                            ));
                        }
                        Err(_) => ancestor = folder.parent(),
                    }
                }
            }
            Err(e) => {
                return Some((
                    *i,
                    SyncMoveResult::refused(mv, RejectCode::Io, "io", e.to_string()),
                ));
            }
        }
    }
    None
}

/// One move while the plan is worked out.
struct Item {
    to: String,
    rev: Revision,
    token: String,
    /// Where the item is while the plan is worked out.
    at: String,
    done: bool,
    parked: bool,
}

/// Work out the renames so that none runs onto an occupied name, parking one page of each cycle
/// under `.basa-sync-<token>`, as ordered `(from, to)` steps. Nothing is
/// changed: occupancy is judged by path key, so a case-only rename (which is its own occupant on a
/// case-insensitive volume) always goes through a parking name.
fn plan_steps(
    root: &Path,
    moves: &[SyncMove],
    ready: &[(usize, Revision)],
) -> Result<Vec<recovery::Step>, String> {
    let mut items: Vec<Item> = ready
        .iter()
        .map(|(i, rev)| {
            let mv = &moves[*i];
            Item {
                to: mv.to.clone(),
                rev: rev.clone(),
                token: park_token(mv),
                at: mv.from.clone(),
                done: false,
                parked: false,
            }
        })
        .collect();
    let mut steps = Vec::new();
    loop {
        let mut progressed = false;
        for k in 0..items.len() {
            if items[k].done {
                continue;
            }
            let wanted = path_key(&items[k].to);
            let occupied = items.iter().any(|other| path_key(&other.at) == wanted);
            if !occupied {
                steps.push(recovery::Step {
                    from: items[k].at.clone(),
                    to: items[k].to.clone(),
                    rev: items[k].rev.clone(),
                });
                let item = &mut items[k];
                item.at.clone_from(&item.to);
                item.done = true;
                progressed = true;
            }
        }
        if items.iter().all(|item| item.done) {
            return Ok(steps);
        }
        if progressed {
            continue;
        }
        // Every move left waits on a name another waits on: a cycle (a swap), or a case-only
        // rename that is its own occupant. Park a page that stands in someone's way.
        let pick = (0..items.len()).find(|&k| {
            !items[k].done && !items[k].parked && {
                let here = path_key(&items[k].at);
                items
                    .iter()
                    .any(|other| !other.done && path_key(&other.to) == here)
            }
        });
        let Some(k) = pick else {
            return Err("the moves wait on a name that no move of the group frees".into());
        };
        let mut parked = format!("{PARK_PREFIX}{}", items[k].token);
        let mut n = 1;
        loop {
            let key = path_key(&parked);
            let on_disk = paths::resolve_entry(root, &parked).map_err(|e| e.to_string())?;
            let taken = items.iter().any(|other| path_key(&other.at) == key)
                || ops::exists(&on_disk).map_err(|e| e.to_string())?;
            if !taken {
                break;
            }
            n += 1;
            parked = format!("{PARK_PREFIX}{}-{n}", items[k].token);
        }
        steps.push(recovery::Step {
            from: items[k].at.clone(),
            to: parked.clone(),
            rev: items[k].rev.clone(),
        });
        items[k].at = parked;
        items[k].parked = true;
    }
}

/// Make the renames of a group. The ordered steps are written to a durable plan before the first
/// rename and the plan is deleted after the last, so a process that dies in between is finished by
/// `recovery::recover` instead of leaving a page under a hidden `.basa-sync-*` name. A failure undoes
/// every rename made so far; the `Err` says what failed and whether it was undone.
fn perform(
    root: &Path,
    state_dir: &Path,
    tag: Option<&str>,
    moves: &[SyncMove],
    ready: &[(usize, Revision)],
) -> Result<(), String> {
    let steps = plan_steps(root, moves, ready)?;
    let plan = recovery::write_plan(state_dir, tag, &steps)
        .map_err(|e| format!("the plan of the moves could not be stored: {e}"))?;
    // `(from, to)` of each rename made, to undo them in reverse.
    let mut log: Vec<(String, String)> = Vec::new();
    let outcome = (|| -> Result<(), String> {
        for step in &steps {
            ops::apply(
                root,
                &[VaultOp::Rename {
                    from: step.from.clone(),
                    to: step.to.clone(),
                }],
            )
            .map_err(|e| e.to_string())?;
            log.push((step.from.clone(), step.to.clone()));
            recovery::fail_point(log.len());
        }
        Ok(())
    })();
    match outcome {
        Ok(()) => {
            recovery::remove_plan(&plan).map_err(|e| {
                format!("the moves were made but their plan could not be removed: {e}")
            })?;
            Ok(())
        }
        Err(message) => {
            let mut undone = true;
            for (from, to) in log.iter().rev() {
                undone &= ops::apply(
                    root,
                    &[VaultOp::Rename {
                        from: to.clone(),
                        to: from.clone(),
                    }],
                )
                .is_ok();
            }
            if undone {
                let _ = recovery::remove_plan(&plan);
            }
            // A plan whose renames could not all be undone stays: the next open or group
            // finishes it.
            Err(if undone {
                format!("{message}; the renames made so far were undone")
            } else {
                format!("{message}; the renames made so far could not all be undone")
            })
        }
    }
}

pub(crate) mod recovery;

#[cfg(test)]
mod tests;
