//! Restore according to the journal’s earlier move. Use the previous parent
//! only while a live page still owns its folder; otherwise restore at the top level.
//!
//! Every operation here runs under one `LockGuard` and journals what it moves or removes
//! as `deleted` and `created` lines, after the `intent` lines and before the `commit` ones,
//! as `rename_page` does. A page file with an `id:` keeps it; a page without one keeps the id
//! the index gave it, because the path index follows the move (`remap_path_index`).
//!
//! A page's own file is the commit point of a restore and of a deletion; a failure before it
//! undoes the moves already made (restore) or leaves the page where it was (deletion), and a
//! failure after it is a warning.

use crate::journal::{Change as JournalChange, Kind};
use crate::lock::{LockError, LockGuard};
use crate::rename::{files_below, move_one, move_steps};
use crate::session::{Vault, save_path_index};
use crate::write::{copy_belongs_to, fold_name, is_writer_name, page_trash_stem, trash_name};
use crate::{paths, read};
use basa_core::model::{PageId, PageMeta};
use basa_core::ops::{BaseStore, Outcome, RejectCode, Revision, revision_of};
use basa_core::tree::{children_of, trashed_pages};
use basa_core::vault_paths::{
    self, TRASH_DIR, basename, dirname, is_in_trash, join_path, strip_extension,
};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

/// The result of a trash operation. `Applied` when it happened, `Rejected` when it was refused;
/// `trash.empty` that stops at a failure is `Rejected` with `paths` and `removed` holding what it
/// had already deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct TrashOutcome {
    pub outcome: Outcome,
    /// The vault-relative paths that landed, in order: where a trashed folder page or a restored
    /// page now is, or what was deleted.
    pub paths: Vec<String>,
    /// The revision after the call of every page file the operation wrote or moved.
    pub revisions: BTreeMap<PageId, Revision>,
    /// Ids of the pages whose path or content changed.
    pub changed: Vec<PageId>,
    /// Ids of the pages that are gone.
    pub removed: Vec<PageId>,
    pub code: Option<RejectCode>,
    /// The `detail.reason` of a refusal, as the write path names it (`not_in_trash`, ...).
    pub reason: Option<String>,
    pub message: Option<String>,
    /// Failures after the commit point (`dir_sync`, `journal`, `cleanup`, `index`, `history`,
    /// `order`).
    pub warnings: Vec<String>,
}

impl TrashOutcome {
    fn applied() -> Self {
        TrashOutcome {
            outcome: Outcome::Applied,
            paths: Vec::new(),
            revisions: BTreeMap::new(),
            changed: Vec::new(),
            removed: Vec::new(),
            code: None,
            reason: None,
            message: None,
            warnings: Vec::new(),
        }
    }

    fn rejected(code: RejectCode, reason: &str, message: impl Into<String>) -> Self {
        TrashOutcome {
            outcome: Outcome::Rejected,
            code: Some(code),
            reason: Some(reason.to_owned()),
            message: Some(message.into()),
            ..Self::applied()
        }
    }

    /// A refusal as the `Err` of a helper; boxed because an outcome is large.
    fn refused(code: RejectCode, reason: &str, message: impl Into<String>) -> Box<Self> {
        Box::new(Self::rejected(code, reason, message))
    }
}

/// A page in the trash for the Trash view (`Vault::trash_entries`).
#[derive(Debug, Clone, PartialEq)]
pub struct TrashEntry {
    pub id: PageId,
    /// The display title.
    pub title: String,
    pub icon: Option<String>,
    /// The page's path in `.trash/`.
    pub path: String,
    /// Unix ms: when the move into the trash was journaled, else the file's modification time
    /// (a move keeps it, so it is when the page was last edited).
    pub trashed_at: f64,
    /// The live parent a restore would put the page under; `None` is the top level.
    pub restore_to: Option<PageId>,
}

// ---------------------------------------------------------------------------------------------
// Shared pieces
// ---------------------------------------------------------------------------------------------

fn push_warning(warnings: &mut Vec<String>, code: &str) {
    if !warnings.iter().any(|w| w == code) {
        warnings.push(code.to_owned());
    }
}

/// The vault lock, and the checks every operation starts with: a writer name and the state
/// directory (the journal and the history live there).
pub(crate) fn acquire(vault: &Vault, writer: &str) -> Result<LockGuard, Box<TrashOutcome>> {
    if !is_writer_name(writer) {
        return Err(TrashOutcome::refused(
            RejectCode::Invalid,
            "bad_writer",
            format!("writer {writer:?} is not [A-Za-z0-9_-]{{1,32}}"),
        ));
    }
    let guard = LockGuard::acquire(&vault.root).map_err(|error| {
        let (code, reason) = match &error {
            LockError::Timeout { .. } => (RejectCode::LockTimeout, "lock_timeout"),
            LockError::AlreadyHeld => (RejectCode::Internal, "lock"),
            LockError::Io { .. } => (RejectCode::Io, "lock"),
        };
        TrashOutcome::refused(code, reason, error.to_string())
    })?;
    if !vault.state_dir.is_dir() {
        return Err(TrashOutcome::refused(
            RejectCode::Io,
            "state_dir",
            format!(
                "the state directory {} no longer exists",
                vault.state_dir.display()
            ),
        ));
    }
    Ok(guard)
}

fn io_refusal(reason: &str, error: impl std::fmt::Display) -> TrashOutcome {
    TrashOutcome::rejected(RejectCode::Io, reason, error.to_string())
}

/// A page's folder: where its subpages live, and for a folder-only page the page itself.
fn folder_of(vault: &Vault, meta: &PageMeta) -> String {
    if vault.index.folder_only.contains(&meta.id) {
        meta.path.clone()
    } else {
        strip_extension(&meta.path).to_owned()
    }
}

/// A page at the top of the trash: its file (none for a folder-only page) and its folder.
struct Entry {
    file: Option<String>,
    folder: String,
}

impl Entry {
    /// The page file's name without the extension, or the folder's name.
    fn name(&self) -> &str {
        basename(&self.folder)
    }
}

/// The page `id` as an entry of the trash, or the refusal. Only a page that was trashed itself
/// is one: the subpages that went with it are restored and deleted with it.
fn trash_entry(vault: &Vault, id: &str) -> Result<Entry, Box<TrashOutcome>> {
    let Some(meta) = vault.index.state.pages.get(id) else {
        return Err(TrashOutcome::refused(
            RejectCode::NotFound,
            "not_found",
            format!("no page has the id {id}"),
        ));
    };
    if !is_in_trash(&meta.path) {
        return Err(TrashOutcome::refused(
            RejectCode::Invalid,
            "not_in_trash",
            format!("{} is not in the trash", meta.path),
        ));
    }
    if meta.trashed_at.is_none() {
        return Err(TrashOutcome::refused(
            RejectCode::Invalid,
            "trashed_with_parent",
            format!(
                "{} was trashed with its parent page; act on the parent",
                meta.path
            ),
        ));
    }
    let folder_only = vault.index.folder_only.contains(id);
    Ok(Entry {
        file: (!folder_only).then(|| meta.path.clone()),
        folder: folder_of(vault, meta),
    })
}

/// The names of the conflict copies of the entry's page file, in `.trash/`, sorted.
fn copies_of(root: &Path, entry: &Entry) -> Vec<String> {
    let Some(file) = &entry.file else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(root.join(TRASH_DIR)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|name| copy_belongs_to(file, name))
        .collect();
    names.sort();
    names
}

fn is_dir(root: &Path, rel: &str) -> bool {
    fs::symlink_metadata(root.join(rel)).is_ok_and(|m| m.is_dir())
}

/// A page whose folder is `dir` and that is not in the trash, with `dir` compared without regard
/// to case as the layout compares names.
fn live_page_at<'a>(vault: &'a Vault, dir: &str) -> Option<&'a PageMeta> {
    let wanted = fold_name(dir);
    vault.index.state.pages.values().find(|page| {
        page.trashed_at.is_none()
            && !is_in_trash(&page.path)
            && fold_name(&folder_of(vault, page)) == wanted
    })
}

/// Where the page came from, by the journal's record of its move into the trash: the path it
/// had without its extension (`Foo/Bar`) and when it moved. A page file is looked up by its own
/// revision; a folder page has no file, so by the first file below its folder the move
/// journaled (`trash_folder_page`). `None` when there is no record (the journal keeps seven
/// days and is local to this machine).
fn original_of(vault: &Vault, entry: &Entry) -> Option<(String, u64)> {
    let root = &vault.root;
    if let Some(file) = &entry.file {
        let revision = revision_of(&read::read_file(root, file).ok()?);
        let moved = vault.journal.moved_from(file, &revision).ok()??;
        return Some((strip_extension(&moved.from).to_owned(), moved.t));
    }
    for rel in files_below(root, &entry.folder) {
        let Some(suffix) = rel.strip_prefix(&format!("{}/", entry.folder)) else {
            continue;
        };
        let Ok(bytes) = read::read_file(root, &rel) else {
            continue;
        };
        let Some(moved) = vault
            .journal
            .moved_from(&rel, &revision_of(&bytes))
            .ok()
            .flatten()
        else {
            continue;
        };
        if let Some(folder) = moved.from.strip_suffix(&format!("/{suffix}")) {
            return Some((folder.to_owned(), moved.t));
        }
    }
    None
}

/// Return the previous live parent and its folder, or the vault root when none remains.
fn restore_parent<'a>(vault: &'a Vault, original: Option<&str>) -> (String, Option<&'a PageMeta>) {
    let dir = original.map_or("", dirname);
    if !dir.is_empty()
        && let Some(parent) = live_page_at(vault, dir)
    {
        return (folder_of(vault, parent), Some(parent));
    }
    (String::new(), None)
}

/// `wanted`, else `wanted 2`, `wanted 3`, ... for the first name that no entry of `dir` has,
/// whatever its extension (a page is a file `name.md`, a folder `name`, or both), compared
/// without regard to case (FORMAT: duplicate names get numeric suffixes).
fn free_name(root: &Path, dir: &str, wanted: &str) -> io::Result<String> {
    let folder = if dir.is_empty() {
        root.to_path_buf()
    } else {
        match paths::resolve(root, dir) {
            Ok(folder) => folder,
            Err(paths::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(wanted.to_owned());
            }
            Err(error) => return Err(io::Error::other(error)),
        }
    };
    let mut used: HashSet<String> = HashSet::new();
    match fs::read_dir(&folder) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = fold_name(&entry.file_name().to_string_lossy());
                used.insert(fold_name(strip_extension(&name)));
                used.insert(name);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut name = wanted.to_owned();
    let mut number = 2;
    while used.contains(&fold_name(&name)) {
        name = format!("{wanted} {number}");
        number += 1;
    }
    Ok(name)
}

/// The path index holds the id of a page whose file has no `id:`, by path (FORMAT ST-2): the
/// entries at and below each moved path follow it, so the page keeps its id. Saves the index;
/// `false` when that failed (an `index` warning: the moved pages would get new ids at the next
/// open).
pub(crate) fn remap_path_index(vault: &mut Vault, moves: &[(String, String)]) -> bool {
    fn remap<V>(map: &mut BTreeMap<String, V>, moves: &[(String, String)]) {
        let moved: Vec<(String, String)> = map
            .keys()
            .filter_map(|key| {
                moves.iter().find_map(|(from, to)| {
                    if key == from {
                        Some((key.clone(), to.clone()))
                    } else {
                        key.strip_prefix(&format!("{from}/"))
                            .map(|rest| (key.clone(), format!("{to}/{rest}")))
                    }
                })
            })
            .collect();
        let values: Vec<(String, V)> = moved
            .into_iter()
            .filter_map(|(key, to)| map.remove(&key).map(|value| (to, value)))
            .collect();
        map.extend(values);
    }
    let index = &mut vault.index.path_index;
    remap(&mut index.ids, moves);
    remap(&mut index.file_ids, moves);
    remap(&mut index.replaces, moves);
    remap(&mut index.order_keys, moves);
    save_path_index(&vault.state_dir, &vault.index.path_index).is_ok()
}

/// The `deleted` and `created` journal changes of a move of the file at `from` to `to`; `None`
/// when `from` cannot be read, so there is no revision to name.
pub(crate) fn move_changes(
    root: &Path,
    from: &str,
    to: &str,
    writer: &str,
) -> Option<(JournalChange, JournalChange)> {
    let revision = revision_of(&read::read_file(root, from).ok()?);
    Some(move_pair(from, to, revision, writer))
}

fn move_pair(
    from: &str,
    to: &str,
    revision: Revision,
    writer: &str,
) -> (JournalChange, JournalChange) {
    let change = |path: &str, old: Option<Revision>, new: Option<Revision>, kind| JournalChange {
        path: path.to_owned(),
        old,
        new,
        kind,
        writer: writer.to_owned(),
        op: None,
    };
    (
        change(from, Some(revision.clone()), None, Kind::Deleted),
        change(to, None, Some(revision), Kind::Created),
    )
}

/// Journal lines of one phase for every change, counting a new segment.
pub(crate) fn journal_all(
    vault: &Vault,
    guard: &LockGuard,
    commit: bool,
    changes: &[&JournalChange],
    new_segment: &mut bool,
) -> io::Result<()> {
    for change in changes {
        let appended = if commit {
            vault.journal.commit(guard, change)?
        } else {
            vault.journal.intent(guard, change)?
        };
        *new_segment |= appended.new_segment;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// A reviewed move, exactly as planned
// ---------------------------------------------------------------------------------------------

/// The renames that take a page into the trash, chosen now and never changed afterwards: the
/// conflict copies, the subpage folder, then the page file (the commit point). `file` is `None`
/// for a folder-only page. The destinations share one free stem, as `Change::Trash` picks them.
pub(crate) fn plan_trash_moves(
    root: &Path,
    file: Option<&str>,
    folder: &str,
    copies: &[String],
) -> io::Result<Vec<(String, String)>> {
    let stem = page_trash_stem(root, basename(folder))?;
    let mut moves = Vec::new();
    for copy in copies {
        let name = format!("{stem}{}", &basename(copy)[basename(folder).len()..]);
        moves.push((
            copy.clone(),
            format!("{TRASH_DIR}/{}", trash_name(root, &name, false)?),
        ));
    }
    if is_dir(root, folder) {
        moves.push((folder.to_owned(), format!("{TRASH_DIR}/{stem}")));
    }
    if let Some(file) = file {
        let extension = &file[folder.len()..];
        moves.push((file.to_owned(), format!("{TRASH_DIR}/{stem}{extension}")));
    }
    Ok(moves)
}

/// Where `path` goes under `moves`, each a file or a folder rename.
pub(crate) fn moved_path(path: &str, moves: &[(String, String)]) -> Option<String> {
    moves.iter().find_map(|(from, to)| {
        if path == from {
            Some(to.clone())
        } else {
            path.strip_prefix(from.as_str())
                .filter(|rest| rest.starts_with('/'))
                .map(|rest| format!("{to}{rest}"))
        }
    })
}

/// Performs a planned set of renames under the caller's lock: journal intents for `files`, the
/// renames (all of them or none), commit lines and the path index. `files` are every file that
/// moves, by path before the move. `Ok` holds warnings from after the commit point.
pub(crate) fn move_planned(
    vault: &mut Vault,
    guard: &LockGuard,
    moves: &[(String, String)],
    files: &[String],
    writer: &str,
) -> Result<Vec<String>, (RejectCode, String)> {
    let root = vault.root.clone();
    // Every file, whatever its size: each has to carry the action's correlation.
    let pairs = files
        .iter()
        .filter_map(|from| Some((from, moved_path(from, moves)?)))
        .map(|(from, to)| {
            let bytes = fs::read(root.join(from))
                .map_err(|error| (RejectCode::Io, format!("{from}: {error}")))?;
            Ok(move_pair(from, &to, revision_of(&bytes), writer))
        })
        .collect::<Result<Vec<_>, (RejectCode, String)>>()?;
    let changes: Vec<&JournalChange> = pairs
        .iter()
        .flat_map(|(deleted, created)| [deleted, created])
        .collect();
    let mut new_segment = false;
    journal_all(vault, guard, false, &changes, &mut new_segment)
        .map_err(|error| (RejectCode::Io, error.to_string()))?;
    let mut warnings = Vec::new();
    move_steps(&root, moves, &mut warnings)?;
    // The commit point is passed.
    if journal_all(vault, guard, true, &changes, &mut new_segment).is_err() {
        push_warning(&mut warnings, "journal");
    }
    if new_segment && vault.journal.prune(guard).is_err() {
        push_warning(&mut warnings, "cleanup");
    }
    if !remap_path_index(vault, moves) {
        push_warning(&mut warnings, "index");
    }
    Ok(warnings)
}

// ---------------------------------------------------------------------------------------------
// Trash a folder page
// ---------------------------------------------------------------------------------------------

/// Move a folder-only page, which has no file for `Change::Trash` to move, with everything below
/// it into `.trash/`. The pages under it keep their bytes and ids. Refused: a page that is
/// not a folder page (`not_folder_only`), one already in the trash (`in_trash`), and the
/// attachments folder (`attachments_folder`), which links to attachments point into.
pub(crate) fn trash_folder_page(vault: &mut Vault, id: &PageId, writer: &str) -> TrashOutcome {
    let guard = match acquire(vault, writer) {
        Ok(guard) => guard,
        Err(refusal) => return *refusal,
    };
    let outcome = trash_folder_locked(vault, &guard, id, writer);
    drop(guard);
    outcome
}

fn trash_folder_locked(
    vault: &mut Vault,
    guard: &LockGuard,
    id: &PageId,
    writer: &str,
) -> TrashOutcome {
    let refuse =
        |code, reason: &str, message: String| TrashOutcome::rejected(code, reason, message);
    let Some(meta) = vault.index.state.pages.get(id) else {
        return refuse(
            RejectCode::NotFound,
            "not_found",
            format!("no page has the id {id}"),
        );
    };
    if !vault.index.folder_only.contains(id) {
        return refuse(
            RejectCode::Invalid,
            "not_folder_only",
            format!("{} has a file; trash it with its file", meta.path),
        );
    }
    if is_in_trash(&meta.path) {
        return refuse(
            RejectCode::Invalid,
            "in_trash",
            format!("{} is already in the trash", meta.path),
        );
    }
    let folder = meta.path.clone();
    if folder.eq_ignore_ascii_case(vault_paths::ATTACHMENTS_DIR) {
        return refuse(
            RejectCode::Invalid,
            "attachments_folder",
            format!("{folder} holds the attachments that pages link to; it is not trashed"),
        );
    }
    let root = vault.root.clone();
    let destination = match page_trash_stem(&root, basename(&folder)) {
        Ok(name) => format!("{TRASH_DIR}/{name}"),
        Err(error) => return io_refusal("trash", error),
    };
    // Every Markdown file below the folder moves, and reads as coordinated afterwards.
    let pairs: Vec<(JournalChange, JournalChange)> = files_below(&root, &folder)
        .into_iter()
        .filter_map(|from| {
            let to = format!("{destination}{}", &from[folder.len()..]);
            move_changes(&root, &from, &to, writer)
        })
        .collect();
    let changes: Vec<&JournalChange> = pairs
        .iter()
        .flat_map(|(deleted, created)| [deleted, created])
        .collect();
    let mut new_segment = false;
    if let Err(error) = journal_all(vault, guard, false, &changes, &mut new_segment) {
        return io_refusal("journal", error);
    }
    let mut warnings = Vec::new();
    if let Err(error) = move_one(&root, &folder, &destination, &mut warnings) {
        return TrashOutcome::rejected(RejectCode::Io, "trash", error.to_string());
    }
    // The commit point is passed.
    if journal_all(vault, guard, true, &changes, &mut new_segment).is_err() {
        push_warning(&mut warnings, "journal");
    }
    if new_segment && vault.journal.prune(guard).is_err() {
        push_warning(&mut warnings, "cleanup");
    }
    if !remap_path_index(vault, &[(folder, destination.clone())]) {
        push_warning(&mut warnings, "index");
    }
    let (changed, removed) = vault.refresh(&[], &[]);
    let mut outcome = TrashOutcome::applied();
    outcome.paths.push(destination);
    outcome.changed = changed;
    outcome.removed = removed;
    outcome.warnings = warnings;
    outcome
}

// ---------------------------------------------------------------------------------------------
// Restore
// ---------------------------------------------------------------------------------------------

/// Bring page `id` back from the trash with its subpages and conflict copies. Where: the
/// folder it was moved from when a page that is not in the trash still has that folder, else the
/// top level. A name already taken there gets a numeric suffix. The bytes and the id do not
/// change. When the page lands among siblings that have `order:` keys it is put last, which
/// writes its key (FORMAT KEY-10); that write failing is an `order` warning, the restore stands.
pub(crate) fn restore_page(vault: &mut Vault, id: &PageId, writer: &str) -> TrashOutcome {
    let guard = match acquire(vault, writer) {
        Ok(guard) => guard,
        Err(refusal) => return *refusal,
    };
    let mut outcome = restore_locked(vault, &guard, id, writer);
    drop(guard);
    if outcome.outcome != Outcome::Applied {
        return outcome;
    }
    // A move to the Trash that the assistant made is settled by this: a later one is not it.
    if vault.note_trash_restored(id).is_err() {
        push_warning(&mut outcome.warnings, "cleanup");
    }
    // Last among keyed siblings: the write takes the lock again.
    let Some(parent) = vault
        .index
        .state
        .pages
        .get(id)
        .map(|page| page.parent_id.clone())
    else {
        return outcome;
    };
    let siblings = children_of(&vault.index.state.pages, parent.as_deref(), false);
    let keyed = siblings
        .iter()
        .any(|page| page.id != *id && page.order_key.is_some());
    let last = siblings.len().saturating_sub(1);
    if keyed {
        let ordered = crate::reorder::reorder(vault, id, last, writer);
        if matches!(ordered.outcome, Outcome::Applied | Outcome::Merged) {
            outcome.changed.extend(ordered.revisions.keys().cloned());
            outcome.revisions.extend(ordered.revisions);
        } else {
            push_warning(&mut outcome.warnings, "order");
        }
    }
    outcome.changed.sort();
    outcome.changed.dedup();
    outcome
}

fn restore_locked(vault: &mut Vault, guard: &LockGuard, id: &PageId, writer: &str) -> TrashOutcome {
    let entry = match trash_entry(vault, id) {
        Ok(entry) => entry,
        Err(refusal) => return *refusal,
    };
    let root = vault.root.clone();
    let own = match &entry.file {
        Some(file) => match read::read_file(&root, file) {
            Ok(bytes) => Some(bytes),
            Err(paths::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return TrashOutcome::rejected(
                    RejectCode::NotFound,
                    "not_found",
                    format!("{file} is gone from the workspace"),
                );
            }
            Err(error) => return io_refusal("read", error),
        },
        None => None,
    };
    if let Some(bytes) = &own {
        // The revision leaves in the reply, so the bytes are stored first.
        if let Err(error) = vault.base.put(bytes) {
            return io_refusal("base_store", format!("base store: {error}"));
        }
    }
    let original = original_of(vault, &entry);
    let (directory, _) =
        restore_parent(vault, original.as_ref().map(|(folder, _)| folder.as_str()));
    // The name it had before the trash numbered it, else the name it has now.
    let wanted = original.as_ref().map_or_else(
        || entry.name().to_owned(),
        |(folder, _)| basename(folder).to_owned(),
    );
    let name = match free_name(&root, &directory, &wanted) {
        Ok(name) => name,
        Err(error) => return io_refusal("path", error),
    };
    let new_folder = join_path(&[&directory, &name]);
    let extension = entry
        .file
        .as_ref()
        .map_or("", |file| &file[entry.folder.len()..])
        .to_owned();
    let new_file = entry
        .file
        .as_ref()
        .map(|_| format!("{new_folder}{extension}"));

    // The moves: the conflict copies, the subpage folder, then the page file (the commit point).
    let mut moves: Vec<(String, String)> = Vec::new();
    for copy in copies_of(&root, &entry) {
        let renamed = format!("{name}{}", &copy[entry.name().len()..]);
        moves.push((
            format!("{TRASH_DIR}/{copy}"),
            join_path(&[&directory, &renamed]),
        ));
    }
    let has_folder = is_dir(&root, &entry.folder);
    if has_folder {
        moves.push((entry.folder.clone(), new_folder.clone()));
    }
    if let (Some(from), Some(to)) = (&entry.file, &new_file) {
        moves.push((from.clone(), to.clone()));
    }
    // The Markdown files that move, for the journal: the copies, the page file and every file
    // below the folder.
    let mut files: Vec<(String, String)> = moves
        .iter()
        .filter(|(from, _)| !is_dir(&root, from))
        .cloned()
        .collect();
    if has_folder {
        files.extend(files_below(&root, &entry.folder).into_iter().map(|from| {
            let to = format!("{new_folder}{}", &from[entry.folder.len()..]);
            (from, to)
        }));
    }
    let pairs: Vec<(JournalChange, JournalChange)> = files
        .iter()
        .filter_map(|(from, to)| move_changes(&root, from, to, writer))
        .collect();
    let changes: Vec<&JournalChange> = pairs
        .iter()
        .flat_map(|(deleted, created)| [deleted, created])
        .collect();
    let mut new_segment = false;
    if let Err(error) = journal_all(vault, guard, false, &changes, &mut new_segment) {
        return io_refusal("journal", error);
    }
    let mut warnings = Vec::new();
    if let Err((code, message)) = move_steps(&root, &moves, &mut warnings) {
        return TrashOutcome::rejected(code, "restore", message);
    }
    // The commit point is passed.
    if journal_all(vault, guard, true, &changes, &mut new_segment).is_err() {
        push_warning(&mut warnings, "journal");
    }
    if new_segment && vault.journal.prune(guard).is_err() {
        push_warning(&mut warnings, "cleanup");
    }
    let mut index_moves = Vec::new();
    if has_folder {
        index_moves.push((entry.folder.clone(), new_folder.clone()));
    }
    if let (Some(from), Some(to)) = (&entry.file, &new_file) {
        index_moves.push((from.clone(), to.clone()));
    }
    if !remap_path_index(vault, &index_moves) {
        push_warning(&mut warnings, "index");
    }
    let (changed, removed) = vault.refresh(&[], &[]);
    let mut outcome = TrashOutcome::applied();
    outcome.paths.push(new_file.unwrap_or(new_folder));
    if let Some(bytes) = &own {
        outcome.revisions.insert(id.clone(), revision_of(bytes));
    }
    outcome.changed = changed;
    outcome.removed = removed;
    outcome.warnings = warnings;
    outcome
}

// ---------------------------------------------------------------------------------------------
// Delete forever and empty
// ---------------------------------------------------------------------------------------------

/// Delete page `id`, which is in the trash, for good: its file, its subpage folder, its conflict
/// copies and the local history of it and of every page below it. Attachments are not
/// touched, other pages may use them. Refused with `not_in_trash` for a page that is not in the
/// trash.
pub(crate) fn delete_page_forever(vault: &mut Vault, id: &PageId, writer: &str) -> TrashOutcome {
    let guard = match acquire(vault, writer) {
        Ok(guard) => guard,
        Err(refusal) => return *refusal,
    };
    let entry = match trash_entry(vault, id) {
        Ok(entry) => entry,
        Err(refusal) => return *refusal,
    };
    let mut outcome = TrashOutcome::applied();
    let result = destroy(
        vault,
        &guard,
        writer,
        &doomed_of(&vault.root, &entry),
        &mut outcome,
    );
    drop(guard);
    finish(vault, outcome, result)
}

/// Delete every entry of `.trash/` for good, one at a time, in name order, and stop at the first
/// that cannot be deleted; `paths` and `removed` of the result say what went before it.
pub(crate) fn empty_trash(vault: &mut Vault, writer: &str) -> TrashOutcome {
    let guard = match acquire(vault, writer) {
        Ok(guard) => guard,
        Err(refusal) => return *refusal,
    };
    let root = vault.root.clone();
    let mut names: Vec<String> = Vec::new();
    match fs::read_dir(root.join(TRASH_DIR)) {
        Ok(entries) => {
            for entry in entries.flatten() {
                match entry.file_name().to_str() {
                    Some(name) => names.push(name.to_owned()),
                    None => {
                        return TrashOutcome::rejected(
                            RejectCode::Io,
                            "name",
                            format!(
                                "{TRASH_DIR} has an entry whose name is not UTF-8; it cannot be deleted from here"
                            ),
                        );
                    }
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return io_refusal("trash", error),
    }
    names.sort();
    let mut outcome = TrashOutcome::applied();
    let mut result = Ok(());
    for name in names {
        let rel = format!("{TRASH_DIR}/{name}");
        if fs::symlink_metadata(root.join(&rel)).is_err() {
            continue; // deleted with the page it belongs to
        }
        // A page of the trash goes with its folder and copies; anything else is removed as it is.
        let page = vault
            .index
            .state
            .pages
            .values()
            .find(|page| page.trashed_at.is_some() && (page.path == rel))
            .map(|page| page.id.clone());
        let doomed = match page.and_then(|id| trash_entry(vault, &id).ok()) {
            Some(entry) => doomed_of(&root, &entry),
            None => Doomed {
                prefixes: vec![rel.clone()],
                items: vec![rel],
            },
        };
        result = destroy(vault, &guard, writer, &doomed, &mut outcome);
        if result.is_err() {
            break;
        }
    }
    drop(guard);
    finish(vault, outcome, result)
}

/// What one deletion removes: `items` in the order they are removed (the page file last), and
/// the path prefixes whose pages lose their history.
struct Doomed {
    items: Vec<String>,
    prefixes: Vec<String>,
}

fn doomed_of(root: &Path, entry: &Entry) -> Doomed {
    let mut items: Vec<String> = copies_of(root, entry)
        .into_iter()
        .map(|copy| format!("{TRASH_DIR}/{copy}"))
        .collect();
    if is_dir(root, &entry.folder) {
        items.push(entry.folder.clone());
    }
    if let Some(file) = &entry.file {
        items.push(file.clone());
    }
    Doomed {
        items,
        prefixes: std::iter::once(entry.folder.clone())
            .chain(entry.file.clone())
            .collect(),
    }
}

/// Removes `doomed` under the lock and adds what it removed to `outcome`. The journal gets a
/// `deleted` change for every Markdown file; the history of every page under the prefixes
/// goes with it; the page file is removed last, so a failure before it leaves the page in
/// the trash to be deleted again.
fn destroy(
    vault: &Vault,
    guard: &LockGuard,
    writer: &str,
    doomed: &Doomed,
    outcome: &mut TrashOutcome,
) -> Result<(), Box<TrashOutcome>> {
    let root = &vault.root;
    let mut files: Vec<String> = Vec::new();
    for item in &doomed.items {
        if is_dir(root, item) {
            files.extend(files_below(root, item));
        } else if item.to_lowercase().ends_with(".md") {
            files.push(item.clone());
        }
    }
    let changes: Vec<JournalChange> = files
        .iter()
        .filter_map(|path| {
            let revision = revision_of(&read::read_file(root, path).ok()?);
            Some(JournalChange {
                path: path.clone(),
                old: Some(revision),
                new: None,
                kind: Kind::Deleted,
                writer: writer.to_owned(),
                op: None,
            })
        })
        .collect();
    let refs: Vec<&JournalChange> = changes.iter().collect();
    let mut new_segment = false;
    journal_all(vault, guard, false, &refs, &mut new_segment)
        .map_err(|error| Box::new(io_refusal("journal", error)))?;
    for item in &doomed.items {
        remove_entry(root, item, &mut outcome.warnings)
            .map_err(|error| Box::new(io_refusal("delete", format!("{item}: {error}"))))?;
        outcome.paths.push(item.clone());
    }
    // The commit point is passed.
    if journal_all(vault, guard, true, &refs, &mut new_segment).is_err() {
        push_warning(&mut outcome.warnings, "journal");
    }
    if new_segment && vault.journal.prune(guard).is_err() {
        push_warning(&mut outcome.warnings, "cleanup");
    }
    for page in vault.index.state.pages.values() {
        let under = doomed
            .prefixes
            .iter()
            .any(|prefix| page.path == *prefix || page.path.starts_with(&format!("{prefix}/")));
        if under && vault.history.remove_page(guard, &page.id).is_err() {
            push_warning(&mut outcome.warnings, "history");
        }
    }
    Ok(())
}

/// Removes the file or folder at `rel` without following a link at the end of the path, and
/// flushes the folder that held it; a failed flush is a `dir_sync` warning.
fn remove_entry(root: &Path, rel: &str, warnings: &mut Vec<String>) -> io::Result<()> {
    let absolute = paths::resolve_entry(root, rel).map_err(io::Error::other)?;
    match fs::symlink_metadata(&absolute) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(&absolute)?,
        Ok(_) => fs::remove_file(&absolute)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    if let Some(parent) = absolute.parent()
        && crate::ops::sync_dir(parent).is_err()
    {
        push_warning(warnings, "dir_sync");
    }
    Ok(())
}

/// Refreshes the index after a deletion that removed anything and fills in the result.
fn finish(
    vault: &mut Vault,
    mut outcome: TrashOutcome,
    result: Result<(), Box<TrashOutcome>>,
) -> TrashOutcome {
    if !outcome.paths.is_empty() {
        let (changed, removed) = vault.refresh(&[], &[]);
        outcome.changed = changed;
        outcome.removed = removed;
    }
    match result {
        Ok(()) => outcome,
        Err(refusal) => TrashOutcome {
            outcome: Outcome::Rejected,
            code: refusal.code,
            reason: refusal.reason,
            message: refusal.message,
            ..outcome
        },
    }
}

// ---------------------------------------------------------------------------------------------
// The Trash view
// ---------------------------------------------------------------------------------------------

/// The pages at the top of the trash, newest first, each with the parent a restore would put it
/// under.
pub(crate) fn trash_entries(vault: &Vault) -> Vec<TrashEntry> {
    let mut entries: Vec<TrashEntry> = trashed_pages(&vault.index.state.pages)
        .into_iter()
        .filter_map(|meta| {
            let entry = trash_entry(vault, &meta.id).ok()?;
            let original = original_of(vault, &entry);
            let (_, parent) =
                restore_parent(vault, original.as_ref().map(|(folder, _)| folder.as_str()));
            Some(TrashEntry {
                id: meta.id.clone(),
                title: meta.display_title().to_owned(),
                icon: meta.icon.clone(),
                path: meta.path.clone(),
                trashed_at: original.map_or(meta.trashed_at.unwrap_or(0.0), |(_, t)| t as f64),
                restore_to: parent.map(|page| page.id.clone()),
            })
        })
        .collect();
    entries.sort_by(|a, b| {
        b.trashed_at
            .total_cmp(&a.trashed_at)
            .then_with(|| a.path.cmp(&b.path))
    });
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::unix_ms;
    use crate::paths::test_support::TempDir;
    use crate::session::{OpenOptions, PageRef};
    use basa_core::ops::{Change, Snapshot, WriteOutcome, WriteRequest, WriterClass};
    use basa_core::report::Report;

    fn id(letter: char) -> String {
        format!("page{}", letter.to_string().repeat(12))
    }

    fn page(id: &str, body: &str) -> String {
        format!("---\nid: \"{id}\"\n---\n{body}")
    }

    fn fixture(files: &[(&str, &str)]) -> (TempDir, Vault) {
        let dir = TempDir::new("trash");
        std::fs::create_dir_all(dir.path().join("vault")).unwrap();
        for (path, text) in files {
            dir.write(&format!("vault/{path}"), text.as_bytes());
        }
        let vault = open(&dir);
        (dir, vault)
    }

    fn open(dir: &TempDir) -> Vault {
        Vault::open(
            &dir.path().join("vault"),
            OpenOptions {
                state_root: Some(dir.path().join("state")),
            },
        )
        .unwrap()
    }

    fn id_at(vault: &Vault, path: &str) -> PageId {
        vault
            .resolve(&PageRef::Path(path.to_owned()))
            .unwrap_or_else(|| panic!("no page at {path}"))
    }

    fn bytes(vault: &Vault, path: &str) -> Vec<u8> {
        std::fs::read(vault.root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn exists(vault: &Vault, path: &str) -> bool {
        std::fs::symlink_metadata(vault.root.join(path)).is_ok()
    }

    fn names(vault: &Vault, dir: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(vault.root.join(dir))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// `Change::Trash`, the coordinated write the app's `page.trash` plans for a page with a file.
    fn trash(vault: &mut Vault, path: &str) -> WriteOutcome {
        let base = vault
            .read_page(&PageRef::Path(path.into()))
            .unwrap()
            .revision;
        let out = vault.write(WriteRequest {
            path: path.into(),
            base: Some(base),
            change: Change::Trash,
            writer: "app".into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        });
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        out
    }

    fn no_duplicate_ids(vault: &Vault) {
        let duplicates: Vec<_> = vault
            .reports()
            .iter()
            .filter(|r| matches!(r, Report::DuplicateId { .. }))
            .collect();
        assert!(duplicates.is_empty(), "{duplicates:?}");
    }

    const COPY: &str = "Plan (conflict app 2026-11-14 101112).md";

    fn projects() -> Vec<(&'static str, String)> {
        vec![
            ("Projects.md", page(&id('P'), "# Projects\n")),
            (
                "Projects/Plan.md",
                page(&id('A'), "plan body\n\n- [ ] a task\n"),
            ),
            ("Projects/Plan/Step.md", page(&id('S'), "step\n")),
            (
                "Projects/Plan (conflict app 2026-11-14 101112).md",
                "theirs\n".to_owned(),
            ),
        ]
    }

    fn open_projects() -> (TempDir, Vault) {
        let files = projects();
        let borrowed: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        fixture(&borrowed)
    }

    #[test]
    fn trash_then_restore_returns_file_folder_and_copies_untouched_to_the_old_parent() {
        let (_dir, mut vault) = open_projects();
        let before: Vec<(String, Vec<u8>)> = [
            "Projects/Plan.md",
            "Projects/Plan/Step.md",
            &format!("Projects/{COPY}"),
        ]
        .iter()
        .map(|p| (p.to_string(), bytes(&vault, p)))
        .collect();
        let a = id_at(&vault, "Projects/Plan.md");
        assert_eq!(a, id('A'));
        std::thread::sleep(std::time::Duration::from_millis(30));
        let t0 = unix_ms();
        let out = trash(&mut vault, "Projects/Plan.md");
        assert_eq!(out.path, ".trash/Plan.md");
        for path in [
            ".trash/Plan.md",
            ".trash/Plan/Step.md",
            &format!(".trash/{COPY}"),
        ] {
            assert!(exists(&vault, path), "{path}");
        }
        assert!(!exists(&vault, "Projects/Plan.md") && !exists(&vault, "Projects/Plan"));

        let entries = vault.trash_entries();
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0].id, a);
        assert_eq!(entries[0].title, "Plan");
        assert_eq!(entries[0].restore_to.as_deref(), Some(id('P').as_str()));
        // The time of the move, not the file's modification time, which the move keeps.
        assert!(
            entries[0].trashed_at >= t0 as f64,
            "{} < {t0}",
            entries[0].trashed_at
        );

        let back = vault.restore_page(&a, "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_eq!(back.paths, ["Projects/Plan.md"]);
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
        for (path, content) in &before {
            assert_eq!(&bytes(&vault, path), content, "{path}");
        }
        assert!(names(&vault, ".trash").is_empty());
        assert_eq!(id_at(&vault, "Projects/Plan.md"), a);
        assert_eq!(id_at(&vault, "Projects/Plan/Step.md"), id('S'));
        assert_eq!(
            vault.index().state.pages[&a].parent_id.as_deref(),
            Some(id('P').as_str())
        );
        assert_eq!(back.revisions[&a], revision_of(&before[0].1));
        assert!(back.changed.contains(&a));
        assert_eq!(
            vault.class_of("Projects/Plan.md", &back.revisions[&a]),
            Some(WriterClass::Coordinated)
        );
        no_duplicate_ids(&vault);
        assert!(vault.trash_entries().is_empty());
    }

    #[test]
    fn restore_lands_at_the_top_level_when_the_old_parent_is_in_the_trash_or_gone() {
        let (_dir, mut vault) = fixture(&[
            ("Parent.md", &page(&id('P'), "p\n")),
            ("Parent/Child.md", &page(&id('C'), "c\n")),
            ("Other.md", &page(&id('O'), "o\n")),
            ("Other/Kid.md", &page(&id('K'), "k\n")),
        ]);
        // The parent goes to the trash after the child did.
        trash(&mut vault, "Parent/Child.md");
        trash(&mut vault, "Parent.md");
        let entries = vault.trash_entries();
        let child = entries.iter().find(|e| e.id == id('C')).unwrap();
        assert_eq!(child.restore_to, None);
        let back = vault.restore_page(&id('C'), "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_eq!(back.paths, ["Child.md"]);
        assert_eq!(vault.index().state.pages[&id('C')].parent_id, None);

        // The parent is renamed away: nothing has its folder any more.
        trash(&mut vault, "Other/Kid.md");
        let renamed = vault.rename_page(&id('O'), "Renamed", "app");
        assert_eq!(renamed.outcome, Outcome::Applied, "{renamed:?}");
        let kid = vault
            .trash_entries()
            .into_iter()
            .find(|e| e.id == id('K'))
            .unwrap();
        assert_eq!(kid.restore_to, None);
        let back = vault.restore_page(&id('K'), "app");
        assert_eq!(back.paths, ["Kid.md"], "{back:?}");
        no_duplicate_ids(&vault);
    }

    #[test]
    fn restore_onto_a_taken_name_gets_a_suffix_and_the_folder_and_copies_follow() {
        let (_dir, mut vault) = open_projects();
        let a = id('A');
        let step_bytes = bytes(&vault, "Projects/Plan/Step.md");
        trash(&mut vault, "Projects/Plan.md");
        // Someone made a new Plan in the meantime.
        let made = vault.write(WriteRequest {
            path: "Projects/Plan.md".into(),
            base: None,
            change: Change::Replace {
                bytes: page(&id('N'), "new plan\n").into_bytes(),
            },
            writer: "app".into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        });
        assert_eq!(made.outcome, Outcome::Applied, "{made:?}");
        let back = vault.restore_page(&a, "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_eq!(back.paths, ["Projects/Plan 2.md"]);
        assert_eq!(bytes(&vault, "Projects/Plan 2/Step.md"), step_bytes);
        assert_eq!(
            bytes(
                &vault,
                "Projects/Plan 2 (conflict app 2026-11-14 101112).md"
            ),
            b"theirs\n"
        );
        assert_eq!(
            bytes(&vault, "Projects/Plan.md"),
            page(&id('N'), "new plan\n").into_bytes()
        );
        assert_eq!(id_at(&vault, "Projects/Plan 2.md"), a);
        assert_eq!(id_at(&vault, "Projects/Plan 2/Step.md"), id('S'));
        no_duplicate_ids(&vault);
    }

    #[test]
    fn a_page_without_a_record_in_the_journal_is_restored_at_the_top_level() {
        // Put into the trash by hand, or longer ago than the journal keeps.
        let (_dir, mut vault) = fixture(&[
            (".trash/Old.md", &page(&id('O'), "old\n")),
            ("Old.md", &page(&id('X'), "a different page\n")),
        ]);
        let entries = vault.trash_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].restore_to, None);
        let back = vault.restore_page(&id('O'), "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_eq!(back.paths, ["Old 2.md"]);
        assert_eq!(id_at(&vault, "Old 2.md"), id('O'));
    }

    #[test]
    fn a_page_without_an_id_keeps_the_id_the_index_gave_it_through_trash_and_restore() {
        let (dir, mut vault) = fixture(&[("Plain.md", "plain\n"), ("Plain/Sub.md", "sub\n")]);
        let (plain, sub) = (id_at(&vault, "Plain.md"), id_at(&vault, "Plain/Sub.md"));
        trash(&mut vault, "Plain.md");
        assert_eq!(id_at(&vault, ".trash/Plain.md"), plain);
        assert_eq!(id_at(&vault, ".trash/Plain/Sub.md"), sub);
        let back = vault.restore_page(&plain, "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_eq!(id_at(&vault, "Plain.md"), plain);
        assert_eq!(id_at(&vault, "Plain/Sub.md"), sub);
        no_duplicate_ids(&vault);
        // The path index on disk follows too: a new process sees the same ids.
        drop(vault);
        let vault = open(&dir);
        assert_eq!(id_at(&vault, "Plain.md"), plain);
        assert_eq!(id_at(&vault, "Plain/Sub.md"), sub);
    }

    #[test]
    fn a_trashed_name_that_was_numbered_takes_its_folder_and_copies_under_that_number() {
        let (_dir, mut vault) = fixture(&[
            ("A.md", &page(&id('A'), "a\n")),
            ("A/Kid.md", &page(&id('K'), "kid\n")),
            ("Tmp/A.md", &page(&id('B'), "b\n")),
            ("Tmp/A/Kid2.md", &page(&id('L'), "kid 2\n")),
        ]);
        trash(&mut vault, "A.md");
        trash(&mut vault, "Tmp/A.md");
        assert!(
            exists(&vault, ".trash/A 2.md") && exists(&vault, ".trash/A 2/Kid2.md"),
            "{:?}",
            names(&vault, ".trash")
        );
        assert!(exists(&vault, ".trash/A/Kid.md"));
        let back = vault.restore_page(&id('B'), "app");
        assert_eq!(back.paths, ["Tmp/A.md"], "{back:?}");
        assert_eq!(id_at(&vault, "Tmp/A/Kid2.md"), id('L'));
        let back = vault.restore_page(&id('A'), "app");
        assert_eq!(back.paths, ["A.md"], "{back:?}");
        assert_eq!(id_at(&vault, "A/Kid.md"), id('K'));
        assert!(names(&vault, ".trash").is_empty());
    }

    #[test]
    fn trashing_a_page_avoids_a_trash_folder_of_the_same_stem_so_the_pair_stays_together() {
        let (_dir, mut vault) = fixture(&[
            (".trash/A/Old.md", &page(&id('O'), "old\n")),
            ("A.md", &page(&id('P'), "new\n")),
        ]);
        let out = trash(&mut vault, "A.md");
        assert_eq!(out.path, ".trash/A 2.md");
        assert!(exists(&vault, ".trash/A/Old.md"));
        let back = vault.restore_page(&id('P'), "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_eq!(back.paths, ["A.md"]);
        assert!(exists(&vault, ".trash/A/Old.md"));
    }

    #[test]
    fn trashing_a_folder_page_avoids_a_trashed_page_with_the_same_name() {
        let (_dir, mut vault) = fixture(&[
            (".trash/A.md", &page(&id('P'), "p\n")),
            ("A/Sub.md", &page(&id('S'), "sub\n")),
        ]);
        let area = id_at(&vault, "A");
        let out = vault.trash_folder_page(&area, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.paths, [".trash/A 2"]);
        assert!(exists(&vault, ".trash/A 2/Sub.md"));
        let back = vault.restore_page(&id('P'), "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_eq!(back.paths, ["A.md"]);
        assert!(exists(&vault, ".trash/A 2/Sub.md"));
        no_duplicate_ids(&vault);
    }

    #[test]
    fn restoring_a_page_that_folds_to_a_live_page_gets_a_suffix() {
        let composed = "Caf\u{e9}.md";
        let decomposed = "Cafe\u{301}.md";
        let (_dir, mut vault) = fixture(&[
            (composed, &page(&id('L'), "live\n")),
            (&format!(".trash/{decomposed}"), &page(&id('T'), "old\n")),
        ]);
        let back = vault.restore_page(&id('T'), "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_ne!(back.paths[0], composed);
        assert_eq!(id_at(&vault, &back.paths[0]), id('T'));
        assert_eq!(id_at(&vault, composed), id('L'));
        assert_eq!(
            bytes(&vault, composed),
            page(&id('L'), "live\n").into_bytes()
        );
        no_duplicate_ids(&vault);
    }

    #[test]
    fn restore_puts_the_page_last_among_keyed_siblings() {
        let keyed = |letter: char, key: &str| {
            format!(
                "---\nid: \"{}\"\norder: \"{key}\"\n---\n{letter}\n",
                id(letter)
            )
        };
        let (_dir, mut vault) = fixture(&[
            ("A.md", &keyed('A', "9")),
            ("B.md", &keyed('B', "i")),
            ("C.md", &keyed('C', "r")),
            ("T.md", &keyed('T', "a")),
        ]);
        trash(&mut vault, "T.md");
        let back = vault.restore_page(&id('T'), "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
        let order: Vec<String> = children_of(&vault.index().state.pages, None, false)
            .iter()
            .map(|p| p.id.clone())
            .collect();
        assert_eq!(order, [id('A'), id('B'), id('C'), id('T')]);
        // The key was written, so the revision the call reports is the file's now.
        assert_eq!(
            back.revisions[&id('T')],
            revision_of(&bytes(&vault, "T.md"))
        );
    }

    #[test]
    fn delete_forever_removes_file_folder_copies_and_history_and_refuses_what_is_not_in_the_trash()
    {
        let (_dir, mut vault) = open_projects();
        let (a, s) = (id('A'), id('S'));
        trash(&mut vault, "Projects/Plan.md");
        assert!(
            !vault.history.snapshots(&a).unwrap().is_empty(),
            "the trash keeps a pre-image"
        );

        let live = vault.delete_page_forever(&id('P'), "app");
        assert_eq!(live.outcome, Outcome::Rejected);
        assert_eq!(live.code, Some(RejectCode::Invalid));
        assert_eq!(live.reason.as_deref(), Some("not_in_trash"));
        assert!(exists(&vault, "Projects.md"));
        // A page that went with its parent is acted on through the parent.
        let child = vault.delete_page_forever(&s, "app");
        assert_eq!(
            child.reason.as_deref(),
            Some("trashed_with_parent"),
            "{child:?}"
        );
        let child = vault.restore_page(&s, "app");
        assert_eq!(
            child.reason.as_deref(),
            Some("trashed_with_parent"),
            "{child:?}"
        );
        let unknown = vault.delete_page_forever(&"nothere".to_owned(), "app");
        assert_eq!(unknown.code, Some(RejectCode::NotFound));
        assert!(exists(&vault, ".trash/Plan.md"));

        let out = vault.delete_page_forever(&a, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert_eq!(
            out.paths,
            [
                format!(".trash/{COPY}"),
                ".trash/Plan".to_owned(),
                ".trash/Plan.md".to_owned()
            ]
        );
        assert!(names(&vault, ".trash").is_empty());
        let mut removed = out.removed.clone();
        removed.sort();
        assert_eq!(removed, [a.clone(), s.clone()]);
        assert!(vault.history.snapshots(&a).unwrap().is_empty());
        assert!(vault.history.snapshots(&s).unwrap().is_empty());
        assert!(!vault.index().state.pages.contains_key(&a));
        assert!(vault.trash_entries().is_empty());
        no_duplicate_ids(&vault);
        // Nothing else was touched.
        assert!(exists(&vault, "Projects.md"));
        // And the page is not there to delete twice.
        assert_eq!(
            vault.delete_page_forever(&a, "app").code,
            Some(RejectCode::NotFound)
        );
    }

    #[test]
    fn empty_deletes_every_entry_of_the_trash_and_the_next_open_finds_no_duplicate_ids() {
        let (dir, mut vault) = open_projects();
        vault.store_attachment("pic.png", b"png", "app").unwrap();
        let trashed = ["Projects/Plan.md", "Projects.md"];
        for path in trashed {
            trash(&mut vault, path);
        }
        // Entries that are not pages go too, hidden ones included.
        dir.write("vault/.trash/notes.txt", b"stray");
        dir.write("vault/.trash/.DS_Store", b"x");
        let out = vault.empty_trash("app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(
            names(&vault, ".trash").is_empty(),
            "{:?}",
            names(&vault, ".trash")
        );
        assert!(exists(&vault, ".trash"));
        assert_eq!(
            out.paths,
            [
                ".trash/.DS_Store",
                ".trash/Plan",
                &format!(".trash/{COPY}"),
                ".trash/Plan.md",
                ".trash/Projects",
                ".trash/Projects.md",
                ".trash/notes.txt"
            ],
        );
        for page_id in [id('P'), id('A'), id('S')] {
            assert!(out.removed.contains(&page_id), "{page_id}");
            assert!(vault.history.snapshots(&page_id).unwrap().is_empty());
        }
        assert!(vault.trash_entries().is_empty());
        // Attachments are not deleted.
        assert!(exists(&vault, "attachments/pic.png"));
        drop(vault);
        let vault = open(&dir);
        no_duplicate_ids(&vault);
        assert!(
            vault
                .index()
                .state
                .pages
                .values()
                .all(|p| !is_in_trash(&p.path))
        );
        // An empty trash empties.
        let mut vault = vault;
        let again = vault.empty_trash("app");
        assert_eq!((again.outcome, again.paths.len()), (Outcome::Applied, 0));
    }

    #[cfg(unix)]
    #[test]
    fn empty_stops_at_the_first_entry_it_cannot_delete_and_reports_what_went_before() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, mut vault) = fixture(&[
            (".trash/Alpha.md", &page(&id('A'), "a\n")),
            (".trash/Beta/Inner.md", &page(&id('B'), "b\n")),
            (".trash/Gamma.md", &page(&id('G'), "g\n")),
        ]);
        let locked = vault.root.join(".trash/Beta");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let enforced = std::fs::File::create(locked.join("probe")).is_err();
        if enforced {
            let out = vault.empty_trash("app");
            assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
            assert_eq!(out.code, Some(RejectCode::Io));
            assert_eq!(out.paths, [".trash/Alpha.md"]);
            assert_eq!(out.removed, [id('A')]);
            assert!(
                exists(&vault, ".trash/Gamma.md"),
                "later entries are not touched"
            );
            assert!(!vault.index().state.pages.contains_key(&id('A')));
        } else {
            std::fs::remove_file(locked.join("probe")).unwrap();
        }
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        drop(dir);
    }

    fn areas() -> (TempDir, Vault) {
        fixture(&[
            ("Area/One.md", &page(&id('1'), "one\n")),
            ("Area/Two.md", &page(&id('2'), "two\n")),
            ("Area/Deep/Three.md", &page(&id('3'), "three\n")),
        ])
    }

    #[test]
    fn a_folder_page_is_trashed_with_everything_below_it_and_restored() {
        let (_dir, mut vault) = areas();
        let area = id_at(&vault, "Area");
        assert!(vault.index().folder_only.contains(&area));
        let before: Vec<Vec<u8>> = ["Area/One.md", "Area/Two.md", "Area/Deep/Three.md"]
            .iter()
            .map(|p| bytes(&vault, p))
            .collect();
        let out = vault.trash_folder_page(&area, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.paths, [".trash/Area"]);
        assert!(!exists(&vault, "Area"));
        assert_eq!(id_at(&vault, ".trash/Area"), area);
        assert_eq!(id_at(&vault, ".trash/Area/Deep/Three.md"), id('3'));
        assert!(
            vault
                .class_of(".trash/Area/One.md", &revision_of(&before[0]))
                .is_some()
        );
        let entries = vault.trash_entries();
        assert_eq!(
            (
                entries.len(),
                entries[0].id.as_str(),
                entries[0].restore_to.clone()
            ),
            (1, area.as_str(), None)
        );

        let back = vault.restore_page(&area, "app");
        assert_eq!(back.outcome, Outcome::Applied, "{back:?}");
        assert_eq!(back.paths, ["Area"]);
        for (path, content) in ["Area/One.md", "Area/Two.md", "Area/Deep/Three.md"]
            .iter()
            .zip(&before)
        {
            assert_eq!(&bytes(&vault, path), content);
        }
        assert_eq!(id_at(&vault, "Area"), area);
        assert_eq!(id_at(&vault, "Area/One.md"), id('1'));
        no_duplicate_ids(&vault);
    }

    #[test]
    fn a_folder_page_trash_is_refused_for_a_page_with_a_file_and_for_the_attachments_folder() {
        let (_dir, mut vault) = fixture(&[
            ("File.md", &page(&id('F'), "f\n")),
            ("attachments/Note.md", &page(&id('N'), "n\n")),
        ]);
        let file = vault.trash_folder_page(&id('F'), "app");
        assert_eq!(file.reason.as_deref(), Some("not_folder_only"), "{file:?}");
        let attachments = id_at(&vault, "attachments");
        let folder = vault.trash_folder_page(&attachments, "app");
        assert_eq!(
            folder.reason.as_deref(),
            Some("attachments_folder"),
            "{folder:?}"
        );
        assert!(exists(&vault, "attachments/Note.md") && exists(&vault, "File.md"));
        let missing = vault.trash_folder_page(&"nothere".to_owned(), "app");
        assert_eq!(missing.code, Some(RejectCode::NotFound));
    }

    #[test]
    fn a_bad_writer_is_refused_before_anything_moves() {
        let (_dir, mut vault) = open_projects();
        trash(&mut vault, "Projects/Plan.md");
        let out = vault.restore_page(&id('A'), "not a writer");
        assert_eq!(out.reason.as_deref(), Some("bad_writer"));
        assert!(exists(&vault, ".trash/Plan.md"));
    }

    #[test]
    fn a_page_trashed_again_is_restored_from_its_latest_move() {
        let (_dir, mut vault) = open_projects();
        let a = id('A');
        trash(&mut vault, "Projects/Plan.md");
        assert_eq!(vault.restore_page(&a, "app").outcome, Outcome::Applied);
        // The restore's own `deleted` line is at a path in the trash: it is not where the page came from.
        trash(&mut vault, "Projects/Plan.md");
        let entry = vault
            .trash_entries()
            .into_iter()
            .find(|e| e.id == a)
            .unwrap();
        assert_eq!(entry.restore_to.as_deref(), Some(id('P').as_str()));
        let back = vault.restore_page(&a, "app");
        assert_eq!(back.paths, ["Projects/Plan.md"], "{back:?}");
    }
}
