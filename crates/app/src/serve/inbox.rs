//! The hub's Inbox read state: one map in `<hub state>/sync/inbox.json`, kept apart from the vault, the manifest and the
//! vault mutex. A request merges into it per key and never replaces it (`basa_sync::inbox`); it does not raise `seq`, and
//! the git worker is not told.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use basa_sync::inbox::{Entry, Inbox, Refusal};
use std::collections::BTreeMap;

use super::files::{sha256_hex, write_atomic};

/// The map as it is served: its bytes and the `ETag` that names them.
#[derive(Clone)]
pub struct Served {
    pub body: Vec<u8>,
    pub etag: String,
}

impl Served {
    fn of(inbox: &Inbox) -> Served {
        let body = inbox.to_bytes();
        let etag = format!("\"{}\"", sha256_hex(&body));
        Served { body, etag }
    }
}

pub enum MergeError {
    Refused(Refusal),
    Io(io::Error),
}

pub struct InboxFile {
    path: PathBuf,
    held: Mutex<(Inbox, Served)>,
}

impl InboxFile {
    /// The file at `path`, or an empty map when there is none. A file that cannot be read is an error: the hub does not
    /// start over an empty map, which would unread everything on every device.
    pub fn open(path: PathBuf) -> Result<InboxFile, String> {
        let inbox = match fs::read(&path) {
            Ok(bytes) => Inbox::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Inbox::default(),
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        let served = Served::of(&inbox);
        Ok(InboxFile {
            path,
            held: Mutex::new((inbox, served)),
        })
    }

    /// The map without its expired entries; the file follows when any went.
    pub fn read(&self, now_ms: u64) -> io::Result<Served> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = held.0.clone();
        if next.prune(now_ms) {
            self.store(&mut held, next)?;
        }
        Ok(held.1.clone())
    }

    /// Merges `entries`; the map after the merge.
    pub fn merge(
        &self,
        entries: &BTreeMap<String, Entry>,
        now_ms: u64,
    ) -> Result<Served, MergeError> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = held.0.clone();
        next.prune(now_ms);
        next.merge(entries, now_ms).map_err(MergeError::Refused)?;
        if next != held.0 {
            self.store(&mut held, next).map_err(MergeError::Io)?;
        }
        Ok(held.1.clone())
    }

    /// Writes `next`, and only then holds it: a write that fails leaves the map as it was.
    fn store(&self, held: &mut (Inbox, Served), next: Inbox) -> io::Result<()> {
        let served = Served::of(&next);
        write_atomic(&self.path, &served.body)?;
        *held = (next, served);
        Ok(())
    }
}
