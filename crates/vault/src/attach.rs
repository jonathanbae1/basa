//! `Vault::store_attachment`: a new file under `attachments/`. It never replaces a file; it is
//! atomic, journaled and done under the vault lock.
//!
//! - the result is `FileMeta { id: "attachments/<name>", name, type, size, created_at }`.
//! - refused before any lock or file: an unusable name, a stored name ending in `.md` or `.canvas`, more
//!   than 100 MiB; each is `VaultError::Io { path: attachments, InvalidInput }`.
//! - the stored name: split at the last dot (not a leading one); the stem through `safe_file_name(.., 80)`;
//!   the extension reduced to at most 9 lowercase ASCII letters and digits.
//! - the first of `name`, `stem 2.ext`, `stem 3.ext`, ... that no entry of `attachments/` has, by lowercase.
//! - lock (10 s, else `TimedOut`), journal `intent`, `write_atomic`, journal `commit`; a failure after the
//!   rename (directory sync, commit line) is not an error. The `writer` is journaled as given.
//! - the MIME type comes from the stored extension; unknown is `application/octet-stream`.
//! - the index is not refreshed; the next `refresh` lists the file.

use crate::journal::{self, Change, Kind};
use crate::lock::{LockError, LockGuard};
use crate::paths::{self, MAX_PATH_BYTES};
use crate::read::sha256_hex;
use crate::session::{FileMeta, Vault, VaultError};
use crate::write::{Fault, fail_point, fold_name};
use basa_core::vault_paths::{ATTACHMENTS_DIR, safe_file_name};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The largest attachment `store_attachment` takes.
const MAX_ATTACHMENT_BYTES: usize = 100 * 1024 * 1024;
const STEM_UNITS: usize = 80;
const RECEIPT_UNITS: usize = 24;
const EXTENSION_CHARS: usize = 9;
/// How long a store waits for the vault lock.
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// MIME types by lowercase extension; anything else is `application/octet-stream`.
const MIME: [(&str, &str); 19] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("avif", "image/avif"),
    ("bmp", "image/bmp"),
    ("ico", "image/*"),
    ("pdf", "application/pdf"),
    ("csv", "text/csv"),
    ("json", "application/json"),
    ("zip", "application/zip"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("mp4", "video/mp4"),
    ("webm", "video/webm"),
    ("mov", "video/quicktime"),
    ("txt", "text/plain"),
];

fn mime_of(extension: &str) -> &'static str {
    let known = MIME.iter().find(|(known, _)| *known == extension);
    known.map_or("application/octet-stream", |(_, mime)| mime)
}

/// The raw stem and cleaned extension of `name`, if the name can be stored at all.
fn name_parts(name: &str) -> Result<(&str, Option<String>), &'static str> {
    let unusable = name.is_empty()
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', '\0'])
        || name.len() > MAX_PATH_BYTES;
    if unusable {
        return Err("invalid attachment name");
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], Some(&name[dot + 1..])),
        _ => (name, None),
    };
    let extension = extension.map(|extension| {
        let letters = extension.chars().filter(char::is_ascii_alphanumeric);
        letters
            .take(EXTENSION_CHARS)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    });
    if matches!(extension.as_deref(), Some("md" | "canvas")) {
        return Err("a .md or .canvas file is a page, not an attachment");
    }
    Ok((stem, extension))
}

/// Why `name` and `size` cannot be stored, if they cannot, with the stored name.
fn refusal(name: &str, size: u64) -> Result<(String, Option<String>), &'static str> {
    let (stem, extension) = name_parts(name)?;
    if size > MAX_ATTACHMENT_BYTES as u64 {
        return Err("attachment exceeds 100 MiB");
    }
    Ok((safe_file_name(stem, STEM_UNITS), extension))
}

/// The deterministic name for slot `slot` of capture `receipt`: the receipt and slot prefix plus
/// the original stem fit in the attachment stem budget, so a replay computes the same name.
fn capture_name(
    receipt: &str,
    slot: usize,
    name: &str,
) -> Result<(String, Option<String>), &'static str> {
    let (stem, extension) = name_parts(name)?;
    let prefix = format!("{}-{slot}-", safe_file_name(receipt, RECEIPT_UNITS));
    let budget = STEM_UNITS
        .saturating_sub(prefix.encode_utf16().count())
        .max(1);
    let stem = safe_file_name(stem, budget);
    Ok((format!("{prefix}{stem}"), extension))
}

/// The first free name among `stem.ext`, `stem 2.ext`, ... in `taken`, compared as one filesystem
/// name (Unicode-normalized, case-insensitive).
fn free_name(stem: &str, extension: Option<&str>, taken: &HashSet<String>) -> String {
    let dotted = extension
        .map(|extension| format!(".{extension}"))
        .unwrap_or_default();
    std::iter::once(format!("{stem}{dotted}"))
        .chain((2..).map(|n| format!("{stem} {n}{dotted}")))
        .find(|candidate| !taken.contains(&fold_name(candidate)))
        .expect("an endless sequence has a free name")
}

fn io_error(path: impl Into<PathBuf>, source: io::Error) -> VaultError {
    VaultError::Io {
        path: path.into(),
        source,
    }
}

/// One file a capture stores beside its new page: the staged source and its display name.
#[derive(Debug, Clone)]
pub struct CaptureFile {
    pub path: PathBuf,
    pub name: String,
}

struct PreparedCapture {
    source: PathBuf,
    size: u64,
    stored: String,
    extension: Option<String>,
}

fn acquire_lock(root: &Path, timeout: Duration) -> Result<LockGuard, VaultError> {
    LockGuard::acquire_within(root, timeout).map_err(|error| match error {
        LockError::Timeout { .. } => io_error(root, io::Error::new(io::ErrorKind::TimedOut, error)),
        error => io_error(root, io::Error::other(error)),
    })
}

fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let mut a = File::open(a)?;
    let mut b = File::open(b)?;
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let mut left = vec![0u8; 64 * 1024];
    let mut right = vec![0u8; 64 * 1024];
    loop {
        let count = a.read(&mut left)?;
        if count != b.read(&mut right)? || left[..count] != right[..count] {
            return Ok(false);
        }
        if count == 0 {
            return Ok(true);
        }
    }
}

fn copy_with_hash(source: &mut File, target: &mut File, size: u64) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "staged capture file changed while it was read",
            ));
        }
        hasher.update(&buffer[..count]);
        target.write_all(&buffer[..count])?;
    }
    if total != size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "staged capture file changed while it was read",
        ));
    }
    target.sync_all()?;
    Ok(basa_core::ops::hex(&hasher.finalize()))
}

fn store_capture_file(
    vault: &mut Vault,
    guard: &LockGuard,
    root: &Path,
    dir: &Path,
    id: &str,
    item: &PreparedCapture,
    writer: &str,
) -> Result<FileMeta, VaultError> {
    let mut source = File::open(&item.source).map_err(|e| io_error(&item.source, e))?;
    let (temp, mut target) = crate::ops::create_temp(dir).map_err(|e| io_error(dir, e))?;
    let staged = copy_with_hash(&mut source, &mut target, item.size);
    drop(target);
    let revision = match staged {
        Ok(revision) => revision,
        Err(error) => {
            let _ = fs::remove_file(&temp);
            return Err(io_error(&item.source, error));
        }
    };
    let change = Change {
        path: id.to_owned(),
        old: None,
        new: Some(revision),
        kind: Kind::Created,
        writer: writer.to_owned(),
        op: None,
    };
    let appended = match vault.journal.intent(guard, &change) {
        Ok(appended) => appended,
        Err(error) => {
            let _ = fs::remove_file(&temp);
            return Err(io_error(root, error));
        }
    };
    let file = root.join(id);
    let renamed = fs::rename(&temp, &file)
        .and_then(|()| crate::ops::sync_dir(dir))
        .and_then(|()| fail_point(Fault::DirSync));
    // The rename is the commit point: an error that came after it leaves the new file in place.
    if let Err(error) = renamed
        && !fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file())
    {
        let _ = fs::remove_file(&temp);
        return Err(io_error(&file, error));
    }
    // Nothing reports these two failures: `FileMeta` has no warnings, and the file is stored.
    let _ = fail_point(Fault::JournalCommit).and_then(|()| vault.journal.commit(guard, &change));
    if appended.new_segment {
        let _ = vault.journal.prune(guard);
    }
    Ok(FileMeta {
        kind: mime_of(item.extension.as_deref().unwrap_or("")).to_owned(),
        id: id.to_owned(),
        name: item.stored.clone(),
        size: item.size,
        created_at: journal::unix_ms() as i64,
    })
}

/// Store `files` under `attachments/`, named deterministically from the capture `receipt` and each
/// file's slot. Preflights every staged file before any write; a path already holding the same
/// bytes is reused, and one holding different bytes is refused rather than overwritten.
pub(crate) fn store_capture_files(
    vault: &mut Vault,
    receipt: &str,
    files: &[CaptureFile],
    writer: &str,
) -> Result<Vec<FileMeta>, VaultError> {
    let root = vault.root.clone();
    let folder = root.join(ATTACHMENTS_DIR);
    let mut prepared = Vec::with_capacity(files.len());
    for (slot, file) in files.iter().enumerate() {
        let meta = fs::symlink_metadata(&file.path).map_err(|e| io_error(&file.path, e))?;
        if !meta.file_type().is_file() {
            return Err(io_error(
                &file.path,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "staged capture file is not a regular file",
                ),
            ));
        }
        File::open(&file.path).map_err(|e| io_error(&file.path, e))?;
        let size = meta.len();
        let (stem, extension) = capture_name(receipt, slot, &file.name)
            .map_err(|text| io_error(&folder, io::Error::new(io::ErrorKind::InvalidInput, text)))?;
        if size > MAX_ATTACHMENT_BYTES as u64 {
            return Err(io_error(
                &folder,
                io::Error::new(io::ErrorKind::InvalidInput, "attachment exceeds 100 MiB"),
            ));
        }
        let stored = format!(
            "{stem}{}",
            extension
                .as_deref()
                .map_or(String::new(), |extension| format!(".{extension}"))
        );
        prepared.push(PreparedCapture {
            source: file.path.clone(),
            size,
            stored,
            extension,
        });
    }
    if prepared.is_empty() {
        return Ok(Vec::new());
    }
    let guard = acquire_lock(&root, LOCK_WAIT)?;
    let dir = paths::resolve(&root, ATTACHMENTS_DIR).map_err(|error| match error {
        paths::Error::Io { source, .. } => io_error(&folder, source),
        error => io_error(&folder, io::Error::new(io::ErrorKind::InvalidInput, error)),
    })?;
    fs::create_dir_all(&dir).map_err(|error| io_error(&folder, error))?;
    let mut metas = Vec::with_capacity(prepared.len());
    for item in prepared {
        let id = format!("{ATTACHMENTS_DIR}/{}", item.stored);
        let file = root.join(&id);
        match fs::symlink_metadata(&file) {
            Ok(meta) => {
                let reuse = meta.file_type().is_file()
                    && meta.len() == item.size
                    && same_bytes(&file, &item.source).map_err(|error| io_error(&file, error))?;
                if !reuse {
                    return Err(io_error(
                        &file,
                        io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            "capture attachment exists with different contents",
                        ),
                    ));
                }
                metas.push(FileMeta {
                    kind: mime_of(item.extension.as_deref().unwrap_or("")).to_owned(),
                    id,
                    name: item.stored,
                    size: meta.len(),
                    created_at: journal::unix_ms() as i64,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                metas.push(store_capture_file(
                    vault, &guard, &root, &dir, &id, &item, writer,
                )?);
            }
            Err(error) => return Err(io_error(&file, error)),
        }
    }
    Ok(metas)
}

pub(crate) fn store_attachment(
    vault: &mut Vault,
    name: &str,
    bytes: &[u8],
    writer: &str,
) -> Result<FileMeta, VaultError> {
    store(vault, name, bytes, writer, LOCK_WAIT)
}

fn store(
    vault: &mut Vault,
    name: &str,
    bytes: &[u8],
    writer: &str,
    lock_wait: Duration,
) -> Result<FileMeta, VaultError> {
    let root = vault.root.clone();
    let folder = root.join(ATTACHMENTS_DIR);
    let (stem, extension) = refusal(name, bytes.len() as u64)
        .map_err(|text| io_error(&folder, io::Error::new(io::ErrorKind::InvalidInput, text)))?;
    let guard = acquire_lock(&root, lock_wait)?;
    let dir = paths::resolve(&root, ATTACHMENTS_DIR).map_err(|error| match error {
        paths::Error::Io { source, .. } => io_error(&folder, source),
        error => io_error(&folder, io::Error::new(io::ErrorKind::InvalidInput, error)),
    })?;
    let taken: HashSet<String> = match fs::read_dir(&dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| fold_name(&e.file_name().to_string_lossy()))
            .collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(&dir).map_err(|e| io_error(&folder, e))?;
            HashSet::new()
        }
        Err(error) => return Err(io_error(&folder, error)),
    };
    let stored = free_name(&stem, extension.as_deref(), &taken);
    let id = format!("{ATTACHMENTS_DIR}/{stored}");
    let change = Change {
        path: id.clone(),
        old: None,
        new: Some(sha256_hex(bytes)),
        kind: Kind::Created,
        writer: writer.to_owned(),
        op: None,
    };
    let appended = vault
        .journal
        .intent(&guard, &change)
        .map_err(|e| io_error(&root, e))?;
    let file = root.join(&id);
    let written =
        crate::ops::write_atomic(&root, &id, bytes).and_then(|()| fail_point(Fault::DirSync));
    // The rename is the commit point: an error that came after it leaves the new file in place.
    if let Err(error) = written
        && !fs::read(&file).is_ok_and(|on_disk| on_disk == bytes)
    {
        return Err(io_error(file, error));
    }
    // Nothing reports these two failures: `FileMeta` has no warnings, and the file is stored.
    let _ = fail_point(Fault::JournalCommit).and_then(|()| vault.journal.commit(&guard, &change));
    if appended.new_segment {
        let _ = vault.journal.prune(&guard);
    }
    Ok(FileMeta {
        kind: mime_of(extension.as_deref().unwrap_or("")).to_owned(),
        id,
        name: stored,
        size: bytes.len() as u64,
        created_at: journal::unix_ms() as i64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use crate::session::OpenOptions;
    use crate::write::with_fault;
    use std::path::Path;

    fn open(dir: &TempDir) -> Vault {
        dir.write("v/Page.md", b"# Page\n");
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        Vault::open(&dir.path().join("v"), options).unwrap()
    }

    fn stored(vault: &mut Vault, name: &str) -> String {
        vault.store_attachment(name, b"x", "tester").unwrap().name
    }

    fn refused(vault: &mut Vault, name: &str, bytes: &[u8]) -> String {
        match vault.store_attachment(name, bytes, "tester") {
            Err(VaultError::Io { path, source }) => {
                assert_eq!(source.kind(), io::ErrorKind::InvalidInput, "{name:?}");
                assert!(path.ends_with("attachments"), "{path:?}");
                source.to_string()
            }
            other => panic!("{name:?}: {other:?}"),
        }
    }

    fn journal_lines(vault: &Vault) -> Vec<serde_json::Value> {
        let mut segments: Vec<_> = fs::read_dir(vault.state_dir().join("journal"))
            .unwrap()
            .flatten()
            .collect();
        segments.sort_by_key(std::fs::DirEntry::path);
        let text: String = segments
            .iter()
            .map(|segment| fs::read_to_string(segment.path()).unwrap())
            .collect();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn a_stored_file_is_described_by_its_id_name_type_size_and_time() {
        let dir = TempDir::new("attach-meta");
        let mut vault = open(&dir);
        let before = journal::unix_ms() as i64;
        let meta = vault
            .store_attachment("pic.png", b"PNGDATA", "agent")
            .unwrap();
        assert_eq!(
            (
                meta.id.as_str(),
                meta.name.as_str(),
                meta.kind.as_str(),
                meta.size
            ),
            ("attachments/pic.png", "pic.png", "image/png", 7)
        );
        assert!(meta.created_at >= before && meta.created_at < before + 5000);
        assert_eq!(
            fs::read(dir.path().join("v/attachments/pic.png")).unwrap(),
            b"PNGDATA"
        );
        let lines = journal_lines(&vault);
        let phases: Vec<_> = lines.iter().map(|l| l["phase"].as_str().unwrap()).collect();
        assert_eq!(phases, ["intent", "commit"]);
        for line in &lines {
            assert_eq!(line["kind"], "created");
            assert_eq!(line["path"], "attachments/pic.png");
            assert_eq!(line["writer"], "agent");
            assert_eq!(line["old"], serde_json::Value::Null);
            assert_eq!(line["new"], sha256_hex(b"PNGDATA"));
        }
        assert_eq!(
            fs::read_dir(dir.path().join("v/attachments"))
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn a_name_that_differs_only_in_unicode_normalization_does_not_replace_the_stored_file() {
        let dir = TempDir::new("attach-unicode");
        let mut vault = open(&dir);
        let composed = "Caf\u{e9}.png";
        let decomposed = "Cafe\u{301}.png";
        let first = vault.store_attachment(composed, b"one", "tester").unwrap();
        let second = vault
            .store_attachment(decomposed, b"two", "tester")
            .unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(
            fs::read(dir.path().join("v").join(&first.id)).unwrap(),
            b"one"
        );
        assert_eq!(
            fs::read(dir.path().join("v").join(&second.id)).unwrap(),
            b"two"
        );
    }

    #[test]
    fn every_refusal_holds_at_its_boundary_and_stores_nothing() {
        let dir = TempDir::new("attach-refusals");
        let mut vault = open(&dir);
        let unusable = [
            "",
            ".",
            "..",
            "a/b.png",
            "a\\b.png",
            "../x.png",
            "x\0y.png",
            "dir/Page.md",
        ];
        for name in unusable {
            assert_eq!(
                refused(&mut vault, name, b"x"),
                "invalid attachment name",
                "{name:?}"
            );
        }
        let long = |n: usize| format!("{}.png", "a".repeat(n - 4));
        assert_eq!(
            refused(&mut vault, &long(MAX_PATH_BYTES + 1), b"x"),
            "invalid attachment name"
        );
        assert!(
            vault
                .store_attachment(&long(MAX_PATH_BYTES), b"x", "t")
                .is_ok()
        );
        let page = "a .md or .canvas file is a page, not an attachment";
        for name in [
            "Page.md",
            "x.MD",
            "x.Md",
            "x.m-d",
            "x. md",
            "x.m_d",
            "t.c-a-n-v-a-s",
            "board.CANVAS",
            "a.png.md",
        ] {
            assert_eq!(refused(&mut vault, name, b"x"), page, "{name:?}");
        }
        for (name, expected) in [
            ("a.md.png", "a.md.png"),
            ("notes.markdown", "notes.markdown"),
            ("t.md1", "t.md1"),
            ("t.ma", "t.ma"),
        ] {
            assert_eq!(stored(&mut vault, name), expected);
        }
        assert_eq!(stored(&mut vault, " "), "Untitled");
        assert_eq!(stored(&mut vault, "empty.bin"), "empty.bin");
        let over = vec![0u8; MAX_ATTACHMENT_BYTES + 1];
        assert_eq!(
            refused(&mut vault, "big.bin", &over),
            "attachment exceeds 100 MiB"
        );
        assert!(!dir.path().join("v/attachments/big.bin").exists());
        assert!(vault.store_attachment("big.bin", &over[1..], "t").is_ok());
    }

    #[test]
    fn the_stored_name_is_cleaned_cut_and_numbered() {
        let dir = TempDir::new("attach-names");
        let mut vault = open(&dir);
        let table = [
            ("pic.png", "pic.png"),
            ("SHOUT.JPG", "SHOUT.jpg"),
            ("a.PNG.TXT", "a.PNG.txt"),
            ("weird:name?.png", "weird name.png"),
            ("a|b*c.png", "a b c.png"),
            ("a#b.png", "a b.png"),
            ("CON.png", "Untitled.png"),
            ("con", "Untitled"),
            ("한글 파일.pdf", "한글 파일.pdf"),
            (".gitignore", "gitignore"),
            (".hidden.png", "hidden.png"),
            ("dot.", "dot."),
            ("tab\there.png", "tab here.png"),
            ("a  b   c.png", "a b c 2.png"),
            ("v1.2.3.txt", "v1.2.3.txt"),
            ("a.tar.gz", "a.tar.gz"),
            ("t.ß", "t."),
            ("t.tar gz", "t.targz"),
            ("t.ABCDEFGHIJKLMN", "t.abcdefghi"),
            ("m-d.m-d1", "m-d.md1"),
        ];
        for (name, expected) in table {
            assert_eq!(stored(&mut vault, name), expected, "{name:?}");
        }
        assert_eq!(stored(&mut vault, "x.png"), "x.png");
        assert_eq!(stored(&mut vault, "x.png "), "x 2.png");
        assert_eq!(stored(&mut vault, "x. png"), "x 3.png");
        assert_eq!(stored(&mut vault, "t.한글"), "t 2.");
        assert_eq!(stored(&mut vault, "README"), "README");
        assert_eq!(stored(&mut vault, "README"), "README 2");
        assert_eq!(stored(&mut vault, "a.tar.gz"), "a.tar 2.gz");
        let long = format!("{}.png", "n".repeat(100));
        assert_eq!(stored(&mut vault, &long), format!("{}.png", "n".repeat(80)));
        assert_eq!(
            stored(&mut vault, &long),
            format!("{} 2.png", "n".repeat(80))
        );
        let korean = format!("{}.png", "한".repeat(90));
        assert_eq!(
            stored(&mut vault, &korean),
            format!("{}.png", "한".repeat(80))
        );
    }

    #[test]
    fn a_number_is_taken_by_lowercase_so_a_case_variant_gets_the_next_one() {
        let dir = TempDir::new("attach-case");
        let mut vault = open(&dir);
        let names: Vec<String> = ["pic.png", "pic.png", "pic.png", "PIC.PNG", "Pic.png"]
            .iter()
            .map(|n| stored(&mut vault, n))
            .collect();
        assert_eq!(
            names,
            [
                "pic.png",
                "pic 2.png",
                "pic 3.png",
                "PIC 4.png",
                "Pic 5.png"
            ]
        );
    }

    #[test]
    fn two_handles_storing_one_name_never_lose_a_file() {
        let dir = TempDir::new("attach-concurrent");
        let mut first = open(&dir);
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        let mut second = Vault::open(&dir.path().join("v"), options).unwrap();
        let other = std::thread::spawn(move || {
            (0..20)
                .map(|_| {
                    second
                        .store_attachment("same.png", b"two", "t2")
                        .unwrap()
                        .id
                })
                .collect::<Vec<_>>()
        });
        let mut ids: Vec<String> = (0..20)
            .map(|_| first.store_attachment("same.png", b"one", "t1").unwrap().id)
            .collect();
        ids.extend(other.join().unwrap());
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 40);
        assert_eq!(
            fs::read_dir(dir.path().join("v/attachments"))
                .unwrap()
                .count(),
            40
        );
    }

    #[test]
    fn the_mime_type_follows_the_stored_extension() {
        let dir = TempDir::new("attach-mime");
        let mut vault = open(&dir);
        let table = [
            ("a.png", "image/png"),
            ("a.jpg", "image/jpeg"),
            ("a.jpeg", "image/jpeg"),
            ("a.gif", "image/gif"),
            ("a.webp", "image/webp"),
            ("a.svg", "image/svg+xml"),
            ("a.avif", "image/avif"),
            ("a.bmp", "image/bmp"),
            ("a.ico", "image/*"),
            ("a.pdf", "application/pdf"),
            ("a.csv", "text/csv"),
            ("a.json", "application/json"),
            ("a.zip", "application/zip"),
            ("a.mp3", "audio/mpeg"),
            ("a.wav", "audio/wav"),
            ("a.mp4", "video/mp4"),
            ("a.webm", "video/webm"),
            ("a.mov", "video/quicktime"),
            ("a.txt", "text/plain"),
            ("A.PnG", "image/png"),
            ("a.html", "application/octet-stream"),
            ("a.htm", "application/octet-stream"),
            ("a.js", "application/octet-stream"),
            ("a.css", "application/octet-stream"),
            ("a.xml", "application/octet-stream"),
            ("a.docx", "application/octet-stream"),
            ("a.xlsx", "application/octet-stream"),
            ("a.m4a", "application/octet-stream"),
            ("a.ogg", "application/octet-stream"),
            ("a.flac", "application/octet-stream"),
            ("a.heic", "application/octet-stream"),
            ("a.tif", "application/octet-stream"),
            ("a.tiff", "application/octet-stream"),
            ("README", "application/octet-stream"),
            ("a.", "application/octet-stream"),
        ];
        for (name, mime) in table {
            let meta = vault.store_attachment(name, b"x", "t").unwrap();
            assert_eq!(meta.kind, mime, "{name}");
        }
    }

    #[test]
    fn a_refusal_is_decided_before_the_lock_and_a_held_lock_times_out_with_nothing_stored() {
        let dir = TempDir::new("attach-lock");
        let mut vault = open(&dir);
        let holder = crate::lock::test_support::HeldElsewhere::take(vault.root());
        let started = std::time::Instant::now();
        assert_eq!(
            refused(&mut vault, "x.md", b"x"),
            "a .md or .canvas file is a page, not an attachment"
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        match store(
            &mut vault,
            "locked.png",
            b"x",
            "t",
            Duration::from_millis(300),
        ) {
            Err(VaultError::Io { path, source }) => {
                assert_eq!(
                    (path.as_path(), source.kind()),
                    (vault.root(), io::ErrorKind::TimedOut)
                );
                assert!(source.get_ref().is_some_and(
                    <dyn std::error::Error + std::marker::Send + std::marker::Sync + 'static>::is::<
                        LockError,
                    >
                ));
            }
            other => panic!("{other:?}"),
        }
        assert!(!dir.path().join("v/attachments").exists());
        drop(holder);
        assert!(vault.store_attachment("locked.png", b"x", "t").is_ok());
    }

    #[test]
    fn a_failure_leaves_nothing_behind() {
        let dir = TempDir::new("attach-file");
        let mut vault = open(&dir);
        dir.write("v/attachments", b"i am a file");
        match vault.store_attachment("a.png", b"x", "t") {
            Err(VaultError::Io { path, source }) => {
                assert_eq!(
                    (path, source.kind()),
                    (
                        dir.path().join("v/attachments"),
                        io::ErrorKind::NotADirectory
                    )
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            fs::read(dir.path().join("v/attachments")).unwrap(),
            b"i am a file"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_leaves_the_vault_or_cannot_be_written_is_refused() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = TempDir::new("attach-fail");
        let mut vault = open(&dir);
        fs::create_dir_all(dir.path().join("outside")).unwrap();
        symlink(dir.path().join("outside"), dir.path().join("v/attachments")).unwrap();
        match vault.store_attachment("a.png", b"x", "t") {
            Err(VaultError::Io { path, source }) => {
                assert_eq!(path, dir.path().join("v/attachments"));
                assert_eq!(source.kind(), io::ErrorKind::InvalidInput);
                assert!(source.get_ref().is_some_and(
                    <dyn std::error::Error + std::marker::Send + std::marker::Sync + 'static>::is::<
                        paths::Error,
                    >
                ));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read_dir(dir.path().join("outside")).unwrap().count(), 0);
        fs::remove_file(dir.path().join("v/attachments")).unwrap();
        let folder = dir.path().join("v/attachments");
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        let result = vault.store_attachment("a.png", b"x", "t");
        let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        if let Err(VaultError::Io { path, source }) = result {
            assert_eq!(
                (path, source.kind()),
                (folder.join("a.png"), io::ErrorKind::PermissionDenied)
            );
            assert!(left.is_empty());
        } else {
            assert!(
                fs::File::create(folder.join("probe")).is_ok(),
                "only root may write a read-only folder"
            );
        }
    }

    #[test]
    fn a_failed_directory_sync_or_commit_line_is_not_an_error() {
        for fault in [Fault::DirSync, Fault::JournalCommit, Fault::HistoryPrune] {
            let dir = TempDir::new("attach-faults");
            let mut vault = open(&dir);
            let meta = with_fault(fault, || vault.store_attachment("pic.png", b"x", "t")).unwrap();
            assert_eq!(meta.id, "attachments/pic.png");
            assert!(
                dir.path().join("v/attachments/pic.png").is_file(),
                "{fault:?}"
            );
            let phases = journal_lines(&vault).len();
            assert_eq!(
                phases,
                if fault == Fault::JournalCommit { 1 } else { 2 },
                "{fault:?}"
            );
        }
    }

    #[test]
    fn the_writer_is_journaled_as_given_and_the_index_waits_for_the_next_refresh() {
        let dir = TempDir::new("attach-writer");
        let mut vault = open(&dir);
        let before = vault.index().reserved.clone();
        for writer in ["", "a b", "../x"] {
            vault.store_attachment("w.png", b"x", writer).unwrap();
        }
        let writers: Vec<_> = journal_lines(&vault)
            .iter()
            .filter(|l| l["phase"] == "commit")
            .map(|l| l["writer"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(writers, ["", "a b", "../x"]);
        assert_eq!(vault.index().reserved, before);
        vault.refresh(&[], &[]);
        assert!(vault.index().reserved.contains("attachments/w.png"));
        let _: &Path = vault.root();
    }
}
