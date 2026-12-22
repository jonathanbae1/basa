//! `apply_batch`: all or nothing across a crash.
//!
//! A batch is planned without writing: the calls run against a scratch copy of the vault (hard links of its files, so
//! a call that rewrites a page replaces the scratch link and never the real file) and the files that differ from the
//! real vault afterwards are the batch's effects. The effects go into one record,
//! `<state dir>/batches/<id>.pending.json`, which is written to a temp file, fsynced, renamed and whose folder is
//! fsynced. **That record is the commit point.** The effects are then applied in order, each with its journal `intent`
//! and `commit` lines tagged `batch:<id>`, and the record is renamed to `<id>.done.json`; its reply is also the stored
//! reply for the batch's `idempotency_key`.
//!
//! A record that is still `.pending.json` while the vault lock is free has lost its owner, because a live batch holds
//! the lock until it is done. `settle_all` finishes it from the record: it is called by `Vault::open` before the
//! vault is scanned, and by [`Vault::settle_batches`] in a process that already has the vault open. Each effect is
//! checked against the disk: it landed, or the file still has its "before" revision and the effect is applied again
//! from the base store, or a program outside Basa changed the file after the crash and the effect is kept as a
//! conflict copy beside it.

use crate::base_store::FileBaseStore;
use crate::idempotency;
use crate::journal::{self, Change, CommitLine, Journal, Kind};
use crate::lock::{LockError, LockGuard};
use crate::ops;
use crate::paths;
use crate::scan::is_temp_file_name;
use crate::session::{Vault, VaultError};
use basa_core::legacy_layout;
use basa_core::model::PageId;
use basa_core::ops::{BaseStore, revision_of};
use basa_core::vault_paths::{self, OWN_DIR, TRASH_DIR};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const DIR: &str = "batches";
const PENDING: &str = ".pending.json";
const DONE: &str = ".done.json";
const SCRATCH: &str = "scratch";

/// Where the test-only fault hook of the build with the `fault-injection` feature stops a batch. The environment
/// variable `BASA_BATCH_FAULT` names the point at which the process aborts, as a kill would: `intent_before_rename`,
/// `intent_before_dir_sync`, `effects:<k>` (once `k` effects are applied) or `effects_done` (every effect applied, the
/// receipt and the `done` record not yet written). `stop_settling_after` does the same inside
/// a test process: the settling returns an error after `k` effects, which leaves the files and the record as a kill
/// does. A build without the feature has neither.
#[cfg(feature = "fault-injection")]
mod fault {
    use std::cell::Cell;

    thread_local! {
        static STOP_AFTER: Cell<Option<usize>> = const { Cell::new(None) };
    }

    pub fn stop_after(applied: Option<usize>) {
        STOP_AFTER.with(|stop| stop.set(applied));
    }

    fn at_point(point: &str) {
        if std::env::var("BASA_BATCH_FAULT").is_ok_and(|wanted| wanted == point) {
            std::process::abort();
        }
    }

    pub fn at(point: &str) {
        at_point(point);
    }

    /// Whether the settling stops before the effect that follows `applied` effects.
    pub fn effects(applied: usize) -> bool {
        at_point(&format!("effects:{applied}"));
        STOP_AFTER.with(std::cell::Cell::get) == Some(applied)
    }
}

/// Makes the settling on this thread stop with an error once `applied` effects are applied (`None`: never). Test
/// builds only.
#[cfg(feature = "fault-injection")]
pub fn stop_settling_after(applied: Option<usize>) {
    fault::stop_after(applied);
}

#[cfg(not(feature = "fault-injection"))]
mod fault {
    #[inline(always)]
    pub fn at(_point: &str) {}

    #[inline(always)]
    pub fn effects(_applied: usize) -> bool {
        false
    }
}

/// One file or folder change of a batch, as it is recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum Effect {
    /// Create or replace the file `path`: it must have revision `before` (`None`: absent) and gets `after`, whose
    /// bytes are in the base store.
    Put {
        path: String,
        before: Option<String>,
        after: String,
    },
    /// Remove the file `path`, which must have revision `before`.
    Delete { path: String, before: String },
    /// Create the folder `path`.
    Mkdir { path: String },
    /// Remove the folder `path` when it is empty.
    Rmdir { path: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Intent,
    Done,
}

/// The record of a batch: written before any file changes (`intent`), renamed when the last effect is applied
/// (`done`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    phase: Phase,
    pub writer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args_hash: Option<String>,
    /// Unix ms of the intent.
    pub t: u64,
    pub effects: Vec<Effect>,
    /// The reply the batch returns, and the stored reply of its key.
    pub reply: Value,
}

#[derive(Debug)]
pub enum BatchError {
    /// The vault lock could not be taken.
    Lock(LockError),
    /// A file of the batch machinery could not be read or written, before the commit point.
    Io { what: String, source: io::Error },
    /// The record is on disk, so the batch will be completed, but it could not be finished now.
    Pending { id: String, cause: String },
}

impl std::fmt::Display for BatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BatchError::Lock(error) => write!(f, "{error}"),
            BatchError::Io { what, source } => write!(f, "{what}: {source}"),
            BatchError::Pending { id, cause } => {
                write!(f, "batch {id} is recorded and not finished: {cause}")
            }
        }
    }
}

impl std::error::Error for BatchError {}

fn io_error(what: impl Into<String>) -> impl FnOnce(io::Error) -> BatchError {
    let what = what.into();
    move |source| BatchError::Io { what, source }
}

fn pending_error(id: &str, error: impl std::fmt::Display) -> BatchError {
    BatchError::Pending {
        id: id.to_owned(),
        cause: error.to_string(),
    }
}

impl From<BatchError> for VaultError {
    fn from(error: BatchError) -> VaultError {
        match error {
            BatchError::Pending { id, cause } => VaultError::BatchPending { id, cause },
            BatchError::Lock(error) => VaultError::Io {
                path: PathBuf::new(),
                source: io::Error::other(error.to_string()),
            },
            BatchError::Io { what, source } => VaultError::Io {
                path: PathBuf::from(what),
                source,
            },
        }
    }
}

fn dir_of(state_dir: &Path) -> PathBuf {
    state_dir.join(DIR)
}

fn tag_of(id: &str) -> String {
    format!("batch:{id}")
}

/// The ids of the batches whose record is still `.pending.json`, oldest first (an id starts with the time).
fn pending_ids(state_dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir_of(state_dir)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let name = entry?.file_name();
        if let Some(id) = name.to_str().and_then(|name| name.strip_suffix(PENDING)) {
            ids.push(id.to_owned());
        }
    }
    ids.sort();
    Ok(ids)
}

/// Whether a batch was committed and not finished: a listing of `batches/` and nothing more.
pub(crate) fn has_unfinished(state_dir: &Path) -> io::Result<bool> {
    Ok(!pending_ids(state_dir)?.is_empty())
}

fn record_path(state_dir: &Path, id: &str, suffix: &str) -> PathBuf {
    dir_of(state_dir).join(format!("{id}{suffix}"))
}

fn read_record(path: &Path) -> io::Result<Record> {
    let bytes = fs::read(path)?;
    serde_json::from_slice(&bytes).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} cannot be read: {error}", path.display()),
        )
    })
}

/// Writes `record` to `<id><suffix>` through a temp file: fsync, rename, then the folder's fsync. `faults` stops the
/// test build's process at the two points of the commit.
fn write_record(state_dir: &Path, record: &Record, suffix: &str, faults: bool) -> io::Result<()> {
    let dir = dir_of(state_dir);
    if !dir.is_dir() {
        fs::create_dir_all(&dir)?;
        ops::sync_dir(state_dir)?;
    }
    let (temp, mut file) = ops::create_temp(&dir)?;
    let bytes = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
    let staged = io::Write::write_all(&mut file, &bytes).and_then(|()| file.sync_all());
    drop(file);
    if faults {
        fault::at("intent_before_rename");
    }
    if let Err(error) =
        staged.and_then(|()| fs::rename(&temp, record_path(state_dir, &record.id, suffix)))
    {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if faults {
        fault::at("intent_before_dir_sync");
    }
    ops::sync_dir(&dir)
}

/// What an application of effects needs: the vault's folder and state, and the lock that proves the caller holds it.
pub(crate) struct Ctx<'a> {
    pub root: &'a Path,
    pub state_dir: &'a Path,
    pub base: &'a FileBaseStore,
    pub journal: &'a Journal,
    pub guard: &'a LockGuard,
}

/// What settling did.
#[derive(Default)]
pub(crate) struct Settled {
    /// The vault paths whose file the settling wrote or removed.
    pub changed: Vec<String>,
    /// Every record that is now done, in the order they were settled.
    pub done: Vec<Record>,
}

/// Settles every unfinished batch under the lock, oldest first.
pub(crate) fn settle_all(ctx: &Ctx) -> Result<Settled, BatchError> {
    let mut settled = Settled::default();
    let ids = pending_ids(ctx.state_dir).map_err(io_error("batches"))?;
    for id in ids {
        settle_one(ctx, &id, &mut settled)?;
    }
    Ok(settled)
}

/// `Vault::open`'s settling, before the scan: the vault lock is taken here.
pub(crate) fn settle_on_open(
    root: &Path,
    state_dir: &Path,
    base: &FileBaseStore,
    journal: &Journal,
) -> Result<(), VaultError> {
    if !has_unfinished(state_dir)
        .map_err(io_error("batches"))
        .map_err(VaultError::from)?
    {
        return Ok(());
    }
    let guard = LockGuard::acquire(root).map_err(BatchError::Lock)?;
    let ctx = Ctx {
        root,
        state_dir,
        base,
        journal,
        guard: &guard,
    };
    settle_all(&ctx)?;
    Ok(())
}

fn settle_one(ctx: &Ctx, id: &str, settled: &mut Settled) -> Result<(), BatchError> {
    let pending = record_path(ctx.state_dir, id, PENDING);
    let mut record = match read_record(&pending) {
        Ok(record) => record,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(pending_error(id, error)),
    };
    let done = record_path(ctx.state_dir, id, DONE);
    if done.exists() {
        // The crash fell between the rename to `.done.json` and the removal of the old name.
        fs::remove_file(&pending).map_err(|error| pending_error(id, error))?;
        return Ok(());
    }
    let tag = tag_of(id);
    let committed = ctx
        .journal
        .commits_with_op(&tag)
        .map_err(|error| pending_error(id, error))?;
    let intents = ctx
        .journal
        .intents_with_op(&tag)
        .map_err(|error| pending_error(id, error))?;
    let mut conflicts = Vec::new();
    for (applied, effect) in record.effects.iter().enumerate() {
        if fault::effects(applied) {
            return Err(pending_error(id, "settling stopped by the test hook"));
        }
        apply_effect(
            ctx,
            &record,
            effect,
            &committed,
            &intents,
            &mut conflicts,
            &mut settled.changed,
        )
        .map_err(|error| pending_error(id, error))?;
    }
    fault::at("effects_done");
    if !conflicts.is_empty() {
        record.reply["settled_with_conflict"] = Value::Array(conflicts);
    }
    if let Some(key) = &record.idempotency_key {
        let entry = idempotency::Entry {
            key: key.clone(),
            args_hash: record.args_hash.clone().unwrap_or_default(),
            reply: record.reply.clone(),
            t: record.t,
        };
        idempotency::store(ctx.state_dir, &record.writer, &entry)
            .map_err(|error| pending_error(id, error))?;
    }
    record.phase = Phase::Done;
    write_record(ctx.state_dir, &record, DONE, false).map_err(|error| pending_error(id, error))?;
    fs::remove_file(&pending).map_err(|error| pending_error(id, error))?;
    ops::sync_dir(&dir_of(ctx.state_dir)).map_err(|error| pending_error(id, error))?;
    settled.done.push(record);
    Ok(())
}

fn read_current(root: &Path, path: &str) -> io::Result<Option<Vec<u8>>> {
    match crate::read::read_file(root, path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(paths::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            Ok(None)
        }
        Err(error) => Err(io::Error::other(error.to_string())),
    }
}

fn has_line(lines: &[CommitLine], path: &str, new: Option<&str>, kind: Option<Kind>) -> bool {
    lines.iter().any(|line| {
        line.path == path && line.new.as_deref() == new && kind.is_none_or(|kind| line.kind == kind)
    })
}

fn change_of(
    record: &Record,
    path: &str,
    old: Option<&str>,
    new: Option<&str>,
    kind: Kind,
) -> Change {
    Change {
        path: path.to_owned(),
        old: old.map(str::to_owned),
        new: new.map(str::to_owned),
        kind,
        writer: record.writer.clone(),
        op: Some(tag_of(&record.id)),
    }
}

fn apply_effect(
    ctx: &Ctx,
    record: &Record,
    effect: &Effect,
    committed: &[CommitLine],
    intents: &[CommitLine],
    conflicts: &mut Vec<Value>,
    changed: &mut Vec<String>,
) -> io::Result<()> {
    match effect {
        Effect::Put {
            path,
            before,
            after,
        } => {
            let kind = if before.is_none() {
                Kind::Created
            } else {
                Kind::Applied
            };
            let change = change_of(record, path, before.as_deref(), Some(after), kind);
            if has_line(committed, path, Some(after), Some(kind)) {
                return Ok(()); // landed, and a later outside write may have replaced it since
            }
            let current = read_current(ctx.root, path)?;
            let current_rev = current.as_deref().map(revision_of);
            if current_rev.as_deref() == Some(after.as_str()) {
                // landed; only the `commit` line is missing
                ctx.journal.commit(ctx.guard, &change)?;
                changed.push(path.clone());
                return Ok(());
            }
            if current_rev == *before {
                let bytes = stored_bytes(ctx, after)?;
                if !has_line(intents, path, Some(after), Some(kind)) {
                    ctx.journal.intent(ctx.guard, &change)?;
                }
                ops::write_atomic(ctx.root, path, &bytes)?;
                ctx.journal.commit(ctx.guard, &change)?;
                changed.push(path.clone());
                return Ok(());
            }
            // A program outside Basa wrote the file after the crash: the effect is kept beside it.
            let existing = committed
                .iter()
                .find(|line| {
                    line.kind == Kind::ConflictCopy && line.new.as_deref() == Some(after.as_str())
                })
                .map(|line| line.path.clone());
            let copy = if let Some(copy) = existing {
                copy
            } else {
                let bytes = stored_bytes(ctx, after)?;
                let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
                let name = crate::write::free_copy_name(
                    &ctx.root.join(dir),
                    path,
                    &record.writer,
                    journal::unix_ms(),
                )?;
                let copy = vault_paths::join_path(&[dir, &name]);
                let change = change_of(record, &copy, None, Some(after), Kind::ConflictCopy);
                ctx.journal.intent(ctx.guard, &change)?;
                ops::write_atomic(ctx.root, &copy, &bytes)?;
                ctx.journal.commit(ctx.guard, &change)?;
                changed.push(copy.clone());
                copy
            };
            conflicts.push(json!({ "path": path, "copy": copy }));
        }
        Effect::Delete { path, before } => {
            let change = change_of(record, path, Some(before), None, Kind::Deleted);
            if has_line(committed, path, None, Some(Kind::Deleted)) {
                return Ok(());
            }
            let current = read_current(ctx.root, path)?;
            match current.as_deref().map(revision_of) {
                None => {
                    ctx.journal.commit(ctx.guard, &change)?;
                    changed.push(path.clone());
                }
                Some(rev) if rev == *before => {
                    if !has_line(intents, path, None, Some(Kind::Deleted)) {
                        ctx.journal.intent(ctx.guard, &change)?;
                    }
                    let abs = paths::resolve_entry(ctx.root, path)
                        .map_err(|error| io::Error::other(error.to_string()))?;
                    fs::remove_file(&abs)?;
                    if let Some(parent) = abs.parent() {
                        ops::sync_dir(parent)?;
                    }
                    ctx.journal.commit(ctx.guard, &change)?;
                    changed.push(path.clone());
                }
                Some(_) => {
                    // changed by a program outside Basa since: its file stays
                    conflicts.push(json!({ "path": path, "copy": Value::Null }));
                }
            }
        }
        Effect::Mkdir { path } => {
            let abs = paths::resolve_entry(ctx.root, path)
                .map_err(|error| io::Error::other(error.to_string()))?;
            fs::create_dir_all(&abs)?;
            if let Some(parent) = abs.parent() {
                ops::sync_dir(parent)?;
            }
            changed.push(path.clone());
        }
        Effect::Rmdir { path } => {
            let abs = paths::resolve_entry(ctx.root, path)
                .map_err(|error| io::Error::other(error.to_string()))?;
            // a folder that is not empty, or already gone, is left: an empty folder is all the batch wanted gone
            if fs::remove_dir(&abs).is_ok() {
                changed.push(path.clone());
                if let Some(parent) = abs.parent() {
                    ops::sync_dir(parent)?;
                }
            }
        }
    }
    Ok(())
}

fn stored_bytes(ctx: &Ctx, revision: &str) -> io::Result<Vec<u8>> {
    ctx.base.get(revision)?.ok_or_else(|| {
        io::Error::other(format!("the base store does not hold revision {revision}"))
    })
}

/// Deletes finished records older than the journal's retention and expired idempotency entries.
pub(crate) fn prune(state_dir: &Path) -> io::Result<()> {
    let now = journal::unix_ms();
    let retention = journal::RETENTION_DAYS * 86_400_000;
    if let Ok(entries) = fs::read_dir(dir_of(state_dir)) {
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.ends_with(DONE) {
                continue;
            }
            let expired = read_record(&entry.path())
                .is_ok_and(|record| now.saturating_sub(record.t) > retention);
            if expired {
                fs::remove_file(entry.path())?;
            }
        }
    }
    idempotency::prune(state_dir)
}

// ---------------------------------------------------------------------------------------------
// Planning in a scratch copy
// ---------------------------------------------------------------------------------------------

/// Whether the batch's copy and diff look at an entry: files and folders, `.trash/` and the own folder (or an older
/// vault's) at the root; no other hidden name, no temp file (SC-3, SC-4).
fn tracked(name: &str, at_root: bool, is_dir: bool) -> bool {
    if is_temp_file_name(name) {
        return false;
    }
    if name.starts_with('.') {
        return at_root && is_dir && [TRASH_DIR, OWN_DIR, legacy_layout::FOLDER].contains(&name);
    }
    true
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// Hard-links (or, across filesystems, copies) every tracked file of `real` into `scratch`, which is empty.
fn link_tree(real: &Path, scratch: &Path, dir: &str) -> io::Result<()> {
    for entry in fs::read_dir(real.join(dir))? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let kind = entry.file_type()?;
        if kind.is_symlink() || !tracked(&name, dir.is_empty(), kind.is_dir()) {
            continue;
        }
        let rel = join(dir, &name);
        if kind.is_dir() {
            fs::create_dir(scratch.join(&rel))?;
            link_tree(real, scratch, &rel)?;
        } else if kind.is_file() {
            let to = scratch.join(&rel);
            if fs::hard_link(entry.path(), &to).is_err() {
                fs::copy(entry.path(), &to)?;
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Listing {
    dirs: BTreeSet<String>,
    files: BTreeSet<String>,
}

fn list_tree(root: &Path, dir: &str, out: &mut Listing) -> io::Result<()> {
    for entry in fs::read_dir(root.join(dir))? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let kind = entry.file_type()?;
        if kind.is_symlink() || !tracked(&name, dir.is_empty(), kind.is_dir()) {
            continue;
        }
        let rel = join(dir, &name);
        if kind.is_dir() {
            out.dirs.insert(rel.clone());
            list_tree(root, &rel, out)?;
        } else if kind.is_file() {
            out.files.insert(rel);
        }
    }
    Ok(())
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    if ops::same_file(a, b)? {
        return Ok(true);
    }
    if fs::metadata(a)?.len() != fs::metadata(b)?.len() {
        return Ok(false);
    }
    Ok(fs::read(a)? == fs::read(b)?)
}

/// The effects that turn `real` into `scratch`, in the order they are applied: folders (shallow first), files
/// written, files removed, folders removed (deep first). A moved page is therefore written at its new place
/// before it is removed from the old one, so a stop in between never loses it. The bytes of every written file are
/// stored in `base` and synced, because the record names only their revision.
fn diff(real: &Path, scratch: &Path, base: &FileBaseStore) -> Result<Vec<Effect>, BatchError> {
    let (mut before, mut after) = (Listing::default(), Listing::default());
    list_tree(real, "", &mut before).map_err(io_error("scanning the workspace"))?;
    list_tree(scratch, "", &mut after).map_err(io_error("scanning the planned workspace"))?;
    let mut effects = Vec::new();
    for dir in after.dirs.difference(&before.dirs) {
        effects.push(Effect::Mkdir { path: dir.clone() });
    }
    for path in &after.files {
        if before.files.contains(path)
            && same_content(&real.join(path), &scratch.join(path))
                .map_err(io_error(path.clone()))?
        {
            continue;
        }
        let bytes = fs::read(scratch.join(path)).map_err(io_error(path.clone()))?;
        let old = if before.files.contains(path) {
            Some(revision_of(
                &fs::read(real.join(path)).map_err(io_error(path.clone()))?,
            ))
        } else {
            None
        };
        let revision = base
            .put_synced(&bytes)
            .map_err(io_error("the base store"))?;
        if old.as_deref() == Some(revision.as_str()) {
            continue;
        }
        effects.push(Effect::Put {
            path: path.clone(),
            before: old,
            after: revision,
        });
    }
    for path in before.files.difference(&after.files) {
        let bytes = fs::read(real.join(path)).map_err(io_error(path.clone()))?;
        effects.push(Effect::Delete {
            path: path.clone(),
            before: revision_of(&bytes),
        });
    }
    let mut removed: Vec<&String> = before.dirs.difference(&after.dirs).collect();
    removed.reverse();
    for dir in removed {
        effects.push(Effect::Rmdir { path: dir.clone() });
    }
    Ok(effects)
}

/// What a batch returns and remembers.
pub struct BatchMeta {
    pub writer: String,
    /// The key the batch is stored under. It is stored whenever the batch commits at least one effect, and, when the
    /// calls changed no file, only if `keep_without_effects` says that this reply stands for a call that landed.
    pub idempotency_key: Option<String>,
    /// Whether the key is stored although the calls changed no file (a no-op that applied); a refusal sets it false, so
    /// a corrected retry runs.
    pub keep_without_effects: bool,
    pub args_hash: Option<String>,
    /// The reply of the whole batch, as it will be returned.
    pub reply: Value,
}

/// How a batch ended.
pub struct Committed {
    /// The reply to return: the planned reply, with `settled_with_conflict` when the settling found a file written
    /// outside Basa.
    pub reply: Value,
    /// The batch's record, `None` when the calls changed no file and no record was needed.
    pub batch: Option<String>,
}

/// A batch that holds the vault lock from before its first call until it is done, with the scratch copy the calls run
/// on. Dropping it removes the scratch copy and releases the lock: nothing in the vault has changed unless `commit`
/// passed the commit point.
pub struct BatchPlan {
    // dropped after the body of `drop`: the scratch copy goes before the lock is released
    guard: LockGuard,
    id: String,
    work: PathBuf,
    scratch_root: PathBuf,
}

impl BatchPlan {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The commit: the scratch copy is compared with the vault, the effects are recorded (the commit point), applied
    /// and the record is finished. An error of `BatchError::Pending` comes after the commit point.
    pub fn commit(
        self,
        real: &mut Vault,
        scratch: Vault,
        meta: BatchMeta,
    ) -> Result<Committed, BatchError> {
        drop(scratch);
        let effects = diff(&real.root, &self.scratch_root, &real.base)?;
        if effects.is_empty() {
            if let Some(key) = meta
                .idempotency_key
                .as_ref()
                .filter(|_| meta.keep_without_effects)
            {
                let entry = idempotency::Entry {
                    key: key.clone(),
                    args_hash: meta.args_hash.clone().unwrap_or_default(),
                    reply: meta.reply.clone(),
                    t: journal::unix_ms(),
                };
                idempotency::store(&real.state_dir, &meta.writer, &entry)
                    .map_err(io_error("the idempotency entry"))?;
            }
            return Ok(Committed {
                reply: meta.reply,
                batch: None,
            });
        }
        let record = Record {
            id: self.id.clone(),
            phase: Phase::Intent,
            writer: meta.writer,
            idempotency_key: meta.idempotency_key,
            args_hash: meta.args_hash,
            t: journal::unix_ms(),
            effects,
            reply: meta.reply,
        };
        write_record(&real.state_dir, &record, PENDING, true)
            .map_err(io_error("the batch record"))?;
        // Past this line the batch will be completed.
        let ctx = Ctx {
            root: &real.root,
            state_dir: &real.state_dir,
            base: &real.base,
            journal: &real.journal,
            guard: &self.guard,
        };
        let settled = settle_all(&ctx)?;
        if !settled.changed.is_empty() {
            real.refresh(&settled.changed, &[]);
        }
        let done = settled.done.into_iter().find(|done| done.id == self.id);
        Ok(Committed {
            reply: done.map_or(record.reply, |done| done.reply),
            batch: Some(self.id.clone()),
        })
    }
}

impl Drop for BatchPlan {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.work);
    }
}

impl Vault {
    /// Settles every batch that a process left committed and not finished. It is a
    /// listing of `batches/` unless one is unfinished, and only then takes the vault lock. Every door of a process
    /// that already has the vault open calls it before a call, a sync walk, a snapshot and a page load, and when its
    /// watcher reports a change batch. A failure is `VaultError::BatchPending` and the vault is not served. Returns the
    /// ids of the pages the settling changed and removed in this vault's index (`Vault::refresh`'s answer), which a
    /// caller that publishes changes must not lose: the refresh that follows finds nothing new to report.
    pub fn settle_batches(&mut self) -> Result<(Vec<PageId>, Vec<PageId>), VaultError> {
        if !has_unfinished(&self.state_dir)
            .map_err(io_error("batches"))
            .map_err(VaultError::from)?
        {
            return Ok((Vec::new(), Vec::new()));
        }
        let guard = LockGuard::acquire(&self.root).map_err(BatchError::Lock)?;
        let ctx = Ctx {
            root: &self.root,
            state_dir: &self.state_dir,
            base: &self.base,
            journal: &self.journal,
            guard: &guard,
        };
        let settled = settle_all(&ctx)?;
        drop(guard);
        if settled.changed.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        Ok(self.refresh(&settled.changed, &[]))
    }

    /// Begins a batch: takes the vault lock, settles what is unfinished and returns the plan with a scratch vault, a
    /// copy of this one in the state directory, for the calls to run on. The lock is held until the plan is dropped.
    pub fn begin_batch(&mut self) -> Result<(BatchPlan, Vault), BatchError> {
        let guard = LockGuard::acquire(&self.root).map_err(BatchError::Lock)?;
        {
            let ctx = Ctx {
                root: &self.root,
                state_dir: &self.state_dir,
                base: &self.base,
                journal: &self.journal,
                guard: &guard,
            };
            settle_all(&ctx)?;
        }
        // The lock is ours, so every scratch copy in the folder belongs to a batch that died.
        let scratch_dir = dir_of(&self.state_dir).join(SCRATCH);
        let _ = fs::remove_dir_all(&scratch_dir);
        self.refresh(&[], &[]);
        let id = format!("{:012x}-{}", journal::unix_ms(), ops::random_hex12());
        let work = scratch_dir.join(&id);
        let scratch_root = work.join("vault");
        let scratch_state = work.join("state");
        for dir in [&scratch_root, &scratch_state] {
            fs::create_dir_all(dir).map_err(io_error("the scratch copy"))?;
        }
        let plan = BatchPlan {
            guard,
            id,
            work,
            scratch_root: scratch_root.clone(),
        };
        link_tree(&self.root, &scratch_root, "").map_err(io_error("the scratch copy"))?;
        let scratch = self
            .scratch(&scratch_root, &scratch_state)
            .map_err(|error| match error {
                VaultError::Io { path, source } => BatchError::Io {
                    what: path.display().to_string(),
                    source,
                },
                other => BatchError::Io {
                    what: "the scratch copy".into(),
                    source: io::Error::other(other.to_string()),
                },
            })?;
        Ok((plan, scratch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base_store::test_dir::TempDir;
    use crate::session::{OpenOptions, PageRef};
    use basa_core::ops::{Change as VaultChange, Outcome, Snapshot, WriteRequest};

    struct Fx {
        _dir: TempDir,
        root: PathBuf,
        state: PathBuf,
    }

    fn fixture() -> Fx {
        let dir = TempDir::new("batch");
        let root = dir.path().join("vault");
        let state = dir.path().join("state");
        fs::create_dir_all(&root).unwrap();
        for (name, id) in [("A.md", "aaaa"), ("B.md", "bbbb"), ("C.md", "cccc")] {
            fs::write(
                root.join(name),
                format!("---\nid: {id}\n---\nbody of {name}\n"),
            )
            .unwrap();
        }
        Fx {
            _dir: dir,
            root,
            state,
        }
    }

    fn open(fx: &Fx) -> Vault {
        Vault::open(
            &fx.root,
            OpenOptions {
                state_root: Some(fx.state.clone()),
            },
        )
        .unwrap()
    }

    fn replace(vault: &mut Vault, path: &str, bytes: &[u8]) -> basa_core::ops::WriteOutcome {
        let base = vault
            .read_page(&PageRef::Path(path.into()))
            .unwrap()
            .revision;
        vault.write(WriteRequest {
            path: path.into(),
            base: Some(base),
            change: VaultChange::Replace {
                bytes: bytes.to_vec(),
            },
            writer: "tester".into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        })
    }

    #[test]
    fn a_batch_lands_every_effect_or_none() {
        let fx = fixture();
        let mut vault = open(&fx);
        let (plan, mut scratch) = vault.begin_batch().unwrap();
        assert_eq!(
            replace(&mut scratch, "A.md", b"---\nid: aaaa\n---\nnew A\n").outcome,
            Outcome::Applied
        );
        assert_eq!(
            replace(&mut scratch, "B.md", b"---\nid: bbbb\n---\nnew B\n").outcome,
            Outcome::Applied
        );
        // nothing of the real vault changed while the calls ran
        assert_eq!(
            fs::read_to_string(fx.root.join("A.md")).unwrap(),
            "---\nid: aaaa\n---\nbody of A.md\n"
        );
        let meta = BatchMeta {
            writer: "tester".into(),
            idempotency_key: Some("k".into()),
            keep_without_effects: true,
            args_hash: Some("h".into()),
            reply: json!({ "outcome": "applied" }),
        };
        let committed = plan.commit(&mut vault, scratch, meta).unwrap();
        assert!(committed.batch.is_some());
        assert_eq!(
            fs::read_to_string(fx.root.join("A.md")).unwrap(),
            "---\nid: aaaa\n---\nnew A\n"
        );
        assert_eq!(
            fs::read_to_string(fx.root.join("B.md")).unwrap(),
            "---\nid: bbbb\n---\nnew B\n"
        );
        assert_eq!(
            fs::read_to_string(fx.root.join("C.md")).unwrap(),
            "---\nid: cccc\n---\nbody of C.md\n"
        );
        assert!(!has_unfinished(&fx.state_of(&vault)).unwrap());
        let lines = vault
            .journal
            .commits_with_op(&tag_of(&committed.batch.unwrap()))
            .unwrap();
        assert_eq!(lines.len(), 2, "one commit line per effect: {lines:?}");
        let entry = idempotency::lookup(vault.state_dir(), "tester", "k")
            .unwrap()
            .unwrap();
        assert_eq!(entry.args_hash, "h");
    }

    #[test]
    fn a_plan_that_is_dropped_changes_nothing() {
        let fx = fixture();
        let mut vault = open(&fx);
        let journal_before = journal_text(&vault);
        let (plan, mut scratch) = vault.begin_batch().unwrap();
        replace(&mut scratch, "A.md", b"---\nid: aaaa\n---\nnew A\n");
        drop(scratch);
        drop(plan);
        assert_eq!(
            fs::read_to_string(fx.root.join("A.md")).unwrap(),
            "---\nid: aaaa\n---\nbody of A.md\n"
        );
        assert_eq!(journal_text(&vault), journal_before);
        assert!(!has_unfinished(vault.state_dir()).unwrap());
    }

    fn journal_text(vault: &Vault) -> String {
        let dir = vault.state_dir().join("journal");
        let mut text = String::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                text.push_str(&fs::read_to_string(entry.path()).unwrap_or_default());
            }
        }
        text
    }

    impl Fx {
        fn state_of(&self, vault: &Vault) -> PathBuf {
            vault.state_dir().to_path_buf()
        }
    }

    /// A record as a killed process leaves it: written, with no effect applied.
    fn leave_pending(fx: &Fx, effects: Vec<Effect>, key: Option<&str>) -> (String, PathBuf) {
        let vault = open(fx);
        let id = "000000000001-aaaaaaaaaaaa".to_owned();
        let record = Record {
            id: id.clone(),
            phase: Phase::Intent,
            writer: "tester".into(),
            idempotency_key: key.map(str::to_owned),
            args_hash: Some("h".into()),
            t: journal::unix_ms(),
            effects,
            reply: json!({ "outcome": "applied", "batch": id }),
        };
        write_record(vault.state_dir(), &record, PENDING, false).unwrap();
        (id, vault.state_dir().to_path_buf())
    }

    fn put_of(vault: &Vault, root: &Path, path: &str, text: &str) -> Effect {
        let before = revision_of(&fs::read(root.join(path)).unwrap());
        let after = vault.base.put_synced(text.as_bytes()).unwrap();
        Effect::Put {
            path: path.into(),
            before: Some(before),
            after,
        }
    }

    #[test]
    fn open_finishes_a_record_that_has_no_effect_applied() {
        let fx = fixture();
        let seed = open(&fx);
        let effects = vec![
            put_of(&seed, &fx.root, "A.md", "---\nid: aaaa\n---\nnew A\n"),
            put_of(&seed, &fx.root, "B.md", "---\nid: bbbb\n---\nnew B\n"),
        ];
        drop(seed);
        let (id, state) = leave_pending(&fx, effects, Some("key-1"));
        assert!(has_unfinished(&state).unwrap());
        let vault = open(&fx);
        assert!(!has_unfinished(&state).unwrap());
        assert!(state.join(DIR).join(format!("{id}{DONE}")).exists());
        assert_eq!(
            fs::read_to_string(fx.root.join("B.md")).unwrap(),
            "---\nid: bbbb\n---\nnew B\n"
        );
        // the opened vault's index was scanned after the settling
        let read = vault.read_page(&PageRef::Id("aaaa".into())).unwrap();
        assert!(String::from_utf8(read.bytes).unwrap().contains("new A"));
        assert_eq!(
            vault.journal.commits_with_op(&tag_of(&id)).unwrap().len(),
            2
        );
        assert!(
            idempotency::lookup(&state, "tester", "key-1")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn a_file_that_landed_before_its_commit_line_gets_the_line_and_no_second_write() {
        let fx = fixture();
        let seed = open(&fx);
        let effect = put_of(&seed, &fx.root, "A.md", "---\nid: aaaa\n---\nnew A\n");
        drop(seed);
        // the process died after the rename and before the `commit` line
        fs::write(fx.root.join("A.md"), "---\nid: aaaa\n---\nnew A\n").unwrap();
        let (id, _) = leave_pending(&fx, vec![effect], None);
        let vault = open(&fx);
        assert_eq!(
            fs::read_to_string(fx.root.join("A.md")).unwrap(),
            "---\nid: aaaa\n---\nnew A\n"
        );
        assert_eq!(
            vault.journal.commits_with_op(&tag_of(&id)).unwrap().len(),
            1
        );
        assert!(
            vault
                .journal
                .intents_with_op(&tag_of(&id))
                .unwrap()
                .is_empty()
        );
        assert!(read_record(&vault.state_dir().join(DIR).join(format!("{id}{DONE}"))).is_ok());
    }

    /// A batch of three appends planned on a scratch copy, committed and stopped after `stop` effects.
    fn stopped_batch(fx: &Fx, stop: usize) -> Vault {
        let mut vault = open(fx);
        let (plan, mut scratch) = vault.begin_batch().unwrap();
        for (name, id) in [("A.md", "aaaa"), ("B.md", "bbbb"), ("C.md", "cccc")] {
            let out = replace(
                &mut scratch,
                name,
                format!("---\nid: {id}\n---\nnew {name}\n").as_bytes(),
            );
            assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        }
        stop_settling_after(Some(stop));
        let meta = BatchMeta {
            writer: "tester".into(),
            idempotency_key: Some("k".into()),
            keep_without_effects: true,
            args_hash: Some("h".into()),
            reply: json!({ "outcome": "applied" }),
        };
        let result = plan.commit(&mut vault, scratch, meta);
        stop_settling_after(None);
        assert!(
            matches!(result, Err(BatchError::Pending { .. })),
            "the batch stopped after {stop} effects"
        );
        vault
    }

    #[test]
    fn a_batch_stopped_between_any_two_file_commits_is_finished_by_the_next_open() {
        for stop in 0..3 {
            let fx = fixture();
            drop(stopped_batch(&fx, stop));
            let landed = ["A.md", "B.md", "C.md"]
                .iter()
                .filter(|name| {
                    fs::read_to_string(fx.root.join(name))
                        .unwrap()
                        .contains("new ")
                })
                .count();
            assert_eq!(landed, stop, "the files the batch had reached");
            let vault = open(&fx);
            for name in ["A.md", "B.md", "C.md"] {
                assert!(
                    fs::read_to_string(fx.root.join(name))
                        .unwrap()
                        .contains(&format!("new {name}")),
                    "{stop}: {name}"
                );
            }
            let done: Vec<String> = fs::read_dir(vault.state_dir().join(DIR))
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(DONE))
                .collect();
            assert_eq!(done.len(), 1, "{stop}: {done:?}");
            let id = done[0].strip_suffix(DONE).unwrap();
            assert_eq!(
                vault.journal.commits_with_op(&tag_of(id)).unwrap().len(),
                3,
                "{stop}: one commit per effect"
            );
            assert_eq!(
                vault.journal.intents_with_op(&tag_of(id)).unwrap().len(),
                3,
                "{stop}: one intent per effect"
            );
            assert!(!has_unfinished(vault.state_dir()).unwrap());
            assert!(
                idempotency::lookup(vault.state_dir(), "tester", "k")
                    .unwrap()
                    .is_some()
            );
        }
    }

    #[test]
    fn an_open_process_settles_a_batch_another_process_left_before_it_reads() {
        let fx = fixture();
        let mut open_vault = open(&fx);
        drop(stopped_batch(&fx, 1));
        // the other process landed A only: this one still has the vault open and its index is the old one
        open_vault.settle_batches().unwrap();
        let read = open_vault.read_page(&PageRef::Path("C.md".into())).unwrap();
        assert!(String::from_utf8(read.bytes).unwrap().contains("new C.md"));
        let indexed = open_vault.index().state.pages["cccc"].path.clone();
        assert_eq!(indexed, "C.md");
        assert!(!has_unfinished(open_vault.state_dir()).unwrap());
    }

    #[test]
    fn an_outside_write_to_a_target_is_kept_beside_it_as_a_conflict_copy() {
        let fx = fixture();
        let seed = open(&fx);
        let effects = vec![
            put_of(&seed, &fx.root, "A.md", "---\nid: aaaa\n---\nnew A\n"),
            put_of(&seed, &fx.root, "B.md", "---\nid: bbbb\n---\nnew B\n"),
        ];
        drop(seed);
        fs::write(
            fx.root.join("A.md"),
            "---\nid: aaaa\n---\nwritten by hand\n",
        )
        .unwrap();
        let (id, state) = leave_pending(&fx, effects, None);
        let _vault = open(&fx);
        assert_eq!(
            fs::read_to_string(fx.root.join("A.md")).unwrap(),
            "---\nid: aaaa\n---\nwritten by hand\n"
        );
        assert_eq!(
            fs::read_to_string(fx.root.join("B.md")).unwrap(),
            "---\nid: bbbb\n---\nnew B\n"
        );
        let done = read_record(&state.join(DIR).join(format!("{id}{DONE}"))).unwrap();
        let conflicts = done.reply["settled_with_conflict"].as_array().unwrap();
        assert_eq!(conflicts.len(), 1, "{done:?}");
        assert_eq!(conflicts[0]["path"], "A.md");
        let copy = conflicts[0]["copy"].as_str().unwrap();
        assert!(copy.starts_with("A (conflict tester "), "{copy}");
        assert!(
            fs::read_to_string(fx.root.join(copy))
                .unwrap()
                .contains("new A")
        );
    }

    #[test]
    fn open_fails_with_batch_pending_when_the_record_cannot_be_settled() {
        let fx = fixture();
        // the bytes of the effect are not in the base store
        let effects = vec![Effect::Put {
            path: "A.md".into(),
            before: Some(revision_of(&fs::read(fx.root.join("A.md")).unwrap())),
            after: "f".repeat(64),
        }];
        let (id, _) = leave_pending(&fx, effects, None);
        let error = Vault::open(
            &fx.root,
            OpenOptions {
                state_root: Some(fx.state.clone()),
            },
        )
        .map(|_| ())
        .unwrap_err();
        match error {
            VaultError::BatchPending { id: named, .. } => assert_eq!(named, id),
            other => panic!("{other}"),
        }
        assert_eq!(
            fs::read_to_string(fx.root.join("A.md")).unwrap(),
            "---\nid: aaaa\n---\nbody of A.md\n"
        );
    }

    #[test]
    fn a_moved_page_is_written_before_it_is_removed() {
        let fx = fixture();
        let mut vault = open(&fx);
        let (plan, mut scratch) = vault.begin_batch().unwrap();
        let base = scratch
            .read_page(&PageRef::Path("A.md".into()))
            .unwrap()
            .revision;
        let outcome = scratch.write(WriteRequest {
            path: "A.md".into(),
            base: Some(base),
            change: VaultChange::Trash,
            writer: "tester".into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        });
        assert_eq!(outcome.outcome, Outcome::Applied, "{outcome:?}");
        let meta = BatchMeta {
            writer: "tester".into(),
            idempotency_key: None,
            keep_without_effects: false,
            args_hash: None,
            reply: json!({}),
        };
        let committed = plan.commit(&mut vault, scratch, meta).unwrap();
        assert!(!fx.root.join("A.md").exists());
        let record = read_record(
            &vault
                .state_dir()
                .join(DIR)
                .join(format!("{}{DONE}", committed.batch.unwrap())),
        )
        .unwrap();
        let kinds: Vec<&str> = record
            .effects
            .iter()
            .map(|effect| match effect {
                Effect::Put { .. } => "put",
                Effect::Delete { .. } => "delete",
                Effect::Mkdir { .. } => "mkdir",
                Effect::Rmdir { .. } => "rmdir",
            })
            .collect();
        let put = kinds.iter().position(|kind| *kind == "put").unwrap();
        let delete = kinds.iter().position(|kind| *kind == "delete").unwrap();
        assert!(put < delete, "{kinds:?}");
    }
}
