//! The journal of coordinated results: two JSON lines per file change the core makes, an
//! `intent` before the rename and a `commit` after it, in `journal/<UTC date>.jsonl` under the
//! local state directory. Only `commit` lines are provenance: a hash with a committed record
//! was produced by the core, any other hash is a direct write.

use crate::lock::LockGuard;
use basa_core::ops::{Revision, WriterClass};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// Segments older than this many days are deleted, and not read.
pub const RETENTION_DAYS: u64 = 7;
const DAY_MS: u64 = 86_400_000;

/// Milliseconds since the Unix epoch.
pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Intent,
    Commit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Applied,
    Merged,
    Created,
    Deleted,
    ConflictCopy,
}

/// One file change: what a pair of `intent` and `commit` lines describes. A rename or a trash
/// is two changes, `deleted` at the old path and `created` at the new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Vault-relative path.
    pub path: String,
    /// Revision before; `None` when the file was absent.
    pub old: Option<Revision>,
    /// Revision after; `None` when the file is absent afterwards.
    pub new: Option<Revision>,
    pub kind: Kind,
    pub writer: String,
    /// The tag of the sync op this change belongs to, written as `"op"`; `None` for every
    /// other change.
    pub op: Option<String>,
}

/// A line as it is stored.
#[derive(Debug, Serialize, Deserialize)]
struct Line {
    phase: Phase,
    t: u64,
    path: String,
    old: Option<Revision>,
    new: Option<Revision>,
    kind: Kind,
    writer: String,
    /// Absent from a line that belongs to no sync op.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    op: Option<String>,
    /// The local reversible action whose write this is, `<edit id>:apply` or `<edit id>:undo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    act: Option<String>,
}

/// What a committed record says about a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    pub writer: String,
    pub kind: Kind,
    /// Unix ms of the `commit` line.
    pub t: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Classification {
    /// The newest `commit` line for this path and hash.
    Coordinated(Committed),
    /// No committed record. The watcher treats this as a direct write and calls `mark_direct`.
    Unknown,
}

/// Where a file that was moved into the trash came from, by the journal of its move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedFrom {
    /// The vault-relative path the file had before the move.
    pub from: String,
    /// Unix ms of the `commit` line that created the file at its new path.
    pub t: u64,
}

/// One committed line as `Journal::commits` returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Unix ms of the `commit` line.
    pub t: u64,
    pub path: String,
    pub old: Option<Revision>,
    pub new: Option<Revision>,
    pub kind: Kind,
    pub writer: String,
    /// The local action tag the line carries, if any.
    pub action: Option<String>,
}

/// One journal line of a tagged write, either phase, as `Journal::commits_with_op` and
/// `Journal::intents_with_op` return it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitLine {
    pub phase: Phase,
    /// Unix ms of the line.
    pub t: u64,
    pub path: String,
    pub old: Option<Revision>,
    pub new: Option<Revision>,
    pub kind: Kind,
    pub writer: String,
    /// The tag the line carries.
    pub op: String,
}

type Key = (String, Option<Revision>);

#[derive(Default)]
struct Inner {
    committed: HashMap<Key, Committed>,
    /// Per revision, the committed `deleted` lines that had it as `old`: path and `commit` time.
    /// A move is a `deleted` at the old path and a `created` at the new one with the same
    /// revision, so these are the candidates for where a moved file came from.
    deleted: HashMap<Revision, Vec<(String, u64)>>,
    /// Per segment file name, the bytes already read: always the end of a complete line.
    offsets: HashMap<String, u64>,
    /// Changes this process's watcher observed as direct.
    direct: HashSet<Key>,
}

/// What `append` did, for the caller's maintenance step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appended {
    /// The line started a new segment, prompting deletion of old segments (`prune`).
    pub new_segment: bool,
}

/// The journal of one state directory. Appending needs the vault lock; reading does not.
pub struct Journal {
    dir: PathBuf,
    inner: Mutex<Inner>,
    /// Stamped on every line appended while set; see `set_action`.
    action: Mutex<Option<String>>,
}

// --- UTC dates (no calendar dependency): days since 1970-01-01 <-> civil date ---

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The `YYYY-MM-DD` of the UTC day containing `t_ms`: the segment name stem.
pub fn utc_date(t_ms: u64) -> String {
    let (y, m, d) = civil_from_days((t_ms / DAY_MS) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Day number of a segment stem, only for exactly `YYYY-MM-DD` dates that exist.
fn parse_date(stem: &str) -> Option<i64> {
    let b = stem.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| {
        let s = &stem[r];
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse::<i64>().ok())?
    };
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let day = days_from_civil(y, m as u32, d as u32);
    (civil_from_days(day) == (y, m as u32, d as u32)).then_some(day)
}

/// True when the whole segment of `day` ended more than `RETENTION_DAYS` before `now_ms`.
fn expired(day: i64, now_ms: u64) -> bool {
    let end_ms = i128::from(day + 1) * i128::from(DAY_MS);
    end_ms + i128::from(RETENTION_DAYS * DAY_MS) <= i128::from(now_ms)
}

/// Segment files in `dir` as (day, file name), oldest first. A missing directory is empty.
fn segments(dir: &Path) -> io::Result<Vec<(i64, String)>> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(day) = name.strip_suffix(".jsonl").and_then(parse_date) {
            out.push((day, name));
        }
    }
    out.sort();
    Ok(out)
}

fn lock_inner(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Journal {
    /// Open the journal of `state_dir` and read the committed records of the last 7 days.
    /// Creates and deletes nothing. A state directory with no journal is an empty journal.
    pub fn open(state_dir: &Path) -> io::Result<Journal> {
        let journal = Journal {
            dir: state_dir.join("journal"),
            inner: Mutex::new(Inner::default()),
            action: Mutex::new(None),
        };
        journal.refresh(&mut lock_inner(&journal.inner), unix_ms())?;
        Ok(journal)
    }

    /// Read the bytes that arrived since the last look: the rest of each current segment and
    /// any newer one. A line that is incomplete, not valid JSON or not a `commit` is ignored.
    fn refresh(&self, inner: &mut Inner, now_ms: u64) -> io::Result<()> {
        let segments = segments(&self.dir)?;
        // A segment that shrank, vanished or expired no longer holds what was read from it: start
        // over from the segments that remain rather than keep records the files no longer carry.
        let mut reset = inner
            .offsets
            .keys()
            .any(|name| !segments.iter().any(|(_, present)| present == name));
        if !reset {
            for (day, name) in &segments {
                let Some(offset) = inner.offsets.get(name).copied() else {
                    continue;
                };
                if expired(*day, now_ms) {
                    reset = true;
                    break;
                }
                match fs::metadata(self.dir.join(name)) {
                    Ok(meta) if meta.len() >= offset => {}
                    _ => {
                        reset = true;
                        break;
                    }
                }
            }
        }
        if reset {
            inner.committed.clear();
            inner.deleted.clear();
            inner.offsets.clear();
        }
        for (day, name) in segments {
            if expired(day, now_ms) {
                continue;
            }
            let mut file = match File::open(self.dir.join(&name)) {
                Ok(f) => f,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    inner.offsets.remove(&name);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let mut offset = inner.offsets.get(&name).copied().unwrap_or(0);
            let len = file.metadata()?.len();
            if len < offset {
                offset = 0; // replaced by a shorter file: read it from the start
            }
            if len == offset {
                inner.offsets.insert(name, offset);
                continue;
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut chunk = Vec::new();
            file.read_to_end(&mut chunk)?;
            let Some(last_newline) = chunk.iter().rposition(|&b| b == b'\n') else {
                continue; // only an incomplete line so far
            };
            for raw in chunk[..last_newline].split(|&b| b == b'\n') {
                let Ok(line) = serde_json::from_slice::<Line>(raw) else {
                    continue;
                };
                if line.phase != Phase::Commit {
                    continue;
                }
                if line.kind == Kind::Deleted
                    && let Some(old) = &line.old
                {
                    inner
                        .deleted
                        .entry(old.clone())
                        .or_default()
                        .push((line.path.clone(), line.t));
                }
                let committed = Committed {
                    writer: line.writer,
                    kind: line.kind,
                    t: line.t,
                };
                let slot = inner.committed.entry((line.path, line.new));
                slot.and_modify(|known| {
                    if committed.t >= known.t {
                        *known = committed.clone();
                    }
                })
                .or_insert(committed);
            }
            inner.offsets.insert(name, offset + last_newline as u64 + 1);
        }
        Ok(())
    }

    /// Append one line for `change` to the segment of today's UTC day: a single write
    /// ending in `\n` on an append-mode descriptor, no fsync, and a `\n` first when the segment
    /// does not end in one, so an interrupted append never fuses with this line. Fails when the
    /// state directory is gone; it is not recreated.
    pub fn append(&self, guard: &LockGuard, phase: Phase, change: &Change) -> io::Result<Appended> {
        self.append_at(guard, phase, unix_ms(), change)
    }

    fn append_at(
        &self,
        _guard: &LockGuard,
        phase: Phase,
        t: u64,
        change: &Change,
    ) -> io::Result<Appended> {
        match fs::create_dir(&self.dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        let path = self.dir.join(format!("{}.jsonl", utc_date(t)));
        let new_segment = match fs::metadata(&path) {
            Ok(_) => false,
            Err(e) if e.kind() == io::ErrorKind::NotFound => true,
            Err(e) => return Err(e),
        };
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(&path)?;
        let mut buf = Vec::new();
        if file.metadata()?.len() > 0 {
            let mut last = [0u8; 1];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                buf.push(b'\n');
            }
        }
        let line = Line {
            phase,
            t,
            path: change.path.clone(),
            old: change.old.clone(),
            new: change.new.clone(),
            kind: change.kind,
            writer: change.writer.clone(),
            op: change.op.clone(),
            act: self
                .action
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        };
        serde_json::to_writer(&mut buf, &line).map_err(io::Error::other)?;
        buf.push(b'\n');
        file.write_all(&buf)?;
        Ok(Appended { new_segment })
    }

    /// Correlates the lines of the following writes with a local action, until called with `None`.
    /// The tag is local provenance only and never reaches the sync protocol.
    pub(crate) fn set_action(&self, tag: Option<String>) {
        *self.action.lock().unwrap_or_else(PoisonError::into_inner) = tag;
    }

    /// Both phases of every retained line that carries the action `tag`, in appended order.
    pub(crate) fn action_lines(&self, tag: &str) -> io::Result<Vec<(Phase, Commit)>> {
        let mut out = Vec::new();
        self.each_line(0, |line| {
            if line.act.as_deref() == Some(tag) {
                out.push((line.phase, line.into()));
            }
        })?;
        Ok(out)
    }

    /// Every retained, complete and valid line of the segments from the day of `since_ms` on.
    fn each_line(&self, since_ms: u64, mut see: impl FnMut(Line)) -> io::Result<()> {
        let now_ms = unix_ms();
        let first_day = (since_ms / DAY_MS) as i64;
        for (day, name) in segments(&self.dir)? {
            if day < first_day || expired(day, now_ms) {
                continue;
            }
            let bytes = match fs::read(self.dir.join(&name)) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let Some(last_newline) = bytes.iter().rposition(|&b| b == b'\n') else {
                continue;
            };
            for raw in bytes[..last_newline].split(|&b| b == b'\n') {
                if let Ok(line) = serde_json::from_slice::<Line>(raw) {
                    see(line);
                }
            }
        }
        Ok(())
    }

    /// The `intent` line, before the rename.
    pub fn intent(&self, guard: &LockGuard, change: &Change) -> io::Result<Appended> {
        self.append(guard, Phase::Intent, change)
    }

    /// The `commit` line, after the rename.
    pub fn commit(&self, guard: &LockGuard, change: &Change) -> io::Result<Appended> {
        self.append(guard, Phase::Commit, change)
    }

    /// Delete segments whose whole day ended more than 7 days ago. Call it when `append`
    /// reports a new segment; returns how many were deleted.
    pub fn prune(&self, guard: &LockGuard) -> io::Result<usize> {
        self.prune_at(guard, unix_ms())
    }

    fn prune_at(&self, _guard: &LockGuard, now_ms: u64) -> io::Result<usize> {
        let mut inner = lock_inner(&self.inner);
        let mut removed = 0;
        for (day, name) in segments(&self.dir)? {
            if !expired(day, now_ms) {
                continue;
            }
            match fs::remove_file(self.dir.join(&name)) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            inner.offsets.remove(&name);
        }
        if removed > 0 {
            inner.committed.clear();
            inner.deleted.clear();
            inner.offsets.clear();
        }
        Ok(removed)
    }

    /// Whether the core committed a change that left `path` with hash `revision` (`None`: the
    /// file is absent), by the newest `commit` line for the pair.
    pub fn classify(&self, path: &str, revision: Option<&str>) -> io::Result<Classification> {
        let mut inner = lock_inner(&self.inner);
        self.refresh(&mut inner, unix_ms())?;
        Ok(Self::lookup(&inner, path, revision))
    }

    /// The writer of the newest `commit` line for each `(path, revision)` pair, `None` where there is none; one read
    /// of the journal for all of them.
    pub fn writers(&self, items: &[(&str, &str)]) -> io::Result<Vec<Option<String>>> {
        let mut inner = lock_inner(&self.inner);
        self.refresh(&mut inner, unix_ms())?;
        Ok(items
            .iter()
            .map(
                |(path, revision)| match Self::lookup(&inner, path, Some(revision)) {
                    Classification::Coordinated(committed) => Some(committed.writer),
                    Classification::Unknown => None,
                },
            )
            .collect())
    }

    fn lookup(inner: &Inner, path: &str, revision: Option<&str>) -> Classification {
        let key = (path.to_owned(), revision.map(str::to_owned));
        match inner.committed.get(&key) {
            Some(c) => Classification::Coordinated(c.clone()),
            None => Classification::Unknown,
        }
    }

    /// The watcher saw this change and classified it direct: remember it for this process.
    /// `revision` is `None` for a deleted file.
    pub fn mark_direct(&self, path: &str, revision: Option<&str>) {
        let key = (path.to_owned(), revision.map(str::to_owned));
        lock_inner(&self.inner).direct.insert(key);
    }

    /// What a read may report for the bytes it returns: `Coordinated` if the journal has
    /// a committed record, `Direct` if this process's watcher marked them direct, else `None`
    /// (unknown). A process without a watcher never answers `Direct`.
    pub fn class_of(&self, path: &str, revision: Option<&str>) -> io::Result<Option<WriterClass>> {
        let mut inner = lock_inner(&self.inner);
        self.refresh(&mut inner, unix_ms())?;
        if let Classification::Coordinated(_) = Self::lookup(&inner, path, revision) {
            return Ok(Some(WriterClass::Coordinated));
        }
        let key = (path.to_owned(), revision.map(str::to_owned));
        Ok(inner.direct.contains(&key).then_some(WriterClass::Direct))
    }

    /// Where the file now at `path` with hash `revision` was moved from, when the journal holds
    /// both lines of that move (a move is a `deleted` at the old path and a `created` at the
    /// new one, both with this hash): the newest `deleted` for the hash that was committed no
    /// later than the `created`, and that is not itself in the trash. `None` when the journal has
    /// no such move, which is also what a move older than `RETENTION_DAYS` looks like.
    pub fn moved_from(&self, path: &str, revision: &str) -> io::Result<Option<MovedFrom>> {
        let mut inner = lock_inner(&self.inner);
        self.refresh(&mut inner, unix_ms())?;
        let key = (path.to_owned(), Some(revision.to_owned()));
        let Some(created) = inner
            .committed
            .get(&key)
            .filter(|c| c.kind == Kind::Created)
        else {
            return Ok(None);
        };
        let moved = inner
            .deleted
            .get(revision)
            .into_iter()
            .flatten()
            .filter(|(from, t)| *t <= created.t && !basa_core::vault_paths::is_in_trash(from))
            .max_by_key(|(_, t)| *t)
            .map(|(from, _)| MovedFrom {
                from: from.clone(),
                t: created.t,
            });
        Ok(moved)
    }

    /// Every committed line of the retained segments at or after `since_ms`, in the order they
    /// were appended (oldest first), for the history and inbox listings. Appended order, not
    /// `t`, decides between two lines of one millisecond. A line that is incomplete, not valid
    /// JSON or not a `commit` is ignored. Reads the segments again each call: the callers
    /// are a person opening a view, not the write path.
    /// Every `commit` line of the retained segments whose `op` is `tag`, in appended order.
    /// A write that committed leaves one for each file it changed, conflict copies and
    /// each rename of a move group included. Reads the segments again each call.
    pub fn commits_with_op(&self, tag: &str) -> io::Result<Vec<CommitLine>> {
        self.lines_with_op(tag, Phase::Commit)
    }

    /// Every `intent` line whose `op` is `tag`, in appended order. An intent with no
    /// `commit` line for the same change says only that the write began: the rename comes
    /// before the `commit` line, so the file on disk decides whether it happened.
    pub fn intents_with_op(&self, tag: &str) -> io::Result<Vec<CommitLine>> {
        self.lines_with_op(tag, Phase::Intent)
    }

    fn lines_with_op(&self, tag: &str, phase: Phase) -> io::Result<Vec<CommitLine>> {
        let now_ms = unix_ms();
        let mut out = Vec::new();
        for (day, name) in segments(&self.dir)? {
            if expired(day, now_ms) {
                continue;
            }
            let bytes = match fs::read(self.dir.join(&name)) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let Some(last_newline) = bytes.iter().rposition(|&b| b == b'\n') else {
                continue;
            };
            for raw in bytes[..last_newline].split(|&b| b == b'\n') {
                let Ok(line) = serde_json::from_slice::<Line>(raw) else {
                    continue;
                };
                if line.phase != phase || line.op.as_deref() != Some(tag) {
                    continue;
                }
                out.push(CommitLine {
                    phase: line.phase,
                    t: line.t,
                    path: line.path,
                    old: line.old,
                    new: line.new,
                    kind: line.kind,
                    writer: line.writer,
                    op: tag.to_owned(),
                });
            }
        }
        Ok(out)
    }

    pub fn commits(&self, since_ms: u64) -> io::Result<Vec<Commit>> {
        let mut out = Vec::new();
        self.each_line(since_ms, |line| {
            if line.phase == Phase::Commit && line.t >= since_ms {
                out.push(line.into());
            }
        })?;
        Ok(out)
    }
}

impl From<Line> for Commit {
    fn from(line: Line) -> Commit {
        Commit {
            t: line.t,
            path: line.path,
            old: line.old,
            new: line.new,
            kind: line.kind,
            writer: line.writer,
            action: line.act,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base_store::test_dir::TempDir;
    use basa_core::ops::revision_of;

    fn change(path: &str, old: Option<&str>, new: Option<&str>, kind: Kind) -> Change {
        Change {
            path: path.to_owned(),
            old: old.map(revision_of_str),
            new: new.map(revision_of_str),
            kind,
            writer: "tester".to_owned(),
            op: None,
        }
    }

    fn revision_of_str(s: &str) -> Revision {
        revision_of(s.as_bytes())
    }

    fn setup(label: &str) -> (TempDir, TempDir, Journal) {
        let state = TempDir::new(label);
        let vault = TempDir::new(&format!("{label}-vault"));
        let journal = Journal::open(state.path()).unwrap();
        (state, vault, journal)
    }

    fn segment_path(state: &Path, t: u64) -> PathBuf {
        state.join("journal").join(format!("{}.jsonl", utc_date(t)))
    }

    #[test]
    fn utc_dates_match_known_instants() {
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(86_399_999), "1970-01-01");
        assert_eq!(utc_date(86_400_000), "1970-01-02");
        assert_eq!(utc_date(951_782_400_000), "2000-02-29");
        assert_eq!(utc_date(1_700_000_000_000), "2023-11-14");
        assert_eq!(utc_date(4_102_444_799_999), "2099-12-31");
        for day in [0i64, 11_016, 19_000, 47_482] {
            assert_eq!(parse_date(&utc_date(day as u64 * DAY_MS)), Some(day));
        }
        assert_eq!(parse_date("2023-02-29"), None);
        assert_eq!(parse_date("2023-2-9"), None);
        assert_eq!(parse_date("x023-02-09"), None);
        assert_eq!(parse_date("+023-02-09"), None);
    }

    #[test]
    fn a_line_has_the_documented_shape() {
        let (state, vault, journal) = setup("shape");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let c = change("Notes/a.md", None, Some("v1"), Kind::Created);
        let appended = journal
            .append_at(&guard, Phase::Intent, 1_700_000_000_123, &c)
            .unwrap();
        assert!(appended.new_segment);
        let text = fs::read_to_string(segment_path(state.path(), 1_700_000_000_123)).unwrap();
        assert_eq!(
            text,
            format!(
                "{{\"phase\":\"intent\",\"t\":1700000000123,\"path\":\"Notes/a.md\",\"old\":null,\"new\":\"{}\",\"kind\":\"created\",\"writer\":\"tester\"}}\n",
                revision_of_str("v1")
            )
        );
        let again = journal
            .append_at(&guard, Phase::Commit, 1_700_000_000_200, &c)
            .unwrap();
        assert!(!again.new_segment);
    }

    #[test]
    fn only_a_committed_record_is_provenance() {
        let (_state, vault, journal) = setup("provenance");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let c = change("a.md", Some("v0"), Some("v1"), Kind::Applied);
        let h1 = revision_of_str("v1");
        journal.intent(&guard, &c).unwrap();
        assert_eq!(
            journal.classify("a.md", Some(&h1)).unwrap(),
            Classification::Unknown
        );
        assert_eq!(journal.class_of("a.md", Some(&h1)).unwrap(), None);
        journal.commit(&guard, &c).unwrap();
        match journal.classify("a.md", Some(&h1)).unwrap() {
            Classification::Coordinated(rec) => {
                assert_eq!(rec.writer, "tester");
                assert_eq!(rec.kind, Kind::Applied);
                assert!(rec.t > 1_700_000_000_000);
            }
            other @ Classification::Unknown => panic!("{other:?}"),
        }
        assert_eq!(
            journal.class_of("a.md", Some(&h1)).unwrap(),
            Some(WriterClass::Coordinated)
        );
        // The same hash at another path, or another hash at this path, is not vouched for.
        assert_eq!(
            journal.classify("b.md", Some(&h1)).unwrap(),
            Classification::Unknown
        );
        let h2 = revision_of_str("v2");
        assert_eq!(
            journal.classify("a.md", Some(&h2)).unwrap(),
            Classification::Unknown
        );
        // The old revision of a change is not provenance for the old bytes.
        let h0 = revision_of_str("v0");
        assert_eq!(
            journal.classify("a.md", Some(&h0)).unwrap(),
            Classification::Unknown
        );
    }

    #[test]
    fn a_deletion_commits_an_absent_file() {
        let (_state, vault, journal) = setup("delete");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let c = change("a.md", Some("v1"), None, Kind::Deleted);
        journal.commit(&guard, &c).unwrap();
        assert!(matches!(
            journal.classify("a.md", None).unwrap(),
            Classification::Coordinated(Committed {
                kind: Kind::Deleted,
                ..
            })
        ));
        assert_eq!(
            journal
                .classify("a.md", Some(&revision_of_str("v1")))
                .unwrap(),
            Classification::Unknown
        );
    }

    #[test]
    fn the_newest_commit_wins() {
        let (_state, vault, journal) = setup("newest");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let mut c = change("a.md", None, Some("v1"), Kind::Created);
        c.writer = "first".into();
        let now = unix_ms();
        journal
            .append_at(&guard, Phase::Commit, now - 5_000, &c)
            .unwrap();
        c.writer = "second".into();
        c.kind = Kind::Merged;
        journal.append_at(&guard, Phase::Commit, now, &c).unwrap();
        let h = revision_of_str("v1");
        match journal.classify("a.md", Some(&h)).unwrap() {
            Classification::Coordinated(rec) => {
                assert_eq!(
                    (rec.writer.as_str(), rec.kind, rec.t),
                    ("second", Kind::Merged, now)
                );
            }
            other @ Classification::Unknown => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_truncated_append_never_fuses_with_the_next_line() {
        let (state, vault, journal) = setup("newline-guard");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let now = unix_ms();
        let first = change("a.md", None, Some("v1"), Kind::Created);
        journal
            .append_at(&guard, Phase::Commit, now, &first)
            .unwrap();
        let path = segment_path(state.path(), now);
        // An interrupted append: half a line, no newline.
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{\"phase\":\"commit\",\"t\":1,\"path\":\"x.md\",\"ol")
            .unwrap();
        drop(file);
        let second = change("b.md", None, Some("v2"), Kind::Created);
        journal
            .append_at(&guard, Phase::Commit, now + 1, &second)
            .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 3, "{text}");
        assert!(
            text.lines()
                .nth(1)
                .unwrap()
                .starts_with("{\"phase\":\"commit\",\"t\":1,")
        );
        for (p, v) in [("a.md", "v1"), ("b.md", "v2")] {
            assert!(matches!(
                journal.classify(p, Some(&revision_of_str(v))).unwrap(),
                Classification::Coordinated(_)
            ));
        }
        // A fresh reader agrees, and ignores the broken line.
        let reopened = Journal::open(state.path()).unwrap();
        assert!(matches!(
            reopened
                .classify("b.md", Some(&revision_of_str("v2")))
                .unwrap(),
            Classification::Coordinated(_)
        ));
        assert_eq!(
            reopened.classify("x.md", None).unwrap(),
            Classification::Unknown
        );
    }

    #[test]
    fn an_incomplete_trailing_line_is_ignored_until_it_is_finished() {
        let (state, vault, journal) = setup("incomplete");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let now = unix_ms();
        journal
            .append_at(
                &guard,
                Phase::Intent,
                now,
                &change("seed.md", None, Some("s"), Kind::Created),
            )
            .unwrap();
        let path = segment_path(state.path(), now);
        let full = format!(
            "{{\"phase\":\"commit\",\"t\":{now},\"path\":\"c.md\",\"old\":null,\"new\":\"{}\",\"kind\":\"created\",\"writer\":\"w\"}}\n",
            revision_of_str("c")
        );
        let (head, tail) = full.split_at(40);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(head.as_bytes()).unwrap();
        let h = revision_of_str("c");
        assert_eq!(
            journal.classify("c.md", Some(&h)).unwrap(),
            Classification::Unknown
        );
        file.write_all(tail.as_bytes()).unwrap();
        assert!(matches!(
            journal.classify("c.md", Some(&h)).unwrap(),
            Classification::Coordinated(_)
        ));
    }

    #[test]
    fn invalid_json_and_unknown_fields_values_are_skipped() {
        let (state, vault, _journal) = setup("invalid");
        let _guard = LockGuard::acquire(vault.path()).unwrap();
        let now = unix_ms();
        let good = format!(
            "{{\"phase\":\"commit\",\"t\":{now},\"path\":\"g.md\",\"old\":null,\"new\":\"{}\",\"kind\":\"created\",\"writer\":\"w\"}}\n",
            revision_of_str("g")
        );
        let body = format!(
            "not json\n\n{{\"phase\":\"commit\"}}\n{{\"phase\":\"other\",\"t\":1,\"path\":\"g.md\",\"old\":null,\"new\":null,\"kind\":\"created\",\"writer\":\"w\"}}\n{good}"
        );
        fs::create_dir_all(state.path().join("journal")).unwrap();
        fs::write(segment_path(state.path(), now), body).unwrap();
        let journal = Journal::open(state.path()).unwrap();
        assert!(matches!(
            journal
                .classify("g.md", Some(&revision_of_str("g")))
                .unwrap(),
            Classification::Coordinated(_)
        ));
    }

    #[test]
    fn a_truncated_segment_forgets_the_lines_it_lost() {
        let (state, vault, journal) = setup("truncated-segment");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let now = unix_ms();
        journal
            .append_at(
                &guard,
                Phase::Commit,
                now,
                &change("a.md", None, Some("v1"), Kind::Created),
            )
            .unwrap();
        let h = revision_of_str("v1");
        assert!(matches!(
            journal.classify("a.md", Some(&h)).unwrap(),
            Classification::Coordinated(_)
        ));
        fs::write(segment_path(state.path(), now), b"").unwrap();
        assert_eq!(
            journal.classify("a.md", Some(&h)).unwrap(),
            Classification::Unknown
        );
    }

    #[test]
    fn another_journal_instance_sees_lines_appended_after_it_opened() {
        let (state, vault, reader) = setup("two-readers");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let writer = Journal::open(state.path()).unwrap();
        let h = revision_of_str("late");
        assert_eq!(
            reader.classify("a.md", Some(&h)).unwrap(),
            Classification::Unknown
        );
        writer
            .commit(&guard, &change("a.md", None, Some("late"), Kind::Created))
            .unwrap();
        assert!(matches!(
            reader.classify("a.md", Some(&h)).unwrap(),
            Classification::Coordinated(_)
        ));
    }

    #[test]
    fn a_newer_segment_is_picked_up_after_the_first_lookup() {
        let (state, vault, journal) = setup("newer-segment");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let now = unix_ms();
        journal
            .append_at(
                &guard,
                Phase::Commit,
                now,
                &change("a.md", None, Some("a"), Kind::Created),
            )
            .unwrap();
        journal.classify("a.md", None).unwrap();
        // The next UTC day's segment appears later (written by another process).
        journal
            .append_at(
                &guard,
                Phase::Commit,
                now + DAY_MS,
                &change("b.md", None, Some("b"), Kind::Created),
            )
            .unwrap();
        assert!(segment_path(state.path(), now + DAY_MS).exists());
        assert!(matches!(
            journal
                .classify("b.md", Some(&revision_of_str("b")))
                .unwrap(),
            Classification::Coordinated(_)
        ));
    }

    #[test]
    fn segments_older_than_seven_days_are_pruned_and_not_read() {
        let (state, vault, journal) = setup("retention");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let now = unix_ms();
        let c = |p: &str| change(p, None, Some(p), Kind::Created);
        // Whole day ended more than 7 days ago: 8 and 9 days back. 6 days back is kept.
        for (days_back, path) in [(9u64, "old9.md"), (8, "old8.md"), (6, "keep6.md")] {
            journal
                .append_at(&guard, Phase::Commit, now - days_back * DAY_MS, &c(path))
                .unwrap();
        }
        let today = journal
            .append_at(&guard, Phase::Commit, now, &c("today.md"))
            .unwrap();
        assert!(today.new_segment);
        assert_eq!(journal.prune(&guard).unwrap(), 2);
        let mut names: Vec<_> = segments(&state.path().join("journal")).unwrap();
        names.sort();
        assert_eq!(names.len(), 2);
        // A fresh open does not read an expired segment even if one is still there.
        fs::write(
            segment_path(state.path(), now - 12 * DAY_MS),
            "{\"phase\":\"commit\",\"t\":1,\"path\":\"ancient.md\",\"old\":null,\"new\":null,\"kind\":\"deleted\",\"writer\":\"w\"}\n",
        )
        .unwrap();
        let reopened = Journal::open(state.path()).unwrap();
        assert_eq!(
            reopened.classify("ancient.md", None).unwrap(),
            Classification::Unknown
        );
        assert!(matches!(
            reopened
                .classify("keep6.md", Some(&revision_of_str("keep6.md")))
                .unwrap(),
            Classification::Coordinated(_)
        ));
        // Unrelated files in the journal directory are left alone.
        fs::write(state.path().join("journal/notes.txt"), b"x").unwrap();
        assert_eq!(journal.prune(&guard).unwrap(), 1);
        assert!(state.path().join("journal/notes.txt").exists());
    }

    #[test]
    fn direct_observations_are_per_process_memory_and_lose_to_a_commit() {
        let (state, vault, journal) = setup("direct");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let h = revision_of_str("theirs");
        assert_eq!(journal.class_of("a.md", Some(&h)).unwrap(), None);
        journal.mark_direct("a.md", Some(&h));
        assert_eq!(
            journal.class_of("a.md", Some(&h)).unwrap(),
            Some(WriterClass::Direct)
        );
        assert_eq!(journal.class_of("b.md", Some(&h)).unwrap(), None);
        journal.mark_direct("a.md", None);
        assert_eq!(
            journal.class_of("a.md", None).unwrap(),
            Some(WriterClass::Direct)
        );
        // Another process has no watcher: it never answers direct.
        let other = Journal::open(state.path()).unwrap();
        assert_eq!(other.class_of("a.md", Some(&h)).unwrap(), None);
        // Bytes the core later committed read as coordinated.
        journal
            .commit(&guard, &change("a.md", None, Some("theirs"), Kind::Created))
            .unwrap();
        assert_eq!(
            journal.class_of("a.md", Some(&h)).unwrap(),
            Some(WriterClass::Coordinated)
        );
    }

    #[test]
    fn a_missing_state_directory_is_not_recreated_by_an_append() {
        let (state, vault, journal) = setup("gone");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        fs::remove_dir_all(state.path()).unwrap();
        let err = journal
            .commit(&guard, &change("a.md", None, Some("x"), Kind::Created))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert!(!state.path().exists());
        // With no journal, reads are simply unknown.
        assert_eq!(
            journal.classify("a.md", None).unwrap(),
            Classification::Unknown
        );
    }
}
