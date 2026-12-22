//! The hub's shared state: one `Vault` behind a mutex, the published manifest snapshot, the
//! persisted `seq`, the tokens, the receipts and the git worker.
//!
//! Every change the hub's vault sees goes through [`Session::changed`] while the vault mutex is
//! still held: it walks the vault, and when the listing differs from the published one it raises
//! `seq` on disk, publishes a new immutable snapshot and tells the git worker. A manifest read
//! takes the `Arc` of the current snapshot and never waits for a write.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use basa_core::ops::{Outcome, WriteOutcome};
use basa_vault::sync_walk::{self, HashCache};
use basa_vault::watch::{ChangeBatch, Watcher};
use serde_json::Value;

use super::files::{sha256_hex, sync_dir, write_atomic};
use super::git::{GitWorker, Urgency};
use super::inbox::InboxFile;
use super::manifest::{Listing, Snapshot};
use super::mcp_http::Sessions;
use super::receipts::Receipts;
use super::tokens::{Principal, TokenStore};
use crate::door::{Call, Door};
use crate::mcp::host::DoorHost;
use crate::mcp::server::{Reply, handle_line};

/// The hub's own paths: the vault and the state directory outside it (FORMAT ST-1).
#[derive(Debug, Clone)]
pub struct Dirs {
    pub state: PathBuf,
}

impl Dirs {
    /// Where the state directory of the vault at `vault` is, by the rule the vault itself uses.
    pub fn of(vault: &Path) -> Result<Dirs, String> {
        let override_root = std::env::var_os("BASA_STATE_DIR").map(PathBuf::from);
        let state = basa_vault::base_store::state_dir_for(vault, override_root.as_deref())
            .map_err(|e| {
                format!(
                    "cannot place the state directory of {}: {e}",
                    vault.display()
                )
            })?;
        Ok(Dirs { state })
    }

    pub fn sync(&self) -> PathBuf {
        self.state.join("sync")
    }

    pub fn epoch_file(&self) -> PathBuf {
        self.sync().join("epoch")
    }

    pub fn seq_file(&self) -> PathBuf {
        self.sync().join("seq")
    }

    pub fn tokens_file(&self) -> PathBuf {
        self.state.join("tokens.json")
    }

    pub fn incoming(&self) -> PathBuf {
        self.sync().join("incoming")
    }

    pub fn receipts(&self) -> PathBuf {
        self.sync().join("receipts")
    }

    pub fn inbox_file(&self) -> PathBuf {
        self.sync().join("inbox.json")
    }
}

struct Inner {
    door: Door,
    hashes: HashCache,
    seq: u64,
}

pub struct Hub {
    pub root: PathBuf,
    pub dirs: Dirs,
    pub epoch: String,
    inner: Mutex<Inner>,
    snapshot: RwLock<Arc<Snapshot>>,
    pub tokens: TokenStore,
    /// The push applier (`push/`) records each op here, before and after applying it.
    pub receipts: Receipts,
    /// The Inbox read state (`inbox.rs`), under its own lock.
    pub inbox: InboxFile,
    pub git: GitWorker,
    /// Revisions being uploaded, so two requests never write one `.part` file.
    pub uploads: Mutex<HashSet<String>>,
    pub(super) mcp_sessions: Sessions,
}

/// The vault mutex held. Changes made through it are published with [`Session::changed`].
pub struct Session<'a> {
    hub: &'a Hub,
    inner: MutexGuard<'a, Inner>,
}

fn read_number(path: &Path) -> Result<u64, String> {
    fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
        .trim()
        .parse()
        .map_err(|_| format!("{} does not hold a number", path.display()))
}

fn write_seq(path: &Path, seq: u64) -> io::Result<()> {
    write_atomic(path, seq.to_string().as_bytes())
}

impl Hub {
    /// Opens the hub of `vault`. The vault must have been initialized with `basa serve init`.
    pub fn open(vault: &Path, debounce: Duration) -> Result<Arc<Hub>, String> {
        let mut door = Door::open(vault, "hub", false).map_err(|reply| {
            reply["message"]
                .as_str()
                .unwrap_or("cannot open the workspace")
                .to_string()
        })?;
        door.serve_as_hub();
        // Only the hub gives a page its id: before the first manifest, so no device ever
        // reads a page without one.
        report_lazy_ids(door.vault_mut().write_lazy_ids("hub"));
        let root = door.vault().root().to_path_buf();
        let dirs = Dirs {
            state: door.vault().state_dir().to_path_buf(),
        };
        let epoch = fs::read_to_string(dirs.epoch_file())
            .map_err(|e| {
                format!(
                    "this workspace is not a hub ({}: {e}); run `basa serve init --workspace {}`",
                    dirs.epoch_file().display(),
                    vault.display()
                )
            })?
            .trim()
            .to_string();
        if epoch.is_empty() {
            return Err(format!("{} is empty", dirs.epoch_file().display()));
        }
        let seq = read_number(&dirs.seq_file())?;
        if !root.join(".git").exists() {
            return Err(format!(
                "{} is not a git work tree; run `basa serve init`",
                root.display()
            ));
        }
        fs::create_dir_all(dirs.incoming())
            .map_err(|e| format!("cannot create the incoming directory: {e}"))?;
        fs::create_dir_all(dirs.receipts())
            .map_err(|e| format!("cannot create the receipts directory: {e}"))?;
        sync_dir(&dirs.sync())
            .map_err(|e| format!("cannot sync {}: {e}", dirs.sync().display()))?;
        let inbox = InboxFile::open(dirs.inbox_file());
        let git = GitWorker::start(root.clone(), debounce)
            .map_err(|e| format!("cannot start the git worker: {e}"))?;
        // what changed while the hub was down is unknown: one more `seq` is the safe answer
        let seq = seq + 1;
        write_seq(&dirs.seq_file(), seq).map_err(|e| format!("cannot write the seq file: {e}"))?;
        let mut hashes = HashCache::load(&dirs.state);
        let first = list(&root, &dirs.state, &mut hashes);
        let tokens = TokenStore::new(dirs.tokens_file());
        let by = origins(door.vault(), &tokens, &first);
        let snapshot = Snapshot::build(&epoch, seq, first, by)
            .map_err(|e| format!("cannot build the manifest: {e}"))?;
        // what changed while the hub was down is committed as `hub` before the hub serves anything (pending pushes,
        // the watcher, requests): queued behind a request's notice, it would share that writer's commit
        git.commit_now("hub");
        Ok(Arc::new(Hub {
            root,
            tokens,
            receipts: Receipts::new(dirs.receipts()),
            inbox,
            dirs,
            epoch,
            inner: Mutex::new(Inner { door, hashes, seq }),
            snapshot: RwLock::new(Arc::new(snapshot)),
            git,
            uploads: Mutex::new(HashSet::new()),
            mcp_sessions: Sessions::default(),
        }))
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The vault, after a batch that a killed process left committed is settled: nothing the hub
    /// reads or serves shows part of a batch. A batch that cannot be settled is logged here and refused by every
    /// call (`Door::run`) and by `Session::changed`.
    pub fn lock(&self) -> Session<'_> {
        let mut session = Session {
            hub: self,
            // a panic inside a tool is caught where it happens; the vault stays usable
            inner: self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        };
        if let Err(error) = session.inner.door.vault_mut().settle_batches() {
            eprintln!("basa serve: {error}");
        }
        session
    }

    /// The bytes of a revision in the vault's base store (Markdown pages handed out before).
    pub fn base_bytes(&self, revision: &str) -> Option<Vec<u8>> {
        self.lock().door().vault().read_revision(revision)
    }

    /// The bytes of the Markdown file at `relative` when they hash to `revision`; they are also
    /// kept in the base store. A revision the hub hands out is one a device will later push as the
    /// base of an edit, and the three-way merge needs those bytes after the page has moved
    /// on. `None` when the file is no longer that revision.
    pub fn serve_markdown(&self, relative: &str, revision: &str) -> io::Result<Option<Vec<u8>>> {
        let bytes = match fs::read(self.root.join(relative)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if sha256_hex(&bytes) != revision {
            return Ok(None);
        }
        self.lock().door().vault().retain(&bytes)?;
        Ok(Some(bytes))
    }

    /// One tool of the HTTP door, as the token's writer, with the schema grant of its `schema` flag.
    pub fn call_tool(&self, principal: &Principal, tool: &str, arguments: &Value) -> Reply {
        let mut session = self.lock();
        session.door().set_caller(&principal.name, principal.schema);
        let reply = DoorHost(session.door()).invoke(Call::Http, tool, arguments);
        session.changed(&principal.name, Urgency::Debounced);
        reply
    }

    /// One JSON-RPC message as the token's writer and schema grant. Returns whether it initialized MCP and
    /// its reply, if any.
    pub fn mcp(&self, principal: &Principal, message: &str) -> (bool, Option<Value>) {
        let (initialize, may_write) =
            serde_json::from_str::<Value>(message)
                .ok()
                .map_or((false, false), |v| {
                    match v.get("method").and_then(Value::as_str) {
                        Some("initialize") => (true, false),
                        Some("tools/call") => (false, true),
                        _ => (false, false),
                    }
                });
        let mut session = self.lock();
        session.door().set_caller(&principal.name, principal.schema);
        let response = handle_line(&mut DoorHost(session.door()), message);
        if may_write {
            session.changed(&principal.name, Urgency::Debounced);
        }
        (
            initialize && response.as_ref().is_some_and(|v| v.get("result").is_some()),
            response,
        )
    }

    /// A batch of direct changes from the watcher: the vault refreshes (and marks them direct), then the
    /// change is published.
    fn watcher_batch(&self, batch: ChangeBatch) {
        for report in &batch.reports {
            eprintln!("basa serve: watcher: {report:?}");
        }
        let mut session = self.lock();
        let (changed, removed) = (batch.changed, batch.removed);
        let vault = session.door().vault_mut();
        // `lock` settled any batch a killed process left; one that could not be settled is not shown
        if let Err(error) = vault.settle_batches() {
            eprintln!("basa serve: watcher: {error}");
            return;
        }
        if catch_unwind(AssertUnwindSafe(|| vault.refresh(&changed, &removed))).is_err() {
            eprintln!("basa serve: refresh after a file change failed");
        }
        // a page put here directly without an `id:` gets the hub's before it is published
        report_lazy_ids(vault.write_lazy_ids("hub"));
        session.changed("hub", Urgency::Debounced);
    }

    /// Commits what is pending and stops the git worker.
    pub fn shutdown(&self) {
        self.git.stop();
    }
}

/// Logs what `Vault::write_lazy_ids` did: how many pages got their id, and each page that could
/// not, with the reason.
fn report_lazy_ids(outcomes: Vec<WriteOutcome>) {
    let written = outcomes
        .iter()
        .filter(|o| o.outcome == Outcome::Applied && !o.noop)
        .count();
    if written > 0 {
        eprintln!("basa serve: wrote the id of {written} page(s) whose file had none");
    }
    for outcome in outcomes.iter().filter(|o| o.outcome != Outcome::Applied) {
        eprintln!(
            "basa serve: no id written to {}: {}",
            outcome.path,
            outcome.message.as_deref().unwrap_or("no reason given")
        );
    }
}

/// The sync walk of the vault as a manifest listing. The hash cache is saved after the walk; it
/// is a cache, so a failed save costs time later and nothing else.
fn list(root: &Path, state: &Path, hashes: &mut HashCache) -> Listing {
    let walked = sync_walk::walk(root, hashes);
    if let Err(error) = hashes.save(state) {
        eprintln!("basa serve: the hash cache was not saved: {error}");
    }
    Listing::of(root, walked)
}

/// Who wrote each listed entry's revision, for the entries an agent token wrote on the hub: the
/// journal's writer of the entry's path and revision, kept when it is a live agent token's name. A journal that
/// cannot be read names nobody; the devices then adopt everything as `sync`, which is what a hub without this map
/// does.
fn origins(
    vault: &basa_vault::session::Vault,
    tokens: &TokenStore,
    listing: &Listing,
) -> BTreeMap<String, String> {
    let agents = tokens.agent_names();
    if agents.is_empty() {
        return BTreeMap::new();
    }
    let items: Vec<(&str, &str)> = listing
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e.rev.as_str()))
        .collect();
    match vault.writers_of(&items) {
        Ok(writers) => listing
            .entries
            .iter()
            .zip(writers)
            .filter_map(|(entry, writer)| {
                writer
                    .filter(|w| agents.contains(w))
                    .map(|w| (entry.path.clone(), w))
            })
            .collect(),
        Err(error) => {
            eprintln!(
                "basa serve: the journal cannot be read, the manifest names no writer: {error}"
            );
            BTreeMap::new()
        }
    }
}

impl Session<'_> {
    pub fn door(&mut self) -> &mut Door {
        &mut self.inner.door
    }

    /// The vault may have changed: when its listing differs from the published manifest, raises
    /// `seq` (on disk first), publishes the new snapshot and tells the git worker. Returns whether
    /// it did. Call it before the vault mutex is released.
    pub fn changed(&mut self, writer: &str, urgency: Urgency) -> bool {
        let hub = self.hub;
        let inner = &mut *self.inner;
        // the manifest is built from the files on disk, and it never shows part of a batch
        if let Err(error) = inner.door.vault_mut().settle_batches() {
            eprintln!("basa serve: the manifest was not rebuilt: {error}");
            return false;
        }
        let walked = list(&hub.root, &hub.dirs.state, &mut inner.hashes);
        if hub.snapshot().same_content(&walked) {
            return false;
        }

        let next = inner.seq + 1;
        if let Err(error) = write_seq(&hub.dirs.seq_file(), next) {
            // the files changed and devices must hear of it, but a seq that is not on disk could
            // repeat after a restart; the next successful change repairs it
            eprintln!("basa serve: cannot persist seq {next}: {error}");
        }
        inner.seq = next;
        let by = origins(inner.door.vault(), &hub.tokens, &walked);
        match Snapshot::build(&hub.epoch, next, walked, by) {
            Ok(snapshot) => {
                *hub.snapshot
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(snapshot);
            }
            Err(error) => {
                eprintln!("basa serve: cannot build the manifest: {error}");
                return false;
            }
        }
        hub.git.notify(writer, urgency);
        true
    }
}

/// The vault watcher and the thread that applies its batches to the hub.
pub struct WatchGuard {
    // dropped first: no new batch after this
    watcher: Option<Watcher>,
    thread: Option<JoinHandle<()>>,
}

impl WatchGuard {
    pub fn start(hub: Arc<Hub>) -> io::Result<WatchGuard> {
        let (send, receive) = mpsc::channel::<ChangeBatch>();
        let watcher = Watcher::start(&hub.root, move |batch| {
            let _ = send.send(batch);
        })?;
        let thread = thread::Builder::new()
            .name("basa-hub-watch".into())
            .spawn(move || {
                while let Ok(batch) = receive.recv() {
                    hub.watcher_batch(batch);
                }
            })?;
        Ok(WatchGuard {
            watcher: Some(watcher),
            thread: Some(thread),
        })
    }
}

impl Drop for WatchGuard {
    fn drop(&mut self) {
        self.watcher.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
