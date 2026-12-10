//! Reading a vault file whole.
//!
//! - `read_file`: validated and confined as `paths::resolve`; a directory is `Invalid`; over 32 MiB is
//!   `TooLarge` and unread; absent is `Io{NotFound}`; the bytes come back unchanged.
//! - `sha256_hex`: the 64 lowercase hex digits of the SHA-256, which is the revision.
//! - `read_limited`: `Some(bytes)` up to a size, `None` above it.

use crate::paths::{self, Error};
use basa_core::envelope::MAX_SCAN_BYTES;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

/// The bytes of the vault file `rel`, never more than `MAX_SCAN_BYTES`.
pub fn read_file(root: &Path, rel: &str) -> paths::Result<Vec<u8>> {
    let path = paths::resolve(root, rel)?;
    // The kind and the size come before any open: a FIFO would block it, a large file would fill memory.
    let meta = fs::metadata(&path).map_err(|e| Error::io(&path, e))?;
    if !meta.is_file() {
        return Err(Error::Invalid {
            path: rel.to_owned(),
            reason: "not a regular file",
        });
    }
    let limit = MAX_SCAN_BYTES as u64;
    if meta.len() > limit {
        return Err(Error::TooLarge {
            path: rel.to_owned(),
            size: meta.len(),
            limit,
        });
    }
    fs::read(&path).map_err(|e| Error::io(&path, e))
}

/// The SHA-256 of `bytes` as 64 lowercase hex digits: the revision of a file.
pub fn sha256_hex(bytes: &[u8]) -> String {
    basa_core::ops::hex(&Sha256::digest(bytes))
}

/// The bytes of the file at `path` when it holds at most `limit`, else `None`.
pub(crate) fn read_limited(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > limit {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    // A file that grew since the size was read is still cut at the limit.
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;

    fn sparse(dir: &TempDir, name: &str, size: u64) {
        File::create(dir.path().join(name))
            .unwrap()
            .set_len(size)
            .unwrap();
    }

    #[test]
    fn the_cap_is_32_mib_inclusive_and_an_oversize_file_is_not_read() {
        let dir = TempDir::new("read-cap");
        let cap = MAX_SCAN_BYTES as u64;
        sparse(&dir, "at.bin", cap);
        sparse(&dir, "over.bin", cap + 1);
        sparse(&dir, "huge.bin", 100 << 20);
        assert_eq!(read_file(dir.path(), "at.bin").unwrap().len() as u64, cap);
        for (name, size) in [("over.bin", cap + 1), ("huge.bin", 100 << 20)] {
            match read_file(dir.path(), name) {
                Err(Error::TooLarge {
                    path,
                    size: found,
                    limit,
                }) => {
                    assert_eq!((path.as_str(), found, limit), (name, size, cap));
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_file_comes_back_byte_for_byte_and_the_failures_have_their_shapes() {
        let dir = TempDir::new("read-shapes");
        let bytes = b"\xef\xbb\xbf---\r\nid: x\r\n---\r\n\xff no newline";
        dir.write("a.md", bytes);
        dir.write("d/inner.md", b"i");
        assert_eq!(read_file(dir.path(), "a.md").unwrap(), bytes);
        assert!(matches!(
            read_file(dir.path(), "d"),
            Err(Error::Invalid { reason: "not a regular file", path }) if path == "d"
        ));
        assert!(matches!(
            read_file(dir.path(), "missing.md"),
            Err(Error::Io { path, source })
                if path == dir.path().join("missing.md") && source.kind() == io::ErrorKind::NotFound
        ));
        // below a file: Windows answers that the path is not found
        let below_a_file = if cfg!(windows) {
            io::ErrorKind::NotFound
        } else {
            io::ErrorKind::NotADirectory
        };
        assert!(matches!(
            read_file(dir.path(), "a.md/x"),
            Err(Error::Io { source, .. }) if source.kind() == below_a_file
        ));
        assert!(matches!(
            read_file(dir.path(), "../x"),
            Err(Error::Invalid { .. })
        ));
        assert!(matches!(
            read_file(dir.path(), ""),
            Err(Error::Invalid { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_followed_inside_the_vault_and_refused_outside() {
        let dir = TempDir::new("read-links");
        dir.write("v/a.md", b"hi");
        dir.write("out/secret", b"s");
        let (vault, out) = (dir.path().join("v"), dir.path().join("out"));
        std::os::unix::fs::symlink("a.md", vault.join("in.md")).unwrap();
        std::os::unix::fs::symlink(out.join("secret"), vault.join("leak.md")).unwrap();
        assert_eq!(read_file(&vault, "in.md").unwrap(), b"hi");
        assert!(matches!(
            read_file(&vault, "leak.md"),
            Err(Error::Outside { .. })
        ));
    }

    #[test]
    fn sha256_is_lowercase_hex() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn read_limited_keeps_a_file_up_to_the_limit() {
        let dir = TempDir::new("read-limited");
        dir.write("ten", b"0123456789");
        dir.write("empty", b"");
        let size = |name: &str, limit| {
            read_limited(&dir.path().join(name), limit)
                .unwrap()
                .map(|bytes| bytes.len())
        };
        assert_eq!(size("ten", 10), Some(10));
        assert_eq!(size("ten", 11), Some(10));
        assert_eq!(size("ten", 9), None);
        assert_eq!(size("ten", 0), None);
        assert_eq!(size("empty", 0), Some(0));
        let missing = read_limited(&dir.path().join("nope"), 5).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        #[cfg(unix)]
        {
            dir.write("d/x", b"x");
            assert!(read_limited(&dir.path().join("d"), 1 << 20).is_err());
        }
    }
}
