//! The local state directory (`spec/FORMAT.md` ST-1) and the base store in it: the exact
//! bytes of every revision the core handed out, kept so a later write can merge against the
//! version its client read.

use crate::lock::LockGuard;
use basa_core::ops::{BaseStore, Revision, revision_of};
use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

const DAY: Duration = Duration::from_hours(24);

/// An entry whose modification time is older than this is evicted.
pub const MAX_AGE: Duration = Duration::from_hours(720);
/// Above this total size, least recently used entries are evicted.
pub const MAX_BYTES: u64 = 1 << 30;
/// An entry modified within this window is never evicted.
pub const PROTECTED_FOR: Duration = DAY;
/// A sweep runs at most this often (marker `base/.swept`).
pub const SWEEP_EVERY: Duration = DAY;
/// Files in `base/tmp/` older than this are deleted by a sweep.
pub const TMP_MAX_AGE: Duration = Duration::from_hours(1);

// ---------------------------------------------------------------------------------------
// State directory (ST-1)
// ---------------------------------------------------------------------------------------

/// The state directory resolves inside the vault root (`state_inside_vault`, ST-1). Carried
/// inside the `io::Error` that `state_dir_for` returns; test for it with `is_state_inside_vault`.
#[derive(Debug)]
pub struct StateInsideVault {
    pub state_dir: PathBuf,
    pub vault_root: PathBuf,
}

impl fmt::Display for StateInsideVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "state_inside_vault: {} is inside the workspace {}",
            self.state_dir.display(),
            self.vault_root.display()
        )
    }
}

impl std::error::Error for StateInsideVault {}

/// The details of a `state_inside_vault` refusal, if `err` is one.
pub fn is_state_inside_vault(err: &io::Error) -> Option<&StateInsideVault> {
    err.get_ref()?.downcast_ref::<StateInsideVault>()
}

/// The state root: `override_root`, else `$BASA_STATE_DIR`, else
/// `~/Library/Application Support/Basa` on macOS and on the iPhone (where `~` is the app's container, and only
/// `Documents`, `Library` and `tmp` in it can be written), else `%LOCALAPPDATA%\Basa` on Windows, else
/// `${XDG_STATE_HOME:-~/.local/state}/basa` (ST-1). Empty values count as unset.
pub fn state_root(override_root: Option<&Path>) -> io::Result<PathBuf> {
    if let Some(root) = override_root {
        return Ok(root.to_path_buf());
    }
    if let Some(root) = std::env::var_os("BASA_STATE_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(root));
    }
    let home = || {
        std::env::home_dir()
            .filter(|h| !h.as_os_str().is_empty())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory"))
    };
    if cfg!(any(target_os = "macos", target_os = "ios")) {
        return Ok(home()?.join("Library/Application Support/Basa"));
    }
    if cfg!(windows) {
        return std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(|local| PathBuf::from(local).join("Basa"))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"));
    }
    match std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        Some(xdg) => Ok(PathBuf::from(xdg).join("basa")),
        None => Ok(home()?.join(".local/state/basa")),
    }
}

/// `path` made absolute with every existing component resolved through symlinks, and the
/// components that do not exist yet appended as they are. Unlike `canonicalize` it works for
/// a directory that is about to be created.
fn resolve_lenient(path: &Path) -> io::Result<PathBuf> {
    let mut resolved = PathBuf::new();
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    for component in absolute.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(name) => {
                let candidate = resolved.join(name);
                resolved = match fs::canonicalize(&candidate) {
                    Ok(canonical) => canonical,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => candidate,
                    Err(e) => return Err(e),
                };
            }
        }
    }
    Ok(resolved)
}

#[cfg(unix)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(not(unix))]
fn path_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

/// The bytes the state key hashes (ST-1): the canonical vault path, except for a vault inside `container`, which is keyed
/// by `ios-container:` and its path relative to the container. An iPhone app's container moves when the app is
/// reinstalled or updated, so its absolute path would give the same vault a new, empty state directory each time.
fn state_key_source(canonical_root: &Path, container: Option<&Path>) -> Vec<u8> {
    if let Some(relative) = container.and_then(|c| canonical_root.strip_prefix(c).ok()) {
        let mut bytes = b"ios-container:".to_vec();
        bytes.extend(path_bytes(relative));
        return bytes;
    }
    path_bytes(canonical_root)
}

/// The iPhone app's container, canonical: the app's home directory. `None` on every other platform.
fn app_container() -> Option<PathBuf> {
    if cfg!(target_os = "ios") {
        std::env::home_dir().and_then(|home| fs::canonicalize(home).ok())
    } else {
        None
    }
}

/// `<state root>/vaults/<key>/` for `vault_root`, where `<key>` is the first 32 hex characters
/// of the SHA-256 of the canonical vault path, or on the iPhone of its place in the app's container (ST-1). Nothing is
/// created. A state directory that resolves inside the vault is refused (see `is_state_inside_vault`).
pub fn state_dir_for(vault_root: &Path, override_root: Option<&Path>) -> io::Result<PathBuf> {
    let canonical_root = fs::canonicalize(vault_root)?;
    let key = &revision_of(&state_key_source(
        &canonical_root,
        app_container().as_deref(),
    ))[..32];
    let dir = resolve_lenient(&state_root(override_root)?.join("vaults").join(key))?;
    if dir.starts_with(&canonical_root) {
        return Err(io::Error::other(StateInsideVault {
            state_dir: dir,
            vault_root: canonical_root,
        }));
    }
    Ok(dir)
}

// ---------------------------------------------------------------------------------------
// Base store
// ---------------------------------------------------------------------------------------

/// What one `sweep` did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// False when the previous sweep was less than `SWEEP_EVERY` ago and nothing was done.
    pub ran: bool,
    pub evicted: usize,
    pub evicted_bytes: u64,
    pub tmp_removed: usize,
}

/// The file base store: `base/<2 hex>/<revision>` under the state directory, temp files in
/// `base/tmp/`. One store per state directory, shared by every process that uses it.
#[derive(Debug, Clone)]
pub struct FileBaseStore {
    dir: PathBuf,
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A revision is 64 lowercase hex characters; anything else cannot be stored and must
/// never reach a path.
fn is_revision(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn not_found(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
}

fn age(now: SystemTime, then: SystemTime) -> Duration {
    now.duration_since(then).unwrap_or_default()
}

/// An entry opened so that its modification time can be set and its bytes flushed. Windows refuses both on a handle
/// opened read-only (`set_modified` needs the right to write attributes, `sync_all` the right to write).
#[cfg(windows)]
fn open_to_update(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).open(path)
}

#[cfg(not(windows))]
fn open_to_update(path: &Path) -> io::Result<File> {
    File::open(path)
}

/// Flush a directory's entries to disk, so a rename or create in it survives power loss.
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// The revisions `<state>/sync/state.json` names: every `.base.*.rev` and every entry
/// of every `.pending[].revs[]`. A missing file names none. A file that cannot be read or is
/// not that shape is an error: the sweep then evicts nothing instead of evicting blind.
fn pinned_revisions(state_dir: &Path) -> io::Result<HashSet<String>> {
    let path = state_dir.join("sync").join("state.json");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if not_found(&e) => return Ok(HashSet::new()),
        Err(e) => return Err(e),
    };
    let bad = |what: &str| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {what}", path.display()),
        )
    };
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| bad(&e.to_string()))?;
    let mut pinned = HashSet::new();
    match value.get("base") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::Object(base)) => {
            for item in base.values() {
                if let Some(rev) = item.get("rev").and_then(serde_json::Value::as_str) {
                    pinned.insert(rev.to_owned());
                }
            }
        }
        Some(_) => return Err(bad("`base` is not an object")),
    }
    match value.get("pending") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::Array(pending)) => {
            for op in pending {
                match op.get("revs") {
                    None | Some(serde_json::Value::Null) => {}
                    Some(serde_json::Value::Array(revs)) => {
                        pinned.extend(
                            revs.iter()
                                .filter_map(serde_json::Value::as_str)
                                .map(str::to_owned),
                        );
                    }
                    Some(_) => return Err(bad("`pending[].revs` is not an array")),
                }
            }
        }
        Some(_) => return Err(bad("`pending` is not an array")),
    }
    Ok(pinned)
}

/// Move `moved` back to `path` unless the entry was created anew meanwhile, in which case the
/// moved copy is deleted. A hard link fails on an existing target, which a rename would
/// silently replace.
fn restore(moved: &Path, path: &Path) -> io::Result<()> {
    restore_with(moved, path, |moved, path| fs::hard_link(moved, path))
}

/// `restore` with the link attempt injectable so tests can force the Android refusal. A hard
/// link or an existing destination removes only `moved`. On Android a refused link falls back
/// to a same-filesystem rename that never replaces, so a reader never sees a partial entry.
fn restore_with(
    moved: &Path,
    path: &Path,
    link: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    match link(moved, path) {
        Ok(()) => fs::remove_file(moved),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => fs::remove_file(moved),
        Err(e) => {
            #[cfg(any(
                target_os = "android",
                all(test, any(target_os = "macos", target_os = "linux"))
            ))]
            if matches!(
                e.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
            ) {
                return restore_by_rename(moved, path);
            }
            Err(e)
        }
    }
}

/// Android refuses hard links to app storage. `renameat2`/`renameatx_np` with `RENAME_NOREPLACE`
/// moves `moved` atomically only when `path` does not exist; an existing destination keeps its
/// bytes and only `moved` is removed.
#[cfg(any(
    target_os = "android",
    all(test, any(target_os = "macos", target_os = "linux"))
))]
fn restore_by_rename(moved: &Path, path: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    match renameat_with(CWD, moved, CWD, path, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(error) => {
            let error = io::Error::from(error);
            if error.kind() == io::ErrorKind::AlreadyExists {
                fs::remove_file(moved)
            } else {
                Err(error)
            }
        }
    }
}

impl FileBaseStore {
    /// Open the store under `state_dir`, creating `base/` and `base/tmp/`. Does not create
    /// `state_dir` itself, which the vault does when it opens (ST-1).
    pub fn new(state_dir: &Path) -> io::Result<FileBaseStore> {
        let dir = state_dir.join("base");
        for d in [&dir, &dir.join("tmp")] {
            match fs::create_dir(d) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) if not_found(&e) => {
                    fs::create_dir_all(d)?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(FileBaseStore { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn entry_path(&self, revision: &str) -> PathBuf {
        self.dir.join(&revision[..2]).join(revision)
    }

    fn tmp_dir(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    fn temp_path(&self, prefix: &str) -> PathBuf {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        self.tmp_dir()
            .join(format!("{prefix}-{}-{n}", std::process::id()))
    }

    /// Write `bytes` as a new entry: temp file in `base/tmp/`, then rename. Without `sync` no
    /// fsync; with it the file and the directory entries are flushed.
    fn write_new(&self, revision: &str, bytes: &[u8], sync: bool) -> io::Result<()> {
        let target = self.entry_path(revision);
        let tmp = self.temp_path(&revision[..12]);
        let result = (|| {
            let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            file.write_all(bytes)?;
            if sync {
                file.sync_all()?;
            }
            drop(file);
            let shard = target.parent();
            let shard_is_new = shard.is_some_and(|dir| !dir.exists());
            if let Some(parent) = shard {
                fs::create_dir_all(parent)?;
            }
            fs::rename(&tmp, &target)?;
            if sync {
                if let Some(parent) = shard {
                    sync_dir(parent)?;
                    if shard_is_new {
                        sync_dir(&self.dir)?;
                    }
                }
                sync_dir(&self.tmp_dir())?;
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    /// Set the modification time of an existing entry to now. `Ok(false)` when the entry is
    /// not at its path, either because it never was or because a sweep moved it away.
    fn refresh(&self, revision: &str) -> io::Result<bool> {
        let path = self.entry_path(revision);
        let file = match open_to_update(&path) {
            Ok(f) => f,
            Err(e) if not_found(&e) => return Ok(false),
            Err(e) => return Err(e),
        };
        match file.set_modified(SystemTime::now()) {
            Ok(()) => {}
            Err(e) if not_found(&e) => return Ok(false),
            Err(e) => return Err(e),
        }
        // The descriptor follows the inode, not the path: a sweep may have renamed the entry
        // into `base/tmp/` between the open and the touch. Look at the path again. If the
        // entry is gone, the caller writes it anew. If the sweep renames it after this look,
        // the sweep re-reads the modification time we just set and moves it back (`sweep`).
        match fs::metadata(&path) {
            Ok(_) => Ok(true),
            Err(e) if not_found(&e) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Delete `base/tmp/` files older than `TMP_MAX_AGE`.
    fn clear_tmp(&self, now: SystemTime) -> io::Result<usize> {
        let mut removed = 0;
        for entry in fs::read_dir(self.tmp_dir())? {
            let entry = entry?;
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(e) if not_found(&e) => continue,
                Err(e) => return Err(e),
            };
            if meta.is_file() && age(now, meta.modified()?) > TMP_MAX_AGE {
                match fs::remove_file(entry.path()) {
                    Ok(()) => removed += 1,
                    Err(e) if not_found(&e) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(removed)
    }

    /// Every stored entry as (path, modification time, size).
    fn entries(&self) -> io::Result<Vec<(PathBuf, SystemTime, u64)>> {
        let mut out = Vec::new();
        for shard in fs::read_dir(&self.dir)? {
            let shard = shard?;
            let name = shard.file_name();
            let name = name.to_string_lossy();
            if name.len() != 2 || !shard.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(shard.path())? {
                let entry = entry?;
                if !is_revision(&entry.file_name().to_string_lossy()) {
                    continue;
                }
                match entry.metadata() {
                    Ok(m) if m.is_file() => out.push((entry.path(), m.modified()?, m.len())),
                    Ok(_) => {}
                    Err(e) if not_found(&e) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(out)
    }

    /// Evict one entry by the rename-then-recheck protocol. Returns the bytes freed.
    fn evict(&self, path: &Path, now: SystemTime) -> io::Result<Option<u64>> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let moved = self.temp_path(&format!("evict-{}", &name[..12]));
        match fs::rename(path, &moved) {
            Ok(()) => {}
            Err(e) if not_found(&e) => return Ok(None),
            Err(e) => return Err(e),
        }
        let meta = fs::metadata(&moved)?;
        if age(now, meta.modified()?) > PROTECTED_FOR {
            fs::remove_file(&moved)?;
            return Ok(Some(meta.len()));
        }
        // A `put` refreshed it after the rename: it is protected again.
        restore(&moved, path)?;
        Ok(None)
    }

    /// Eviction, proven to run under the vault lock by the guard, at most once per
    /// `SWEEP_EVERY`: entries older than `MAX_AGE`, then least recently used entries until the
    /// store is within `MAX_BYTES`, never one modified within `PROTECTED_FOR`; also stale
    /// files in `base/tmp/`. Opening a vault never calls this.
    pub fn sweep(&self, guard: &LockGuard) -> io::Result<SweepReport> {
        self.sweep_with(guard, SystemTime::now(), MAX_BYTES)
    }

    fn sweep_with(
        &self,
        _guard: &LockGuard,
        now: SystemTime,
        max_bytes: u64,
    ) -> io::Result<SweepReport> {
        let marker = self.dir.join(".swept");
        match fs::metadata(&marker) {
            Ok(m) if age(now, m.modified()?) < SWEEP_EVERY => return Ok(SweepReport::default()),
            Ok(_) => {}
            Err(e) if not_found(&e) => {}
            Err(e) => return Err(e),
        }
        // Read the pins before anything is touched; a file that cannot be read means no
        // eviction at all in this run, and the marker stays old so the next write retries.
        let state_dir = self.dir.parent().unwrap_or(&self.dir);
        let pinned = pinned_revisions(state_dir)?;
        let mut report = SweepReport {
            ran: true,
            ..SweepReport::default()
        };
        // Before eviction starts moving candidates into `base/tmp/`, where they keep the
        // modification time they had.
        report.tmp_removed = self.clear_tmp(now)?;

        let mut total = 0u64;
        let mut live = Vec::new();
        for (path, modified, len) in self.entries()? {
            let is_pinned =
                pinned.contains(&*path.file_name().unwrap_or_default().to_string_lossy());
            if age(now, modified) > MAX_AGE
                && !is_pinned
                && let Some(freed) = self.evict(&path, now)?
            {
                report.evicted += 1;
                report.evicted_bytes += freed;
                continue;
            }
            total += len;
            live.push((path, modified, len));
        }
        if total > max_bytes {
            live.sort_by_key(|(_, modified, _)| *modified);
            for (path, modified, len) in live {
                if pinned.contains(&*path.file_name().unwrap_or_default().to_string_lossy()) {
                    continue;
                }
                if total <= max_bytes {
                    break;
                }
                if age(now, modified) <= PROTECTED_FOR {
                    break; // sorted oldest first: everything after is protected too
                }
                if let Some(freed) = self.evict(&path, now)? {
                    report.evicted += 1;
                    report.evicted_bytes += freed;
                    total = total.saturating_sub(len);
                }
            }
        }
        // Rewrite the marker: create-or-truncate sets its modification time to now.
        File::create(&marker)?;
        Ok(report)
    }
}

impl BaseStore for FileBaseStore {
    fn get(&self, revision: &str) -> io::Result<Option<Vec<u8>>> {
        if !is_revision(revision) {
            return Ok(None);
        }
        let path = self.entry_path(revision);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if not_found(&e) => return Ok(None),
            Err(e) => return Err(e),
        };
        if revision_of(&bytes) != revision {
            // Corrupt entry: delete it so the next `put` stores it anew.
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if not_found(&e) => {}
                Err(e) => return Err(e),
            }
            return Ok(None);
        }
        // `get` promises nothing about retention, so a failed refresh is not a failure.
        let _ = self.refresh(revision);
        Ok(Some(bytes))
    }

    fn put(&self, bytes: &[u8]) -> io::Result<Revision> {
        self.put_with(bytes, false)
    }
}

impl FileBaseStore {
    /// `put`, and the entry is on disk when this returns: the file and its directory
    /// entries are flushed, also when the entry already existed. For a revision that
    /// `sync/state.json` is about to name.
    pub fn put_synced(&self, bytes: &[u8]) -> io::Result<Revision> {
        self.put_with(bytes, true)
    }

    fn put_with(&self, bytes: &[u8], sync: bool) -> io::Result<Revision> {
        let revision = revision_of(bytes);
        if self.refresh(&revision)? {
            if sync {
                // An entry written earlier without a flush may not be on disk yet.
                let path = self.entry_path(&revision);
                match open_to_update(&path).and_then(|f| f.sync_all()) {
                    Ok(()) => {}
                    Err(e) if not_found(&e) => {
                        self.write_new(&revision, bytes, true)?;
                        return Ok(revision);
                    }
                    Err(e) => return Err(e),
                }
                if let Some(parent) = path.parent() {
                    sync_dir(parent)?;
                }
            }
        } else {
            self.write_new(&revision, bytes, sync)?;
        }
        Ok(revision)
    }
}

#[cfg(test)]
pub(crate) mod test_dir {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A unique canonical temp directory, removed on drop.
    pub struct TempDir(PathBuf);

    static N: AtomicU64 = AtomicU64::new(0);

    impl TempDir {
        pub fn new(label: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!(
                "basa-vstore-{label}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            TempDir(fs::canonicalize(dir).unwrap())
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_dir::TempDir;
    use super::*;

    fn store(label: &str) -> (TempDir, FileBaseStore) {
        let dir = TempDir::new(label);
        let store = FileBaseStore::new(dir.path()).unwrap();
        (dir, store)
    }

    fn set_age(path: &Path, age: Duration) {
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

    fn mtime(path: &Path) -> SystemTime {
        fs::metadata(path).unwrap().modified().unwrap()
    }

    fn guard(vault: &TempDir) -> LockGuard {
        LockGuard::acquire(vault.path()).unwrap()
    }

    // --- state directory ---

    #[test]
    fn state_dir_is_keyed_by_the_canonical_vault_path() {
        let vault = TempDir::new("st-vault");
        let root = TempDir::new("st-root");
        let dir = state_dir_for(vault.path(), Some(root.path())).unwrap();
        let key = &revision_of(vault.path().as_os_str().as_encoded_bytes())[..32];
        assert_eq!(dir, root.path().join("vaults").join(key));
        assert_eq!(key.len(), 32);
        assert!(!dir.exists(), "state_dir_for creates nothing");

        // Another spelling of the same directory resolves to the same state directory.
        let spelled = vault.path().join("sub/..");
        fs::create_dir(vault.path().join("sub")).unwrap();
        assert_eq!(state_dir_for(&spelled, Some(root.path())).unwrap(), dir);
    }

    #[test]
    fn a_vault_in_an_app_container_is_keyed_by_its_place_in_the_container() {
        let first = TempDir::new("st-container-1");
        let moved = TempDir::new("st-container-2");
        let canonical = |dir: &TempDir| fs::canonicalize(dir.path()).unwrap();
        for container in [&first, &moved] {
            fs::create_dir_all(container.path().join("Documents/Vault")).unwrap();
        }
        let key = |container: &TempDir| {
            let root = canonical(container);
            revision_of(&state_key_source(
                &root.join("Documents/Vault"),
                Some(&root),
            ))
        };
        assert_eq!(
            key(&first),
            key(&moved),
            "the same vault in a moved container keeps its state directory"
        );
        // the literal has the `/` of the iPhone's paths; a Windows path joins with `\`, and has no container
        #[cfg(unix)]
        assert_eq!(
            state_key_source(
                &canonical(&first).join("Documents/Vault"),
                Some(&canonical(&first))
            ),
            b"ios-container:Documents/Vault".to_vec()
        );

        // A vault outside the container, and every vault where there is no container, keeps the absolute rule.
        let outside = TempDir::new("st-container-outside");
        assert_eq!(
            state_key_source(&canonical(&outside), Some(&canonical(&first))),
            path_bytes(&canonical(&outside))
        );
        assert_eq!(
            state_key_source(&canonical(&outside), None),
            path_bytes(&canonical(&outside))
        );
    }

    #[cfg(unix)]
    #[test]
    fn state_dir_key_follows_symlinks() {
        let vault = TempDir::new("st-link-vault");
        let root = TempDir::new("st-link-root");
        let links = TempDir::new("st-links");
        let link = links.path().join("alias");
        std::os::unix::fs::symlink(vault.path(), &link).unwrap();
        assert_eq!(
            state_dir_for(&link, Some(root.path())).unwrap(),
            state_dir_for(vault.path(), Some(root.path())).unwrap()
        );
    }

    #[test]
    fn state_dir_inside_the_vault_is_refused() {
        let vault = TempDir::new("st-inside");
        let inside = vault.path().join(".state");
        let err = state_dir_for(vault.path(), Some(&inside)).unwrap_err();
        let refusal = is_state_inside_vault(&err).expect("state_inside_vault");
        assert!(refusal.state_dir.starts_with(vault.path()));
        assert!(err.to_string().contains("state_inside_vault"));
        // Through a symlink that points into the vault.
        #[cfg(unix)]
        {
            let outside = TempDir::new("st-inside-link");
            let link = outside.path().join("l");
            std::os::unix::fs::symlink(vault.path(), &link).unwrap();
            let err = state_dir_for(vault.path(), Some(&link)).unwrap_err();
            assert!(is_state_inside_vault(&err).is_some());
        }
        // A missing vault is a plain io error, not a refusal.
        let err = state_dir_for(&vault.path().join("absent"), Some(vault.path())).unwrap_err();
        assert!(is_state_inside_vault(&err).is_none());
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn default_state_root_follows_the_platform() {
        // Run in a child-free way: only the pure function, with the environment as it is.
        let vault = TempDir::new("st-default");
        let from_env = std::env::var_os("BASA_STATE_DIR").filter(|v| !v.is_empty());
        let dir = state_dir_for(vault.path(), None).unwrap();
        let expected_root = match from_env {
            Some(root) => PathBuf::from(root),
            None if cfg!(target_os = "macos") => std::env::home_dir()
                .unwrap()
                .join("Library/Application Support/Basa"),
            None if cfg!(windows) => {
                PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Basa")
            }
            None => match std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
                Some(x) => PathBuf::from(x).join("basa"),
                None => std::env::home_dir().unwrap().join(".local/state/basa"),
            },
        };
        assert!(dir.starts_with(resolve_lenient(&expected_root).unwrap()));
        assert_eq!(dir.parent().unwrap().file_name().unwrap(), "vaults");
    }

    // --- put and get ---

    #[test]
    fn put_then_get_returns_the_exact_bytes() {
        let (dir, store) = store("put-get");
        let bytes = b"\xef\xbb\xbf---\r\nid: a\r\n---\r\n\xff not utf8";
        let rev = store.put(bytes).unwrap();
        assert_eq!(rev, revision_of(bytes));
        assert_eq!(store.get(&rev).unwrap().as_deref(), Some(&bytes[..]));
        assert!(dir.path().join("base").join(&rev[..2]).join(&rev).is_file());
        assert_eq!(
            fs::read_dir(dir.path().join("base/tmp")).unwrap().count(),
            0
        );
    }

    #[test]
    fn get_of_an_unknown_or_malformed_revision_is_none() {
        let (_dir, store) = store("get-none");
        assert_eq!(store.get(&"0".repeat(64)).unwrap(), None);
        assert_eq!(store.get("../../x").unwrap(), None);
        assert_eq!(store.get("").unwrap(), None);
        assert_eq!(store.get(&"A".repeat(64)).unwrap(), None);
    }

    #[test]
    fn get_deletes_a_corrupt_entry() {
        let (_dir, store) = store("corrupt");
        let rev = store.put(b"original").unwrap();
        let path = store.entry_path(&rev);
        fs::write(&path, b"tampered").unwrap();
        assert_eq!(store.get(&rev).unwrap(), None);
        assert!(!path.exists());
        // The next put stores it anew.
        store.put(b"original").unwrap();
        assert_eq!(store.get(&rev).unwrap().as_deref(), Some(&b"original"[..]));
    }

    #[test]
    fn put_refreshes_an_existing_entry_and_get_does_too() {
        let (_dir, store) = store("refresh");
        let rev = store.put(b"same").unwrap();
        let path = store.entry_path(&rev);
        set_age(&path, 10 * DAY);
        assert_eq!(store.put(b"same").unwrap(), rev);
        assert!(age(SystemTime::now(), mtime(&path)) < Duration::from_secs(60));
        set_age(&path, 10 * DAY);
        store.get(&rev).unwrap().unwrap();
        assert!(age(SystemTime::now(), mtime(&path)) < Duration::from_secs(60));
    }

    #[test]
    fn put_writes_anew_when_the_entry_was_moved_away() {
        let (_dir, store) = store("moved");
        let rev = store.put(b"evicted").unwrap();
        fs::remove_file(store.entry_path(&rev)).unwrap();
        assert_eq!(store.put(b"evicted").unwrap(), rev);
        assert!(store.entry_path(&rev).is_file());
    }

    #[test]
    fn put_fails_when_the_base_directory_is_gone() {
        let (dir, store) = store("gone");
        fs::remove_dir_all(dir.path().join("base")).unwrap();
        assert!(store.put(b"x").is_err());
    }

    #[test]
    fn concurrent_puts_of_the_same_bytes_all_succeed() {
        let (_dir, store) = store("concurrent");
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let store = store.clone();
                std::thread::spawn(move || {
                    for i in 0..50 {
                        let bytes = format!("page {}", i % 5);
                        let rev = store.put(bytes.as_bytes()).unwrap();
                        assert_eq!(store.get(&rev).unwrap().as_deref(), Some(bytes.as_bytes()));
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    }

    // --- sweep ---

    #[test]
    fn sweep_evicts_old_entries_and_stale_tmp_but_keeps_fresh_ones() {
        let (dir, store) = store("sweep-age");
        let old = store.put(b"old").unwrap();
        let mid = store.put(b"mid").unwrap();
        let fresh = store.put(b"fresh").unwrap();
        set_age(&store.entry_path(&old), 31 * DAY);
        set_age(&store.entry_path(&mid), 29 * DAY);
        let stale_tmp = store.tmp_dir().join("stale");
        let young_tmp = store.tmp_dir().join("young");
        fs::write(&stale_tmp, b"x").unwrap();
        fs::write(&young_tmp, b"x").unwrap();
        set_age(&stale_tmp, Duration::from_hours(2));

        let report = store
            .sweep_with(&guard(&dir), SystemTime::now(), MAX_BYTES)
            .unwrap();
        assert_eq!(
            report,
            SweepReport {
                ran: true,
                evicted: 1,
                evicted_bytes: 3,
                tmp_removed: 1
            }
        );
        assert_eq!(store.get(&old).unwrap(), None);
        assert!(store.get(&mid).unwrap().is_some());
        assert!(store.get(&fresh).unwrap().is_some());
        assert!(!stale_tmp.exists() && young_tmp.exists());
        // The evicted candidate left nothing behind in tmp.
        assert_eq!(fs::read_dir(store.tmp_dir()).unwrap().count(), 1);
    }

    #[test]
    fn sweep_runs_once_a_day() {
        let (dir, store) = store("sweep-once");
        let g = guard(&dir);
        assert!(store.sweep(&g).unwrap().ran);
        let rev = store.put(b"late").unwrap();
        set_age(&store.entry_path(&rev), 40 * DAY);
        assert_eq!(store.sweep(&g).unwrap(), SweepReport::default());
        assert!(store.entry_path(&rev).exists());
        set_age(
            &store.dir().join(".swept"),
            25 * 60 * 60 * Duration::from_secs(1),
        );
        let report = store.sweep(&g).unwrap();
        assert!(report.ran);
        assert_eq!(report.evicted, 1);
    }

    #[test]
    fn size_cap_evicts_least_recently_used_and_never_a_protected_entry() {
        let (dir, store) = store("sweep-cap");
        let revs: Vec<_> = (0..5)
            .map(|i| store.put(&[b'a' + i; 100]).unwrap())
            .collect();
        // Ages: 5 d, 4 d, 3 d (older than protection), and two within 24 h.
        for (rev, days) in revs.iter().zip([5u32, 4, 3]) {
            set_age(&store.entry_path(rev), days * DAY);
        }
        set_age(&store.entry_path(&revs[3]), Duration::from_secs(3600));
        // Cap of 250: 500 bytes stored, so evict LRU until at most 250 remain.
        let report = store
            .sweep_with(&guard(&dir), SystemTime::now(), 250)
            .unwrap();
        assert_eq!(report.evicted, 3);
        assert_eq!(report.evicted_bytes, 300);
        assert_eq!(store.get(&revs[0]).unwrap(), None);
        assert_eq!(store.get(&revs[1]).unwrap(), None);
        assert_eq!(store.get(&revs[2]).unwrap(), None);
        assert!(store.get(&revs[3]).unwrap().is_some());
        assert!(store.get(&revs[4]).unwrap().is_some());
    }

    #[test]
    fn the_cap_is_soft_for_protected_entries() {
        let (dir, store) = store("sweep-soft");
        let a = store.put(&[1u8; 100]).unwrap();
        let b = store.put(&[2u8; 100]).unwrap();
        let report = store
            .sweep_with(&guard(&dir), SystemTime::now(), 10)
            .unwrap();
        assert_eq!(report.evicted, 0);
        assert!(store.get(&a).unwrap().is_some() && store.get(&b).unwrap().is_some());
    }

    #[test]
    fn evict_gives_back_an_entry_refreshed_after_the_rename() {
        let (_dir, store) = store("evict-race");
        let rev = store.put(b"racy").unwrap();
        let path = store.entry_path(&rev);
        // The entry is old when selected; a put refreshes it right after the sweep's rename.
        // Simulated by evicting with a clock that makes it look fresh: the recheck must move
        // it back instead of deleting it.
        set_age(&path, 31 * DAY);
        let fresh_clock = SystemTime::now() - 31 * DAY;
        assert_eq!(store.evict(&path, fresh_clock).unwrap(), None);
        assert!(path.is_file());
        assert_eq!(fs::read_dir(store.tmp_dir()).unwrap().count(), 0);
    }

    #[test]
    fn restore_never_replaces_an_entry_created_meanwhile() {
        let (_dir, store) = store("restore");
        let path = store.dir().join("entry");
        let moved = store.tmp_dir().join("moved");
        fs::write(&path, b"new").unwrap();
        fs::write(&moved, b"moved").unwrap();
        restore(&moved, &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert!(!moved.exists());
        fs::remove_file(&path).unwrap();
        fs::write(&moved, b"moved").unwrap();
        restore(&moved, &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"moved");
        assert!(!moved.exists());
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn restore_uses_a_noreplace_rename_when_linking_is_refused() {
        let (_dir, store) = store("restore-rename-race");
        let path = store.dir().join("entry");
        let moved = store.tmp_dir().join("moved");
        fs::write(&moved, b"moved").unwrap();
        restore_with(&moved, &path, |_, path| {
            fs::write(path, b"new").unwrap();
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        })
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert!(!moved.exists());
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn restore_renames_into_an_absent_entry_when_linking_is_refused() {
        let (_dir, store) = store("restore-rename");
        let path = store.dir().join("entry");
        let moved = store.tmp_dir().join("moved");
        let bytes = b"\xef\xbb\xbf---\r\nid: a\r\n---\r\n\xff not utf8";
        fs::write(&moved, bytes).unwrap();
        restore_with(&moved, &path, |_, _| {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        })
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(!moved.exists());
    }

    // --- sync pins and durable put ---

    fn write_state(dir: &TempDir, json: &str) {
        fs::create_dir_all(dir.path().join("sync")).unwrap();
        fs::write(dir.path().join("sync/state.json"), json).unwrap();
    }

    #[test]
    fn sweep_keeps_a_pinned_31_day_old_entry_and_evicts_an_unpinned_one() {
        let (dir, store) = store("sweep-pins");
        let in_base = store.put(b"base of an item").unwrap();
        let in_pending = store.put(b"uploaded by a pending op").unwrap();
        let unpinned = store.put(b"nobody names this").unwrap();
        for rev in [&in_base, &in_pending, &unpinned] {
            set_age(&store.entry_path(rev), 31 * DAY);
        }
        write_state(
            &dir,
            &format!(
                r#"{{"epoch":"e","seq":3,"base":{{"a.md":{{"path":"A.md","rev":"{in_base}","id":"x"}}}},
                    "pending":[{{"seq_no":1,"revs":["{in_pending}"]}},{{"seq_no":2}}]}}"#
            ),
        );
        let report = store
            .sweep_with(&guard(&dir), SystemTime::now(), MAX_BYTES)
            .unwrap();
        assert_eq!(report.evicted, 1, "{report:?}");
        assert!(store.entry_path(&in_base).is_file(), "named in the base");
        assert!(
            store.entry_path(&in_pending).is_file(),
            "named by a pending op"
        );
        assert!(!store.entry_path(&unpinned).exists(), "unpinned entries go");
    }

    #[test]
    fn the_size_cap_skips_pinned_entries_too() {
        let (dir, store) = store("sweep-pins-cap");
        let pinned = store.put(&[1u8; 100]).unwrap();
        let other = store.put(&[2u8; 100]).unwrap();
        set_age(&store.entry_path(&pinned), 5 * DAY);
        set_age(&store.entry_path(&other), 4 * DAY);
        write_state(&dir, &format!(r#"{{"base":{{"k":{{"rev":"{pinned}"}}}}}}"#));
        let report = store
            .sweep_with(&guard(&dir), SystemTime::now(), 150)
            .unwrap();
        assert_eq!(report.evicted, 1);
        assert!(store.entry_path(&pinned).is_file());
        assert!(!store.entry_path(&other).exists());
    }

    #[test]
    fn a_sweep_that_cannot_read_the_pins_evicts_nothing_and_fails() {
        let (dir, store) = store("sweep-bad-state");
        let old = store.put(b"old").unwrap();
        set_age(&store.entry_path(&old), 31 * DAY);
        for bad in [
            "{ not json",
            r#"{"base":[1]}"#,
            r#"{"pending":{"a":1}}"#,
            r#"{"pending":[{"revs":"x"}]}"#,
        ] {
            write_state(&dir, bad);
            let err = store
                .sweep_with(&guard(&dir), SystemTime::now(), MAX_BYTES)
                .unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData, "{bad}");
            assert!(store.entry_path(&old).is_file(), "{bad}");
            assert!(
                !dir.path().join("base/.swept").exists(),
                "the run retries next time"
            );
        }
        // A state.json that is a directory cannot be read either.
        fs::remove_file(dir.path().join("sync/state.json")).unwrap();
        fs::create_dir(dir.path().join("sync/state.json")).unwrap();
        assert!(
            store
                .sweep_with(&guard(&dir), SystemTime::now(), MAX_BYTES)
                .is_err()
        );
        assert!(store.entry_path(&old).is_file());
        // With no state.json at all nothing is pinned.
        fs::remove_dir(dir.path().join("sync/state.json")).unwrap();
        let report = store
            .sweep_with(&guard(&dir), SystemTime::now(), MAX_BYTES)
            .unwrap();
        assert_eq!(report.evicted, 1);
    }

    #[test]
    fn put_synced_stores_refreshes_and_rewrites_an_entry() {
        let (_dir, store) = store("put-synced");
        let rev = store.put_synced(b"pinned base").unwrap();
        assert_eq!(rev, revision_of(b"pinned base"));
        assert_eq!(
            store.get(&rev).unwrap().as_deref(),
            Some(&b"pinned base"[..])
        );
        assert_eq!(fs::read_dir(store.tmp_dir()).unwrap().count(), 0);
        // An entry written without a flush is flushed and refreshed.
        let plain = store.put(b"plain").unwrap();
        set_age(&store.entry_path(&plain), 10 * DAY);
        assert_eq!(store.put_synced(b"plain").unwrap(), plain);
        assert!(age(SystemTime::now(), mtime(&store.entry_path(&plain))) < Duration::from_secs(60));
        // An entry a sweep moved away is written anew.
        fs::remove_file(store.entry_path(&rev)).unwrap();
        assert_eq!(store.put_synced(b"pinned base").unwrap(), rev);
        assert!(store.entry_path(&rev).is_file());
    }
}
