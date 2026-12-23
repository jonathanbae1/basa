//! Walks a vault folder into the `VaultScan` that `core::load` reads.
//! It never writes and never changes a time stamp (ST-4).
//!
//! - SC-1 a missing or non-folder root is `Err(Io)`; a symlinked root is followed.
//! - SC-2 files and folders recursively, as the filesystem spells them, each list sorted by the bytes of the path.
//! - SC-3 a name starting with `.` is skipped silently; only `.trash` directly under the root is listed.
//! - SC-4 `is_temp_file_name`: `.basa-tmp-<12 lowercase hex>`, or any name containing an older version's temp marker
//!   (`legacy_layout::TEMP_MARKER`); skipped.
//! - SC-5 conflict copies (`<stem> (conflict <writer> <date> <time>[ n]).md`) are left out silently.
//! - SC-6 a symlink is never followed or listed: `ScanSkipped "symbolic link not followed"`.
//! - SC-7 a FIFO, socket or device is not opened: `ScanSkipped "not a file or folder"`.
//! - SC-8 `bytes` is `Some` exactly for `.md` files (any case) up to 32 MiB, untouched.
//! - SC-9 an `.md` over 32 MiB is listed, unread, with a report.
//! - SC-10 an unreadable `.md` or folder is left out with a report; the scan goes on.
//! - SC-11 `empty` means the folder holds nothing, hidden entries included.
//! - SC-12 time stamps in milliseconds; the birth time falls back to the modification time.
//! - SC-13 depth first, names ascending; after 200,000 listed entries the walk stops with one report; a folder
//!   deeper than 64 levels is listed but not entered.
//! - SC-14 an older vault's registry (`legacy_layout::REGISTRY_FILE`, in the own folder or the older one) is the one
//!   hidden file read; its failures are reports.
//! - SC-15 a name that is not UTF-8 is skipped with a report. SC-16 a vanished entry is a report, not an error.
//! - SC-17 `scan_cached` lists as `scan` does and may hand back the bytes of an `.md` file it read before instead of
//!   reading it again, only when the file's inode, size and modification and change times are unchanged and
//!   all of them were at least `RACY_MS` older than the moment that earlier scan began (so a later write cannot have
//!   left the same times); where those times are not all available (not Unix) nothing is reused.

use crate::paths::{self, Error};
use crate::read::read_limited;
use basa_core::envelope::MAX_SCAN_BYTES;
use basa_core::legacy_layout;
use basa_core::load::{ScannedFile, ScannedFolder, VaultScan};
use basa_core::report::Report;
use basa_core::vault_paths::{OWN_DIR, TRASH_DIR, extension, is_conflict_copy, join_path};
use std::collections::HashMap;
use std::fs::{self, DirEntry, Metadata};
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The walk lists at most this many files and folders (LIM-5).
pub const MAX_SCAN_ENTRIES: usize = 200_000;
/// A folder deeper than this many levels is listed but not entered (LIM-5).
pub const MAX_SCAN_DEPTH: usize = 64;

/// The name of a temp file `ops::create_temp` makes: this, then 12 lowercase hex digits.
pub(crate) const BASA_TEMP: &str = ".basa-tmp-";
/// What the watcher ignores anywhere in a name; broader than `is_temp_file_name` (WT-4).
pub(crate) const TEMP_MARKERS: [&str; 2] = [BASA_TEMP, legacy_layout::TEMP_MARKER];

/// Whether `name` is one a writer makes for a file it is about to rename into place (SC-4).
pub fn is_temp_file_name(name: &str) -> bool {
    let exact = name.strip_prefix(BASA_TEMP).is_some_and(|hex| {
        hex.len() == 12 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    });
    exact || name.contains(legacy_layout::TEMP_MARKER)
}

fn millis(time: io::Result<SystemTime>) -> Option<i64> {
    let time = time.ok()?;
    Some(match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_millis() as i64,
        Err(before) => -(before.duration().as_millis() as i64),
    })
}

/// The entry's own metadata, read now, without following a link. `DirEntry::metadata` is that on Unix; on Windows it
/// is the copy kept in the folder's listing, which NTFS updates lazily, so a time could lag and a file deleted after
/// the listing would still be described (SC-12, SC-16).
fn own_metadata(entry: &DirEntry) -> io::Result<Metadata> {
    fs::symlink_metadata(entry.path())
}

/// The modification time and the birth time in milliseconds (SC-12).
pub(crate) fn stamps(meta: &Metadata) -> (i64, i64) {
    let modified = millis(meta.modified()).unwrap_or(0);
    (modified, millis(meta.created()).unwrap_or(modified))
}

/// One entry of a folder, named in the spelling the filesystem returns.
struct Child {
    name: String,
    valid_utf8: bool,
    entry: DirEntry,
}

fn children(dir: &Path) -> io::Result<Vec<Child>> {
    let mut children = fs::read_dir(dir)?
        .map(|entry| {
            let entry = entry?;
            let (name, valid_utf8) = match entry.file_name().into_string() {
                Ok(name) => (name, true),
                Err(raw) => (raw.to_string_lossy().into_owned(), false),
            };
            Ok(Child {
                name,
                valid_utf8,
                entry,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    children.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(children)
}

/// A file's identity as the filesystem reports it without reading it: inode and device, size, modification and
/// change times (seconds and nanoseconds each).
type Signature = [i64; 8];

/// A file's `Signature` and the newest of its modification and change times in milliseconds; `None` where the
/// platform does not report them all (a file is then always read).
#[cfg(unix)]
fn signature(meta: &Metadata) -> Option<(Signature, i64)> {
    use std::os::unix::fs::MetadataExt;
    let newest = (meta.mtime() * 1000 + meta.mtime_nsec() / 1_000_000)
        .max(meta.ctime() * 1000 + meta.ctime_nsec() / 1_000_000);
    let signature = [
        meta.dev() as i64,
        meta.ino() as i64,
        meta.size() as i64,
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
        0,
    ];
    Some((signature, newest))
}

#[cfg(not(unix))]
fn signature(_meta: &Metadata) -> Option<(Signature, i64)> {
    None
}

/// A file counts as unchanged only when its times are this much older than the scan that read it: file systems
/// stamp times in steps (up to 2 s on FAT), so a write just after a read could carry the same times.
const RACY_MS: i64 = 2_000;
/// A file above this size is not kept for reuse, and the kept bytes of one `ScanCache` stay under `MAX_KEPT_BYTES`.
const MAX_KEPT_FILE: u64 = 4 << 20;
const MAX_KEPT_BYTES: usize = 128 << 20;

struct Kept {
    signature: Signature,
    bytes: Vec<u8>,
}

/// The `.md` bytes of the last scan that `scan_cached` may hand back for a file that did not change (SC-17).
/// A scan moves the bytes it reuses into its result; `keep` moves the bytes of a finished scan back here.
#[derive(Default)]
pub(crate) struct ScanCache {
    kept: HashMap<String, Kept>,
    /// The signatures of the files the last `scan_cached` took as settled, before `keep` moves their bytes in.
    settled: HashMap<String, Signature>,
}

impl ScanCache {
    /// Takes over the bytes of `scan`'s settled files, which `scan_cached` produced from this cache. The bytes leave
    /// `scan`: read what you need from them first.
    pub(crate) fn keep(&mut self, scan: &mut VaultScan) {
        self.kept.clear();
        let mut total = 0usize;
        for file in &mut scan.files {
            let Some(signature) = self.settled.remove(&file.path) else {
                continue;
            };
            let Some(bytes) = file.bytes.take() else {
                continue;
            };
            if total + bytes.len() > MAX_KEPT_BYTES {
                file.bytes = Some(bytes);
                continue;
            }
            total += bytes.len();
            self.kept
                .insert(file.path.clone(), Kept { signature, bytes });
        }
        self.settled.clear();
    }

    /// Whether the last scan's kept bytes of `rel` are still those of the file at `path`. Always `false` where the
    /// platform gives no `Signature`, and for a file whose times were too new to be trusted: read it then.
    pub(crate) fn vouches_for(&self, rel: &str, path: &Path) -> bool {
        self.kept.get(rel).is_some_and(|kept| {
            fs::symlink_metadata(path)
                .is_ok_and(|meta| signature(&meta).is_some_and(|(now, _)| now == kept.signature))
        })
    }
}

struct Walk {
    scan: VaultScan,
    listed: usize,
    stopped: bool,
    /// Bytes of the last scan to reuse, and the files of this scan that qualify for the next one.
    reuse: HashMap<String, Kept>,
    settled: HashMap<String, Signature>,
    /// When this scan began, in milliseconds since the epoch.
    began_ms: i64,
    /// How much older than `began_ms` a file's times must be for its bytes to be kept (`RACY_MS`).
    racy_ms: i64,
}

impl Walk {
    fn skip(&mut self, path: &str, cause: impl Into<String>) {
        self.scan.reports.push(Report::ScanSkipped {
            path: path.to_owned(),
            cause: cause.into(),
        });
    }

    /// Room for one more entry in `folder`, or the stop of the walk (SC-13).
    fn room(&mut self, folder: &str) -> bool {
        if self.listed < MAX_SCAN_ENTRIES {
            self.listed += 1;
            return true;
        }
        self.stopped = true;
        self.skip(
            folder,
            format!(
                "more than {MAX_SCAN_ENTRIES} entries: the rest of the workspace is not scanned"
            ),
        );
        false
    }

    /// The children of `folder`, which is `level` folders below the root.
    fn walk(&mut self, root: &Path, folder: &str, children: Vec<Child>, level: usize) {
        for child in children {
            if self.stopped {
                return;
            }
            self.visit(root, folder, child, level);
        }
    }

    fn visit(&mut self, root: &Path, folder: &str, child: Child, level: usize) {
        let hidden = child.name.starts_with('.') && !(level == 0 && child.name == TRASH_DIR);
        if hidden || is_temp_file_name(&child.name) {
            return;
        }
        let rel = join_path(&[folder, &child.name]);
        if !child.valid_utf8 {
            return self.skip(&rel, "the name is not valid UTF-8");
        }
        hook::at("listed", &child.entry.path());
        let kind = match child.entry.file_type() {
            Ok(kind) => kind,
            Err(error) => return self.skip(&rel, format!("not readable: {error}")),
        };
        if kind.is_symlink() {
            self.skip(&rel, "symbolic link not followed");
        } else if kind.is_dir() {
            self.folder(root, &rel, &child.entry, level + 1);
        } else if kind.is_file() {
            if !is_conflict_copy(&child.name) {
                self.file(folder, &rel, &child);
            }
        } else {
            self.skip(&rel, "not a file or folder");
        }
    }

    fn folder(&mut self, root: &Path, rel: &str, entry: &DirEntry, level: usize) {
        let inside = match children(&entry.path()) {
            Ok(inside) => inside,
            Err(error) => return self.skip(rel, format!("folder not readable: {error}")),
        };
        let Ok(meta) = own_metadata(entry) else {
            return self.skip(rel, "folder not readable: it changed during the scan");
        };
        let parent = rel.rsplit_once('/').map_or("", |(parent, _)| parent);
        if !self.room(parent) {
            return;
        }
        let (mtime_ms, _) = stamps(&meta);
        self.scan.folders.push(ScannedFolder {
            path: rel.to_owned(),
            mtime_ms,
            empty: inside.is_empty(),
        });
        if level > MAX_SCAN_DEPTH {
            return self.skip(
                rel,
                format!("folder deeper than {MAX_SCAN_DEPTH} levels: contents not scanned"),
            );
        }
        self.walk(root, rel, inside, level);
    }

    fn file(&mut self, folder: &str, rel: &str, child: &Child) {
        let meta = match own_metadata(&child.entry) {
            Ok(meta) => meta,
            Err(error) => return self.skip(rel, format!("page not readable: {error}")),
        };
        let mut bytes = None;
        if extension(&child.name) == "md" {
            let stat = signature(&meta);
            let reused = stat.and_then(|(signature, _)| {
                let kept = self.reuse.remove(rel)?;
                (kept.signature == signature).then_some(kept.bytes)
            });
            if let (Some(read), Some((signature, _))) = (reused, stat) {
                self.settled.insert(rel.to_owned(), signature);
                return self.listed_file(folder, rel, &meta, Some(read));
            }
            hook::at("read", &child.entry.path());
            match read_limited(&child.entry.path(), MAX_SCAN_BYTES as u64) {
                Ok(Some(read)) => {
                    if let Some((signature, newest_ms)) = stat
                        && meta.len() <= MAX_KEPT_FILE
                        && newest_ms + self.racy_ms <= self.began_ms
                    {
                        self.settled.insert(rel.to_owned(), signature);
                    }
                    bytes = Some(read);
                }
                Ok(None) => self.skip(
                    rel,
                    format!("page is over {MAX_SCAN_BYTES} bytes: listed, not read"),
                ),
                Err(error) => return self.skip(rel, format!("page not readable: {error}")),
            }
        }
        self.listed_file(folder, rel, &meta, bytes);
    }

    fn listed_file(&mut self, folder: &str, rel: &str, meta: &Metadata, bytes: Option<Vec<u8>>) {
        if !self.room(folder) {
            self.settled.remove(rel);
            return;
        }
        let (mtime_ms, birthtime_ms) = stamps(meta);
        self.scan.files.push(ScannedFile {
            path: rel.to_owned(),
            size: meta.len(),
            mtime_ms,
            birthtime_ms,
            bytes,
        });
    }

    /// An older vault's registry, the one hidden file the scan reads, whatever its content (SC-14): in the own
    /// folder once the older folder was renamed to it, in the older folder until then.
    fn registry(&mut self, root: &Path) {
        for folder in [OWN_DIR, legacy_layout::FOLDER] {
            let rel = format!("{folder}/{}", legacy_layout::REGISTRY_FILE);
            match read_limited(&root.join(&rel), MAX_SCAN_BYTES as u64) {
                Ok(Some(bytes)) => self.scan.legacy_registry = Some(bytes),
                Ok(None) => self.skip(&rel, format!("over {MAX_SCAN_BYTES} bytes: not read")),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
                {
                    continue;
                }
                Err(error) => self.skip(&rel, format!("not readable: {error}")),
            }
            return;
        }
    }
}

/// The files and folders of the vault at `root`, and what the walk could not take in (SC-1 to SC-16).
pub fn scan(root: &Path) -> paths::Result<VaultScan> {
    scan_reusing(root, HashMap::new(), RACY_MS).map(|(scan, _)| scan)
}

/// `scan`, reading again only the `.md` files that `cache` cannot vouch for (SC-17). `cache` is left holding
/// the signatures of this scan's settled files: call `ScanCache::keep` with the scan once it has been used.
pub(crate) fn scan_cached(root: &Path, cache: &mut ScanCache) -> paths::Result<VaultScan> {
    scan_cached_within(root, cache, RACY_MS)
}

fn scan_cached_within(
    root: &Path,
    cache: &mut ScanCache,
    racy_ms: i64,
) -> paths::Result<VaultScan> {
    let (scan, settled) = scan_reusing(root, std::mem::take(&mut cache.kept), racy_ms)?;
    cache.settled = settled;
    Ok(scan)
}

fn scan_reusing(
    root: &Path,
    reuse: HashMap<String, Kept>,
    racy_ms: i64,
) -> paths::Result<(VaultScan, HashMap<String, Signature>)> {
    let began_ms = millis(Ok(SystemTime::now())).unwrap_or(0);
    let top = children(root).map_err(|e| Error::io(root, e))?;
    let mut walk = Walk {
        scan: VaultScan::default(),
        listed: 0,
        stopped: false,
        reuse,
        settled: HashMap::new(),
        began_ms,
        racy_ms,
    };
    walk.walk(root, "", top, 0);
    walk.registry(root);
    let VaultScan { files, folders, .. } = &mut walk.scan;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    folders.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((walk.scan, walk.settled))
}

/// A test-only point where a test changes the folder between the scan listing an entry and reading it, so that
/// SC-16 is tested without a race. In a normal build `at` does nothing.
#[cfg(not(test))]
mod hook {
    #[inline(always)]
    pub(super) fn at(_stage: &'static str, _path: &std::path::Path) {}
}

#[cfg(test)]
mod hook {
    use std::cell::RefCell;
    use std::path::Path;

    type Action = Box<dyn Fn(&'static str, &Path)>;

    thread_local! {
        static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
    }

    pub(super) fn at(stage: &'static str, path: &Path) {
        ACTION.with(|action| {
            if let Some(action) = action.borrow().as_ref() {
                action(stage, path);
            }
        });
    }

    /// Runs `f` with `action` called at each point of the walk: `listed` (an entry was listed, nothing read yet)
    /// and `read` (a page is about to be read).
    pub(super) fn with<T>(
        action: impl Fn(&'static str, &Path) + 'static,
        f: impl FnOnce() -> T,
    ) -> T {
        ACTION.with(|slot| *slot.borrow_mut() = Some(Box::new(action)));
        let out = f();
        ACTION.with(|slot| *slot.borrow_mut() = None);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use std::fs::File;

    fn names(scan: &VaultScan) -> Vec<&str> {
        scan.files.iter().map(|f| f.path.as_str()).collect()
    }
    fn folders(scan: &VaultScan) -> Vec<&str> {
        scan.folders.iter().map(|f| f.path.as_str()).collect()
    }
    fn skipped(scan: &VaultScan) -> Vec<(&str, &str)> {
        scan.reports
            .iter()
            .map(|report| match report {
                Report::ScanSkipped { path, cause } => (path.as_str(), cause.as_str()),
                other => panic!("{other:?}"),
            })
            .collect()
    }
    fn sparse(dir: &TempDir, rel: &str, size: u64) {
        let path = dir.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::create(path).unwrap().set_len(size).unwrap();
    }

    /// Scans with `cache` and keeps the result, as the vault does; returns the scan (its bytes moved into `cache`
    /// are gone, so the bytes are read first) and how many `.md` files were read from disk.
    #[cfg(unix)]
    fn cached_scan(
        dir: &TempDir,
        cache: &mut ScanCache,
        racy_ms: i64,
    ) -> (Vec<(String, Vec<u8>)>, usize) {
        use std::cell::Cell;
        use std::rc::Rc;
        let reads = Rc::new(Cell::new(0usize));
        let counted = Rc::clone(&reads);
        let mut scan = hook::with(
            move |stage, _| {
                if stage == "read" {
                    counted.set(counted.get() + 1);
                }
            },
            || scan_cached_within(dir.path(), cache, racy_ms).unwrap(),
        );
        let seen = scan
            .files
            .iter()
            .map(|f| (f.path.clone(), f.bytes.clone().unwrap()))
            .collect();
        cache.keep(&mut scan);
        (seen, reads.get())
    }

    /// Times are stamped in steps; a pause makes the next write carry a later stamp than the last read.
    #[cfg(unix)]
    fn pause() {
        std::thread::sleep(std::time::Duration::from_millis(30));
    }

    #[cfg(unix)]
    #[test]
    fn an_unchanged_file_is_not_read_again_and_a_changed_one_is() {
        let dir = TempDir::new("scan-cache-hit");
        fs::write(dir.path().join("a.md"), "alpha").unwrap();
        fs::write(dir.path().join("b.md"), "bravo").unwrap();
        pause();
        let mut cache = ScanCache::default();
        let (first, reads) = cached_scan(&dir, &mut cache, 0);
        assert_eq!(reads, 2);
        let (second, reads) = cached_scan(&dir, &mut cache, 0);
        assert_eq!((reads, &second), (0, &first));
        // `b.md` changes without changing its size; `a.md` is replaced by a file of equal bytes.
        pause();
        fs::write(dir.path().join("b.md"), "BRAVO").unwrap();
        fs::remove_file(dir.path().join("a.md")).unwrap();
        fs::write(dir.path().join("a.md"), "alpha").unwrap();
        pause();
        let (third, reads) = cached_scan(&dir, &mut cache, 0);
        assert_eq!(reads, 2);
        assert_eq!(third[1], ("b.md".to_owned(), b"BRAVO".to_vec()));
    }

    #[cfg(unix)]
    #[test]
    fn a_rewrite_that_restores_the_modification_time_is_still_read() {
        let dir = TempDir::new("scan-cache-restored-mtime");
        let path = dir.path().join("a.md");
        fs::write(&path, "alpha").unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        pause();
        let mut cache = ScanCache::default();
        assert_eq!(cached_scan(&dir, &mut cache, 0).1, 1);
        pause();
        fs::write(&path, "OMEGA").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before)
            .unwrap();
        let (seen, reads) = cached_scan(&dir, &mut cache, 0);
        assert_eq!(reads, 1);
        assert_eq!(seen[0].1, b"OMEGA");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_written_within_the_racy_window_is_never_kept() {
        let dir = TempDir::new("scan-cache-racy");
        fs::write(dir.path().join("a.md"), "alpha").unwrap();
        let mut cache = ScanCache::default();
        for _ in 0..2 {
            assert_eq!(cached_scan(&dir, &mut cache, RACY_MS).1, 1);
        }
    }

    #[test]
    fn a_plain_scan_never_reuses_bytes() {
        let dir = TempDir::new("scan-cache-plain");
        fs::write(dir.path().join("a.md"), "alpha").unwrap();
        let reads = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let counted = std::rc::Rc::clone(&reads);
        hook::with(
            move |stage, _| counted.set(counted.get() + usize::from(stage == "read")),
            || {
                scan(dir.path()).unwrap();
                scan(dir.path()).unwrap();
            },
        );
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn the_temp_name_table() {
        let old = legacy_layout::TEMP_MARKER;
        let table = [
            (".basa-tmp-0123456789ab".to_owned(), true),
            (".basa-tmp-0123456789a".to_owned(), false),
            (".basa-tmp-0123456789abc".to_owned(), false),
            (".basa-tmp-0123456789AB".to_owned(), false),
            (".basa-tmp-0123456789ag".to_owned(), false),
            (".basa-tmp-xyz".to_owned(), false),
            (".basa-tmp-".to_owned(), false),
            ("x.basa-tmp-0123456789ab".to_owned(), false),
            ("X.md.basa-tmp-0123456789ab".to_owned(), false),
            (".basa-tmp-0123456789ab.md".to_owned(), false),
            (".basa-tmp-0123456789ab ".to_owned(), false),
            (old.to_owned(), true),
            (format!("{old}abc"), true),
            (format!("Keep.md{old}0123456789ab"), true),
            (format!("a{old}zz"), true),
            (format!("{}x", old.to_uppercase()), false),
            (format!("{}x", &old[1..]), false),
            (".basa-sync-abc".to_owned(), false),
            ("page.md".to_owned(), false),
            (String::new(), false),
        ];
        for (name, expected) in table {
            assert_eq!(is_temp_file_name(&name), expected, "{name:?}");
        }
        assert!(is_temp_file_name(&format!(
            "{BASA_TEMP}{}",
            crate::ops::random_hex12()
        )));
    }

    #[test]
    fn the_roots_are_a_folder_a_symlink_to_one_or_an_error() {
        let dir = TempDir::new("scan-roots");
        dir.write("real/a.md", b"a");
        dir.write("file", b"x");
        let missing = scan(&dir.path().join("nothing-here")).unwrap_err();
        assert!(
            matches!(&missing, Error::Io { source, .. } if source.kind() == io::ErrorKind::NotFound)
        );
        match scan(&dir.path().join("file")) {
            Err(Error::Io { path, source }) => {
                assert_eq!(
                    (path, source.kind()),
                    (dir.path().join("file"), io::ErrorKind::NotADirectory)
                );
            }
            other => panic!("{other:?}"),
        }
        fs::create_dir(dir.path().join("blank")).unwrap();
        let blank = scan(&dir.path().join("blank")).unwrap();
        assert_eq!(blank, VaultScan::default());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("link")).unwrap();
            assert_eq!(names(&scan(&dir.path().join("link")).unwrap()), ["a.md"]);
        }
    }

    #[test]
    fn lists_are_sorted_by_path_bytes_and_names_are_not_normalized() {
        let dir = TempDir::new("scan-order");
        let nfd = "e\u{301}-nfd.md";
        let all = [
            "Zeta.md",
            "a b c.md",
            "a b.md",
            "a-b.md",
            "a.md",
            "a.txt",
            "a/b.md",
            "é-nfc.md",
            nfd,
            "한글.md",
        ];
        for name in all.iter().rev() {
            dir.write(name, b"x");
        }
        let first = scan(dir.path()).unwrap();
        let mut expected: Vec<&str> = all.to_vec();
        expected.sort_unstable();
        assert_eq!(names(&first), expected);
        assert!(names(&first).contains(&nfd) && names(&first).contains(&"é-nfc.md"));
        assert_eq!(first, scan(dir.path()).unwrap());
        assert_eq!(&names(&first)[..2], ["Zeta.md", "a b c.md"]);
        assert!(
            ["a b.md", "a-b.md", "a.md", "a.txt", "a/b.md"]
                .windows(2)
                .all(|w| w[0] < w[1])
        );
    }

    #[test]
    fn hidden_entries_are_skipped_silently_except_a_trash_folder_at_the_root() {
        let dir = TempDir::new("scan-hidden");
        for name in [
            ".trash/A.md",
            ".trash/.hid.md",
            ".trash/.sub/x.md",
            ".trash/D/.hid/y.md",
            ".trash/D/z.md",
            "n/.trash/inner.md",
            "n/page.md",
            ".trash.md",
            ".trashy/f.md",
            ".obsidian/app.json",
            ".git/HEAD",
            ".DS_Store",
            ".hidden.md",
            "attachments/.keep",
            "attachments/pic.png",
            "sub/.basa/workspace.json",
            ".basa-tmp-0123456789ab",
            "sub/.basa-tmp-abcdef012345",
        ] {
            dir.write(name, b"x");
        }
        let found = scan(dir.path()).unwrap();
        assert_eq!(
            names(&found),
            [
                ".trash/A.md",
                ".trash/D/z.md",
                "attachments/pic.png",
                "n/page.md"
            ]
        );
        assert_eq!(
            folders(&found),
            [".trash", ".trash/D", "attachments", "n", "sub"]
        );
        assert_eq!(found.reports, []);
        let plain = TempDir::new("scan-trash-file");
        plain.write(".trash", b"i am a file");
        assert_eq!(names(&scan(plain.path()).unwrap()), [".trash"]);
    }

    #[test]
    fn a_temp_named_entry_is_not_listed_but_a_suffixed_basa_temp_is() {
        let dir = TempDir::new("scan-temp");
        let old = legacy_layout::TEMP_MARKER;
        for name in [
            format!("Keep.md{old}0123456789ab"),
            "X.md.basa-tmp-0123456789ab".to_owned(),
            "ok.md".to_owned(),
            format!("d{old}1/f.md"),
        ] {
            dir.write(&name, b"x");
        }
        assert_eq!(
            names(&scan(dir.path()).unwrap()),
            ["X.md.basa-tmp-0123456789ab", "ok.md"]
        );
    }

    #[test]
    fn conflict_copies_are_left_out_and_lookalikes_are_listed() {
        let dir = TempDir::new("scan-copies");
        for name in [
            "Page (conflict agent 2026-01-02 030405).md",
            "Page (conflict agent 2026-01-02 030405 2).md",
            "sub/X (conflict a 2026-01-02 030405).md",
            ".trash/A (conflict w 2026-01-01 000000).md",
            "Y (conflict a 2026-01-02 030405).png",
            "Z (conflict bad name 2026-01-02 030405).md",
            "Page.md",
        ] {
            dir.write(name, b"x");
        }
        let found = scan(dir.path()).unwrap();
        assert_eq!(
            names(&found),
            [
                "Page.md",
                "Y (conflict a 2026-01-02 030405).png",
                "Z (conflict bad name 2026-01-02 030405).md"
            ]
        );
        assert_eq!(found.reports, []);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_special_files_are_reported_and_never_listed() {
        use std::os::unix::fs::symlink;
        let dir = TempDir::new("scan-links");
        dir.write("v/real.md", b"# real\n");
        dir.write("v/realdir/inner.md", b"# inner\n");
        dir.write("out/secret.md", b"# secret\n");
        let (root, out) = (dir.path().join("v"), dir.path().join("out"));
        symlink("real.md", root.join("link-in.md")).unwrap();
        symlink(out.join("secret.md"), root.join("link-out.md")).unwrap();
        symlink("ghost.md", root.join("dangling.md")).unwrap();
        symlink("realdir", root.join("dirlink-in")).unwrap();
        symlink(&out, root.join("dirlink-out")).unwrap();
        symlink(".", root.join("loop")).unwrap();
        symlink("real.md", root.join(".hidden-link")).unwrap();
        let fifo = std::process::Command::new("mkfifo")
            .arg(root.join("Pipe.md"))
            .status()
            .unwrap();
        assert!(fifo.success());
        let found = scan(&root).unwrap();
        assert_eq!(names(&found), ["real.md", "realdir/inner.md"]);
        assert_eq!(folders(&found), ["realdir"]);
        let links = [
            "dangling.md",
            "dirlink-in",
            "dirlink-out",
            "link-in.md",
            "link-out.md",
            "loop",
        ];
        let mut expected: Vec<(&str, &str)> = vec![("Pipe.md", "not a file or folder")];
        expected.extend(
            links
                .iter()
                .map(|link| (*link, "symbolic link not followed")),
        );
        assert_eq!(skipped(&found), expected);
        // `.trash` is listed unless it is a link
        symlink("realdir", root.join(".trash")).unwrap();
        let trash = scan(&root).unwrap();
        assert!(skipped(&trash).contains(&(".trash", "symbolic link not followed")));
        assert!(!folders(&trash).contains(&".trash"));
    }

    #[test]
    fn only_markdown_files_up_to_32_mib_are_read_and_the_bytes_are_untouched() {
        let dir = TempDir::new("scan-bytes");
        let raw: &[u8] = b"\xef\xbb\xbf---\r\nid: x\r\n---\rlone cr \xff no final newline";
        for name in [
            "a.md",
            "UPPER.MD",
            "mixed.Md",
            "note.markdown",
            "board.canvas",
            "a.txt",
            "img.png",
            "noext",
            "dot.",
            "a.md.bak",
            "a.md ",
        ] {
            dir.write(name, raw);
        }
        dir.write("Foo.md/inside.md", b"i");
        dir.write("empty.md", b"");
        let found = scan(dir.path()).unwrap();
        for file in &found.files {
            let page = matches!(
                file.path.as_str(),
                "a.md" | "UPPER.MD" | "mixed.Md" | "empty.md" | "Foo.md/inside.md"
            );
            assert_eq!(file.bytes.is_some(), page, "{}", file.path);
            assert_eq!(
                file.size,
                fs::metadata(dir.path().join(&file.path)).unwrap().len()
            );
            if page && file.size > 1 && file.path != "Foo.md/inside.md" {
                assert_eq!(file.bytes.as_deref(), Some(raw), "{}", file.path);
            }
        }
        assert_eq!(folders(&found), ["Foo.md"]);
    }

    #[test]
    fn a_page_over_32_mib_is_listed_unread_and_a_big_attachment_is_not_reported() {
        let dir = TempDir::new("scan-limits");
        let cap = MAX_SCAN_BYTES as u64;
        for (name, size) in [
            ("exact4m.md", 4_000_000),
            ("over4m.md", 4_000_001),
            ("exact32m.md", cap),
            ("over32m.md", cap + 1),
            ("pic.png", 40_000_000),
        ] {
            sparse(&dir, name, size);
        }
        let found = scan(dir.path()).unwrap();
        let read: Vec<(&str, bool)> = found
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.bytes.is_some()))
            .collect();
        assert_eq!(
            read,
            [
                ("exact32m.md", true),
                ("exact4m.md", true),
                ("over32m.md", false),
                ("over4m.md", true),
                ("pic.png", false)
            ]
        );
        let cause = format!("page is over {cap} bytes: listed, not read");
        assert_eq!(skipped(&found), [("over32m.md", cause.as_str())]);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_page_or_folder_is_left_out_with_a_report() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("scan-perm");
        for name in [
            "ok.md",
            "locked.md",
            "lockeddir/x.md",
            "attachments/locked.png",
        ] {
            dir.write(name, b"no");
        }
        let lock = |rel: &str, mode| {
            fs::set_permissions(dir.path().join(rel), fs::Permissions::from_mode(mode)).unwrap();
        };
        for rel in ["locked.md", "lockeddir", "attachments/locked.png"] {
            lock(rel, 0);
        }
        let found = scan(dir.path());
        for (rel, mode) in [
            ("locked.md", 0o644),
            ("lockeddir", 0o755),
            ("attachments/locked.png", 0o644),
        ] {
            lock(rel, mode);
        }
        if fs::read(dir.path().join("locked.md")).is_ok()
            && found.as_ref().is_ok_and(|f| f.reports.is_empty())
        {
            return; // this process ignores modes (root)
        }
        let found = found.unwrap();
        assert_eq!(names(&found), ["attachments/locked.png", "ok.md"]);
        assert_eq!(folders(&found), ["attachments"]);
        let reports = skipped(&found);
        assert_eq!(reports.len(), 2);
        assert!(
            reports[0].0 == "locked.md" && reports[0].1.starts_with("page not readable: "),
            "{reports:?}"
        );
        assert!(
            reports[1].0 == "lockeddir" && reports[1].1.starts_with("folder not readable: "),
            "{reports:?}"
        );
    }

    #[test]
    fn a_folder_is_empty_when_it_holds_nothing_at_all() {
        let dir = TempDir::new("scan-empty");
        fs::create_dir_all(dir.path().join("emptydir")).unwrap();
        fs::create_dir_all(dir.path().join("nested/empty/deeper")).unwrap();
        dir.write("onlyhidden/.x", b"");
        dir.write("full/a.md", b"a");
        let found = scan(dir.path()).unwrap();
        let flags: Vec<(&str, bool)> = found
            .folders
            .iter()
            .map(|f| (f.path.as_str(), f.empty))
            .collect();
        assert_eq!(
            flags,
            [
                ("emptydir", true),
                ("full", false),
                ("nested", false),
                ("nested/empty", false),
                ("nested/empty/deeper", true),
                ("onlyhidden", false)
            ]
        );
    }

    #[test]
    fn time_stamps_are_milliseconds_since_the_epoch() {
        let dir = TempDir::new("scan-mtime");
        dir.write("m.md", b"x");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(dir.path().join("m.md"))
            .unwrap();
        file.set_modified(UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_000_123))
            .unwrap();
        drop(file);
        let found = scan(dir.path()).unwrap();
        assert_eq!(found.files[0].mtime_ms, 1_700_000_000_123);
        assert!(found.files[0].birthtime_ms > 0);
    }

    #[test]
    fn a_folder_deeper_than_64_levels_is_listed_but_not_entered() {
        let dir = TempDir::new("scan-depth");
        let mut path = String::new();
        for level in 1..=70 {
            path.push_str(&format!("d{level}/"));
            if (62..=66).contains(&level) {
                dir.write(&format!("{path}f{level}.md"), b"x");
            }
        }
        let found = scan(dir.path()).unwrap();
        let leaves: Vec<&str> = found
            .files
            .iter()
            .map(|f| f.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(leaves, ["f64.md", "f63.md", "f62.md"]);
        assert_eq!(found.folders.len(), 65);
        let deepest = &found.folders.last().unwrap().path;
        assert_eq!(deepest.split('/').count(), 65);
        assert_eq!(
            skipped(&found),
            [(
                deepest.as_str(),
                "folder deeper than 64 levels: contents not scanned"
            )]
        );
    }

    #[test]
    #[ignore = "creates 200,100 files (about 5 s); part of the gate"]
    fn the_walk_stops_after_200000_entries_in_walk_order() {
        let dir = TempDir::new("scan-entries");
        for folder in 0..100 {
            let base = dir.path().join(format!("d{folder:03}"));
            fs::create_dir(&base).unwrap();
            for file in 0..=2000 {
                File::create(base.join(format!("f{file:04}.md"))).unwrap();
            }
        }
        let found = scan(dir.path()).unwrap();
        assert_eq!((found.files.len(), found.folders.len()), (199_900, 100));
        assert_eq!(
            found.files.last().map(|f| f.path.as_str()),
            Some("d099/f1800.md")
        );
        let cause = "more than 200000 entries: the rest of the workspace is not scanned";
        assert_eq!(skipped(&found), [("d099", cause)]);
    }

    #[test]
    fn the_legacy_registry_is_read_whatever_it_holds_and_its_failures_are_reports() {
        let old = format!("{}/workspace.json", legacy_layout::FOLDER);
        let registry = |setup: &dyn Fn(&TempDir)| {
            let dir = TempDir::new("scan-registry");
            setup(&dir);
            scan(dir.path()).unwrap()
        };
        let raw = registry(&|d| d.write(&old, b"not json \xff"));
        assert_eq!(
            (raw.legacy_registry.as_deref(), raw.reports.len()),
            (Some(&b"not json \xff"[..]), 0)
        );
        let other =
            registry(&|d| d.write(&format!("{}/recent.json", legacy_layout::FOLDER), b"{}"));
        assert_eq!(
            (other.legacy_registry, other.files, other.reports.len()),
            (None, vec![], 0)
        );
        let directory = registry(&|d| fs::create_dir_all(d.path().join(&old)).unwrap());
        assert_eq!(directory.legacy_registry, None);
        match &directory.reports[..] {
            [Report::ScanSkipped { path, cause }] => {
                assert_eq!(*path, old);
                assert!(cause.starts_with("not readable: "), "{cause}");
            }
            other => panic!("{other:?}"),
        }
        let huge = registry(&|d| sparse(d, &old, 33 * 1024 * 1024));
        assert_eq!(huge.legacy_registry, None);
        assert_eq!(
            skipped(&huge),
            [(old.as_str(), "over 33554432 bytes: not read")]
        );
    }

    #[test]
    fn the_registry_in_the_own_folder_wins_over_the_one_in_the_older_folder() {
        let dir = TempDir::new("scan-registry-both");
        dir.write(&format!("{}/workspace.json", legacy_layout::FOLDER), b"old");
        assert_eq!(
            scan(dir.path()).unwrap().legacy_registry.as_deref(),
            Some(&b"old"[..])
        );
        dir.write(".basa/workspace.json", b"renamed");
        assert_eq!(
            scan(dir.path()).unwrap().legacy_registry.as_deref(),
            Some(&b"renamed"[..])
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_registry_is_found_through_links_and_an_unreadable_one_is_reported() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let folder = legacy_layout::FOLDER;
        let dir = TempDir::new("scan-registry-links");
        dir.write("a/real/workspace.json", b"{\"via\":\"link\"}");
        symlink("real", dir.path().join("a").join(folder)).unwrap();
        dir.write("b/real.json", b"{\"via\":\"link\"}");
        fs::create_dir_all(dir.path().join("b").join(folder)).unwrap();
        symlink(
            "../real.json",
            dir.path().join(format!("b/{folder}/workspace.json")),
        )
        .unwrap();
        for vault in ["a", "b"] {
            let found = scan(&dir.path().join(vault)).unwrap();
            assert_eq!(
                found.legacy_registry.as_deref(),
                Some(&b"{\"via\":\"link\"}"[..]),
                "{vault}"
            );
        }
        dir.write(&format!("c/{folder}/workspace.json"), b"{}");
        let locked = dir.path().join(format!("c/{folder}/workspace.json"));
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let found = scan(&dir.path().join("c")).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
        if found.legacy_registry.is_none() {
            assert!(
                matches!(&found.reports[..], [Report::ScanSkipped { cause, .. }] if cause.starts_with("not readable: "))
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_is_not_utf8_is_skipped_with_a_report() {
        use std::os::unix::ffi::OsStrExt;
        let dir = TempDir::new("scan-utf8");
        fs::write(
            dir.path().join(std::ffi::OsStr::from_bytes(b"bad\xff.md")),
            b"x",
        )
        .unwrap();
        dir.write("ok.md", b"x");
        let found = scan(dir.path()).unwrap();
        assert_eq!(names(&found), ["ok.md"]);
        assert_eq!(skipped(&found).len(), 1);
    }

    #[test]
    fn the_fixture_vaults_scan_to_the_files_the_loader_expects() {
        let vaults = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/fixtures/vaults");
        let expected: [(&str, &[&str], &[&str], bool); 4] = [
            (
                "obsidian-small",
                &[
                    "Board.canvas",
                    "Ideas/Loose idea.md",
                    "Notes.md",
                    "Notes/Meeting.md",
                    "Projects.md",
                    "Projects/Garden.md",
                    "Projects/Orchard.md",
                    "Welcome.md",
                    "attachments/pic.png",
                ],
                &["Ideas", "Notes", "Projects", "attachments"],
                false,
            ),
            (
                "older-layout",
                &[
                    "Alpha.md",
                    "Middle.md",
                    "Middle/First.md",
                    "Middle/Second.md",
                    "Zebra.md",
                ],
                &["Middle"],
                true,
            ),
            (
                "encoding-bom",
                &["With frontmatter.md", "Without frontmatter.md"],
                &[],
                false,
            ),
            (
                "duplicate-id",
                &["Copy.md", "Normal.md", "Original.md"],
                &[],
                false,
            ),
        ];
        for (name, files, dirs, registry) in expected {
            let root = vaults.join(name).join("input");
            let found = scan(&root).unwrap();
            assert_eq!(names(&found), files, "{name}");
            assert_eq!(folders(&found), dirs, "{name}");
            assert_eq!(found.legacy_registry.is_some(), registry, "{name}");
            assert!(found.reports.is_empty(), "{name}");
            for file in found.files.iter().filter(|f| f.bytes.is_some()) {
                assert_eq!(
                    file.bytes.as_deref(),
                    Some(fs::read(root.join(&file.path)).unwrap().as_slice())
                );
            }
        }
    }

    #[test]
    fn an_entry_that_vanishes_during_the_walk_is_reported_and_the_scan_goes_on() {
        let dir = TempDir::new("scan-vanish");
        for rel in [
            "keep.md",
            "gone-listed.md",
            "gone-read.md",
            "gone-attachment.png",
            "gone-folder/inner.md",
            "kept-folder/inner.md",
        ] {
            dir.write(rel, b"x");
        }
        let root = dir.path().to_path_buf();
        // each entry is deleted at the stage the name says, after it was listed and before it is read
        let found = hook::with(
            |stage, path| {
                let name = path.file_name().unwrap().to_string_lossy();
                match (stage, &*name) {
                    ("listed", "gone-listed.md" | "gone-attachment.png")
                    | ("read", "gone-read.md") => fs::remove_file(path).unwrap(),
                    ("listed", "gone-folder") => fs::remove_dir_all(path).unwrap(),
                    _ => {}
                }
            },
            || scan(&root),
        )
        .expect("a vanished entry is never an Err for the whole scan");
        assert_eq!(names(&found), ["keep.md", "kept-folder/inner.md"]);
        assert_eq!(folders(&found), ["kept-folder"]);
        let reports = skipped(&found);
        let paths: Vec<&str> = reports.iter().map(|(path, _)| *path).collect();
        assert_eq!(
            paths,
            [
                "gone-attachment.png",
                "gone-folder",
                "gone-listed.md",
                "gone-read.md"
            ]
        );
        for (path, cause) in reports {
            let prefix = if path == "gone-folder" {
                "folder not readable: "
            } else {
                "page not readable: "
            };
            assert!(cause.starts_with(prefix), "{path}: {cause}");
        }
        // the next scan, with nothing changing, is clean
        assert_eq!(
            names(&scan(&root).unwrap()),
            ["keep.md", "kept-folder/inner.md"]
        );
    }
}
