//! `Vault::rename_page` and the helpers the other tree operations share: the move of a page with its folder and conflict copies, one
//! coordinated page write, and the moves of files for trash and restore.
//!
//! - RN-1 `Applied` when the page was renamed (also when there was nothing to move), `Rejected` before anything
//!   moved, `Conflict` only if the page's own title write conflicted; the index is refreshed under the lock.
//! - RN-2 refusals in order: lock, unknown id, writer, trash, canvas, read-only, file gone, name taken, name over 255
//!   bytes, a failed move step. Nothing changes for any of them.
//! - RN-3 the name is `safe_file_name(title, 120)`; taken means a page, a file or a folder of that name, by lowercase.
//! - RN-4 `title:` is written exactly when the title differs from what the file name implies, else removed.
//! - RN-5 journal intents, moves (copies, folder, page file: the commit point), commit lines, the path index, a rescan.
//! - RN-6 a date-named page of the journal keeps its file name; only its `title:` changes.
//! - RN-7 every link that the old index resolves to the page is rewritten, from the pages' current bytes, as one
//!   coordinated write each (the page first, then the others by path); a page that cannot be written is `retarget`.
//! - RN-8 the bytes that move are the file's current bytes. RN-9 everything happens under the one lock.
//! - RN-10 warnings: `retarget`, `title`, `index`, and the codes of the writes (`dir_sync`, `journal`, `cleanup`, `history`).
//! - RN-11 a case-only change moves the page. RN-12 an equal name moves nothing but still fixes `title:`.
//! - RN-13 `files_below`: the Markdown files below a folder, 64 levels deep, sorted.
//! - RN-14 `move_one` and `move_steps` apply renames (the second puts back what it did on a failure);
//!   `Target::moved` maps a path through a move; `commit_move` is RN-5 for any `Target`.

use crate::lock::LockGuard;
use crate::ops::{self, OpCause, OpError, VaultOp};
use crate::scan::{MAX_SCAN_DEPTH, is_temp_file_name};
use crate::session::{RenameOutcome, Vault};
use crate::trash::{journal_all, move_changes, remap_path_index};
use crate::write::{Done, Fault, copy_belongs_to, execute_locked, fail_point, is_writer_name};
use crate::{paths, read};
use basa_core::commands::normalize_title;
use basa_core::daily::{find_journal, parse_date_key};
use basa_core::envelope::{self, LIMITS};
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::load::IndexResolver;
use basa_core::markdown::{FileRef, Resolver};
use basa_core::model::PageId;
use basa_core::ops::{
    BaseStore, Change, OnConflict, Outcome, RejectCode, Revision, Snapshot, WriteOutcome,
    WriteRequest, revision_of,
};
use basa_core::relink::apply_edits;
use basa_core::retarget::{RetargetError, retarget_links};
use basa_core::search::fold_text;
use basa_core::vault_paths::{
    self, basename, dirname, extension, join_path, safe_file_name, strip_extension,
};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

/// The longest file name the filesystems under a vault take, in bytes.
const MAX_NAME_BYTES: usize = 255;
/// The title's file name is cut to this many UTF-16 units.
const NAME_UNITS: usize = 120;
/// A name that stands for the renamed page when `retarget_links` asks the resolver what the old title meant.
const RENAMED: &str = "\0renamed page";

// ---------------------------------------------------------------------------------------------
// Warnings and outcomes
// ---------------------------------------------------------------------------------------------

/// Whether a write took effect, merged or not.
pub(crate) fn applied(outcome: &WriteOutcome) -> bool {
    matches!(outcome.outcome, Outcome::Applied | Outcome::Merged)
}

/// Adds the warning `code` unless it is there.
pub(crate) fn push_warning(warnings: &mut Vec<String>, code: &str) {
    if !warnings.iter().any(|warning| warning == code) {
        warnings.push(code.to_owned());
    }
}

/// Adds each of `more` that is not there, in order.
pub(crate) fn merge_warnings(warnings: &mut Vec<String>, more: &[String]) {
    for code in more {
        push_warning(warnings, code);
    }
}

// ---------------------------------------------------------------------------------------------
// Moving files
// ---------------------------------------------------------------------------------------------

/// A page and what moves with it, from its names now to its names after (RN-5).
pub(crate) struct Target {
    pub(crate) old_folder: String,
    pub(crate) new_folder: String,
    /// The page file; `None` for a folder-only page.
    pub(crate) old_file: Option<String>,
    pub(crate) new_file: Option<String>,
    pub(crate) old_name: String,
    pub(crate) new_name: String,
    pub(crate) dir: String,
    pub(crate) new_dir: String,
}

impl Target {
    /// Where `path` is after the move: the page file, the folder and what is below it follow; the rest stays.
    pub(crate) fn moved(&self, path: &str) -> String {
        if let (Some(old), Some(new)) = (&self.old_file, &self.new_file)
            && path == old
        {
            return new.clone();
        }
        if path == self.old_folder {
            return self.new_folder.clone();
        }
        match path
            .strip_prefix(&self.old_folder)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            Some(rest) => format!("{}/{rest}", self.new_folder),
            None => path.to_owned(),
        }
    }
}

/// A page to write whole: the bytes it gets, on the revision the caller read.
pub(crate) struct Linking {
    pub(crate) id: PageId,
    pub(crate) path: String,
    pub(crate) base: Revision,
    pub(crate) bytes: Vec<u8>,
}

/// One coordinated whole-page write under the lock the caller holds (RN-7); the index is not refreshed.
pub(crate) fn write_page(
    vault: &mut Vault,
    guard: &LockGuard,
    writer: &str,
    write: &Linking,
) -> Done {
    let request = WriteRequest {
        path: write.path.clone(),
        base: Some(write.base.clone()),
        change: Change::Replace {
            bytes: write.bytes.clone(),
        },
        writer: writer.to_owned(),
        resolves: Vec::new(),
        snapshot: Snapshot::IfDue,
        on_conflict: OnConflict::default(),
        tag: None,
        conflict_name: None,
    };
    let fresh = vault.next_page_id();
    execute_locked(vault, &request, &fresh, guard)
}

/// The Markdown files below `folder`, as `<folder>/<path>`, sorted, at most 64 levels down (RN-13). Hidden and
/// temp-named entries and symlinks are left out. The folder is taken as it is written: no trailing `/`.
pub(crate) fn files_below(root: &Path, folder: &str) -> Vec<String> {
    fn walk(root: &Path, rel: &str, depth: usize, found: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(root.join(rel)) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || is_temp_file_name(&name) || kind.is_symlink() {
                continue;
            }
            let child = format!("{rel}/{name}");
            if kind.is_dir() && depth < MAX_SCAN_DEPTH {
                walk(root, &child, depth + 1, found);
            } else if kind.is_file() && extension(&name) == "md" {
                found.push(child);
            }
        }
    }
    let mut found = Vec::new();
    let inside = folder.is_empty() || paths::resolve(root, folder.trim_end_matches('/')).is_ok();
    if inside {
        walk(root, folder, 0, &mut found);
    }
    found.sort();
    found
}

/// One rename, as `ops::apply` does it. A failure of the directory sync after the move is a `dir_sync` warning.
pub(crate) fn move_one(
    root: &Path,
    from: &str,
    to: &str,
    warnings: &mut Vec<String>,
) -> Result<(), OpError> {
    let op = VaultOp::Rename {
        from: from.to_owned(),
        to: to.to_owned(),
    };
    let moved = ops::apply(root, std::slice::from_ref(&op)).and_then(|()| {
        let synced = fail_point(Fault::DirSync);
        synced.map_err(|error| OpError {
            index: 0,
            op: "rename",
            path: from.to_owned(),
            cause: OpCause::Io(error),
        })
    });
    let Err(error) = moved else { return Ok(()) };
    let exists = |rel: &str| {
        paths::resolve_entry(root, rel)
            .ok()
            .and_then(|abs| ops::exists(&abs).ok())
    };
    // The move happened and only what came after it failed.
    if matches!(error.cause, OpCause::Io(_))
        && exists(from) == Some(false)
        && exists(to) == Some(true)
    {
        push_warning(warnings, "dir_sync");
        return Ok(());
    }
    Err(error)
}

/// Performs `moves` in order. On the first failure the completed renames are put back in reverse order and the
/// failure is returned as a refusal.
pub(crate) fn move_steps(
    root: &Path,
    moves: &[(String, String)],
    warnings: &mut Vec<String>,
) -> Result<(), (RejectCode, String)> {
    for (done, (from, to)) in moves.iter().enumerate() {
        let Err(error) = move_one(root, from, to, warnings) else {
            continue;
        };
        for (from, to) in moves[..done].iter().rev() {
            let _ = move_one(root, to, from, &mut Vec::new());
        }
        let code = match error.cause {
            OpCause::Exists(_) => RejectCode::Exists,
            OpCause::Missing => RejectCode::NotFound,
            OpCause::InvalidPath(_) | OpCause::OutsideVault(_) | OpCause::InTrash => {
                RejectCode::Invalid
            }
            OpCause::Io(_) => RejectCode::Io,
        };
        return Err((code, error.to_string()));
    }
    Ok(())
}

fn is_dir(root: &Path, rel: &str) -> bool {
    fs::symlink_metadata(root.join(rel)).is_ok_and(|meta| meta.is_dir())
}

/// The names of the conflict copies of the page file `old_file` in `dir`, sorted.
fn copies_of(root: &Path, dir: &str, old_file: &str) -> Vec<String> {
    let folder = if dir.is_empty() {
        Some(root.to_path_buf())
    } else {
        paths::resolve(root, dir).ok()
    };
    let entries = folder.and_then(|folder| fs::read_dir(folder).ok());
    let mut names: Vec<String> = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| copy_belongs_to(old_file, name))
        .collect();
    names.sort();
    names
}

/// RN-5, steps 2 to 6, for any `Target`: journal intents, the moves, commit lines, the path index and a rescan.
/// `forget_order_key` drops the moved page's provisional order key instead of moving it (a new parent, KEY-11).
/// A failure before the page file's rename is a refusal and puts the moves back; one after it is a warning.
pub(crate) fn commit_move(
    vault: &mut Vault,
    guard: &LockGuard,
    target: &Target,
    writer: &str,
    forget_order_key: bool,
    warnings: &mut Vec<String>,
) -> Result<(), (RejectCode, String)> {
    let root = vault.root.clone();
    let mut copies: Vec<(String, String)> = Vec::new();
    if let Some(old_file) = &target.old_file {
        for name in copies_of(&root, &target.dir, old_file) {
            let renamed = format!("{}{}", target.new_name, &name[target.old_name.len()..]);
            copies.push((
                join_path(&[&target.dir, &name]),
                join_path(&[&target.new_dir, &renamed]),
            ));
        }
    }
    let page: Option<(String, String)> = target
        .old_file
        .iter()
        .cloned()
        .zip(target.new_file.iter().cloned())
        .next();
    // The steps: the copies, then the folder, then the page file, whose rename is the commit point.
    let mut moves = copies.clone();
    if is_dir(&root, &target.old_folder) {
        moves.push((target.old_folder.clone(), target.new_folder.clone()));
    }
    moves.extend(page.clone());
    // The journal names the Markdown files: the page, its copies, then the files below its folder.
    let mut files: Vec<(String, String)> = page.into_iter().chain(copies).collect();
    files.extend(
        files_below(&root, &target.old_folder)
            .into_iter()
            .map(|from| {
                let to = format!("{}{}", target.new_folder, &from[target.old_folder.len()..]);
                (from, to)
            }),
    );
    let pairs: Vec<_> = files
        .iter()
        .filter_map(|(from, to)| move_changes(&root, from, to, writer))
        .collect();
    let changes: Vec<_> = pairs
        .iter()
        .flat_map(|(deleted, created)| [deleted, created])
        .collect();
    let mut new_segment = false;
    let io_refusal = |error: io::Error| (RejectCode::Io, error.to_string());
    journal_all(vault, guard, false, &changes, &mut new_segment).map_err(io_refusal)?;
    move_steps(&root, &moves, warnings)?;
    // The page file's rename was the commit point; what follows is warnings.
    let committed = fail_point(Fault::JournalCommit)
        .and_then(|()| journal_all(vault, guard, true, &changes, &mut new_segment));
    if committed.is_err() {
        push_warning(warnings, "journal");
    }
    if new_segment && vault.journal.prune(guard).is_err() {
        push_warning(warnings, "cleanup");
    }
    if forget_order_key {
        let moved_key = target.old_file.as_deref().unwrap_or(&target.old_folder);
        vault.index.path_index.order_keys.remove(moved_key);
    }
    let mut remapped = vec![(target.old_folder.clone(), target.new_folder.clone())];
    remapped.extend(
        target
            .old_file
            .iter()
            .cloned()
            .zip(target.new_file.iter().cloned()),
    );
    if !remap_path_index(vault, &remapped) {
        push_warning(warnings, "index");
    }
    vault.refresh(&[], &[]);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Rename
// ---------------------------------------------------------------------------------------------

/// The index's resolver, which also knows that `RENAMED` is the page being renamed: `retarget_links` rewrites the
/// links that resolve to the page it finds by that name.
struct Renamed<'a> {
    index: IndexResolver<'a>,
    id: &'a PageId,
}

impl Resolver for Renamed<'_> {
    fn resolve_page(&self, target: &str) -> Option<PageId> {
        if target == RENAMED {
            Some(self.id.clone())
        } else {
            self.index.resolve_page(target)
        }
    }
    fn resolve_link(&self, href: &str) -> Option<PageId> {
        self.index.resolve_link(href)
    }
    fn resolve_file(&self, href: &str) -> Option<FileRef> {
        self.index.resolve_file(href)
    }
    fn keep_unresolved(&self) -> bool {
        self.index.keep_unresolved()
    }
}

/// A page whose links to the renamed page were rewritten: the bytes it had and the bytes it gets.
struct Rewrite {
    id: PageId,
    path: String,
    original: Vec<u8>,
    bytes: Vec<u8>,
}

type Failures = Vec<(String, RejectCode, String)>;

/// Every indexed page whose current file holds a link that the index resolves to page `id`, with that link rewritten to
/// `name` (RN-7). The index is the one before the move; the bytes are read from the disk now.
fn rewrite_links(vault: &Vault, id: &PageId, name: &str) -> (Vec<Rewrite>, Failures) {
    let (mut rewrites, mut failed) = (Vec::new(), Vec::new());
    let ids = BTreeSet::from([id.clone()]);
    for (page_id, meta) in &vault.index.state.pages {
        let in_trash = meta.trashed_at.is_some() || vault_paths::is_in_trash(&meta.path);
        if in_trash || vault.index.folder_only.contains(page_id) || extension(&meta.path) != "md" {
            continue;
        }
        let linked = || {
            vault
                .index
                .state
                .docs
                .get(page_id)
                .is_some_and(|doc| crate::move_page::links_to_any(doc, &ids))
        };
        let bytes = match read::read_file(&vault.root, &meta.path) {
            Ok(bytes) => bytes,
            Err(error) if linked() => {
                failed.push((meta.path.clone(), RejectCode::Io, error.to_string()));
                continue;
            }
            Err(_) => continue,
        };
        // A page without a link opener holds no link.
        if !bytes
            .windows(2)
            .any(|pair| matches!(pair, b"[[" | b"](" | b"]:"))
        {
            continue;
        }
        let dir = dirname(&meta.path);
        let page = envelope::parse_page(&bytes, &IndexResolver::new(&vault.index, dir), LIMITS);
        let resolver = Renamed {
            index: IndexResolver::new(&vault.index, dir),
            id,
        };
        let edits = match retarget_links(&page, &bytes, RENAMED, name, &resolver) {
            Ok(edits) => edits,
            Err(RetargetError::Unreadable) => continue,
            Err(error) => {
                failed.push((meta.path.clone(), RejectCode::Internal, error.to_string()));
                continue;
            }
        };
        if edits.is_empty() {
            continue;
        }
        if let Some(reason) = page.read_only {
            let message =
                format!("the page is read-only ({reason:?}); its links are not rewritten");
            failed.push((meta.path.clone(), RejectCode::ReadOnly, message));
            continue;
        }
        let rewritten = apply_edits(&bytes, edits);
        rewrites.push(Rewrite {
            id: page_id.clone(),
            path: meta.path.clone(),
            original: bytes,
            bytes: rewritten,
        });
    }
    (rewrites, failed)
}

/// Which entry of `dir` already has `name` as a page, a canvas, a file or a folder, by lowercase (RN-3): the path of
/// the indexed page, else the name in the folder, else the reserved path. The page's own file and folder do not count.
pub(crate) fn taken(
    vault: &Vault,
    id: &PageId,
    dir: &str,
    name: &str,
    own: [&str; 2],
) -> Option<String> {
    let base = crate::write::fold_name(&join_path(&[dir, name]));
    let spellings = [base.clone(), format!("{base}.md"), format!("{base}.canvas")];
    let page =
        vault.index.state.pages.values().find(|page| {
            page.id != *id && spellings.contains(&crate::write::fold_name(&page.path))
        });
    if let Some(page) = page {
        return Some(page.path.clone());
    }
    let folder = if dir.is_empty() {
        Some(vault.root.clone())
    } else {
        paths::resolve(&vault.root, dir).ok()
    };
    let entries = folder.and_then(|folder| fs::read_dir(folder).ok());
    let folded = crate::write::fold_name(name);
    let local = [
        folded.clone(),
        format!("{folded}.md"),
        format!("{folded}.canvas"),
    ];
    let entry = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok());
    let found = entry.into_iter().find(|entry| {
        !own.contains(&entry.as_str()) && local.contains(&crate::write::fold_name(entry))
    });
    found.or_else(|| {
        spellings.into_iter().find(|spelling| {
            vault
                .index
                .reserved
                .iter()
                .any(|reserved| crate::write::fold_name(reserved) == *spelling)
        })
    })
}

/// A day's note keeps the date it is named by (RN-6), even in a rename preview.
pub(crate) fn planned_name(
    vault: &Vault,
    meta: &basa_core::model::PageMeta,
    old_name: &str,
    title: &str,
) -> String {
    let journal = find_journal(&vault.index.state).map(|page| &page.id);
    if journal.is_some() && meta.parent_id.as_ref() == journal && parse_date_key(old_name).is_some()
    {
        old_name.to_owned()
    } else {
        safe_file_name(title, NAME_UNITS)
    }
}

/// `Vault::rename_page` (RN-1 to RN-12): the page file, its folder and its conflict copies take the name the title
/// gives, `title:` is kept right and the links to the page follow, all under one lock.
pub(crate) fn rename_page(
    vault: &mut Vault,
    id: &PageId,
    title: &str,
    writer: &str,
    expected: Option<&Revision>,
    restore_name: Option<&str>,
) -> RenameOutcome {
    let at = vault
        .index
        .state
        .pages
        .get(id)
        .map_or("", |meta| meta.path.as_str())
        .to_owned();
    let guard = match crate::move_page::acquire(vault) {
        Ok(guard) => guard,
        Err((code, message)) => return RenameOutcome::rejected(&at, code, message),
    };
    let outcome = locked(vault, &guard, id, title, writer, expected, restore_name);
    drop(guard);
    outcome
}

fn locked(
    vault: &mut Vault,
    guard: &LockGuard,
    id: &PageId,
    title: &str,
    writer: &str,
    expected: Option<&Revision>,
    restore_name: Option<&str>,
) -> RenameOutcome {
    let Some(meta) = vault.index.state.pages.get(id).cloned() else {
        return RenameOutcome::rejected(
            "",
            RejectCode::NotFound,
            format!("no page has the id {id}"),
        );
    };
    let at = meta.path.clone();
    let refuse = |code, message: String| RenameOutcome::rejected(&at, code, message);
    if !is_writer_name(writer) {
        return refuse(
            RejectCode::Invalid,
            format!("writer {writer:?} is not [A-Za-z0-9_-]{{1,32}}"),
        );
    }
    if !vault.state_dir.is_dir() {
        return refuse(
            RejectCode::Io,
            format!(
                "the state directory {} no longer exists",
                vault.state_dir.display()
            ),
        );
    }
    let folder_only = vault.index.folder_only.contains(id);
    if vault_paths::is_in_trash(&at) || meta.trashed_at.is_some() {
        return refuse(
            RejectCode::Invalid,
            "a page in the trash is not renamed".into(),
        );
    }
    if !folder_only && !at.ends_with(".md") {
        return refuse(
            RejectCode::Invalid,
            "only Markdown pages and folder pages are renamed".into(),
        );
    }
    let root = vault.root.clone();
    let old_folder = if folder_only {
        at.clone()
    } else {
        strip_extension(&at).to_owned()
    };
    let dir = dirname(&old_folder).to_owned();
    let old_name = basename(&old_folder).to_owned();
    let own = if folder_only {
        None
    } else {
        match read::read_file(&root, &at) {
            Ok(bytes) => Some(bytes),
            Err(paths::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                return refuse(
                    RejectCode::NotFound,
                    format!("{at} is gone from the workspace"),
                );
            }
            Err(error) => return refuse(RejectCode::Io, error.to_string()),
        }
    };
    let revision = own.as_deref().map(revision_of);
    if let Some(expected) = expected {
        let Some(current) = &revision else {
            return refuse(
                RejectCode::Invalid,
                "A folder without a page has no revision.".into(),
            );
        };
        if current != expected {
            let mut outcome = refuse(
                RejectCode::Conflict,
                format!("{at} is at revision {current}, not at {expected}: nothing was renamed"),
            );
            outcome.revisions.insert(id.clone(), current.clone());
            return outcome;
        }
    }
    if let Some(bytes) = &own {
        let page = envelope::parse_page(bytes, &IndexResolver::new(&vault.index, &dir), LIMITS);
        if let Some(reason) = page.read_only {
            return refuse(
                RejectCode::ReadOnly,
                format!("the page is read-only ({reason:?})"),
            );
        }
    }
    let title = normalize_title(title);
    // An explicit title may not have matched the original file name. Restore the two together.
    let name = match restore_name {
        // It can be longer than a name made from a title; the byte limit below still holds.
        Some(name) if safe_file_name(name, MAX_NAME_BYTES) == name => name.to_owned(),
        Some(_) => {
            return refuse(
                RejectCode::Invalid,
                "The original file name is not safe to restore.".into(),
            );
        }
        None => planned_name(vault, &meta, &old_name, &title),
    };
    let moving = name != old_name;
    if moving {
        let own_entries = [
            old_name.as_str(),
            own.as_ref().map_or("", |_| basename(&at)),
        ];
        if let Some(entry) = taken(vault, id, &dir, &name, own_entries) {
            return refuse(
                RejectCode::Exists,
                format!("{entry} already exists in the folder"),
            );
        }
        if name.len() + ".md".len() > MAX_NAME_BYTES {
            return refuse(
                RejectCode::Invalid,
                format!("the title makes a file name over {MAX_NAME_BYTES} bytes"),
            );
        }
    }
    let new_folder = join_path(&[&dir, &name]);
    let target = Target {
        old_file: (!folder_only).then(|| at.clone()),
        new_file: (!folder_only).then(|| format!("{new_folder}.md")),
        old_folder,
        new_folder,
        old_name,
        new_name: name.clone(),
        dir: dir.clone(),
        new_dir: dir,
    };

    // What the links look like now, before the files move and the index is read again. A relation link by title to
    // a page that shares the new title becomes ambiguous, so those pages are watched with the renamed one.
    let shown = if title.is_empty() || title == name {
        &name
    } else {
        &title
    };
    let key = fold_text(shown);
    let mut watched = BTreeSet::from([id.clone()]);
    let same_title = vault
        .index
        .state
        .pages
        .values()
        .filter(|page| fold_text(page.display_title()) == key);
    watched.extend(same_title.map(|page| page.id.clone()));
    let (mut rewrites, mut failed, rows) = if moving {
        let (rewrites, mut failed) = rewrite_links(vault, id, &name);
        let (rows, row_failures) = crate::relation_links::capture_rows(vault, &watched);
        failed.extend(row_failures);
        (rewrites, failed, rows)
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };

    let mut warnings: Vec<String> = Vec::new();
    if moving
        && let Err((code, message)) =
            commit_move(vault, guard, &target, writer, false, &mut warnings)
    {
        return refuse(code, message);
    }
    let new_at = target.moved(&at);
    let mut outcome = RenameOutcome {
        outcome: Outcome::Applied,
        path: new_at.clone(),
        revisions: std::collections::BTreeMap::default(),
        retargeted: Vec::new(),
        code: None,
        message: None,
        warnings: Vec::new(),
    };
    if let Some(revision) = revision {
        outcome.revisions.insert(id.clone(), revision);
    }

    // The page itself first: its links, then its `title:`; the other pages after it, in path order.
    let own_rewrite = rewrites
        .iter()
        .position(|rewrite| rewrite.id == *id)
        .map(|at| rewrites.remove(at));
    let indexed = vault
        .index
        .state
        .pages
        .get(id)
        .is_some_and(|meta| meta.path == new_at);
    let mut writes: Vec<(Linking, bool)> = Vec::new();
    if let Some(original) = &own {
        let current = own_rewrite
            .as_ref()
            .map_or(original, |rewrite| &rewrite.bytes);
        let implied = title.is_empty() || title == name;
        let set = Map::from_iter([(
            "title".to_owned(),
            if implied {
                Value::Null
            } else {
                Value::String(title)
            },
        )]);
        let bytes = patch_frontmatter(current, &set).bytes;
        if bytes != *original {
            match vault.base.put(original) {
                Ok(base) => writes.push((
                    Linking {
                        id: id.clone(),
                        path: new_at.clone(),
                        base,
                        bytes,
                    },
                    true,
                )),
                Err(_) => push_warning(&mut warnings, "title"),
            }
        }
    }
    for rewrite in rewrites {
        let path = target.moved(&rewrite.path);
        match vault.base.put(&rewrite.original) {
            Ok(base) => writes.push((
                Linking {
                    id: rewrite.id,
                    path,
                    base,
                    bytes: rewrite.bytes,
                },
                false,
            )),
            Err(error) => failed.push((path, RejectCode::Io, format!("base store: {error}"))),
        }
    }
    writes.sort_by(|(a, a_own), (b, b_own)| b_own.cmp(a_own).then_with(|| a.path.cmp(&b.path)));
    for (write, own_page) in writes {
        if own_page && !indexed {
            // Without the new path in the index a write would give the page a new id.
            push_warning(&mut warnings, "index");
            push_warning(&mut warnings, "title");
            continue;
        }
        let done = write_page(vault, guard, writer, &write);
        merge_warnings(&mut warnings, &done.outcome.warnings);
        if applied(&done.outcome) {
            if let Some(revision) = &done.outcome.revision {
                outcome.revisions.insert(write.id.clone(), revision.clone());
            }
        } else {
            if done.outcome.outcome == Outcome::Conflict && own_page {
                outcome.outcome = Outcome::Conflict;
            }
            push_warning(&mut warnings, if own_page { "title" } else { "retarget" });
        }
        if !own_page {
            outcome.retargeted.push(done.outcome);
        }
    }
    let mut reported = BTreeSet::new();
    for (path, code, message) in failed {
        if reported.insert(path.clone()) {
            push_warning(&mut warnings, "retarget");
            outcome
                .retargeted
                .push(WriteOutcome::rejected(&path, code, message));
        }
    }
    crate::relation_links::relink_rows(vault, guard, writer, &rows, &mut outcome, &mut warnings);
    outcome.warnings = warnings;
    vault.refresh(&[], &[]);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::move_page::support::{exists, fixture, id_at, text, tree_at};
    use crate::paths::test_support::TempDir;
    use crate::write::with_fault;
    use std::time::Duration;

    fn page(id: &str, body: &str) -> String {
        format!("---\nid: {id}\n---\n{body}")
    }

    /// Opens a vault of `files`, renames the page at `path` and returns what is left to look at.
    fn renamed(files: &[(&str, &str)], path: &str, title: &str) -> (TempDir, Vault, RenameOutcome) {
        let (dir, mut vault) = fixture("rename", files);
        let id = id_at(&vault, path);
        let outcome = vault.rename_page(&id, title, "tester");
        (dir, vault, outcome)
    }

    fn rejection(out: &RenameOutcome) -> (RejectCode, &str) {
        assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
        assert!(out.revisions.is_empty() && out.retargeted.is_empty());
        (out.code.unwrap(), out.message.as_deref().unwrap())
    }

    /// `kind path` of every committed journal line since the vault opened, in order.
    fn commits(vault: &Vault) -> Vec<String> {
        let mut segments: Vec<_> = fs::read_dir(vault.state_dir().join("journal"))
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        segments.sort_by_key(std::fs::DirEntry::path);
        let lines: String = segments
            .iter()
            .map(|s| fs::read_to_string(s.path()).unwrap())
            .collect();
        let lines = lines
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap());
        lines
            .filter(|l| l["phase"] == "commit")
            .map(|l| {
                format!(
                    "{} {}",
                    l["kind"].as_str().unwrap(),
                    l["path"].as_str().unwrap()
                )
            })
            .collect()
    }

    fn retargeted(out: &RenameOutcome) -> Vec<String> {
        out.retargeted
            .iter()
            .map(|w| format!("{}:{:?}", w.path, w.outcome))
            .collect()
    }

    const A: &str = "# Alpha\n";
    const COPY: &str = "Projects/Alpha (conflict agent 2026-01-02 030405).md";

    fn tree_fixture() -> Vec<(&'static str, String)> {
        let links = "plain [[Alpha]]\n\npath [[Projects/Alpha]]\n\nalias [[Alpha|the A]]\n\nanchor [[Alpha#Heading]]\n\nembed ![[Alpha]]\n\nmd [x](Projects/Alpha.md)\n\nangle [y](<Projects/Alpha.md>)\n\nrel [z](./Projects/Alpha.md)\n\nbeta [[Beta]]\n\n`[[Alpha]]` in code\n\n```\n[[Alpha]]\n```\n\n<a href=\"Projects/Alpha.md\">html</a>\n";
        vec![
            ("Projects.md", page("proj0001", "# Projects\n")),
            ("Projects/Alpha.md", page("alpha001", "# Alpha\n\nbody\n")),
            (
                "Projects/Alpha/Sub.md",
                page("sub00001", "Up: [Alpha](../Alpha.md) and [[Alpha]]\n"),
            ),
            (COPY, "theirs\n".to_owned()),
            ("Projects/Alpha/Deep/Deeper.md", page("deep0001", "d\n")),
            ("Projects/Beta.md", page("beta0001", "# Beta\n")),
            ("Links.md", page("links001", links)),
            ("Other.md", page("other001", "nothing here\n")),
            ("attachments/pic.png", "png".to_owned()),
        ]
    }

    fn files_of<'a>(owned: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
        owned
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect()
    }

    #[test]
    fn a_rename_moves_the_page_its_folder_and_copies_and_rewrites_every_link_to_it() {
        let owned = tree_fixture();
        let (_dir, vault, out) = renamed(&files_of(&owned), "Projects/Alpha.md", "Gamma");
        assert_eq!(
            (out.outcome, out.path.as_str(), out.code, out.warnings.len()),
            (Outcome::Applied, "Projects/Gamma.md", None, 0)
        );
        assert_eq!(out.revisions.len(), 3);
        assert_eq!(
            retargeted(&out),
            ["Links.md:Applied", "Projects/Gamma/Sub.md:Applied"]
        );
        let gone = ["Projects/Alpha.md", "Projects/Alpha", COPY];
        assert!(gone.iter().all(|path| !exists(&vault, path)));
        let copy = "Projects/Gamma (conflict agent 2026-01-02 030405).md";
        assert_eq!(text(&vault, copy), "theirs\n");
        assert_eq!(
            text(&vault, "Projects/Gamma.md"),
            page("alpha001", "# Alpha\n\nbody\n")
        );
        assert_eq!(
            text(&vault, "Projects/Gamma/Deep/Deeper.md"),
            page("deep0001", "d\n")
        );
        assert_eq!(
            text(&vault, "Projects/Gamma/Sub.md"),
            page("sub00001", "Up: [Alpha](../Gamma.md) and [[Gamma]]\n")
        );
        let rewritten = "plain [[Gamma]]\n\npath [[Projects/Gamma]]\n\nalias [[Gamma|the A]]\n\nanchor [[Gamma#Heading]]\n\nembed ![[Gamma]]\n\nmd [x](Projects/Gamma.md)\n\nangle [y](<Projects/Gamma.md>)\n\nrel [z](./Projects/Gamma.md)\n\nbeta [[Beta]]\n\n`[[Alpha]]` in code\n\n```\n[[Alpha]]\n```\n\n<a href=\"Projects/Alpha.md\">html</a>\n";
        assert_eq!(text(&vault, "Links.md"), page("links001", rewritten));
        assert_eq!(
            commits(&vault),
            [
                "deleted Projects/Alpha.md",
                "created Projects/Gamma.md",
                "deleted Projects/Alpha (conflict agent 2026-01-02 030405).md",
                "created Projects/Gamma (conflict agent 2026-01-02 030405).md",
                "deleted Projects/Alpha/Deep/Deeper.md",
                "created Projects/Gamma/Deep/Deeper.md",
                "deleted Projects/Alpha/Sub.md",
                "created Projects/Gamma/Sub.md",
                "applied Links.md",
                "applied Projects/Gamma/Sub.md",
            ]
        );
        // the index knows the new path, with the ids unchanged
        assert_eq!(id_at(&vault, "Projects/Gamma.md"), "alpha001");
        assert_eq!(id_at(&vault, "Projects/Gamma/Sub.md"), "sub00001");
    }

    #[test]
    fn the_title_key_is_written_only_when_the_file_name_does_not_imply_the_title() {
        let nbsp = "nb\u{a0}sp";
        let long = "y".repeat(121);
        let table: Vec<(&str, String, Option<String>)> = vec![
            ("Gamma", "Gamma.md".into(), None),
            ("A/B: C?", "A B C.md".into(), Some("\"A/B: C?\"".into())),
            ("   Spaced   Out   ", "Spaced Out.md".into(), None),
            ("two\nlines", "two lines.md".into(), None),
            ("A\tB", "A B.md".into(), None),
            (" lead", "lead.md".into(), None),
            ("Alpha ", "Alpha.md".into(), None),
            (nbsp, "nb sp.md".into(), Some(nbsp.into())),
            ("Trailing.", "Trailing.md".into(), Some("Trailing.".into())),
            ("a:b", "a b.md".into(), Some("a:b".into())),
            ("Q?", "Q.md".into(), Some("Q?".into())),
            ("tag#1", "tag 1.md".into(), Some("tag#1".into())),
            ("a|b", "a b.md".into(), Some("a|b".into())),
            ("<tag>", "tag.md".into(), Some("<tag>".into())),
            (".hidden", "hidden.md".into(), Some(".hidden".into())),
            ("con", "Untitled.md".into(), Some("con".into())),
            ("/", "Untitled.md".into(), Some("/".into())),
            ("Name...", "Name.md".into(), Some("Name...".into())),
            ("A\0B", "A B.md".into(), Some("\"A\\0B\"".into())),
            (
                long.as_str(),
                format!("{}.md", "y".repeat(120)),
                Some(long.clone()),
            ),
            ("Report.md", "Report.md.md".into(), None),
            ("Dots.in.name", "Dots.in.name.md".into(), None),
            ("", "Untitled.md".into(), None),
            ("  ", "Untitled.md".into(), None),
            ("x\u{200b}y", "x\u{200b}y.md".into(), None),
        ];
        for (title, file, key) in table {
            let (_dir, vault, out) =
                renamed(&[("Alpha.md", &page("alpha001", A))], "Alpha.md", title);
            assert_eq!(
                (out.outcome, out.path.as_str()),
                (Outcome::Applied, file.as_str()),
                "{title:?}"
            );
            let expected = match key {
                Some(key) => format!("---\nid: alpha001\ntitle: {key}\n---\n{A}"),
                None => page("alpha001", A),
            };
            assert_eq!(text(&vault, &file), expected, "{title:?}");
        }
    }

    #[test]
    fn a_title_that_the_name_implies_removes_a_stale_key_and_an_equal_name_moves_nothing() {
        let stale = "---\nid: alpha001\ntitle: Old\naliases: [Nick]\n---\n# Alpha\n";
        for title in ["Alpha", "Alpha ", "  Alpha  "] {
            let (_dir, vault, out) = renamed(
                &[
                    ("Alpha.md", stale),
                    ("alphabet.md", &page("ab000001", "x\n")),
                ],
                "Alpha.md",
                title,
            );
            assert_eq!(
                (out.outcome, out.path.as_str(), out.revisions.len()),
                (Outcome::Applied, "Alpha.md", 1),
                "{title:?}"
            );
            assert_eq!(
                text(&vault, "Alpha.md"),
                "---\nid: alpha001\naliases: [Nick]\n---\n# Alpha\n"
            );
            assert_eq!(
                (retargeted(&out), commits(&vault)),
                (vec![], vec!["applied Alpha.md".to_owned()])
            );
        }
        let (_dir, vault, out) =
            renamed(&[("Alpha.md", &page("alpha001", A))], "Alpha.md", "Alpha");
        assert_eq!(
            (
                out.revisions.len(),
                commits(&vault).len(),
                text(&vault, "Alpha.md")
            ),
            (1, 0, page("alpha001", A))
        );
    }

    #[test]
    fn a_page_without_an_id_keeps_the_id_the_index_gave_it_and_gets_none_in_its_file() {
        let (dir, mut vault) = fixture(
            "rename-noid",
            &[("NoId.md", "# no id\n"), ("NoId/Kid.md", "# kid\n")],
        );
        let (page_id, kid) = (id_at(&vault, "NoId.md"), id_at(&vault, "NoId/Kid.md"));
        let out = vault.rename_page(&page_id, "Renamed", "t");
        assert_eq!(
            (out.outcome, out.path.as_str()),
            (Outcome::Applied, "Renamed.md")
        );
        assert_eq!(text(&vault, "Renamed.md"), "# no id\n");
        let reopened = crate::move_page::support::open(&dir);
        assert_eq!(
            (id_at(&vault, "Renamed.md"), id_at(&vault, "Renamed/Kid.md")),
            (page_id.clone(), kid.clone())
        );
        assert_eq!(
            (
                id_at(&reopened, "Renamed.md"),
                id_at(&reopened, "Renamed/Kid.md")
            ),
            (page_id, kid)
        );
    }

    #[test]
    fn the_path_index_follows_a_rename_and_an_imported_key_with_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../spec/fixtures/vaults/older-layout/input");
        let dir = TempDir::new("rename-keys");
        for entry in fs::read_dir(&root).unwrap().flatten() {
            let target = dir.path().join("vault").join(entry.file_name());
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            if entry.file_type().unwrap().is_dir() {
                for inner in fs::read_dir(entry.path()).unwrap().flatten() {
                    dir.write(
                        &format!(
                            "vault/{}/{}",
                            entry.file_name().to_string_lossy(),
                            inner.file_name().to_string_lossy()
                        ),
                        &fs::read(inner.path()).unwrap(),
                    );
                }
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
        let mut vault = crate::move_page::support::open(&dir);
        let before = vault.index().path_index.clone();
        let first = id_at(&vault, "Middle/First.md");
        let out = vault.rename_page(&first, "One", "t");
        assert_eq!(
            (out.outcome, out.path.as_str()),
            (Outcome::Applied, "Middle/One.md")
        );
        for open in [&vault, &crate::move_page::support::open(&dir)] {
            let index = &open.index().path_index;
            assert_eq!(
                index.ids.get("Middle/One.md"),
                before.ids.get("Middle/First.md")
            );
            assert_eq!(
                index.order_keys.get("Middle/One.md"),
                before.order_keys.get("Middle/First.md")
            );
            assert!(
                !index.ids.contains_key("Middle/First.md")
                    && !index.order_keys.contains_key("Middle/First.md")
            );
            assert_eq!(id_at(open, "Middle/One.md"), "m-first");
        }
    }

    #[test]
    fn every_refusal_has_its_code_and_message_and_changes_nothing() {
        let files = [
            ("Alpha.md", page("alpha001", A)),
            ("Beta.md", page("beta0001", "b\n")),
            ("Board.canvas", "{}".to_owned()),
            (".trash/Old.md", page("old00001", "o\n")),
            ("img/pic.png", "x".to_owned()),
            ("Notes.txt", "n".to_owned()),
            ("alpha2.canvas", "{}".to_owned()),
            ("Folder/Inner.md", page("inner001", "i\n")),
            ("Projects/Beta.md", page("pbeta001", "b\n")),
            ("Projects/Alpha.md", page("palpha01", "a\n")),
            ("attachments/pic.png", "x".to_owned()),
        ];
        let owned: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let (_dir, mut vault) = fixture("rename-refusals", &owned);
        let (alpha, projects_alpha, canvas) = (
            id_at(&vault, "Alpha.md"),
            id_at(&vault, "Projects/Alpha.md"),
            id_at(&vault, "Board.canvas"),
        );
        let trashed = id_at(&vault, ".trash/Old.md");
        let mut check = |id: &str, title: &str, writer: &str, code: RejectCode, message: &str| {
            let out = vault.rename_page(&id.to_owned(), title, writer);
            assert_eq!(
                (rejection(&out), out.path.as_str()),
                ((code, message), out.path.as_str()),
                "{title:?}"
            );
            out.path
        };
        assert_eq!(
            check(
                "nope",
                "X",
                "tester",
                RejectCode::NotFound,
                "no page has the id nope"
            ),
            ""
        );
        assert_eq!(
            check(
                "nope",
                "X",
                "bad writer!",
                RejectCode::NotFound,
                "no page has the id nope"
            ),
            ""
        );
        assert_eq!(
            check(
                &alpha,
                "Y",
                "bad writer!",
                RejectCode::Invalid,
                "writer \"bad writer!\" is not [A-Za-z0-9_-]{1,32}"
            ),
            "Alpha.md"
        );
        assert_eq!(
            check(
                &alpha,
                "Beta",
                "bad writer!",
                RejectCode::Invalid,
                "writer \"bad writer!\" is not [A-Za-z0-9_-]{1,32}"
            ),
            "Alpha.md"
        );
        assert_eq!(
            check(
                &canvas,
                "Beta",
                "tester",
                RejectCode::Invalid,
                "only Markdown pages and folder pages are renamed"
            ),
            "Board.canvas"
        );
        assert_eq!(
            check(
                &trashed,
                "Beta",
                "tester",
                RejectCode::Invalid,
                "a page in the trash is not renamed"
            ),
            ".trash/Old.md"
        );
        let taken = [
            ("Beta", "Beta.md"),
            ("BETA", "Beta.md"),
            ("Folder", "Folder"),
            ("attachments", "attachments"),
            ("Board", "Board.canvas"),
            ("ALPHA2", "alpha2.canvas"),
            ("img", "img"),
            ("Notes.txt", "Notes.txt"),
        ];
        for (title, existing) in taken {
            let message = format!("{existing} already exists in the folder");
            assert_eq!(
                check(&alpha, title, "tester", RejectCode::Exists, &message),
                "Alpha.md"
            );
        }
        assert_eq!(
            check(
                &projects_alpha,
                "BETA",
                "tester",
                RejectCode::Exists,
                "Projects/Beta.md already exists in the folder"
            ),
            "Projects/Alpha.md"
        );
        let long = "한".repeat(85);
        assert_eq!(
            check(
                &alpha,
                &long,
                "tester",
                RejectCode::Invalid,
                "the title makes a file name over 255 bytes"
            ),
            "Alpha.md"
        );
        assert_eq!(
            check(
                &alpha,
                &"한".repeat(100),
                "tester",
                RejectCode::Invalid,
                "the title makes a file name over 255 bytes"
            ),
            "Alpha.md"
        );
        assert!(
            ["Alpha.md", "Board.canvas", ".trash/Old.md"]
                .iter()
                .all(|path| exists(&vault, path))
        );
        // a plain file next to the title, a hidden folder and 84 Korean characters are not clashes
        let mut rename_ok = |title: &str| vault.rename_page(&alpha, title, "tester").outcome;
        assert_eq!(rename_ok(&"한".repeat(84)), Outcome::Applied);
        assert_eq!(rename_ok("pic"), Outcome::Applied);
        assert!(exists(&vault, "pic.md") && commits(&vault).len() >= 2);
    }

    #[test]
    fn a_page_that_cannot_be_read_as_a_page_or_is_gone_is_refused() {
        let (dir, mut vault) = fixture(
            "rename-unreadable",
            &[
                ("Alpha.md", &page("alpha001", A)),
                ("Beta.md", &page("beta0001", "b\n")),
            ],
        );
        dir.write("vault/Bad.md", b"---\nid: bad00001\n---\n\xff\xfe bad\n");
        let id = id_at(&crate::move_page::support::open(&dir), "Bad.md");
        let mut vault = {
            vault.refresh(&[], &[]);
            crate::move_page::support::open(&dir)
        };
        let out = vault.rename_page(&id, "Beta", "tester");
        assert_eq!(
            rejection(&out),
            (RejectCode::ReadOnly, "the page is read-only (InvalidUtf8)")
        );
        let alpha = id_at(&vault, "Alpha.md");
        fs::remove_file(vault.root().join("Alpha.md")).unwrap();
        let out = vault.rename_page(&alpha, "Beta", "tester");
        assert_eq!(
            rejection(&out),
            (RejectCode::NotFound, "Alpha.md is gone from the workspace")
        );
        assert_eq!(out.path, "Alpha.md");
    }

    #[test]
    fn the_lock_is_taken_first_and_a_holder_makes_every_refusal_a_timeout() {
        let (_dir, mut vault) = fixture(
            "rename-lock",
            &[
                ("Alpha.md", &page("alpha001", A)),
                ("Beta.md", &page("beta0001", "b\n")),
            ],
        );
        let holder = crate::lock::test_support::HeldElsewhere::take(vault.root());
        let started = std::time::Instant::now();
        let out = vault.rename_page(&"nope".to_owned(), "X", "tester");
        assert!(
            started.elapsed() >= Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(
            rejection(&out),
            (
                RejectCode::LockTimeout,
                "the workspace lock stayed held by another writer for 10 seconds"
            )
        );
        assert_eq!(out.path, "");
        drop(holder);
        let alpha = id_at(&vault, "Alpha.md");
        assert_eq!(
            vault.rename_page(&alpha, "Gamma", "tester").outcome,
            Outcome::Applied
        );
    }

    #[test]
    fn a_taken_copy_name_is_refused_before_anything_moves() {
        let owned = [
            ("Projects/Alpha.md", page("alpha001", A)),
            (
                "Projects/Gamma (conflict x 2026-01-02 030405).md",
                "already\n".to_owned(),
            ),
            (
                "Projects/Alpha (conflict x 2026-01-02 030405).md",
                "mine\n".to_owned(),
            ),
        ];
        let (_dir, vault, out) = renamed(&files_of(&owned), "Projects/Alpha.md", "Gamma");
        let message = "operation 0 (rename Projects/Alpha (conflict x 2026-01-02 030405).md): \"Projects/Gamma (conflict x 2026-01-02 030405).md\" already exists";
        assert_eq!(rejection(&out), (RejectCode::Exists, message));
        assert_eq!(
            (
                out.path.as_str(),
                exists(&vault, "Projects/Alpha.md"),
                exists(&vault, "Projects/Gamma.md")
            ),
            ("Projects/Alpha.md", true, false)
        );
        assert!(commits(&vault).is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_failed_step_puts_the_steps_before_it_back() {
        let chflags = |flag: &str, path: &Path| {
            std::process::Command::new("chflags")
                .arg(flag)
                .arg(path)
                .status()
                .unwrap()
                .success()
        };
        for victim in [
            "Alpha.md",
            "Alpha",
            "Alpha (conflict x 2026-01-02 030405).md",
        ] {
            let owned = [
                ("Alpha.md", page("alpha001", A)),
                ("Alpha/Sub.md", page("sub00001", "s\n")),
                ("Alpha (conflict x 2026-01-02 030405).md", "c\n".to_owned()),
            ];
            let (_dir, mut vault) = fixture("rename-rollback", &files_of(&owned));
            let id = id_at(&vault, "Alpha.md");
            let locked = vault.root().join(victim);
            assert!(chflags("uchg", &locked), "chflags");
            let before = tree_at(vault.root(), "");
            let out = vault.rename_page(&id, "Beta", "tester");
            chflags("nouchg", &locked);
            let (code, message) = rejection(&out);
            assert_eq!(code, RejectCode::Io, "{victim}");
            assert!(
                message.starts_with(&format!("operation 0 (rename {victim}): ")),
                "{message}"
            );
            assert_eq!(tree_at(vault.root(), ""), before, "{victim}");
            assert!(
                commits(&vault).is_empty(),
                "intent lines stay without commit lines"
            );
        }
    }

    #[test]
    fn a_link_is_rewritten_in_the_authors_form_and_links_to_other_pages_stay() {
        let cases: [(&str, &str, &str, &str); 5] = [
            (
                "[[Alpha]] [[alpha]] [[ALPHA]] [[Projects/Alpha]] [[projects/alpha]] [[Alpha.md]] [[Projects/Alpha.md]]\n",
                "alpha",
                "Projects/alpha.md",
                "[[alpha]] [[alpha]] [[alpha]] [[Projects/alpha]] [[projects/alpha]] [[alpha.md]] [[Projects/alpha.md]]\n",
            ),
            (
                "[[Alpha]] [[Projects/Alpha]] [[Archive/Alpha]]\n",
                "Gamma",
                "Projects/Gamma.md",
                "[[Gamma]] [[Projects/Gamma]] [[Archive/Alpha]]\n",
            ),
            (
                "sub [[Projects/Alpha/Sub]] and [[Sub]] and [s](Projects/Alpha/Sub.md) and [a](Projects/Alpha.md) and [[Alpha/Sub]]\n",
                "Gamma",
                "Projects/Gamma.md",
                "sub [[Projects/Alpha/Sub]] and [[Sub]] and [s](Projects/Alpha/Sub.md) and [a](Projects/Gamma.md) and [[Alpha/Sub]]\n",
            ),
            (
                "[[Fancy Title]] [[Nick]] [[Alpha]]\n",
                "Gamma",
                "Projects/Gamma.md",
                "[[Gamma]] [[Gamma]] [[Gamma]]\n",
            ),
            (
                "[x](Projects/Alpha.md) [y](<Projects/Alpha.md>)\n",
                "A B C",
                "Projects/A B C.md",
                "[x](Projects/A%20B%20C.md) [y](<Projects/A B C.md>)\n",
            ),
        ];
        for (links, title, path, expected) in cases {
            let mut alpha = page("alpha001", "# a\n");
            if links.contains("Nick") {
                alpha = alpha.replace(
                    "id: alpha001",
                    "id: alpha001\ntitle: Fancy Title\naliases: [Nick]",
                );
            }
            let mut owned = vec![
                ("Projects/Alpha.md", alpha),
                ("Projects/Alpha/Sub.md", page("sub00001", "s\n")),
                ("Links.md", page("links001", links)),
            ];
            if links.contains("Archive/") {
                owned.push(("Archive/Alpha.md", page("old00001", "old\n")));
            }
            let (_dir, vault, out) = renamed(&files_of(&owned), "Projects/Alpha.md", title);
            assert_eq!(
                (out.outcome, out.path.as_str()),
                (Outcome::Applied, path),
                "{links}"
            );
            assert_eq!(
                text(&vault, "Links.md"),
                page("links001", expected),
                "{links}"
            );
        }
    }

    #[test]
    fn the_other_alpha_is_renamed_without_touching_links_to_the_first() {
        let owned = [
            ("Projects/Alpha.md", page("alpha001", A)),
            ("Archive/Alpha.md", page("old00001", "old\n")),
            ("Links.md", page("links001", "[[Alpha]]\n")),
        ];
        let (_dir, vault, out) = renamed(&files_of(&owned), "Archive/Alpha.md", "Gamma");
        assert_eq!((out.outcome, retargeted(&out)), (Outcome::Applied, vec![]));
        assert_eq!(text(&vault, "Links.md"), page("links001", "[[Alpha]]\n"));
    }

    #[test]
    fn line_ends_and_the_rest_of_a_linking_page_keep_their_bytes() {
        let (dir, mut vault) = fixture("rename-crlf", &[("Alpha.md", &page("alpha001", A))]);
        dir.write(
            "vault/Links.md",
            b"---\r\nid: links001\r\n---\r\n[[Alpha]]\r\n\r\ntext [[Alpha|a]]\r\n",
        );
        let mut vault = {
            vault.refresh(&[], &[]);
            crate::move_page::support::open(&dir)
        };
        let id = id_at(&vault, "Alpha.md");
        let out = vault.rename_page(&id, "Beta", "tester");
        assert_eq!(retargeted(&out), ["Links.md:Applied"]);
        assert_eq!(
            text(&vault, "Links.md"),
            "---\r\nid: links001\r\n---\r\n[[Beta]]\r\n\r\ntext [[Beta|a]]\r\n"
        );
    }

    #[test]
    fn a_dotted_name_and_a_database_row_are_renamed_like_any_page() {
        let owned = [
            ("Alpha.v2.md", page("alpha001", "x\n")),
            ("L.md", page("l0000001", "[[Alpha.v2]] [x](Alpha.v2.md)\n")),
        ];
        let (_dir, vault, out) = renamed(&files_of(&owned), "Alpha.v2.md", "Alpha v3");
        assert_eq!(
            (out.path.as_str(), text(&vault, "L.md")),
            (
                "Alpha v3.md",
                page("l0000001", "[[Alpha v3]] [x](Alpha%20v3.md)\n")
            )
        );
    }

    #[test]
    fn a_linking_page_that_cannot_be_written_is_a_retarget_warning_and_the_rename_stands() {
        let (dir, mut vault) = fixture(
            "rename-ro-link",
            &[
                ("Alpha.md", &page("alpha001", A)),
                ("Links.md", &page("links001", "[[Alpha]]\n")),
            ],
        );
        dir.write("vault/Ro.md", b"---\nid: ro000001\n---\n[[Alpha]] \xff\n");
        let mut vault = {
            vault.refresh(&[], &[]);
            crate::move_page::support::open(&dir)
        };
        let id = id_at(&vault, "Alpha.md");
        let out = vault.rename_page(&id, "Gamma", "tester");
        assert_eq!(
            (out.outcome, out.warnings.as_slice()),
            (Outcome::Applied, &["retarget".to_owned()][..])
        );
        let shape: Vec<_> = out
            .retargeted
            .iter()
            .map(|w| (w.path.as_str(), w.outcome, w.code))
            .collect();
        assert_eq!(
            shape,
            [
                ("Links.md", Outcome::Applied, None),
                ("Ro.md", Outcome::Rejected, Some(RejectCode::ReadOnly))
            ]
        );
        assert_eq!(text(&vault, "Links.md"), page("links001", "[[Gamma]]\n"));
        assert_eq!(
            fs::read(vault.root().join("Ro.md")).unwrap(),
            b"---\nid: ro000001\n---\n[[Alpha]] \xff\n"
        );
        assert_eq!(out.revisions.len(), 2);
    }

    #[test]
    fn a_page_edited_since_the_index_was_built_is_rewritten_from_its_current_bytes() {
        let (dir, mut vault) = fixture(
            "rename-stale",
            &[
                ("Alpha.md", &page("alpha001", A)),
                ("Links.md", &page("links001", "x\n")),
                ("Late.md", &page("late0001", "no link\n")),
            ],
        );
        let id = id_at(&vault, "Alpha.md");
        dir.write(
            "vault/Links.md",
            page("links001", "now [[Alpha]]\n").as_bytes(),
        );
        dir.write(
            "vault/Late.md",
            page("late0001", "also [[Alpha]] and [[Alpha#Head|x]]\n").as_bytes(),
        );
        dir.write(
            "vault/Alpha.md",
            page("alpha001", "# Alpha edited externally\n").as_bytes(),
        );
        dir.write(
            "vault/New.md",
            page("new00001", "brand new [[Alpha]]\n").as_bytes(),
        );
        let out = vault.rename_page(&id, "Beta", "tester");
        assert_eq!(
            (out.outcome, out.path.as_str()),
            (Outcome::Applied, "Beta.md")
        );
        assert_eq!(retargeted(&out), ["Late.md:Applied", "Links.md:Applied"]);
        assert_eq!(
            text(&vault, "Beta.md"),
            page("alpha001", "# Alpha edited externally\n")
        );
        assert_eq!(text(&vault, "Links.md"), page("links001", "now [[Beta]]\n"));
        assert_eq!(
            text(&vault, "Late.md"),
            page("late0001", "also [[Beta]] and [[Beta#Head|x]]\n")
        );
        assert_eq!(
            text(&vault, "New.md"),
            page("new00001", "brand new [[Alpha]]\n"),
            "a page the index does not know is not touched"
        );
    }

    #[test]
    fn a_case_only_change_moves_the_page_and_a_folder_page_is_renamed_by_its_folder() {
        let owned = tree_fixture();
        let (_dir, vault, out) = renamed(&files_of(&owned), "Projects/Alpha.md", "alpha");
        assert_eq!(
            (out.outcome, out.path.as_str()),
            (Outcome::Applied, "Projects/alpha.md")
        );
        assert!(tree_at(vault.root(), "Projects").contains(&"Projects/alpha/Sub.md".to_owned()));
        assert_eq!(
            text(&vault, "Projects/alpha/Sub.md"),
            page("sub00001", "Up: [Alpha](../alpha.md) and [[alpha]]\n")
        );
        let folder = [
            ("Folder/Inner.md", page("inner001", "# i\n")),
            (
                "L.md",
                page("l0000001", "[[Folder]] [[Folder/Inner]] [[Inner]]\n"),
            ),
        ];
        let (_dir, vault, out) = renamed(&files_of(&folder), "Folder", "A/B: C");
        assert_eq!(
            (out.path.as_str(), out.revisions.len(), out.warnings.len()),
            ("A B C", 1, 0)
        );
        assert_eq!(
            text(&vault, "L.md"),
            page("l0000001", "[[A B C]] [[Folder/Inner]] [[Inner]]\n")
        );
        assert!(exists(&vault, "A B C/Inner.md") && !exists(&vault, "Folder"));
    }

    #[test]
    fn a_days_note_keeps_its_date_and_only_its_title_changes() {
        let journal = "---\nid: jour0001\nkind: journal\n---\n";
        let day = |body: &str, extra: &str| format!("---\nid: day00001\n{extra}---\n{body}");
        let (_dir, vault, out) = renamed(
            &[
                ("Journal.md", journal),
                ("Journal/2026-01-02.md", &day("d\n", "")),
            ],
            "Journal/2026-01-02.md",
            "Renamed day",
        );
        assert_eq!(
            (out.path.as_str(), out.revisions.len()),
            ("Journal/2026-01-02.md", 1)
        );
        assert_eq!(
            text(&vault, "Journal/2026-01-02.md"),
            day("d\n", "title: Renamed day\n")
        );
        let kids = [
            ("Journal.md", journal),
            ("Journal/2026-01-02.md", &day("d\n", "")),
            ("Journal/2026-01-02/Sub.md", "---\nid: sub00001\n---\ns\n"),
        ];
        let (_dir, vault, out) = renamed(&kids, "Journal/2026-01-02.md", "Renamed");
        assert_eq!(out.path, "Journal/2026-01-02.md");
        assert!(exists(&vault, "Journal/2026-01-02/Sub.md"));
        let own_date = [
            ("Journal.md", journal),
            ("Journal/2026-01-02.md", &day("d\n", "title: Custom\n")),
        ];
        let (_dir, vault, out) = renamed(&own_date, "Journal/2026-01-02.md", "2026-01-02");
        assert_eq!(
            (out.path.as_str(), text(&vault, "Journal/2026-01-02.md")),
            ("Journal/2026-01-02.md", day("d\n", ""))
        );
        let moved = [
            (
                "Other/2026-01-02.md",
                day("d\n", ""),
                "Other/2026-01-02.md",
                "Other/Renamed.md",
            ),
            (
                "2026-01-02.md",
                day("d\n", ""),
                "2026-01-02.md",
                "Renamed.md",
            ),
        ];
        for (path, content, from, to) in moved {
            let (_dir, _vault, out) = renamed(&[(path, &content)], from, "Renamed");
            assert_eq!(out.path, to);
        }
        let single = [
            ("Journal.md", journal),
            ("Journal/2026-1-2.md", &day("d\n", "")),
        ];
        assert_eq!(
            renamed(&single, "Journal/2026-1-2.md", "Renamed").2.path,
            "Journal/Renamed.md"
        );
        let plain = [
            ("Journal.md", journal),
            ("Journal/Notes.md", "---\nid: n0000001\n---\nn\n"),
        ];
        assert_eq!(
            renamed(&plain, "Journal/Notes.md", "Notes2").2.path,
            "Journal/Notes2.md"
        );
        let page_itself = [
            ("Journal.md", journal),
            ("Journal/2026-01-02.md", &day("d\n", "")),
        ];
        let (_dir, vault, out) = renamed(&page_itself, "Journal.md", "Diary");
        assert_eq!(out.path, "Diary.md");
        assert!(exists(&vault, "Diary/2026-01-02.md"));
    }

    #[test]
    fn a_failure_after_the_commit_point_is_a_warning_the_rename_and_its_writes_share() {
        for (fault, code) in [
            (Fault::DirSync, "dir_sync"),
            (Fault::JournalCommit, "journal"),
            (Fault::HistoryPrune, "history"),
        ] {
            let owned = [
                ("Alpha.md", page("alpha001", "# a\n")),
                ("L.md", page("l0000001", "[[Alpha]]\n")),
            ];
            let (_dir, mut vault) = fixture("rename-faults", &files_of(&owned));
            let id = id_at(&vault, "Alpha.md");
            let out = with_fault(fault, || vault.rename_page(&id, "Beta", "t"));
            assert_eq!(
                (out.outcome, out.path.as_str()),
                (Outcome::Applied, "Beta.md"),
                "{fault:?}"
            );
            assert_eq!(out.warnings, [code], "{fault:?}");
            assert_eq!(out.retargeted.len(), 1);
            assert_eq!(out.retargeted[0].warnings, [code]);
        }
    }

    #[test]
    fn the_renamed_page_and_each_rewritten_page_keep_what_they_were_in_history() {
        let owned = [
            ("Alpha.md", page("alpha001", "# a\n")),
            ("L.md", page("l0000001", "[[Alpha]]\n")),
        ];
        let (_dir, mut vault) = fixture("rename-history", &files_of(&owned));
        let out = vault.rename_page(&"alpha001".to_owned(), "A/B: Beta", "tester");
        assert_eq!(out.path, "A B Beta.md");
        for id in ["alpha001", "l0000001"] {
            let versions = vault.versions(&id.to_owned()).unwrap();
            let shape: Vec<_> = versions
                .iter()
                .map(|v| (format!("{:?}", v.source), v.writer.as_str()))
                .collect();
            assert_eq!(
                shape,
                [
                    ("Current".to_owned(), "tester"),
                    ("Snapshot".to_owned(), "")
                ],
                "{id}"
            );
        }
        let changes: Vec<_> = vault
            .agent_changes(0)
            .unwrap()
            .iter()
            .map(|c| (c.path.clone(), c.writer.clone()))
            .collect();
        assert_eq!(
            changes,
            [
                ("L.md".to_owned(), "tester".to_owned()),
                ("A B Beta.md".to_owned(), "tester".to_owned())
            ]
        );
    }

    #[test]
    fn files_below_lists_the_markdown_files_that_a_move_takes_along() {
        let dir = TempDir::new("files-below");
        let t = basa_core::legacy_layout::TEMP_MARKER;
        let all = [
            "F/a.md",
            "F/B.MD",
            "F/c.txt",
            "F/img.png",
            "F/sub/d.md",
            "F/sub/deeper/e.md",
            "F/.hidden.md",
            "F/.git/x.md",
            "F/Page (conflict w 2026-01-02 030405).md",
            "F/.basa-tmp-0123456789ab",
            &*format!("F/z.md{t}1"),
            "F/Z.md",
            "Other.md",
            "FF/x.md",
            "f2/x.md",
            "A/a.md",
            "A/B/b.md",
            "Top.md",
        ];
        for path in all {
            dir.write(path, b"x");
        }
        fs::create_dir_all(dir.path().join("F/emptydir")).unwrap();
        let root = dir.path();
        assert_eq!(
            files_below(root, "F"),
            [
                "F/B.MD",
                "F/Page (conflict w 2026-01-02 030405).md",
                "F/Z.md",
                "F/a.md",
                "F/sub/d.md",
                "F/sub/deeper/e.md"
            ]
        );
        assert_eq!(
            files_below(root, "F/sub"),
            ["F/sub/d.md", "F/sub/deeper/e.md"]
        );
        assert_eq!(files_below(root, "A"), ["A/B/b.md", "A/a.md"]);
        for rel in ["nope", "F/a.md", "../x"] {
            assert_eq!(files_below(root, rel), Vec::<String>::new(), "{rel}");
        }
        // callers pass the path of a folder page: these two shapes are as they were
        assert_eq!(files_below(root, "A/"), ["A//B/b.md", "A//a.md"]);
        assert_eq!(files_below(root, ""), ["/Other.md", "/Top.md"]);
        let mut deep = String::from("D");
        for level in 1..=70 {
            deep.push_str(&format!("/l{level}"));
            if (62..=66).contains(&level) {
                dir.write(&format!("{deep}/f{level}.md"), b"x");
            }
        }
        let leaves: Vec<_> = files_below(root, "D")
            .iter()
            .map(|f| f.rsplit('/').next().unwrap().to_owned())
            .collect();
        assert_eq!(leaves, ["f62.md", "f63.md", "f64.md"]);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("A", root.join("Alink")).unwrap();
            std::os::unix::fs::symlink("a.md", root.join("A/link.md")).unwrap();
            assert_eq!(files_below(root, "Alink"), ["Alink/B/b.md", "Alink/a.md"]);
        }
    }

    #[test]
    fn move_steps_does_the_moves_in_order_and_puts_them_back_on_a_failure() {
        let dir = TempDir::new("move-steps");
        let root = dir.path();
        for path in [
            "A.md",
            "A/x.md",
            "A (conflict w 2026-01-02 030405).md",
            "Taken.md",
        ] {
            dir.write(path, b"x");
        }
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let mut warnings = Vec::new();
        let moves = [
            pair(
                "A (conflict w 2026-01-02 030405).md",
                "B (conflict w 2026-01-02 030405).md",
            ),
            pair("A", "B"),
            pair("A.md", "B.md"),
        ];
        assert!(move_steps(root, &moves, &mut warnings).is_ok() && warnings.is_empty());
        let settled = tree_at(root, "");
        assert!(settled.contains(&"B/x.md".to_owned()) && settled.contains(&"B.md".to_owned()));
        let failures = [
            (
                vec![
                    pair("B.md", "C.md"),
                    pair("B", "C"),
                    pair("Taken.md", "C.md"),
                ],
                RejectCode::Exists,
                "operation 0 (rename Taken.md): \"C.md\" already exists",
            ),
            (
                vec![pair("B.md", "C.md"), pair("nope", "D"), pair("B", "C")],
                RejectCode::NotFound,
                "operation 0 (rename nope): does not exist",
            ),
            (
                vec![pair("nope", "D"), pair("B.md", "C.md")],
                RejectCode::NotFound,
                "operation 0 (rename nope): does not exist",
            ),
            (
                vec![pair("B.md", "C.md"), pair("B", "../out")],
                RejectCode::Invalid,
                "operation 0 (rename B): invalid path \"../out\"",
            ),
        ];
        for (moves, code, message) in failures {
            assert_eq!(
                move_steps(root, &moves, &mut warnings),
                Err((code, message.to_owned()))
            );
            assert_eq!(tree_at(root, ""), settled);
        }
        assert!(move_steps(root, &[], &mut warnings).is_ok());
        let one = move_one(root, "missing", "x", &mut warnings).unwrap_err();
        assert_eq!(
            one.to_string(),
            "operation 0 (rename missing): does not exist"
        );
        assert!(move_one(root, "Taken.md", "Moved/Deep/Taken.md", &mut warnings).is_ok());
    }

    #[test]
    fn a_target_maps_the_paths_of_a_move_and_leaves_the_others() {
        let target = |old_file: Option<&str>, old: &str, new: &str| Target {
            old_folder: old.into(),
            new_folder: new.into(),
            old_file: old_file.map(Into::into),
            new_file: old_file.map(|_| format!("{new}.md")),
            old_name: basename(old).into(),
            new_name: basename(new).into(),
            dir: dirname(old).into(),
            new_dir: dirname(new).into(),
        };
        let t = target(Some("P/Alpha.md"), "P/Alpha", "P/Gamma");
        let rows = [
            ("P/Alpha.md", "P/Gamma.md"),
            ("P/Alpha", "P/Gamma"),
            ("P/Alpha/Sub.md", "P/Gamma/Sub.md"),
            ("P/Alpha/Deep/x.md", "P/Gamma/Deep/x.md"),
            ("P/AlphaX.md", "P/AlphaX.md"),
            (
                "P/Alpha (conflict w 2026-01-02 030405).md",
                "P/Alpha (conflict w 2026-01-02 030405).md",
            ),
            ("P/Beta.md", "P/Beta.md"),
            ("Alpha.md", "Alpha.md"),
            ("p/alpha.md", "p/alpha.md"),
            ("P/alpha/Sub.md", "P/alpha/Sub.md"),
            ("", ""),
            ("P/Alpha/", "P/Gamma/"),
        ];
        for (from, to) in rows {
            assert_eq!(t.moved(from), to, "{from:?}");
        }
        assert_eq!(
            target(Some("P/Alpha.md"), "P/Alpha", "P/Alpha").moved("P/Alpha/x.md"),
            "P/Alpha/x.md"
        );
        let folder_only = target(None, "P/Alpha", "Q/Alpha");
        let moved: Vec<_> = ["P/Alpha.md", "P/Alpha", "P/Alpha/Sub.md"]
            .iter()
            .map(|p| folder_only.moved(p))
            .collect();
        assert_eq!(moved, ["P/Alpha.md", "Q/Alpha", "Q/Alpha/Sub.md"]);
    }

    #[test]
    fn warnings_keep_first_seen_order_without_repeats_and_a_merged_write_counts_as_applied() {
        let mut warnings: Vec<String> = Vec::new();
        for code in ["retarget", "retarget", "title", "retarget"] {
            push_warning(&mut warnings, code);
        }
        assert_eq!(warnings, ["retarget", "title"]);
        merge_warnings(
            &mut warnings,
            &[
                "cleanup".into(),
                "title".into(),
                "cleanup".into(),
                "journal".into(),
            ],
        );
        assert_eq!(warnings, ["retarget", "title", "cleanup", "journal"]);
        let outcome = |outcome| WriteOutcome {
            outcome,
            ..WriteOutcome::rejected("X.md", RejectCode::Invalid, "")
        };
        let truth: Vec<_> = [
            Outcome::Applied,
            Outcome::Merged,
            Outcome::Conflict,
            Outcome::Rejected,
        ]
        .map(|o| applied(&outcome(o)))
        .to_vec();
        assert_eq!(truth, [true, true, false, false]);
    }
}
