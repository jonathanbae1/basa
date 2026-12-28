//! Sync with a hub: the stored hub address, one cycle on demand and the last report.
//!
//! The cycle is `basa_sync::cycle` over the handle's own `Mutex<Vault>`. The cycle takes that mutex only for the
//! copy it needs at each step and for each adopt write, never across a request to the hub, so the editor keeps
//! writing while a download is slow. The core's sync writes refresh the index themselves and say nothing about
//! which pages they touched, so this module compares the index before and after the cycle and publishes one
//! change event for what differs, and names the files other than pages the cycle adopted, which the index does not
//! track; the open pages and the sidebar follow through the usual subscribers.
//!
//! The token is never stored here: Swift keeps it in the Keychain and passes it to every `sync_now`.
//!
//! The sync hold is read and released here for the app: `sync_hold` reads it without a cycle, so the app can
//! notice an agent's release without asking the hub; `sync_release` is the person's override, which releases any hold.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use basa_core::vault_paths::{dirname, is_conflict_copy, is_hidden_path, is_in_trash, join_path};
use basa_sync::HttpTransport;
use basa_sync::cycle::{self, CycleOptions, CycleReport, cycle, mobile_cycle};
use basa_sync::hold::{self, HoldError, HoldStatus};
use basa_sync::state::HubConfig;
use basa_sync::transport::Transport;
use basa_vault::session::{PageRef, Vault};

use crate::{FfiChangeOrigin, Shared, VaultError, VaultHandle, convert, lock};

/// A hub address and the name this device syncs under (`<state>/sync/hub.json`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiHubConfig {
    pub url: String,
    pub device: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiLargeFile {
    pub path: String,
    pub size: u64,
    pub downloaded: bool,
}

fn mobile_transport(
    shared: &Shared,
    url: &str,
    token: &str,
) -> Result<(HttpTransport, String), VaultError> {
    let config = checked_config(shared, token, Some(url))?;
    if url.contains(['?', '#']) || HttpTransport::origin(url).is_err() {
        return Err(invalid("hub_url", "Invalid hub address."));
    }
    shared.settle_batches(&mut lock(&shared.vault))?;
    let transport =
        HttpTransport::new(url, token).map_err(|_| invalid("token", "Invalid device token."))?;
    Ok((transport, config.device))
}

#[uniffi::export]
impl VaultHandle {
    /// Verify a device token without changing configuration or exchanging vault data.
    pub fn sync_check_device(&self, url: String, token: String) -> Result<(), VaultError> {
        HttpTransport::check_device(&url, &token)
            .map_err(|_| invalid("token", "Check the hub address and device token."))
    }

    pub fn sync_mobile(&self, url: String, token: String) -> Result<FfiSyncReport, VaultError> {
        let (transport, device) = mobile_transport(&self.shared, &url, &token)?;
        Ok(run_with(&self.shared, &transport, &device, mobile_cycle))
    }

    pub fn sync_large_files(&self) -> Result<Vec<FfiLargeFile>, VaultError> {
        cycle::large_files(&self.shared.vault)
            .map(|files| {
                files
                    .into_iter()
                    .map(|f| FfiLargeFile {
                        path: f.path,
                        size: f.size,
                        downloaded: f.downloaded,
                    })
                    .collect()
            })
            .map_err(|e| io_error("sync/state.json", &e))
    }

    pub fn sync_download(
        &self,
        url: String,
        token: String,
        path: String,
    ) -> Result<(), VaultError> {
        let (transport, _) = mobile_transport(&self.shared, &url, &token)?;
        cycle::download(&self.shared.vault, &transport, &path).map_err(|e| io_error(&path, &e))?;
        self.publish_transfer(path);
        Ok(())
    }

    pub fn sync_evict(&self, path: String) -> Result<(), VaultError> {
        self.shared.settle_batches(&mut lock(&self.shared.vault))?;
        cycle::evict(&self.shared.vault, &path).map_err(|e| io_error(&path, &e))?;
        self.publish_transfer(path);
        Ok(())
    }

    /// The vault-relative paths of the conflict copies beside the page with `page_id`, in path order.
    pub fn page_conflict_copies(&self, page_id: String) -> Result<Vec<String>, VaultError> {
        let mut vault = lock(&self.shared.vault);
        self.shared.settle_batches(&mut vault)?;
        let read = vault
            .read_page(&PageRef::Id(page_id.clone()))
            .map_err(|error| convert::page_error(error, &page_id))?;
        let folder = dirname(&read.path);
        let mut copies: Vec<String> = read
            .conflict_copies
            .into_iter()
            .map(|name| join_path(&[folder, &name]))
            .collect();
        copies.sort();
        Ok(copies)
    }

    /// Reads the conflict copy at vault-relative `path` as decoded Markdown text, without writing.
    pub fn read_conflict_copy(&self, path: String) -> Result<String, VaultError> {
        let valid = basa_vault::paths::validate_relative(&path).is_ok()
            && !is_hidden_path(&path)
            && !is_in_trash(&path)
            && is_conflict_copy(&path);
        if !valid {
            return Err(VaultError::InvalidArgument {
                name: "path".into(),
                message: "not a readable conflict copy".into(),
            });
        }
        let vault = lock(&self.shared.vault);
        let read = vault
            .read_page(&PageRef::Path(path.clone()))
            .map_err(|error| convert::page_error(error, &path))?;
        Ok(basa_core::envelope::decode(&read.bytes).0.into_owned())
    }
}

impl VaultHandle {
    fn publish_transfer(&self, path: String) {
        self.shared.publish(
            &lock(&self.shared.vault),
            vec![],
            vec![],
            vec![path],
            FfiChangeOrigin::Sync,
        );
    }
}

/// How many items of each kind a cycle moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct FfiSyncCounts {
    pub puts: u32,
    pub moves: u32,
    pub deletes: u32,
}

/// An edit the hub kept beside another one: the hub's version stayed at `path`, this device's went to `conflict_file`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiSyncConflict {
    pub path: String,
    /// The conflict copy's vault-relative path, when the hub named one.
    pub conflict_file: Option<String>,
}

/// An item left for the next cycle.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiSyncDeferred {
    pub path: String,
    pub reason: String,
}

/// An item the cycle did not look at: a key collision or a folder that could not be read completely.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiSyncExcluded {
    pub item: String,
    pub reason: String,
}

/// An op the hub refused outright; the item is planned again next cycle.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiSyncRejected {
    pub path: String,
    pub code: Option<String>,
    pub message: Option<String>,
}

/// A sync hold: while it exists this device runs no cycle. An expired hold stays until the person releases it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiSyncHold {
    /// The writer name of the agent that took it.
    pub holder: String,
    pub reason: String,
    /// Milliseconds since the Unix epoch.
    pub taken_ms: u64,
    pub expires_ms: u64,
    pub expired: bool,
}

/// What one cycle did. `errors` is empty when the cycle ran to its end.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiSyncReport {
    /// Milliseconds since the Unix epoch when the cycle ended.
    pub finished_ms: u64,
    pub device: String,
    /// Every item of the hub's manifest was processed.
    pub complete: bool,
    pub pushed: FfiSyncCounts,
    pub adopted: FfiSyncCounts,
    pub conflicts: Vec<FfiSyncConflict>,
    pub rejected: Vec<FfiSyncRejected>,
    pub deferred: Vec<FfiSyncDeferred>,
    pub excluded: Vec<FfiSyncExcluded>,
    /// Folders on this device that could not be read completely; nothing under them was inferred.
    pub incomplete_local: Vec<String>,
    /// Folders the hub could not read completely.
    pub incomplete_hub: Vec<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    /// The hold that stopped this cycle before it walked or sent anything; everything else is empty then.
    pub held: Option<FfiSyncHold>,
}

fn counts(of: &basa_sync::cycle::Counts) -> FfiSyncCounts {
    let narrow = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    FfiSyncCounts {
        puts: narrow(of.puts),
        moves: narrow(of.moves),
        deletes: narrow(of.deletes),
    }
}

/// The folder part of a vault-relative path, with its `/`, or nothing for a top-level file.
fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |slash| &path[..=slash])
}

fn hold_of(status: HoldStatus) -> FfiSyncHold {
    let HoldStatus { hold, expired } = status;
    FfiSyncHold {
        holder: hold.holder,
        reason: hold.reason,
        taken_ms: hold.taken_ms,
        expires_ms: hold.expires_ms,
        expired,
    }
}

fn report_of(report: CycleReport, finished_ms: u64) -> FfiSyncReport {
    FfiSyncReport {
        finished_ms,
        device: report.device,
        complete: report.complete,
        pushed: counts(&report.pushed),
        adopted: counts(&report.adopted),
        conflicts: report
            .conflicts
            .into_iter()
            .map(|conflict| FfiSyncConflict {
                conflict_file: conflict
                    .conflict_file
                    .map(|name| format!("{}{name}", folder_of(&conflict.path))),
                path: conflict.path,
            })
            .collect(),
        rejected: report
            .rejected
            .into_iter()
            .map(|r| FfiSyncRejected {
                path: r.path,
                code: r.code,
                message: r.message,
            })
            .collect(),
        deferred: report
            .deferred
            .into_iter()
            .map(|d| FfiSyncDeferred {
                path: d.path,
                reason: d.reason,
            })
            .collect(),
        excluded: report
            .excluded
            .into_iter()
            .map(|e| FfiSyncExcluded {
                item: e.item,
                reason: e.reason,
            })
            .collect(),
        incomplete_local: report.incomplete.local,
        incomplete_hub: report.incomplete.hub,
        warnings: report.warnings,
        errors: report.errors,
        held: report.held.map(hold_of),
    }
}

fn io_error(what: &str, error: &io::Error) -> VaultError {
    VaultError::Io {
        path: what.to_owned(),
        message: error.to_string(),
    }
}

fn invalid(name: &str, message: impl Into<String>) -> VaultError {
    VaultError::InvalidArgument {
        name: name.to_owned(),
        message: message.into(),
    }
}

fn state_dir(shared: &Shared) -> std::path::PathBuf {
    lock(&shared.vault).state_dir().to_path_buf()
}

/// Stores the hub address. The URL is checked as the transport checks it (HTTPS, or `127.0.0.1`), and nothing is
/// written when it or the name is refused.
pub(crate) fn configure(
    shared: &Shared,
    hub_url: &str,
    device_name: &str,
) -> Result<(), VaultError> {
    let url = hub_url.trim().trim_end_matches('/');
    let device = device_name.trim();
    if device.is_empty() {
        return Err(invalid("device_name", "the device name is empty"));
    }
    // The transport owns the URL rule; a placeholder token is enough to ask it.
    HttpTransport::new(url, "-").map_err(|message| invalid("hub_url", message))?;
    if url.contains(['?', '#']) {
        return Err(invalid("hub_url", "Invalid hub address."));
    }
    HttpTransport::origin(url).map_err(|message| invalid("hub_url", message))?;
    HubConfig {
        url: url.to_owned(),
        device: device.to_owned(),
    }
    .store(&state_dir(shared))
    .map_err(|error| io_error("sync/hub.json", &error))
}

pub(crate) fn config(shared: &Shared) -> Result<Option<FfiHubConfig>, VaultError> {
    HubConfig::load(&state_dir(shared))
        .map(|stored| {
            stored.map(|c| FfiHubConfig {
                url: c.url,
                device: c.device,
            })
        })
        .map_err(|error| io_error("sync/hub.json", &error))
}

/// The hub stored in `hub.json`, when `token` is usable and `expected_url` (if any) is still the stored address.
pub(crate) fn checked_config(
    shared: &Shared,
    token: &str,
    expected_url: Option<&str>,
) -> Result<FfiHubConfig, VaultError> {
    let Some(config) = config(shared)? else {
        return Err(invalid(
            "hub_url",
            "no hub is configured for this workspace",
        ));
    };
    // Use this same snapshot below. Checking in the desktop before calling
    // sync_now would race another process replacing hub.json.
    if expected_url.is_some_and(|url| url != config.url) {
        return Err(invalid(
            "hub_url",
            "The saved hub changed. Reopen this workspace before syncing.",
        ));
    }
    if token.trim().is_empty() {
        return Err(invalid("token", "the token is empty"));
    }
    Ok(config)
}

/// One cycle against the hub named in `hub.json`. Failures of the cycle itself are in the report's `errors`; an
/// `Err` is a call that could not start (no hub stored, an unusable address or token).
pub(crate) fn sync_now(
    shared: &Arc<Shared>,
    token: &str,
    expected_url: Option<&str>,
) -> Result<FfiSyncReport, VaultError> {
    let config = checked_config(shared, token, expected_url)?;
    // a sync walk never sees part of a batch that a killed process left committed
    shared.settle_batches(&mut lock(&shared.vault))?;
    let transport =
        HttpTransport::new(&config.url, token).map_err(|message| invalid("hub_url", message))?;
    Ok(run(shared, &transport, &config.device))
}

/// The sync hold, or `None` when sync is not held. Reads one small file; no cycle, no request.
pub(crate) fn sync_hold(shared: &Shared) -> Result<Option<FfiSyncHold>, VaultError> {
    let now = hold::now_ms();
    hold::load(&state_dir(shared))
        .map(|held| held.map(|h| hold_of(h.status(now))))
        .map_err(|error| io_error("sync/hold.json", &error))
}

/// The person's release of the hold the app showed them, named by its holder and `taken_ms`: removed
/// only while it is still that hold, compared under the cycle lock. A hold another writer took since is refused with
/// `WriteRefused` and stays. `None` when the shown hold is gone and nothing else holds sync. Waits up to 10 s for a
/// running cycle to end.
pub(crate) fn sync_release(
    shared: &Shared,
    holder: &str,
    taken_ms: u64,
) -> Result<Option<FfiSyncHold>, VaultError> {
    let now = hold::now_ms();
    match hold::release_shown(&state_dir(shared), holder, taken_ms, now, hold::LOCK_WAIT) {
        Ok(released) => Ok(released.map(|h| hold_of(h.status(now)))),
        Err(HoldError::Held(current)) => Err(VaultError::WriteRefused {
            message: format!(
                "sync is now held by {} ({}); nothing was released",
                current.hold.holder, current.hold.reason
            ),
        }),
        Err(HoldError::Busy) => Err(VaultError::WriteRefused {
            message: format!(
                "a sync cycle kept running for {} s; try again",
                hold::LOCK_WAIT.as_secs()
            ),
        }),
        Err(HoldError::Io(error)) => Err(io_error("sync/hold.json", &error)),
    }
}

/// The pages by id with what shows a change: the path (moves, trash, a new parent) and the file's modification
/// time (an edit, which also covers a changed title, icon or order).
type Fingerprints = HashMap<String, (String, u64)>;

fn fingerprints_of(vault: &Vault) -> Fingerprints {
    vault
        .index()
        .state
        .pages
        .iter()
        .map(|(id, meta)| (id.clone(), (meta.path.clone(), meta.updated_at.to_bits())))
        .collect()
}

/// Runs the cycle on `transport` and publishes what it adopted. Split from `sync_now` so tests can use a transport
/// of their own.
fn run(shared: &Arc<Shared>, transport: &dyn Transport, device: &str) -> FfiSyncReport {
    run_with(shared, transport, device, cycle)
}

fn run_with(
    shared: &Arc<Shared>,
    transport: &dyn Transport,
    device: &str,
    run_cycle: fn(&std::sync::Mutex<Vault>, &dyn Transport, &CycleOptions<'_>) -> CycleReport,
) -> FfiSyncReport {
    let before = fingerprints_of(&lock(&shared.vault));
    let options = CycleOptions {
        device,
        ..CycleOptions::default()
    };
    let outcome = run_cycle(&shared.vault, transport, &options);
    // A cycle that stopped on an error may still have adopted some items, so the comparison is made either way.
    {
        let vault = lock(&shared.vault);
        let after = fingerprints_of(&vault);
        let mut changed: Vec<String> = after
            .iter()
            .filter(|(id, print)| before.get(*id) != Some(print))
            .map(|(id, _)| id.clone())
            .collect();
        let mut removed: Vec<String> = before
            .keys()
            .filter(|id| !after.contains_key(*id))
            .cloned()
            .collect();
        // The cycle names the files it wrote; the in-process write may not reach the watcher, so nothing relies on it.
        let mut files: Vec<String> = outcome
            .adopted_files
            .iter()
            .filter(|path| convert::is_reported_file(path))
            .cloned()
            .collect();
        if !changed.is_empty() || !removed.is_empty() || !files.is_empty() {
            changed.sort();
            removed.sort();
            files.sort();
            files.dedup();
            // `Sync`: the shell does not schedule another cycle for what a cycle adopted.
            shared.publish(&vault, changed, removed, files, FfiChangeOrigin::Sync);
        }
    }
    let report = report_of(outcome, convert::now_ms() as u64);
    *lock(&shared.last_sync) = Some(report.clone());
    report
}

pub(crate) fn status(shared: &Shared) -> Option<FfiSyncReport> {
    lock(&shared.last_sync).clone()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use basa_sync::protocol::{Manifest, ManifestEntry, PushReply, PushRequest};
    use basa_sync::transport::{BlobFetch, Result as TransportResult, TransportError};
    use basa_vault::session::OpenOptions;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::{FfiChangeEvent, VaultHandle, VaultSubscriber};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Recorder(Mutex<Sender<FfiChangeEvent>>);

    impl VaultSubscriber for Recorder {
        fn on_event(&self, event: FfiChangeEvent) {
            let _ = self.0.lock().unwrap().send(event);
        }
    }

    /// A device vault in a temp folder, a subscriber on it, and the folder. The subscriber is registered without
    /// starting the filesystem watcher: a watcher batch takes the vault mutex, which the stub hub's probe cannot tell
    /// from the cycle holding it, and publishes a `Direct` event at a time of its own. The cycle never relies on the
    /// watcher (`run` publishes what it adopted), so every event here comes from `run` or a test's own batch.
    fn device(files: &[(&str, &str)]) -> (Arc<VaultHandle>, Receiver<FfiChangeEvent>, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "basa-hub-sync-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("vault")).unwrap();
        for (path, text) in files {
            let target = root.join("vault").join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, text).unwrap();
        }
        let handle = VaultHandle::open_with(
            root.join("vault").to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap();
        let (send, receive) = mpsc::channel();
        handle.registry.add(Arc::new(Recorder(Mutex::new(send))));
        (handle, receive, root)
    }

    fn sha(bytes: &[u8]) -> String {
        basa_core::ops::hex(&Sha256::digest(bytes))
    }

    fn page(id: &str, body: &str) -> String {
        format!("---\nid: {id}\n---\n{body}\n")
    }

    /// A file the stub hub holds: path, page id, bytes.
    type HubFile = (String, Option<String>, Vec<u8>);

    /// A hub that holds a list of files and tells the test what the device is doing while a request is open.
    struct StubHub {
        files: Mutex<Vec<HubFile>>,
        seq: Mutex<u64>,
        /// Called inside every request: the vault must be free then.
        during_request: Box<dyn Fn() + Send + Sync>,
        fail: Mutex<Option<fn() -> TransportError>>,
        /// Revisions the hub answers "not found" to while they are listed: the transfer of that file fails, and the
        /// cycle defers the item and carries on with the others.
        withheld: Mutex<Vec<String>>,
    }

    /// A hub file from a test's `(path, id, text)`; a file that is not a page has the empty id and no page id.
    fn hub_file((path, id, text): &(&str, &str, &str)) -> HubFile {
        (
            (*path).into(),
            (!id.is_empty()).then(|| (*id).into()),
            text.as_bytes().to_vec(),
        )
    }

    impl StubHub {
        fn new(
            files: &[(&str, &str, &str)],
            during_request: impl Fn() + Send + Sync + 'static,
        ) -> StubHub {
            StubHub {
                files: Mutex::new(files.iter().map(hub_file).collect()),
                seq: Mutex::new(1),
                during_request: Box::new(during_request),
                fail: Mutex::new(None),
                withheld: Mutex::new(Vec::new()),
            }
        }

        fn set(&self, files: &[(&str, &str, &str)]) {
            *self.files.lock().unwrap() = files.iter().map(hub_file).collect();
            *self.seq.lock().unwrap() += 1;
        }
    }

    impl Transport for StubHub {
        fn manifest(&self, _if_none_match: Option<&str>) -> TransportResult<Option<Manifest>> {
            (self.during_request)();
            if let Some(make) = *self.fail.lock().unwrap() {
                return Err(make());
            }
            let entries = self
                .files
                .lock()
                .unwrap()
                .iter()
                .map(|(path, id, bytes)| ManifestEntry {
                    path: path.clone(),
                    rev: sha(bytes),
                    size: bytes.len() as u64,
                    id: id.clone(),
                })
                .collect();
            Ok(Some(Manifest {
                epoch: "epoch-1".into(),
                seq: *self.seq.lock().unwrap(),
                entries,
                incomplete: Vec::new(),
                by: std::collections::BTreeMap::default(),
            }))
        }

        fn get_blob(&self, rev: &str, dest: &Path) -> TransportResult<BlobFetch> {
            (self.during_request)();
            if self
                .withheld
                .lock()
                .unwrap()
                .iter()
                .any(|withheld| withheld == rev)
            {
                return Ok(BlobFetch::NotFound);
            }
            let files = self.files.lock().unwrap();
            match files.iter().find(|(_, _, bytes)| sha(bytes) == rev) {
                Some((_, _, bytes)) => {
                    fs::write(dest, bytes).map_err(|e| TransportError::Io(e.to_string()))?;
                    Ok(BlobFetch::Found)
                }
                None => Ok(BlobFetch::NotFound),
            }
        }

        fn put_blob(&self, _rev: &str, _src: &Path) -> TransportResult<()> {
            (self.during_request)();
            Ok(())
        }

        fn push(&self, _request: &PushRequest) -> TransportResult<PushReply> {
            (self.during_request)();
            Ok(PushReply {
                results: Vec::new(),
            })
        }
    }

    fn free_vault_hub(handle: &Arc<VaultHandle>, files: &[(&str, &str, &str)]) -> StubHub {
        let shared = Arc::clone(&handle.shared);
        StubHub::new(files, move || {
            assert!(
                shared.vault.try_lock().is_ok(),
                "the vault mutex was held across a request to the hub"
            );
        })
    }

    fn next_event(events: &Receiver<FfiChangeEvent>) -> Option<FfiChangeEvent> {
        events.recv_timeout(Duration::from_secs(5)).ok()
    }

    fn no_event(events: &Receiver<FfiChangeEvent>) -> bool {
        events.recv_timeout(Duration::from_millis(300)).is_err()
    }

    #[test]
    fn a_conflict_copy_is_listed_and_read_by_path() {
        let copy = "Notes/Alpha (conflict cli 2026-11-12 093015).md";
        let original = page("alpha", "original");
        let conflict = page("alpha", "incoming");
        let sibling = page("beta", "other");
        let (handle, _events, _root) = device(&[
            ("Notes/Alpha.md", &original),
            (copy, &conflict),
            ("Notes/Beta (conflict cli 2026-11-12 093015).md", &sibling),
        ]);
        assert_eq!(handle.page_conflict_copies("alpha".into()).unwrap(), [copy]);
        let text = handle.read_conflict_copy(copy.into()).unwrap();
        assert!(text.contains("incoming"), "{text}");
        assert!(!text.contains("original"), "{text}");
    }

    #[test]
    fn reading_a_conflict_copy_refuses_an_ordinary_path_and_traversal() {
        let copy = "Notes/Alpha (conflict cli 2026-11-12 093015).md";
        let original = page("alpha", "original");
        let conflict = page("alpha", "incoming");
        let (handle, _events, _root) = device(&[("Notes/Alpha.md", &original), (copy, &conflict)]);
        for path in ["Notes/Alpha.md".to_owned(), format!("../{copy}")] {
            assert!(
                matches!(
                    handle.read_conflict_copy(path.clone()),
                    Err(VaultError::InvalidArgument { name, .. }) if name == "path"
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn configure_stores_the_hub_and_reads_it_back_and_refuses_a_bad_address_without_writing() {
        let (handle, _events, root) = device(&[]);
        assert_eq!(handle.sync_config().unwrap(), None);

        handle
            .sync_configure(" http://127.0.0.1:7420/ ".into(), " mac ".into())
            .unwrap();
        assert_eq!(
            handle.sync_config().unwrap(),
            Some(FfiHubConfig {
                url: "http://127.0.0.1:7420".into(),
                device: "mac".into()
            })
        );
        let stored = fs::read_dir(root.join("state/vaults"))
            .unwrap()
            .flatten()
            .next()
            .unwrap()
            .path()
            .join("sync/hub.json");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(stored).unwrap()).unwrap(),
            serde_json::json!({ "url": "http://127.0.0.1:7420", "device": "mac" })
        );

        // negative controls: a token must not travel over plain HTTP to another host, and a name is required
        for (url, name, field) in [
            ("http://hub.example.com", "mac", "hub_url"),
            ("hub.example.com", "mac", "hub_url"),
            ("https://hub.example.com", "  ", "device_name"),
        ] {
            match handle.sync_configure(url.into(), name.into()) {
                Err(VaultError::InvalidArgument { name, .. }) => assert_eq!(name, field, "{url}"),
                other => panic!("{url} {name:?}: {other:?}"),
            }
        }
        assert_eq!(
            handle.sync_config().unwrap(),
            Some(FfiHubConfig {
                url: "http://127.0.0.1:7420".into(),
                device: "mac".into()
            }),
            "a refused configuration leaves the stored one alone"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn configure_refuses_a_hub_address_that_other_calls_cannot_use_and_writes_nothing() {
        let (handle, _events, root) = device(&[]);
        for url in [
            "https://hub.example.com/?token=synthetic-secret",
            "https://hub.example.com/#synthetic-secret",
            "https://user:synthetic-secret@hub.example.com",
            "https:///vault",
        ] {
            let error = handle.sync_configure(url.into(), "mac".into()).unwrap_err();
            assert!(
                matches!(error, VaultError::InvalidArgument { ref name, .. } if name == "hub_url"),
                "{url}: {error:?}"
            );
            assert!(!format!("{error:?}").contains("synthetic-secret"), "{url}");
        }
        assert_eq!(handle.sync_config().unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mobile_credentials_are_bound_to_the_saved_address_and_are_not_reflected() {
        let (handle, _events, root) = device(&[]);
        let stored = "https://hub.invalid/vault";
        let previous = "https://hub.invalid/another";
        let secret = "synthetic-secret";
        handle
            .sync_configure(stored.into(), "phone".into())
            .unwrap();
        for error in [
            handle
                .sync_mobile(previous.into(), secret.into())
                .unwrap_err(),
            handle
                .sync_download(previous.into(), secret.into(), "file".into())
                .unwrap_err(),
            handle
                .inbox_sync_for(previous.into(), secret.into())
                .unwrap_err(),
        ] {
            assert!(
                matches!(error, VaultError::InvalidArgument { ref name, .. } if name == "hub_url")
            );
            assert!(!format!("{error:?}").contains(secret));
        }
        for invalid in [
            format!("https://user:{secret}@hub.invalid"),
            format!("https://hub.invalid/?token={secret}"),
            format!("https://hub.invalid/#{secret}"),
        ] {
            let error = handle
                .sync_check_device(invalid, secret.into())
                .unwrap_err();
            assert!(!format!("{error:?}").contains(secret));
        }
        assert_eq!(handle.sync_config().unwrap().unwrap().url, stored);
        assert_eq!(handle.sync_status(), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_cycle_that_cannot_start_is_an_error_and_leaves_no_status() {
        let (handle, _events, root) = device(&[]);
        assert!(
            matches!(handle.sync_now("token".into()), Err(VaultError::InvalidArgument { name, .. }) if name == "hub_url")
        );
        handle
            .sync_configure("https://hub.example.com".into(), "mac".into())
            .unwrap();
        assert!(
            matches!(handle.sync_now("  ".into()), Err(VaultError::InvalidArgument { name, .. }) if name == "token")
        );
        assert_eq!(handle.sync_status(), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_unreachable_hub_is_a_report_with_the_error_and_no_event() {
        let (handle, events, root) = device(&[("Mine.md", &page("m1", "mine"))]);
        // nothing listens on port 1; the cycle must report that, not panic or hang
        handle
            .sync_configure("http://127.0.0.1:1".into(), "mac".into())
            .unwrap();
        let report = handle.sync_now("token".into()).unwrap();
        assert!(!report.errors.is_empty(), "{report:?}");
        assert!(!report.complete);
        assert_eq!(handle.sync_status(), Some(report));
        assert!(no_event(&events));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn adopted_pages_reach_the_subscribers_and_the_status_keeps_the_report() {
        let (handle, events, root) = device(&[]);
        let hub = free_vault_hub(
            &handle,
            &[("Plan.md", "plan-id", &page("plan-id", "from the hub"))],
        );

        let report = run(&handle.shared, &hub, "mac");
        assert!(report.errors.is_empty(), "{report:?}");
        assert!(report.complete);
        assert_eq!((report.adopted.puts, report.pushed.puts), (1, 0));
        assert_eq!(report.device, "mac");
        assert!(report.finished_ms > 1_700_000_000_000);

        let event = next_event(&events).expect("an event for the adopted page");
        assert_eq!(
            (event.changed.as_slice(), event.removed.as_slice()),
            (["plan-id".to_owned()].as_slice(), [].as_slice())
        );
        assert_eq!(event.origin, FfiChangeOrigin::Sync);
        assert_eq!(
            handle
                .page_tree()
                .iter()
                .map(|n| n.path.as_str())
                .collect::<Vec<_>>(),
            ["Plan.md"]
        );
        assert!(
            handle
                .read_page("plan-id".into())
                .unwrap()
                .doc_json
                .contains("from the hub")
        );
        assert_eq!(status(&handle.shared), Some(report));

        // the hub's edit arrives as a change of the same page
        hub.set(&[("Plan.md", "plan-id", &page("plan-id", "edited on the hub"))]);
        let report = run(&handle.shared, &hub, "mac");
        assert!(report.errors.is_empty(), "{report:?}");
        let event = next_event(&events).expect("an event for the edited page");
        assert_eq!(event.changed, ["plan-id"]);
        assert!(
            handle
                .read_page("plan-id".into())
                .unwrap()
                .doc_json
                .contains("edited on the hub")
        );

        // a cycle that changes nothing publishes nothing
        let report = run(&handle.shared, &hub, "mac");
        assert!(report.errors.is_empty(), "{report:?}");
        assert!(no_event(&events), "an idle cycle must not wake the views");

        // the hub deletes the page
        hub.set(&[]);
        let report = run(&handle.shared, &hub, "mac");
        assert!(report.errors.is_empty(), "{report:?}");
        assert_eq!(report.adopted.deletes, 1);
        let event = next_event(&events).expect("an event for the removed page");
        assert_eq!(
            (event.changed.as_slice(), event.removed.as_slice()),
            ([].as_slice(), ["plan-id".to_owned()].as_slice())
        );
        assert!(handle.page_tree().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    /// The `(fileId, name)` of every `fileAttachment` in a `loadPage` message.
    fn attachments_of(load: &str) -> Vec<(String, String)> {
        fn walk(value: &serde_json::Value, found: &mut Vec<(String, String)>) {
            match value {
                serde_json::Value::Object(map) => {
                    if map.get("type").and_then(|t| t.as_str()) == Some("fileAttachment") {
                        let attrs = &map["attrs"];
                        found.push((
                            attrs["fileId"].as_str().unwrap().to_owned(),
                            attrs["name"].as_str().unwrap().to_owned(),
                        ));
                    }
                    map.values().for_each(|v| walk(v, found));
                }
                serde_json::Value::Array(items) => items.iter().for_each(|v| walk(v, found)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        walk(&serde_json::from_str(load).unwrap(), &mut found);
        found
    }

    #[test]
    fn a_page_adopted_before_the_file_it_links_is_followed_by_an_event_that_names_the_file() {
        let dashboard = "<html><body>dashboard</body></html>";
        let (handle, events, root) = device(&[]);
        let hub = free_vault_hub(
            &handle,
            &[
                (
                    "Work/Job Applications.md",
                    "jobs-id",
                    &page("jobs-id", "[dashboard](../attachments/d.html)"),
                ),
                ("attachments/d.html", "", dashboard),
            ],
        );
        // the transfer of the dashboard fails for the whole first cycle; the page is adopted in it
        hub.withheld.lock().unwrap().push(sha(dashboard.as_bytes()));

        let report = run(&handle.shared, &hub, "mac");
        assert!(!report.complete, "{report:?}");
        assert!(
            report
                .deferred
                .iter()
                .any(|d| d.path == "attachments/d.html"),
            "the file is deferred: {report:?}"
        );
        assert_eq!(report.adopted.puts, 1, "{report:?}");
        let event = next_event(&events).expect("an event for the adopted page");
        assert!(event.changed.contains(&"jobs-id".to_owned()), "{event:?}");
        assert!(event.files.is_empty(), "the file did not arrive: {event:?}");
        assert_eq!(event.origin, FfiChangeOrigin::Sync);
        assert!(
            !root.join("vault/attachments/d.html").exists(),
            "the page is here and the file it links is not"
        );
        // the page loads with the attachment it links, by the file's vault path, while the file is missing
        let session = handle.open_page("jobs-id".into()).unwrap();
        let first_load = attachments_of(&session.load().unwrap());
        assert_eq!(
            first_load,
            [("attachments/d.html".to_owned(), "d.html".to_owned())]
        );

        // the next cycle, with the transfer working again, completes it
        hub.withheld.lock().unwrap().clear();
        let report = run(&handle.shared, &hub, "mac");
        assert!(report.errors.is_empty() && report.complete, "{report:?}");
        assert_eq!(report.adopted.puts, 1, "{report:?}");
        let event = next_event(&events).expect("an event for the adopted file");
        assert_eq!(event.files, ["attachments/d.html"]);
        assert!(
            event.changed.is_empty() && event.removed.is_empty(),
            "{event:?}"
        );
        assert_eq!(event.origin, FfiChangeOrigin::Sync);
        assert_eq!(
            fs::read_to_string(root.join("vault/attachments/d.html")).unwrap(),
            dashboard
        );
        // the same load gives the same node, so the open page needs no patch: its view fills in from the event
        assert_eq!(attachments_of(&session.load().unwrap()), first_load);

        // a cycle that adopts nothing more publishes nothing
        run(&handle.shared, &hub, "mac");
        assert!(
            no_event(&events),
            "a cycle that adopts nothing must not wake the views"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_watcher_batch_of_only_files_publishes_the_files_that_are_not_pages_hidden_or_trashed() {
        use basa_vault::watch::ChangeBatch;
        let (handle, events, root) = device(&[("attachments/x.html", "<p>x</p>")]);
        let batch = |changed: &[&str]| ChangeBatch {
            changed: changed.iter().map(|path| (*path).to_owned()).collect(),
            ..ChangeBatch::default()
        };

        handle.shared.apply_batch(batch(&[
            "attachments/x.html",
            ".git/config",
            "attachments/.hidden.png",
            ".trash/old.png",
            "Board.canvas",
        ]));
        let event = next_event(&events).expect("an event for the attachment alone");
        assert_eq!(event.files, ["attachments/x.html"]);
        assert!(
            event.changed.is_empty() && event.removed.is_empty(),
            "{event:?}"
        );
        assert_eq!(event.origin, FfiChangeOrigin::Direct);

        // a batch of nothing a view shows is not an event
        handle
            .shared
            .apply_batch(batch(&[".git/config", ".trash/old.png", "Board.canvas"]));
        assert!(no_event(&events));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_refused_cycle_adopts_nothing_publishes_nothing_and_reports_the_refusal() {
        let (handle, events, root) = device(&[]);
        let hub = free_vault_hub(&handle, &[("A.md", "a1", &page("a1", "text"))]);
        *hub.fail.lock().unwrap() = Some(|| TransportError::Unauthorized("token revoked".into()));

        let report = run(&handle.shared, &hub, "mac");
        assert!(
            report.errors.iter().any(|e| e.contains("token revoked")),
            "{report:?}"
        );
        assert!(handle.page_tree().is_empty());
        assert!(no_event(&events));
        assert_eq!(
            status(&handle.shared).unwrap().errors,
            report.errors,
            "the failure is the stored status"
        );

        // the same hub with the refusal lifted works: the failure left nothing behind
        *hub.fail.lock().unwrap() = None;
        let report = run(&handle.shared, &hub, "mac");
        assert!(report.errors.is_empty(), "{report:?}");
        assert_eq!(handle.page_tree().len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_conflict_copy_is_reported_by_its_path_in_the_items_folder() {
        use basa_sync::cycle::{ConflictReport, CycleReport};
        let report = report_of(
            CycleReport {
                conflicts: vec![
                    ConflictReport {
                        path: "Projects/Plan.md".into(),
                        conflict_file: Some("Plan (conflict mac).md".into()),
                    },
                    ConflictReport {
                        path: "Top.md".into(),
                        conflict_file: Some("Top (conflict mac).md".into()),
                    },
                    ConflictReport {
                        path: "Lost.md".into(),
                        conflict_file: None,
                    },
                ],
                ..CycleReport::default()
            },
            7,
        );
        assert_eq!(
            report
                .conflicts
                .iter()
                .map(|c| c.conflict_file.as_deref())
                .collect::<Vec<_>>(),
            [
                Some("Projects/Plan (conflict mac).md"),
                Some("Top (conflict mac).md"),
                None
            ]
        );
        assert_eq!(report.finished_ms, 7);
    }

    #[test]
    fn a_held_cycle_reports_the_hold_and_the_person_s_release_removes_it() {
        // an empty device: the stub hub answers no push, so the cycle after the release only adopts
        let (handle, events, root) = device(&[]);
        let hub = free_vault_hub(
            &handle,
            &[("Plan.md", "plan-id", &page("plan-id", "from the hub"))],
        );
        assert_eq!(handle.sync_hold().unwrap(), None);
        let state = state_dir(&handle.shared);
        hold::take(
            &state,
            "bot",
            "bulk import",
            15,
            hold::now_ms(),
            hold::LOCK_WAIT,
        )
        .unwrap();

        let report = run(&handle.shared, &hub, "mac");
        let held = report.held.clone().expect("the report names the hold");
        assert_eq!(
            (held.holder.as_str(), held.reason.as_str(), held.expired),
            ("bot", "bulk import", false)
        );
        assert_eq!(
            (report.adopted.puts, report.errors.len()),
            (0, 0),
            "{report:?}"
        );
        assert!(no_event(&events), "a held cycle adopts nothing");
        assert_eq!(handle.sync_hold().unwrap(), Some(held.clone()));

        // a release of a hold that is no longer the shown one is refused and leaves the current hold
        assert!(matches!(
            handle.sync_release("bot".into(), held.taken_ms + 1),
            Err(VaultError::WriteRefused { message }) if message.contains("now held by bot")
        ));
        assert_eq!(handle.sync_hold().unwrap(), Some(held.clone()));
        assert_eq!(
            handle
                .sync_release(held.holder.clone(), held.taken_ms)
                .unwrap(),
            Some(held.clone())
        );
        assert_eq!(handle.sync_hold().unwrap(), None);
        assert_eq!(
            handle
                .sync_release(held.holder.clone(), held.taken_ms)
                .unwrap(),
            None,
            "releasing nothing is not an error"
        );
        let report = run(&handle.shared, &hub, "mac");
        assert_eq!(
            (report.held.clone(), report.adopted.puts),
            (None, 1),
            "{report:?}"
        );
        assert!(report.errors.is_empty(), "{report:?}");
        assert_eq!(
            next_event(&events).map(|e| e.origin),
            Some(FfiChangeOrigin::Sync)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_vault_mutex_probe_sees_a_held_mutex() {
        // control for the probe the stub hub uses: it must fail when the mutex is held
        let (handle, _events, root) = device(&[]);
        let guard = lock(&handle.shared.vault);
        assert!(handle.shared.vault.try_lock().is_err());
        drop(guard);
        assert!(handle.shared.vault.try_lock().is_ok());
        fs::remove_dir_all(root).unwrap();
    }
}
