//! The sync hold, `<state>/sync/hold.json`. While the file exists the device runs
//! no cycle in either direction ([`crate::cycle`](mod@crate::cycle) checks it right after the cycle lock), so an agent's job of many
//! writes keeps the bases it read and is published in one push after the release.
//!
//! A hold is taken and released under the cycle lock: when [`take`] returns no cycle is running, and none runs until
//! the hold is released; and a release cannot remove a hold another writer took after the release read the file. An
//! expired hold stays: expiry almost always means the job crashed, and what it left is reviewed before
//! it is published, so only the person releases it ([`release_any`]).

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::state::{hold_file, lock_file, sync_dir, sync_directory, write_atomic};

pub const DEFAULT_MINUTES: u64 = 15;
pub const MAX_MINUTES: u64 = 60;
/// How long [`take`] waits for a running cycle to end.
pub const LOCK_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// The writer name of the agent that took it.
    pub holder: String,
    pub reason: String,
    pub taken_ms: u64,
    pub expires_ms: u64,
}

/// A hold as reported, with whether it had expired when it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HoldStatus {
    #[serde(flatten)]
    pub hold: Hold,
    pub expired: bool,
}

impl Hold {
    pub fn status(&self, now_ms: u64) -> HoldStatus {
        HoldStatus {
            hold: self.clone(),
            expired: now_ms >= self.expires_ms,
        }
    }
}

#[derive(Debug)]
pub enum HoldError {
    /// Another writer's hold, or an expired one: neither is the caller's to extend or release.
    Held(HoldStatus),
    /// A cycle kept the cycle lock for the whole wait.
    Busy,
    Io(io::Error),
}

impl From<io::Error> for HoldError {
    fn from(error: io::Error) -> Self {
        HoldError::Io(error)
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The hold, if there is one. A file that cannot be read is an error, never "not held": a cycle must not run past a
/// hold it could not read.
pub fn load(state_dir: &Path) -> io::Result<Option<Hold>> {
    let path = hold_file(state_dir);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} cannot be read: {e}", path.display()),
            )
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Takes the hold for `holder` for `minutes` (1 to [`MAX_MINUTES`], checked by the caller), or extends the holder's
/// own hold with a new reason and expiry. Waits up to `wait` for a running cycle to end.
pub fn take(
    state_dir: &Path,
    holder: &str,
    reason: &str,
    minutes: u64,
    now_ms: u64,
    wait: Duration,
) -> Result<Hold, HoldError> {
    let _lock = lock_cycle(state_dir, wait)?;
    let expires_ms = now_ms + minutes * 60_000;
    let hold = match load(state_dir)? {
        Some(current) if current.holder != holder || now_ms >= current.expires_ms => {
            return Err(HoldError::Held(current.status(now_ms)));
        }
        Some(current) => Hold {
            reason: reason.to_owned(),
            expires_ms,
            ..current
        },
        None => Hold {
            holder: holder.to_owned(),
            reason: reason.to_owned(),
            taken_ms: now_ms,
            expires_ms,
        },
    };
    let bytes = serde_json::to_vec_pretty(&hold).map_err(io::Error::other)?;
    write_atomic(&hold_file(state_dir), &bytes)?;
    Ok(hold)
}

/// The holder releases its own hold, which it may do only before it expires. Returns the hold removed,
/// `None` when there was none. Waits up to `wait` for a running cycle to end.
pub fn release(
    state_dir: &Path,
    holder: &str,
    now_ms: u64,
    wait: Duration,
) -> Result<Option<Hold>, HoldError> {
    let _lock = lock_cycle(state_dir, wait)?;
    match load(state_dir)? {
        Some(current) if current.holder != holder || now_ms >= current.expires_ms => {
            Err(HoldError::Held(current.status(now_ms)))
        }
        current => Ok(remove(state_dir, current)?),
    }
}

/// The person releases any hold, expired or not, with nothing shown first (`basa sync --release true`).
/// Returns the hold removed, `None` when there was none. Waits up to `wait` for a running cycle to end.
pub fn release_any(state_dir: &Path, wait: Duration) -> Result<Option<Hold>, HoldError> {
    let _lock = lock_cycle(state_dir, wait)?;
    let current = load(state_dir)?;
    Ok(remove(state_dir, current)?)
}

/// The person releases the hold they were shown (the app's Release and its Sync now confirmation): it is
/// removed only while it is still that hold, the same holder and `taken_ms` (an extension by its holder is the same
/// job). Another hold taken after the person looked is refused with [`HoldError::Held`] and stays. Returns the hold
/// removed, `None` when the shown one is already gone and nothing else holds sync.
pub fn release_shown(
    state_dir: &Path,
    holder: &str,
    taken_ms: u64,
    now_ms: u64,
    wait: Duration,
) -> Result<Option<Hold>, HoldError> {
    let _lock = lock_cycle(state_dir, wait)?;
    match load(state_dir)? {
        Some(current) if current.holder != holder || current.taken_ms != taken_ms => {
            Err(HoldError::Held(current.status(now_ms)))
        }
        current => Ok(remove(state_dir, current)?),
    }
}

fn remove(state_dir: &Path, current: Option<Hold>) -> io::Result<Option<Hold>> {
    if current.is_some() {
        fs::remove_file(hold_file(state_dir))?;
        sync_directory(&sync_dir(state_dir))?;
    }
    Ok(current)
}

/// No sync cycle runs on this device while it lives (`apply_batch`): it is the cycle lock itself, which
/// the kernel releases when the process dies, so a batch that is killed leaves no hold behind for a person to release.
/// Dropping it ends the pause.
#[derive(Debug)]
pub struct CyclePause(#[allow(dead_code)] File);

/// Waits up to `wait` for a running cycle to end, then keeps further cycles off until the returned guard is dropped.
/// A cycle that starts meanwhile finds the lock taken and stops with "another sync cycle is running".
pub fn pause_cycles(state_dir: &Path, wait: Duration) -> Result<CyclePause, HoldError> {
    lock_cycle(state_dir, wait).map(CyclePause)
}

/// The cycle lock, which [`crate::cycle`] holds for a whole cycle. Dropping the file releases it.
fn lock_cycle(state_dir: &Path, wait: Duration) -> Result<File, HoldError> {
    fs::create_dir_all(sync_dir(state_dir))?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_file(state_dir))?;
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(TryLockError::WouldBlock) => return Err(HoldError::Busy),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
}
