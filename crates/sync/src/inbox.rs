//! The Inbox's read state: which agent changes the person has read, un-read or cleared, kept on the hub so that every
//! device shows the same state.
//!
//! One map, `{key: {s, l, ms}}`, lives on the hub (`<hub state>/sync/inbox.json`) and in a copy on each device
//! (`<state>/inbox-state.json`). A key is `<page id>@<revision>`, the change an agent's write produced: the page id is
//! in the page file and the revision is the hash of the file, so every device that lists the change computes the same
//! key. `s` is the latest action on the key (`read`, `unread` or `cleared`), `l` its Lamport number and `ms` the time
//! of the change (not of the action), which decides when the entry expires.
//!
//! * A device acts by taking `l = lamport + 1` for the keys it changes, where `lamport` is the highest number it has
//!   seen from the hub or written itself, so a later action always has the greater number.
//! * The hub merges per key and never replaces the map: an incoming entry wins only with a strictly greater `l`; on an
//!   equal `l` the stored entry stays. A device that lost its local copy therefore cannot erase what the others hold.
//!   The hub's `lamport` rises only with an entry it stores, never with one it drops, and it refuses an `l` more than
//!   [`MAX_LEAD`] above its own `lamport` (or above [`ACCEPT_LAMPORT`]): one request cannot push the counter out of
//!   reach of every later action.
//! * A device takes the hub's entry for a key unless its own has a greater `l`, and sends the entries the hub lacks or
//!   holds with a lower `l`. Entries imported from an older store carry `l = 0`, so any later action beats them. It
//!   ignores a counter or an entry beyond [`ACCEPT_LAMPORT`].
//! * An entry expires [`EXPIRY_MS`] after its `ms`, on the hub and on the devices alike ([`expired`]): a change stays
//!   listed for seven days after a device adopted it, and the hub names an agent's revision only while its own seven-day
//!   journal knows it, so no device lists a change for longer than about 16 days after `ms`. Nothing prunes earlier,
//!   because pruning on one side before the other would turn a read change unread again.
//! * Past [`MAX_ENTRIES`] the entries with the oldest `ms` go first, so the map keeps the most recent changes and no
//!   request is refused for being full.
//!
//! A stored map is healed when it is read ([`Inbox::parse`]): entries beyond [`ACCEPT_LAMPORT`] are dropped and a counter
//! beyond it falls back to the highest `l` kept. Deleting the hub's `inbox.json` (with the hub stopped) and a device's
//! `inbox-state.json` is the other way out: every change is unread again, and nothing else is lost.
//!
//! The exchange ([`Store::sync`]) uses the two inbox routes of [`Transport`] and runs apart from a sync cycle. A hub
//! without the routes answers `404`, which means "unsupported": the device keeps its local state.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use basa_core::page_file::is_valid_id;
use serde::{Deserialize, Serialize};

use crate::transport::{Transport, TransportError};

/// The version both the hub file and the device file carry.
pub const VERSION: u32 = 1;
/// The device's copy, in the local state directory (FORMAT ST-2).
pub const FILE: &str = "inbox-state.json";
const DAY_MS: u64 = 86_400_000;
/// An entry expires this long after the time of its change.
pub const EXPIRY_MS: u64 = 30 * DAY_MS;
/// The most entries a map holds; the oldest by `ms` go first.
pub const MAX_ENTRIES: usize = 20_000;
/// The most entries one `POST /v1/inbox` carries; a device sends more in several requests.
pub const MAX_REQUEST_ENTRIES: usize = 4_000;
/// The largest request body the hub reads: `MAX_REQUEST_ENTRIES` entries with the longest keys take about 800 KiB.
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
/// The hard cap of a Lamport number: a JSON number every client reads exactly (`2^53`). It is far above
/// [`ACCEPT_LAMPORT`], so a device's next action never reaches it.
pub const MAX_LAMPORT: u64 = 1 << 53;
/// The largest `l` (and `lamport`) the hub stores and a device adopts.
pub const ACCEPT_LAMPORT: u64 = 1 << 52;
/// How far above its own `lamport` the hub accepts an `l`: more than the actions one device takes between two exchanges.
pub const MAX_LEAD: u64 = 1 << 20;
/// An entry whose change is dated further ahead than this is refused (a clock that is a day wrong is not).
const MAX_AHEAD_MS: u64 = DAY_MS;
/// How much of a key an error message repeats.
const KEY_SHOWN: usize = 80;

/// What the person last did with a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Read,
    Unread,
    /// Cleared from the Inbox: hidden, and counted as read.
    Cleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub s: Action,
    pub l: u64,
    /// Unix ms of the change the key names.
    pub ms: u64,
}

/// A key's shape: `<page id>@<64 lowercase hex characters>`.
pub fn valid_key(key: &str) -> bool {
    key.split_once('@').is_some_and(|(page, revision)| {
        is_valid_id(page)
            && revision.len() == 64
            && revision
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// Whether `entry` is past its time at `now_ms`. The hub and the devices call this and nothing else to decide.
pub fn expired(entry: &Entry, now_ms: u64) -> bool {
    now_ms >= entry.ms.saturating_add(EXPIRY_MS)
}

/// Why a request or a mark was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A key, a number or a date that is not allowed.
    Invalid(String),
    /// The request holds more than [`MAX_REQUEST_ENTRIES`].
    TooMany,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Invalid(message) => f.write_str(message),
            Refusal::TooMany => f.write_str("there are too many Inbox entries in the request"),
        }
    }
}

/// `key`, cut to [`KEY_SHOWN`] characters, for a message.
fn shown(key: &str) -> String {
    match key.char_indices().nth(KEY_SHOWN) {
        Some((end, _)) => format!("{}…", &key[..end]),
        None => key.to_owned(),
    }
}

/// `entry` under `key` is allowed when its `l` is at most `max_l`.
fn check_entry(key: &str, entry: &Entry, now_ms: u64, max_l: u64) -> Result<(), Refusal> {
    if !valid_key(key) {
        return Err(Refusal::Invalid(format!(
            "{:?} is not an Inbox key: <page id>@<64 hex characters>",
            shown(key)
        )));
    }
    if entry.l > max_l {
        return Err(Refusal::Invalid(format!(
            "{}: l {} is more than {max_l}, the most that is accepted now",
            shown(key),
            entry.l
        )));
    }
    if entry.ms > now_ms.saturating_add(MAX_AHEAD_MS) {
        return Err(Refusal::Invalid(format!(
            "{}: ms is more than a day ahead",
            shown(key)
        )));
    }
    Ok(())
}

/// The map, on the hub or on a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inbox {
    pub version: u32,
    /// The highest `l` this side has stored or written, kept when entries expire.
    pub lamport: u64,
    pub entries: BTreeMap<String, Entry>,
}

impl Default for Inbox {
    fn default() -> Self {
        Inbox {
            version: VERSION,
            lamport: 0,
            entries: BTreeMap::new(),
        }
    }
}

impl Inbox {
    /// Parses a stored or received map: the version must be [`VERSION`]. Entries beyond [`ACCEPT_LAMPORT`] are dropped,
    /// and a counter beyond it becomes the highest `l` left (a map poisoned by an impossible number heals here). Keys
    /// and dates are not checked here; the hub checks what it receives (`winners`) and a device skips what it cannot
    /// use (`adopt`).
    pub fn parse(bytes: &[u8]) -> Result<Inbox, String> {
        let mut inbox: Inbox = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if inbox.version != VERSION {
            return Err(format!(
                "version {} is not supported (this is version {VERSION})",
                inbox.version
            ));
        }
        inbox.entries.retain(|_, entry| entry.l <= ACCEPT_LAMPORT);
        if inbox.lamport > ACCEPT_LAMPORT {
            inbox.lamport = inbox.entries.values().map(|e| e.l).max().unwrap_or(0);
        }
        Ok(inbox)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a map of text keys serializes")
    }

    /// Whether an entry is expired at `now_ms`.
    pub fn has_expired(&self, now_ms: u64) -> bool {
        self.entries.values().any(|entry| expired(entry, now_ms))
    }

    /// The time at which the first entry expires; `None` for an empty map.
    pub fn next_expiry(&self) -> Option<u64> {
        self.entries
            .values()
            .map(|entry| entry.ms.saturating_add(EXPIRY_MS))
            .min()
    }

    /// Drops the expired entries. Returns whether any went.
    pub fn prune(&mut self, now_ms: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|_, entry| !expired(entry, now_ms));
        self.entries.len() != before
    }

    /// Drops the entries with the oldest `ms` while there are more than [`MAX_ENTRIES`]. Returns whether any went.
    fn trim(&mut self) -> bool {
        let excess = self.entries.len().saturating_sub(MAX_ENTRIES);
        if excess == 0 {
            return false;
        }
        let mut order: Vec<(u64, &String)> = self.entries.iter().map(|(k, e)| (e.ms, k)).collect();
        order.sort_unstable();
        let doomed: Vec<String> = order
            .into_iter()
            .take(excess)
            .map(|(_, key)| key.clone())
            .collect();
        for key in doomed {
            self.entries.remove(&key);
        }
        true
    }

    /// The entries of `incoming` that would win on the hub, after the whole request is checked: the request is refused
    /// when it holds too many entries or one that is not valid or whose `l` leads the hub's `lamport` by more than
    /// [`MAX_LEAD`] (or passes [`ACCEPT_LAMPORT`]). An entry wins only when its `l` is strictly greater than the stored
    /// one (or none is stored, or the stored one is expired); an expired entry never wins. Changes nothing.
    pub fn winners(
        &self,
        incoming: &BTreeMap<String, Entry>,
        now_ms: u64,
    ) -> Result<Vec<(String, Entry)>, Refusal> {
        if incoming.len() > MAX_REQUEST_ENTRIES {
            return Err(Refusal::TooMany);
        }
        let limit = self.lamport.saturating_add(MAX_LEAD).min(ACCEPT_LAMPORT);
        for (key, entry) in incoming {
            check_entry(key, entry, now_ms, limit)?;
        }
        Ok(incoming
            .iter()
            .filter(|(key, entry)| {
                !expired(entry, now_ms)
                    && self
                        .entries
                        .get(*key)
                        .filter(|stored| !expired(stored, now_ms))
                        .is_none_or(|stored| entry.l > stored.l)
            })
            .map(|(key, entry)| (key.clone(), *entry))
            .collect())
    }

    /// Stores the `winners` of [`Inbox::winners`]; `lamport` rises with them and with nothing else.
    pub fn apply(&mut self, winners: Vec<(String, Entry)>) {
        for (key, entry) in winners {
            self.lamport = self.lamport.max(entry.l);
            self.entries.insert(key, entry);
        }
        self.trim();
    }

    /// The hub's merge of a request (`winners`, then `apply`). Returns whether any entry won.
    pub fn merge(
        &mut self,
        incoming: &BTreeMap<String, Entry>,
        now_ms: u64,
    ) -> Result<bool, Refusal> {
        let winners = self.winners(incoming, now_ms)?;
        if winners.is_empty() {
            return Ok(false);
        }
        self.apply(winners);
        Ok(true)
    }

    /// A device takes the hub's map: for each key the hub's entry, unless this side's has a greater `l`. Entries that
    /// are expired, not valid or beyond [`ACCEPT_LAMPORT`] are skipped, as is a counter beyond it, and this side's expired
    /// entries go. Returns whether an entry changed.
    pub fn adopt(&mut self, hub: &Inbox, now_ms: u64) -> bool {
        let mut changed = self.prune(now_ms);
        if hub.lamport <= ACCEPT_LAMPORT {
            self.lamport = self.lamport.max(hub.lamport);
        }
        for (key, entry) in &hub.entries {
            if expired(entry, now_ms) || check_entry(key, entry, now_ms, ACCEPT_LAMPORT).is_err() {
                continue;
            }
            self.lamport = self.lamport.max(entry.l);
            if self.entries.get(key).is_none_or(|own| entry.l >= own.l)
                && self.entries.get(key) != Some(entry)
            {
                self.entries.insert(key.clone(), *entry);
                changed = true;
            }
        }
        self.trim() || changed
    }

    /// The entries to send to `hub`: those it lacks and those this side holds with a greater `l`.
    pub fn newer_than(&self, hub: &Inbox, now_ms: u64) -> BTreeMap<String, Entry> {
        self.entries
            .iter()
            .filter(|(key, entry)| {
                !expired(entry, now_ms)
                    && hub
                        .entries
                        .get(*key)
                        .is_none_or(|theirs| entry.l > theirs.l)
            })
            .map(|(key, entry)| (key.clone(), *entry))
            .collect()
    }

    /// The person's action on `changes` (key and time of the change): one new `l` for all of them.
    pub fn act(
        &mut self,
        changes: &[(String, u64)],
        action: Action,
        now_ms: u64,
    ) -> Result<(), Refusal> {
        let l = self.lamport.saturating_add(1);
        let mut next = self.clone();
        next.prune(now_ms);
        for (key, ms) in changes {
            let entry = Entry {
                s: action,
                l,
                ms: (*ms).min(now_ms),
            };
            check_entry(key, &entry, now_ms, MAX_LAMPORT)?;
            next.entries.insert(key.clone(), entry);
        }
        next.trim();
        next.lamport = l;
        *self = next;
        Ok(())
    }
}

/// Why a store operation failed.
#[derive(Debug)]
pub enum InboxError {
    Refused(Refusal),
    /// The device file could not be read, parsed or written.
    Io(String),
    Transport(TransportError),
}

impl fmt::Display for InboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InboxError::Refused(refusal) => refusal.fmt(f),
            InboxError::Io(message) => f.write_str(message),
            InboxError::Transport(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for InboxError {}

impl From<Refusal> for InboxError {
    fn from(refusal: Refusal) -> Self {
        InboxError::Refused(refusal)
    }
}

impl From<TransportError> for InboxError {
    fn from(error: TransportError) -> Self {
        InboxError::Transport(error)
    }
}

/// The hub's map as an answer carried it, with the `ETag` that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    pub inbox: Inbox,
    pub etag: Option<String>,
}

/// What [`exchange`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Exchanged {
    /// The hub has no inbox routes (it answered `404`): nothing is shared, and the local state stands.
    Unsupported,
    /// The hub's map after this device's entries were sent.
    Hub(Fetched),
}

/// One round with the hub: `GET` (with the `ETag` of `known`, the map the last round ended with, so that an unchanged
/// map is not sent again), then `POST` of what the hub lacks or holds older (in as many requests as the limit needs).
/// Reads and writes no local file.
pub fn exchange(
    transport: &impl Transport,
    local: &Inbox,
    known: Option<&Fetched>,
    now_ms: u64,
) -> Result<Exchanged, TransportError> {
    let validator = known.and_then(|known| known.etag.as_deref());
    let mut hub = match transport.inbox(validator) {
        Ok(Some(fetched)) => fetched,
        Ok(None) => known.cloned().ok_or_else(|| {
            TransportError::Protocol("the hub answered 304 to a request without a validator".into())
        })?,
        Err(TransportError::Status { status: 404, .. }) => return Ok(Exchanged::Unsupported),
        Err(error) => return Err(error),
    };
    let pending: Vec<(String, Entry)> = local.newer_than(&hub.inbox, now_ms).into_iter().collect();
    for chunk in pending.chunks(MAX_REQUEST_ENTRIES) {
        hub = transport.inbox_merge(&chunk.iter().cloned().collect())?;
    }
    Ok(Exchanged::Hub(hub))
}

/// The device's copy of the map and the one lock around its read-modify-write. Nothing here holds the lock across a
/// request.
pub struct Store {
    dir: PathBuf,
    turn: Mutex<()>,
    /// The hub's map as the last exchange ended with it, in memory only.
    known: Mutex<Option<Fetched>>,
}

impl Store {
    /// A store whose file is `<dir>/inbox-state.json`, `dir` being the vault's local state directory.
    pub fn new(dir: &Path) -> Store {
        Store {
            dir: dir.to_path_buf(),
            turn: Mutex::new(()),
            known: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read(&self) -> Result<Option<Inbox>, InboxError> {
        let path = self.dir.join(FILE);
        match fs::read(&path) {
            Ok(bytes) => Inbox::parse(&bytes)
                .map(Some)
                .map_err(|e| InboxError::Io(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(InboxError::Io(format!("{}: {e}", path.display()))),
        }
    }

    fn write(&self, inbox: &Inbox) -> Result<(), InboxError> {
        fs::create_dir_all(&self.dir)
            .and_then(|()| crate::state::write_atomic(&self.dir.join(FILE), &inbox.to_bytes()))
            .map_err(|e| InboxError::Io(format!("{}: {e}", self.dir.join(FILE).display())))
    }

    /// The map as the device holds it, without its expired entries.
    pub fn load(&self, now_ms: u64) -> Result<Inbox, InboxError> {
        let _turn = self.lock();
        let mut inbox = self.read()?.unwrap_or_default();
        inbox.prune(now_ms);
        Ok(inbox)
    }

    /// The person's action on `changes`, under the lock, on the file as it is now.
    pub fn act(
        &self,
        changes: &[(String, u64)],
        action: Action,
        now_ms: u64,
    ) -> Result<(), InboxError> {
        let _turn = self.lock();
        let mut inbox = self.read()?.unwrap_or_default();
        inbox.act(changes, action, now_ms)?;
        self.write(&inbox)
    }

    /// Takes an older store's state in once: only while this device has no file. The entries carry `l = 0`, so any later
    /// action on any device beats them, and the file is written before the caller removes the older state. Returns
    /// whether it imported.
    pub fn import(
        &self,
        entries: &[(String, Action, u64)],
        now_ms: u64,
    ) -> Result<bool, InboxError> {
        let _turn = self.lock();
        if self.read()?.is_some() {
            return Ok(false);
        }
        let mut inbox = Inbox::default();
        for (key, action, ms) in entries {
            let entry = Entry {
                s: *action,
                l: 0,
                ms: (*ms).min(now_ms),
            };
            check_entry(key, &entry, now_ms, 0)?;
            if !expired(&entry, now_ms) {
                inbox.entries.insert(key.clone(), entry);
            }
        }
        inbox.trim();
        self.write(&inbox)?;
        Ok(true)
    }

    /// One exchange with the hub, then the hub's map is merged into the file as it is after the reply (an action taken
    /// meanwhile is kept: it has the greater `l`). Returns whether an entry changed. A hub without the routes changes
    /// nothing.
    pub fn sync(&self, transport: &impl Transport, now_ms: u64) -> Result<bool, InboxError> {
        let local = self.load(now_ms)?;
        let known = self
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let outcome = exchange(transport, &local, known.as_ref(), now_ms)?;
        let mut held = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let Exchanged::Hub(hub) = outcome else {
            *held = None;
            return Ok(false);
        };
        *held = hub.etag.is_some().then(|| hub.clone());
        drop(held);
        let _turn = self.lock();
        let mut inbox = self.read()?.unwrap_or_default();
        let before = inbox.clone();
        let changed = inbox.adopt(&hub.inbox, now_ms);
        if inbox != before {
            self.write(&inbox)?;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const NOW: u64 = 1_800_000_000_000;

    fn key(page: &str, digit: char) -> String {
        format!("{page}@{}", digit.to_string().repeat(64))
    }

    fn entry(s: Action, l: u64, ms: u64) -> Entry {
        Entry { s, l, ms }
    }

    fn map(entries: &[(&str, Entry)]) -> BTreeMap<String, Entry> {
        entries.iter().map(|(k, e)| ((*k).to_owned(), *e)).collect()
    }

    #[test]
    fn a_key_is_a_page_id_and_a_lowercase_revision() {
        assert!(valid_key(&key("page-1_A", 'a')));
        for bad in [
            "page@abc".to_owned(),
            format!("@{}", "a".repeat(64)),
            format!("page@{}", "A".repeat(64)),
            format!("page@{}", "a".repeat(63)),
            format!("pa ge@{}", "a".repeat(64)),
            format!("page@{}@x", "a".repeat(64)),
            "removed-1".to_owned(),
        ] {
            assert!(!valid_key(&bad), "{bad}");
        }
    }

    #[test]
    fn the_hub_keeps_the_stored_entry_unless_the_incoming_l_is_greater() {
        let k = key("p", '1');
        let mut hub = Inbox::default();
        let first = entry(Action::Read, 5, NOW);
        assert!(hub.merge(&map(&[(&k, first)]), NOW).unwrap());
        // equal l: the stored entry stays, whatever the incoming says
        let tie = entry(Action::Unread, 5, NOW);
        assert!(!hub.merge(&map(&[(&k, tie)]), NOW).unwrap());
        assert_eq!(hub.entries[&k], first);
        // lower l: refused quietly
        assert!(
            !hub.merge(&map(&[(&k, entry(Action::Unread, 4, NOW))]), NOW)
                .unwrap()
        );
        // greater l: replaces
        let later = entry(Action::Unread, 6, NOW);
        assert!(hub.merge(&map(&[(&k, later)]), NOW).unwrap());
        assert_eq!(hub.entries[&k], later);
        assert_eq!(hub.lamport, 6);
    }

    #[test]
    fn a_request_never_replaces_what_it_does_not_name() {
        // a device that lost its local copy sends one entry; the others stay
        let (a, b) = (key("p", '1'), key("p", '2'));
        let mut hub = Inbox::default();
        hub.merge(
            &map(&[
                (&a, entry(Action::Read, 3, NOW)),
                (&b, entry(Action::Cleared, 4, NOW)),
            ]),
            NOW,
        )
        .unwrap();
        hub.merge(&map(&[(&a, entry(Action::Unread, 1, NOW))]), NOW)
            .unwrap();
        assert_eq!(hub.entries[&a].s, Action::Read);
        assert_eq!(hub.entries[&b].s, Action::Cleared);
    }

    #[test]
    fn a_request_with_one_bad_entry_changes_nothing() {
        let good = key("p", '1');
        let mut hub = Inbox::default();
        let request = map(&[
            (&good, entry(Action::Read, 1, NOW)),
            ("not a key", entry(Action::Read, 1, NOW)),
        ]);
        assert!(matches!(hub.merge(&request, NOW), Err(Refusal::Invalid(_))));
        assert_eq!(hub, Inbox::default());
        for bad in [
            entry(Action::Read, MAX_LAMPORT + 1, NOW),
            entry(Action::Read, 1, NOW + 2 * DAY_MS),
        ] {
            assert!(matches!(
                hub.merge(&map(&[(&good, bad)]), NOW),
                Err(Refusal::Invalid(_))
            ));
        }
        assert!(hub.entries.is_empty());
    }

    #[test]
    fn the_hub_refuses_a_request_with_too_many_entries_whole() {
        let mut hub = Inbox::default();
        let many: BTreeMap<String, Entry> = (0..=MAX_REQUEST_ENTRIES)
            .map(|n| {
                (
                    format!("p{n}@{}", "a".repeat(64)),
                    entry(Action::Read, 1, NOW),
                )
            })
            .collect();
        assert_eq!(hub.merge(&many, NOW), Err(Refusal::TooMany));
        assert!(hub.entries.is_empty());
    }

    #[test]
    fn expiry_counts_from_the_change_on_both_sides() {
        let k = key("p", '1');
        let old = entry(Action::Read, 9, NOW - EXPIRY_MS);
        assert!(expired(&old, NOW));
        assert!(!expired(&entry(Action::Read, 9, NOW - EXPIRY_MS + 1), NOW));
        let mut hub = Inbox::default();
        assert!(!hub.merge(&map(&[(&k, old)]), NOW).unwrap());
        assert!(hub.entries.is_empty());

        // a stale loser does not come back when the winner expires first: expiry is the same for both
        let mut device = Inbox::default();
        device.entries.insert(k.clone(), old);
        let mut keep = Inbox::default();
        keep.entries
            .insert(k.clone(), entry(Action::Read, 2, NOW - EXPIRY_MS + 10));
        assert!(device.adopt(&keep, NOW));
        assert_eq!(device.entries[&k].l, 2);
    }

    #[test]
    fn a_device_takes_the_hub_entry_unless_its_own_is_newer() {
        let (a, b, c) = (key("p", '1'), key("p", '2'), key("p", '3'));
        let mut hub = Inbox::default();
        hub.merge(
            &map(&[
                (&a, entry(Action::Read, 7, NOW)),
                (&b, entry(Action::Read, 2, NOW)),
                (&c, entry(Action::Read, 3, NOW)),
            ]),
            NOW,
        )
        .unwrap();
        let mut device = Inbox::default();
        device
            .entries
            .insert(a.clone(), entry(Action::Unread, 3, NOW));
        device
            .entries
            .insert(b.clone(), entry(Action::Unread, 5, NOW));
        assert!(device.adopt(&hub, NOW));
        assert_eq!(device.entries[&a].s, Action::Read, "the hub's l is greater");
        assert_eq!(
            device.entries[&b].s,
            Action::Unread,
            "the device's l is greater"
        );
        assert_eq!(
            device.entries[&c].s,
            Action::Read,
            "an entry the device lacks"
        );
        assert_eq!(device.lamport, 7);
        // adopting again changes nothing
        assert!(!device.adopt(&hub, NOW));
        // what the hub lacks or holds older is what is sent
        let send = device.newer_than(&hub, NOW);
        assert_eq!(send.keys().collect::<Vec<_>>(), vec![&b]);
    }

    #[test]
    fn a_device_skips_what_the_hub_sends_that_it_cannot_use() {
        let good = key("p", '1');
        let mut hub = Inbox::default();
        hub.entries
            .insert(good.clone(), entry(Action::Read, 1, NOW));
        hub.entries
            .insert("garbage".to_owned(), entry(Action::Read, 1, NOW));
        hub.entries
            .insert(key("p", '2'), entry(Action::Read, MAX_LAMPORT + 1, NOW));
        let mut device = Inbox::default();
        assert!(device.adopt(&hub, NOW));
        assert_eq!(device.entries.keys().collect::<Vec<_>>(), vec![&good]);
    }

    #[test]
    fn an_action_takes_a_number_above_everything_seen() {
        let (a, b) = (key("p", '1'), key("p", '2'));
        let mut device = Inbox {
            lamport: 41,
            ..Inbox::default()
        };
        device
            .act(
                &[(a.clone(), NOW - 10), (b.clone(), NOW + 5)],
                Action::Read,
                NOW,
            )
            .unwrap();
        assert_eq!(device.lamport, 42);
        assert_eq!(device.entries[&a], entry(Action::Read, 42, NOW - 10));
        assert_eq!(
            device.entries[&b].ms, NOW,
            "a change is never dated after the action"
        );
        let hub_before = Inbox::default();
        let mut hub = hub_before.clone();
        hub.merge(&device.newer_than(&hub_before, NOW), NOW)
            .unwrap();
        // the later action on the same key wins on the hub
        device
            .act(&[(a.clone(), NOW - 10)], Action::Unread, NOW)
            .unwrap();
        hub.merge(&device.newer_than(&hub, NOW), NOW).unwrap();
        assert_eq!(hub.entries[&a], entry(Action::Unread, 43, NOW - 10));
        assert_eq!(hub.entries[&b].s, Action::Read);
        assert!(
            device
                .act(&[("bad".into(), NOW)], Action::Read, NOW)
                .is_err()
        );
        assert_eq!(device.lamport, 43, "a refused action changes nothing");
    }

    #[test]
    fn two_devices_marking_at_once_both_survive() {
        let (a, b, shared) = (key("p", '1'), key("p", '2'), key("p", '3'));
        let mut hub = Inbox::default();
        let (mut mac, mut linux) = (Inbox::default(), Inbox::default());
        mac.act(
            &[(a.clone(), NOW), (shared.clone(), NOW)],
            Action::Read,
            NOW,
        )
        .unwrap();
        linux
            .act(
                &[(b.clone(), NOW), (shared.clone(), NOW)],
                Action::Cleared,
                NOW,
            )
            .unwrap();
        // both send before either has heard of the other: the same l on `shared`, the first to arrive stays
        hub.merge(&mac.newer_than(&hub.clone(), NOW), NOW).unwrap();
        hub.merge(&linux.newer_than(&hub.clone(), NOW), NOW)
            .unwrap();
        assert_eq!(hub.entries[&a].s, Action::Read);
        assert_eq!(hub.entries[&b].s, Action::Cleared);
        assert_eq!(hub.entries[&shared].s, Action::Read);
        // and every device converges on the hub's choice
        linux.adopt(&hub, NOW);
        mac.adopt(&hub, NOW);
        assert_eq!(linux.entries, mac.entries);
        assert_eq!(linux.entries, hub.entries);
    }

    #[test]
    fn the_store_keeps_an_action_taken_while_a_request_was_out() {
        struct Slow<'a>(&'a Store, Inbox);
        impl Transport for Slow<'_> {
            fn manifest(
                &self,
                _: Option<&str>,
            ) -> Result<Option<crate::protocol::Manifest>, TransportError> {
                unreachable!()
            }
            fn get_blob(&self, _: &str, _: &Path) -> Result<crate::BlobFetch, TransportError> {
                unreachable!()
            }
            fn put_blob(&self, _: &str, _: &Path) -> Result<(), TransportError> {
                unreachable!()
            }
            fn push(
                &self,
                _: &crate::protocol::PushRequest,
            ) -> Result<crate::protocol::PushReply, TransportError> {
                unreachable!()
            }
            fn inbox(&self, _: Option<&str>) -> Result<Option<Fetched>, TransportError> {
                // the person acts while the request is out
                self.0
                    .act(&[(key("p", '2'), NOW)], Action::Read, NOW)
                    .unwrap();
                Ok(Some(Fetched {
                    inbox: self.1.clone(),
                    etag: None,
                }))
            }
            fn inbox_merge(&self, _: &BTreeMap<String, Entry>) -> Result<Fetched, TransportError> {
                unreachable!()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let mut hub = Inbox::default();
        hub.entries
            .insert(key("p", '1'), entry(Action::Read, 1, NOW));
        hub.lamport = 1;
        assert!(store.sync(&Slow(&store, hub), NOW).unwrap());
        let state = store.load(NOW).unwrap();
        assert_eq!(state.entries[&key("p", '1')].s, Action::Read);
        assert_eq!(state.entries[&key("p", '2')].s, Action::Read);
    }

    /// A transport that has only what `Transport` requires: its inbox routes answer as a hub that predates them.
    struct OldHub;
    impl Transport for OldHub {
        fn manifest(
            &self,
            _: Option<&str>,
        ) -> Result<Option<crate::protocol::Manifest>, TransportError> {
            unreachable!()
        }
        fn get_blob(&self, _: &str, _: &Path) -> Result<crate::BlobFetch, TransportError> {
            unreachable!()
        }
        fn put_blob(&self, _: &str, _: &Path) -> Result<(), TransportError> {
            unreachable!()
        }
        fn push(
            &self,
            _: &crate::protocol::PushRequest,
        ) -> Result<crate::protocol::PushReply, TransportError> {
            unreachable!()
        }
    }

    #[test]
    fn a_hub_without_the_routes_leaves_the_local_state_alone() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let k = key("p", '1');
        store.act(&[(k.clone(), NOW)], Action::Read, NOW).unwrap();
        let bytes = fs::read(dir.path().join(FILE)).unwrap();
        assert_eq!(
            exchange(&OldHub, &store.load(NOW).unwrap(), None, NOW).unwrap(),
            Exchanged::Unsupported
        );
        assert!(!store.sync(&OldHub, NOW).unwrap());
        assert_eq!(fs::read(dir.path().join(FILE)).unwrap(), bytes);
        assert_eq!(store.load(NOW).unwrap().entries[&k].s, Action::Read);
    }

    #[test]
    fn any_other_failure_is_an_error_and_changes_nothing() {
        struct Broken;
        impl Transport for Broken {
            fn manifest(
                &self,
                _: Option<&str>,
            ) -> Result<Option<crate::protocol::Manifest>, TransportError> {
                unreachable!()
            }
            fn get_blob(&self, _: &str, _: &Path) -> Result<crate::BlobFetch, TransportError> {
                unreachable!()
            }
            fn put_blob(&self, _: &str, _: &Path) -> Result<(), TransportError> {
                unreachable!()
            }
            fn push(
                &self,
                _: &crate::protocol::PushRequest,
            ) -> Result<crate::protocol::PushReply, TransportError> {
                unreachable!()
            }
            fn inbox(&self, _: Option<&str>) -> Result<Option<Fetched>, TransportError> {
                Err(TransportError::Status {
                    status: 500,
                    message: "down".into(),
                })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        store
            .act(&[(key("p", '1'), NOW)], Action::Read, NOW)
            .unwrap();
        assert!(matches!(
            store.sync(&Broken, NOW),
            Err(InboxError::Transport(TransportError::Status {
                status: 500,
                ..
            }))
        ));
        assert_eq!(store.load(NOW).unwrap().entries.len(), 1);
    }

    #[test]
    fn an_import_happens_once_and_loses_to_every_later_action() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let (a, old) = (key("p", '1'), key("p", '2'));
        let imported = store.import(
            &[
                (a.clone(), Action::Read, NOW - 1000),
                (old.clone(), Action::Read, NOW - EXPIRY_MS),
                ("not-a-key".into(), Action::Read, NOW),
            ],
            NOW,
        );
        assert!(imported.is_err(), "an invalid key refuses the whole import");
        assert!(store.load(NOW).unwrap().entries.is_empty());
        assert!(
            store
                .import(
                    &[
                        (a.clone(), Action::Read, NOW - 1000),
                        (old.clone(), Action::Read, NOW - EXPIRY_MS),
                    ],
                    NOW,
                )
                .unwrap()
        );
        let state = store.load(NOW).unwrap();
        assert_eq!(
            state.entries.keys().collect::<Vec<_>>(),
            vec![&a],
            "an expired one is not imported"
        );
        assert_eq!(state.entries[&a].l, 0);
        // a second import does nothing, and a later action beats the imported entry on the hub
        assert!(
            !store
                .import(&[(a.clone(), Action::Cleared, NOW)], NOW)
                .unwrap()
        );
        store
            .act(&[(a.clone(), NOW - 1000)], Action::Unread, NOW)
            .unwrap();
        let mut hub = Inbox::default();
        hub.merge(&map(&[(&a, entry(Action::Read, 0, NOW - 1000))]), NOW)
            .unwrap();
        let local = store.load(NOW).unwrap();
        hub.merge(&local.newer_than(&hub.clone(), NOW), NOW)
            .unwrap();
        assert_eq!(hub.entries[&a].s, Action::Unread);
    }

    fn full_hub() -> Inbox {
        let mut hub = Inbox::default();
        for n in 0..MAX_ENTRIES {
            hub.entries.insert(
                format!("p{n}@{}", "a".repeat(64)),
                // p0 is the oldest change
                entry(Action::Read, 1, NOW - 10_000 + n as u64),
            );
        }
        hub.lamport = 1;
        hub
    }

    #[test]
    fn a_full_map_updates_existing_keys_and_makes_room_for_newer_changes() {
        let mut hub = full_hub();
        let existing = format!("p5@{}", "a".repeat(64));
        let newer = key("fresh", 'b');
        let request = map(&[
            (&existing, entry(Action::Unread, 2, NOW - 10_000 + 5)),
            (&newer, entry(Action::Read, 2, NOW)),
        ]);
        assert!(hub.merge(&request, NOW).unwrap());
        assert_eq!(hub.entries.len(), MAX_ENTRIES);
        assert_eq!(
            hub.entries[&existing].s,
            Action::Unread,
            "an update to a held key applies"
        );
        assert!(hub.entries.contains_key(&newer));
        assert!(
            !hub.entries.contains_key(&format!("p0@{}", "a".repeat(64))),
            "the oldest change made room"
        );
        // a new key for a change older than everything held does not push a newer one out
        let ancient = key("ancient", 'c');
        hub.merge(
            &map(&[(&ancient, entry(Action::Read, 3, NOW - 20_000))]),
            NOW,
        )
        .unwrap();
        assert_eq!(hub.entries.len(), MAX_ENTRIES);
        assert!(!hub.entries.contains_key(&ancient));
        assert!(hub.entries.contains_key(&format!("p1@{}", "a".repeat(64))));
    }

    #[test]
    fn the_counter_rises_with_stored_entries_only() {
        let mut hub = Inbox::default();
        // dropped because expired: its l does not count
        let gone = map(&[(
            &key("p", '1'),
            entry(Action::Read, 900_000, NOW - EXPIRY_MS),
        )]);
        assert!(!hub.merge(&gone, NOW).unwrap());
        assert_eq!(hub.lamport, 0);
        // not a winner: the stored l is the higher
        hub.merge(&map(&[(&key("p", '2'), entry(Action::Read, 7, NOW))]), NOW)
            .unwrap();
        hub.merge(
            &map(&[(&key("p", '2'), entry(Action::Unread, 3, NOW))]),
            NOW,
        )
        .unwrap();
        assert_eq!(hub.lamport, 7);
        // refused whole: nothing moves
        let bad = map(&[
            (&key("p", '3'), entry(Action::Read, 8, NOW)),
            ("nope", entry(Action::Read, 9, NOW)),
        ]);
        assert!(hub.merge(&bad, NOW).is_err());
        assert_eq!(hub.lamport, 7);
    }

    #[test]
    fn the_hub_refuses_an_l_far_above_its_counter() {
        let mut hub = Inbox {
            lamport: 3,
            ..Inbox::default()
        };
        let at = |l| map(&[(&key("p", '1'), entry(Action::Read, l, NOW))]);
        assert!(
            hub.merge(&at(3 + MAX_LEAD), NOW).unwrap(),
            "the lead itself is accepted"
        );
        for l in [
            3 + MAX_LEAD + 1,
            ACCEPT_LAMPORT,
            MAX_LAMPORT,
            MAX_LAMPORT + 1,
        ] {
            let mut fresh = Inbox {
                lamport: 3,
                ..Inbox::default()
            };
            assert!(
                matches!(fresh.merge(&at(l), NOW), Err(Refusal::Invalid(_))),
                "{l}"
            );
            assert_eq!(fresh.lamport, 3);
            assert!(fresh.entries.is_empty());
        }
        // an entry imported from an older store has l = 0 and is never affected
        let mut empty = Inbox::default();
        assert!(empty.merge(&at(0), NOW).unwrap());
        // even a hub whose counter is at the accepted maximum takes nothing above it
        let mut top = Inbox {
            lamport: ACCEPT_LAMPORT,
            ..Inbox::default()
        };
        assert!(top.merge(&at(ACCEPT_LAMPORT + 1), NOW).is_err());
    }

    #[test]
    fn a_device_never_reaches_the_hard_cap_and_ignores_a_counter_beyond_what_is_accepted() {
        // a hub poisoned by an older build: the counter and an entry at the hard cap
        let mut poisoned = Inbox {
            lamport: MAX_LAMPORT,
            ..Inbox::default()
        };
        poisoned
            .entries
            .insert(key("p", '1'), entry(Action::Read, MAX_LAMPORT, NOW));
        poisoned
            .entries
            .insert(key("p", '2'), entry(Action::Read, 4, NOW));
        let mut device = Inbox::default();
        assert!(device.adopt(&poisoned, NOW));
        assert_eq!(device.lamport, 4, "only what is accepted counts");
        assert_eq!(device.entries.len(), 1);
        // the next action is numbered and accepted
        device
            .act(&[(key("p", '3'), NOW)], Action::Read, NOW)
            .unwrap();
        assert_eq!(device.lamport, 5);
        // and a hub at the accepted maximum still leaves room for the action after it
        let mut top = Inbox {
            lamport: ACCEPT_LAMPORT,
            ..Inbox::default()
        };
        top.entries
            .insert(key("p", '4'), entry(Action::Read, ACCEPT_LAMPORT, NOW));
        let mut other = Inbox::default();
        other.adopt(&top, NOW);
        other
            .act(&[(key("p", '5'), NOW)], Action::Unread, NOW)
            .unwrap();
        assert_eq!(other.lamport, ACCEPT_LAMPORT + 1);
    }

    #[test]
    fn a_map_poisoned_by_an_impossible_number_heals_when_it_is_read() {
        let poisoned = serde_json::json!({
            "version": 1,
            "lamport": MAX_LAMPORT,
            "entries": {
                key("p", '1'): { "s": "read", "l": MAX_LAMPORT, "ms": NOW },
                key("p", '2'): { "s": "unread", "l": 5, "ms": NOW },
            }
        });
        let healed = Inbox::parse(poisoned.to_string().as_bytes()).unwrap();
        assert_eq!(healed.lamport, 5);
        assert_eq!(
            healed.entries.keys().collect::<Vec<_>>(),
            vec![&key("p", '2')]
        );
        // a counter within bounds is left as it is, even above every entry
        let calm = serde_json::json!({ "version": 1, "lamport": 99, "entries": {} });
        assert_eq!(
            Inbox::parse(calm.to_string().as_bytes()).unwrap().lamport,
            99
        );
        assert!(Inbox::parse(br#"{"version":2,"lamport":0,"entries":{}}"#).is_err());
    }

    #[test]
    fn an_error_repeats_at_most_the_start_of_a_key() {
        let long = "x".repeat(5000);
        let Err(Refusal::Invalid(message)) =
            Inbox::default().merge(&map(&[(&long, entry(Action::Read, 1, NOW))]), NOW)
        else {
            panic!("a key like that is refused");
        };
        assert!(message.len() < 250, "{}", message.len());
        assert!(message.contains('…'));
    }

    /// A hub that answers from one map and remembers what validators it was asked with.
    struct Etagged {
        hub: Mutex<Fetched>,
        asked: Mutex<Vec<Option<String>>>,
        merged: Mutex<usize>,
    }

    impl Transport for Etagged {
        fn manifest(
            &self,
            _: Option<&str>,
        ) -> Result<Option<crate::protocol::Manifest>, TransportError> {
            unreachable!()
        }
        fn get_blob(&self, _: &str, _: &Path) -> Result<crate::BlobFetch, TransportError> {
            unreachable!()
        }
        fn put_blob(&self, _: &str, _: &Path) -> Result<(), TransportError> {
            unreachable!()
        }
        fn push(
            &self,
            _: &crate::protocol::PushRequest,
        ) -> Result<crate::protocol::PushReply, TransportError> {
            unreachable!()
        }
        fn inbox(&self, if_none_match: Option<&str>) -> Result<Option<Fetched>, TransportError> {
            self.asked
                .lock()
                .unwrap()
                .push(if_none_match.map(str::to_owned));
            let hub = self.hub.lock().unwrap().clone();
            Ok((if_none_match != hub.etag.as_deref()).then_some(hub))
        }
        fn inbox_merge(
            &self,
            entries: &BTreeMap<String, Entry>,
        ) -> Result<Fetched, TransportError> {
            *self.merged.lock().unwrap() += 1;
            let mut hub = self.hub.lock().unwrap();
            hub.inbox.merge(entries, NOW).unwrap();
            hub.etag = Some(format!("\"{}\"", hub.inbox.entries.len()));
            Ok(hub.clone())
        }
    }

    #[test]
    fn the_store_asks_with_the_etag_of_the_last_answer_and_reuses_the_map_on_304() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let mut inbox = Inbox::default();
        inbox
            .entries
            .insert(key("p", '1'), entry(Action::Read, 1, NOW));
        inbox.lamport = 1;
        let hub = Etagged {
            hub: Mutex::new(Fetched {
                inbox,
                etag: Some("\"one\"".into()),
            }),
            asked: Mutex::new(Vec::new()),
            merged: Mutex::new(0),
        };
        assert!(store.sync(&hub, NOW).unwrap());
        assert!(!store.sync(&hub, NOW).unwrap(), "nothing changed");
        assert_eq!(
            *hub.asked.lock().unwrap(),
            vec![None, Some("\"one\"".to_owned())],
            "the second request names the first answer"
        );
        // a local action is still sent when the hub answers 304: the remembered map says what it lacks
        store
            .act(&[(key("p", '2'), NOW)], Action::Cleared, NOW)
            .unwrap();
        assert!(!store.sync(&hub, NOW).unwrap());
        assert_eq!(*hub.merged.lock().unwrap(), 1);
        assert_eq!(
            hub.hub.lock().unwrap().inbox.entries[&key("p", '2')].s,
            Action::Cleared
        );
        // after the merge the answer's own etag is the validator
        store.sync(&hub, NOW).unwrap();
        assert_eq!(
            hub.asked.lock().unwrap().last().unwrap().as_deref(),
            Some("\"2\"")
        );
        assert_eq!(*hub.merged.lock().unwrap(), 1);
    }
}
