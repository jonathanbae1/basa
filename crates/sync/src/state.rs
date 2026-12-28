//! The device's checkpoint, `<state>/sync/state.json`, and the other small files beside it
//! (`hub.json`, the `lock`, the `outgoing/` copies).
//!
//! `state.json` is the only file whose loss or tearing matters. It is written as a temp file, `fsync`, rename and a
//! directory `fsync`, so a reader sees the old file or the new one. The base store's sweep reads it for the
//! revisions to keep (`basa_vault::base_store`): every `base.*.rev` and every `pending[].revs[]`, which is why those
//! two field names are fixed.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::planner::{Base, BaseEntry};
use crate::protocol::{ManifestEntry, Op, OpResult, Revision};

pub const STATE_VERSION: u32 = 1;

/// How far an op has come (section 6, steps 4 to 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Stored locally and numbered; nothing is known to be on the hub.
    Planned,
    /// Every revision the op names is on the hub; the op may or may not have been sent.
    Uploaded,
    /// The hub answered; only the local side is left (adoption).
    Acked,
}

/// An op that has been numbered and not yet settled locally.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub request: Op,
    pub phase: Phase,
    /// What the local file held when the op was planned: one entry for a `put` (where it was written), one per move
    /// (at the destination), none for a `delete`. The base an acknowledged op leaves behind is built from it.
    pub captured: Vec<Option<BaseEntry>>,
    /// Every revision the op needs stored: the ones it uploads, and a Markdown base the hub may ask for. The base
    /// store's sweep keeps them.
    pub revs: Vec<Revision>,
    /// The hub's answers, in the order of the op (one per move for `moves`), once `phase` is `acked`.
    #[serde(default)]
    pub results: Option<Vec<OpResult>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    /// The hub epoch the base belongs to; `None` before the first cycle.
    pub epoch: Option<String>,
    /// The hub `seq` last processed in full.
    pub seq: u64,
    pub base: Base,
    /// Mobile's last large-file catalogue. An entry **outside** `base` is remote-only:
    /// its absence can never produce a delete, even for a reader unaware of this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub large_files: Vec<ManifestEntry>,
    /// The hub URL whose last completed exchange reconciled this catalogue and base. Eviction
    /// requires it to match the configured hub, so a failed hand-off to another hub cannot
    /// delete the last local copy of a file the new hub has never held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_hub: Option<String>,
    /// The `seq_no` of the next op; never reused.
    pub next_op: u64,
    pub pending: Vec<Pending>,
    /// Every op up to this `seq_no` is settled on both sides; the hub may drop its receipts.
    pub acked_through: u64,
}

impl Default for State {
    fn default() -> Self {
        State {
            version: STATE_VERSION,
            epoch: None,
            seq: 0,
            base: Base::default(),
            large_files: Vec::new(),
            confirmed_hub: None,
            next_op: 1,
            pending: Vec::new(),
            acked_through: 0,
        }
    }
}

/// `<state>/sync`.
pub fn sync_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("sync")
}

pub fn state_file(state_dir: &Path) -> PathBuf {
    sync_dir(state_dir).join("state.json")
}

pub fn hub_file(state_dir: &Path) -> PathBuf {
    sync_dir(state_dir).join("hub.json")
}

pub fn lock_file(state_dir: &Path) -> PathBuf {
    sync_dir(state_dir).join("lock")
}

/// The sync hold, [`crate::hold`].
pub fn hold_file(state_dir: &Path) -> PathBuf {
    sync_dir(state_dir).join("hold.json")
}

/// Where a revision waits for its upload: `<state>/sync/outgoing/<rev>`.
pub fn outgoing_dir(state_dir: &Path) -> PathBuf {
    sync_dir(state_dir).join("outgoing")
}

/// Where a blob is downloaded before it is checked and adopted: `<state>/sync/download`.
pub fn download_dir(state_dir: &Path) -> PathBuf {
    sync_dir(state_dir).join("download")
}

impl State {
    /// Reads `state.json`. A missing file is a device that never synced. A file that cannot be read or understood is
    /// an error, never an empty state: it holds the only record of what the hub has acknowledged.
    pub fn load(state_dir: &Path) -> io::Result<State> {
        let path = state_file(state_dir);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(State::default()),
            Err(e) => return Err(e),
        };
        let state: State = serde_json::from_slice(&bytes).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} cannot be read: {e}", path.display()),
            )
        })?;
        if state.version != STATE_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{} has version {}, this build reads {STATE_VERSION}",
                    path.display(),
                    state.version
                ),
            ));
        }
        Ok(state)
    }

    /// Writes `state.json` atomically (temp file, `fsync`, rename, directory `fsync`). A file that
    /// already holds these bytes was written by this same path, so it is durable and left alone.
    pub fn store(&self, state_dir: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        let target = state_file(state_dir);
        if fs::read(&target).is_ok_and(|current| current == bytes) {
            return Ok(());
        }
        write_atomic(&target, &bytes)
    }
}

/// The hub a device syncs with, `<state>/sync/hub.json`. The token is not here (Keychain, or `--token-file`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubConfig {
    pub url: String,
    pub device: String,
}

impl HubConfig {
    pub fn load(state_dir: &Path) -> io::Result<Option<HubConfig>> {
        match fs::read(hub_file(state_dir)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn store(&self, state_dir: &Path) -> io::Result<()> {
        // A new configuration has not completed an exchange yet. Clear any confirmation the
        // previous hub left before naming the new one, so an interrupted hand-off cannot evict
        // content against a hub that never confirmed it.
        if let Ok(mut state) = State::load(state_dir) {
            if state.confirmed_hub.take().is_some() {
                state.store(state_dir)?;
            }
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(&hub_file(state_dir), &bytes)
    }
}

/// Flushes a directory's entries, so a rename or a create in it survives power loss.
#[cfg(unix)]
pub fn sync_directory(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Windows cannot open a directory as a file; its rename is already durable once it returns.
#[cfg(not(unix))]
pub fn sync_directory(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// `target` becomes `bytes`, or stays what it was: temp file in the same directory, `fsync`, rename, `fsync` of the
/// directory.
pub fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = target
        .parent()
        .ok_or_else(|| io::Error::other("a file has a directory"))?;
    fs::create_dir_all(dir)?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // unique per write, so two writers of one file (two handles, two processes) never share a temp file
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = dir.join(format!(
        "{name}.tmp-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let written = File::create(&temp).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    if let Err(error) = written.and_then(|()| fs::rename(&temp, target)) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    sync_directory(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writers_of_one_file_never_share_a_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("shared.json");
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let target = &target;
                scope.spawn(move || {
                    for round in 0..40 {
                        write_atomic(target, format!("{writer}-{round}").as_bytes()).unwrap();
                    }
                });
            }
        });
        assert!(fs::read_to_string(&target).unwrap().contains('-'));
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftovers.len(), 1, "{leftovers:?}");
    }

    #[test]
    fn a_state_survives_a_round_trip_and_a_missing_file_is_a_fresh_device() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(State::load(dir.path()).unwrap(), State::default());
        let mut state = State {
            epoch: Some("e1".into()),
            seq: 7,
            next_op: 4,
            ..State::default()
        };
        state.base.insert(BaseEntry {
            path: "A.md".into(),
            rev: "a".repeat(64),
            id: Some("id1".into()),
        });
        state.store(dir.path()).unwrap();
        assert_eq!(State::load(dir.path()).unwrap(), state);
        let leftovers: Vec<_> = fs::read_dir(sync_dir(dir.path()))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, vec!["state.json".to_owned()]);
    }

    #[test]
    fn a_state_file_that_cannot_be_read_is_an_error_not_a_fresh_device() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(sync_dir(dir.path())).unwrap();
        fs::write(state_file(dir.path()), b"{ torn").unwrap();
        assert!(State::load(dir.path()).is_err());
    }

    #[test]
    fn the_fields_the_base_store_sweep_reads_keep_their_names() {
        let mut state = State::default();
        state.base.insert(BaseEntry {
            path: "A.md".into(),
            rev: "a".repeat(64),
            id: None,
        });
        state.pending.push(Pending {
            request: Op::Delete {
                seq_no: 1,
                delete: crate::protocol::DeleteBody {
                    item: crate::protocol::ItemRef::path("B.md"),
                    base: "b".repeat(64),
                },
            },
            phase: Phase::Planned,
            captured: vec![],
            revs: vec!["c".repeat(64)],
            results: None,
        });
        let value = serde_json::to_value(&state).unwrap();
        assert_eq!(value["base"]["a.md"]["rev"], "a".repeat(64));
        assert_eq!(value["pending"][0]["revs"][0], "c".repeat(64));
    }
}
