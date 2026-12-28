//! Move a page’s file and subpage folder together, preserving its ID and retargeting links
//! under the vault lock.
//!
//! Steps, all under one `LockGuard`:
//!
//! 1. Refuse before anything changes: an unknown page or parent, a trashed, canvas, daily-note,
//!    journal or read-only page, a move into the page itself or its subtree, a database row out of
//!    its database, a page into a database, a bad writer, an `index` outside the new siblings, a
//!    keyed sibling that cannot be renumbered. A move to the page's own parent with an `index` is
//!    `Vault::reorder`; without one it changes nothing.
//! 2. Pick the file name: the name the page has, or with a numeric suffix (` 2`, ` 3`) when the
//!    target folder already holds it (FORMAT line 9). The page keeps its title, so a suffix makes the
//!    page store `title:` as a rename does.
//! 3. Plan the `order:` keys of the new sibling set (KEY-10): only when that set is keyed or the
//!    caller gave an `index`. The page's old key belonged to the old set and is removed when the
//!    new set is not keyed.
//! 4. Read every page whose links the move can change (`capture_links`), as they resolve now.
//! 5. Move the files (`rename::commit_move`: intents, conflict copies, folder, page file, commit
//!    lines, path index, refresh), then write the moved page and each page whose links now resolve
//!    to something else (`relink`), and the sibling keys, as ordinary coordinated writes.
//!    The page file's rename is the commit point; a failure after it is a warning.

use crate::lock::{LockError, LockGuard};
use crate::relation_links::{RowRelations, rows_linking_into};
use crate::rename::{
    Linking, Target, applied, commit_move, merge_warnings, push_warning, write_page,
};
use crate::session::{RenameOutcome, Vault};
use crate::{paths, read};
use basa_core::commands::normalize_title;
use basa_core::envelope::{self, LIMITS};
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::load::IndexResolver;
use basa_core::model::{DocNode, PageId, PageMeta};
use basa_core::ops::{
    BaseStore, Change, Outcome, RejectCode, Revision, Snapshot, WriteOutcome, WriteRequest,
    revision_of,
};
use basa_core::relation::Resolver as RelationResolver;
use basa_core::relink::{self, Before, Target as LinkTarget};
use basa_core::reorder::{KeyWrite, ReorderError, SiblingKey, plan_reorder};
use basa_core::tree::children_of;
use basa_core::vault_paths;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

/// A reviewed move additionally binds the source file and destination folder under the lock.
#[derive(Clone, Copy, Default)]
pub(crate) struct Expected<'a> {
    pub revision: Option<&'a Revision>,
    pub route: Option<(&'a str, &'a str)>,
}

/// The longest file name the filesystems under a vault take, in bytes (as `rename`).
const MAX_NAME_BYTES: usize = 255;

/// The refusal of a move against a revision for a page that has no file.
pub(crate) const FOLDER_HAS_NO_REVISION: &str =
    "a folder with no file has no revision to name, so it is not moved against one";

/// Why `expected` is not the revision of a page: the refusal, and the revision the file has when it could be read.
pub(crate) struct Stale {
    pub code: RejectCode,
    pub message: String,
    pub current: Option<Revision>,
}

fn stale_page(path: &str, expected: &Revision, current: Revision) -> Stale {
    Stale {
        code: RejectCode::Conflict,
        message: format!(
            "{path} is at revision {current}, not at {expected}: it changed since it was read, so nothing was changed"
        ),
        current: Some(current),
    }
}

/// Reads the file of the page at `path` and checks it is at `expected`. Called with the vault lock held.
pub(crate) fn check_expected(
    root: &std::path::Path,
    path: &str,
    expected: &Revision,
) -> Result<(), Stale> {
    let bytes = match read::read_file(root, path) {
        Ok(bytes) => bytes,
        Err(paths::Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Err(Stale {
                code: RejectCode::NotFound,
                message: format!("{path} is gone from the workspace"),
                current: None,
            });
        }
        Err(error) => {
            return Err(Stale {
                code: RejectCode::Io,
                message: error.to_string(),
                current: None,
            });
        }
    };
    let current = revision_of(&bytes);
    if &current == expected {
        Ok(())
    } else {
        Err(stale_page(path, expected, current))
    }
}

/// Moves page `id` (see the module comment). With `expected`, the page's file must still be at that revision when
/// the vault lock is held: otherwise nothing moves and nothing is journaled, and the outcome is `rejected` with
/// `conflict`, a message naming the revision the file has, and that revision in `revisions` under `id`.
pub(crate) fn move_page(
    vault: &mut Vault,
    id: &PageId,
    parent: Option<&PageId>,
    index: Option<usize>,
    writer: &str,
    expected: Expected<'_>,
) -> RenameOutcome {
    // A move to the page's own parent is a reorder, which takes the lock itself.
    if let Some(meta) = vault.index.state.pages.get(id)
        && meta.parent_id.as_ref() == parent
        && meta.trashed_at.is_none()
    {
        let path = meta.path.clone();
        return match index {
            Some(index) => {
                let done =
                    crate::reorder::reorder_expecting(vault, id, index, writer, expected.revision);
                RenameOutcome {
                    outcome: done.outcome,
                    path: vault
                        .index
                        .state
                        .pages
                        .get(id)
                        .map_or(path, |meta| meta.path.clone()),
                    revisions: done.revisions,
                    retargeted: Vec::new(),
                    code: done.code,
                    message: done.message,
                    warnings: done.warnings,
                }
            }
            None => RenameOutcome {
                outcome: Outcome::Applied,
                path,
                revisions: BTreeMap::new(),
                retargeted: Vec::new(),
                code: None,
                message: None,
                warnings: Vec::new(),
            },
        };
    }
    let path = vault
        .index
        .state
        .pages
        .get(id)
        .map_or("", |meta| meta.path.as_str())
        .to_owned();
    let guard = match acquire(vault) {
        Ok(guard) => guard,
        Err((code, message)) => return RenameOutcome::rejected(&path, code, message),
    };
    // Planned against the vault as it is on disk now, not as the last scan saw it.
    vault.refresh(&[], &[]);
    let (outcome, changed) = locked(vault, &guard, id, parent, index, writer, expected);
    drop(guard);
    if changed {
        vault.refresh(&[], &[]);
    }
    outcome
}

/// The vault lock, or the code and message of the refusal that says why it could not be had.
pub(crate) fn acquire(vault: &Vault) -> Result<LockGuard, (RejectCode, String)> {
    LockGuard::acquire(&vault.root).map_err(|error| match &error {
        LockError::Timeout { .. } => (
            RejectCode::LockTimeout,
            "the workspace lock stayed held by another writer for 10 seconds".to_owned(),
        ),
        LockError::AlreadyHeld => (RejectCode::Internal, error.to_string()),
        LockError::Io { .. } => (RejectCode::Io, error.to_string()),
    })
}

fn locked(
    vault: &mut Vault,
    guard: &LockGuard,
    id: &PageId,
    parent: Option<&PageId>,
    index: Option<usize>,
    writer: &str,
    expected: Expected<'_>,
) -> (RenameOutcome, bool) {
    let Some(meta) = vault.index.state.pages.get(id).cloned() else {
        return reject("", RejectCode::NotFound, format!("no page has the id {id}"));
    };
    let at = meta.path.clone();
    let refuse = |code, message: String| reject(&at, code, message);
    if !crate::write::is_writer_name(writer) {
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
    if folder_only && expected.revision.is_some() {
        return refuse(RejectCode::Invalid, FOLDER_HAS_NO_REVISION.into());
    }
    if vault_paths::is_in_trash(&at) || meta.trashed_at.is_some() {
        return refuse(
            RejectCode::Invalid,
            "a page in the trash is not moved".into(),
        );
    }
    if !folder_only && !at.ends_with(".md") {
        return refuse(
            RejectCode::Invalid,
            "only Markdown pages and folder pages are moved".into(),
        );
    }
    if meta.daily_date.is_some() {
        return refuse(
            RejectCode::Invalid,
            "a daily note stays in its journal".into(),
        );
    }
    if meta.kind == basa_core::model::PageKind::Journal {
        return refuse(
            RejectCode::Invalid,
            "the journal stays at the top level".into(),
        );
    }

    // The new parent.
    let new_dir = match parent {
        Some(parent) => {
            let Some(target) = vault.index.state.pages.get(parent) else {
                return refuse(RejectCode::NotFound, format!("no page has the id {parent}"));
            };
            if target.trashed_at.is_some() || vault_paths::is_in_trash(&target.path) {
                return refuse(
                    RejectCode::Invalid,
                    "a page is not moved into the trash".into(),
                );
            }
            if subtree(vault, id).contains(parent) {
                return refuse(
                    RejectCode::Invalid,
                    "a page cannot move into itself or its own subpages".into(),
                );
            }
            if vault
                .index
                .pages
                .get(parent)
                .is_some_and(|page| page.read_only.is_some())
            {
                return refuse(RejectCode::ReadOnly, "the new parent is read-only".into());
            }
            vault.index.layout.get(parent).map_or_else(
                || vault_paths::strip_extension(&target.path).to_owned(),
                |placement| placement.folder.clone(),
            )
        }
        None => String::new(),
    };
    let old_parent_database = meta
        .parent_id
        .as_ref()
        .and_then(|p| vault.index.state.pages.get(p))
        .is_some_and(|p| p.database.is_some());
    if old_parent_database {
        return refuse(
            RejectCode::Invalid,
            "a database row stays in its database; its values are read against that schema".into(),
        );
    }
    if parent
        .and_then(|p| vault.index.state.pages.get(p))
        .is_some_and(|p| p.database.is_some())
    {
        return refuse(
            RejectCode::Invalid,
            "a page does not move into a database; it would become a row read against that schema"
                .into(),
        );
    }

    // The page file as it is now.
    let root = vault.root.clone();
    let old_folder = if folder_only {
        at.clone()
    } else {
        vault_paths::strip_extension(&at).to_owned()
    };
    let dir = vault_paths::dirname(&old_folder).to_owned();
    let old_name = vault_paths::basename(&old_folder).to_owned();
    let own = if folder_only {
        None
    } else {
        match read::read_file(&root, &at) {
            Ok(bytes) => Some(bytes),
            Err(paths::Error::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                return refuse(
                    RejectCode::NotFound,
                    format!("{at} is gone from the workspace"),
                );
            }
            Err(error) => return refuse(RejectCode::Io, error.to_string()),
        }
    };
    if let (Some(expected), Some(bytes)) = (expected.revision, &own) {
        // The page as it is under the lock, not as the caller last read it: a writer of another process can have
        // committed since.
        let current = revision_of(bytes);
        if &current != expected {
            let stale = stale_page(&at, expected, current);
            let mut outcome = RenameOutcome::rejected(&at, stale.code, stale.message);
            outcome
                .revisions
                .extend(stale.current.map(|current| (id.clone(), current)));
            return (outcome, false);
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

    // The name in the new folder.
    let new_name = match free_name(vault, &new_dir, &old_name) {
        Ok(name) => name,
        Err(error) => return refuse(RejectCode::Io, error.to_string()),
    };
    if let Some((from, to)) = expected.route
        && (from != at || to != new_dir || new_name != old_name)
    {
        return refuse(
            RejectCode::Conflict,
            "The reviewed move would now use a different path.".into(),
        );
    }
    if new_name.len() + ".md".len() > MAX_NAME_BYTES {
        return refuse(
            RejectCode::Invalid,
            format!("the file name would be over {MAX_NAME_BYTES} bytes"),
        );
    }
    let new_folder = vault_paths::join_path(&[&new_dir, &new_name]);
    let target = Target {
        old_file: (!folder_only).then(|| at.clone()),
        new_file: (!folder_only).then(|| format!("{new_folder}.md")),
        old_folder,
        new_folder,
        old_name,
        new_name,
        dir,
        new_dir,
    };

    // The keys of the new sibling set.
    let keys = match plan_keys(vault, id, parent, folder_only, index) {
        Ok(keys) => keys,
        Err((code, message)) => return refuse(code, message),
    };

    // The pages the move can change a link of.
    let moving: BTreeSet<PageId> = subtree(vault, id).into_iter().collect();
    let mut watched = moving.clone();
    // pages sharing a file name, title or alias with a moved page: a `[[name]]` link to one of them can resolve to the
    // moved page instead once its depth changes (closer to the root wins); the keys are resolution's own
    watched.extend(vault.index.links.sharing_a_name(&moving));
    let (captured, mut failed) = capture_links(vault, &moving, &watched);

    // The move.
    let mut warnings: Vec<String> = Vec::new();
    // The key of the page's old set means nothing in the new one; a key written below replaces it.
    if let Err((code, message)) = commit_move(vault, guard, &target, writer, true, &mut warnings) {
        return refuse(code, message);
    }
    let new_at = target.moved(&at);
    let mut outcome = RenameOutcome {
        outcome: Outcome::Applied,
        path: new_at.clone(),
        revisions: BTreeMap::new(),
        retargeted: Vec::new(),
        code: None,
        message: None,
        warnings: Vec::new(),
    };
    if let Some(bytes) = &own {
        outcome.revisions.insert(id.clone(), revision_of(bytes));
    }
    // The moved page: its title when the name changed, its key, its links.
    let indexed = vault
        .index
        .state
        .pages
        .get(id)
        .is_some_and(|meta| meta.path == new_at);
    if !indexed {
        // Without the new path in the index a write would give the page a new id.
        push_warning(&mut warnings, "index");
    }
    let mut writes: Vec<(Linking, bool)> = Vec::new();
    // The title the page had before the move: a numeric suffix on the file name makes it stored.
    let title = meta.display_title().to_owned();
    let relation_resolver = RelationResolver::new(&vault.index.state);
    for captured in &captured {
        let Some(meta) = vault.index.state.pages.get(&captured.id) else {
            continue;
        };
        let own_page = &captured.id == id;
        let mut bytes = match relink_bytes(vault, captured, &meta.path, &relation_resolver) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => captured.bytes.clone(),
            Err(message) => {
                failed.push((meta.path.clone(), RejectCode::Internal, message));
                continue;
            }
        };
        if own_page {
            bytes = patch_own(
                &bytes,
                &captured.bytes,
                &title,
                &target,
                keys.moved.as_deref(),
            );
        }
        if bytes != captured.bytes {
            writes.push((
                Linking {
                    id: captured.id.clone(),
                    path: meta.path.clone(),
                    base: captured.revision.clone(),
                    bytes,
                },
                own_page,
            ));
        }
    }
    // The moved page first, then the others in path order.
    writes.sort_by(|(a, a_own), (b, b_own)| b_own.cmp(a_own).then_with(|| a.path.cmp(&b.path)));
    for (write, own_page) in &writes {
        if !indexed && *own_page {
            push_warning(&mut warnings, "title");
            continue;
        }
        let done = write_page(vault, guard, writer, write);
        merge_warnings(&mut warnings, &done.outcome.warnings);
        if applied(&done.outcome) {
            if let Some(revision) = &done.outcome.revision {
                outcome.revisions.insert(write.id.clone(), revision.clone());
            }
        } else {
            push_warning(&mut warnings, if *own_page { "title" } else { "retarget" });
        }
        if !*own_page {
            outcome.retargeted.push(done.outcome);
        }
    }
    for (path, code, message) in failed.drain(..) {
        push_warning(&mut warnings, "retarget");
        outcome
            .retargeted
            .push(WriteOutcome::rejected(&path, code, message));
    }
    if keys.moved.is_some() && own.is_none() {
        // A folder-only page gets its `Folder.md` (ID-4) to hold its key.
        let write = KeyWrite {
            id: id.clone(),
            key: keys.moved.clone().unwrap_or_default(),
            create_folder_page: true,
        };
        apply_key_writes(
            vault,
            guard,
            writer,
            &[write],
            &mut outcome.revisions,
            &mut warnings,
        );
    }
    apply_key_writes(
        vault,
        guard,
        writer,
        &keys.others,
        &mut outcome.revisions,
        &mut warnings,
    );
    outcome.warnings = warnings;
    (outcome, true)
}

fn reject(path: &str, code: RejectCode, message: impl Into<String>) -> (RenameOutcome, bool) {
    (RenameOutcome::rejected(path, code, message), false)
}

/// The page `id` and every page below it, by folder.
pub(crate) fn subtree(vault: &Vault, id: &PageId) -> Vec<PageId> {
    let Some(root) = vault
        .index
        .layout
        .get(id)
        .map(|placement| placement.folder.as_str())
    else {
        return vec![id.clone()];
    };
    let below = format!("{root}/");
    vault
        .index
        .layout
        .iter()
        .filter(|(page, placement)| {
            *page == id || placement.folder == root || placement.folder.starts_with(&below)
        })
        .map(|(page, _)| page.clone())
        .collect()
}

/// The file name for a page called `name` in `dir`: `name`, or `name 2`, `name 3` while the folder
/// holds an entry of that name (case-insensitively), a page of that name or a reserved path.
pub(crate) fn free_name(vault: &Vault, dir: &str, name: &str) -> std::io::Result<String> {
    let mut entries = BTreeSet::new();
    let folder = if dir.is_empty() {
        Some(vault.root.clone())
    } else {
        paths::resolve(&vault.root, dir).ok()
    };
    if let Some(folder) = folder
        && let Ok(listing) = fs::read_dir(folder)
    {
        for entry in listing {
            if let Some(entry) = entry?.file_name().to_str() {
                entries.insert(crate::write::fold_name(entry));
            }
        }
    }
    let reserved: BTreeSet<String> = vault
        .index
        .reserved
        .iter()
        .map(|path| crate::write::fold_name(path))
        .collect();
    let taken = |candidate: &str| {
        let lower = crate::write::fold_name(candidate);
        let path = crate::write::fold_name(&vault_paths::join_path(&[dir, candidate]));
        entries.contains(&lower)
            || entries.contains(&format!("{lower}.md"))
            || entries.contains(&format!("{lower}.canvas"))
            || reserved.contains(&path)
            || reserved.contains(&format!("{path}.md"))
    };
    if !taken(name) {
        return Ok(name.to_owned());
    }
    Ok((2..)
        .map(|n| format!("{name} {n}"))
        .find(|candidate| !taken(candidate))
        .expect("an endless range"))
}

/// What `plan_keys` decided for the new sibling set.
struct Keys {
    /// The key the moved page gets; `None` leaves it without (and removes a stored one).
    moved: Option<String>,
    /// The other siblings whose files change: index-only keys written, or a set renumbered.
    others: Vec<KeyWrite>,
}

/// KEY-10 for the moved page placed at `index` (absent: last) among the pages of `parent`: only when
/// that set is keyed or `index` asks for a position.
fn plan_keys(
    vault: &Vault,
    id: &PageId,
    parent: Option<&PageId>,
    folder_only: bool,
    index: Option<usize>,
) -> Result<Keys, (RejectCode, String)> {
    let pages = &vault.index.state.pages;
    let set = children_of(pages, parent.map(String::as_str), false);
    if index.is_none() && set.iter().all(|page| page.order_key.is_none()) {
        return Ok(Keys {
            moved: None,
            others: Vec::new(),
        });
    }
    let mut siblings = Vec::with_capacity(set.len() + 1);
    for page in &set {
        siblings.push(sibling_key(vault, page)?);
    }
    siblings.push(SiblingKey {
        id: id.clone(),
        key: None,
        stored: false,
        writable: true,
        folder_only,
    });
    let at = index.unwrap_or(siblings.len() - 1);
    let writes = plan_reorder(&siblings, id, at).map_err(|error| {
        let code = match error {
            ReorderError::ReadOnlyMoved { .. } | ReorderError::ReadOnlySibling { .. } => {
                RejectCode::ReadOnly
            }
            ReorderError::UnknownPage { .. } => RejectCode::NotFound,
            ReorderError::IndexOutOfRange { .. } => RejectCode::Invalid,
            ReorderError::Internal { .. } => RejectCode::Internal,
        };
        (code, error.to_string())
    })?;
    let mut keys = Keys {
        moved: None,
        others: Vec::new(),
    };
    for write in writes {
        if &write.id == id {
            keys.moved = Some(write.key);
        } else {
            keys.others.push(write);
        }
    }
    Ok(keys)
}

/// A sibling as `plan_reorder` reads it: its effective key, whether the key is in its file, and
/// whether its file can be written (`Vault::reorder` builds the same).
pub(crate) fn sibling_key(
    vault: &Vault,
    page: &PageMeta,
) -> Result<SiblingKey, (RejectCode, String)> {
    let folder_only = vault.index.folder_only.contains(&page.id);
    let writable = folder_only
        || vault
            .index
            .pages
            .get(&page.id)
            .is_some_and(|p| p.read_only.is_none());
    let stored = if folder_only || !writable {
        false
    } else {
        let bytes = read::read_file(&vault.root, &page.path)
            .map_err(|e| (RejectCode::Io, e.to_string()))?;
        basa_core::page_file::read_page_text(&String::from_utf8_lossy(&bytes))
            .order_key
            .is_some()
    };
    Ok(SiblingKey {
        id: page.id.clone(),
        key: page.order_key.clone(),
        stored,
        writable,
        folder_only,
    })
}

/// Writes `order:` of each `KeyWrite` as an ordinary coordinated write; a failure is a warning,
/// since the files have already moved or been created. A folder-only page gets a `Folder.md`.
pub(crate) fn apply_key_writes(
    vault: &mut Vault,
    guard: &LockGuard,
    writer: &str,
    writes: &[KeyWrite],
    revisions: &mut BTreeMap<PageId, Revision>,
    warnings: &mut Vec<String>,
) {
    for write in writes {
        let Some(meta) = vault.index.state.pages.get(&write.id) else {
            push_warning(warnings, "order");
            continue;
        };
        let mut set = Map::new();
        if write.create_folder_page {
            // `id` before `order` when both are new (ID-4).
            set.insert("id".into(), Value::String(write.id.clone()));
        }
        set.insert("order".into(), Value::String(write.key.clone()));
        let request = if write.create_folder_page {
            WriteRequest {
                path: format!("{}.md", meta.path),
                base: None,
                change: Change::Replace {
                    bytes: basa_core::page_file::render_page_text(set, None, "").into_bytes(),
                },
                writer: writer.to_owned(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: basa_core::ops::OnConflict::default(),
                tag: None,
                conflict_name: None,
            }
        } else {
            let path = meta.path.clone();
            let Ok(bytes) = read::read_file(&vault.root, &path) else {
                push_warning(warnings, "order");
                continue;
            };
            let Ok(base) = vault.base.put(&bytes) else {
                push_warning(warnings, "order");
                continue;
            };
            WriteRequest {
                path,
                base: Some(base),
                change: Change::FrontmatterPatch { set },
                writer: writer.to_owned(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: basa_core::ops::OnConflict::default(),
                tag: None,
                conflict_name: None,
            }
        };
        let fresh = vault.next_page_id();
        let done = crate::write::execute_locked(vault, &request, &fresh, guard);
        merge_warnings(warnings, &done.outcome.warnings);
        if applied(&done.outcome) {
            if let Some(revision) = done.outcome.revision {
                revisions.insert(write.id.clone(), revision);
            }
        } else {
            push_warning(warnings, "order");
        }
    }
}

/// The frontmatter of the moved page after the move: `title:` when the file name now differs from
/// the title (a numeric suffix), `order:` replaced or removed.
fn patch_own(
    bytes: &[u8],
    original: &[u8],
    title: &str,
    target: &Target,
    key: Option<&str>,
) -> Vec<u8> {
    let mut set = Map::new();
    if target.old_name != target.new_name {
        set.insert(
            "title".into(),
            if normalize_title(title) == target.new_name {
                Value::Null
            } else {
                Value::String(title.to_owned())
            },
        );
    }
    if let Some(key) = key {
        set.insert("order".into(), Value::String(key.to_owned()));
    } else {
        let text = String::from_utf8_lossy(original);
        if basa_core::page_file::read_page_text(&text)
            .order_key
            .is_some()
        {
            set.insert("order".into(), Value::Null);
        }
    }
    if set.is_empty() {
        bytes.to_vec()
    } else {
        patch_frontmatter(bytes, &set).bytes
    }
}

/// A page the operation reads before it changes anything, and what its links resolved to.
pub(crate) struct Captured {
    pub(crate) id: PageId,
    pub(crate) bytes: Vec<u8>,
    pub(crate) revision: Revision,
    pub(crate) before: Before,
}

pub(crate) fn links_to_any(node: &DocNode, ids: &BTreeSet<PageId>) -> bool {
    (node.kind == "pageLink"
        && node
            .attr("id")
            .and_then(Value::as_str)
            .is_some_and(|id| ids.contains(id)))
        || node.children().iter().any(|child| links_to_any(child, ids))
}

/// Reads, as they are on disk now, the pages in `moving` and the pages that link to one in
/// `watched` (by a body link or by a relation link in a row's frontmatter), and records what each link
/// resolves to (`relink::capture`). Each page is stored in
/// the base store so a write over it can merge. The pages that cannot be read or are
/// read-only are named in the second result with the reason; their links are not rewritten.
pub(crate) fn capture_links(
    vault: &Vault,
    moving: &BTreeSet<PageId>,
    watched: &BTreeSet<PageId>,
) -> (Vec<Captured>, Vec<(String, RejectCode, String)>) {
    let mut captured = Vec::new();
    let mut failed = Vec::new();
    let relation_resolver = RelationResolver::new(&vault.index.state);
    let related = rows_linking_into(&vault.index.state, &relation_resolver, watched);
    for (page_id, meta) in &vault.index.state.pages {
        if meta.trashed_at.is_some()
            || vault_paths::is_in_trash(&meta.path)
            || vault.index.folder_only.contains(page_id)
        {
            continue;
        }
        let linked = vault
            .index
            .state
            .docs
            .get(page_id)
            .is_some_and(|doc| links_to_any(doc, watched));
        if !moving.contains(page_id) && !linked && !related.contains(page_id) {
            continue;
        }
        let bytes = match read::read_file(&vault.root, &meta.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                failed.push((meta.path.clone(), RejectCode::Io, error.to_string()));
                continue;
            }
        };
        let dir = vault_paths::dirname(&meta.path);
        let resolver = IndexResolver::new(&vault.index, dir);
        let page = envelope::parse_page(&bytes, &resolver, LIMITS);
        if let Some(reason) = page.read_only {
            failed.push((
                meta.path.clone(),
                RejectCode::ReadOnly,
                format!("the page is read-only ({reason:?}); its links are not rewritten"),
            ));
            continue;
        }
        let relations = RowRelations::of(&vault.index.state, &relation_resolver, page_id);
        let before = match relations.as_ref().map_or_else(
            || relink::capture(&page, &bytes, &resolver, None),
            |relations| {
                relations.with(|links| relink::capture(&page, &bytes, &resolver, Some(links)))
            },
        ) {
            Ok(before) => before,
            Err(error) => {
                failed.push((meta.path.clone(), RejectCode::Internal, error.to_string()));
                continue;
            }
        };
        let revision = match vault.base.put(&bytes) {
            Ok(revision) => revision,
            Err(error) => {
                failed.push((
                    meta.path.clone(),
                    RejectCode::Io,
                    format!("base store: {error}"),
                ));
                continue;
            }
        };
        captured.push(Captured {
            id: page_id.clone(),
            bytes,
            revision,
            before,
        });
    }
    (captured, failed)
}

/// `captured.bytes` with the links that no longer resolve as they did rewritten, for the page now
/// at `path` in the vault as it is after the change; `None` when none needs it. `relations` resolves the
/// relation links of a row's frontmatter against that vault; one is shared by all the pages of an operation.
pub(crate) fn relink_bytes(
    vault: &Vault,
    captured: &Captured,
    path: &str,
    relations: &RelationResolver<'_>,
) -> Result<Option<Vec<u8>>, String> {
    let dir = vault_paths::dirname(path);
    let resolver = IndexResolver::new(&vault.index, dir);
    let page = envelope::parse_page(&captured.bytes, &resolver, LIMITS);
    let place = |target: &LinkTarget| match target {
        LinkTarget::Page(id) => vault
            .index
            .state
            .pages
            .get(id)
            .map(|meta| meta.path.clone()),
        LinkTarget::File(path) => Some(path.clone()),
    };
    let row = RowRelations::of(&vault.index.state, relations, &captured.id);
    let edits = match &row {
        Some(row) => row.with(|links| {
            relink::relink(
                &page,
                &captured.bytes,
                dir,
                &captured.before,
                &resolver,
                Some(links),
                &place,
            )
        }),
        None => relink::relink(
            &page,
            &captured.bytes,
            dir,
            &captured.before,
            &resolver,
            None,
            &place,
        ),
    }
    .map_err(|error| error.to_string())?;
    Ok((!edits.is_empty()).then(|| relink::apply_edits(&captured.bytes, edits)))
}

/// Fixtures shared by the tests of `move_page` and `duplicate`.
#[cfg(test)]
pub(crate) mod support {
    use crate::paths::test_support::TempDir;
    use crate::session::{OpenOptions, PageRef, Vault};
    use basa_core::model::PageId;
    use serde_json::Value;
    use std::collections::BTreeMap;

    pub(crate) fn with_id(id: &str, body: &str) -> String {
        format!("---\nid: \"{id}\"\n---\n{body}")
    }

    /// A page with an id and an `order:` key.
    pub(crate) fn keyed(id: &str, key: &str, body: &str) -> String {
        format!("---\nid: \"{id}\"\norder: \"{key}\"\n---\n{body}")
    }

    pub(crate) fn fixture(label: &str, files: &[(&str, &str)]) -> (TempDir, Vault) {
        let dir = TempDir::new(label);
        std::fs::create_dir_all(dir.path().join("vault")).unwrap();
        for (path, text) in files {
            dir.write(&format!("vault/{path}"), text.as_bytes());
        }
        let vault = open(&dir);
        (dir, vault)
    }

    pub(crate) fn open(dir: &TempDir) -> Vault {
        Vault::open(
            &dir.path().join("vault"),
            OpenOptions {
                state_root: Some(dir.path().join("state")),
            },
        )
        .unwrap()
    }

    pub(crate) fn id_at(vault: &Vault, path: &str) -> PageId {
        vault
            .resolve(&PageRef::Path(path.to_owned()))
            .unwrap_or_else(|| panic!("no page at {path}"))
    }

    pub(crate) fn text(vault: &Vault, path: &str) -> String {
        String::from_utf8(std::fs::read(vault.root.join(path)).unwrap()).unwrap()
    }

    pub(crate) fn exists(vault: &Vault, path: &str) -> bool {
        std::fs::symlink_metadata(vault.root.join(path)).is_ok()
    }

    /// Every vault file below `dir` as sorted `path` strings, for comparing whole trees.
    pub(crate) fn tree(vault: &Vault, dir: &str) -> Vec<String> {
        tree_at(&vault.root, dir)
    }

    pub(crate) fn tree_at(root: &std::path::Path, dir: &str) -> Vec<String> {
        fn walk(root: &std::path::Path, at: &str, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(root.join(at)).unwrap() {
                let entry = entry.unwrap();
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = if at.is_empty() {
                    name
                } else {
                    format!("{at}/{name}")
                };
                if entry.file_type().unwrap().is_dir() {
                    out.push(format!("{path}/"));
                    walk(root, &path, out);
                } else {
                    out.push(path);
                }
            }
        }
        let mut out = Vec::new();
        walk(root, dir, &mut out);
        out.sort();
        out
    }

    /// The parsed block tree of every page, as JSON: it holds what each link resolved to (the id
    /// of a page, the path of a file), so equal trees mean every link resolved the same way.
    pub(crate) fn docs(vault: &Vault) -> BTreeMap<PageId, Value> {
        vault
            .index
            .state
            .docs
            .iter()
            .map(|(id, doc)| {
                (
                    id.clone(),
                    without_aliases(serde_json::to_value(doc).unwrap()),
                )
            })
            .collect()
    }

    /// A link that had to become a path keeps its shown label as an alias; the trees are compared
    /// without that attribute.
    fn without_aliases(mut value: Value) -> Value {
        match &mut value {
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("pageLink")
                    && let Some(Value::Object(attrs)) = map.get_mut("attrs")
                {
                    attrs.remove("alias");
                }
                map.values_mut()
                    .for_each(|child| *child = without_aliases(child.take()));
            }
            Value::Array(items) => items
                .iter_mut()
                .for_each(|child| *child = without_aliases(child.take())),
            _ => {}
        }
        value
    }

    /// The page ids and the files a block tree links to, in document order.
    pub(crate) fn link_targets(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("pageLink")
                    && let Some(id) = map
                        .get("attrs")
                        .and_then(|a| a.get("id"))
                        .and_then(Value::as_str)
                {
                    out.push(format!("page:{id}"));
                }
                for key in ["fileId", "src"] {
                    if let Some(file) = map.get(key).and_then(Value::as_str) {
                        out.push(format!("file:{file}"));
                    }
                }
                for child in map.values() {
                    link_targets(child, out);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| link_targets(item, out)),
            _ => {}
        }
    }

    /// `(source id, contexts)` of every backlink to `id`, by source.
    pub(crate) fn backlinks(vault: &Vault, id: &str) -> BTreeMap<PageId, Vec<String>> {
        basa_core::links::backlinks_to(&vault.index.state, id)
            .into_iter()
            .map(|link| (link.source.id.clone(), link.contexts))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::support::*;
    use super::*;
    use crate::journal::Classification;
    use crate::session::PageRef;
    use basa_core::ops::WriterClass;
    use basa_core::report::Report;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    const PROJECTS: &str = "Pp3_x9Lm-0aBcD2e";
    const LINKER: &str = "Ll3_x9Lm-0aBcD2e";
    const NOTES: &str = "Nn3_x9Lm-0aBcD2e";
    const ARCHIVE: &str = "Aa3_x9Lm-0aBcD2e";

    /// The text after the frontmatter: a page the move rewrites gets its `id:` written (ID-5).
    fn body(text: &str) -> &str {
        text.strip_prefix("---\n")
            .and_then(|rest| rest.split_once("---\n"))
            .map_or(text, |(_, body)| body)
    }

    fn duplicate_id_reports(vault: &Vault) -> usize {
        vault
            .reports()
            .iter()
            .filter(|report| matches!(report, Report::DuplicateId { .. }))
            .count()
    }

    /// A vault whose pages link to each other in every form a move has to keep resolving.
    fn linked() -> Vec<(&'static str, String)> {
        vec![
            ("attachments/pic.png", "png".into()),
            ("Archive.md", with_id(ARCHIVE, "The new parent.\n")),
            ("Notes.md", with_id(NOTES, "Plain notes.\n")),
            (
                "Projects.md",
                with_id(
                    PROJECTS,
                    "Out: [[Notes]] and [n](Notes.md) and [dot](./Notes.md) and ![pic](attachments/pic.png)\n\nAlso ![[pic.png]] and [[Projects/Sub|the sub]].\n",
                ),
            ),
            (
                "Projects/Sub.md",
                "Up: [back](../Projects.md) and [n](../Notes.md) and ![pic](../attachments/pic.png) and [[Projects]]\n".into(),
            ),
            ("Projects/Deep/Grand.md", "Sideways: [sub](../Sub.md) and [[Notes]]\n".into()),
            (
                "Linker.md",
                with_id(
                    LINKER,
                    "In: [[Projects]] and [p](Projects.md#top) and [s](Projects/Sub.md) and [[Projects/Deep/Grand]] and [[Sub]]\n",
                ),
            ),
        ]
    }

    fn linked_fixture(label: &str) -> (crate::paths::test_support::TempDir, Vault) {
        let files = linked();
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        fixture(label, &refs)
    }

    #[test]
    fn a_page_keeps_its_id_and_takes_its_folder_and_conflict_copies_along() {
        let copy = "Projects (conflict app 2026-01-02 030405).md";
        let (dir, mut vault) = fixture(
            "move-tree",
            &[
                ("Archive.md", &with_id(ARCHIVE, "parent\n")),
                ("Projects.md", &with_id(PROJECTS, "# Projects\n")),
                ("Projects/Sub.md", "sub\n"),
                ("Projects/Deep/Grand.md", "grand\n"),
                ("Projects/skip.png", "not a page"),
                (copy, "copy\n"),
            ],
        );
        let (id, sub, grand) = (
            id_at(&vault, "Projects.md"),
            id_at(&vault, "Projects/Sub.md"),
            id_at(&vault, "Projects/Deep/Grand.md"),
        );
        let archive = id_at(&vault, "Archive.md");
        let before = text(&vault, "Projects.md");

        let out = vault.move_page(&id, Some(&archive), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, "Archive/Projects.md");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);

        assert_eq!(
            tree(&vault, ""),
            [
                "Archive.md",
                "Archive/",
                "Archive/Projects (conflict app 2026-01-02 030405).md",
                "Archive/Projects.md",
                "Archive/Projects/",
                "Archive/Projects/Deep/",
                "Archive/Projects/Deep/Grand.md",
                "Archive/Projects/Sub.md",
                "Archive/Projects/skip.png",
            ]
        );
        assert_eq!(text(&vault, "Archive/Projects.md"), before);
        assert_eq!(
            text(
                &vault,
                "Archive/Projects (conflict app 2026-01-02 030405).md"
            ),
            "copy\n"
        );
        // The same page at its new place, and the same children: ids do not change.
        let reopened = open(&dir);
        for vault in [&vault, &reopened] {
            assert_eq!(id_at(vault, "Archive/Projects.md"), id);
            assert_eq!(id_at(vault, "Archive/Projects/Sub.md"), sub);
            assert_eq!(id_at(vault, "Archive/Projects/Deep/Grand.md"), grand);
            assert_eq!(
                vault.index().state.pages[&id].parent_id.as_ref(),
                Some(&archive)
            );
            assert_eq!(
                vault.index().state.pages[&sub].parent_id.as_ref(),
                Some(&id)
            );
            // The scan found no page claiming an id another page has.
            assert_eq!(duplicate_id_reports(vault), 0, "{:?}", vault.reports());
        }
        assert!(
            vault
                .resolve(&PageRef::Path("Projects.md".into()))
                .is_none()
        );
        // The page's own revision is the file's.
        assert_eq!(
            out.revisions[&id],
            basa_core::ops::revision_of(before.as_bytes())
        );
    }

    #[test]
    fn every_link_to_and_from_the_moved_pages_resolves_to_the_same_page_after() {
        let (dir, mut vault) = linked_fixture("move-links");
        let id = id_at(&vault, "Projects.md");
        let archive = id_at(&vault, "Archive.md");
        let docs_before = docs(&vault);
        let pages: Vec<PageId> = vault.index().state.pages.keys().cloned().collect();
        let backlinks_before: Vec<_> = pages.iter().map(|page| backlinks(&vault, page)).collect();
        assert!(
            docs_before
                .values()
                .any(|doc| doc.to_string().contains("pic.png")),
            "the attachments resolve before"
        );

        let out = vault.move_page(&id, Some(&archive), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);

        // Same ids, same block trees: every link names the page or file it named before.
        assert_eq!(docs(&vault), docs_before);
        let backlinks_after: Vec<_> = pages.iter().map(|page| backlinks(&vault, page)).collect();
        assert_eq!(backlinks_after, backlinks_before);
        // A fresh scan of the files reads the same.
        let reopened = open(&dir);
        assert_eq!(docs(&reopened), docs_before);

        // What was rewritten, and only that: links by name stay, paths and relative links follow.
        assert_eq!(
            text(&vault, "Linker.md"),
            with_id(
                LINKER,
                "In: [[Projects]] and [p](Archive/Projects.md#top) and [s](Archive/Projects/Sub.md) and [[Projects/Deep/Grand]] and [[Sub]]\n"
            )
        );
        assert_eq!(
            text(&vault, "Archive/Projects.md"),
            with_id(
                PROJECTS,
                "Out: [[Notes]] and [n](Notes.md) and [dot](../Notes.md) and ![pic](attachments/pic.png)\n\nAlso ![[pic.png]] and [[Projects/Sub|the sub]].\n"
            )
        );
        assert_eq!(
            body(&text(&vault, "Archive/Projects/Sub.md")),
            "Up: [back](../Projects.md) and [n](../../Notes.md) and ![pic](../../attachments/pic.png) and [[Projects]]\n"
        );
        // Nothing in it changed, so the file is the one that moved.
        assert_eq!(
            text(&vault, "Archive/Projects/Deep/Grand.md"),
            "Sideways: [sub](../Sub.md) and [[Notes]]\n"
        );
        // Each rewritten page is in the outcome with the revision on disk.
        assert_eq!(
            out.revisions[&id],
            basa_core::ops::revision_of(text(&vault, "Archive/Projects.md").as_bytes())
        );
        assert!(
            out.retargeted
                .iter()
                .all(|write| write.outcome == Outcome::Applied)
        );
    }

    #[test]
    fn a_link_by_an_alias_another_page_shares_still_reaches_its_page_after_a_move() {
        // `[[Shared]]` means B (shallower than A) until A moves to the top level, where A would win.
        let (dir, mut vault) = fixture(
            "move-alias-rival",
            &[
                ("X/Y/A.md", "---\nid: \"a-id\"\naliases: [Shared]\n---\nA\n"),
                ("M/B.md", "---\nid: \"b-id\"\naliases: [Shared]\n---\nB\n"),
                ("Ref.md", &with_id("ref-id", "See [[Shared]]\n")),
            ],
        );
        let targets = |vault: &Vault| {
            let mut out = Vec::new();
            link_targets(
                &serde_json::to_value(&vault.index().state.docs["ref-id"]).unwrap(),
                &mut out,
            );
            out
        };
        assert_eq!(targets(&vault), ["page:b-id"]);

        let out = vault.move_page(&"a-id".to_owned(), None, None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");

        assert_eq!(targets(&vault), ["page:b-id"], "{}", text(&vault, "Ref.md"));
        assert_eq!(
            targets(&open(&dir)),
            ["page:b-id"],
            "a fresh scan reads the same"
        );
    }

    #[test]
    fn a_name_the_target_folder_has_gets_a_numeric_suffix_and_links_still_reach_the_page() {
        let (_dir, mut vault) = fixture(
            "move-clash",
            &[
                ("Archive.md", &with_id(ARCHIVE, "parent\n")),
                ("Archive/Projects.md", "the page already there\n"),
                ("Archive/Projects/Other.md", "its child\n"),
                ("Projects.md", &with_id(PROJECTS, "mine\n")),
                ("Projects/Sub.md", "sub [up](../Projects.md)\n"),
                (
                    "Linker.md",
                    &with_id(LINKER, "[[Projects]] and [p](Projects.md)\n"),
                ),
            ],
        );
        let id = id_at(&vault, "Projects.md");
        let archive = id_at(&vault, "Archive.md");
        let there = id_at(&vault, "Archive/Projects.md");
        let docs_before = docs(&vault);

        let out = vault.move_page(&id, Some(&archive), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, "Archive/Projects 2.md");
        // The page keeps its title; the file name carries the suffix.
        assert_eq!(
            text(&vault, "Archive/Projects 2.md"),
            format!("---\nid: \"{PROJECTS}\"\ntitle: Projects\n---\nmine\n")
        );
        assert_eq!(vault.index().state.pages[&id].title, "Projects");
        assert!(exists(&vault, "Archive/Projects 2/Sub.md"));
        assert_eq!(
            text(&vault, "Archive/Projects.md"),
            "the page already there\n"
        );
        // `[[Projects]]` would now mean the page that was there; it is written as a path.
        assert_eq!(
            text(&vault, "Linker.md"),
            // The name's space is encoded in the Markdown link; the wiki link keeps what it showed.
            with_id(
                LINKER,
                "[[Archive/Projects 2|Projects]] and [p](Archive/Projects%202.md)\n"
            )
        );
        assert_eq!(docs(&vault), docs_before);
        assert_eq!(id_at(&vault, "Archive/Projects.md"), there);
    }

    #[test]
    fn a_move_into_a_keyed_set_places_the_page_by_key_and_one_into_a_plain_set_leaves_no_key() {
        let (_dir, mut vault) = fixture(
            "move-keys",
            &[
                ("Parent.md", &with_id(ARCHIVE, "")),
                ("Parent/X.md", &keyed("Xx3_x9Lm-0aBcD2e", "9", "x\n")),
                ("Parent/Y.md", &keyed("Yy3_x9Lm-0aBcD2e", "i", "y\n")),
                ("Plain.md", &with_id("Qq3_x9Lm-0aBcD2e", "")),
                ("Plain/P.md", "p\n"),
                ("Plain/Q.md", "q\n"),
                ("Moving.md", &keyed(PROJECTS, "r", "moving\n")),
                ("Other.md", &keyed(NOTES, "z", "other\n")),
            ],
        );
        let id = id_at(&vault, "Moving.md");
        let parent = id_at(&vault, "Parent.md");
        let plain = id_at(&vault, "Plain.md");
        let (x, y) = (id_at(&vault, "Parent/X.md"), id_at(&vault, "Parent/Y.md"));
        let order = |vault: &Vault, parent: Option<&PageId>| -> Vec<PageId> {
            children_of(&vault.index.state.pages, parent.map(String::as_str), false)
                .iter()
                .map(|page| page.id.clone())
                .collect()
        };

        // Between X (9) and Y (i): only the moved page is written, with `between(9, i)`.
        let (x_bytes, y_bytes) = (text(&vault, "Parent/X.md"), text(&vault, "Parent/Y.md"));
        let out = vault.move_page(&id, Some(&parent), Some(1), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            text(&vault, "Parent/Moving.md"),
            keyed(PROJECTS, "d", "moving\n")
        );
        assert_eq!(
            (text(&vault, "Parent/X.md"), text(&vault, "Parent/Y.md")),
            (x_bytes, y_bytes)
        );
        assert_eq!(
            order(&vault, Some(&parent)),
            [x.clone(), id.clone(), y.clone()]
        );

        // Back out to the end of the root set. That set is keyed (`Other` has `z`) and its last page
        // has no key, so KEY-10 renumbers it: the page is last, and every page has a key.
        let out = vault.move_page(&id, None, None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        let root_set = order(&vault, None);
        assert_eq!(root_set.last(), Some(&id));
        assert!(
            root_set
                .iter()
                .all(|page| vault.index().state.pages[page].order_key.is_some())
        );

        // Into a set with no key and no index: no key, and the key of the old set is removed.
        let (p_bytes, q_bytes) = (text(&vault, "Plain/P.md"), text(&vault, "Plain/Q.md"));
        let out = vault.move_page(&id, Some(&plain), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            text(&vault, "Plain/Moving.md"),
            with_id(PROJECTS, "moving\n")
        );
        assert_eq!(
            (text(&vault, "Plain/P.md"), text(&vault, "Plain/Q.md")),
            (p_bytes, q_bytes)
        );
        assert!(vault.index().state.pages[&id].order_key.is_none());

        // The same set with an index: the first reorder gives every page a key (KEY-10 item 1).
        let out = vault.move_page(&id, Some(&plain), Some(0), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, "Plain/Moving.md");
        let set = order(&vault, Some(&plain));
        assert_eq!(set[0], id);
        assert!(
            set.iter()
                .all(|page| vault.index().state.pages[page].order_key.is_some())
        );
        assert!(text(&vault, "Plain/P.md").contains("order: \""));
    }

    #[test]
    fn an_index_after_the_last_sibling_is_refused_and_nothing_changes() {
        let (_dir, mut vault) = fixture(
            "move-index",
            &[
                ("Parent.md", &with_id(ARCHIVE, "")),
                ("Parent/X.md", "x\n"),
                ("Moving.md", &with_id(PROJECTS, "m\n")),
            ],
        );
        let (id, parent) = (id_at(&vault, "Moving.md"), id_at(&vault, "Parent.md"));
        let before = tree(&vault, "");
        let out = vault.move_page(&id, Some(&parent), Some(5), "app");
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::Invalid)),
            "{out:?}"
        );
        assert_eq!(tree(&vault, ""), before);
    }

    #[test]
    fn a_move_to_the_same_parent_reorders_with_an_index_and_does_nothing_without() {
        let (_dir, mut vault) = fixture(
            "move-same",
            &[
                ("A.md", &keyed("Aa3_x9Lm-0aBcD2e", "9", "")),
                ("B.md", &keyed("Bb3_x9Lm-0aBcD2e", "i", "")),
                ("C.md", &keyed("Cc3_x9Lm-0aBcD2e", "r", "")),
            ],
        );
        let c = id_at(&vault, "C.md");
        let before = tree(&vault, "");
        let out = vault.move_page(&c, None, None, "app");
        assert_eq!(out.outcome, Outcome::Applied);
        assert_eq!(tree(&vault, ""), before);
        let out = vault.move_page(&c, None, Some(0), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        let order: Vec<_> = children_of(&vault.index.state.pages, None, false)
            .iter()
            .map(|p| p.path.clone())
            .collect();
        assert_eq!(order, ["C.md", "A.md", "B.md"]);
        assert_eq!(tree(&vault, ""), before);
    }

    #[test]
    fn a_folder_page_moves_with_its_children_and_gets_a_file_for_its_key() {
        let (dir, mut vault) = fixture(
            "move-folder",
            &[
                ("Parent.md", &with_id(ARCHIVE, "")),
                ("Parent/X.md", &keyed("Xx3_x9Lm-0aBcD2e", "i", "x\n")),
                ("Folder/Child.md", "child\n"),
                ("Folder/Deep/Grand.md", "grand\n"),
            ],
        );
        let (folder, parent) = (id_at(&vault, "Folder"), id_at(&vault, "Parent.md"));
        let (child, grand) = (
            id_at(&vault, "Folder/Child.md"),
            id_at(&vault, "Folder/Deep/Grand.md"),
        );
        let out = vault.move_page(&folder, Some(&parent), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        // The set is keyed, so the page without a file gets `Folder.md` to hold id and key (ID-4).
        assert_eq!(
            text(&vault, "Parent/Folder.md"),
            format!("---\nid: \"{folder}\"\norder: \"j\"\n---\n")
        );
        assert!(!exists(&vault, "Folder"));
        let reopened = open(&dir);
        assert_eq!(id_at(&reopened, "Parent/Folder.md"), folder);
        assert_eq!(id_at(&reopened, "Parent/Folder/Child.md"), child);
        assert_eq!(id_at(&reopened, "Parent/Folder/Deep/Grand.md"), grand);
        assert_eq!(duplicate_id_reports(&reopened), 0);
    }

    #[test]
    fn the_moved_files_read_as_coordinated_to_another_process() {
        let (dir, mut vault) = linked_fixture("move-journal");
        let mut watcher = open(&dir);
        let (id, archive) = (id_at(&vault, "Projects.md"), id_at(&vault, "Archive.md"));
        let grand_rev = basa_core::ops::revision_of(
            &std::fs::read(vault.root.join("Projects/Deep/Grand.md")).unwrap(),
        );
        let out = vault.move_page(&id, Some(&archive), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        // A direct write for contrast.
        std::fs::write(vault.root.join("Notes.md"), "changed by hand\n").unwrap();

        let (changed, _) = watcher.refresh(&[], &[]);
        assert!(changed.contains(&id));
        for path in [
            "Archive/Projects.md",
            "Archive/Projects/Sub.md",
            "Linker.md",
        ] {
            let rev = basa_core::ops::revision_of(&std::fs::read(vault.root.join(path)).unwrap());
            assert_eq!(
                watcher.class_of(path, &rev),
                Some(WriterClass::Coordinated),
                "{path}"
            );
        }
        // The page that moved without a change reads as coordinated at its new path, and its old path as gone.
        // (Grand's links did not change, so its bytes are as they were.)
        assert_eq!(
            watcher.class_of("Archive/Projects/Deep/Grand.md", &grand_rev),
            Some(WriterClass::Coordinated)
        );
        assert!(matches!(
            watcher
                .journal
                .classify("Projects/Deep/Grand.md", None)
                .unwrap(),
            Classification::Coordinated(_)
        ));
        let notes = basa_core::ops::revision_of(b"changed by hand\n");
        assert_eq!(
            watcher.class_of("Notes.md", &notes),
            Some(WriterClass::Direct)
        );
    }

    #[test]
    fn a_move_that_the_vault_cannot_allow_is_refused_and_changes_nothing() {
        let db = "---\nid: \"Dd3_x9Lm-0aBcD2e\"\nkind: database\ndatabase:\n  properties:\n    - {id: p1, name: Status, type: text}\n  views: []\n---\n";
        let (_dir, mut vault) = fixture(
            "move-refused",
            &[
                ("Db.md", db),
                ("Db/Row.md", "---\nStatus: Todo\n---\nrow\n"),
                ("Other.md", &with_id(NOTES, "other\n")),
                ("Page.md", &with_id(PROJECTS, "page\n")),
                ("Page/Child.md", "child\n"),
                ("Page/Child/Grand.md", "grand\n"),
                ("Trash.md", &with_id(LINKER, "trash\n")),
            ],
        );
        let id = |path: &str| id_at(&vault, path);
        let (page, child, grand, row, db_id, other) = (
            id("Page.md"),
            id("Page/Child.md"),
            id("Page/Child/Grand.md"),
            id("Db/Row.md"),
            id("Db.md"),
            id("Other.md"),
        );
        let before = tree(&vault, "");
        let refusals: Vec<(PageId, Option<PageId>, &str)> = vec![
            (page.clone(), Some(page.clone()), "into itself"),
            (page.clone(), Some(child.clone()), "into its child"),
            (page.clone(), Some(grand.clone()), "into its grandchild"),
            (row.clone(), None, "a row out of its database"),
            (row.clone(), Some(other.clone()), "a row to another page"),
            (other.clone(), Some(db_id.clone()), "a page into a database"),
            (
                page.clone(),
                Some("Zz3_x9Lm-0aBcD2e".into()),
                "into a page that is not there",
            ),
            ("Zz3_x9Lm-0aBcD2e".into(), None, "a page that is not there"),
        ];
        for (moved, parent, why) in refusals {
            let out = vault.move_page(&moved, parent.as_ref(), None, "app");
            assert_eq!(out.outcome, Outcome::Rejected, "{why}: {out:?}");
            assert!(
                matches!(out.code, Some(RejectCode::Invalid | RejectCode::NotFound)),
                "{why}: {out:?}"
            );
            assert_eq!(tree(&vault, ""), before, "{why}");
        }
        let out = vault.move_page(&page, Some(&other), None, "bad writer!");
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::Invalid))
        );
        // A database moves, with its rows.
        let out = vault.move_page(&db_id, Some(&other), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(exists(&vault, "Other/Db/Row.md"));
        assert_eq!(
            vault.index().state.pages[&row].parent_id.as_ref(),
            Some(&db_id)
        );
        // The moved page is in the trash: that is a move by `trash`, not this.
        vault.write(basa_core::ops::WriteRequest {
            path: "Trash.md".into(),
            base: Some(basa_core::ops::revision_of(
                &std::fs::read(vault.root.join("Trash.md")).unwrap(),
            )),
            change: basa_core::ops::Change::Trash,
            writer: "app".into(),
            resolves: vec![],
            snapshot: basa_core::ops::Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        });
        let trashed = vault
            .index()
            .state
            .pages
            .values()
            .find(|p| p.trashed_at.is_some() || vault_paths::is_in_trash(&p.path))
            .map(|p| p.id.clone())
            .expect("the page is in the trash");
        let out = vault.move_page(&trashed, None, None, "app");
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::Invalid)),
            "{out:?}"
        );
    }

    #[test]
    fn a_read_only_page_a_daily_note_and_the_journal_stay_where_they_are() {
        let (_dir, mut vault) = fixture(
            "move-fixed",
            &[
                ("Target.md", &with_id(ARCHIVE, "")),
                ("Broken.md", "---\nkey: [unclosed\n---\nbody\n"),
            ],
        );
        let target = id_at(&vault, "Target.md");
        let broken = id_at(&vault, "Broken.md");
        let note = vault.today("2026-11-14", "app").unwrap();
        let journal = vault.index().state.pages[&note.id]
            .parent_id
            .clone()
            .expect("a journal");
        let before = tree(&vault, "");
        for (moved, why) in [
            (broken, "read-only"),
            (note.id.clone(), "daily note"),
            (journal, "journal"),
        ] {
            let out = vault.move_page(&moved, Some(&target), None, "app");
            assert_eq!(
                (out.outcome, out.code),
                (
                    Outcome::Rejected,
                    Some(match why {
                        "read-only" => RejectCode::ReadOnly,
                        _ => RejectCode::Invalid,
                    })
                ),
                "{why}: {out:?}"
            );
            assert_eq!(tree(&vault, ""), before, "{why}");
        }
    }

    #[test]
    fn a_page_moves_under_a_folder_page_and_back_to_the_top_level() {
        let (dir, mut vault) = fixture(
            "move-under-folder",
            &[
                ("Folder/Child.md", "child\n"),
                ("Page.md", &with_id(PROJECTS, "page\n")),
                ("Page/Sub.md", "sub\n"),
            ],
        );
        let (folder, page) = (id_at(&vault, "Folder"), id_at(&vault, "Page.md"));
        let out = vault.move_page(&page, Some(&folder), None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            tree(&vault, ""),
            [
                "Folder/",
                "Folder/Child.md",
                "Folder/Page.md",
                "Folder/Page/",
                "Folder/Page/Sub.md"
            ]
        );
        assert_eq!(
            vault.index().state.pages[&page].parent_id.as_ref(),
            Some(&folder)
        );
        let out = vault.move_page(&page, None, None, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            tree(&vault, ""),
            [
                "Folder/",
                "Folder/Child.md",
                "Page.md",
                "Page/",
                "Page/Sub.md"
            ]
        );
        assert_eq!(id_at(&open(&dir), "Page.md"), page);
    }

    #[test]
    fn a_move_waits_for_the_lock_and_then_runs() {
        let (_dir, mut vault) = linked_fixture("move-waits");
        let (id, archive) = (id_at(&vault, "Projects.md"), id_at(&vault, "Archive.md"));
        let root = vault.root.clone();
        let before = tree(&vault, "");
        let guard = LockGuard::acquire(&root).unwrap();
        let worker = std::thread::spawn(move || {
            let out = vault.move_page(&id, Some(&archive), None, "app");
            (vault, out)
        });
        std::thread::sleep(Duration::from_millis(600));
        assert!(
            !worker.is_finished(),
            "the move ran while another writer held the lock"
        );
        assert_eq!(tree_at(&root, ""), before);
        drop(guard);
        let (vault, out) = worker.join().unwrap();
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(exists(&vault, "Archive/Projects.md"));
    }

    #[test]
    fn a_writer_that_gets_the_lock_during_moves_only_ever_sees_a_finished_state() {
        let (_dir, mut vault) = fixture(
            "move-polled",
            &[
                ("Archive.md", &with_id(ARCHIVE, "parent\n")),
                ("Projects.md", &with_id(PROJECTS, "[n](Notes.md)\n")),
                ("Projects/Sub.md", "[up](../Projects.md)\n"),
                ("Notes.md", &with_id(NOTES, "notes\n")),
                (
                    "Linker.md",
                    &with_id(LINKER, "[p](Projects.md) [s](Projects/Sub.md)\n"),
                ),
            ],
        );
        let (id, archive) = (id_at(&vault, "Projects.md"), id_at(&vault, "Archive.md"));
        let root = vault.root.clone();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let poller = {
            let (root, stop) = (root.clone(), stop.clone());
            std::thread::spawn(move || {
                let read = |path: &str| std::fs::read_to_string(root.join(path)).ok();
                let (mut seen_home, mut seen_moved) = (0, 0);
                while !stop.load(Ordering::Relaxed) {
                    let Ok(_guard) = LockGuard::acquire_within(&root, Duration::from_millis(2))
                    else {
                        continue;
                    };
                    // Whole before: the page at the top with its links as written; or whole after.
                    let home = read("Projects.md");
                    let moved = read("Archive/Projects.md");
                    let linker = read("Linker.md").unwrap();
                    match (home, moved) {
                        (Some(home), None) => {
                            seen_home += 1;
                            assert_eq!(home, with_id(PROJECTS, "[n](Notes.md)\n"));
                            assert_eq!(
                                linker,
                                with_id(LINKER, "[p](Projects.md) [s](Projects/Sub.md)\n")
                            );
                            assert_eq!(read("Projects/Sub.md").unwrap(), "[up](../Projects.md)\n");
                        }
                        (None, Some(moved)) => {
                            seen_moved += 1;
                            assert_eq!(moved, with_id(PROJECTS, "[n](Notes.md)\n"));
                            assert_eq!(
                                linker,
                                with_id(
                                    LINKER,
                                    "[p](Archive/Projects.md) [s](Archive/Projects/Sub.md)\n"
                                )
                            );
                            assert_eq!(
                                read("Archive/Projects/Sub.md").unwrap(),
                                "[up](../Projects.md)\n"
                            );
                        }
                        other => {
                            panic!("a writer holding the lock saw a half-done move: {other:?}")
                        }
                    }
                }
                (seen_home, seen_moved)
            })
        };
        for _ in 0..15 {
            let out = vault.move_page(&id, Some(&archive), None, "app");
            assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
            let out = vault.move_page(&id, None, None, "app");
            assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        }
        stop.store(true, Ordering::Relaxed);
        let (home, moved) = poller.join().unwrap();
        assert!(home + moved > 0, "the poller never got the lock");
    }

    /// Every line of the journal of `vault`, in file order.
    fn journal_lines(vault: &Vault) -> Vec<String> {
        let dir = vault.state_dir.join("journal");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        files
            .iter()
            .flat_map(|file| {
                std::fs::read_to_string(file)
                    .unwrap()
                    .lines()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn revision_on_disk(vault: &Vault, path: &str) -> Revision {
        revision_of(&std::fs::read(vault.root.join(path)).unwrap())
    }

    fn replace(vault: &mut Vault, path: &str, bytes: String) {
        let base = Some(revision_on_disk(vault, path));
        let out = vault.write(WriteRequest {
            path: path.into(),
            base,
            change: Change::Replace {
                bytes: bytes.into_bytes(),
            },
            writer: "other".into(),
            resolves: vec![],
            snapshot: Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        });
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
    }

    #[test]
    fn a_move_expecting_a_stale_revision_is_refused_under_the_lock_and_changes_nothing() {
        let (_dir, mut vault) = linked_fixture("move-expecting");
        let (id, archive) = (id_at(&vault, "Projects.md"), id_at(&vault, "Archive.md"));
        let old = revision_on_disk(&vault, "Projects.md");
        replace(&mut vault, "Projects.md", with_id(PROJECTS, "Rewritten.\n"));
        let current = revision_on_disk(&vault, "Projects.md");
        assert_ne!(old, current);
        let (files, page, journal) = (
            tree(&vault, ""),
            text(&vault, "Projects.md"),
            journal_lines(&vault),
        );

        let out = vault.move_page_expecting(&id, Some(&archive), None, "app", &old);
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::Conflict)),
            "{out:?}"
        );
        assert!(
            out.message.as_deref().unwrap().contains(&current),
            "{out:?}"
        );
        assert_eq!(out.revisions.get(&id), Some(&current));
        assert_eq!(out.path, "Projects.md");
        assert_eq!(tree(&vault, ""), files);
        assert_eq!(text(&vault, "Projects.md"), page);
        assert_eq!(
            journal_lines(&vault),
            journal,
            "a refused move journals nothing"
        );
        assert_eq!(vault.index().state.pages[&id].path, "Projects.md");

        let out = vault.move_page_expecting(&id, Some(&archive), None, "app", &current);
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(exists(&vault, "Archive/Projects.md") && !exists(&vault, "Projects.md"));
        assert!(
            journal_lines(&vault)
                .iter()
                .any(|line| line.contains("\"commit\"") && line.contains("Archive/Projects.md")),
            "the applied move is journaled"
        );
    }

    #[test]
    fn a_reorder_expecting_a_stale_revision_writes_no_order_key() {
        let (_dir, mut vault) = fixture(
            "reorder-expecting",
            &[
                ("A.md", &with_id(NOTES, "a\n")),
                ("B.md", &with_id(PROJECTS, "b\n")),
            ],
        );
        let id = id_at(&vault, "B.md");
        let old = revision_on_disk(&vault, "B.md");
        replace(&mut vault, "B.md", with_id(PROJECTS, "b, rewritten\n"));
        let current = revision_on_disk(&vault, "B.md");
        let (files, a, b, journal) = (
            tree(&vault, ""),
            text(&vault, "A.md"),
            text(&vault, "B.md"),
            journal_lines(&vault),
        );

        let out = vault.move_page_expecting(&id, None, Some(0), "app", &old);
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::Conflict)),
            "{out:?}"
        );
        assert_eq!(out.revisions.get(&id), Some(&current));
        assert_eq!(
            (tree(&vault, ""), text(&vault, "A.md"), text(&vault, "B.md")),
            (files, a, b)
        );
        assert_eq!(journal_lines(&vault), journal);

        let out = vault.move_page_expecting(&id, None, Some(0), "app", &current);
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(
            text(&vault, "B.md").contains("order:"),
            "the position is written"
        );
    }

    #[test]
    fn a_folder_only_page_is_not_moved_against_a_revision() {
        let (_dir, mut vault) = fixture(
            "move-expecting-folder",
            &[
                ("Archive.md", &with_id(ARCHIVE, "parent\n")),
                ("Folder/Child.md", "child\n"),
            ],
        );
        let (folder, archive) = (id_at(&vault, "Folder"), id_at(&vault, "Archive.md"));
        assert!(vault.index().folder_only.contains(&folder));
        let files = tree(&vault, "");
        let out = vault.move_page_expecting(
            &folder,
            Some(&archive),
            None,
            "app",
            &revision_of(b"anything"),
        );
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::Invalid)),
            "{out:?}"
        );
        assert_eq!(tree(&vault, ""), files);
    }
}
