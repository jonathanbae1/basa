//! A recursive watcher of a vault folder that delivers debounced `ChangeBatch`es. The paths are hints:
//! `Vault::refresh` scans again and decides (WT-10).
//!
//! - WT-1 `Watcher::start` returns at once and reports nothing that already exists; a missing path is
//!   `NotFound`, a file is `NotADirectory`; the callback runs on the watcher's own thread, one batch at a time.
//! - WT-2 dropping the `Watcher` stops it: no callback runs or will run afterwards; one in progress is waited for.
//! - WT-3 `changed` and `removed` are vault-relative, sorted, free of duplicates and disjoint; an empty batch
//!   is not delivered.
//! - WT-4 a path with a component starting with `.` is ignored, except a first component `.trash`; a path with a
//!   component containing `.basa-tmp-` or an older version's temp marker is ignored.
//! - WT-5 each noted path is looked at again when the batch is cut: a symlink is ignored, a regular file is
//!   `changed`, a folder becomes the files below it, a missing path is `removed`. A folder noted only for a change to
//!   itself (a modification that is not a rename) holds no file an event did not name, and is not listed: Windows
//!   reports the listing of a folder as such a change, so listing it would note it again.
//! - WT-6 a batch is cut 150 ms after the last event, and at the latest 1 s after the first one not delivered.
//! - WT-7 events that arrive during a callback are kept and delivered after it, in order.
//! - WT-8 when the root disappears one batch carries the report `watch_root_missing`; nothing follows. Windows
//!   reports nothing about the watched folder itself when it is renamed, so there its parent is watched too; when
//!   the parent cannot be watched (a folder that may be entered but not listed), the watcher still starts and checks
//!   once a second while idle that the root exists.

use crate::paths::{display, to_relative};
use crate::scan::TEMP_MARKERS;
use basa_core::report::Report;
use basa_core::vault_paths::is_hidden_path;
use notify::event::ModifyKind;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// A batch is cut this long after the last event of a burst.
const QUIET: Duration = Duration::from_millis(150);
/// A batch is cut this long after its first event at the latest, however many events keep arriving.
const CEILING: Duration = Duration::from_secs(1);
/// How often an idle watcher checks that the root exists, when no event would tell it (WT-8).
const ROOT_CHECK: Duration = Duration::from_secs(1);

/// What changed in the vault since the last batch.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChangeBatch {
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub reports: Vec<Report>,
}

enum Message {
    Event(notify::Result<notify::Event>),
    Stop,
}

/// A running watch; dropping it stops it.
pub struct Watcher {
    backend: Option<RecommendedWatcher>,
    stopped: std::sync::Arc<AtomicBool>,
    send: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    /// Watches `root` and everything below it, and calls `on_batch` on a thread of its own.
    pub fn start(
        root: &Path,
        on_batch: impl Fn(ChangeBatch) + Send + 'static,
    ) -> io::Result<Watcher> {
        let root = fs::canonicalize(root)?;
        if !root.is_dir() {
            let text = format!("{} is not a folder", display(&root));
            return Err(io::Error::new(io::ErrorKind::NotADirectory, text));
        }
        let (send, receive) = mpsc::channel();
        let events = send.clone();
        let mut backend = notify::recommended_watcher(move |event| {
            let _ = events.send(Message::Event(event));
        })
        .map_err(into_io)?;
        backend
            .watch(&root, RecursiveMode::Recursive)
            .map_err(into_io)?;
        // Windows reports nothing about the watched folder itself when it is renamed: its parent is watched for that,
        // and when the parent cannot be watched the root is checked instead (WT-8).
        #[cfg(windows)]
        let check_root = root
            .parent()
            .is_some_and(|parent| backend.watch(parent, RecursiveMode::NonRecursive).is_err());
        #[cfg(not(windows))]
        let check_root = false;
        let stopped = std::sync::Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let thread = thread::Builder::new()
            .name("basa-watch".into())
            .spawn(move || run(&root, &receive, &on_batch, &flag, check_root))?;
        Ok(Watcher {
            backend: Some(backend),
            stopped,
            send,
            thread: Some(thread),
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // No new event first, then the thread: it finishes the callback it is in and delivers no other.
        self.backend.take();
        self.stopped.store(true, Ordering::SeqCst);
        let _ = self.send.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn into_io(error: notify::Error) -> io::Error {
    match error.kind {
        notify::ErrorKind::Io(error) => error,
        _ => io::Error::other(error),
    }
}

/// Whether a vault-relative path is one the watcher does not report (WT-4).
fn ignored(rel: &str) -> bool {
    is_hidden_path(rel)
        || rel
            .split('/')
            .any(|part| TEMP_MARKERS.iter().any(|marker| part.contains(marker)))
}

/// The events of one burst, until its batch is cut.
#[derive(Default)]
struct Pending {
    /// Each noted path, with whether a folder there is listed when the batch is cut (WT-5).
    paths: BTreeMap<String, bool>,
    reports: Vec<Report>,
    root_event: bool,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Pending {
    fn note(&mut self, root: &Path, event: notify::Result<notify::Event>) {
        let now = Instant::now();
        match event {
            Ok(event) if matches!(event.kind, EventKind::Access(_)) => return,
            // An event about the parent's other entries (watched on Windows for WT-8) is not about the vault: it
            // neither notes a path nor moves the cut of a batch.
            Ok(event)
                if !event.paths.is_empty()
                    && event
                        .paths
                        .iter()
                        .all(|path| to_relative(root, path).is_none()) =>
            {
                return;
            }
            Ok(event) => {
                let list = !matches!(event.kind, EventKind::Modify(kind) if !matches!(kind, ModifyKind::Name(_)));
                for path in &event.paths {
                    match to_relative(root, path) {
                        Some(rel) if rel.is_empty() => self.root_event = true,
                        Some(rel) if !ignored(&rel) => {
                            *self.paths.entry(rel).or_default() |= list;
                        }
                        _ => {}
                    }
                }
            }
            Err(error) => self.reports.push(Report::Other {
                code: "watch_error".into(),
                message: format!("the workspace watcher failed: {error}"),
            }),
        }
        let noted = self.root_event || !self.paths.is_empty() || !self.reports.is_empty();
        if noted {
            self.first.get_or_insert(now);
            self.last = Some(now);
        }
    }

    /// When the batch must be cut, if there is anything to cut (WT-6).
    fn deadline(&self) -> Option<Instant> {
        Some((self.last? + QUIET).min(self.first? + CEILING))
    }
}

/// The regular files below `dir`, which are not ignored and not reached through a symlink (WT-5).
fn files_below(root: &Path, rel: &str, changed: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(root.join(rel)) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let child = format!("{rel}/{name}");
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if ignored(&child) {
            continue;
        }
        if kind.is_dir() {
            files_below(root, &child, changed);
        } else if kind.is_file() {
            changed.insert(child);
        }
    }
}

/// The batch for what was noted, looking at each path again now (WT-5).
fn cut(root: &Path, pending: Pending, gone: &mut bool) -> Option<ChangeBatch> {
    let (mut changed, mut removed) = (BTreeSet::new(), BTreeSet::new());
    for (rel, &list) in &pending.paths {
        match fs::symlink_metadata(root.join(rel)) {
            Ok(meta) if meta.is_file() => {
                changed.insert(rel.clone());
            }
            Ok(meta) if meta.is_dir() && list => files_below(root, rel, &mut changed),
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                removed.insert(rel.clone());
            }
            Err(_) => {}
        }
    }
    let mut reports = pending.reports;
    if pending.root_event && fs::symlink_metadata(root).is_err() {
        *gone = true;
        reports.push(Report::Other {
            code: "watch_root_missing".into(),
            message: format!("the workspace folder {} no longer exists", display(root)),
        });
    }
    let empty = changed.is_empty() && removed.is_empty() && reports.is_empty();
    (!empty).then(|| ChangeBatch {
        changed: changed.into_iter().collect(),
        removed: removed.into_iter().collect(),
        reports,
    })
}

/// Delivers the batches of `receive`'s events; with `check_root`, an idle watcher looks at the root every
/// `ROOT_CHECK` (WT-8).
fn run(
    root: &Path,
    receive: &mpsc::Receiver<Message>,
    on_batch: &impl Fn(ChangeBatch),
    stopped: &AtomicBool,
    check_root: bool,
) {
    let (mut pending, mut gone) = (Pending::default(), false);
    loop {
        let idle = (check_root && !gone).then_some(ROOT_CHECK);
        let message = match (pending.deadline(), idle) {
            (Some(deadline), _) => {
                receive.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            }
            (None, Some(every)) => receive.recv_timeout(every),
            (None, None) => receive.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match message {
            Ok(Message::Event(event)) if !gone => pending.note(root, event),
            Ok(Message::Event(_)) => {}
            Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if check_root && !gone && fs::symlink_metadata(root).is_err() {
                    pending.root_event = true;
                }
                let batch = cut(root, std::mem::take(&mut pending), &mut gone);
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(batch) = batch {
                    on_batch(batch);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// The watcher is a process-wide resource of the OS (`FSEvents`) and its timing is measured: one test at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    type Log = Arc<Mutex<Vec<(Instant, ChangeBatch)>>>;

    struct Watched {
        dir: TempDir,
        log: Log,
        _watcher: Watcher,
        _serial: std::sync::MutexGuard<'static, ()>,
    }

    fn pause(ms: u64) {
        thread::sleep(Duration::from_millis(ms));
    }

    /// A watcher on a fresh folder, started after the folder settled and with the start-up replay drained.
    fn watched(label: &str, setup: &[&str]) -> Watched {
        let serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = TempDir::new(label);
        for rel in setup {
            dir.write(rel, b"x");
        }
        pause(1100);
        let log = Log::default();
        let sink = log.clone();
        let watcher = Watcher::start(dir.path(), move |batch| {
            sink.lock().unwrap().push((Instant::now(), batch));
        });
        let watched = Watched {
            dir,
            log,
            _watcher: watcher.unwrap(),
            _serial: serial,
        };
        pause(300);
        watched.log.lock().unwrap().clear();
        watched
    }

    impl Watched {
        fn write(&self, rel: &str, bytes: &[u8]) {
            self.dir.write(rel, bytes);
        }
        fn path(&self, rel: &str) -> PathBuf {
            self.dir.path().join(rel)
        }
        /// Waits `ms` and takes every batch delivered so far.
        fn batches(&self, ms: u64) -> Vec<ChangeBatch> {
            pause(ms);
            self.log
                .lock()
                .unwrap()
                .drain(..)
                .map(|(_, batch)| batch)
                .collect()
        }
        /// The one batch of a quiet period.
        fn batch(&self) -> ChangeBatch {
            let mut all = self.batches(700);
            assert_eq!(all.len(), 1, "{all:?}");
            all.remove(0)
        }
        fn nothing(&self) {
            assert_eq!(self.batches(600), []);
        }
    }

    fn lists(batch: &ChangeBatch) -> (Vec<&str>, Vec<&str>) {
        (
            batch.changed.iter().map(String::as_str).collect(),
            batch.removed.iter().map(String::as_str).collect(),
        )
    }

    #[test]
    fn the_ignore_rule_keeps_a_first_trash_component_and_drops_hidden_and_temp_names() {
        let t = basa_core::legacy_layout::TEMP_MARKER;
        let kept = [
            ".trash/a.md",
            ".trash/D/b.md",
            "Page.md",
            "basa-tmp-0123456789ab",
            &*format!("ok/UPPER{}1", t.to_uppercase()),
            "ok/x.Basa-Tmp-1",
            "a/b/c.md",
        ];
        let dropped = [
            ".trash/.hid/x.md",
            "n/.trash/x.md",
            ".trash.md",
            ".trashy/f.md",
            ".obsidian/app.json",
            ".git/index",
            ".DS_Store",
            ".basa/workspace.json",
            &*format!("Page.md{t}abc"),
            "X.basa-tmp-0123456789ab",
            "n/.basa-tmp-0123456789ab",
            &*format!("dir{t}1/file.md"),
            "dir.basa-tmp-x/file.md",
            ".basa-tmp-0123456789ab.md",
        ];
        assert!(kept.iter().all(|rel| !ignored(rel)), "{kept:?}");
        assert!(dropped.iter().all(|rel| ignored(rel)), "{dropped:?}");
    }

    /// Activity beside the vault (its parent is watched on Windows) neither notes a path nor postpones the cut.
    #[test]
    fn an_event_beside_the_vault_does_not_move_the_cut() {
        use notify::event::CreateKind;
        let dir = TempDir::new("watch-beside");
        let root = dir.path().join("v");
        let event = |path: PathBuf| {
            Ok(notify::Event::new(EventKind::Create(CreateKind::File)).add_path(path))
        };
        let mut pending = Pending::default();
        pending.note(&root, event(root.join("a.md")));
        let cut = pending.deadline();
        pause(30);
        pending.note(&root, event(dir.path().join("other-folder")));
        assert_eq!(pending.deadline(), cut);
        assert_eq!(pending.paths.keys().collect::<Vec<_>>(), ["a.md"]);
        pending.note(&root, event(root.join("b.md")));
        assert!(
            pending.deadline() > cut,
            "an event in the vault does move it"
        );
    }

    #[test]
    fn a_folder_is_listed_when_it_arrives_and_not_when_only_it_changed() {
        use notify::event::{CreateKind, MetadataKind, RenameMode};
        let dir = TempDir::new("watch-list");
        dir.write("Folder/a.md", b"x");
        let changed = |kinds: &[EventKind]| {
            let mut pending = Pending::default();
            for &kind in kinds {
                let event = notify::Event::new(kind).add_path(dir.path().join("Folder"));
                pending.note(dir.path(), Ok(event));
            }
            cut(dir.path(), pending, &mut false).map(|batch| batch.changed)
        };
        let itself = EventKind::Modify(ModifyKind::Any);
        assert_eq!(changed(&[itself]), None);
        assert_eq!(
            changed(&[EventKind::Modify(ModifyKind::Metadata(
                MetadataKind::WriteTime
            ))]),
            None
        );
        let listed = Some(vec!["Folder/a.md".to_owned()]);
        assert_eq!(changed(&[EventKind::Create(CreateKind::Folder)]), listed);
        assert_eq!(
            changed(&[EventKind::Modify(ModifyKind::Name(RenameMode::To))]),
            listed
        );
        assert_eq!(
            changed(&[itself, EventKind::Create(CreateKind::Folder), itself]),
            listed
        );
    }

    #[test]
    fn a_start_on_a_missing_path_or_a_file_fails_and_a_root_may_be_spelled_around() {
        let _serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = TempDir::new("watch-start");
        dir.write("f.md", b"x");
        let missing = Watcher::start(&dir.path().join("nope"), |_| {})
            .err()
            .unwrap();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert_eq!(
            Watcher::start(Path::new(""), |_| {}).err().unwrap().kind(),
            io::ErrorKind::NotFound
        );
        let file = Watcher::start(&dir.path().join("f.md"), |_| {})
            .err()
            .unwrap();
        assert_eq!(file.kind(), io::ErrorKind::NotADirectory);
        assert!(file.to_string().ends_with("f.md is not a folder"), "{file}");
        let log = Log::default();
        let sink = log.clone();
        let spelled = PathBuf::from(format!("{}/", display(dir.path()))).join("sub/..");
        dir.write("sub/x.md", b"x");
        let started = Instant::now();
        let watcher = Watcher::start(&spelled, move |batch| {
            sink.lock().unwrap().push((Instant::now(), batch));
        })
        .unwrap();
        assert!(started.elapsed() < Duration::from_millis(500));
        pause(400);
        log.lock().unwrap().clear();
        dir.write("Via.md", b"v");
        pause(700);
        let seen: Vec<_> = log
            .lock()
            .unwrap()
            .iter()
            .flat_map(|(_, b)| b.changed.clone())
            .collect();
        assert_eq!(seen, ["Via.md"]);
        drop(watcher);
    }

    #[test]
    fn a_write_is_reported_as_changed_whatever_its_content_and_a_delete_as_removed() {
        let w = watched("watch-kinds", &["Existing.md", "Gone.md", "Move.md"]);
        w.write("New.md", b"n");
        assert_eq!(lists(&w.batch()), (vec!["New.md"], vec![]));
        w.write("Existing.md", b"x");
        assert_eq!(
            lists(&w.batch()),
            (vec!["Existing.md"], vec![]),
            "an identical rewrite is a change"
        );
        fs::remove_file(w.path("Gone.md")).unwrap();
        assert_eq!(lists(&w.batch()), (vec![], vec!["Gone.md"]));
        fs::rename(w.path("Move.md"), w.path("Moved.md")).unwrap();
        assert_eq!(lists(&w.batch()), (vec!["Moved.md"], vec!["Move.md"]));
        w.write("attachments/pic.png", b"png");
        w.write("Atomic.md.tmp", b"x");
        let both = w.batch();
        assert_eq!(
            lists(&both),
            (vec!["Atomic.md.tmp", "attachments/pic.png"], vec![])
        );
    }

    #[test]
    fn a_file_created_and_deleted_in_one_window_is_removed_and_an_atomic_write_is_reported_once() {
        let w = watched("watch-blink", &[]);
        w.write("Blink.md", b"b");
        pause(20);
        fs::remove_file(w.path("Blink.md")).unwrap();
        assert_eq!(lists(&w.batch()), (vec![], vec!["Blink.md"]));
        w.write(".basa-tmp-aaaaaaaaaaaa", b"data");
        fs::rename(w.path(".basa-tmp-aaaaaaaaaaaa"), w.path("Atomic.md")).unwrap();
        assert_eq!(lists(&w.batch()), (vec!["Atomic.md"], vec![]));
    }

    #[test]
    fn a_folder_becomes_the_regular_files_below_it_and_an_empty_one_gives_no_batch() {
        let w = watched(
            "watch-folders",
            &["Folder/a.md", "Folder/sub/b.md", "Folder/.git/x"],
        );
        fs::create_dir_all(w.path("emptynew")).unwrap();
        w.nothing();
        fs::create_dir_all(w.path(".trash")).unwrap();
        fs::rename(w.path("Folder"), w.path(".trash/Folder")).unwrap();
        let moved_in = w.batch();
        assert_eq!(moved_in.removed, ["Folder"]);
        assert_eq!(
            moved_in.changed,
            [".trash/Folder/a.md", ".trash/Folder/sub/b.md"]
        );
        fs::rename(w.path(".trash/Folder"), w.path("Restored")).unwrap();
        let restored = w.batch();
        assert_eq!(
            (restored.changed.as_slice(), restored.removed.as_slice()),
            (
                &["Restored/a.md".to_owned(), "Restored/sub/b.md".to_owned()][..],
                &[".trash/Folder".to_owned()][..]
            )
        );
        let stage = TempDir::new("watch-stage");
        let t = basa_core::legacy_layout::TEMP_MARKER;
        for rel in [
            "p.md",
            ".hid.md",
            ".git/c",
            &*format!("q.md{t}1"),
            "Q (conflict a 2026-01-01 000000).md",
            "d/e/f.md",
            ".trash/x.md",
            "n/.trash/y.md",
        ] {
            stage.write(rel, b"x");
        }
        fs::create_dir_all(stage.path().join("emptyd")).unwrap();
        fs::rename(stage.path(), w.path("Staged")).unwrap();
        let staged = w.batch();
        assert_eq!(
            staged.changed,
            [
                "Staged/Q (conflict a 2026-01-01 000000).md",
                "Staged/d/e/f.md",
                "Staged/p.md"
            ]
        );
        std::mem::forget(stage);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_is_ignored_and_a_write_through_it_reports_the_target() {
        let w = watched("watch-links", &["Atomic.md", "attachments/old.png"]);
        std::os::unix::fs::symlink("Atomic.md", w.path("lnk.md")).unwrap();
        std::os::unix::fs::symlink(w.path("attachments"), w.path("lnkdir")).unwrap();
        w.nothing();
        fs::write(w.path("lnk.md"), b"via link").unwrap();
        assert_eq!(lists(&w.batch()), (vec!["Atomic.md"], vec![]));
    }

    #[test]
    fn the_ignored_names_give_no_batch_and_a_trash_page_does() {
        let w = watched("watch-hidden", &[]);
        let t = basa_core::legacy_layout::TEMP_MARKER;
        for rel in [
            ".obsidian/app.json",
            ".hidden.md",
            ".git/index",
            ".DS_Store",
            ".basa/workspace.json",
            ".trash/.hid/x.md",
            "n/.trash/x.md",
            &*format!("Page.md{t}abc"),
            "X.basa-tmp-0123456789ab",
            ".basa-tmp-0123456789ab",
            &*format!("dir{t}1/file.md"),
        ] {
            w.write(rel, b"x");
        }
        w.nothing();
        w.write(".trash/a.md", b"x");
        assert_eq!(lists(&w.batch()), (vec![".trash/a.md"], vec![]));
        let upper = format!("UPPER{}1", t.to_uppercase());
        w.write(&upper, b"x");
        assert_eq!(lists(&w.batch()), (vec![upper.as_str()], vec![]));
    }

    #[test]
    fn the_lists_are_sorted_and_free_of_duplicates() {
        let w = watched("watch-sorted", &[]);
        for rel in [
            "zeta.md", "Beta.md", "alpha.md", "Beta.md", "a/b.md", "zeta.md",
        ] {
            w.write(rel, b"1");
        }
        let batch = w.batch();
        assert_eq!(batch.changed, ["Beta.md", "a/b.md", "alpha.md", "zeta.md"]);
        assert_eq!(batch.reports, []);
    }

    #[test]
    fn a_batch_is_cut_150_ms_after_the_last_event_and_one_second_after_the_first() {
        let w = watched("watch-timing", &[]);
        w.write("G1.md", b"1");
        pause(100);
        w.write("G2.md", b"2");
        let one = w.batches(900);
        assert_eq!(one.len(), 1, "gaps under 150 ms join: {one:?}");
        w.write("H1.md", b"1");
        pause(300);
        w.write("H2.md", b"2");
        let two = w.batches(900);
        assert_eq!(two.len(), 2, "gaps over 150 ms split: {two:?}");
        // A steady burst for 3 s: writes 30 ms apart, so the 1 s rule cuts the batches. A loaded runner can stall a write
        // past the 150 ms gap (CI saw 183 and 189 ms), and then the gap rule cuts there, as it should; so the ceiling is
        // judged on the stretches between two cuts that had no such gap, and at least one stretch must have none.
        let started = Instant::now();
        let mut writes = Vec::new();
        let mut i = 0;
        while started.elapsed() < Duration::from_secs(3) {
            w.write("C.md", format!("{i}").as_bytes());
            writes.push(Instant::now());
            i += 1;
            pause(30);
        }
        let cuts: Vec<Instant> = w.log.lock().unwrap().iter().map(|(t, _)| *t).collect();
        let ms = |t: &Instant| t.duration_since(started).as_millis();
        let shown = || {
            format!(
                "cuts {:?}, writes {:?}",
                cuts.iter().map(ms).collect::<Vec<_>>(),
                writes.iter().map(ms).collect::<Vec<_>>()
            )
        };
        assert!(
            cuts.len() >= 2,
            "a 3 s burst is cut at least twice: {}",
            shown()
        );
        let mut judged = 0;
        let mut from = writes[0];
        let last_write = *writes.last().unwrap();
        // the cut after the burst ends is the gap rule's, so only the cuts made while the writes went on are judged
        for &cut in cuts.iter().filter(|&&cut| cut < last_write) {
            let stalled = writes
                .windows(2)
                .any(|pair| pair[1] > from && pair[0] < cut && pair[1] - pair[0] >= QUIET);
            if !stalled {
                let span = (cut - from).as_millis();
                assert!(
                    (800..1300).contains(&span),
                    "a steady stretch is cut about 1 s after it starts: {span} ms; {}",
                    shown()
                );
                judged += 1;
            }
            from = writes.iter().copied().find(|&t| t > cut).unwrap_or(cut);
        }
        assert!(
            judged >= 1,
            "no stretch of the burst ran without a stall: {}",
            shown()
        );
        pause(600);
    }

    #[test]
    fn a_slow_callback_keeps_the_later_events_and_drop_waits_for_it() {
        let _serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = TempDir::new("watch-slow");
        pause(1100);
        let log = Log::default();
        let sink = log.clone();
        let running = Arc::new(AtomicBool::new(false));
        let flag = running.clone();
        let watcher = Watcher::start(dir.path(), move |batch| {
            flag.store(true, Ordering::SeqCst);
            pause(700);
            sink.lock().unwrap().push((Instant::now(), batch));
            flag.store(false, Ordering::SeqCst);
        })
        .unwrap();
        pause(300);
        dir.write("S1.md", b"1");
        pause(400);
        dir.write("S2.md", b"2");
        pause(100);
        dir.write("S3.md", b"3");
        pause(100);
        let before = Instant::now();
        assert!(
            running.load(Ordering::SeqCst),
            "the first callback is running"
        );
        drop(watcher);
        assert!(
            before.elapsed() >= Duration::from_millis(100),
            "drop waited for the callback"
        );
        assert!(!running.load(Ordering::SeqCst));
        let delivered = log.lock().unwrap().len();
        dir.write("S4.md", b"4");
        pause(600);
        assert_eq!(
            log.lock().unwrap().len(),
            delivered,
            "nothing runs after drop"
        );
        let first = &log.lock().unwrap()[0].1;
        assert_eq!(first.changed, ["S1.md"]);
    }

    #[test]
    fn events_during_a_callback_come_afterwards_as_one_later_batch() {
        let _serial = SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = TempDir::new("watch-slow-order");
        pause(1100);
        let log = Log::default();
        let sink = log.clone();
        let watcher = Watcher::start(dir.path(), move |batch| {
            pause(700);
            sink.lock().unwrap().push((Instant::now(), batch));
        })
        .unwrap();
        pause(300);
        dir.write("S1.md", b"1");
        pause(400);
        dir.write("S2.md", b"2");
        pause(400);
        dir.write("S3.md", b"3");
        pause(2500);
        let all: Vec<Vec<String>> = log
            .lock()
            .unwrap()
            .iter()
            .map(|(_, b)| b.changed.clone())
            .collect();
        assert_eq!(
            all,
            [
                vec!["S1.md".to_owned()],
                vec!["S2.md".to_owned(), "S3.md".to_owned()]
            ]
        );
        drop(watcher);
    }

    #[test]
    fn a_vanished_root_is_reported_once() {
        let w = watched("watch-root", &["a.md"]);
        let moved = w.dir.path().with_file_name(format!(
            "{}-moved",
            w.dir.path().file_name().unwrap().to_str().unwrap()
        ));
        fs::rename(w.dir.path(), &moved).unwrap();
        let batches = w.batches(900);
        let reports: Vec<&Report> = batches.iter().flat_map(|b| &b.reports).collect();
        let text = format!(
            "the workspace folder {} no longer exists",
            display(w.dir.path())
        );
        assert!(
            matches!(reports[..], [Report::Other { code, message }] if code == "watch_root_missing" && *message == text),
            "{batches:?}"
        );
        fs::rename(&moved, w.dir.path()).unwrap();
        fs::remove_dir_all(w.dir.path()).unwrap();
        assert!(w.batches(700).iter().all(|b| b.reports.is_empty()));
    }

    /// No event arrives here at all, as for a Windows root renamed under a parent that cannot be watched: the idle
    /// check alone reports the root missing, once.
    #[test]
    fn without_events_the_root_check_reports_a_renamed_root_once() {
        let dir = TempDir::new("watch-check");
        let root = dir.path().join("v");
        fs::create_dir(&root).unwrap();
        let (send, receive) = mpsc::channel();
        let log = Log::default();
        let sink = log.clone();
        let stopped = AtomicBool::new(false);
        thread::scope(|scope| {
            let (at, flag) = (&root, &stopped);
            let watching = scope.spawn(move || {
                let on_batch = |batch| sink.lock().unwrap().push((Instant::now(), batch));
                run(at, &receive, &on_batch, flag, true);
            });
            pause(1300);
            assert!(
                log.lock().unwrap().is_empty(),
                "a present root is not reported"
            );
            fs::rename(&root, dir.path().join("v-moved")).unwrap();
            pause(2300);
            send.send(Message::Stop).unwrap();
            watching.join().unwrap();
        });
        let batches: Vec<ChangeBatch> = log.lock().unwrap().drain(..).map(|(_, b)| b).collect();
        assert!(
            matches!(&batches[..], [ChangeBatch { reports, .. }] if matches!(&reports[..], [Report::Other { code, .. }] if code == "watch_root_missing")),
            "{batches:?}"
        );
    }
}
