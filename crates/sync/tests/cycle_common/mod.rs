//! Shared scaffolding of the cycle tests: an in-memory hub that owns a real hub-side vault and applies ops with the
//! vault functions the real hub uses (`Vault::write`, `sync_put_file_with`, `sync_delete`, `sync_move_group`), and
//! devices that are real vaults in temp folders.
//!
//! The hub's identity in conflict copy names is the device name (the token name), and the copy's name is fixed per
//! op from its `seq_no`, as the real hub fixes it per op, so a replayed op cannot make a second copy and two runs of
//! one scenario produce the same files.

#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use basa_core::ops::{Change, OnConflict, Outcome as VOutcome, Snapshot, WriteRequest};
use basa_core::vault_paths::{is_in_trash, is_page_file};
use basa_sync::cycle::{CycleOptions, CycleReport, Hooks, cycle};
use basa_sync::protocol::{
    ItemRef, Manifest, ManifestEntry, Op, OpResult, Outcome, PushReply, PushRequest,
};
use basa_sync::state::HubConfig;
use basa_sync::transport::{BlobFetch, Transport, TransportError};
use basa_vault::session::{OpenOptions, PageRef, Vault};
use basa_vault::sync_ops::SyncMove;
use basa_vault::sync_walk::{HashCache, walk};
use sha2::{Digest, Sha256};

pub fn sha(bytes: &[u8]) -> String {
    basa_core::ops::hex(&Sha256::digest(bytes))
}

pub fn page(id: &str, body: &str) -> Vec<u8> {
    format!("---\nid: {id}\n---\n{body}\n").into_bytes()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Faults {
    /// How many push replies to drop after the hub applied the ops.
    drop_push_replies: usize,
    /// Revisions `get_blob` answers `NotFound` for, once each.
    hidden_blobs: HashSet<String>,
}

#[derive(Default)]
struct HubState {
    seq: u64,
    epoch: String,
    /// Uploaded blobs, by revision: files below `<hub>/incoming`.
    uploaded: HashSet<String>,
    receipts: HashMap<(String, u64), Vec<OpResult>>,
    last_seen: HashMap<String, u64>,
    faults: Faults,
    /// Every op the hub applied (not replayed), in order, for assertions.
    applied: Vec<(String, u64)>,
}

pub struct FakeHub {
    pub vault: Mutex<Vault>,
    pub root: PathBuf,
    incoming: PathBuf,
    state: Mutex<HubState>,
}

impl FakeHub {
    pub fn new(dir: &Path, files: &[(&str, &[u8])]) -> Arc<FakeHub> {
        let root = dir.join("vault");
        fs::create_dir_all(&root).unwrap();
        for (rel, bytes) in files {
            write_file(&root, rel, bytes);
        }
        let vault = Vault::open(
            &root,
            OpenOptions {
                state_root: Some(dir.join("state")),
            },
        )
        .unwrap();
        let incoming = dir.join("incoming");
        fs::create_dir_all(&incoming).unwrap();
        Arc::new(FakeHub {
            vault: Mutex::new(vault),
            root: fs::canonicalize(&root).unwrap(),
            incoming,
            state: Mutex::new(HubState {
                epoch: "epoch-1".into(),
                seq: 1,
                ..HubState::default()
            }),
        })
    }

    pub fn link(self: &Arc<FakeHub>, device: &str) -> Link {
        Link {
            hub: self.clone(),
            device: device.to_owned(),
        }
    }

    pub fn set_epoch(&self, epoch: &str) {
        let mut state = lock(&self.state);
        epoch.clone_into(&mut state.epoch);
        state.receipts.clear();
        state.last_seen.clear();
    }

    pub fn drop_push_replies(&self, n: usize) {
        lock(&self.state).faults.drop_push_replies = n;
    }

    pub fn hide_blob_once(&self, rev: &str) {
        lock(&self.state).faults.hidden_blobs.insert(rev.to_owned());
    }

    pub fn applied(&self) -> Vec<(String, u64)> {
        lock(&self.state).applied.clone()
    }

    /// A change made on the hub outside sync, through HTTP or directly on the server.
    pub fn write(&self, rel: &str, bytes: &[u8]) {
        write_file(&self.root, rel, bytes);
        lock(&self.vault).refresh(&[], &[]);
        lock(&self.state).seq += 1;
    }

    pub fn remove(&self, rel: &str) {
        fs::remove_file(self.root.join(rel)).unwrap();
        lock(&self.vault).refresh(&[], &[]);
        lock(&self.state).seq += 1;
    }

    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        files_of(&self.root)
    }

    pub fn read(&self, rel: &str) -> String {
        String::from_utf8(fs::read(self.root.join(rel)).unwrap()).unwrap()
    }

    pub fn exists(&self, rel: &str) -> bool {
        self.root.join(rel).exists()
    }

    fn copy_name(path: &str, device: &str, seq_no: u64) -> String {
        let name = path.rsplit('/').next().unwrap();
        let (stem, ext) = match name.rfind('.') {
            Some(dot) if dot > 0 => name.split_at(dot),
            _ => (name, ""),
        };
        if ext == ".md" {
            format!("{stem} (conflict {device} 2026-11-14 {seq_no:06}){ext}")
        } else {
            format!("{stem} (conflict {device} 2026-11-14 {seq_no}){ext}")
        }
    }

    /// The bytes of a revision the hub can find: an uploaded blob, or the hub's base store.
    fn content(&self, vault: &Vault, state: &HubState, rev: &str) -> Option<Vec<u8>> {
        if state.uploaded.contains(rev) {
            return fs::read(self.incoming.join(rev)).ok();
        }
        vault.read_revision(rev)
    }

    fn apply(&self, state: &HubState, device: &str, op: &Op) -> Vec<OpResult> {
        let tag = format!("{device}:{}", op.seq_no());
        let mut vault = lock(&self.vault);
        match op {
            Op::Put { seq_no, put } => {
                vec![self.apply_put(&mut vault, state, device, *seq_no, &tag, put)]
            }
            Op::Delete { seq_no, delete } => {
                let path = self.resolve_path(&vault, &delete.item);
                let out = match path {
                    // Already gone: the state the device wants.
                    None => {
                        let mut r = result(*seq_no, Outcome::Applied);
                        r.path = Some(item_path(&delete.item));
                        r
                    }
                    Some(path) => {
                        let out = vault.sync_delete(&path, delete.base.clone(), device, Some(&tag));
                        let mut r = from_vault(*seq_no, &out);
                        r.path = Some(path);
                        r
                    }
                };
                vec![out]
            }
            Op::Moves { seq_no, moves } => {
                let group: Vec<SyncMove> = moves
                    .iter()
                    .map(|m| SyncMove {
                        id: match &m.item {
                            ItemRef::Id { id } => Some(id.clone()),
                            ItemRef::Path { .. } => None,
                        },
                        from: m.from.clone(),
                        to: m.to.clone(),
                        base: m.base.clone(),
                    })
                    .collect();
                vault
                    .sync_move_group(&group, device, Some(&tag))
                    .into_iter()
                    .map(|r| {
                        let mut out = result(*seq_no, convert(r.outcome));
                        out.path = Some(r.path.clone());
                        out.rev.clone_from(&r.revision);
                        out.code = r.code.map(|c| format!("{c:?}").to_lowercase());
                        out.message.clone_from(&r.message);
                        out
                    })
                    .collect()
            }
        }
    }

    fn resolve_path(&self, vault: &Vault, item: &ItemRef) -> Option<String> {
        match item {
            ItemRef::Id { id } => {
                let found = vault.resolve(&PageRef::Id(id.clone()))?;
                let meta = &vault.index().state.pages[&found];
                self.root
                    .join(&meta.path)
                    .is_file()
                    .then(|| meta.path.clone())
            }
            ItemRef::Path { path } => self.root.join(path).is_file().then(|| path.clone()),
        }
    }

    fn apply_put(
        &self,
        vault: &mut Vault,
        state: &HubState,
        device: &str,
        seq_no: u64,
        tag: &str,
        put: &basa_sync::protocol::PutBody,
    ) -> OpResult {
        if !state.uploaded.contains(&put.rev) && vault.read_revision(&put.rev).is_none() {
            let mut r = result(seq_no, Outcome::Rejected);
            r.code = Some("invalid".into());
            r.message = Some(format!("the content {} was not uploaded", put.rev));
            return r;
        }
        let existing = self.resolve_path(vault, &put.item);
        if !is_page_file(&put.path) {
            let name = Self::copy_name(existing.as_deref().unwrap_or(&put.path), device, seq_no);
            // A file: streamed from the uploaded blob.
            let source = self.incoming.join(&put.rev);
            let source = if source.is_file() {
                source
            } else {
                let temp = self.incoming.join(format!("{}.tmp", put.rev));
                fs::write(&temp, vault.read_revision(&put.rev).unwrap()).unwrap();
                temp
            };
            let target = existing.clone().unwrap_or_else(|| put.path.clone());
            let out = vault.sync_put_file_with(
                &target,
                put.base.clone(),
                &source,
                device,
                Some(tag),
                OnConflict::Copy,
                Some(&name),
            );
            let mut r = from_vault(seq_no, &out);
            r.restored = out
                .detail
                .as_ref()
                .and_then(|d| d.get("restored"))
                .and_then(serde_json::value::Value::as_bool)
                == Some(true);
            return r;
        }
        let bytes = self.content(vault, state, &put.rev).unwrap();
        // The base must be on the hub for a merge.
        if let Some(base) = put
            .base
            .as_ref()
            .filter(|base| vault.read_revision(base).is_none())
        {
            if let Some(b) = self.content(vault, state, base) {
                vault.retain(&b).unwrap();
            } else {
                let mut r = result(seq_no, Outcome::Rejected);
                r.code = Some("base_missing".into());
                r.message = Some(format!("the base {base} is not on the hub"));
                return r;
            }
        }
        let (path, base, restored) = match (&existing, &put.item) {
            (Some(path), item) if put.base.is_some() || matches!(item, ItemRef::Id { .. }) => {
                (path.clone(), put.base.clone(), false)
            }
            (Some(path), _) if sha(&fs::read(self.root.join(path)).unwrap()) == put.rev => {
                // Two independent creations of the same bytes.
                let mut r = result(seq_no, Outcome::Applied);
                r.path = Some(path.clone());
                r.rev = Some(put.rev.clone());
                return r;
            }
            _ => {
                // Not on the hub: a new page, or one the hub lost (the edit wins: it comes back). At a taken path
                // another item has, the next free name.
                let mut path = put.path.clone();
                let mut n = 1;
                while self.root.join(&path).exists() {
                    n += 1;
                    let (stem, ext) = put.path.rsplit_once('.').unwrap();
                    path = format!("{stem} {n}.{ext}");
                }
                (path, None, put.base.is_some())
            }
        };
        let name = Self::copy_name(&path, device, seq_no);
        let in_trash = is_in_trash(&path);
        let request = WriteRequest {
            path,
            base,
            change: Change::Replace { bytes },
            writer: device.to_owned(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: OnConflict::Copy,
            tag: Some(tag.to_owned()),
            conflict_name: Some(name),
        };
        let out = if in_trash {
            vault.write_in_trash(request)
        } else {
            vault.write(request)
        };
        let mut r = from_vault(seq_no, &out);
        r.restored = restored;
        r
    }
}

fn item_path(item: &ItemRef) -> String {
    match item {
        ItemRef::Id { id } => id.clone(),
        ItemRef::Path { path } => path.clone(),
    }
}

fn result(seq_no: u64, outcome: Outcome) -> OpResult {
    OpResult {
        seq_no,
        outcome,
        path: None,
        rev: None,
        conflict_file: None,
        restored: false,
        code: None,
        message: None,
    }
}

fn convert(outcome: VOutcome) -> Outcome {
    match outcome {
        VOutcome::Applied => Outcome::Applied,
        VOutcome::Merged => Outcome::Merged,
        VOutcome::Conflict => Outcome::Conflict,
        VOutcome::Rejected => Outcome::Rejected,
    }
}

fn from_vault(seq_no: u64, out: &basa_core::ops::WriteOutcome) -> OpResult {
    let mut r = result(seq_no, convert(out.outcome));
    r.path = Some(out.path.clone());
    r.rev.clone_from(&out.revision);
    r.conflict_file = out.conflict.as_ref().and_then(|c| c.file.clone());
    r.code = out.code.map(|c| format!("{c:?}").to_lowercase());
    r.message.clone_from(&out.message);
    r
}

pub struct Link {
    hub: Arc<FakeHub>,
    device: String,
}

impl Transport for Link {
    fn manifest(&self, if_none_match: Option<&str>) -> Result<Option<Manifest>, TransportError> {
        let state = lock(&self.hub.state);
        if if_none_match
            == Some(basa_sync::protocol::manifest_etag(&state.epoch, state.seq).as_str())
        {
            return Ok(None);
        }
        let mut cache = HashCache::default();
        let walked = walk(&self.hub.root, &mut cache);
        Ok(Some(Manifest {
            epoch: state.epoch.clone(),
            seq: state.seq,
            entries: walked
                .entries
                .into_iter()
                .map(|e| ManifestEntry {
                    path: e.path,
                    rev: e.rev,
                    size: e.size,
                    id: e.id,
                })
                .collect(),
            incomplete: walked.incomplete,
            by: BTreeMap::default(),
        }))
    }

    fn get_blob(&self, rev: &str, dest: &Path) -> Result<BlobFetch, TransportError> {
        if lock(&self.hub.state).faults.hidden_blobs.remove(rev) {
            return Ok(BlobFetch::NotFound);
        }
        let io = |e: std::io::Error| TransportError::Io(e.to_string());
        let vault = lock(&self.hub.vault);
        if let Some(bytes) = vault.read_revision(rev) {
            fs::write(dest, bytes).map_err(io)?;
            return Ok(BlobFetch::Found);
        }
        let mut cache = HashCache::default();
        let walked = walk(&self.hub.root, &mut cache);
        match walked.entries.iter().find(|e| e.rev == rev) {
            Some(entry) => {
                fs::copy(self.hub.root.join(&entry.path), dest).map_err(io)?;
                Ok(BlobFetch::Found)
            }
            None => Ok(BlobFetch::NotFound),
        }
    }

    fn put_blob(&self, rev: &str, src: &Path) -> Result<(), TransportError> {
        let io = |e: std::io::Error| TransportError::Io(e.to_string());
        let target = self.hub.incoming.join(rev);
        fs::copy(src, &target).map_err(io)?;
        // in blocks, as the hub does: a test of a large file's memory runs through here
        let mut file = fs::File::open(&target).map_err(io)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            let n = std::io::Read::read(&mut file, &mut buffer).map_err(io)?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
        }
        if basa_core::ops::hex(&hasher.finalize()) != rev {
            let _ = fs::remove_file(&target);
            return Err(TransportError::Status {
                status: 400,
                message: "hash mismatch".into(),
            });
        }
        lock(&self.hub.state).uploaded.insert(rev.to_owned());
        Ok(())
    }

    fn push(&self, request: &PushRequest) -> Result<PushReply, TransportError> {
        let mut state = lock(&self.hub.state);
        let mut results = Vec::new();
        for op in &request.ops {
            let key = (self.device.clone(), op.seq_no());
            if let Some(done) = state.receipts.get(&key) {
                results.extend(done.clone());
                continue;
            }
            let last = state
                .last_seen
                .get(&self.device)
                .copied()
                .unwrap_or(0)
                .max(request.acked_through);
            if op.seq_no() != last + 1 {
                return Err(TransportError::PushOrder(format!(
                    "op {} after {last}",
                    op.seq_no()
                )));
            }
            let done = self.hub.apply(&state, &self.device, op);
            state.receipts.insert(key.clone(), done.clone());
            state.last_seen.insert(self.device.clone(), op.seq_no());
            state.applied.push(key);
            results.extend(done);
        }
        state.seq += 1;
        if state.faults.drop_push_replies > 0 {
            state.faults.drop_push_replies -= 1;
            return Err(TransportError::Io("the reply was lost".into()));
        }
        Ok(PushReply { results })
    }
}

// ---- files ---------------------------------------------------------------------------------------------------

pub fn write_file(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// Every file of a vault, `.trash/` included, with its bytes.
pub fn files_of(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut cache = HashCache::default();
    walk(root, &mut cache)
        .entries
        .into_iter()
        .map(|e| {
            let bytes = fs::read(root.join(&e.path)).unwrap();
            (e.path, bytes)
        })
        .collect()
}

pub struct Device {
    pub name: String,
    pub root: PathBuf,
    state_root: PathBuf,
    pub vault: Mutex<Vault>,
    pub link: Link,
}

impl Device {
    fn open(root: &Path, state_root: &Path) -> Mutex<Vault> {
        Mutex::new(
            Vault::open(
                root,
                OpenOptions {
                    state_root: Some(state_root.to_path_buf()),
                },
            )
            .unwrap(),
        )
    }

    pub fn cycle(&self) -> CycleReport {
        self.cycle_with(Hooks::default())
    }

    pub fn cycle_with(&self, hooks: Hooks<'_>) -> CycleReport {
        let report = self.try_cycle(hooks);
        assert!(
            report.errors.is_empty(),
            "{}: {:?}",
            self.name,
            report.errors
        );
        report
    }

    /// A cycle whose errors the test looks at.
    pub fn try_cycle(&self, hooks: Hooks<'_>) -> CycleReport {
        cycle(
            &self.vault,
            &self.link,
            &CycleOptions {
                device: &self.name,
                writer: "sync",
                hooks,
            },
        )
    }

    /// A change made outside the app (a Finder edit, an agent): the file changes and the vault is opened again.
    pub fn write(&self, rel: &str, bytes: &[u8]) {
        write_file(&self.root, rel, bytes);
        lock(&self.vault).refresh(&[], &[]);
    }

    pub fn remove(&self, rel: &str) {
        fs::remove_file(self.root.join(rel)).unwrap();
        lock(&self.vault).refresh(&[], &[]);
    }

    pub fn rename(&self, from: &str, to: &str) {
        let target = self.root.join(to);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::rename(self.root.join(from), target).unwrap();
        lock(&self.vault).refresh(&[], &[]);
    }

    pub fn read(&self, rel: &str) -> String {
        String::from_utf8(fs::read(self.root.join(rel)).unwrap()).unwrap()
    }

    pub fn exists(&self, rel: &str) -> bool {
        self.root.join(rel).exists()
    }

    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        files_of(&self.root)
    }

    /// The process restarted: the vault is opened again from disk.
    pub fn reopen(&self) {
        *lock(&self.vault) = Device::open(&self.root, &self.state_root)
            .into_inner()
            .unwrap();
    }

    pub fn state_dir(&self) -> PathBuf {
        lock(&self.vault).state_dir().to_path_buf()
    }

    /// With every conflict copy of `rel` in its folder.
    pub fn copies_of(&self, rel: &str) -> Vec<String> {
        copies_in(&self.files(), rel)
    }
}

pub fn copies_in(files: &BTreeMap<String, Vec<u8>>, rel: &str) -> Vec<String> {
    let (dir, name) = rel.rsplit_once('/').map_or(("", rel), |(d, n)| (d, n));
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let prefix = format!("{stem} (conflict ");
    files
        .keys()
        .filter(|p| {
            let (d, n) = p.rsplit_once('/').map_or(("", p.as_str()), |(d, n)| (d, n));
            d == dir && n.starts_with(&prefix)
        })
        .cloned()
        .collect()
}

pub struct Rig {
    pub tmp: tempfile::TempDir,
    pub hub: Arc<FakeHub>,
    pub devices: Vec<Device>,
}

impl Rig {
    /// A hub and one device per name, each starting from `files`.
    pub fn new(names: &[&str], files: &[(&str, &[u8])]) -> Rig {
        let tmp = tempfile::tempdir().unwrap();
        let hub = FakeHub::new(&tmp.path().join("hub"), files);
        let devices = names
            .iter()
            .map(|name| {
                let dir = tmp.path().join(name);
                let root = dir.join("vault");
                fs::create_dir_all(&root).unwrap();
                for (rel, bytes) in files {
                    write_file(&root, rel, bytes);
                }
                let state_root = dir.join("state");
                let vault = Device::open(&root, &state_root);
                let root = lock(&vault).root().to_path_buf();
                HubConfig {
                    url: "https://hub.test".to_owned(),
                    device: (*name).to_owned(),
                }
                .store(&lock(&vault).state_dir().to_path_buf())
                .unwrap();
                Device {
                    name: (*name).to_owned(),
                    root,
                    state_root,
                    vault,
                    link: hub.link(name),
                }
            })
            .collect();
        Rig { tmp, hub, devices }
    }

    pub fn dev(&self, name: &str) -> &Device {
        self.devices.iter().find(|d| d.name == name).unwrap()
    }

    /// Cycles every device in order, `rounds` times.
    pub fn settle(&self, rounds: usize) {
        for _ in 0..rounds {
            for d in &self.devices {
                d.cycle();
            }
        }
    }

    /// Every device and the hub hold the same files.
    pub fn assert_converged(&self) {
        let hub = self.hub.files();
        for d in &self.devices {
            assert_eq!(
                d.files().keys().collect::<Vec<_>>(),
                hub.keys().collect::<Vec<_>>(),
                "{} and the hub have different files",
                d.name
            );
            for (path, bytes) in &hub {
                assert_eq!(
                    String::from_utf8_lossy(&d.files()[path]),
                    String::from_utf8_lossy(bytes),
                    "{path} differs on {}",
                    d.name
                );
            }
        }
    }
}
