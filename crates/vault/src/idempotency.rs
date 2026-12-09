//! Stored replies of writes that carried an `idempotency_key`:
//! `<state dir>/idempotency/<writer>/<sha256 of the key>.json`. A repeat of the key with the same
//! arguments is answered from the entry and writes nothing. Entries are kept 7 days and at most
//! 10,000, pruned with the journal's daily maintenance.

use crate::journal::RETENTION_DAYS;
use crate::ops;
use basa_core::ops::revision_of;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

const DIR: &str = "idempotency";
/// The most entries kept; the oldest go first.
pub const MAX_ENTRIES: usize = 10_000;

/// What a key stands for: the hash of the arguments it was first used with and the reply it got.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub key: String,
    pub args_hash: String,
    pub reply: Value,
    /// Unix ms of the write.
    pub t: u64,
}

fn relative(writer: &str, key: &str) -> String {
    format!("{DIR}/{writer}/{}.json", revision_of(key.as_bytes()))
}

fn retention() -> Duration {
    Duration::from_secs(RETENTION_DAYS * 86_400)
}

/// The entry of `writer`'s `key`, `None` when there is none or it is older than the retention.
/// A file that cannot be read or parsed is an error: a repeat must not write again because the
/// entry could not be read.
pub fn lookup(state_dir: &Path, writer: &str, key: &str) -> io::Result<Option<Entry>> {
    let path = state_dir.join(relative(writer, key));
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let entry: Entry = serde_json::from_slice(&bytes).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} cannot be read: {error}", path.display()),
        )
    })?;
    let now = crate::journal::unix_ms();
    if now.saturating_sub(entry.t) > retention().as_millis() as u64 || entry.key != key {
        return Ok(None);
    }
    Ok(Some(entry))
}

/// Writes `entry` for `writer`, atomically.
pub fn store(state_dir: &Path, writer: &str, entry: &Entry) -> io::Result<()> {
    let bytes = serde_json::to_vec(entry).map_err(io::Error::other)?;
    ops::write_atomic(state_dir, &relative(writer, &entry.key), &bytes)
}

/// Deletes the entries older than the retention, then the oldest ones beyond `MAX_ENTRIES`.
pub fn prune(state_dir: &Path) -> io::Result<()> {
    let root = state_dir.join(DIR);
    let writers = match fs::read_dir(&root) {
        Ok(writers) => writers,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let now = SystemTime::now();
    let mut kept = Vec::new();
    for writer in writers {
        let writer = writer?;
        if !writer.file_type()?.is_dir() {
            continue;
        }
        for file in fs::read_dir(writer.path())? {
            let file = file?;
            let modified = file.metadata()?.modified().unwrap_or(now);
            if now.duration_since(modified).unwrap_or_default() > retention() {
                fs::remove_file(file.path())?;
            } else {
                kept.push((modified, file.path()));
            }
        }
    }
    if kept.len() > MAX_ENTRIES {
        kept.sort();
        for (_, path) in &kept[..kept.len() - MAX_ENTRIES] {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base_store::test_dir::TempDir;
    use serde_json::json;

    fn entry(key: &str, t: u64) -> Entry {
        Entry {
            key: key.into(),
            args_hash: "h".into(),
            reply: json!({ "outcome": "applied" }),
            t,
        }
    }

    #[test]
    fn an_entry_is_found_by_writer_and_key_only() {
        let dir = TempDir::new("idem-lookup");
        let now = crate::journal::unix_ms();
        store(dir.path(), "claude", &entry("app:1:2", now)).unwrap();
        assert_eq!(
            lookup(dir.path(), "claude", "app:1:2").unwrap(),
            Some(entry("app:1:2", now))
        );
        assert_eq!(lookup(dir.path(), "chatgpt", "app:1:2").unwrap(), None);
        assert_eq!(lookup(dir.path(), "claude", "app:1:3").unwrap(), None);
    }

    #[test]
    fn an_entry_older_than_seven_days_is_not_a_repeat() {
        let dir = TempDir::new("idem-old");
        let old = crate::journal::unix_ms() - 8 * 86_400_000;
        store(dir.path(), "claude", &entry("k", old)).unwrap();
        assert_eq!(lookup(dir.path(), "claude", "k").unwrap(), None);
    }

    #[test]
    fn an_unreadable_entry_is_an_error_and_never_a_miss() {
        let dir = TempDir::new("idem-bad");
        let rel = relative("claude", "k");
        ops::write_atomic(dir.path(), &rel, b"{ not json").unwrap();
        assert!(lookup(dir.path(), "claude", "k").is_err());
    }
}
