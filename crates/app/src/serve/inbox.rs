//! The hub's Inbox read state: one map in `<hub state>/sync/inbox.json`, kept apart from the vault, the manifest and the
//! vault mutex. A request merges into it per key and never replaces it (`basa_sync::inbox`); it does not raise `seq`, and
//! the git worker is not told.
//!
//! The map is held in memory with the bytes it is served as. A read never writes: entries that have expired are left out
//! of what is served at once, and the file follows with the next merge that changes the map. A merge copies the map only
//! when an entry wins.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use axum::body::Bytes;
use basa_sync::inbox::{Entry, Inbox, Refusal};
use basa_vault::journal::unix_ms;

use super::files::{sha256_hex, write_atomic};

/// The map as it is served: its bytes and the `ETag` that names them.
#[derive(Clone)]
pub struct Served {
    pub body: Bytes,
    pub etag: String,
}

impl Served {
    fn of(inbox: &Inbox) -> Served {
        let body = inbox.to_bytes();
        let etag = format!("\"{}\"", sha256_hex(&body));
        Served {
            body: Bytes::from(body),
            etag,
        }
    }
}

pub enum MergeError {
    Refused(Refusal),
    Io(io::Error),
}

struct Held {
    inbox: Inbox,
    served: Served,
    /// When the first entry of `inbox` expires.
    next_expiry: Option<u64>,
}

impl Held {
    fn new(inbox: Inbox) -> Held {
        Held {
            served: Served::of(&inbox),
            next_expiry: inbox.next_expiry(),
            inbox,
        }
    }

    /// What is served at `now_ms`: the same bytes until an entry expires, then the map without the expired ones, in
    /// memory only.
    fn view(&mut self, now_ms: u64) -> Served {
        if self.next_expiry.is_some_and(|at| now_ms >= at) {
            self.inbox.prune(now_ms);
            *self = Held::new(std::mem::take(&mut self.inbox));
        }
        self.served.clone()
    }
}

pub struct InboxFile {
    path: PathBuf,
    held: Mutex<Held>,
}

impl InboxFile {
    /// The file at `path`, or an empty map when there is none. A file that cannot be read or has a version this hub does
    /// not know does not stop the hub: it is moved aside as `inbox.json.corrupt-<ms>` and the hub starts with an empty
    /// map, which the devices fill again from their own copies. A number beyond what is accepted heals on the way in
    /// (`Inbox::parse`).
    pub fn open(path: PathBuf) -> InboxFile {
        let inbox = match fs::read(&path) {
            Ok(bytes) => Inbox::parse(&bytes).unwrap_or_else(|reason| {
                set_aside(&path, &reason);
                Inbox::default()
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Inbox::default(),
            Err(e) => {
                set_aside(&path, &e.to_string());
                Inbox::default()
            }
        };
        InboxFile {
            path,
            held: Mutex::new(Held::new(inbox)),
        }
    }

    /// The map without its expired entries. Writes nothing.
    pub fn read(&self, now_ms: u64) -> Served {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .view(now_ms)
    }

    /// Merges `entries`; the map after the merge. The map is copied, written and then held only when an entry wins: a
    /// write that fails leaves the map as it was.
    pub fn merge(
        &self,
        entries: &BTreeMap<String, Entry>,
        now_ms: u64,
    ) -> Result<Served, MergeError> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let current = held.view(now_ms);
        let winners = held
            .inbox
            .winners(entries, now_ms)
            .map_err(MergeError::Refused)?;
        if winners.is_empty() {
            return Ok(current);
        }
        let mut next = held.inbox.clone();
        next.apply(winners);
        let next = Held::new(next);
        write_atomic(&self.path, &next.served.body).map_err(MergeError::Io)?;
        *held = next;
        Ok(held.served.clone())
    }
}

/// Moves a file the hub cannot use out of the way, and says so.
fn set_aside(path: &std::path::Path, reason: &str) {
    let aside = path.with_file_name(format!(
        "{}.corrupt-{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("inbox.json"),
        unix_ms()
    ));
    match fs::rename(path, &aside) {
        Ok(()) => eprintln!(
            "basa serve: {} cannot be used ({reason}); it was moved to {} and the Inbox state starts empty, to be filled \
             again from the devices",
            path.display(),
            aside.display()
        ),
        Err(e) => eprintln!(
            "basa serve: {} cannot be used ({reason}) and could not be moved aside ({e}); the Inbox state starts empty and \
             the next change replaces the file",
            path.display()
        ),
    }
}
