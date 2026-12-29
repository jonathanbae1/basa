//! Durable file operations of a vault. Nothing here takes
//! the vault lock (OP-10): the caller holds the `LockGuard`.
//!
//! - OP-1 `write_atomic`: validated, confined (the last component is not followed), parents created; a temp
//!   file in the target's folder is synced and renamed over it (the commit point), then the folder is synced; a
//!   failed folder sync is an `Err` after the rename; a symlink at the target is replaced, not followed.
//! - OP-2 `create_temp`: a new write-only `.basa-tmp-<12 hex>` file by exclusive creation.
//! - OP-3 `random_hex12`: twelve lowercase hex digits from the operating system.
//! - OP-4 `exists`: the entry exists, a dangling link included; only a missing entry or parent is `false`.
//! - OP-5 `sync_dir`: `sync_all` of a folder on Unix, `Ok` on Windows (its renames are already durable).
//! - OP-6 `same_file`: compares file identities (device and inode or volume serial and file index), links not followed.
//! - OP-7 `apply`: operations in order, stopping at the first failure, with no rollback; every path is validated
//!   and confined; `Write` is `write_atomic`; `MkDir` is idempotent; `Rename` refuses an existing different
//!   destination and creates missing parents; `Remove` moves the entry to `.trash/` at the root.
//! - OP-8 trash names: the base name, else `stem 2.ext`, `stem 3.ext`, compared case-insensitively
//!   (`write::trash_name`, which the write path uses to predict it).
//! - OP-9 `OpError` reads `operation <index> (<op> <path>): <cause>`.
//! - OP-11 `write_private`, `read_private`: for files only this account may read. Folders are `0700` and files `0600`
//!   from the moment they exist, wider old rights are narrowed, and a symlink anywhere on the path is refused.

use crate::paths;
use crate::scan::BASA_TEMP;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How often `create_temp` draws a new name when the one it drew is taken.
const TEMP_ATTEMPTS: usize = 16;
const TRASH_DIR: &str = basa_core::vault_paths::TRASH_DIR;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultOp {
    Write {
        path: String,
        bytes: Vec<u8>,
    },
    Rename {
        from: String,
        to: String,
    },
    /// Moves the entry into `.trash/` at the vault root; nothing is deleted.
    Remove {
        path: String,
    },
    MkDir {
        path: String,
    },
}

impl VaultOp {
    fn name(&self) -> &'static str {
        match self {
            VaultOp::Write { .. } => "write",
            VaultOp::Rename { .. } => "rename",
            VaultOp::Remove { .. } => "remove",
            VaultOp::MkDir { .. } => "mkdir",
        }
    }

    /// The path the operation is about: for a rename, where it starts.
    fn path(&self) -> &str {
        match self {
            VaultOp::Write { path, .. } | VaultOp::Remove { path } | VaultOp::MkDir { path } => {
                path
            }
            VaultOp::Rename { from, .. } => from,
        }
    }
}

#[derive(Debug)]
pub enum OpCause {
    InvalidPath(String),
    OutsideVault(String),
    Missing,
    Exists(String),
    InTrash,
    Io(io::Error),
}

impl fmt::Display for OpCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpCause::InvalidPath(path) => write!(f, "invalid path {path:?}"),
            OpCause::OutsideVault(path) => write!(f, "{path:?} is outside the workspace"),
            OpCause::Missing => f.write_str("does not exist"),
            OpCause::Exists(path) => write!(f, "{path:?} already exists"),
            OpCause::InTrash => f.write_str("already in the trash"),
            OpCause::Io(error) => error.fmt(f),
        }
    }
}

impl From<io::Error> for OpCause {
    fn from(error: io::Error) -> Self {
        OpCause::Io(error)
    }
}

impl From<paths::Error> for OpCause {
    fn from(error: paths::Error) -> Self {
        match error {
            paths::Error::Invalid { path, .. } => OpCause::InvalidPath(path),
            paths::Error::Outside { path } => OpCause::OutsideVault(path),
            paths::Error::Io { source, .. } => OpCause::Io(source),
            paths::Error::TooLarge { .. } => unreachable!("only a read has a size cap"),
        }
    }
}

#[derive(Debug)]
pub struct OpError {
    /// The position of the operation that failed; those before it were applied.
    pub index: usize,
    pub op: &'static str,
    pub path: String,
    pub cause: OpCause,
}

impl fmt::Display for OpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "operation {} ({} {}): {}",
            self.index, self.op, self.path, self.cause
        )
    }
}

impl std::error::Error for OpError {}

/// Twelve lowercase hex digits from the operating system's random source (OP-3).
pub(crate) fn random_hex12() -> String {
    let mut bytes = [0u8; 6];
    if crate::os_random::fill(&mut bytes).is_err() {
        // A name is made unique by exclusive creation, not by secrecy: the std hasher's own keys will do.
        use std::hash::{BuildHasher, Hasher};
        let random = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        bytes.copy_from_slice(&random.to_le_bytes()[..6]);
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Flushes the folder `dir`, so a rename or a creation inside it survives a power loss (OP-5).
#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Windows cannot open a folder as a file, and its renames are durable once they return (OP-5).
#[cfg(not(unix))]
pub(crate) fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// A new empty write-only file `.basa-tmp-<12 hex>` in `parent` (OP-2).
pub(crate) fn create_temp(parent: &Path) -> io::Result<(PathBuf, File)> {
    create_temp_with(parent, &mut OpenOptions::new())
}

fn create_temp_with(parent: &Path, options: &mut OpenOptions) -> io::Result<(PathBuf, File)> {
    let mut taken = 0;
    loop {
        let path = parent.join(format!("{BASA_TEMP}{}", random_hex12()));
        match options.write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && taken < TEMP_ATTEMPTS => {
                taken += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Whether `a` and `b` are the same directory entry, without following a link (OP-6).
#[cfg(unix)]
pub(crate) fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let (a, b) = (fs::symlink_metadata(a)?, fs::symlink_metadata(b)?);
    Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
}

/// Whether `a` and `b` are the same directory entry, without following a link (OP-6).
#[cfg(windows)]
pub(crate) fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    use std::os::windows::fs::OpenOptionsExt;
    use winapi_util::file::information;

    // Win32 CreateFile flags: allow opening directories and open the link itself.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    let mut options = OpenOptions::new();
    options
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    let a_handle = options.open(a)?;
    let b_handle = options.open(b)?;
    let a = information(&a_handle)?;
    let b = information(&b_handle)?;
    Ok(a.volume_serial_number() == b.volume_serial_number() && a.file_index() == b.file_index())
}

/// Whether the directory entry `path` exists, a dangling link included (OP-4).
pub(crate) fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// `root/rel` confined for an operation on the entry, as an I/O error for the callers that return one.
fn confine_io(root: &Path, rel: &str) -> io::Result<PathBuf> {
    paths::resolve_entry(root, rel).map_err(|error| match error {
        paths::Error::Outside { .. } => io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path is outside the workspace",
        ),
        paths::Error::Io { source, .. } => source,
        _ => io::Error::new(io::ErrorKind::InvalidInput, "invalid workspace path"),
    })
}

/// Replaces or creates `root/rel` with exactly `bytes`, so a reader or a crash sees the old file or the new one (OP-1).
pub fn write_atomic(root: &Path, rel: &str, bytes: &[u8]) -> io::Result<()> {
    write_confined(&confine_io(root, rel)?, bytes)
}

/// Replaces or creates `path` with exactly `bytes`, readable by this account alone (OP-11). Durable like
/// `write_atomic`: a reader or a crash sees the old file or the new one.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = private_parent(path)?;
    let (temp, mut file) = create_temp_with(parent, &mut private_options())?;
    // A restrictive umask takes rights away at creation; the mode is exact from here.
    let staged = narrow(&temp, 0o600)
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = staged.and_then(|()| fs::rename(&temp, path)) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    sync_dir(parent)
}

/// Opens `path` for reading and writing, creating it private, without truncating or replacing it: for a lock file,
/// whose identity has to stay (OP-11).
pub(crate) fn private_file(path: &Path) -> io::Result<File> {
    private_parent(path)?;
    let file = private_options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    narrow(path, 0o600)?;
    Ok(file)
}

/// The private folder of `path`, made or narrowed.
fn private_parent(path: &Path) -> io::Result<&Path> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid private path"))?;
    refuse_links(path)?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(parent)?;
    narrow(parent, 0o700)?;
    Ok(parent)
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// The bytes of a file `write_private` made, or of an older one, whose rights are narrowed first (OP-11).
pub fn read_private(path: &Path) -> io::Result<Vec<u8>> {
    refuse_links(path)?;
    if exists(path)? {
        narrow(path, 0o600)?;
    }
    fs::read(path)
}

fn refuse_links(path: &Path) -> io::Result<()> {
    for part in path.ancestors().filter(|part| part.file_name().is_some()) {
        match fs::symlink_metadata(part) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "a private path goes through a link",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(unix)]
fn narrow(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if fs::metadata(path)?.permissions().mode() & 0o7777 == mode {
        return Ok(());
    }
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Elsewhere the state folder lies in the account's own profile.
#[cfg(not(unix))]
fn narrow(_path: &Path, _mode: u32) -> io::Result<()> {
    Ok(())
}

/// Creates a file exclusively in a private tree that the caller publishes only after all writes succeed.
pub(crate) fn write_new_in_staging(root: &Path, rel: &str, bytes: &[u8]) -> io::Result<()> {
    let path = confine_io(root, rel)?;
    let parent = path.parent().unwrap_or(&path);
    fs::create_dir_all(parent)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    sync_dir(parent)
}

fn write_confined(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap_or(path);
    fs::create_dir_all(parent)?;
    let (temp, mut file) = create_temp(parent)?;
    let staged = file.write_all(bytes).and_then(|()| file.sync_all());
    // Windows renames only a closed file.
    drop(file);
    if let Err(error) = staged.and_then(|()| fs::rename(&temp, path)) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    // The rename was the commit point: a failure here is reported, and the new file stands.
    sync_dir(parent)
}

/// Renames `from` to `to`, creating the folders above `to` when it needs them.
fn move_entry(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(to.parent().unwrap_or(to))?;
            fs::rename(from, to)
        }
        done => done,
    }
}

/// Flushes the folders a move changed.
fn sync_parents(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (from.parent().unwrap_or(from), to.parent().unwrap_or(to));
    sync_dir(from)?;
    if from == to { Ok(()) } else { sync_dir(to) }
}

fn rename_entry(root: &Path, from: &str, to: &str) -> Result<(), OpCause> {
    let (source, target) = (
        paths::resolve_entry(root, from)?,
        paths::resolve_entry(root, to)?,
    );
    if !exists(&source)? {
        return Err(OpCause::Missing);
    }
    if exists(&target)? && !same_file(&source, &target)? {
        return Err(OpCause::Exists(to.to_owned()));
    }
    if source != target {
        move_entry(&source, &target)?;
        sync_parents(&source, &target)?;
    }
    Ok(())
}

fn trash_entry(root: &Path, path: &str) -> Result<(), OpCause> {
    let entry = paths::resolve_entry(root, path)?;
    if path == TRASH_DIR || path.starts_with(".trash/") {
        return Err(OpCause::InTrash);
    }
    if !exists(&entry)? {
        return Err(OpCause::Missing);
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let is_dir = fs::symlink_metadata(&entry)?.is_dir();
    let name = if !is_dir && basa_core::vault_paths::is_page_file(path) {
        let stem = basa_core::vault_paths::strip_extension(name);
        let extension = &name[stem.len()..];
        format!("{}{extension}", crate::write::page_trash_stem(root, stem)?)
    } else {
        crate::write::trash_name(root, name, is_dir)?
    };
    let target = root.join(TRASH_DIR).join(name);
    move_entry(&entry, &target)?;
    sync_parents(&entry, &target)?;
    Ok(())
}

fn apply_one(root: &Path, op: &VaultOp) -> Result<(), OpCause> {
    match op {
        VaultOp::Write { path, bytes } => {
            Ok(write_confined(&paths::resolve_entry(root, path)?, bytes)?)
        }
        VaultOp::MkDir { path } => Ok(fs::create_dir_all(paths::resolve_entry(root, path)?)?),
        VaultOp::Rename { from, to } => rename_entry(root, from, to),
        VaultOp::Remove { path } => trash_entry(root, path),
    }
}

/// Applies `ops` in order and stops at the first failure; what was applied before it stays (OP-7).
pub fn apply(root: &Path, ops: &[VaultOp]) -> Result<(), OpError> {
    ops.iter().enumerate().try_for_each(|(index, op)| {
        apply_one(root, op).map_err(|cause| OpError {
            index,
            op: op.name(),
            path: op.path().to_owned(),
            cause,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use crate::scan::is_temp_file_name;
    use std::collections::BTreeSet;

    fn rename(from: &str, to: &str) -> VaultOp {
        VaultOp::Rename {
            from: from.into(),
            to: to.into(),
        }
    }
    fn remove(path: &str) -> VaultOp {
        VaultOp::Remove { path: path.into() }
    }
    fn mkdir(path: &str) -> VaultOp {
        VaultOp::MkDir { path: path.into() }
    }
    fn write(path: &str, bytes: &[u8]) -> VaultOp {
        VaultOp::Write {
            path: path.into(),
            bytes: bytes.to_vec(),
        }
    }

    /// Every entry below `dir`, as `rel` (folders with a trailing `/`), sorted.
    fn tree(dir: &Path) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let rel = paths::to_relative(root, &entry.path()).unwrap();
                if entry.file_type().unwrap().is_dir() {
                    out.push(format!("{rel}/"));
                    walk(root, &entry.path(), out);
                } else {
                    out.push(rel);
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    fn failure(root: &Path, ops: &[VaultOp]) -> OpError {
        apply(root, ops).unwrap_err()
    }

    /// Whether the volume of `dir` treats names that differ only in case as one.
    fn case_insensitive(dir: &TempDir) -> bool {
        dir.write("CaseProbe", b"");
        dir.path().join("caseprobe").exists()
    }

    #[test]
    fn a_temp_name_is_twelve_lowercase_hex_digits_and_a_new_name_each_time() {
        let names: BTreeSet<String> = (0..1000).map(|_| random_hex12()).collect();
        assert_eq!(names.len(), 1000);
        assert!(names.iter().all(|n| n.len() == 12 && n.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))));
        let dir = TempDir::new("temp");
        let (first, mut file) = create_temp(dir.path()).unwrap();
        let (second, _) = create_temp(dir.path()).unwrap();
        assert_ne!(first, second);
        assert!(is_temp_file_name(
            first.file_name().unwrap().to_str().unwrap()
        ));
        assert_eq!(first.parent().unwrap(), dir.path());
        file.write_all(b"hello").unwrap();
        drop(file);
        assert_eq!(fs::read(&first).unwrap(), b"hello");
    }

    #[test]
    fn a_temp_file_is_write_only_and_its_errors_are_the_systems() {
        let dir = TempDir::new("temp-errors");
        let (_, mut file) = create_temp(dir.path()).unwrap();
        assert!(io::Read::read_to_string(&mut file, &mut String::new()).is_err());
        let kind = |parent: &Path| create_temp(parent).map(|_| ()).unwrap_err().kind();
        assert_eq!(kind(&dir.path().join("nope")), io::ErrorKind::NotFound);
        dir.write("afile", b"x");
        // below a file: Windows answers that the path is not found
        let below_a_file = if cfg!(windows) {
            io::ErrorKind::NotFound
        } else {
            io::ErrorKind::NotADirectory
        };
        assert_eq!(kind(&dir.path().join("afile")), below_a_file);
    }

    #[test]
    fn same_file_compares_entry_identity() {
        let dir = TempDir::new("same-file");
        let at = |name: &str| dir.path().join(name);
        let same = |a: &str, b: &str| same_file(&at(a), &at(b)).map_err(|err| err.kind());
        dir.write("a", b"1");
        dir.write("b", b"1");
        fs::create_dir(at("d")).unwrap();
        fs::hard_link(at("a"), at("hl")).unwrap();

        assert_eq!(same("a", "a"), Ok(true));
        assert_eq!(same("a", "./a"), Ok(true));
        assert_eq!(same("a", "hl"), Ok(true));
        assert_eq!(same("d", "d"), Ok(true));
        assert_eq!(same("a", "b"), Ok(false));
        assert_eq!(same("a", "missing"), Err(io::ErrorKind::NotFound));
        assert_eq!(same("missing", "a"), Err(io::ErrorKind::NotFound));

        let insensitive = case_insensitive(&dir);
        if !insensitive {
            dir.write("caseprobe", b"");
        }
        assert_eq!(same("CaseProbe", "caseprobe"), Ok(insensitive));
    }

    #[test]
    fn same_file_does_not_follow_symlinks() {
        #[cfg(unix)]
        use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
        #[cfg(windows)]
        use std::os::windows::fs::{symlink_dir, symlink_file};

        let dir = TempDir::new("same-file-symlinks");
        let at = |name: &str| dir.path().join(name);
        dir.write("a", b"1");
        fs::create_dir(at("d")).unwrap();
        for result in [
            symlink_file(at("a"), at("sl")),
            symlink_dir(at("d"), at("dsl")),
            symlink_file(at("missing"), at("dangling")),
        ] {
            match result {
                Ok(()) => {}
                #[cfg(windows)]
                Err(err) if err.raw_os_error() == Some(1314) => {
                    // ERROR_PRIVILEGE_NOT_HELD
                    eprintln!("skipping same_file symlink test: {err}");
                    return;
                }
                Err(err) => panic!("could not create a test symlink: {err}"),
            }
        }
        assert!(!same_file(&at("a"), &at("sl")).unwrap());
        assert!(!same_file(&at("d"), &at("dsl")).unwrap());
        assert!(!same_file(&at("a"), &at("dangling")).unwrap());
        assert!(same_file(&at("dangling"), &at("dangling")).unwrap());
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

        /// Runs `f` with `dir` made read-only, unless this process ignores modes (root).
        fn read_only(dir: &Path, f: impl FnOnce()) {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
            if fs::File::create(dir.join(".probe")).is_ok() {
                fs::remove_file(dir.join(".probe")).unwrap();
            } else {
                f();
            }
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
        }

        #[test]
        fn a_temp_file_in_a_read_only_folder_is_permission_denied() {
            let dir = TempDir::new("temp-ro");
            dir.write("ro/x", b"");
            read_only(&dir.path().join("ro"), || {
                let error = create_temp(&dir.path().join("ro")).unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            });
        }

        #[test]
        fn a_read_only_folder_keeps_the_old_file_and_no_temp_file_is_left() {
            let dir = TempDir::new("atomic-ro");
            dir.write("ro/f.md", b"old");
            read_only(&dir.path().join("ro"), || {
                let error = write_atomic(dir.path(), "ro/f.md", b"new").unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
                assert_eq!(fs::read(dir.path().join("ro/f.md")).unwrap(), b"old");
                assert_eq!(tree(&dir.path().join("ro")), ["f.md"]);
            });
        }

        #[test]
        fn a_symlink_at_the_target_is_replaced_and_its_referent_is_kept() {
            let dir = TempDir::new("atomic-links");
            dir.write("v/a.md", b"a");
            dir.write("out/secret", b"S");
            let (root, out) = (dir.path().join("v"), dir.path().join("out"));
            symlink(out.join("secret"), root.join("leak.md")).unwrap();
            symlink("a.md", root.join("inner.md")).unwrap();
            symlink("ghost.md", root.join("dangling.md")).unwrap();
            symlink(&out, root.join("escape")).unwrap();
            for name in ["leak.md", "inner.md", "dangling.md"] {
                write_atomic(&root, name, b"new").unwrap();
                let kind = fs::symlink_metadata(root.join(name)).unwrap().file_type();
                assert!(kind.is_file(), "{name} is a regular file now");
                assert_eq!(fs::read(root.join(name)).unwrap(), b"new");
            }
            assert_eq!(fs::read(out.join("secret")).unwrap(), b"S");
            assert_eq!(fs::read(root.join("a.md")).unwrap(), b"a");
            assert!(!root.join("ghost.md").exists());
            let error = write_atomic(&root, "escape/x.md", b"x").unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            assert!(!out.join("x.md").exists());
        }

        #[test]
        fn a_replaced_file_is_a_new_inode_and_a_hard_link_keeps_the_old_bytes() {
            let dir = TempDir::new("atomic-inode");
            dir.write("a.md", b"one");
            fs::hard_link(dir.path().join("a.md"), dir.path().join("hl.md")).unwrap();
            let before = fs::metadata(dir.path().join("a.md")).unwrap().ino();
            write_atomic(dir.path(), "a.md", b"two").unwrap();
            assert_ne!(fs::metadata(dir.path().join("a.md")).unwrap().ino(), before);
            assert_eq!(fs::read(dir.path().join("hl.md")).unwrap(), b"one");
            assert_eq!(fs::read(dir.path().join("a.md")).unwrap(), b"two");
        }

        #[test]
        fn a_new_file_gets_the_default_mode_not_the_old_files() {
            let dir = TempDir::new("atomic-mode");
            let default = dir.path().join("default");
            fs::write(&default, b"").unwrap();
            let expected = fs::metadata(&default).unwrap().permissions().mode();
            dir.write("a.md", b"x");
            fs::set_permissions(dir.path().join("a.md"), fs::Permissions::from_mode(0o600))
                .unwrap();
            write_atomic(dir.path(), "a.md", b"y").unwrap();
            assert_eq!(
                fs::metadata(dir.path().join("a.md"))
                    .unwrap()
                    .permissions()
                    .mode(),
                expected
            );
        }

        #[test]
        fn the_only_extra_entry_during_a_large_write_is_a_temp_name() {
            let dir = TempDir::new("atomic-temp");
            dir.write("sub/target.md", b"old");
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let seen = {
                let (done, folder) = (done.clone(), dir.path().join("sub"));
                std::thread::spawn(move || {
                    let mut names = BTreeSet::new();
                    while !done.load(std::sync::atomic::Ordering::Relaxed) {
                        for entry in fs::read_dir(&folder).unwrap().flatten() {
                            names.insert(entry.file_name().to_string_lossy().into_owned());
                        }
                    }
                    names
                })
            };
            write_atomic(dir.path(), "sub/target.md", &vec![b'x'; 48 << 20]).unwrap();
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            for name in seen.join().unwrap() {
                assert!(name == "target.md" || is_temp_file_name(&name), "{name}");
            }
            assert_eq!(tree(dir.path()), ["sub/", "sub/target.md"]);
        }

        #[test]
        fn the_directory_flush_and_the_existence_checks_follow_the_entry() {
            let dir = TempDir::new("flush");
            dir.write("a", b"1");
            fs::create_dir(dir.path().join("d")).unwrap();
            let at = |name: &str| dir.path().join(name);
            assert!(sync_dir(dir.path()).is_ok() && sync_dir(&at("a")).is_ok());
            assert_eq!(
                sync_dir(&at("nope")).unwrap_err().kind(),
                io::ErrorKind::NotFound
            );
            symlink("a", at("sl")).unwrap();
            symlink("ghost", at("dangling")).unwrap();
            let found = |name: &str| exists(&at(name)).map_err(|e| e.kind());
            for (name, expected) in [
                ("a", Ok(true)),
                ("d", Ok(true)),
                ("sl", Ok(true)),
                ("dangling", Ok(true)),
            ] {
                assert_eq!(found(name), expected, "{name}");
            }
            assert_eq!(found("nope"), Ok(false));
            assert_eq!(found("nope/x"), Ok(false));
            assert_eq!(found("d/x"), Ok(false));
            assert_eq!(found("a/x"), Err(io::ErrorKind::NotADirectory));
            dir.write("locked/inner", b"i");
            fs::set_permissions(at("locked"), fs::Permissions::from_mode(0o000)).unwrap();
            if fs::read_dir(at("locked")).is_err() {
                assert_eq!(found("locked/inner"), Err(io::ErrorKind::PermissionDenied));
                assert_eq!(found("locked"), Ok(true));
            }
            fs::set_permissions(at("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        }

        #[test]
        fn a_path_through_a_symlinked_folder_is_refused_for_every_operation() {
            let dir = TempDir::new("apply-escape");
            dir.write("v/p.md", b"p");
            dir.write("out/s.md", b"S");
            let (root, out) = (dir.path().join("v"), dir.path().join("out"));
            symlink(&out, root.join("esc")).unwrap();
            let refused = [
                (write("esc/w.md", b"x"), "esc/w.md", "write"),
                (mkdir("esc/sub"), "esc/sub", "mkdir"),
                (rename("p.md", "esc/p.md"), "esc/p.md", "rename"),
                (rename("esc/s.md", "q.md"), "esc/s.md", "rename"),
                (remove("esc/s.md"), "esc/s.md", "remove"),
            ];
            for (op, offending, name) in refused {
                let error = failure(&root, &[op]);
                assert_eq!(error.op, name);
                assert!(
                    matches!(&error.cause, OpCause::OutsideVault(p) if p == offending),
                    "{error}"
                );
            }
            assert_eq!(tree(&out), ["s.md"]);
            assert_eq!(tree(&root), ["esc", "p.md"]);
        }

        #[test]
        fn a_symlink_is_moved_to_the_trash_as_a_link() {
            let dir = TempDir::new("apply-trash-link");
            dir.write("v/x", b"");
            dir.write("out/secret", b"S");
            let (root, out) = (dir.path().join("v"), dir.path().join("out"));
            symlink(out.join("secret"), root.join("leak.md")).unwrap();
            apply(&root, &[remove("leak.md")]).unwrap();
            let moved = root.join(".trash/leak.md");
            assert!(
                fs::symlink_metadata(moved)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(fs::read(out.join("secret")).unwrap(), b"S");
        }
    }

    #[test]
    fn a_write_creates_parents_replaces_and_leaves_no_temp_name() {
        let dir = TempDir::new("apply-write");
        let root = dir.path();
        apply(
            root,
            &[
                write("w.md", b"w1"),
                write("w.md", b"w2"),
                write("sub/dir/w.md", b"w3"),
            ],
        )
        .unwrap();
        write_atomic(root, "new/deep/er/b.md", b"deep").unwrap();
        write_atomic(root, "empty.md", b"").unwrap();
        // a `:` is a stream separator on Windows, so there the name is refused as an invalid vault path (PL-1)
        let colon = write_atomic(root, "한글 이름 : x.md", b"k");
        assert_eq!(
            colon.map_err(|e| e.kind()).err(),
            cfg!(windows).then_some(io::ErrorKind::InvalidInput)
        );
        write_atomic(root, ".hidden/x.md", b"k").unwrap();
        assert_eq!(fs::read(root.join("w.md")).unwrap(), b"w2");
        assert_eq!(fs::read(root.join("sub/dir/w.md")).unwrap(), b"w3");
        assert!(tree(root).iter().all(|name| !name.contains(".basa-tmp-")));
        for (rel, kind) in [
            ("../x.md", io::ErrorKind::InvalidInput),
            ("/abs.md", io::ErrorKind::InvalidInput),
            ("", io::ErrorKind::InvalidInput),
        ] {
            let error = write_atomic(root, rel, b"x").unwrap_err();
            assert_eq!(
                (error.kind(), error.to_string()),
                (kind, "invalid workspace path".to_owned()),
                "{rel:?}"
            );
        }
        let long = "a".repeat(paths::MAX_PATH_BYTES + 1);
        assert_eq!(
            write_atomic(root, &long, b"").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn a_write_onto_a_folder_or_below_a_file_fails_with_the_systems_error() {
        let dir = TempDir::new("apply-write-errors");
        dir.write("a.md", b"a");
        fs::create_dir(dir.path().join("dir")).unwrap();
        // Windows refuses to replace a folder with a file as access denied
        let onto_a_folder = if cfg!(windows) {
            io::ErrorKind::PermissionDenied
        } else {
            io::ErrorKind::IsADirectory
        };
        assert_eq!(
            write_atomic(dir.path(), "dir", b"x").unwrap_err().kind(),
            onto_a_folder
        );
        assert!(write_atomic(dir.path(), "a.md/child.md", b"x").is_err());
        let error = failure(dir.path(), &[write("dir", b"x")]);
        assert!(matches!(&error.cause, OpCause::Io(e) if e.kind() == onto_a_folder));
        assert_eq!(tree(dir.path()), ["a.md", "dir/"]);
    }

    #[test]
    fn mkdir_is_idempotent_and_refuses_a_file() {
        let dir = TempDir::new("apply-mkdir");
        dir.write("f.md", b"f");
        apply(dir.path(), &[mkdir("d1"), mkdir("d1"), mkdir("x/y/z")]).unwrap();
        assert_eq!(tree(dir.path()), ["d1/", "f.md", "x/", "x/y/", "x/y/z/"]);
        let kind = |path: &str| match failure(dir.path(), &[mkdir(path)]).cause {
            OpCause::Io(error) => error.kind(),
            other => panic!("{other}"),
        };
        assert_eq!(kind("f.md"), io::ErrorKind::AlreadyExists);
        // Windows reports the file in the way of the folders to create
        let below_a_file = if cfg!(windows) {
            io::ErrorKind::AlreadyExists
        } else {
            io::ErrorKind::NotADirectory
        };
        assert_eq!(kind("f.md/sub"), below_a_file);
    }

    #[test]
    fn a_rename_moves_files_and_folders_and_creates_the_folders_above() {
        let dir = TempDir::new("apply-rename");
        let root = dir.path();
        dir.write("w.md", b"1");
        dir.write("t.md", b"2");
        dir.write("Dir/inner/f.md", b"3");
        apply(
            root,
            &[
                rename("w.md", "r.md"),
                rename("t.md", "newdir/deeper/t.md"),
                rename("Dir", "Dir2"),
            ],
        )
        .unwrap();
        assert_eq!(
            tree(root),
            [
                "Dir2/",
                "Dir2/inner/",
                "Dir2/inner/f.md",
                "newdir/",
                "newdir/deeper/",
                "newdir/deeper/t.md",
                "r.md"
            ]
        );
        // the same path, and a change of case only
        apply(root, &[rename("Dir2", "Dir2"), rename("r.md", "R.MD")]).unwrap();
        assert!(tree(root).contains(&"R.MD".to_owned()));
        // a folder into its own subtree
        let error = failure(root, &[rename("Dir2", "Dir2/inside")]);
        assert!(matches!(&error.cause, OpCause::Io(e) if e.kind() == io::ErrorKind::InvalidInput));
    }

    #[test]
    fn a_rename_that_would_overwrite_changes_nothing() {
        let dir = TempDir::new("apply-rename-clash");
        let root = dir.path();
        dir.write("a.md", b"a");
        dir.write("b.md", b"b");
        dir.write("Dir2/x", b"");
        fs::create_dir(root.join("Dir3")).unwrap();
        for (from, to) in [
            ("a.md", "b.md"),
            ("Dir2", "Dir3"),
            ("a.md", "Dir3"),
            ("Dir2", "b.md"),
        ] {
            let error = failure(root, &[rename(from, to)]);
            assert_eq!(
                (error.index, error.op, error.path.as_str()),
                (0, "rename", from)
            );
            assert!(
                matches!(&error.cause, OpCause::Exists(p) if p == to),
                "{error}"
            );
        }
        assert_eq!(fs::read(root.join("b.md")).unwrap(), b"b");
        assert_eq!(tree(root), ["Dir2/", "Dir2/x", "Dir3/", "a.md", "b.md"]);
        assert!(matches!(
            failure(root, &[rename("nope.md", "c.md")]).cause,
            OpCause::Missing
        ));
        let below_a_file = failure(root, &[rename("a.md", "b.md/x.md")]);
        // a rename below a file creates the folders above the target, and on Windows that meets the file
        let below = if cfg!(windows) {
            io::ErrorKind::AlreadyExists
        } else {
            io::ErrorKind::NotADirectory
        };
        assert!(matches!(&below_a_file.cause, OpCause::Io(e) if e.kind() == below));
        let bad_target = failure(root, &[rename("Dir2", "../out")]);
        assert_eq!(bad_target.path, "Dir2");
        assert!(matches!(&bad_target.cause, OpCause::InvalidPath(p) if p == "../out"));
    }

    #[test]
    fn a_name_that_differs_only_in_case_clashes_as_the_volume_says() {
        let dir = TempDir::new("apply-case");
        let insensitive = case_insensitive(&dir);
        dir.write("Other.md", b"O");
        dir.write("Third.md", b"T");
        dir.write("Case.md", b"C");
        let result = apply(dir.path(), &[rename("Third.md", "other.md")]);
        assert_eq!(result.is_err(), insensitive);
        if insensitive {
            assert!(matches!(result.unwrap_err().cause, OpCause::Exists(p) if p == "other.md"));
        }
        apply(dir.path(), &[rename("Case.md", "case.md")]).unwrap();
        assert!(tree(dir.path()).contains(&"case.md".to_owned()));
    }

    #[test]
    fn a_remove_moves_the_entry_into_the_trash_at_the_root() {
        let dir = TempDir::new("apply-remove");
        let root = dir.path();
        dir.write("sub/Page.md", b"p");
        dir.write("Folder/inner.md", b"i");
        apply(root, &[remove("sub/Page.md"), remove("Folder")]).unwrap();
        assert_eq!(
            tree(root),
            [
                ".trash/",
                ".trash/Folder/",
                ".trash/Folder/inner.md",
                ".trash/Page.md",
                "sub/"
            ]
        );
        assert_eq!(fs::read(root.join(".trash/Page.md")).unwrap(), b"p");
        assert!(matches!(
            failure(root, &[remove("nonexistent.md")]).cause,
            OpCause::Missing
        ));
        for path in [".trash/Page.md", ".trash"] {
            assert!(
                matches!(failure(root, &[remove(path)]).cause, OpCause::InTrash),
                "{path}"
            );
        }
    }

    #[test]
    fn a_trash_name_gets_the_first_free_number_by_the_rules_of_the_file_or_folder() {
        let dir = TempDir::new("apply-trash-names");
        let root = dir.path();
        let mut expected = BTreeSet::new();
        let removals = [
            ("Other.md", "Other.md"),
            ("Other.md", "Other 2.md"),
            ("other.md", "other 3.md"),
            ("noext", "noext"),
            ("noext", "noext 2"),
            (".dot", ".dot"),
            (".dot", ".dot 2"),
            ("a.tar.gz", "a.tar.gz"),
            ("a.tar.gz", "a.tar 2.gz"),
        ];
        for (name, trashed) in removals {
            dir.write(name, b"x");
            apply(root, &[remove(name)]).unwrap();
            expected.insert(format!(".trash/{trashed}"));
        }
        for (name, trashed) in [
            ("Dir3", "Dir3"),
            ("Dir3", "Dir3 2"),
            ("Dir4.x", "Dir4.x"),
            ("Dir4.x", "Dir4.x 2"),
        ] {
            fs::create_dir(root.join(name)).unwrap();
            apply(root, &[remove(name)]).unwrap();
            expected.insert(format!(".trash/{trashed}/"));
        }
        let found: BTreeSet<String> = tree(root).into_iter().filter(|n| n != ".trash/").collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn the_trash_clash_is_case_insensitive_on_every_volume() {
        let dir = TempDir::new("apply-trash-case");
        let mut names = Vec::new();
        for name in ["A.md", "a.md", "A.md"] {
            dir.write(name, b"x");
            apply(dir.path(), &[remove(name)]).unwrap();
        }
        names.extend(tree(&dir.path().join(".trash")));
        assert_eq!(names.len(), 3);
        assert!(names.iter().any(|n| n.ends_with(" 3.md")));
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_open_without_delete_sharing_is_not_replaced_and_no_temp_is_left() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TempDir::new("atomic-held");
        dir.write("a.md", b"old");
        // FILE_SHARE_READ | FILE_SHARE_WRITE, without FILE_SHARE_DELETE
        let _held = OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .open(dir.path().join("a.md"))
            .unwrap();
        assert!(write_atomic(dir.path(), "a.md", b"new").is_err());
        assert_eq!(fs::read(dir.path().join("a.md")).unwrap(), b"old");
        assert_eq!(tree(dir.path()), ["a.md"]);
    }

    #[test]
    fn a_batch_stops_at_the_first_failure_and_keeps_what_it_did() {
        let dir = TempDir::new("apply-batch");
        let root = dir.path();
        dir.write("a.md", b"a");
        assert!(apply(root, &[]).is_ok());
        let error = failure(
            root,
            &[
                write("n1.md", b"1"),
                rename("a.md", "b.md"),
                rename("missing.md", "c.md"),
                write("n2.md", b"2"),
            ],
        );
        assert_eq!(
            (error.index, error.op, error.path.as_str()),
            (2, "rename", "missing.md")
        );
        assert_eq!(tree(root), ["b.md", "n1.md"]);
        let invalid = [
            (write("bad\\x", b""), "write", "bad\\x"),
            (mkdir(""), "mkdir", ""),
            (remove("../x"), "remove", "../x"),
        ];
        for (op, name, path) in invalid {
            let error = failure(root, &[op]);
            assert_eq!(error.op, name);
            assert!(
                matches!(&error.cause, OpCause::InvalidPath(p) if p == path),
                "{error}"
            );
        }
    }

    #[test]
    fn an_op_error_reads_as_the_contract_says() {
        let at = |index, op, path: &str, cause| {
            OpError {
                index,
                op,
                path: path.into(),
                cause,
            }
            .to_string()
        };
        let texts = [
            at(0, "rename", "nope.md", OpCause::Missing),
            at(0, "mkdir", "", OpCause::InvalidPath(String::new())),
            at(1, "write", "esc/x", OpCause::OutsideVault("esc/x".into())),
            at(2, "rename", "t.md", OpCause::Exists("r.md".into())),
            at(0, "remove", ".trash", OpCause::InTrash),
            at(
                3,
                "write",
                "d",
                OpCause::Io(io::Error::from_raw_os_error(21)),
            ),
        ];
        assert_eq!(texts[0], "operation 0 (rename nope.md): does not exist");
        assert_eq!(texts[1], "operation 0 (mkdir ): invalid path \"\"");
        assert_eq!(
            texts[2],
            "operation 1 (write esc/x): \"esc/x\" is outside the workspace"
        );
        assert_eq!(
            texts[3],
            "operation 2 (rename t.md): \"r.md\" already exists"
        );
        assert_eq!(
            texts[4],
            "operation 0 (remove .trash): already in the trash"
        );
        assert!(
            texts[5].starts_with("operation 3 (write d): "),
            "{}",
            texts[5]
        );
    }
}
