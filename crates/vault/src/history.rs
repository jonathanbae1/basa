//! Page history: the replaced version of a page, kept at most every 10 minutes, 50 per
//! page, as `history/<id>/<unix ms>-<first 12 hex of the revision>.md` under the local state
//! directory. The snapshot is of the pre-image, the bytes a coordinated write is about to
//! destroy. History is local and never synced.

use crate::journal::unix_ms;
use crate::lock::LockGuard;
use basa_core::ops::revision_of;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// At least ten minutes must separate snapshots of one page.
pub const SNAPSHOT_INTERVAL_MS: u64 = 10 * 60 * 1000;
/// Keep at most 50 snapshots per page.
pub const MAX_SNAPSHOTS_PER_PAGE: usize = 50;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One saved version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    /// Unix ms when it was saved.
    pub ms: u64,
    /// The first 12 hex characters of the revision of its bytes.
    pub revision12: String,
    pub path: PathBuf,
}

/// History under one state directory.
#[derive(Debug, Clone)]
pub struct History {
    dir: PathBuf,
}

/// A page id becomes a directory name: refuse anything that could leave the history directory.
fn check_id(id: &str) -> io::Result<()> {
    let bad = id.is_empty()
        || id == "."
        || id == ".."
        || id.starts_with('.')
        || id.contains(['/', '\\', '\0']);
    if bad {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not a usable page id for history: {id:?}"),
        ));
    }
    Ok(())
}

fn not_found(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
}

/// `<ms>-<12 hex>.md`.
fn parse_name(name: &str) -> Option<(u64, String)> {
    let stem = name.strip_suffix(".md")?;
    let (ms, rev) = stem.split_once('-')?;
    let valid_rev = rev.len() == 12 && rev.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !valid_rev || !ms.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((ms.parse().ok()?, rev.to_owned()))
}

fn create_dir_if_missing(dir: &Path) -> io::Result<()> {
    match fs::create_dir(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

impl History {
    /// History under `state_dir`. Creates nothing until the first snapshot.
    pub fn new(state_dir: &Path) -> History {
        History {
            dir: state_dir.join("history"),
        }
    }

    fn page_dir(&self, id: &str) -> io::Result<PathBuf> {
        check_id(id)?;
        Ok(self.dir.join(id))
    }

    /// The snapshots of page `id`, oldest first. A page with none is an empty list.
    pub fn snapshots(&self, id: &str) -> io::Result<Vec<SnapshotInfo>> {
        let dir = self.page_dir(id)?;
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if not_found(&e) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some((ms, revision12)) = parse_name(&name) {
                out.push(SnapshotInfo {
                    ms,
                    revision12,
                    path: entry.path(),
                });
            }
        }
        out.sort_by(|a, b| (a.ms, &a.revision12).cmp(&(b.ms, &b.revision12)));
        Ok(out)
    }

    /// The saved bytes of a snapshot.
    pub fn read(&self, snapshot: &SnapshotInfo) -> io::Result<Vec<u8>> {
        fs::read(&snapshot.path)
    }

    /// Whether a snapshot of `pre_image` is due at `now_ms`: the page has no
    /// snapshot, or its newest is at least `SNAPSHOT_INTERVAL_MS` old and holds other bytes.
    pub fn is_due(&self, id: &str, pre_image: &[u8], now_ms: u64) -> io::Result<bool> {
        let Some(newest) = self.snapshots(id)?.pop() else {
            return Ok(true);
        };
        if now_ms.saturating_sub(newest.ms) < SNAPSHOT_INTERVAL_MS {
            return Ok(false);
        }
        if revision_of(pre_image)[..12] != newest.revision12 {
            return Ok(true);
        }
        // Same 12 characters: only the bytes themselves decide.
        Ok(self.read(&newest)? != pre_image)
    }

    /// Save `pre_image` of page `id` if a snapshot is due. A failure must reject the
    /// write: it never proceeds without the recovery it is supposed to have. Call before the
    /// commit point; the guard proves the vault lock is held.
    pub fn save_if_due(
        &self,
        guard: &LockGuard,
        id: &str,
        pre_image: &[u8],
    ) -> io::Result<Option<SnapshotInfo>> {
        self.save_if_due_at(guard, id, pre_image, unix_ms())
    }

    pub fn save_if_due_at(
        &self,
        guard: &LockGuard,
        id: &str,
        pre_image: &[u8],
        now_ms: u64,
    ) -> io::Result<Option<SnapshotInfo>> {
        if !self.is_due(id, pre_image, now_ms)? {
            return Ok(None);
        }
        self.save_at(guard, id, pre_image, now_ms).map(Some)
    }

    /// Save `bytes` of page `id` unconditionally: a restore always keeps the current version
    /// first.
    pub fn save(&self, guard: &LockGuard, id: &str, bytes: &[u8]) -> io::Result<SnapshotInfo> {
        self.save_at(guard, id, bytes, unix_ms())
    }

    pub fn save_at(
        &self,
        _guard: &LockGuard,
        id: &str,
        bytes: &[u8],
        now_ms: u64,
    ) -> io::Result<SnapshotInfo> {
        let page_dir = self.page_dir(id)?;
        // Not recursive: a state directory that is gone stays gone and the save fails.
        create_dir_if_missing(&self.dir)?;
        create_dir_if_missing(&page_dir)?;
        let revision12 = revision_of(bytes)[..12].to_owned();
        let target = page_dir.join(format!("{now_ms}-{revision12}.md"));
        let tmp = page_dir.join(format!(
            ".tmp-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let result = (|| {
            let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &target)?;
            #[cfg(unix)]
            fs::File::open(&page_dir)?.sync_all()?;
            Ok(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(SnapshotInfo {
            ms: now_ms,
            revision12,
            path: target,
        })
    }

    /// Delete the oldest snapshots of `id` beyond `MAX_SNAPSHOTS_PER_PAGE`, after the commit
    /// (a failure is a `history` warning). Returns how many were deleted.
    pub fn prune(&self, _guard: &LockGuard, id: &str) -> io::Result<usize> {
        let all = self.snapshots(id)?;
        let excess = all.len().saturating_sub(MAX_SNAPSHOTS_PER_PAGE);
        let mut removed = 0;
        for snapshot in &all[..excess] {
            match fs::remove_file(&snapshot.path) {
                Ok(()) => removed += 1,
                Err(e) if not_found(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(removed)
    }

    /// A page deleted for good takes its history with it. A page in the trash keeps it.
    pub fn remove_page(&self, _guard: &LockGuard, id: &str) -> io::Result<()> {
        match fs::remove_dir_all(self.page_dir(id)?) {
            Ok(()) => Ok(()),
            Err(e) if not_found(&e) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base_store::test_dir::TempDir;

    const T0: u64 = 1_700_000_000_000;
    const MIN: u64 = 60_000;

    fn setup(label: &str) -> (TempDir, TempDir, History, LockGuard) {
        let state = TempDir::new(label);
        let vault = TempDir::new(&format!("{label}-vault"));
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let history = History::new(state.path());
        (state, vault, history, guard)
    }

    #[test]
    fn the_first_pre_image_is_saved_under_the_documented_name() {
        let (state, _vault, history, guard) = setup("first");
        let bytes = b"---\nid: p1\n---\n\xff body";
        let snap = history
            .save_if_due_at(&guard, "p1", bytes, T0)
            .unwrap()
            .expect("no snapshot yet means due");
        let rev = revision_of(bytes);
        assert_eq!(snap.ms, T0);
        assert_eq!(snap.revision12, rev[..12]);
        assert_eq!(
            snap.path,
            state
                .path()
                .join("history/p1")
                .join(format!("{T0}-{}.md", &rev[..12]))
        );
        assert_eq!(fs::read(&snap.path).unwrap(), bytes);
        assert_eq!(history.read(&snap).unwrap(), bytes);
        assert_eq!(history.snapshots("p1").unwrap(), vec![snap]);
        // No temp file is left behind.
        assert_eq!(
            fs::read_dir(state.path().join("history/p1"))
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn a_snapshot_is_due_only_after_ten_minutes_and_for_other_bytes() {
        let (_state, _vault, history, guard) = setup("rule");
        history
            .save_if_due_at(&guard, "p", b"v1", T0)
            .unwrap()
            .unwrap();
        // Inside the window, whatever the bytes.
        for dt in [0, MIN, 9 * MIN, 10 * MIN - 1] {
            assert!(
                history
                    .save_if_due_at(&guard, "p", b"v2", T0 + dt)
                    .unwrap()
                    .is_none()
            );
        }
        // At 10 minutes, the same bytes as the newest snapshot: nothing to keep.
        assert!(
            history
                .save_if_due_at(&guard, "p", b"v1", T0 + 10 * MIN)
                .unwrap()
                .is_none()
        );
        // At 10 minutes, other bytes: due.
        let second = history
            .save_if_due_at(&guard, "p", b"v2", T0 + 10 * MIN)
            .unwrap()
            .unwrap();
        assert_eq!(second.ms, T0 + 10 * MIN);
        // The window restarts from the newest snapshot.
        assert!(
            history
                .save_if_due_at(&guard, "p", b"v3", T0 + 19 * MIN)
                .unwrap()
                .is_none()
        );
        assert!(
            history
                .save_if_due_at(&guard, "p", b"v3", T0 + 20 * MIN)
                .unwrap()
                .is_some()
        );
        assert_eq!(history.snapshots("p").unwrap().len(), 3);
        // Another page has its own window.
        assert!(
            history
                .save_if_due_at(&guard, "q", b"v1", T0 + MIN)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn a_clock_that_went_backwards_is_not_due() {
        let (_state, _vault, history, guard) = setup("clock");
        history
            .save_if_due_at(&guard, "p", b"v1", T0)
            .unwrap()
            .unwrap();
        assert!(
            history
                .save_if_due_at(&guard, "p", b"v2", T0 - 20 * MIN)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_restore_always_snapshots() {
        let (_state, _vault, history, guard) = setup("restore");
        history.save_at(&guard, "p", b"v1", T0).unwrap();
        // Inside the window and with identical bytes: still kept.
        let again = history.save_at(&guard, "p", b"v1", T0 + 1).unwrap();
        assert_eq!(again.ms, T0 + 1);
        assert_eq!(history.snapshots("p").unwrap().len(), 2);
    }

    #[test]
    fn snapshots_list_oldest_first_and_ignore_other_files() {
        let (state, _vault, history, guard) = setup("list");
        for (i, ms) in [T0 + 5, T0, T0 + 9].into_iter().enumerate() {
            history
                .save_at(&guard, "p", format!("v{i}").as_bytes(), ms)
                .unwrap();
        }
        let dir = state.path().join("history/p");
        for junk in [
            ".tmp-1-1",
            "notes.txt",
            "12-short.md",
            "x-0123456789ab.md",
            "5-0123456789AB.md",
        ] {
            fs::write(dir.join(junk), b"x").unwrap();
        }
        let ms: Vec<_> = history
            .snapshots("p")
            .unwrap()
            .iter()
            .map(|s| s.ms)
            .collect();
        assert_eq!(ms, vec![T0, T0 + 5, T0 + 9]);
        assert!(history.snapshots("nobody").unwrap().is_empty());
    }

    #[test]
    fn prune_keeps_the_newest_fifty() {
        let (_state, _vault, history, guard) = setup("prune");
        for i in 0..55u64 {
            history
                .save_at(&guard, "p", format!("v{i}").as_bytes(), T0 + i)
                .unwrap();
        }
        assert_eq!(history.snapshots("p").unwrap().len(), 55);
        assert_eq!(history.prune(&guard, "p").unwrap(), 5);
        let left = history.snapshots("p").unwrap();
        assert_eq!(left.len(), MAX_SNAPSHOTS_PER_PAGE);
        assert_eq!(left[0].ms, T0 + 5);
        assert_eq!(left.last().unwrap().ms, T0 + 54);
        assert_eq!(history.read(&left[0]).unwrap(), b"v5");
        assert_eq!(history.prune(&guard, "p").unwrap(), 0);
        assert_eq!(history.prune(&guard, "never-saved").unwrap(), 0);
    }

    #[test]
    fn remove_page_takes_its_history_with_it() {
        let (state, _vault, history, guard) = setup("remove");
        history.save_at(&guard, "p", b"v", T0).unwrap();
        history.save_at(&guard, "q", b"v", T0).unwrap();
        history.remove_page(&guard, "p").unwrap();
        assert!(!state.path().join("history/p").exists());
        assert!(state.path().join("history/q").exists());
        history.remove_page(&guard, "p").unwrap();
    }

    #[test]
    fn an_id_cannot_leave_the_history_directory() {
        let (state, _vault, history, guard) = setup("ids");
        for bad in ["", ".", "..", "../x", "a/b", ".hidden", "a\\b", "a\0b"] {
            let err = history.save_at(&guard, bad, b"v", T0).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
            assert!(history.snapshots(bad).is_err());
        }
        assert!(!state.path().join("history").exists());
    }

    #[test]
    fn a_gone_state_directory_fails_the_save_and_is_not_recreated() {
        let (state, _vault, history, guard) = setup("gone");
        fs::remove_dir_all(state.path()).unwrap();
        let err = history.save_if_due_at(&guard, "p", b"v", T0).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(!state.path().exists());
    }
}
