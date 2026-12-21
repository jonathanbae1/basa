//! The sync walk: every file a sync compares, with its revision, and the
//! directories it could not read completely.
//!
//! It is its own walk, not the page scan (`scan.rs`): the page scan leaves out conflict copies and
//! reports a whole unknown subtree at its limits, while sync needs every file, conflict copies and
//! `.trash/` included, and needs to know exactly where the listing is incomplete, so that the
//! planner never reads "not listed" as "deleted" inside such a directory.
//!
//! Not listed: hidden paths other than `.trash/` (which covers `.basa-sync-*`, the own folder and an older vault's),
//! and temp files (`is_temp_file_name`). A folder is never an entry; only files are.

use crate::scan::{MAX_SCAN_DEPTH, MAX_SCAN_ENTRIES, is_temp_file_name};
use basa_core::envelope::MAX_SCAN_BYTES;
use basa_core::frontmatter::split_frontmatter;
use basa_core::page_file::is_valid_id;
use basa_core::vault_paths::{is_hidden_path, is_page_file, join_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The root directory as it appears in `SyncWalk::incomplete`.
pub const ROOT_DIR: &str = ".";

/// One file of the walk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalkEntry {
    /// Vault-relative, `/`-separated, in the spelling on disk.
    pub path: String,
    /// SHA-256 of the bytes, 64 lowercase hex characters.
    pub rev: String,
    pub size: u64,
    /// The page id of frontmatter: only for a Markdown page that is not a conflict copy and
    /// whose id is valid and unique among the entries of this walk. `None` otherwise.
    pub id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncWalk {
    /// Every listed file, sorted by path.
    pub entries: Vec<WalkEntry>,
    /// Each directory whose listing is not complete, vault-relative (`ROOT_DIR` for the root),
    /// sorted: a directory that could not be read, one with an entry that could not be listed (a
    /// symbolic link, a name that is not UTF-8, a file that could not be read), one below
    /// `MAX_SCAN_DEPTH`, and, when `MAX_SCAN_ENTRIES` was reached, the directory that was being read
    /// and every one not yet read.
    pub incomplete: Vec<String>,
}

// ---------------------------------------------------------------------------------------------
// The hash cache
// ---------------------------------------------------------------------------------------------

/// What identifies a file's bytes without reading them: a write cannot keep `ctime`, so a same-size
/// edit with a restored `mtime` still differs. A file system clock advances in steps (15.6 ms on
/// Windows, a few ms on Linux), so a write within the step of the one stamped keeps every stamp; an
/// entry is therefore trusted only when `ctime` was a whole `CLOCK_STEP` older than `stamped_ns`, the
/// time the stamp was taken, and is hashed again otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CacheEntry {
    size: u64,
    mtime_ns: i64,
    ctime_ns: i64,
    inode: u64,
    stamped_ns: i64,
    rev: String,
    /// The id of frontmatter as `page_id_of_bytes` read it; `None` for a file that is not a scanned page.
    id: Option<String>,
}

/// Longer than the step of any file system clock the apps run on.
const CLOCK_STEP: Duration = Duration::from_millis(100);

#[derive(Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    entries: BTreeMap<String, CacheEntry>,
}

const CACHE_VERSION: u32 = 3;

/// The revisions (and page ids) of files, keyed by path, valid while `(size, mtime, ctime, inode)` do
/// not change. It is a cache: losing it costs time only, so a missing or unreadable file is an empty
/// cache. Kept in `<state>/sync/hashes.json`.
#[derive(Debug, Default)]
pub struct HashCache {
    entries: HashMap<String, CacheEntry>,
    dirty: bool,
}

impl HashCache {
    fn file(state_dir: &Path) -> PathBuf {
        state_dir.join("sync").join("hashes.json")
    }

    /// Read `<state_dir>/sync/hashes.json`; anything wrong with it gives an empty cache.
    pub fn load(state_dir: &Path) -> HashCache {
        let entries = fs::read(Self::file(state_dir))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CacheFile>(&bytes).ok())
            .filter(|file| file.version == CACHE_VERSION)
            .map(|file| file.entries.into_iter().collect())
            .unwrap_or_default();
        HashCache {
            entries,
            dirty: false,
        }
    }

    /// Write `<state_dir>/sync/hashes.json` (temp file, rename) when the walk changed anything.
    pub fn save(&mut self, state_dir: &Path) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let file = CacheFile {
            version: CACHE_VERSION,
            entries: self
                .entries
                .iter()
                .map(|(path, entry)| (path.clone(), entry.clone()))
                .collect(),
        };
        let target = Self::file(state_dir);
        let dir = target.parent().expect("a file below the state directory");
        fs::create_dir_all(dir)?;
        let temp = dir.join(format!("hashes.json.tmp-{}", std::process::id()));
        let written = File::create(&temp)
            .and_then(|mut f| f.write_all(&serde_json::to_vec(&file).map_err(io::Error::other)?))
            .and_then(|()| fs::rename(&temp, &target));
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written?;
        self.dirty = false;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Drop the entries of files this walk did not see.
    fn retain_seen(&mut self, seen: &HashSet<String>) {
        let before = self.entries.len();
        self.entries.retain(|path, _| seen.contains(path));
        self.dirty |= self.entries.len() != before;
    }
}

/// `(mtime_ns, ctime_ns, inode)` of a file. `None` when the platform cannot say, and then nothing is safe to key on:
/// the file is hashed every time.
#[cfg(unix)]
fn stamp(_path: &Path, meta: &fs::Metadata) -> Option<(i64, i64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let ns = |secs: i64, nsec: i64| secs.saturating_mul(1_000_000_000).saturating_add(nsec);
    Some((
        ns(meta.mtime(), meta.mtime_nsec()),
        ns(meta.ctime(), meta.ctime_nsec()),
        meta.ino(),
    ))
}

/// On Windows the change time (`ChangeTime`, which moves on every write and on a set modification time, as `ctime`
/// does) and the file id come from the open file; `std` gives neither on a stable toolchain.
#[cfg(windows)]
fn stamp(path: &Path, meta: &fs::Metadata) -> Option<(i64, i64, u64)> {
    use std::ffi::c_void;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;

    /// `FILE_BASIC_INFO`.
    #[repr(C)]
    struct BasicInfo {
        creation_time: i64,
        last_access_time: i64,
        last_write_time: i64,
        change_time: i64,
        file_attributes: u32,
    }
    /// `FILE_ID_INFO`.
    #[repr(C)]
    struct IdInfo {
        volume_serial_number: u64,
        file_id: [u8; 16],
    }
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            file: *mut c_void,
            class: i32,
            info: *mut c_void,
            size: u32,
        ) -> i32;
    }
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_BASIC_INFO_CLASS: i32 = 0;
    const FILE_ID_INFO_CLASS: i32 = 18;
    const FILETIME_UNIX_EPOCH: i64 = 116_444_736_000_000_000; // 100 ns ticks from 1601 to 1970
    let ns = |ticks: i64| {
        ticks
            .saturating_sub(FILETIME_UNIX_EPOCH)
            .saturating_mul(100)
    };

    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(7) // read, write and delete: looking at the file must not block anyone
        .open(path)
        .ok()?;
    let mut basic = BasicInfo {
        creation_time: 0,
        last_access_time: 0,
        last_write_time: 0,
        change_time: 0,
        file_attributes: 0,
    };
    let mut id = IdInfo {
        volume_serial_number: 0,
        file_id: [0; 16],
    };
    // SAFETY: `file` is an open handle, and each buffer is a live struct of the size passed with it.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FILE_BASIC_INFO_CLASS,
            (&raw mut basic).cast(),
            std::mem::size_of::<BasicInfo>() as u32,
        ) != 0
            && GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FILE_ID_INFO_CLASS,
                (&raw mut id).cast(),
                std::mem::size_of::<IdInfo>() as u32,
            ) != 0
    };
    if !ok {
        return None;
    }
    let (low, high) = (
        u64::from_le_bytes(id.file_id[..8].try_into().ok()?),
        u64::from_le_bytes(id.file_id[8..].try_into().ok()?),
    );
    let inode = low ^ high.rotate_left(32) ^ id.volume_serial_number.rotate_left(17);
    Some((
        ns(meta.last_write_time() as i64),
        ns(basic.change_time),
        inode,
    ))
}

// ---------------------------------------------------------------------------------------------
// Hashing
// ---------------------------------------------------------------------------------------------

/// The revision and size of the file at `path`, read in chunks.
pub(crate) fn hash_file(path: &Path) -> io::Result<(String, u64)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        size += n as u64;
    }
    Ok((basa_core::ops::hex(&hasher.finalize()), size))
}

/// The valid frontmatter `id:` of a page's bytes (ID-1), if it has one.
pub(crate) fn page_id_of_bytes(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let id = split_frontmatter(text)
        .data?
        .get("id")?
        .as_str()
        .map(str::to_owned)?;
    is_valid_id(&id).then_some(id)
}

// ---------------------------------------------------------------------------------------------
// The walk
// ---------------------------------------------------------------------------------------------

struct Limits {
    entries: usize,
    depth: usize,
}

/// Walk the vault at `root` (a canonical path, `paths::canonical_root`). Every file is hashed through `cache`,
/// which the walk updates (call `HashCache::save` afterwards). Never fails: whatever it could not list is in `incomplete`.
pub fn walk(root: &Path, cache: &mut HashCache) -> SyncWalk {
    walk_with(
        root,
        cache,
        &Limits {
            entries: MAX_SCAN_ENTRIES,
            depth: MAX_SCAN_DEPTH,
        },
    )
}

struct Dir {
    absolute: PathBuf,
    /// Vault-relative; empty for the root.
    path: String,
    depth: usize,
}

fn incomplete_name(dir: &str) -> String {
    if dir.is_empty() {
        ROOT_DIR.to_owned()
    } else {
        dir.to_owned()
    }
}

fn walk_with(root: &Path, cache: &mut HashCache, limits: &Limits) -> SyncWalk {
    let mut out = SyncWalk::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut visited = 0usize;
    let mut stack = vec![Dir {
        absolute: root.to_path_buf(),
        path: String::new(),
        depth: 0,
    }];
    'walk: while let Some(dir) = stack.pop() {
        if dir.depth > limits.depth {
            out.incomplete.push(incomplete_name(&dir.path));
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir.absolute)
            .and_then(std::iter::Iterator::collect::<io::Result<Vec<_>>>)
        else {
            out.incomplete.push(incomplete_name(&dir.path));
            continue;
        };
        let mut subdirs = Vec::new();
        let mut complete = true;
        let mut entries = entries;
        entries.sort_by_key(fs::DirEntry::file_name);
        let mut rest = entries.into_iter();
        for entry in rest.by_ref() {
            if visited == limits.entries {
                // The entry limit: this directory and every one not yet read are incomplete.
                out.incomplete.push(incomplete_name(&dir.path));
                out.incomplete
                    .extend(subdirs.iter().map(|d: &Dir| incomplete_name(&d.path)));
                out.incomplete
                    .extend(stack.iter().map(|d| incomplete_name(&d.path)));
                break 'walk;
            }
            visited += 1;
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                complete = false;
                continue;
            };
            let path = join_path(&[&dir.path, name]);
            if is_hidden_path(&path) || is_temp_file_name(name) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                complete = false;
                continue;
            };
            if kind.is_dir() {
                subdirs.push(Dir {
                    absolute: entry.path(),
                    path,
                    depth: dir.depth + 1,
                });
            } else if kind.is_file() {
                match list_file(&entry.path(), &path, cache) {
                    Some(listed) => {
                        seen.insert(path);
                        out.entries.push(listed);
                    }
                    None => complete = false,
                }
            } else {
                // A symbolic link or a special file: not synced, and not silently absent.
                complete = false;
            }
        }
        if !complete {
            out.incomplete.push(incomplete_name(&dir.path));
        }
        stack.extend(subdirs.into_iter().rev());
    }
    cache.retain_seen(&seen);
    out.entries.sort_by(|a, b| a.path.cmp(&b.path));
    out.incomplete.sort();
    out.incomplete.dedup();
    unique_ids(&mut out.entries);
    out
}

/// One file's entry; `None` when it could not be read.
fn list_file(absolute: &Path, path: &str, cache: &mut HashCache) -> Option<WalkEntry> {
    // The stamp is taken before the bytes are read: a write during the read leaves a stamp that
    // is already stale, so the next walk hashes again.
    let meta = fs::metadata(absolute).ok()?;
    let stamped_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
        });
    let stamp = stamp(absolute, &meta);
    let step = CLOCK_STEP.as_nanos() as i64;
    if let (Some((mtime_ns, ctime_ns, inode)), Some(known)) = (stamp, cache.entries.get(path))
        && known.size == meta.len()
        && known.mtime_ns == mtime_ns
        && known.ctime_ns == ctime_ns
        && known.inode == inode
        && known.ctime_ns <= known.stamped_ns.saturating_sub(step)
    {
        return Some(WalkEntry {
            path: path.to_owned(),
            rev: known.rev.clone(),
            size: known.size,
            id: known.id.clone(),
        });
    }
    let (rev, size, id) = if is_page_file(path) && meta.len() <= MAX_SCAN_BYTES as u64 {
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        File::open(absolute).ok()?.read_to_end(&mut bytes).ok()?;
        (
            basa_core::ops::hex(&Sha256::digest(&bytes)),
            bytes.len() as u64,
            page_id_of_bytes(&bytes),
        )
    } else {
        // A page too large to parse for an id is still hashed.
        let (rev, size) = hash_file(absolute).ok()?;
        (rev, size, None)
    };
    if let Some((mtime_ns, ctime_ns, inode)) = stamp {
        cache.entries.insert(
            path.to_owned(),
            CacheEntry {
                size: meta.len(),
                mtime_ns,
                ctime_ns,
                inode,
                stamped_ns,
                rev: rev.clone(),
                id: id.clone(),
            },
        );
        cache.dirty = true;
    }
    Some(WalkEntry {
        path: path.to_owned(),
        rev,
        size,
        id,
    })
}

/// An id two files carry is no identity for either: both get `None`.
fn unique_ids(entries: &mut [WalkEntry]) {
    let mut count: HashMap<String, usize> = HashMap::new();
    for entry in entries.iter() {
        if let Some(id) = &entry.id {
            *count.entry(id.clone()).or_default() += 1;
        }
    }
    for entry in entries.iter_mut() {
        if entry.id.as_ref().is_some_and(|id| count[id] > 1) {
            entry.id = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use crate::read::sha256_hex;

    fn rev(bytes: &[u8]) -> String {
        sha256_hex(bytes)
    }

    fn run(dir: &TempDir) -> SyncWalk {
        walk(dir.path(), &mut HashCache::default())
    }

    fn paths(walk: &SyncWalk) -> Vec<&str> {
        walk.entries.iter().map(|e| e.path.as_str()).collect()
    }

    #[test]
    fn lists_files_conflict_copies_and_trash_but_not_other_hidden_paths() {
        let dir = TempDir::new("walk-list");
        dir.write("A.md", b"---\nid: a1\n---\nbody\n");
        dir.write("A (conflict bob 2026-11-14 101010).md", b"theirs");
        dir.write("img/pic.png", b"png");
        dir.write(".trash/Old.md", b"---\nid: old1\n---\n");
        dir.write(".trash/.hidden/x", b"x");
        dir.write(".git/HEAD", b"ref");
        dir.write(".obsidian/app.json", b"{}");
        dir.write(".basa-tmp-0123456789ab", b"t");
        dir.write(
            &format!("B.md{}1", basa_core::legacy_layout::TEMP_MARKER),
            b"t",
        );
        dir.write(".basa-sync-abc", b"t");
        dir.write("sub/.basa-sync-def", b"t");
        let walk = run(&dir);
        assert_eq!(
            paths(&walk),
            [
                ".trash/Old.md",
                "A (conflict bob 2026-11-14 101010).md",
                "A.md",
                "img/pic.png"
            ]
        );
        assert!(walk.incomplete.is_empty(), "{:?}", walk.incomplete);
        let by_path = |p: &str| walk.entries.iter().find(|e| e.path == p).unwrap();
        assert_eq!(by_path("A.md").id.as_deref(), Some("a1"));
        assert_eq!(by_path("A.md").rev, rev(b"---\nid: a1\n---\nbody\n"));
        assert_eq!(by_path(".trash/Old.md").id.as_deref(), Some("old1"));
        // A conflict copy and a non-Markdown file are opaque: no id.
        assert_eq!(by_path("A (conflict bob 2026-11-14 101010).md").id, None);
        assert_eq!(by_path("img/pic.png").id, None);
        assert_eq!(by_path("img/pic.png").size, 3);
    }

    #[test]
    fn an_id_is_reported_only_when_valid_and_unique() {
        let dir = TempDir::new("walk-ids");
        dir.write("one.md", b"---\nid: same\n---\n1");
        dir.write("two.md", b"---\nid: same\n---\n2");
        dir.write("bad.md", b"---\nid: \"not valid!\"\n---\n");
        dir.write("none.md", b"no frontmatter");
        dir.write("fine.md", b"---\nid: fine-1\n---\n");
        let walk = run(&dir);
        let id = |p: &str| {
            walk.entries
                .iter()
                .find(|e| e.path == p)
                .unwrap()
                .id
                .clone()
        };
        assert_eq!(id("one.md"), None);
        assert_eq!(id("two.md"), None);
        assert_eq!(id("bad.md"), None);
        assert_eq!(id("none.md"), None);
        assert_eq!(id("fine.md").as_deref(), Some("fine-1"));
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_directory_is_incomplete_and_its_files_are_not_listed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("walk-chmod");
        dir.write("open/a.md", b"a");
        dir.write("locked/secret.md", b"s");
        dir.write("locked/deeper/x.md", b"x");
        let locked = dir.path().join("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let walk = run(&dir);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(paths(&walk), ["open/a.md"]);
        assert_eq!(walk.incomplete, ["locked"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_makes_its_directory_incomplete() {
        let dir = TempDir::new("walk-link");
        dir.write("sub/real.md", b"r");
        std::os::unix::fs::symlink(
            dir.path().join("sub/real.md"),
            dir.path().join("sub/link.md"),
        )
        .unwrap();
        let walk = run(&dir);
        assert_eq!(paths(&walk), ["sub/real.md"]);
        assert_eq!(walk.incomplete, ["sub"]);
    }

    #[test]
    fn the_depth_limit_reports_the_directory_it_did_not_read() {
        let dir = TempDir::new("walk-depth");
        dir.write("a/top.md", b"t");
        dir.write("a/b/c/deep.md", b"d");
        let walk = walk_with(
            dir.path(),
            &mut HashCache::default(),
            &Limits {
                entries: 1000,
                depth: 2,
            },
        );
        assert_eq!(paths(&walk), ["a/top.md"]);
        assert_eq!(walk.incomplete, ["a/b/c"]);
    }

    #[test]
    fn the_entry_limit_reports_the_directory_and_every_unread_one() {
        let dir = TempDir::new("walk-limit");
        dir.write("a/1.md", b"1");
        dir.write("a/2.md", b"2");
        dir.write("a/3.md", b"3");
        dir.write("b/4.md", b"4");
        dir.write("c/5.md", b"5");
        // The root has a, b, c (3 entries); the limit stops the walk inside `a`.
        let walk = walk_with(
            dir.path(),
            &mut HashCache::default(),
            &Limits {
                entries: 4,
                depth: 64,
            },
        );
        assert_eq!(walk.incomplete, ["a", "b", "c"]);
        assert!(walk.entries.len() < 5);
    }

    #[test]
    fn a_same_size_edit_with_the_mtime_restored_is_rehashed() {
        let dir = TempDir::new("walk-ctime");
        let file = dir.path().join("pic.bin");
        fs::write(&file, b"aaaa").unwrap();
        // older than a clock step, so the first walk's entry is trusted and only `ctime` can tell the edit
        std::thread::sleep(CLOCK_STEP * 2);
        let mut cache = HashCache::default();
        let first = walk(dir.path(), &mut cache);
        assert_eq!(first.entries[0].rev, rev(b"aaaa"));
        let before = fs::metadata(&file).unwrap().modified().unwrap();

        // Same size, new bytes, the old modification time put back.
        fs::write(&file, b"bbbb").unwrap();
        let handle = fs::OpenOptions::new().write(true).open(&file).unwrap();
        handle.set_modified(before).unwrap();
        drop(handle);
        assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);

        let second = walk(dir.path(), &mut cache);
        assert_eq!(second.entries[0].rev, rev(b"bbbb"));
    }

    #[test]
    fn an_unchanged_file_is_not_read_again() {
        let dir = TempDir::new("walk-cache-hit");
        let file = dir.path().join("big.bin");
        fs::write(&file, b"payload").unwrap();
        std::thread::sleep(CLOCK_STEP * 2);
        let mut cache = HashCache::default();
        walk(dir.path(), &mut cache);
        // Plant a wrong revision under the file's own stamp: a cache hit must return it.
        let planted = "f".repeat(64);
        cache.entries.get_mut("big.bin").unwrap().rev = planted.clone();
        let again = walk(dir.path(), &mut cache);
        assert_eq!(again.entries[0].rev, planted);
    }

    /// A write within the clock step of the stamped one can keep every stamp, so an entry hashed that soon after
    /// its file changed is not trusted: the next walk reads the file again.
    #[test]
    fn a_file_hashed_within_a_clock_step_of_its_change_is_read_again() {
        let dir = TempDir::new("walk-racy");
        fs::write(dir.path().join("pic.bin"), b"aaaa").unwrap();
        let mut cache = HashCache::default();
        walk(dir.path(), &mut cache);
        cache.entries.get_mut("pic.bin").unwrap().rev = "f".repeat(64);
        assert_eq!(walk(dir.path(), &mut cache).entries[0].rev, rev(b"aaaa"));
    }

    #[test]
    fn a_cached_page_keeps_its_id_and_a_same_size_edit_is_seen() {
        let dir = TempDir::new("walk-md-cached");
        dir.write("p.md", b"---\nid: p1\n---\none");
        std::thread::sleep(CLOCK_STEP * 2);
        let mut cache = HashCache::default();
        walk(dir.path(), &mut cache);
        assert_eq!(cache.len(), 1);
        let hit = walk(dir.path(), &mut cache);
        assert_eq!(hit.entries[0].id.as_deref(), Some("p1"));
        assert_eq!(hit.entries[0].rev, rev(b"---\nid: p1\n---\none"));
        // Same size, different bytes (and a different id): ctime moves, so the entry is not trusted.
        std::thread::sleep(CLOCK_STEP * 2);
        dir.write("p.md", b"---\nid: p2\n---\none");
        let edited = walk(dir.path(), &mut cache);
        assert_eq!(edited.entries[0].id.as_deref(), Some("p2"));
        assert_eq!(edited.entries[0].rev, rev(b"---\nid: p2\n---\none"));
    }

    #[test]
    fn the_cache_round_trips_through_the_state_directory_and_forgets_deleted_files() {
        let vault = TempDir::new("walk-cache-vault");
        let state = TempDir::new("walk-cache-state");
        vault.write("a.bin", b"aaa");
        vault.write("b.bin", b"bbb");
        let mut cache = HashCache::load(state.path());
        assert!(cache.is_empty());
        walk(vault.path(), &mut cache);
        cache.save(state.path()).unwrap();
        assert!(state.path().join("sync/hashes.json").is_file());

        let mut loaded = HashCache::load(state.path());
        assert_eq!(loaded.len(), 2);
        fs::remove_file(vault.path().join("b.bin")).unwrap();
        walk(vault.path(), &mut loaded);
        assert_eq!(loaded.len(), 1);

        // A corrupt file is an empty cache, not an error.
        fs::write(state.path().join("sync/hashes.json"), b"{not json").unwrap();
        assert!(HashCache::load(state.path()).is_empty());
    }
}
