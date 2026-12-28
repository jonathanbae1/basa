//! One sync cycle of a device.
//!
//! ```text
//! lock → walk L → manifest H → [new epoch: rebuild the base] → resume pending ops → plan → store, number and save
//! the ops (`planned`) → upload (`uploaded`) → push (`acked`) → manifest H' → adopt → save the base and drop the ops
//! ```
//!
//! Everything that matters survives a stop at any `state.json` write (`Hooks::checkpoint` lets a test stop at the
//! n-th): an op is numbered and its content stored before anything is sent, the hub replays an op it has seen by its
//! `(device, seq_no)`, and adoption is a guarded write that a second run finds already done.
//!
//! The vault mutex is held for single calls only: the walk, the hashing and every transfer run outside it.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use basa_core::ops::{
    Change, OnConflict, Outcome as VaultOutcome, RejectCode, Snapshot, WriteRequest,
};
use basa_core::vault_paths::is_page_file;
use basa_vault::session::Vault;
use basa_vault::sync_ops::SyncMove;
use basa_vault::sync_walk::{HashCache, walk};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::acks::{Acked, apply_acks, finalize_base, remove_item, replace_item};
use crate::hold::{self, HoldStatus};
use crate::paths::path_key;
use crate::planner::{Adopt, Advance, Base, BaseEntry, Entry, Plan, Reason, Side, SideName, plan};
use crate::protocol::{
    ItemRef, Manifest, ManifestEntry, Op, OpResult, Outcome, PushRequest, Revision,
};
use crate::state::{
    self, HubConfig, Pending, Phase, State, download_dir, lock_file, outgoing_dir, sync_dir,
};
use crate::transport::{BlobFetch, Transport, TransportError};

/// How many times a cycle starts over because a blob it wanted changed on the hub.
const MAX_ROUNDS: u32 = 3;
/// How many times one push is repeated with new `seq_no`s for ops whose base the hub did not have.
const MAX_PUSH_ATTEMPTS: u32 = 3;
/// `state.json` is written after this many adopted items.
const SAVE_EVERY: usize = 32;

// ---------------------------------------------------------------------------------------------------------------
// Options, hooks and the report
// ---------------------------------------------------------------------------------------------------------------

/// A `state.json` write boundary, for a hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// `epoch`, `planned`, `uploaded`, `acked`, `adopt` or `settled`.
    pub label: &'static str,
    /// `false` before the write (what the disk holds is the previous state), `true` after it.
    pub written: bool,
}

/// Test points inside a cycle. Production code leaves both empty.
#[derive(Clone, Copy, Default)]
pub struct Hooks<'a> {
    /// Called right after the local walk: the window in which a file changes between the snapshot and its upload.
    pub after_walk: Option<&'a dyn Fn()>,
    /// Called after the second manifest and before the first adoption: the window in which a person may type.
    pub before_adopt: Option<&'a dyn Fn()>,
    /// Called before and after every `state.json` write; a hook that panics simulates a stop at that boundary.
    pub checkpoint: Option<&'a dyn Fn(Checkpoint)>,
}

pub struct CycleOptions<'a> {
    /// The device's name, for the report. The hub knows the device by its token.
    pub device: &'a str,
    /// The writer of adopted changes in the vault's history.
    pub writer: &'a str,
    pub hooks: Hooks<'a>,
}

impl Default for CycleOptions<'_> {
    fn default() -> Self {
        CycleOptions {
            device: "",
            writer: basa_vault::versions::SYNC_WRITER,
            hooks: Hooks::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub puts: usize,
    pub moves: usize,
    pub deletes: usize,
}

/// An op the hub answered with a conflict: its version of the item stayed, the device's was kept as a copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConflictReport {
    pub path: String,
    pub conflict_file: Option<String>,
}

/// An item left for the next cycle, with its old base.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Deferred {
    pub path: String,
    pub reason: String,
}

/// An item the planner did not look at (a key collision, an incomplete directory).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExcludedReport {
    pub item: String,
    pub reason: String,
}

/// An op the hub refused outright; its item is planned again next cycle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RejectedReport {
    pub path: String,
    pub code: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct IncompleteDirs {
    pub local: Vec<String>,
    pub hub: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CycleReport {
    pub device: String,
    /// The hub epoch and `seq` the device's state names after the cycle.
    pub epoch: Option<String>,
    pub seq: u64,
    /// The hub had a new epoch (or the device never synced): the base was rebuilt by matching revisions.
    pub epoch_changed: bool,
    /// Every item of the hub's manifest was processed: `seq` was saved.
    pub complete: bool,
    pub pushed: Counts,
    pub adopted: Counts,
    /// The files other than pages (`.md`) this cycle wrote on the device, by vault-relative path: an adopted put and
    /// the destination of an adopted move. The device's shell tells its open views about them,
    /// because a page can link a file the same cycle adopts later. Not part of the CLI's JSON reply.
    #[serde(skip)]
    pub adopted_files: Vec<String>,
    /// Items whose base moved without a transfer (local and hub already agreed).
    pub advanced: usize,
    pub conflicts: Vec<ConflictReport>,
    pub rejected: Vec<RejectedReport>,
    pub deferred: Vec<Deferred>,
    pub excluded: Vec<ExcludedReport>,
    pub incomplete: IncompleteDirs,
    pub warnings: Vec<String>,
    /// The sync hold that stopped this cycle right after the cycle lock: nothing was walked or sent.
    pub held: Option<HoldStatus>,
    pub errors: Vec<String>,
    pub rounds: u32,
}

#[derive(Debug)]
struct CycleError(String);

impl From<io::Error> for CycleError {
    fn from(error: io::Error) -> Self {
        CycleError(error.to_string())
    }
}

impl From<TransportError> for CycleError {
    fn from(error: TransportError) -> Self {
        CycleError(error.to_string())
    }
}

impl From<basa_vault::lock::LockError> for CycleError {
    fn from(error: basa_vault::lock::LockError) -> Self {
        CycleError(error.to_string())
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T, CycleError> {
    Err(CycleError(message.into()))
}

fn lock_vault(vault: &Mutex<Vault>) -> MutexGuard<'_, Vault> {
    vault.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------------------------------------------

/// Runs one cycle. Failures stop the cycle and are in `errors`; what was saved stays saved, and the next cycle
/// resumes from `state.json`.
pub fn cycle(
    vault: &Mutex<Vault>,
    transport: &dyn Transport,
    opts: &CycleOptions<'_>,
) -> CycleReport {
    cycle_with_policy(vault, transport, opts, false)
}

/// Like `cycle`, but leave files over 15 MiB on the hub until explicitly requested.
pub fn mobile_cycle(
    vault: &Mutex<Vault>,
    transport: &dyn Transport,
    opts: &CycleOptions<'_>,
) -> CycleReport {
    cycle_with_policy(vault, transport, opts, true)
}

fn cycle_with_policy(
    vault: &Mutex<Vault>,
    transport: &dyn Transport,
    opts: &CycleOptions<'_>,
    on_demand: bool,
) -> CycleReport {
    let mut report = CycleReport {
        device: opts.device.to_owned(),
        ..CycleReport::default()
    };
    if let Err(CycleError(message)) = run(vault, transport, opts, &mut report, on_demand) {
        report.errors.push(message);
    }
    report
}

fn cycle_lock(state_dir: &Path) -> io::Result<File> {
    fs::create_dir_all(sync_dir(state_dir))?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_file(state_dir))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(io::Error::other(
            "another sync cycle is running on this workspace",
        )),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

const LARGE_FILE_BYTES: u64 = 15 * 1024 * 1024;

fn large_file(entry: &ManifestEntry) -> bool {
    entry.size > LARGE_FILE_BYTES
        && !is_page_file(&entry.path)
        && basa_vault::paths::validate_relative(&entry.path).is_ok()
}

#[derive(Debug)]
pub struct LargeFile {
    pub path: String,
    pub size: u64,
    pub downloaded: bool,
}

pub fn large_files(vault: &Mutex<Vault>) -> io::Result<Vec<LargeFile>> {
    let guard = lock_vault(vault);
    let state = State::load(guard.state_dir())?;
    state
        .large_files
        .into_iter()
        .filter(large_file)
        .map(|entry| {
            let path = basa_vault::paths::resolve_entry(guard.root(), &entry.path)
                .map_err(io::Error::other)?;
            Ok(LargeFile {
                downloaded: state
                    .base
                    .entries
                    .get(&path_key(&entry.path))
                    .is_some_and(|base| base.rev == entry.rev)
                    && path.try_exists()?,
                path: entry.path,
                size: entry.size,
            })
        })
        .collect()
}

/// A single-file transfer shares the cycle lock, checkpoint and hold. No push or walk.
pub fn download(vault: &Mutex<Vault>, transport: &dyn Transport, path: &str) -> io::Result<()> {
    transfer(vault, Some(transport), path)
}

/// Forget the base *before* unlinking. A stop either leaves a matching local copy (which
/// advances on the next walk) or no base and no copy (which cannot plan a deletion).
pub fn evict(vault: &Mutex<Vault>, path: &str) -> io::Result<()> {
    transfer(vault, None, path)
}

fn transfer(vault: &Mutex<Vault>, transport: Option<&dyn Transport>, path: &str) -> io::Result<()> {
    let dir = lock_vault(vault).state_dir().to_owned();
    let _lock = cycle_lock(&dir)?;
    let mut state = State::load(&dir)?;
    if hold::load(&dir)?.is_some() || !state.pending.is_empty() {
        return Err(io::Error::other(
            "Finish the pending sync before changing downloads.",
        ));
    }
    let entry = state
        .large_files
        .iter()
        .find(|e| e.path == path && large_file(e))
        .ok_or_else(|| io::Error::other("Sync to refresh this file's availability."))?;
    let key = path_key(path);
    let writer = basa_vault::versions::SYNC_WRITER;
    if let Some(transport) = transport {
        if state.base.entries.contains_key(&key) {
            return Err(io::Error::other("Sync first to reconcile local changes."));
        }
        let manifest = transport
            .manifest(None)
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other("Missing hub manifest."))?;
        let mut matches = manifest.entries.iter().filter(|e| path_key(&e.path) == key);
        if state.epoch.as_ref() != Some(&manifest.epoch)
            || matches.next() != Some(entry)
            || matches.next().is_some()
            || entry.rev.len() != 64
            || !entry.rev.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(io::Error::other(
                "The file changed on the hub. Sync and open it again.",
            ));
        }
        let download = download_dir(&dir);
        fs::create_dir_all(&download)?;
        let scratch = Scratch(download.join(".basa-tmp-demand"));
        if scratch.0.try_exists()? {
            fs::remove_file(&scratch.0)?;
        }
        if !matches!(
            transport
                .get_blob(&entry.rev, &scratch.0)
                .map_err(io::Error::other)?,
            BlobFetch::Found
        ) || fs::metadata(&scratch.0)?.len() != entry.size
            || sha256_file(&scratch.0)? != entry.rev
        {
            return Err(io::Error::other(
                "The download did not match the hub revision.",
            ));
        }
        let result = lock_vault(vault).sync_put_file_with(
            path,
            None,
            &scratch.0,
            writer,
            None,
            OnConflict::Reject,
            None,
        );
        if result.outcome != VaultOutcome::Applied {
            return Err(io::Error::other(
                "The workspace refused the download. Sync before trying again.",
            ));
        }
        state.base.insert(BaseEntry {
            path: path.to_owned(),
            rev: entry.rev.clone(),
            id: None,
        });
        return state.store(&dir);
    }

    let configured = HubConfig::load(&dir)?.map(|config| config.url);
    if state.confirmed_hub.is_none() || state.confirmed_hub != configured {
        return Err(io::Error::other(
            "Sync with this hub before removing the download.",
        ));
    }
    let base = state
        .base
        .entries
        .remove(&key)
        .filter(|base| base.path == path && base.rev == entry.rev)
        .ok_or_else(|| io::Error::other("Only a synced download can be removed."))?;
    state.store(&dir)?;
    let result = lock_vault(vault).sync_delete(path, base.rev.clone(), writer, None);
    if result.outcome != VaultOutcome::Applied {
        state.base.insert(base);
        state.store(&dir)?;
        return Err(io::Error::other(
            "The workspace kept this file. Sync local changes first.",
        ));
    }
    Ok(())
}

fn run(
    vault: &Mutex<Vault>,
    transport: &dyn Transport,
    opts: &CycleOptions<'_>,
    report: &mut CycleReport,
    on_demand: bool,
) -> Result<(), CycleError> {
    let (root, state_dir) = {
        let guard = lock_vault(vault);
        (guard.root().to_path_buf(), guard.state_dir().to_path_buf())
    };
    let lock = cycle_lock(&state_dir)?;
    let hub_url = HubConfig::load(&state_dir)
        .ok()
        .flatten()
        .map(|config| config.url);
    let state = State::load(&state_dir)?;
    if let Some(hold) = hold::load(&state_dir)? {
        report.held = Some(hold.status(hold::now_ms()));
        report.epoch = state.epoch;
        report.seq = state.seq;
        return Ok(());
    }
    let mut synced: HashSet<Revision> = state
        .pending
        .iter()
        .flat_map(|p| p.revs.iter().cloned())
        .collect();
    synced.extend(
        state
            .base
            .entries
            .values()
            .filter(|e| is_page_file(&e.path))
            .map(|e| e.rev.clone()),
    );
    let mut engine = Engine {
        vault,
        transport,
        opts,
        on_demand,
        root,
        state_dir,
        hub_url,
        state,
        synced,
        retain: HashMap::new(),
        report,
        scratch: 0,
        replan: false,
        round_clean: true,
    };
    engine.clean_scratch()?;
    let mut outcome = Ok(());
    for round in 1..=MAX_ROUNDS {
        engine.report.rounds = round;
        engine.replan = false;
        engine.round_clean = true;
        outcome = engine.round();
        if outcome.is_err() || !engine.replan {
            break;
        }
    }
    engine.report.epoch.clone_from(&engine.state.epoch);
    engine.report.seq = engine.state.seq;
    drop(lock);
    outcome
}

// ---------------------------------------------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------------------------------------------

/// A scratch file removed when it goes out of scope.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

enum Fetched {
    Ready(Scratch),
    /// `404`: the file changed on the hub since the manifest.
    NotFound,
    /// The bytes did not hash to the revision.
    Corrupt,
}

enum Adoption {
    Settled,
    Deferred(String),
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(basa_core::ops::hex(&hasher.finalize()));
        }
        hasher.update(&buffer[..n]);
    }
}

fn sha256_bytes(bytes: &[u8]) -> String {
    basa_core::ops::hex(&Sha256::digest(bytes))
}

/// Copies `src` to `dst` (created, `fsync`ed) and returns the SHA-256 of what it copied; memory stays at one buffer.
fn copy_hashed(src: &Path, dst: &Path) -> io::Result<String> {
    let mut from = File::open(src)?;
    let mut to = File::create(dst)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let n = from.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        to.write_all(&buffer[..n])?;
    }
    to.sync_all()?;
    Ok(basa_core::ops::hex(&hasher.finalize()))
}

/// The revisions an op uploads: a `put`'s content, and the content of each page move (the hub can recreate a page
/// it lost from it). A file move uploads nothing: the hub holds the file.
fn uploads(op: &Op) -> Vec<&str> {
    match op {
        Op::Put { put, .. } => vec![put.rev.as_str()],
        Op::Moves { moves, .. } => moves
            .iter()
            .filter(|m| matches!(m.item, ItemRef::Id { .. }))
            .map(|m| m.rev.as_str())
            .collect(),
        Op::Delete { .. } => Vec::new(),
    }
}

/// The Markdown revisions an op names, which the base store must hold: a page put's content and base, and the
/// content of each page move. Other uploads wait in `outgoing/` and are not in the base store.
fn markdown_revs(op: &Op) -> Vec<Revision> {
    let mut out: Vec<Revision> = Vec::new();
    match op {
        Op::Put { put, .. } => {
            if is_page_file(&put.path) {
                out.push(put.rev.clone());
                out.extend(put.base.clone());
            }
        }
        Op::Moves { moves, .. } => {
            out.extend(
                moves
                    .iter()
                    .filter(|m| matches!(m.item, ItemRef::Id { .. }))
                    .map(|m| m.rev.clone()),
            );
        }
        Op::Delete { .. } => {}
    }
    out.sort();
    out.dedup();
    out
}

/// How many results the hub gives for an op: one, or one per move.
fn result_count(op: &Op) -> usize {
    match op {
        Op::Moves { moves, .. } => moves.len(),
        Op::Put { .. } | Op::Delete { .. } => 1,
    }
}

fn set_seq_no(op: &mut Op, new: u64) {
    match op {
        Op::Put { seq_no, .. } | Op::Moves { seq_no, .. } | Op::Delete { seq_no, .. } => {
            *seq_no = new;
        }
    }
}

fn is_base_missing(result: &OpResult) -> bool {
    result.outcome == Outcome::Rejected && result.code.as_deref() == Some("base_missing")
}

/// The path an op or an item is named by in a report.
fn item_label(item: &ItemRef) -> String {
    match item {
        ItemRef::Id { id } => id.clone(),
        ItemRef::Path { path } => path.clone(),
    }
}

fn op_label(op: &Op) -> String {
    match op {
        Op::Put { put, .. } => put.path.clone(),
        Op::Moves { moves, .. } => moves
            .iter()
            .map(|m| m.to.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        Op::Delete { delete, .. } => item_label(&delete.item),
    }
}

fn excluded_report(item: &ItemRef, reason: &Reason) -> ExcludedReport {
    let side = |side: &SideName| match side {
        SideName::Local => "the device",
        SideName::Hub => "the hub",
    };
    let reason = match reason {
        Reason::KeyCollision { side: s, paths, .. } => {
            format!(
                "key_collision: {} has {} under one name",
                side(s),
                paths.join(" and ")
            )
        }
        Reason::Incomplete { side: s, dir } => {
            format!(
                "incomplete_directory: {} could not read {dir} completely",
                side(s)
            )
        }
    };
    ExcludedReport {
        item: item_label(item),
        reason,
    }
}

struct Engine<'a> {
    vault: &'a Mutex<Vault>,
    transport: &'a dyn Transport,
    opts: &'a CycleOptions<'a>,
    on_demand: bool,
    root: PathBuf,
    state_dir: PathBuf,
    hub_url: Option<String>,
    state: State,
    /// Markdown revisions known to be in the base store with `fsync`: what the persisted state names.
    synced: HashSet<Revision>,
    /// Markdown bytes the next `state.json` write must store first.
    retain: HashMap<Revision, Vec<u8>>,
    report: &'a mut CycleReport,
    scratch: u64,
    /// A blob the manifest listed was gone: run the round again with fresh snapshots.
    replan: bool,
    /// Nothing of this round was deferred, refused or left for later.
    round_clean: bool,
}

impl Engine<'_> {
    // ---- the round -------------------------------------------------------------------------------------------

    fn round(&mut self) -> Result<(), CycleError> {
        let local = self.walk();
        if let Some(hook) = self.opts.hooks.after_walk {
            hook();
        }
        let mut hub = self.manifest()?;
        self.report.incomplete = IncompleteDirs {
            local: local.incomplete.clone(),
            hub: hub.incomplete.clone(),
        };
        if self.state.epoch.as_deref() != Some(hub.epoch.as_str()) {
            self.new_epoch(&local, &hub)?;
        }
        if self.resume(&hub)? {
            hub = self.manifest()?;
            if self.new_epoch_mid_cycle(&local, &hub)? {
                return Ok(());
            }
        }
        if self.plan_and_push(&local, &hub)? {
            hub = self.manifest()?;
            if self.new_epoch_mid_cycle(&local, &hub)? {
                return Ok(());
            }
        }
        self.adopt_and_settle(&local, &hub)
    }

    /// The hub's epoch changed while the round was running: rebuild the base for the new epoch and plan again,
    /// rather than comparing the old base with the new epoch's manifest and adopting absences as deletions.
    fn new_epoch_mid_cycle(&mut self, local: &Side, hub: &Manifest) -> Result<bool, CycleError> {
        if self.state.epoch.as_deref() == Some(hub.epoch.as_str()) {
            return Ok(false);
        }
        self.new_epoch(local, hub)?;
        self.replan = true;
        Ok(true)
    }

    fn walk(&mut self) -> Side {
        let mut cache = HashCache::load(&self.state_dir);
        let walked = walk(&self.root, &mut cache);
        if let Err(error) = cache.save(&self.state_dir) {
            self.report
                .warnings
                .push(format!("the hash cache was not saved: {error}"));
        }
        Side {
            entries: walked
                .entries
                .into_iter()
                .map(|e| Entry {
                    path: e.path,
                    rev: e.rev,
                    size: e.size,
                    id: e.id,
                })
                .collect(),
            incomplete: walked.incomplete,
        }
    }

    fn manifest(&self) -> Result<Manifest, CycleError> {
        match self.transport.manifest(None)? {
            Some(manifest) => Ok(manifest),
            None => fail("the hub answered 304 to a manifest request without a condition"),
        }
    }

    fn hook(&self, label: &'static str, written: bool) {
        if let Some(hook) = self.opts.hooks.checkpoint {
            hook(Checkpoint { label, written });
        }
    }

    // ---- state.json ------------------------------------------------------------------------------------------

    /// Writes `state.json`: first stores (with `fsync`) every Markdown revision it newly names, under the vault
    /// lock, so the base store's sweep sees either the pin or the fresh entry.
    fn save(&mut self, label: &'static str) -> Result<(), CycleError> {
        self.hook(label, false);
        let mut needed: Vec<(Revision, Vec<u8>)> = Vec::new();
        let mut named: Vec<(Revision, Option<String>)> = Vec::new();
        for entry in self
            .state
            .base
            .entries
            .values()
            .filter(|e| is_page_file(&e.path))
        {
            named.push((entry.rev.clone(), Some(entry.path.clone())));
        }
        for rev in self.state.pending.iter().flat_map(|p| p.revs.iter()) {
            named.push((rev.clone(), None));
        }
        {
            let vault = lock_vault(self.vault);
            for (rev, path) in named {
                if self.synced.contains(&rev) || needed.iter().any(|(r, _)| *r == rev) {
                    continue;
                }
                let bytes = self
                    .retain
                    .get(&rev)
                    .cloned()
                    .or_else(|| vault.read_revision(&rev))
                    .or_else(|| {
                        let bytes = fs::read(self.root.join(path.as_deref()?)).ok()?;
                        (sha256_bytes(&bytes) == rev).then_some(bytes)
                    });
                match bytes {
                    Some(bytes) => needed.push((rev, bytes)),
                    None => {
                        return fail(format!(
                            "the content of revision {rev} is not stored, so state.json cannot name it"
                        ));
                    }
                }
            }
            let state = &self.state;
            let state_dir = &self.state_dir;
            vault.with_lock(|_| -> io::Result<()> {
                for (rev, bytes) in &needed {
                    let stored = vault.retain_synced(bytes)?;
                    if &stored != rev {
                        return Err(io::Error::other("the base store returned another revision"));
                    }
                }
                state.store(state_dir)
            })??;
        }
        for (rev, _) in needed {
            self.retain.remove(&rev);
            self.synced.insert(rev);
        }
        self.hook(label, true);
        Ok(())
    }

    /// Removes what no pending op needs from `outgoing/` and everything in `download/`.
    fn clean_scratch(&mut self) -> Result<(), CycleError> {
        let wanted: HashSet<&str> = self
            .state
            .pending
            .iter()
            .flat_map(|p| uploads(&p.request))
            .collect();
        for (dir, keep_wanted) in [
            (outgoing_dir(&self.state_dir), true),
            (download_dir(&self.state_dir), false),
        ] {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !(keep_wanted && wanted.contains(name.as_str())) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        Ok(())
    }

    // ---- a new epoch -----------------------------------------------------------------------------------------

    /// The base is unknown for this hub: rebuild it from the entries both sides hold with one revision at one path
    /// key, and forget the pending ops (they are numbered for another hub). Nothing is inferred as deleted: an item
    /// the base lacks is created where it is missing, never removed.
    fn new_epoch(&mut self, local: &Side, hub: &Manifest) -> Result<(), CycleError> {
        self.report.epoch_changed = self.state.epoch.is_some();
        let mut hub_at: HashMap<String, &ManifestEntry> = HashMap::new();
        let mut hub_keys: HashMap<String, usize> = HashMap::new();
        for entry in &hub.entries {
            let key = path_key(&entry.path);
            *hub_keys.entry(key.clone()).or_default() += 1;
            hub_at.insert(key, entry);
        }
        let mut local_keys: HashMap<String, usize> = HashMap::new();
        for entry in &local.entries {
            *local_keys.entry(path_key(&entry.path)).or_default() += 1;
        }
        let mut base = Base::default();
        for entry in &local.entries {
            let key = path_key(&entry.path);
            if local_keys[&key] != 1 || hub_keys.get(&key) != Some(&1) {
                continue;
            }
            let Some(other) = hub_at.get(&key).filter(|h| h.rev == entry.rev) else {
                continue;
            };
            if is_page_file(&entry.path) {
                match fs::read(self.root.join(&entry.path)) {
                    Ok(bytes) if sha256_bytes(&bytes) == entry.rev => {
                        self.retain.insert(entry.rev.clone(), bytes);
                    }
                    _ => continue,
                }
            }
            let id = entry.id.clone().filter(|id| other.id.as_ref() == Some(id));
            base.insert(BaseEntry {
                path: entry.path.clone(),
                rev: entry.rev.clone(),
                id,
            });
        }
        self.state.base = base;
        self.state.large_files.clear();
        self.state.pending.clear();
        self.state.acked_through = self.state.next_op - 1;
        self.state.epoch = Some(hub.epoch.clone());
        self.state.seq = 0;
        self.save("epoch")?;
        self.clean_scratch()
    }

    // ---- resume, plan, store, upload, push ------------------------------------------------------------------------

    /// Ops left by an earlier cycle go on from their phase. True when ops were pushed (the manifest is then stale).
    fn resume(&mut self, hub: &Manifest) -> Result<bool, CycleError> {
        if self.state.pending.iter().any(|p| p.phase == Phase::Planned) {
            self.upload_planned(hub)?;
        }
        if self
            .state
            .pending
            .iter()
            .any(|p| p.phase == Phase::Uploaded)
        {
            self.push_uploaded()?;
            return Ok(true);
        }
        Ok(false)
    }

    fn plan_and_push(&mut self, local: &Side, hub: &Manifest) -> Result<bool, CycleError> {
        let acked = apply_acks(&self.state.base, &self.state.pending);
        let hub_side = Side {
            entries: hub.entries.clone(),
            incomplete: hub.incomplete.clone(),
        };
        let mut plan = plan(&acked.base, local, &hub_side);
        self.stage(&mut plan, local, &acked.base)?;
        let ops = plan.ops(self.state.next_op);
        if ops.is_empty() {
            return Ok(false);
        }
        let by_path: HashMap<&str, &Entry> =
            local.entries.iter().map(|e| (e.path.as_str(), e)).collect();
        let captured_at = |path: &str| {
            by_path.get(path).map(|e| BaseEntry {
                path: e.path.clone(),
                rev: e.rev.clone(),
                id: e.id.clone(),
            })
        };
        for op in ops {
            let captured = match &op {
                Op::Put { put, .. } => {
                    self.report.pushed.puts += 1;
                    vec![captured_at(&put.path)]
                }
                Op::Moves { moves, .. } => {
                    self.report.pushed.moves += moves.len();
                    moves.iter().map(|m| captured_at(&m.to)).collect()
                }
                Op::Delete { .. } => {
                    self.report.pushed.deletes += 1;
                    Vec::new()
                }
            };
            let revs = markdown_revs(&op);
            self.state.pending.push(Pending {
                request: op,
                phase: Phase::Planned,
                captured,
                revs,
                results: None,
            });
            self.state.next_op += 1;
        }
        self.save("planned")?;
        self.upload_planned(hub)?;
        self.push_uploaded()?;
        Ok(true)
    }

    /// Stores the content of every put and page move of `plan` locally (step 4). An item whose file changed since
    /// the walk is dropped from the plan: it is planned again next cycle. A delete is checked again.
    fn stage(&mut self, plan: &mut Plan, local: &Side, base: &Base) -> Result<(), CycleError> {
        fs::create_dir_all(outgoing_dir(&self.state_dir))?;
        let by_path: HashMap<&str, &Entry> =
            local.entries.iter().map(|e| (e.path.as_str(), e)).collect();
        let mut kept = Vec::with_capacity(plan.puts.len());
        for mut put in std::mem::take(&mut plan.puts) {
            match self.stage_content(&put.path, &put.rev) {
                Ok(true) => {}
                Ok(false) => {
                    self.defer(&put.path, "the file changed while the cycle ran");
                    continue;
                }
                Err(error) => {
                    self.defer(
                        &put.path,
                        format!("the file could not be read for upload: {error}"),
                    );
                    continue;
                }
            }
            if let Some(base) = put.base.clone()
                && is_page_file(&put.path)
                && !self.has_revision(&base)
            {
                // The base bytes are gone from the base store: the hub cannot merge against them. A put without a
                // base keeps the device's version as a conflict copy instead of losing it.
                put.base = None;
            }
            kept.push(put);
        }
        plan.puts = kept;
        let mut kept = Vec::with_capacity(plan.moves.len());
        for m in std::mem::take(&mut plan.moves) {
            if matches!(m.item, ItemRef::Id { .. }) && by_path.contains_key(m.to.as_str()) {
                match self.stage_content(&m.to, &m.rev) {
                    Ok(true) => {}
                    Ok(false) => {
                        self.defer(&m.to, "the file changed while the cycle ran");
                        continue;
                    }
                    Err(error) => {
                        self.defer(
                            &m.to,
                            format!("the file could not be read for upload: {error}"),
                        );
                        continue;
                    }
                }
            }
            kept.push(m);
        }
        plan.moves = kept;
        self.recheck_deletes(plan, base)
    }

    /// A delete is planned from what the walk did not list, and a file moved or put back while the walk ran is not
    /// listed at either place. Before the hub is told to delete it, each item is looked for again under
    /// the vault lock, so a coordinated move cannot run in between: a page whose id the index places at a path that
    /// is there, or an item whose base path is there again, is dropped from the plan and deferred. "There" is anything
    /// but a definite absence ([`still_there`]). A false alarm (an index not yet refreshed) only delays the delete to
    /// the next cycle; the base is left as it was.
    fn recheck_deletes(&mut self, plan: &mut Plan, base: &Base) -> Result<(), CycleError> {
        if plan.deletes.is_empty() {
            return Ok(());
        }
        let deletes = std::mem::take(&mut plan.deletes);
        let present: Vec<Option<String>> = {
            let vault = lock_vault(self.vault);
            vault.with_lock(|_| {
                deletes
                    .iter()
                    .map(|delete| {
                        let (base_path, indexed) = match &delete.item {
                            ItemRef::Id { id } => (
                                base.entries
                                    .values()
                                    .find(|e| e.id.as_ref() == Some(id))
                                    .map(|e| e.path.clone()),
                                vault
                                    .index()
                                    .state
                                    .pages
                                    .get(id)
                                    .map(|meta| meta.path.clone()),
                            ),
                            ItemRef::Path { path } => (Some(path.clone()), None),
                        };
                        [indexed, base_path]
                            .into_iter()
                            .flatten()
                            .find(|path| still_there(&self.root.join(path)))
                    })
                    .collect()
            })?
        };
        for (delete, found) in deletes.into_iter().zip(present) {
            match found {
                Some(path) => self.defer(
                    &path,
                    "the item is still on this device: it moved or came back while the cycle ran",
                ),
                None => plan.deletes.push(delete),
            }
        }
        Ok(())
    }

    fn has_revision(&self, rev: &str) -> bool {
        self.synced.contains(rev)
            || self.retain.contains_key(rev)
            || lock_vault(self.vault).read_revision(rev).is_some()
    }

    /// Makes `outgoing/<rev>` from the local file at `path`, which must still hold `rev`. A page is also kept in
    /// memory for the base store. False when the file no longer holds `rev`.
    fn stage_content(&mut self, path: &str, rev: &str) -> io::Result<bool> {
        let abs = self.root.join(path);
        let target = outgoing_dir(&self.state_dir).join(rev);
        if is_page_file(path) {
            let bytes = fs::read(&abs)?;
            if sha256_bytes(&bytes) != rev {
                return Ok(false);
            }
            if !target.exists() {
                state::write_atomic(&target, &bytes)?;
            }
            self.retain.insert(rev.to_owned(), bytes);
            return Ok(true);
        }
        if target.exists() {
            return Ok(true);
        }
        let part = target.with_extension("part");
        let hash = copy_hashed(&abs, &part).inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })?;
        if hash != rev {
            let _ = fs::remove_file(&part);
            return Ok(false);
        }
        fs::rename(&part, &target)?;
        state::sync_directory(&outgoing_dir(&self.state_dir))?;
        Ok(true)
    }

    /// Uploads the revisions of `planned` ops the hub does not list, then marks the ops `uploaded` (step 5).
    fn upload_planned(&mut self, hub: &Manifest) -> Result<(), CycleError> {
        let listed: HashSet<&str> = hub.entries.iter().map(|e| e.rev.as_str()).collect();
        let mut todo: Vec<String> = Vec::new();
        for p in self
            .state
            .pending
            .iter()
            .filter(|p| p.phase == Phase::Planned)
        {
            for rev in uploads(&p.request) {
                if !listed.contains(rev) && !todo.iter().any(|r| r == rev) {
                    todo.push(rev.to_owned());
                }
            }
        }
        for rev in todo {
            let source = outgoing_dir(&self.state_dir).join(&rev);
            if !source.is_file() {
                return fail(format!(
                    "the copy of revision {rev} waiting for upload is missing"
                ));
            }
            self.transport.put_blob(&rev, &source)?;
        }
        for p in self
            .state
            .pending
            .iter_mut()
            .filter(|p| p.phase == Phase::Planned)
        {
            p.phase = Phase::Uploaded;
        }
        self.save("uploaded")
    }

    /// Pushes every `uploaded` op in order and records the answers (step 6). An op the hub could not apply for want
    /// of its base is sent again with a new `seq_no` after the base is uploaded.
    fn push_uploaded(&mut self) -> Result<(), CycleError> {
        for attempt in 1..=MAX_PUSH_ATTEMPTS {
            let ops: Vec<Op> = self
                .state
                .pending
                .iter()
                .filter(|p| p.phase == Phase::Uploaded)
                .map(|p| p.request.clone())
                .collect();
            if ops.is_empty() {
                return Ok(());
            }
            let request = PushRequest {
                acked_through: self.state.acked_through,
                ops,
            };
            let reply = self.transport.push(&request)?;
            let mut answers = reply.results.into_iter();
            let mut resend: Vec<usize> = Vec::new();
            for (i, p) in self
                .state
                .pending
                .iter_mut()
                .enumerate()
                .filter(|(_, p)| p.phase == Phase::Uploaded)
            {
                let seq_no = p.request.seq_no();
                let mine: Vec<OpResult> = answers.by_ref().take(result_count(&p.request)).collect();
                if mine.len() != result_count(&p.request) || mine.iter().any(|r| r.seq_no != seq_no)
                {
                    return fail(format!("the hub's reply does not answer op {seq_no}"));
                }
                if attempt < MAX_PUSH_ATTEMPTS && mine.iter().any(is_base_missing) {
                    resend.push(i);
                } else {
                    p.results = Some(mine);
                    p.phase = Phase::Acked;
                }
            }
            if answers.next().is_some() {
                return fail("the hub's reply has more results than ops");
            }
            for i in &resend {
                self.renumber(*i)?;
            }
            self.state.pending.sort_by_key(|p| p.request.seq_no());
            self.save("acked")?;
            if resend.is_empty() {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Gives the op at `index` a new `seq_no` and makes sure the hub has its base.
    fn renumber(&mut self, index: usize) -> Result<(), CycleError> {
        let new = self.state.next_op;
        self.state.next_op += 1;
        let mut upload: Option<Revision> = None;
        {
            let pending = &mut self.state.pending[index];
            set_seq_no(&mut pending.request, new);
            if let Op::Put { put, .. } = &mut pending.request
                && let Some(base) = put.base.clone()
            {
                let bytes = lock_vault(self.vault).read_revision(&base);
                match bytes {
                    Some(bytes) => {
                        let target = outgoing_dir(&self.state_dir).join(&base);
                        if !target.exists() {
                            state::write_atomic(&target, &bytes)?;
                        }
                        upload = Some(base);
                    }
                    // Nothing to merge against: the hub keeps the device's version as a conflict copy.
                    None => put.base = None,
                }
            }
        }
        if let Some(base) = upload {
            self.transport
                .put_blob(&base, &outgoing_dir(&self.state_dir).join(&base))?;
        }
        Ok(())
    }

    // ---- adoption ----------------------------------------------------------------------------------------------

    fn defer(&mut self, path: &str, reason: impl Into<String>) {
        self.round_clean = false;
        self.report.deferred.push(Deferred {
            path: path.to_owned(),
            reason: reason.into(),
        });
    }

    fn fetch(&mut self, rev: &str) -> Result<Fetched, CycleError> {
        let dir = download_dir(&self.state_dir);
        fs::create_dir_all(&dir)?;
        self.scratch += 1;
        let path = dir.join(format!(".basa-tmp-{}-{}", std::process::id(), self.scratch));
        let scratch = Scratch(path.clone());
        match self.transport.get_blob(rev, &path)? {
            BlobFetch::NotFound => Ok(Fetched::NotFound),
            BlobFetch::Found => {
                if sha256_file(&path)? == rev {
                    Ok(Fetched::Ready(scratch))
                } else {
                    Ok(Fetched::Corrupt)
                }
            }
        }
    }

    /// The guarded write of the hub's content at `path`, which the device last saw as `captured`, journaled as
    /// `writer`.
    fn adopt_put(
        &mut self,
        path: &str,
        rev: &str,
        captured: Option<&str>,
        writer: &str,
    ) -> Result<Adoption, CycleError> {
        let scratch = match self.fetch(rev)? {
            Fetched::Ready(scratch) => scratch,
            Fetched::NotFound => {
                self.replan = true;
                return Ok(Adoption::Deferred(
                    "the hub's file changed after its manifest was read".into(),
                ));
            }
            Fetched::Corrupt => {
                return Ok(Adoption::Deferred(
                    "the downloaded bytes do not match their revision".into(),
                ));
            }
        };
        if is_page_file(path) {
            let bytes = fs::read(&scratch.0)?;
            let request = WriteRequest {
                path: path.to_owned(),
                base: captured.map(str::to_owned),
                change: Change::Replace {
                    bytes: bytes.clone(),
                },
                writer: writer.to_owned(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::Reject,
                tag: None,
                conflict_name: None,
            };
            // The hub's bytes as they are, in the trash or out of it: no id of this
            // device's is added, so the page keeps the one id the hub gave it.
            let outcome = lock_vault(self.vault).sync_adopt_page(request);
            drop(scratch);
            return Ok(match outcome.outcome {
                VaultOutcome::Applied | VaultOutcome::Merged => {
                    self.retain.insert(rev.to_owned(), bytes);
                    Adoption::Settled
                }
                VaultOutcome::Conflict => {
                    Adoption::Deferred("the page was edited here and conflicts".into())
                }
                VaultOutcome::Rejected if outcome.code == Some(RejectCode::Conflict) => {
                    Adoption::Deferred("the page was edited here and conflicts".into())
                }
                VaultOutcome::Rejected => Adoption::Deferred(format!(
                    "the workspace refused the write: {}",
                    outcome
                        .message
                        .unwrap_or_else(|| format!("{:?}", outcome.code))
                )),
            });
        }
        let outcome = lock_vault(self.vault).sync_put_file_with(
            path,
            captured.map(str::to_owned),
            &scratch.0,
            writer,
            None,
            OnConflict::Reject,
            None,
        );
        drop(scratch);
        Ok(match outcome.outcome {
            VaultOutcome::Applied | VaultOutcome::Merged => Adoption::Settled,
            VaultOutcome::Conflict => Adoption::Deferred("the file was changed here".into()),
            VaultOutcome::Rejected if outcome.code == Some(RejectCode::Conflict) => {
                Adoption::Deferred("the file was changed here".into())
            }
            VaultOutcome::Rejected => Adoption::Deferred(format!(
                "the workspace refused the write: {}",
                outcome
                    .message
                    .unwrap_or_else(|| format!("{:?}", outcome.code))
            )),
        })
    }

    fn adopt_delete(&mut self, path: &str, captured: &str) -> Adoption {
        let outcome =
            lock_vault(self.vault).sync_delete(path, captured.to_owned(), self.opts.writer, None);
        match outcome.outcome {
            VaultOutcome::Applied | VaultOutcome::Merged => Adoption::Settled,
            VaultOutcome::Conflict => {
                Adoption::Deferred("the file was edited here; the edit wins".into())
            }
            VaultOutcome::Rejected => Adoption::Deferred(format!(
                "the workspace refused the delete: {}",
                outcome
                    .message
                    .unwrap_or_else(|| format!("{:?}", outcome.code))
            )),
        }
    }

    /// The base moves without a transfer: local and hub agree (L = H ≠ B).
    fn advance(&mut self, fin: &mut Base, adv: &Advance) {
        if let Some(entry) = &adv.to
            && is_page_file(&entry.path)
            && !self.synced.contains(&entry.rev)
            && !self.retain.contains_key(&entry.rev)
        {
            match fs::read(self.root.join(&entry.path)) {
                Ok(bytes) if sha256_bytes(&bytes) == entry.rev => {
                    self.retain.insert(entry.rev.clone(), bytes);
                }
                _ => {
                    self.defer(&entry.path, "the file changed while the cycle ran");
                    return;
                }
            }
        }
        if let Some(key) = &adv.old_key {
            fin.entries.remove(key);
        }
        match &adv.to {
            Some(entry) => {
                replace_item(fin, &adv.item, entry.clone());
            }
            None => {
                remove_item(fin, &adv.item);
            }
        }
        self.report.advanced += 1;
    }

    /// Whether this cycle pushed the page at `path` and the hub answered `applied`, holding `rev`: its own
    /// revision of what was pushed (the hub may add the page's id), with nothing merged in and nothing
    /// edited since.
    fn hub_holds_pushed_page(&self, path: &str, rev: &str) -> bool {
        self.state.pending.iter().any(|p| {
            p.phase == Phase::Acked
                && matches!(&p.request, Op::Put { .. })
                && p.results.as_ref().is_some_and(|results| {
                    results.first().is_some_and(|r| {
                        r.outcome == Outcome::Applied
                            && r.path.as_deref() == Some(path)
                            && r.rev.as_deref() == Some(rev)
                    })
                })
        })
    }

    /// Downloads the hub's page `rev` and keeps it for the base store. False when it cannot be had now.
    fn retain_hub_page(&mut self, rev: &str) -> Result<bool, CycleError> {
        let Fetched::Ready(scratch) = self.fetch(rev)? else {
            return Ok(false);
        };
        let bytes = fs::read(&scratch.0)?;
        if sha256_bytes(&bytes) != rev {
            return Ok(false);
        }
        self.retain.insert(rev.to_owned(), bytes);
        Ok(true)
    }

    fn adopt_and_settle(&mut self, local: &Side, hub: &Manifest) -> Result<(), CycleError> {
        let acked: Acked = apply_acks(&self.state.base, &self.state.pending);
        let hub_side = Side {
            entries: hub.entries.clone(),
            incomplete: hub.incomplete.clone(),
        };
        let plan = plan(&acked.base, local, &hub_side);
        let mut fin = finalize_base(&self.state.base, &acked, &hub.entries);
        self.state.large_files.clear();
        if self.on_demand {
            self.state
                .large_files
                .extend(hub.entries.iter().filter(|e| large_file(e)).cloned());
        }
        self.note_acks();
        for excluded in &plan.excluded {
            self.report
                .excluded
                .push(excluded_report(&excluded.item, &excluded.reason));
        }
        if let Some(hook) = self.opts.hooks.before_adopt {
            hook();
        }
        let hub_ids: HashMap<&str, Option<&str>> = hub
            .entries
            .iter()
            .map(|e| (e.path.as_str(), e.id.as_deref()))
            .collect();
        // what an agent wrote on the hub is adopted under its name, everything else as `opts.writer`
        let default_writer: &str = self.opts.writer;
        let writer_of = |path: &str| hub.by.get(path).map_or(default_writer, String::as_str);
        let id_of = |item: &ItemRef, path: &str| match item {
            ItemRef::Id { id } => Some(id.clone()),
            ItemRef::Path { .. } => hub_ids.get(path).copied().flatten().map(str::to_owned),
        };
        let mut processed = 0usize;

        for adv in &plan.advance {
            self.advance(&mut fin, adv);
            processed = self.tick(processed, &fin)?;
        }

        // Moves go first, as one group, so that no later write finds its path taken by a page about to leave.
        let moves: Vec<&Adopt> = plan
            .adopt
            .iter()
            .filter(|a| matches!(a, Adopt::Move { .. }))
            .collect();
        if !moves.is_empty() {
            let group: Vec<SyncMove> = moves
                .iter()
                .map(|a| {
                    let Adopt::Move {
                        item,
                        from,
                        to,
                        captured,
                        ..
                    } = a
                    else {
                        unreachable!("filtered")
                    };
                    SyncMove {
                        id: match item {
                            ItemRef::Id { id } => Some(id.clone()),
                            ItemRef::Path { .. } => None,
                        },
                        from: from.clone(),
                        to: to.clone(),
                        base: captured.clone(),
                    }
                })
                .collect();
            let results = lock_vault(self.vault).sync_move_group(&group, self.opts.writer, None);
            for (adopt, result) in moves.iter().zip(results) {
                let Adopt::Move {
                    item,
                    to,
                    rev,
                    captured,
                    ..
                } = adopt
                else {
                    unreachable!("filtered")
                };
                if result.outcome == VaultOutcome::Applied {
                    let adoption = if rev == captured {
                        Adoption::Settled
                    } else {
                        self.adopt_put(to, rev, Some(captured), writer_of(to))?
                    };
                    match adoption {
                        Adoption::Settled => {
                            replace_item(
                                &mut fin,
                                item,
                                BaseEntry {
                                    path: to.clone(),
                                    rev: rev.clone(),
                                    id: id_of(item, to),
                                },
                            );
                            self.report.adopted.moves += 1;
                            if !is_page_file(to) {
                                self.report.adopted_files.push(to.clone());
                            }
                        }
                        Adoption::Deferred(reason) => self.defer(to, reason),
                    }
                } else {
                    let why = result
                        .message
                        .or(result.reason)
                        .unwrap_or_else(|| "the move was refused".to_owned());
                    self.defer(
                        to,
                        format!("the page or file could not be moved here: {why}"),
                    );
                }
                processed = self.tick(processed, &fin)?;
            }
        }

        for adopt in &plan.adopt {
            if let Adopt::Delete {
                item,
                path,
                captured,
            } = adopt
            {
                match self.adopt_delete(path, captured) {
                    Adoption::Settled => {
                        remove_item(&mut fin, item);
                        self.report.adopted.deletes += 1;
                    }
                    Adoption::Deferred(reason) => self.defer(path, reason),
                }
                processed = self.tick(processed, &fin)?;
            }
        }
        for adopt in &plan.adopt {
            if let Adopt::Put {
                item,
                path,
                rev,
                captured,
                size,
            } = adopt
            {
                if self.on_demand && *size > LARGE_FILE_BYTES && !is_page_file(path) {
                    // A changed cached copy must not open as if it were current. Drop only
                    // the revision observed by the walk, after durably forgetting the base.
                    // Settle outstanding receipts first: replay must not recreate that base.
                    if let Some(old) = captured {
                        if !self.state.pending.is_empty() {
                            // If the hub already preserved our push as a conflict copy,
                            // do not push those same bytes again on the next round.
                            fin.insert(BaseEntry {
                                path: path.clone(),
                                rev: old.clone(),
                                id: None,
                            });
                            self.replan = true;
                            continue;
                        }
                        remove_item(&mut self.state.base, item);
                        self.save("adopt")?;
                        if let Adoption::Deferred(reason) = self.adopt_delete(path, old) {
                            self.defer(path, reason);
                            continue;
                        }
                        self.report.adopted_files.push(path.clone());
                    }
                    remove_item(&mut fin, item);
                    continue;
                }
                match self.adopt_put(path, rev, captured.as_deref(), writer_of(path))? {
                    Adoption::Settled => {
                        replace_item(
                            &mut fin,
                            item,
                            BaseEntry {
                                path: path.clone(),
                                rev: rev.clone(),
                                id: id_of(item, path),
                            },
                        );
                        self.report.adopted.puts += 1;
                        if !is_page_file(path) {
                            self.report.adopted_files.push(path.clone());
                        }
                    }
                    Adoption::Deferred(reason) => {
                        // The page was put here and deleted after the walk, and what the hub holds is
                        // that very push (with the id it gave the page): nobody else edited it, so the
                        // deletion is not an edit to be undone. The base takes the hub's page, and the
                        // next round deletes it against that revision.
                        if captured.is_some()
                            && self.hub_holds_pushed_page(path, rev)
                            && !still_there(&self.root.join(path))
                            && self.retain_hub_page(rev)?
                        {
                            replace_item(
                                &mut fin,
                                item,
                                BaseEntry {
                                    path: path.clone(),
                                    rev: rev.clone(),
                                    id: id_of(item, path),
                                },
                            );
                            self.replan = true;
                        } else {
                            self.defer(path, reason);
                        }
                    }
                }
                processed = self.tick(processed, &fin)?;
            }
        }

        let clean = self.round_clean && !self.replan;
        self.state.base = fin;
        self.state.pending.clear();
        self.state.acked_through = self.state.next_op - 1;
        if clean {
            self.state.seq = hub.seq;
        }
        self.state.confirmed_hub = if clean {
            self.hub_url.clone()
        } else {
            None
        };
        self.report.complete = clean;
        self.save("settled")?;
        self.retain.clear();
        self.clean_scratch()
    }

    /// Counts an adopted or deferred item and writes `state.json` every [`SAVE_EVERY`] of them. The interim write
    /// moves the base only; the acknowledged ops stay pending until the end, so a stop here resumes into the same
    /// adoption (an item already adopted is found agreeing and only advances).
    fn tick(&mut self, processed: usize, fin: &Base) -> Result<usize, CycleError> {
        let processed = processed + 1;
        if processed.is_multiple_of(SAVE_EVERY) {
            self.state.base = fin.clone();
            self.save("adopt")?;
        }
        Ok(processed)
    }

    /// Conflicts and refusals the hub reported for this cycle's ops.
    fn note_acks(&mut self) {
        let mut conflicts = Vec::new();
        let mut rejected = Vec::new();
        for p in self
            .state
            .pending
            .iter()
            .filter(|p| p.phase == Phase::Acked)
        {
            let Some(results) = &p.results else { continue };
            for result in results {
                match result.outcome {
                    Outcome::Conflict => conflicts.push(ConflictReport {
                        path: result.path.clone().unwrap_or_else(|| op_label(&p.request)),
                        conflict_file: result.conflict_file.clone(),
                    }),
                    Outcome::Rejected | Outcome::Skipped => rejected.push(RejectedReport {
                        path: op_label(&p.request),
                        code: result
                            .code
                            .clone()
                            .or_else(|| Some(format!("{:?}", result.outcome).to_lowercase())),
                        message: result.message.clone(),
                    }),
                    Outcome::Applied | Outcome::Merged => {}
                }
            }
        }
        if !rejected.is_empty() {
            self.round_clean = false;
        }
        self.report.conflicts.extend(conflicts);
        self.report.rejected.extend(rejected);
    }
}

/// Whether something is at `path`, for the delete re-check: only a definite absence is `false`. The link itself is
/// looked at, not its target, so a dangling symbolic link counts (the walk lists a link as an incomplete directory,
/// never as deleted), and a lookup that fails for another reason (no permission, an I/O error) counts too: a delete
/// is sent only when the item is known to be gone.
fn still_there(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(error) => !matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
    }
}
