//! What the hub reads from the operating system's file metadata and paths, with one implementation for Unix and one for
//! Windows, so the rest of the hub never names either.

use std::ffi::{OsStr, OsString};
use std::fs::Metadata;

/// The bytes of a file name. A Windows name is UTF-16; a half of a surrogate pair that has no other half cannot be
/// written to git, so it reads as U+FFFD.
#[cfg(unix)]
pub(super) fn name_bytes(name: &OsStr) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(name).to_vec()
}

#[cfg(windows)]
pub(super) fn name_bytes(name: &OsStr) -> Vec<u8> {
    name.to_string_lossy().into_owned().into_bytes()
}

/// A command-line argument made of `bytes` (a git pathspec).
#[cfg(unix)]
pub(super) fn arg_from_bytes(bytes: Vec<u8>) -> OsString {
    std::os::unix::ffi::OsStringExt::from_vec(bytes)
}

#[cfg(windows)]
pub(super) fn arg_from_bytes(bytes: Vec<u8>) -> OsString {
    OsString::from(String::from_utf8_lossy(&bytes).into_owned())
}

/// Nanoseconds since 1970-01-01 of the file's last modification.
#[cfg(unix)]
pub(super) fn mtime_ns(meta: &Metadata) -> i128 {
    use std::os::unix::fs::MetadataExt;
    i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec())
}

#[cfg(windows)]
pub(super) fn mtime_ns(meta: &Metadata) -> i128 {
    use std::os::windows::fs::MetadataExt;
    filetime_ns(meta.last_write_time())
}

/// Nanoseconds since 1970-01-01 of the file's last status change (Unix) or creation (Windows, which keeps no change
/// time; a replaced file is a new file, so its creation time moves).
#[cfg(unix)]
pub(super) fn ctime_ns(meta: &Metadata) -> i128 {
    use std::os::unix::fs::MetadataExt;
    i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec())
}

#[cfg(windows)]
pub(super) fn ctime_ns(meta: &Metadata) -> i128 {
    use std::os::windows::fs::MetadataExt;
    filetime_ns(meta.creation_time())
}

/// A Windows `FILETIME` (100 ns ticks since 1601-01-01) as nanoseconds since 1970-01-01.
#[cfg(windows)]
fn filetime_ns(ticks: u64) -> i128 {
    const TICKS_1601_TO_1970: i128 = 116_444_736_000_000_000;
    (i128::from(ticks) - TICKS_1601_TO_1970) * 100
}

/// What tells two files apart when a write is a rename of a new file over the old one: the inode on Unix, the creation
/// time of the file (which a rename keeps) on Windows, where `std` does not give the file index. Callers pair it with
/// the modification time and the length.
#[cfg(unix)]
pub(super) fn file_identity(meta: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(meta)
}

#[cfg(windows)]
pub(super) fn file_identity(meta: &Metadata) -> u64 {
    std::os::windows::fs::MetadataExt::creation_time(meta)
}
