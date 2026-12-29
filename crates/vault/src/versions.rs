//! The versions of a page and the changes agents made: the listing the history view and
//! the agent inbox read, the bytes of a version, and the two writes that act on one, a restore
//! and a revert. Everything goes through the stores that already exist: the journal says
//! who wrote which revision when, the base store and page history hold the bytes,
//! and a restore or revert is a coordinated write like any other.

use crate::journal::{Commit, Kind};
use crate::read;
use crate::session::{PageRef, Vault, VaultError};
use basa_core::envelope::{self, Page, SpanKind};
use basa_core::load::IndexResolver;
use basa_core::merge::{self, MergeResult};
use basa_core::model::{PageId, PageKind};
use basa_core::ops::{
    BaseStore, Change, OnConflict, RejectCode, Revision, Snapshot, WriteOutcome, WriteRequest,
    revision_of,
};
use basa_core::page_file::read_page_text;
use basa_core::vault_paths;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::time::UNIX_EPOCH;

/// Where a listed version came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionSource {
    /// The file as it is now.
    Current,
    /// A revision the journal says a coordinated write produced.
    Change,
    /// A page history snapshot: the bytes a write replaced.
    Snapshot,
}

/// One version of a page whose bytes can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub revision: Revision,
    /// Unix ms the version came to be: the journal's commit time, or for a snapshot with no
    /// journal record the time it was replaced (the earliest the file was known to hold it),
    /// or for a file the journal does not know its modification time.
    pub t_ms: u64,
    /// The journal's writer; empty for a snapshot and for a file written directly.
    pub writer: String,
    pub source: VersionSource,
    /// The journal's kind (`applied`, `merged`, `created`), `snapshot`, or `direct` for a
    /// current file the journal does not know.
    pub kind: String,
}

/// A change a writer other than the app committed to a page, for the agent inbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChange {
    pub page_id: PageId,
    pub path: String,
    pub t_ms: u64,
    pub writer: String,
    pub kind: String,
    /// The revision before; `None` when the change created the page.
    pub old: Option<Revision>,
    pub new: Option<Revision>,
    /// The local action tag (`<edit id>:apply`) of the write, when a reversible action made it.
    pub action: Option<String>,
}

/// The writer the Mac app writes under; every other writer is an agent for the inbox.
pub const APP_WRITER: &str = "app";
/// The writer of what a device adopts from the hub when no agent wrote it there.
pub const SYNC_WRITER: &str = "sync";
/// The writer of the hub's own writes: ids it gives pages.
pub const HUB_WRITER: &str = "hub";
/// Writer names no agent may take: the inbox leaves them out, so an agent that took one would be
/// invisible there.
pub const RESERVED_WRITERS: [&str; 3] = [APP_WRITER, SYNC_WRITER, HUB_WRITER];

const EXCERPT_CHARS: usize = 160;

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Applied => "applied",
        Kind::Merged => "merged",
        Kind::Created => "created",
        Kind::Deleted => "deleted",
        Kind::ConflictCopy => "conflict_copy",
    }
}

fn io_error(path: &str, source: io::Error) -> VaultError {
    VaultError::Io {
        path: path.into(),
        source,
    }
}

fn not_found(what: String) -> VaultError {
    VaultError::NotFound(what)
}

fn read_error(error: crate::paths::Error, rel: &str) -> VaultError {
    match error {
        crate::paths::Error::Io { source, .. } if source.kind() == io::ErrorKind::NotFound => {
            not_found(rel.to_owned())
        }
        other => io_error(rel, io::Error::other(other.to_string())),
    }
}

impl Vault {
    /// The indexed path of the page that has a file.
    fn page_file_path(&self, page: &PageId) -> Result<String, VaultError> {
        let Some(meta) = self.index.state.pages.get(page) else {
            return Err(not_found(page.clone()));
        };
        if self.index.folder_only.contains(page) {
            return Err(not_found(format!(
                "{} (a folder-only page has no file)",
                meta.path
            )));
        }
        Ok(meta.path.clone())
    }

    /// All retained commits at or after `since_ms`, in append order, as read by the Inbox.
    pub fn journal_commits(&self, since_ms: u64) -> Result<Vec<Commit>, VaultError> {
        self.journal
            .commits(since_ms)
            .map_err(|e| io_error(&self.state_dir.join("journal").to_string_lossy(), e))
    }
}

/// Per revision, the paths a committed `deleted` line removed it from and when.
type Deletions<'a> = HashMap<&'a Revision, Vec<(&'a str, u64)>>;

fn deletions(commits: &[Commit]) -> Deletions<'_> {
    let mut out: Deletions = HashMap::new();
    for commit in commits.iter().filter(|c| c.kind == Kind::Deleted) {
        if let Some(old) = &commit.old {
            out.entry(old).or_default().push((&commit.path, commit.t));
        }
    }
    out
}

/// The path a `created` line moved its file from, when the journal holds both halves of a move
/// (a `deleted` at one path and a `created` at another with the same revision).
fn moved_from<'a>(created: &Commit, deletions: &Deletions<'a>) -> Option<&'a str> {
    if created.kind != Kind::Created {
        return None;
    }
    deletions
        .get(created.new.as_ref()?)?
        .iter()
        .filter(|(from, t)| *from != created.path && *t <= created.t)
        .max_by_key(|(_, t)| *t)
        .map(|(from, _)| *from)
}

/// The paths a page has had: its current one and, following the journal's moves, earlier ones.
/// A rename that also changed the bytes is two writes, the move and the rewrite, so the file
/// is followed across it; only the journal's seven days are known.
fn page_paths(commits: &[Commit], current: &str) -> HashSet<String> {
    let deletions = deletions(commits);
    let mut paths = HashSet::from([current.to_owned()]);
    loop {
        let earlier: Vec<String> = commits
            .iter()
            .filter(|c| paths.contains(&c.path))
            .filter_map(|c| moved_from(c, &deletions))
            .filter(|from| !paths.contains(*from))
            .map(str::to_owned)
            .collect();
        if earlier.is_empty() {
            return paths;
        }
        paths.extend(earlier);
    }
}

pub(crate) fn versions(vault: &Vault, page: &PageId) -> Result<Vec<Version>, VaultError> {
    let path = vault.page_file_path(page)?;
    let commits = vault.journal_commits(0)?;
    let current_bytes = read::read_file(&vault.root, &path).map_err(|e| read_error(e, &path))?;
    let current = revision_of(&current_bytes);

    // The journal's account of each revision, newest line first. The `created` line of a move
    // only carries a file to its new path: the line that wrote the revision names the writer.
    let paths = page_paths(&commits, &path);
    let deletions = deletions(&commits);
    let mut changes: Vec<(u64, usize, Version)> = Vec::new();
    for (sequence, commit) in commits.iter().enumerate() {
        let Some(revision) = &commit.new else {
            continue;
        };
        if !paths.contains(&commit.path)
            || !matches!(commit.kind, Kind::Applied | Kind::Merged | Kind::Created)
            || moved_from(commit, &deletions).is_some()
        {
            continue;
        }
        changes.push((
            commit.t,
            sequence,
            Version {
                revision: revision.clone(),
                t_ms: commit.t,
                writer: commit.writer.clone(),
                source: VersionSource::Change,
                kind: kind_name(commit.kind).to_owned(),
            },
        ));
    }
    changes.sort_by_key(|(t, sequence, _)| std::cmp::Reverse((*t, *sequence)));

    let mut out: Vec<Version> = Vec::new();
    let mut seen: HashSet<Revision> = HashSet::new();

    // The file now: the journal's account of its bytes when it has one.
    let recorded = changes
        .iter()
        .find(|(_, _, v)| v.revision == current)
        .map(|(_, _, v)| v.clone());
    let current_version = if let Some(version) = recorded {
        Version {
            source: VersionSource::Current,
            ..version
        }
    } else {
        let modified = fs::metadata(vault.root.join(&path))
            .and_then(|m| m.modified())
            .map_or(0, |t| {
                t.duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64)
            });
        Version {
            revision: current.clone(),
            t_ms: modified,
            writer: String::new(),
            source: VersionSource::Current,
            kind: "direct".to_owned(),
        }
    };
    seen.insert(current.clone());
    out.push(current_version);

    // Journal changes whose bytes the base store still holds.
    for (_, _, version) in changes {
        if seen.contains(&version.revision) {
            continue;
        }
        match vault.base.get(&version.revision) {
            Ok(Some(_)) => {
                seen.insert(version.revision.clone());
                out.push(version);
            }
            Ok(None) => {}
            Err(e) => return Err(io_error(&vault.base.dir().to_string_lossy(), e)),
        }
    }

    // Snapshots add the versions the journal and the base store no longer have, or never had
    // (a file written directly); the journal's record of a revision already listed wins.
    let snapshots = vault
        .history
        .snapshots(page)
        .map_err(|e| io_error(&vault.state_dir.join("history").to_string_lossy(), e))?;
    let mut from_snapshots = Vec::new();
    for snapshot in snapshots.iter().rev() {
        // An unreadable snapshot is not a version anyone can open: left out.
        let Ok(bytes) = vault.history.read(snapshot) else {
            continue;
        };
        let revision = revision_of(&bytes);
        // The snapshot's name carries the revision it was saved as; bytes that no longer hash
        // to it are a damaged file that `version_bytes` could never find again.
        if !revision.starts_with(&snapshot.revision12) {
            continue;
        }
        if seen.insert(revision.clone()) {
            from_snapshots.push(Version {
                revision,
                t_ms: snapshot.ms,
                writer: String::new(),
                source: VersionSource::Snapshot,
                kind: "snapshot".to_owned(),
            });
        }
    }
    out.extend(from_snapshots);
    // Current stays first; the rest newest first. The sort is stable, so equal times keep the
    // order above (journal order, then snapshots).
    out[1..].sort_by_key(|v| std::cmp::Reverse(v.t_ms));
    Ok(out)
}

pub(crate) fn version_bytes(
    vault: &Vault,
    page: &PageId,
    revision: &str,
) -> Result<Vec<u8>, VaultError> {
    let path = vault.page_file_path(page)?;
    let missing = || not_found(format!("revision {revision} of page {page}"));

    // The file itself first: the version a person is looking at need not be in any store.
    let current = read::read_file(&vault.root, &path).map_err(|e| read_error(e, &path))?;
    if revision_of(&current) == revision {
        return Ok(current);
    }
    match vault.base.get(revision) {
        Ok(Some(bytes)) => return Ok(bytes),
        Ok(None) => {}
        Err(e) => return Err(io_error(&vault.base.dir().to_string_lossy(), e)),
    }
    let snapshots = vault
        .history
        .snapshots(page)
        .map_err(|e| io_error(&vault.state_dir.join("history").to_string_lossy(), e))?;
    for snapshot in snapshots
        .iter()
        .rev()
        .filter(|s| revision.starts_with(&s.revision12))
    {
        if let Ok(bytes) = vault.history.read(snapshot)
            && revision_of(&bytes) == revision
        {
            return Ok(bytes);
        }
    }
    Err(missing())
}

fn rejected(path: &str, code: RejectCode, message: impl Into<String>) -> WriteOutcome {
    WriteOutcome::rejected(path, code, message)
}

/// A refusal for a page or a version that cannot be found or read.
fn refusal(path: &str, error: VaultError) -> WriteOutcome {
    let code = match error {
        VaultError::NotFound(_) => RejectCode::NotFound,
        _ => RejectCode::Io,
    };
    rejected(path, code, error.to_string())
}

/// A restore or a revert that is worked out and not written: the bytes the page would get, built on the file at `base`.
/// A caller that may not make every change looks at it before `Vault::write_rewrite`. A write that lands in between is
/// merged with, so a schema this rewrite leaves alone keeps what that write made of it.
#[derive(Debug)]
pub struct Rewrite {
    path: String,
    base: Revision,
    bytes: Vec<u8>,
    changes_schema: bool,
}

impl Rewrite {
    /// Whether the page would stop or start being a database, or its properties or views would differ.
    pub fn changes_schema(&self) -> bool {
        self.changes_schema
    }
}

/// The stored schema and views of a database page; `None` for any other page.
fn schema_of(bytes: &[u8]) -> Option<serde_json::Value> {
    let page = read_page_text(&String::from_utf8_lossy(bytes));
    (page.kind == Some(PageKind::Database))
        .then(|| page.data.get("database").cloned().unwrap_or_default())
}

impl Vault {
    /// Works out `restore_version` without writing.
    pub fn plan_restore(
        &self,
        page: &PageId,
        revision: &str,
    ) -> Result<Rewrite, Box<WriteOutcome>> {
        self.plan_restore_checked(page, revision, None)
    }

    /// Plans `restore_version` only when the current file is still at `expected_current`, the
    /// revision the person reviewed. The check and the base both use the same read.
    pub fn plan_restore_if_current(
        &self,
        page: &PageId,
        revision: &str,
        expected_current: &str,
    ) -> Result<Rewrite, Box<WriteOutcome>> {
        self.plan_restore_checked(page, revision, Some(expected_current))
    }

    fn plan_restore_checked(
        &self,
        page: &PageId,
        revision: &str,
        expected_current: Option<&str>,
    ) -> Result<Rewrite, Box<WriteOutcome>> {
        let path = self.page_file_path(page).unwrap_or_default();
        let fail = |error| Box::new(refusal(&path, error));
        // `read_page` gives the current bytes, which the write uses as its base.
        let current = self.read_page(&PageRef::Id(page.clone())).map_err(fail)?;
        if let Some(expected) = expected_current
            && current.revision != expected
        {
            return Err(Box::new(rejected(
                &current.path,
                RejectCode::Conflict,
                format!(
                    "the page changed since revision {expected} was reviewed; its current revision is {}",
                    current.revision
                ),
            )));
        }
        let bytes = version_bytes(self, page, revision).map_err(fail)?;
        Ok(Rewrite {
            changes_schema: schema_of(&current.bytes) != schema_of(&bytes),
            path: current.path,
            base: current.revision,
            bytes,
        })
    }

    /// Works out `revert_change` without writing.
    pub fn plan_revert(
        &self,
        page: &PageId,
        old: Option<&str>,
        new: &str,
    ) -> Result<Rewrite, Box<WriteOutcome>> {
        plan_revert(self, page, old, new)
    }

    /// Writes a planned restore or revert as `writer`.
    pub fn write_rewrite(
        &mut self,
        rewrite: Rewrite,
        writer: &str,
        on_conflict: OnConflict,
    ) -> WriteOutcome {
        replace_on(
            self,
            rewrite.path,
            rewrite.base,
            rewrite.bytes,
            writer,
            on_conflict,
        )
    }
}

/// Replace the file at `path` with `bytes`, which were built from the file at `base`. The write path compares under the
/// lock: if the file has moved on since `base` (another process wrote in between), it merges or, on an overlap, does
/// what `on_conflict` says rather than overwriting what it never saw.
fn replace_on(
    vault: &mut Vault,
    path: String,
    base: String,
    bytes: Vec<u8>,
    writer: &str,
    on_conflict: OnConflict,
) -> WriteOutcome {
    vault.write(WriteRequest {
        path,
        base: Some(base),
        change: Change::Replace { bytes },
        writer: writer.to_owned(),
        resolves: Vec::new(),
        // What a restore or revert replaces is a version someone may want back.
        snapshot: Snapshot::Always,
        on_conflict,
        tag: None,
        conflict_name: None,
    })
}

pub(crate) fn restore_version(
    vault: &mut Vault,
    page: &PageId,
    revision: &str,
    writer: &str,
    on_conflict: OnConflict,
) -> WriteOutcome {
    match vault.plan_restore(page, revision) {
        Ok(rewrite) => vault.write_rewrite(rewrite, writer, on_conflict),
        Err(refused) => *refused,
    }
}

pub(crate) fn restore_version_if_current(
    vault: &mut Vault,
    page: &PageId,
    revision: &str,
    expected_current: &str,
    writer: &str,
    on_conflict: OnConflict,
) -> WriteOutcome {
    match vault.plan_restore_if_current(page, revision, expected_current) {
        Ok(rewrite) => vault.write_rewrite(rewrite, writer, on_conflict),
        Err(refused) => *refused,
    }
}

pub(crate) fn revert_change(
    vault: &mut Vault,
    page: &PageId,
    old: Option<&str>,
    new: &str,
    writer: &str,
) -> WriteOutcome {
    match plan_revert(vault, page, old, new) {
        // the app's revert: a person is there to see a conflict copy
        Ok(rewrite) => vault.write_rewrite(rewrite, writer, OnConflict::Copy),
        Err(refused) => *refused,
    }
}

/// The rewrite that undoes `old -> new` on the file as it is now, or the refusal.
fn plan_revert(
    vault: &Vault,
    page: &PageId,
    old: Option<&str>,
    new: &str,
) -> Result<Rewrite, Box<WriteOutcome>> {
    let path = vault.page_file_path(page).unwrap_or_default();
    let Some(old) = old else {
        let mut out = rejected(
            &path,
            RejectCode::Invalid,
            "this change created the page, and undoing a creation is a deletion: move the page to the trash instead",
        );
        out.detail = Some(serde_json::json!({ "reason": "revert_of_creation" }));
        return Err(Box::new(out));
    };
    let (old_bytes, new_bytes) = match (
        version_bytes(vault, page, old),
        version_bytes(vault, page, new),
    ) {
        (Ok(old_bytes), Ok(new_bytes)) => (old_bytes, new_bytes),
        (Err(error), _) | (_, Err(error)) => return Err(Box::new(refusal(&path, error))),
    };
    // Read (and store) the file as it is now: the merge and the write are both built on it.
    let current = match vault.read_page(&PageRef::Id(page.clone())) {
        Ok(read) => read,
        Err(error) => return Err(Box::new(refusal(&path, error))),
    };

    let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let parse = |bytes: &[u8]| {
        envelope::parse_page(
            bytes,
            &IndexResolver::new(&vault.index, dir),
            envelope::LIMITS,
        )
    };
    // Undo old -> new on the file as it is now: base is what the change produced, ours what
    // the page is now, theirs what it was before the change.
    let (base_page, ours_page, theirs_page) =
        (parse(&new_bytes), parse(&current.bytes), parse(&old_bytes));
    let merged = merge::merge(
        &merge::Version {
            bytes: &new_bytes,
            page: &base_page,
        },
        &merge::Version {
            bytes: &current.bytes,
            page: &ours_page,
        },
        &merge::Version {
            bytes: &old_bytes,
            page: &theirs_page,
        },
    );
    match merged {
        // built on `current`, so written on `current`: a write that landed since is merged with, not overwritten
        MergeResult::Clean { bytes } => Ok(Rewrite {
            changes_schema: schema_of(&current.bytes) != schema_of(&bytes),
            path: current.path.clone(),
            base: current.revision.clone(),
            bytes,
        }),
        MergeResult::Conflict { regions } => {
            let described: Vec<String> = regions
                .iter()
                .map(|region| {
                    format!(
                        "{}: the page now reads {}, the change made it {} (it was {})",
                        region.unit,
                        region_text(&region.unit, region.ours, &current.bytes, &ours_page),
                        region_text(&region.unit, region.base, &new_bytes, &base_page),
                        region_text(&region.unit, region.theirs, &old_bytes, &theirs_page),
                    )
                })
                .collect();
            let mut out = rejected(
                &path,
                RejectCode::Invalid,
                format!(
                    "cannot undo this change: the page was edited in the same place since. {}",
                    described.join("; ")
                ),
            );
            out.detail = Some(serde_json::json!({ "reason": "revert_conflict" }));
            Err(Box::new(out))
        }
    }
}

/// The text a conflict region covers, quoted and shortened for a message. `blocks` regions are
/// ranges of the page's units (its spans without the byte-order mark and frontmatter); the
/// others are byte ranges.
fn region_text(unit: &str, range: (usize, usize), bytes: &[u8], page: &Page) -> String {
    let (from, to) = if unit == "blocks" {
        let units: Vec<_> = page
            .spans
            .iter()
            .filter(|s| !matches!(s.kind, SpanKind::Bom | SpanKind::Frontmatter))
            .collect();
        match (
            units.get(range.0),
            range.1.checked_sub(1).and_then(|last| units.get(last)),
        ) {
            (Some(first), Some(last)) => (first.range.start, last.range.end),
            _ => (0, 0),
        }
    } else {
        range
    };
    let slice = bytes.get(from..to.min(bytes.len())).unwrap_or_default();
    let text = String::from_utf8_lossy(slice);
    let text = text.trim();
    if text.is_empty() {
        return "empty".to_owned();
    }
    let shown: String = text.chars().take(EXCERPT_CHARS).collect();
    if text.chars().count() > EXCERPT_CHARS {
        format!("\"{shown}…\"")
    } else {
        format!("\"{shown}\"")
    }
}

pub(crate) fn agent_changes(vault: &Vault, since_ms: u64) -> Result<Vec<AgentChange>, VaultError> {
    let commits = vault.journal_commits(since_ms)?;
    // A move is a `deleted` and a `created` of one revision; the `created` is not a new
    // page, so the inbox does not show it as the agent's creation.
    let deletions = deletions(&commits);
    let mut out = Vec::new();
    for commit in commits.iter().rev() {
        // the app's own writes, adopts nobody is named for (`sync`) and the hub's id writes are not an agent's
        if RESERVED_WRITERS.contains(&commit.writer.as_str())
            || !matches!(commit.kind, Kind::Applied | Kind::Merged | Kind::Created)
            || commit.new.is_none()
            || moved_from(commit, &deletions).is_some()
        {
            continue;
        }
        if vault_paths::is_conflict_copy(&commit.path) {
            continue;
        }
        let Some(page_id) = vault.resolve(&PageRef::Path(commit.path.clone())) else {
            continue;
        };
        out.push(AgentChange {
            page_id,
            path: commit.path.clone(),
            t_ms: commit.t,
            writer: commit.writer.clone(),
            kind: kind_name(commit.kind).to_owned(),
            old: commit.old.clone(),
            new: commit.new.clone(),
            action: commit.action.clone(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use crate::session::OpenOptions;
    use basa_core::ops::Outcome;

    const ID: &str = "pageid0000000001";

    fn page(body: &str) -> Vec<u8> {
        format!("---\nid: {ID}\ntitle: Notes\n---\n{body}").into_bytes()
    }

    fn open(outer: &TempDir) -> Vault {
        Vault::open(
            &outer.path().join("vault"),
            OpenOptions {
                state_root: Some(outer.path().join("state")),
            },
        )
        .unwrap()
    }

    fn fixture(body: &str) -> (TempDir, Vault) {
        let outer = TempDir::new("versions");
        outer.write("vault/Notes.md", &page(body));
        let vault = open(&outer);
        (outer, vault)
    }

    fn revision_now(vault: &Vault) -> Revision {
        vault.read_page(&PageRef::Id(ID.into())).unwrap().revision
    }

    /// Replace the page with `body` as `writer`, built on the file as it is.
    fn write_as(vault: &mut Vault, writer: &str, body: &str) -> WriteOutcome {
        let base = revision_now(vault);
        let out = vault.write(WriteRequest {
            path: "Notes.md".into(),
            base: Some(base),
            change: Change::Replace { bytes: page(body) },
            writer: writer.into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: OnConflict::default(),
            tag: None,
            conflict_name: None,
        });
        assert!(
            matches!(out.outcome, Outcome::Applied | Outcome::Merged),
            "{out:?}"
        );
        out
    }

    fn file(outer: &TempDir) -> Vec<u8> {
        std::fs::read(outer.path().join("vault/Notes.md")).unwrap()
    }

    #[test]
    fn versions_list_the_current_file_and_each_writer_newest_first() {
        let (_outer, mut vault) = fixture("v0\n");
        let first = revision_now(&vault);
        let by_agent = write_as(&mut vault, "agent-x", "v1\n").revision.unwrap();
        let by_app = write_as(&mut vault, "app", "v2\n").revision.unwrap();

        let versions = vault.versions(&ID.to_owned()).unwrap();
        let listed: Vec<_> = versions
            .iter()
            .map(|v| (v.revision.as_str(), v.writer.as_str(), v.source))
            .collect();
        assert_eq!(
            listed,
            [
                (by_app.as_str(), "app", VersionSource::Current),
                (by_agent.as_str(), "agent-x", VersionSource::Change),
                // The file as it was before any write has no journal line, only its snapshot.
                (first.as_str(), "", VersionSource::Snapshot),
            ]
        );
        assert_eq!(versions[1].kind, "applied");
        assert_eq!(
            vault.version_bytes(&ID.to_owned(), &by_agent).unwrap(),
            page("v1\n")
        );
        assert_eq!(
            vault.version_bytes(&ID.to_owned(), &first).unwrap(),
            page("v0\n")
        );
    }

    #[test]
    fn a_direct_write_is_the_current_version_with_no_writer() {
        let (outer, vault) = fixture("v0\n");
        outer.write("vault/Notes.md", &page("typed elsewhere\n"));
        let versions = vault.versions(&ID.to_owned()).unwrap();
        assert_eq!(versions[0].writer, "");
        assert_eq!(versions[0].kind, "direct");
        assert_eq!(versions[0].source, VersionSource::Current);
    }

    #[test]
    fn a_revision_nobody_stored_is_not_found() {
        let (_outer, vault) = fixture("v0\n");
        let missing = "0".repeat(64);
        assert!(matches!(
            vault.version_bytes(&ID.to_owned(), &missing),
            Err(VaultError::NotFound(_))
        ));
        assert!(matches!(
            vault.versions(&"nope".to_owned()),
            Err(VaultError::NotFound(_))
        ));
    }

    #[test]
    fn the_inbox_lists_the_agents_change_and_not_the_apps() {
        let (_outer, mut vault) = fixture("v0\n");
        let first = revision_now(&vault);
        let by_agent = write_as(&mut vault, "agent-x", "v1\n").revision.unwrap();
        write_as(&mut vault, "app", "v2\n");

        let changes = vault.agent_changes(0).unwrap();
        assert_eq!(
            changes,
            [AgentChange {
                page_id: ID.into(),
                path: "Notes.md".into(),
                t_ms: changes[0].t_ms,
                writer: "agent-x".into(),
                kind: "applied".into(),
                old: Some(first),
                new: Some(by_agent),
                action: None,
            }]
        );
        assert!(
            vault.agent_changes(u64::MAX).unwrap().is_empty(),
            "since is a lower bound"
        );
    }

    #[test]
    fn an_unreadable_journal_is_an_error_and_not_an_empty_inbox() {
        let (_outer, mut vault) = fixture("v0\n");
        write_as(&mut vault, "agent-x", "v1\n");
        // a directory where a day's segment should be cannot be read, whoever runs the test
        std::fs::create_dir(vault.state_dir().join("journal/2999-01-01.jsonl")).unwrap();
        assert!(matches!(vault.agent_changes(0), Err(VaultError::Io { .. })));
    }

    /// The plan leaves the schema alone, so a property another process adds before the write is merged with, not undone.
    #[test]
    fn a_schema_change_that_lands_while_a_restore_is_planned_is_kept() {
        let database = |name: &str, body: &str| {
            format!(
                "---\nid: {ID}\nkind: database\ndatabase:\n  properties:\n    - id: a\n      name: {name}\n      type: text\n  views: []\n---\n{body}"
            )
        };
        let outer = TempDir::new("versions-schema");
        outer.write("vault/Notes.md", database("One", "old\n").as_bytes());
        let mut vault = open(&outer);
        let first = revision_now(&vault);
        let replace = |vault: &mut Vault, writer: &str, text: String| {
            let request = WriteRequest {
                path: "Notes.md".into(),
                base: Some(revision_now(vault)),
                change: Change::Replace {
                    bytes: text.into_bytes(),
                },
                writer: writer.into(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::Reject,
                tag: None,
                conflict_name: None,
            };
            assert_eq!(vault.write(request).outcome, Outcome::Applied);
        };
        replace(&mut vault, "agent-x", database("One", "new\n"));
        let plan = vault.plan_restore(&ID.to_owned(), &first).unwrap();
        assert!(!plan.changes_schema());
        replace(&mut open(&outer), "app", database("Two", "new\n"));
        let out = vault.write_rewrite(plan, "agent-x", OnConflict::Reject);
        assert_eq!(out.outcome, Outcome::Merged, "{out:?}");
        let text = String::from_utf8(file(&outer)).unwrap();
        assert!(
            text.contains("name: Two") && text.ends_with("old\n"),
            "{text}"
        );
        assert!(
            vault
                .plan_restore(&ID.to_owned(), &first)
                .unwrap()
                .changes_schema()
        );
    }

    /// An adopt from the hub is journaled as `sync` unless an agent wrote it on the hub, then under the agent's
    /// name; the hub's own writes are `hub`. Only the agent's appears in the inbox.
    #[test]
    fn the_inbox_leaves_out_adopts_nobody_is_named_for_and_the_hub_s_writes() {
        let (_outer, mut vault) = fixture("v0\n");
        write_as(&mut vault, "sync", "v1\n");
        write_as(&mut vault, "hub", "v2\n");
        let by_agent = write_as(&mut vault, "agent", "v3\n").revision.unwrap();
        let changes = vault.agent_changes(0).unwrap();
        assert_eq!(
            changes
                .iter()
                .map(|c| (c.writer.as_str(), c.new.as_deref()))
                .collect::<Vec<_>>(),
            [("agent", Some(by_agent.as_str()))]
        );
    }

    #[test]
    fn restoring_brings_the_old_bytes_back_and_is_itself_a_version() {
        let (outer, mut vault) = fixture("v0\n");
        let first = revision_now(&vault);
        write_as(&mut vault, "agent-x", "v1\n");
        let latest = write_as(&mut vault, "app", "v2\n").revision.unwrap();

        let out = vault.restore_version(&ID.to_owned(), &first, "app", OnConflict::Copy);
        assert!(matches!(out.outcome, Outcome::Applied), "{out:?}");
        assert_eq!(out.revision.as_deref(), Some(first.as_str()));
        assert_eq!(file(&outer), page("v0\n"));

        let versions = vault.versions(&ID.to_owned()).unwrap();
        assert_eq!(versions[0].revision, first);
        assert_eq!(versions[0].writer, "app");
        assert_eq!(versions[0].source, VersionSource::Current);
        assert!(
            versions.iter().any(|v| v.revision == latest),
            "what the restore replaced stays listed"
        );
    }

    #[test]
    fn restoring_a_revision_that_is_gone_refuses_and_changes_nothing() {
        let (outer, mut vault) = fixture("v0\n");
        let before = file(&outer);
        let out = vault.restore_version(&ID.to_owned(), &"1".repeat(64), "app", OnConflict::Copy);
        assert_eq!(out.outcome, Outcome::Rejected);
        assert_eq!(out.code, Some(RejectCode::NotFound));
        assert_eq!(file(&outer), before);
    }

    #[test]
    fn reverting_undoes_the_agents_change_and_keeps_a_later_edit() {
        let (outer, mut vault) = fixture("alpha\n\nbeta\n\ngamma\n");
        let first = revision_now(&vault);
        let by_agent = write_as(&mut vault, "agent-x", "alpha\n\nBETA\n\ngamma\n")
            .revision
            .unwrap();
        write_as(&mut vault, "app", "alpha\n\nBETA\n\nGAMMA\n");

        let out = vault.revert_change(&ID.to_owned(), Some(&first), &by_agent, "app");
        assert!(
            matches!(out.outcome, Outcome::Applied | Outcome::Merged),
            "{out:?}"
        );
        assert_eq!(file(&outer), page("alpha\n\nbeta\n\nGAMMA\n"));
    }

    #[test]
    fn reverting_over_a_conflicting_edit_refuses_with_the_text_and_changes_nothing() {
        let (outer, mut vault) = fixture("alpha\n\nbeta\n\ngamma\n");
        let first = revision_now(&vault);
        let by_agent = write_as(&mut vault, "agent-x", "alpha\n\nBETA\n\ngamma\n")
            .revision
            .unwrap();
        write_as(&mut vault, "app", "alpha\n\nbeta two\n\ngamma\n");
        let before = file(&outer);
        let files_before = std::fs::read_dir(outer.path().join("vault"))
            .unwrap()
            .count();

        let out = vault.revert_change(&ID.to_owned(), Some(&first), &by_agent, "app");
        assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
        let message = out.message.unwrap();
        assert!(message.contains("beta two"), "{message}");
        assert_eq!(file(&outer), before);
        assert_eq!(
            std::fs::read_dir(outer.path().join("vault"))
                .unwrap()
                .count(),
            files_before,
            "no conflict copy"
        );
    }

    #[test]
    fn a_write_that_lands_while_a_revert_is_merged_is_kept() {
        let (outer, mut vault) = fixture("alpha\n\nbeta\n\ngamma\n");
        let first = revision_now(&vault);
        let by_agent = write_as(&mut vault, "agent-x", "alpha\n\nBETA\n\ngamma\n")
            .revision
            .unwrap();

        // the revert is merged on the file as it is now ...
        let plan = plan_revert(&vault, &ID.to_owned(), Some(&first), &by_agent).unwrap();
        // ... and before it is written, another process (the CLI) edits another block
        let mut other = open(&outer);
        write_as(&mut other, "cli", "alpha\n\nBETA\n\ngamma two\n");

        let out = vault.write_rewrite(plan, "app", OnConflict::Copy);
        assert!(
            matches!(out.outcome, Outcome::Merged),
            "the write moved on since the merge: {out:?}"
        );
        assert_eq!(
            file(&outer),
            page("alpha\n\nbeta\n\ngamma two\n"),
            "the agent's change undone, the other write kept"
        );
    }

    /// What the app's Undo of a revert needs: the revision of the file the revert's result was built on. An applied write
    /// names it as `base`; a write that another process overtook is `Merged` and names the file it found as `against`.
    #[test]
    fn a_revert_names_the_file_it_was_built_on_whether_it_applied_or_merged() {
        let (outer, mut vault) = fixture("alpha\n\nbeta\n\ngamma\n");
        let first = revision_now(&vault);
        let by_agent = write_as(&mut vault, "agent-x", "alpha\n\nBETA\n\ngamma\n")
            .revision
            .unwrap();

        // applied: nothing landed between the plan and the write
        let plan = plan_revert(&vault, &ID.to_owned(), Some(&first), &by_agent).unwrap();
        let base = plan.base.clone();
        assert_eq!(
            base, by_agent,
            "planned on the file as it is under the lock"
        );
        let out = vault.write_rewrite(plan, "app", OnConflict::Copy);
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            (out.against.as_deref(), out.base.as_deref()),
            (None, Some(base.as_str()))
        );

        // merged: another process writes after the plan
        let reverted = out.revision.unwrap();
        let plan = plan_revert(&vault, &ID.to_owned(), Some(&reverted), &by_agent)
            .expect("putting the agent's change back is a clean merge");
        let base = plan.base.clone();
        assert_eq!(base, reverted);
        let landed = write_as(&mut open(&outer), "cli", "alpha\n\nbeta\n\ngamma two\n")
            .revision
            .unwrap();
        let out = vault.write_rewrite(plan, "app", OnConflict::Copy);
        assert_eq!(out.outcome, Outcome::Merged, "{out:?}");
        assert_eq!(
            out.base.as_deref(),
            Some(base.as_str()),
            "what the plan was built on"
        );
        assert_eq!(
            out.against.as_deref(),
            Some(landed.as_str()),
            "the file the write found: the one an undo goes back to"
        );
        assert_ne!(base, landed);
    }

    /// A restore reads the page, then writes under the lock. When another process edits the same block in between,
    /// `Reject` (an unattended agent) writes nothing and leaves no conflict copy; `Copy` keeps one.
    #[test]
    fn a_restore_overtaken_by_an_overlapping_write_honours_on_conflict() {
        let (outer, mut vault) = fixture("alpha\n\nbeta\n\ngamma\n");
        let first = revision_now(&vault);
        write_as(&mut vault, "agent-x", "alpha\n\nBETA\n\ngamma\n");
        let restored = version_bytes(&vault, &ID.to_owned(), &first).unwrap();
        let read = vault.read_page(&PageRef::Id(ID.into())).unwrap();
        // between the restore's read and its write, another process edits the block the restore puts back
        write_as(
            &mut open(&outer),
            "cli",
            "alpha\n\nbeta by the cli\n\ngamma\n",
        );
        let before = file(&outer);
        let files_before = std::fs::read_dir(outer.path().join("vault"))
            .unwrap()
            .count();

        let out = replace_on(
            &mut vault,
            read.path.clone(),
            read.revision.clone(),
            restored.clone(),
            "bot",
            OnConflict::Reject,
        );
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::Conflict)),
            "{out:?}"
        );
        assert_eq!(file(&outer), before);
        assert_eq!(
            std::fs::read_dir(outer.path().join("vault"))
                .unwrap()
                .count(),
            files_before,
            "no conflict copy"
        );

        // control: the default keeps the restore as a copy
        let out = replace_on(
            &mut vault,
            read.path,
            read.revision,
            restored,
            "bot",
            OnConflict::Copy,
        );
        assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
        assert_eq!(
            std::fs::read_dir(outer.path().join("vault"))
                .unwrap()
                .count(),
            files_before + 1
        );
    }

    #[test]
    fn a_creation_cannot_be_reverted() {
        let (outer, mut vault) = fixture("v0\n");
        let first = revision_now(&vault);
        let before = file(&outer);
        let out = vault.revert_change(&ID.to_owned(), None, &first, "app");
        assert_eq!(out.outcome, Outcome::Rejected);
        assert!(out.message.unwrap().contains("trash"));
        assert_eq!(file(&outer), before);
    }

    #[test]
    fn a_snapshot_whose_bytes_no_longer_match_its_name_is_not_listed() {
        let (_outer, mut vault) = fixture("v0\n");
        write_as(&mut vault, "agent-x", "v1\n");
        let snapshots = vault.history.snapshots(ID).unwrap();
        assert!(!snapshots.is_empty());
        fs::write(&snapshots[0].path, b"").unwrap();
        let versions = vault.versions(&ID.to_owned()).unwrap();
        for version in &versions {
            assert!(
                vault
                    .version_bytes(&ID.to_owned(), &version.revision)
                    .is_ok(),
                "{version:?} is listed but cannot be read"
            );
        }
    }

    #[test]
    fn a_renamed_page_keeps_its_versions_from_before_the_move() {
        let (_outer, mut vault) = fixture("v0\n");
        let by_agent = write_as(&mut vault, "agent-x", "v1\n").revision.unwrap();
        let out = vault.rename_page(&ID.to_owned(), "Renamed", "app");
        assert!(
            matches!(out.outcome, Outcome::Applied | Outcome::Merged),
            "{out:?}"
        );
        let versions = vault.versions(&ID.to_owned()).unwrap();
        let before_the_move = versions.iter().find(|v| v.revision == by_agent).unwrap();
        assert_eq!(
            before_the_move.writer, "agent-x",
            "the move's `created` line does not take over"
        );
        assert_eq!(versions[0].source, VersionSource::Current);
    }
}
