//! Duplicate a page and its subtree with new IDs under the vault lock. A copied database
//! keeps its database shape.
//!
//! Steps, all under one `LockGuard`:
//!
//! 1. Refuse before anything changes: an unknown page, a trashed, canvas, daily-note, journal or
//!    read-only page, an id that is not valid (`page_file::is_valid_id`) or taken, a bad writer, a
//!    keyed sibling that cannot be renumbered.
//! 2. Name the copy of the page `<title> (copy)`, with a numeric suffix when the folder already
//!    holds that name; the copies of its subpages keep their names inside the copied folder.
//! 3. Read every page of the subtree and the pages whose links the copy can change
//!    (`move_page::capture_links`): the copies must keep naming what the originals named.
//! 4. Create the copies, parents first (a copy made as `Into` or `Onto` writes the page itself after its subpages), each as an
//!    ordinary creation write (`created`), with
//!    a new `id:` (the caller's for the page, the vault's generator for each subpage), the
//!    `favorite:` key removed and, for the page, its title and its `order:` key: right after the
//!    original when the sibling set is keyed (KEY-10), none otherwise. A failed creation removes
//!    the copies already made.
//! 5. Rewrite, as ordinary coordinated writes, the links that no longer name what they named
//!    (`move_page::relink_bytes`): in the copies, which sit in other folders and share names
//!    with the originals, and in any page whose link resolves to a copy now. A copy made as
//!    `CopyTarget::Into` (a page made from a template or saved as one) names differently: a link
//!    of the copy to a page of the copied subtree names that page's copy, by path whenever the
//!    original's name would be ambiguous (`Before::remapped`); links to anything else keep their targets.
//!
//! Attachments and other files that are not pages are not copied; the copies refer to them.
//! Conflict copies of a page are not copied. Block ids (`^id`) are kept: they are scoped to a page.

use crate::journal::{Change as JournalChange, Kind};
use crate::lock::LockGuard;
use crate::move_page::{
    Captured, acquire, apply_key_writes, capture_links, free_name, relink_bytes, sibling_key,
    subtree,
};
use crate::ops::{self, VaultOp};
use crate::read;
use crate::rename::{Linking, applied, merge_warnings, push_warning, write_page};
use crate::session::{PageRef, RenameOutcome, Vault};
use basa_core::commands::normalize_title;
use basa_core::database::row_ids;
use basa_core::envelope::MAX_PAGE_BYTES;
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::model::{PageId, PageKind, PropType};
use basa_core::ops::{Change, Outcome, RejectCode, Revision, Snapshot, WriteOutcome, WriteRequest};
use basa_core::page_file::{is_valid_id, write_property};
use basa_core::reorder::{KeyWrite, ReorderError, SiblingKey, plan_reorder};
use basa_core::retarget;
use basa_core::templates::{TEMPLATES_TITLE, TemplateValues, fill_bytes, find_templates_page};
use basa_core::tree::children_of;
use basa_core::vault_paths;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

/// The longest file name the filesystems under a vault take, in bytes (as `rename`).
const MAX_NAME_BYTES: usize = 255;

/// Copy page `id` and its subpages as `new_id` to the place `target` says (`Vault::copy_page`).
pub(crate) fn copy_page(
    vault: &mut Vault,
    id: &PageId,
    new_id: &PageId,
    target: &CopyTarget,
    writer: &str,
) -> RenameOutcome {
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
    let (outcome, changed) = locked(vault, &guard, id, new_id, target, writer);
    drop(guard);
    if changed {
        vault.refresh(&[], &[]);
    }
    outcome
}

pub(crate) fn duplicate_page(
    vault: &mut Vault,
    id: &PageId,
    new_id: &PageId,
    writer: &str,
) -> RenameOutcome {
    copy_page(vault, id, new_id, &CopyTarget::Beside, writer)
}

/// Where `Vault::copy_page` puts the copy of a page.
#[derive(Debug, Clone, PartialEq)]
pub enum CopyTarget {
    /// Right after the original, named `<title> (copy)`; the links of the copies name what the originals
    /// named (`page.duplicate`).
    Beside,
    /// Last under `parent`, named `title` (a page made from a template, a page saved as a template); a
    /// link of the copies to a page of the copied subtree names that page's copy, not the original.
    Into {
        parent: CopyParent,
        title: String,
        /// The placeholders of every copied page are filled with these values.
        fill: Option<TemplateValues>,
        /// Frontmatter keys the copy of the page itself gets after the fill; `Value::Null` removes one.
        keys: Map<String, Value>,
    },
    /// Onto the existing empty page `new_id` (`page.applyTemplate`): the page keeps its id, its file and its
    /// place, and takes the body and frontmatter of the original; the original's subpages are copied below it. The
    /// copies are written before the page itself, so a copy that fails leaves the page as it was. `title` is the
    /// page's title, `fill` and `keys` as for `Into`.
    Onto {
        title: String,
        fill: Option<TemplateValues>,
        keys: Map<String, Value>,
    },
}

/// The page a copy goes under.
#[derive(Debug, Clone, PartialEq)]
pub enum CopyParent {
    /// The top level.
    Top,
    Page(PageId),
    /// The vault's Templates page, made when the vault has none.
    Templates,
}

/// What `resolve_parent` found.
pub(crate) struct Resolved {
    /// The page the copy goes under; `None` is the top level.
    pub(crate) id: Option<PageId>,
    /// The folder of its subpages ("" at the top level).
    pub(crate) folder: String,
    /// The Templates page this call made, with its revision.
    pub(crate) made: Option<(PageId, Revision)>,
}

/// The page a copy goes under and the folder of its subpages; the Templates page is made when missing.
pub(crate) fn resolve_parent(
    vault: &mut Vault,
    guard: &LockGuard,
    writer: &str,
    copying: &PageId,
    parent: &CopyParent,
) -> Result<Resolved, (RejectCode, String)> {
    let (parent_id, made) = match parent {
        CopyParent::Top => {
            return Ok(Resolved {
                id: None,
                folder: String::new(),
                made: None,
            });
        }
        CopyParent::Page(parent) => (parent.clone(), None),
        CopyParent::Templates => {
            let (id, made) = ensure_templates_page(vault, guard, writer)?;
            (id.clone(), made.map(|revision| (id, revision)))
        }
    };
    let Some(page) = vault.index.state.pages.get(&parent_id) else {
        return Err((
            RejectCode::NotFound,
            format!("no page has the id {parent_id}"),
        ));
    };
    if page.trashed_at.is_some() || vault_paths::is_in_trash(&page.path) {
        return Err((
            RejectCode::Invalid,
            "a page in the trash takes no subpages".into(),
        ));
    }
    if page.kind == PageKind::Canvas {
        return Err((RejectCode::Invalid, "a canvas has no subpages".into()));
    }
    if subtree(vault, copying).contains(&parent_id) {
        return Err((
            RejectCode::Invalid,
            "a page is not copied below itself".into(),
        ));
    }
    let Some(folder) = vault
        .index
        .layout
        .get(&parent_id)
        .map(|placement| placement.folder.clone())
    else {
        return Err((
            RejectCode::Internal,
            format!("page {parent_id} has no folder"),
        ));
    };
    Ok(Resolved {
        id: Some(parent_id),
        folder,
        made,
    })
}

/// The vault's Templates page, made as `Templates.md` (a numeric suffix when the name is taken) when the vault has
/// none; its revision when this call made it. The index is refreshed after the write.
pub(crate) fn ensure_templates_page(
    vault: &mut Vault,
    guard: &LockGuard,
    writer: &str,
) -> Result<(PageId, Option<Revision>), (RejectCode, String)> {
    if let Some(page) = find_templates_page(&vault.index.state) {
        return Ok((page.id.clone(), None));
    }
    let name = free_name(vault, "", TEMPLATES_TITLE)
        .map_err(|error| (RejectCode::Io, error.to_string()))?;
    let id = vault.next_page_id();
    let mut set = Map::new();
    set.insert("id".into(), Value::String(id.clone()));
    set.insert("kind".into(), Value::String("templates".into()));
    if name != TEMPLATES_TITLE {
        set.insert("title".into(), Value::String(TEMPLATES_TITLE.into()));
    }
    let request = WriteRequest {
        path: format!("{name}.md"),
        base: None,
        change: Change::Replace {
            bytes: patch_frontmatter(b"", &set).bytes,
        },
        writer: writer.to_owned(),
        resolves: Vec::new(),
        snapshot: Snapshot::IfDue,
        on_conflict: basa_core::ops::OnConflict::default(),
        tag: None,
        conflict_name: None,
    };
    let fresh = vault.next_page_id();
    let done = crate::write::execute_locked(vault, &request, &fresh, guard);
    let (true, Some(revision)) = (applied(&done.outcome), done.outcome.revision) else {
        return Err((
            done.outcome.code.unwrap_or(RejectCode::Io),
            done.outcome
                .message
                .unwrap_or_else(|| "the Templates page was not created".into()),
        ));
    };
    vault.refresh(&[], &[]);
    match find_templates_page(&vault.index.state) {
        Some(page) => Ok((page.id.clone(), Some(revision))),
        None => Err((
            RejectCode::Internal,
            "the Templates page was written but is not in the index".into(),
        )),
    }
}

/// An empty template page `new_id` of the database `template_for`, last under the Templates page (`Vault::create_template`).
pub(crate) fn create_template(
    vault: &mut Vault,
    new_id: &PageId,
    title: &str,
    template_for: &PageId,
    writer: &str,
) -> RenameOutcome {
    let guard = match acquire(vault) {
        Ok(guard) => guard,
        Err((code, message)) => return RenameOutcome::rejected("", code, message),
    };
    vault.refresh(&[], &[]);
    let (outcome, changed) = make_template(vault, &guard, new_id, title, template_for, writer);
    drop(guard);
    if changed {
        vault.refresh(&[], &[]);
    }
    outcome
}

fn make_template(
    vault: &mut Vault,
    guard: &LockGuard,
    new_id: &PageId,
    title: &str,
    template_for: &PageId,
    writer: &str,
) -> (RenameOutcome, bool) {
    if !crate::write::is_writer_name(writer) {
        return reject(
            "",
            RejectCode::Invalid,
            format!("writer {writer:?} is not [A-Za-z0-9_-]{{1,32}}"),
        );
    }
    if !is_valid_id(new_id) {
        return reject(
            "",
            RejectCode::Invalid,
            format!("{new_id:?} is not a valid page id"),
        );
    }
    if vault.index.state.pages.contains_key(new_id) {
        return reject(
            "",
            RejectCode::Exists,
            format!("a page has the id {new_id} already"),
        );
    }
    if !vault
        .index
        .state
        .pages
        .get(template_for)
        .is_some_and(|page| page.kind == PageKind::Database)
    {
        return reject(
            "",
            RejectCode::Invalid,
            format!("{template_for} is not a database"),
        );
    }
    let (parent, made) = match ensure_templates_page(vault, guard, writer) {
        Ok(found) => found,
        Err((code, message)) => return reject("", code, message),
    };
    let changed = made.is_some();
    let Some(folder) = vault
        .index
        .layout
        .get(&parent)
        .map(|placement| placement.folder.clone())
    else {
        return reject(
            "",
            RejectCode::Internal,
            format!("page {parent} has no folder"),
        );
    };
    let display = normalize_title(title);
    let name = match free_name(vault, &folder, &vault_paths::safe_file_name(&display, 120)) {
        Ok(name) => name,
        Err(error) => {
            return (
                RenameOutcome::rejected("", RejectCode::Io, error.to_string()),
                changed,
            );
        }
    };
    let path = format!("{}.md", vault_paths::join_path(&[&folder, &name]));
    if name.len() + ".md".len() > MAX_NAME_BYTES {
        return (
            RenameOutcome::rejected(
                &path,
                RejectCode::Invalid,
                "the file name would be too long",
            ),
            changed,
        );
    }
    let mut set = Map::new();
    set.insert("id".into(), Value::String(new_id.clone()));
    set.insert("templateFor".into(), Value::String(template_for.clone()));
    if display != name {
        set.insert("title".into(), Value::String(display));
    }
    let request = WriteRequest {
        path: path.clone(),
        base: None,
        change: Change::Replace {
            bytes: patch_frontmatter(b"", &set).bytes,
        },
        writer: writer.to_owned(),
        resolves: Vec::new(),
        snapshot: Snapshot::IfDue,
        on_conflict: basa_core::ops::OnConflict::default(),
        tag: None,
        conflict_name: None,
    };
    let fresh = vault.next_page_id();
    let done = crate::write::execute_locked(vault, &request, &fresh, guard);
    let mut outcome = RenameOutcome {
        outcome: Outcome::Applied,
        path,
        revisions: made
            .into_iter()
            .map(|revision| (parent.clone(), revision))
            .collect(),
        retargeted: Vec::new(),
        code: None,
        message: None,
        warnings: Vec::new(),
    };
    merge_warnings(&mut outcome.warnings, &done.outcome.warnings);
    match (applied(&done.outcome), done.outcome.revision) {
        (true, Some(revision)) => {
            outcome.revisions.insert(new_id.clone(), revision);
            (outcome, true)
        }
        _ => (
            RenameOutcome::rejected(
                &outcome.path,
                done.outcome.code.unwrap_or(RejectCode::Io),
                done.outcome
                    .message
                    .unwrap_or_else(|| "the template was not created".into()),
            ),
            changed,
        ),
    }
}

/// One page of the subtree and the copy that is made of it.
struct Copy {
    /// The original.
    id: PageId,
    /// The copy's id.
    new_id: PageId,
    /// The copy's folder, and its file unless the original is a folder-only page.
    new_folder: String,
    new_file: Option<String>,
    /// The original's bytes; `None` for a folder-only page.
    bytes: Option<Vec<u8>>,
}

/// The ID keys of the copy's root when it is a row of a database: its own next IDs, or those the
/// page a template fills (`onto`, whose id is `new_id`) already has.
fn root_row_ids(
    vault: &Vault,
    onto: bool,
    new_id: &PageId,
    parent: Option<&PageId>,
) -> Vec<(String, Value)> {
    let pages = &vault.index.state.pages;
    let filled = if onto { pages.get(new_id) } else { None };
    let parent = filled.map_or(parent, |page| page.parent_id.as_ref());
    let Some(database) = parent.and_then(|id| pages.get(id)?.database.as_ref()) else {
        return Vec::new();
    };
    let values = if let Some(page) = filled {
        page.properties.clone()
    } else {
        let mut values = BTreeMap::new();
        let rows = pages
            .values()
            .filter(|row| row.parent_id.as_ref() == parent);
        row_ids::assign(database, rows, &mut values);
        values
    };
    database
        .properties
        .iter()
        .filter(|prop| prop.kind == PropType::Id)
        .filter_map(|prop| {
            let value = write_property(prop, values.get(&prop.id))?;
            Some((prop.name.clone(), value))
        })
        .collect()
}

/// The page `CopyTarget::Onto` fills, found in the index and read from disk under the lock.
pub(crate) struct Onto {
    /// The page's file, its revision (the base of the write that fills it) and the keys it keeps.
    pub(crate) path: String,
    pub(crate) revision: Revision,
    pub(crate) order_key: Option<String>,
    pub(crate) favorite_key: Option<String>,
}

/// A live page of the vault that is still empty: a Markdown file with no body, no subpage and none of the
/// frontmatter a page gets by being edited (`basa_core::template_commands::is_blank_page`). Anything else is
/// refused, so a template never replaces what somebody wrote.
pub(crate) fn onto_page(vault: &Vault, id: &PageId) -> Result<Onto, (RejectCode, String)> {
    let Some(meta) = vault.index.state.pages.get(id) else {
        return Err((RejectCode::NotFound, format!("no page has the id {id}")));
    };
    if vault_paths::is_in_trash(&meta.path) || meta.trashed_at.is_some() {
        return Err((
            RejectCode::Invalid,
            "a page in the trash is not filled".into(),
        ));
    }
    if vault.index.folder_only.contains(id) || !meta.path.ends_with(".md") {
        return Err((RejectCode::Invalid, "only a Markdown page is filled".into()));
    }
    if vault
        .index
        .pages
        .get(id)
        .is_some_and(|page| page.read_only.is_some())
    {
        return Err((RejectCode::ReadOnly, "the page is read-only".into()));
    }
    let not_empty = || {
        (
            RejectCode::Invalid,
            "a template fills an empty page: this page has a body, properties or subpages"
                .to_owned(),
        )
    };
    if meta.kind != PageKind::Page
        || meta.daily_date.is_some()
        || !children_of(&vault.index.state.pages, Some(id), true).is_empty()
    {
        return Err(not_empty());
    }
    let read = vault
        .read_page(&PageRef::Id(id.clone()))
        .map_err(|error| (RejectCode::Io, error.to_string()))?;
    let row_of = meta
        .parent_id
        .as_ref()
        .and_then(|parent| vault.index.state.pages.get(parent)?.database.as_ref());
    if !basa_core::template_commands::is_blank_page(&read.bytes, row_of) {
        return Err(not_empty());
    }
    Ok(Onto {
        path: meta.path.clone(),
        revision: read.revision,
        order_key: meta.order_key.clone(),
        favorite_key: meta.favorite_key.clone(),
    })
}

fn reject(path: &str, code: RejectCode, message: impl Into<String>) -> (RenameOutcome, bool) {
    (RenameOutcome::rejected(path, code, message), false)
}

fn locked(
    vault: &mut Vault,
    guard: &LockGuard,
    id: &PageId,
    new_id: &PageId,
    target: &CopyTarget,
    writer: &str,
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
    if !is_valid_id(new_id) {
        return refuse(
            RejectCode::Invalid,
            format!("{new_id:?} is not a valid page id"),
        );
    }
    // The page a template is applied to: it must still be empty, now that the vault is locked.
    let onto = if matches!(target, CopyTarget::Onto { .. }) {
        if new_id == id {
            return refuse(
                RejectCode::Invalid,
                "a page is not filled with itself".into(),
            );
        }
        match onto_page(vault, new_id) {
            Ok(found) => Some(found),
            Err((code, message)) => return refuse(code, message),
        }
    } else {
        if vault.index.state.pages.contains_key(new_id) {
            return refuse(
                RejectCode::Exists,
                format!("a page has the id {new_id} already"),
            );
        }
        None
    };
    let folder_only = vault.index.folder_only.contains(id);
    if vault_paths::is_in_trash(&at) || meta.trashed_at.is_some() {
        return refuse(
            RejectCode::Invalid,
            "a page in the trash is not copied".into(),
        );
    }
    if !folder_only && !at.ends_with(".md") {
        return refuse(
            RejectCode::Invalid,
            "only Markdown pages and folder pages are copied".into(),
        );
    }
    if meta.daily_date.is_some() {
        return refuse(RejectCode::Invalid, "a daily note is not copied".into());
    }
    if meta.kind == PageKind::Journal {
        return refuse(RejectCode::Invalid, "the journal is not copied".into());
    }
    if vault
        .index
        .pages
        .get(id)
        .is_some_and(|page| page.read_only.is_some())
    {
        return refuse(RejectCode::ReadOnly, "the page is read-only".into());
    }

    // Where the copy goes and what it is called.
    let old_folder = vault
        .index
        .layout
        .get(id)
        .map_or_else(|| at.clone(), |p| p.folder.clone());
    let mut made_parent: Option<(PageId, Revision)> = None;
    let (dir, display, key_parent, key_original) = match target {
        CopyTarget::Beside => (
            vault_paths::dirname(&old_folder).to_owned(),
            normalize_title(&format!("{} (copy)", meta.display_title())),
            meta.parent_id.clone(),
            meta.id.clone(),
        ),
        CopyTarget::Into { parent, title, .. } => {
            let resolved = match resolve_parent(vault, guard, writer, id, parent) {
                Ok(resolved) => resolved,
                Err((code, message)) => return refuse(code, message),
            };
            made_parent = resolved.made;
            // the copy goes last: its own id is not among the siblings
            (
                resolved.folder,
                normalize_title(title),
                resolved.id,
                new_id.clone(),
            )
        }
        // the page stays where it is: no folder to name a file in and no sibling set to place it in
        CopyTarget::Onto { title, .. } => {
            (String::new(), normalize_title(title), None, new_id.clone())
        }
    };
    let (name, new_root) = if let Some(onto) = &onto {
        let root = vault_paths::strip_extension(&onto.path).to_owned();
        (vault_paths::basename(&root).to_owned(), root)
    } else {
        let name = match free_name(vault, &dir, &vault_paths::safe_file_name(&display, 120)) {
            Ok(name) => name,
            Err(error) => return refuse(RejectCode::Io, error.to_string()),
        };
        if name.len() + ".md".len() > MAX_NAME_BYTES {
            return refuse(
                RejectCode::Invalid,
                format!("the file name would be over {MAX_NAME_BYTES} bytes"),
            );
        }
        let root = vault_paths::join_path(&[&dir, &name]);
        (name, root)
    };
    // Every page of the subtree, parents first, and its bytes.
    let mut ids = subtree(vault, id);
    if onto.is_some() && ids.contains(new_id) {
        return refuse(
            RejectCode::Invalid,
            "a page is not filled with a page that contains it".into(),
        );
    }
    ids.sort_by(|a, b| {
        vault.index.layout[a]
            .folder
            .cmp(&vault.index.layout[b].folder)
    });
    let mut used: BTreeSet<PageId> = BTreeSet::from([new_id.clone()]);
    let mut copies = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for page in &ids {
        let placement = &vault.index.layout[page];
        let below = placement
            .folder
            .strip_prefix(old_folder.as_str())
            .unwrap_or("");
        let new_folder = format!("{new_root}{below}");
        let only = vault.index.folder_only.contains(page);
        let path = vault.index.state.pages[page].path.clone();
        if !only && !path.ends_with(".md") {
            push_warning(&mut warnings, "canvas_not_copied");
            continue;
        }
        let bytes = if only {
            None
        } else {
            match read::read_file(&vault.root, &path) {
                Ok(bytes) if bytes.len() > MAX_PAGE_BYTES => {
                    return refuse(
                        RejectCode::OverLimit,
                        format!("{path} is over the {MAX_PAGE_BYTES} bytes a page is written with"),
                    );
                }
                Ok(bytes) => Some(bytes),
                Err(error) => return refuse(RejectCode::Io, format!("{path}: {error}")),
            }
        };
        let new_id = if page == id {
            new_id.clone()
        } else {
            loop {
                let fresh = vault.next_page_id();
                if used.insert(fresh.clone()) {
                    break fresh;
                }
            }
        };
        copies.push(Copy {
            id: page.clone(),
            new_id,
            new_file: (!only || page == id).then(|| format!("{new_folder}.md")),
            new_folder,
            bytes,
        });
    }
    if copies.first().is_none_or(|copy| &copy.id != id) {
        return refuse(
            RejectCode::Internal,
            "the page is not in its own subtree".into(),
        );
    }

    let keys = match &onto {
        Some(onto) => Keys {
            copy: onto.order_key.clone(),
            others: Vec::new(),
        },
        None => match plan_keys(vault, &key_original, key_parent.as_ref(), new_id) {
            Ok(keys) => keys,
            Err((code, message)) => return refuse(code, message),
        },
    };

    // The pages whose links the copies can change: the subtree and whatever links into it.
    let moving: BTreeSet<PageId> = ids.iter().cloned().collect();
    let (captured, mut failed) = capture_links(vault, &moving, &moving);

    // The copies' bytes: placeholders filled when the copy is made from a template, then the keys the copy
    // has of its own.
    let title_key = if display == name {
        Value::Null
    } else {
        Value::String(display.clone())
    };
    let row_ids = root_row_ids(vault, onto.is_some(), new_id, key_parent.as_ref());
    let mut created: Vec<(Copy, Vec<u8>)> = Vec::new();
    for copy in copies {
        let mut set = Map::new();
        set.insert("id".into(), Value::String(copy.new_id.clone()));
        // A starred page is not starred twice.
        set.insert("favorite".into(), Value::Null);
        if matches!(
            target,
            CopyTarget::Into { fill: Some(_), .. } | CopyTarget::Onto { fill: Some(_), .. }
        ) {
            set.insert("hideTasks".into(), Value::Null);
        }
        let root = &copy.id == id;
        if root {
            set.extend(row_ids.iter().cloned());
            set.insert("title".into(), title_key.clone());
            set.insert(
                "order".into(),
                keys.copy.clone().map_or(Value::Null, Value::String),
            );
            if let Some(onto) = &onto {
                // a starred page stays starred
                set.insert(
                    "favorite".into(),
                    onto.favorite_key.clone().map_or(Value::Null, Value::String),
                );
            }
            if let CopyTarget::Into { keys, .. } | CopyTarget::Onto { keys, .. } = target {
                set.extend(keys.iter().map(|(key, value)| (key.clone(), value.clone())));
            }
        }
        let source = match (&copy.bytes, target) {
            (
                Some(bytes),
                CopyTarget::Into {
                    fill: Some(values), ..
                }
                | CopyTarget::Onto {
                    fill: Some(values), ..
                },
            ) => Some(fill_bytes(bytes, values)),
            (bytes, _) => bytes.clone(),
        };
        // A relation of a copied database that names the original database names its copy.
        if let Some(bytes) = &source {
            set.extend(retarget::database_self_relations(
                bytes,
                &copy.id,
                &copy.new_id,
            ));
        }
        let bytes = match (&source, copy.new_file.is_some()) {
            (Some(bytes), _) => patch_frontmatter(bytes, &set).bytes,
            // A folder-only page has nowhere to keep the caller's id; its copy gets a file.
            (None, true) => patch_frontmatter(b"", &set).bytes,
            (None, false) => Vec::new(),
        };
        created.push((copy, bytes));
    }

    // Step 4: the copies.
    let root = vault.root.clone();
    let mut made: Vec<(String, Revision)> = Vec::new();
    let mut outcome = RenameOutcome {
        outcome: Outcome::Applied,
        path: format!("{new_root}.md"),
        revisions: BTreeMap::new(),
        retargeted: Vec::new(),
        code: None,
        message: None,
        warnings: Vec::new(),
    };
    // A Templates page this copy made is written before the copies: its revision is reported too.
    let mut revisions: BTreeMap<PageId, Revision> = made_parent.into_iter().collect();
    // the root goes last: for `Onto` it is the one write that replaces a file; for `Into` (a page made from a template) a
    // copy cut short by a crash leaves subpages and no page that claims the set, never a root with subpages missing (the
    // marker of a repeating page is on the root, so a root that exists means the whole copy was made)
    let mut writing: Vec<&(Copy, Vec<u8>)> = created.iter().collect();
    if onto.is_some() || matches!(target, CopyTarget::Into { .. }) {
        writing.rotate_left(1);
    }
    for (copy, bytes) in writing {
        let result = match &copy.new_file {
            None => ops::apply(
                &root,
                &[VaultOp::MkDir {
                    path: copy.new_folder.clone(),
                }],
            )
            .map_err(|error| (RejectCode::Io, error.to_string())),
            Some(path) => {
                let request = WriteRequest {
                    path: path.clone(),
                    base: onto
                        .as_ref()
                        .filter(|_| copy.id == *id)
                        .map(|onto| onto.revision.clone()),
                    change: Change::Replace {
                        bytes: bytes.clone(),
                    },
                    writer: writer.to_owned(),
                    resolves: Vec::new(),
                    snapshot: Snapshot::IfDue,
                    on_conflict: basa_core::ops::OnConflict::default(),
                    tag: None,
                    conflict_name: None,
                };
                let fresh = vault.next_page_id();
                let done = crate::write::execute_locked(vault, &request, &fresh, guard);
                merge_warnings(&mut warnings, &done.outcome.warnings);
                match (applied(&done.outcome), done.outcome.revision) {
                    (true, Some(revision)) => {
                        made.push((path.clone(), revision.clone()));
                        revisions.insert(copy.new_id.clone(), revision);
                        Ok(())
                    }
                    _ => Err((
                        done.outcome.code.unwrap_or(RejectCode::Io),
                        done.outcome
                            .message
                            .unwrap_or_else(|| format!("{path} was not created")),
                    )),
                }
            }
        };
        if let Err((code, message)) = result {
            let undone = undo(vault, guard, writer, &made, &created);
            return (
                RenameOutcome::rejected(
                    &at,
                    code,
                    if undone {
                        message
                    } else {
                        format!("{message}; the copies made so far could not all be removed")
                    },
                ),
                true,
            );
        }
    }
    vault.refresh(&[], &[]);

    // Step 5: the links, in the copies and everywhere that now resolves to a copy.
    let mut repairs: Vec<(Linking, Option<PageId>)> = Vec::new();
    let by_original: BTreeMap<&PageId, &(Copy, Vec<u8>)> =
        created.iter().map(|c| (&c.0.id, c)).collect();
    // `Into`: original id to copy id for every page of the subtree. The copy of a folder-only page has the id
    // the scan gave it, which no file holds.
    let remap: Option<BTreeMap<PageId, PageId>> = matches!(target, CopyTarget::Into { .. } | CopyTarget::Onto { .. }).then(|| {
        let mut map = BTreeMap::new();
        for (copy, _) in &created {
            let copied = match &copy.new_file {
                Some(_) => Some(copy.new_id.clone()),
                None => vault.resolve(&PageRef::Path(copy.new_folder.clone())),
            };
            match copied {
                Some(copied) => {
                    map.insert(copy.id.clone(), copied);
                }
                None => failed.push((
                    copy.new_folder.clone(),
                    RejectCode::Internal,
                    "the copy of a page of the subtree is not in the index; links to it are not re-pointed".into(),
                )),
            }
        }
        map
    });
    let relation_resolver = basa_core::relation::Resolver::new(&vault.index.state);
    for original in &captured {
        let Some(meta) = vault.index.state.pages.get(&original.id) else {
            continue;
        };
        match relink_bytes(vault, original, &meta.path, &relation_resolver) {
            Ok(Some(bytes)) => repairs.push((
                Linking {
                    id: original.id.clone(),
                    path: meta.path.clone(),
                    base: original.revision.clone(),
                    bytes,
                },
                None,
            )),
            Ok(None) => {}
            Err(message) => failed.push((meta.path.clone(), RejectCode::Internal, message)),
        }
        // The copy of a page of the subtree names what the original named.
        let Some((copy, bytes)) = by_original.get(&original.id).copied() else {
            continue;
        };
        let (Some(path), Some(revision)) = (&copy.new_file, revisions.get(&copy.new_id)) else {
            continue;
        };
        let copy_page = Captured {
            id: copy.new_id.clone(),
            bytes: bytes.clone(),
            revision: revision.clone(),
            before: remap.as_ref().map_or_else(
                || original.before.clone(),
                |map| original.before.remapped(map),
            ),
        };
        match relink_bytes(vault, &copy_page, path, &relation_resolver) {
            Ok(Some(bytes)) => {
                repairs.push((
                    Linking {
                        id: copy.new_id.clone(),
                        path: path.clone(),
                        base: copy_page.revision,
                        bytes,
                    },
                    Some(copy.new_id.clone()),
                ));
            }
            Ok(None) => {}
            Err(message) => failed.push((path.clone(), RejectCode::Internal, message)),
        }
    }
    repairs.sort_by(|a, b| a.0.path.cmp(&b.0.path));
    for (write, copied) in &repairs {
        let done = write_page(vault, guard, writer, write);
        merge_warnings(&mut warnings, &done.outcome.warnings);
        if applied(&done.outcome) {
            if let Some(revision) = &done.outcome.revision {
                revisions.insert(write.id.clone(), revision.clone());
            }
        } else {
            push_warning(&mut warnings, "retarget");
        }
        if copied.is_none() || !applied(&done.outcome) {
            outcome.retargeted.push(done.outcome);
        }
    }
    for (path, code, message) in failed.drain(..) {
        push_warning(&mut warnings, "retarget");
        outcome
            .retargeted
            .push(WriteOutcome::rejected(&path, code, message));
    }
    apply_key_writes(
        vault,
        guard,
        writer,
        &keys.others,
        &mut revisions,
        &mut warnings,
    );
    outcome.revisions = revisions;
    outcome.warnings = warnings;
    (outcome, true)
}

pub(crate) struct Keys {
    /// The key of the copy; `None` for a set without keys.
    pub(crate) copy: Option<String>,
    /// The other siblings whose files change.
    pub(crate) others: Vec<KeyWrite>,
}

/// KEY-10 for the copy placed right after the original, when the set is keyed.
pub(crate) fn plan_keys(
    vault: &Vault,
    original: &PageId,
    parent: Option<&PageId>,
    copy: &PageId,
) -> Result<Keys, (RejectCode, String)> {
    let set = children_of(&vault.index.state.pages, parent.map(String::as_str), false);
    if set.iter().all(|page| page.order_key.is_none()) {
        return Ok(Keys {
            copy: None,
            others: Vec::new(),
        });
    }
    let mut siblings = Vec::with_capacity(set.len() + 1);
    for page in &set {
        siblings.push(sibling_key(vault, page)?);
    }
    let after = siblings
        .iter()
        .position(|s| &s.id == original)
        .map_or(siblings.len(), |at| at + 1);
    // A folder-only page's copy is written as a file (the id has to live somewhere), so the key goes in it.
    siblings.insert(
        after,
        SiblingKey {
            id: copy.clone(),
            key: None,
            stored: false,
            writable: true,
            folder_only: false,
        },
    );
    let writes = plan_reorder(&siblings, copy, after).map_err(|error| {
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
        copy: None,
        others: Vec::new(),
    };
    for write in writes {
        if &write.id == copy {
            keys.copy = Some(write.key);
        } else {
            keys.others.push(write);
        }
    }
    Ok(keys)
}

/// Removes the files made so far and the folders they leave empty, with a `deleted` line in the
/// journal for each file. `false` when something could not be removed.
fn undo(
    vault: &mut Vault,
    guard: &LockGuard,
    writer: &str,
    made: &[(String, Revision)],
    created: &[(Copy, Vec<u8>)],
) -> bool {
    let folders: Vec<String> = created
        .iter()
        .map(|(copy, _)| copy.new_folder.clone())
        .collect();
    undo_files(vault, guard, writer, made, &folders)
}

/// `undo` for files and the folders that may be empty once they are gone, given by path.
pub(crate) fn undo_files(
    vault: &mut Vault,
    guard: &LockGuard,
    writer: &str,
    made: &[(String, Revision)],
    folders: &[String],
) -> bool {
    let mut clean = true;
    for (path, revision) in made.iter().rev() {
        let change = JournalChange {
            path: path.clone(),
            old: Some(revision.clone()),
            new: None,
            kind: Kind::Deleted,
            writer: writer.to_owned(),
            op: None,
        };
        clean &= vault.journal.intent(guard, &change).is_ok();
        if fs::remove_file(vault.root.join(path)).is_err() {
            clean = false;
            continue;
        }
        let _ = vault.journal.commit(guard, &change);
    }
    let mut folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.len()));
    for folder in folders {
        if fs::remove_dir(vault.root.join(folder)).is_err() && vault.root.join(folder).exists() {
            clean = false;
        }
    }
    vault.refresh(&[], &[]);
    clean
}

#[cfg(test)]
mod tests {
    use super::{Copy, undo};
    use crate::lock::LockGuard;
    use crate::move_page::support::*;
    use crate::session::Vault;
    use basa_core::model::PageId;
    use basa_core::ops::{Outcome, RejectCode, WriterClass, revision_of};
    use basa_core::page_file::read_page_text;
    use basa_core::report::Report;
    use basa_core::tree::children_of;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    const ORIG: &str = "zzzzzzzzzzzzzz01";
    const CHILD: &str = "zzzzzzzzzzzzzz02";
    const GRAND: &str = "zzzzzzzzzzzzzz03";
    const NOTES: &str = "Nn3_x9Lm-0aBcD2e";
    const LINKER: &str = "Ll3_x9Lm-0aBcD2e";
    const NEW: &str = "Cp3_x9Lm-0aBcD2e";

    fn duplicate_id_reports(vault: &Vault) -> usize {
        vault
            .reports()
            .iter()
            .filter(|report| matches!(report, Report::DuplicateId { .. }))
            .count()
    }

    /// The ids of the originals are the greatest an id can be, so a copy (whose id the vault
    /// draws) beats the original when a `[[name]]` is ambiguous: the case a copy has to repair.
    fn subtree_files() -> Vec<(&'static str, String)> {
        vec![
            ("attachments/pic.png", "png".into()),
            ("Notes.md", with_id(NOTES, "Plain notes.\n")),
            (
                "Orig.md",
                format!(
                    "---\nid: \"{ORIG}\"\nfavorite: \"i\"\n---\nIntro ^blk1\n\nOut: [[Child]] and [c](Orig/Child.md) and [[Orig/Deep/Grand]] and [[Notes]] and [n](Notes.md)\n"
                ),
            ),
            (
                "Orig/Child.md",
                with_id(
                    CHILD,
                    "Child: [up](../Orig.md) and [sib](Deep/Grand.md) and [[Child]] and [[Grand]] and [[Notes]] and ![pic](../attachments/pic.png) ^cid\n",
                ),
            ),
            (
                "Orig/Deep/Grand.md",
                with_id(GRAND, "Grand: [[Orig]] and [up](../Child.md)\n"),
            ),
            ("Orig/skip.png", "not a page".into()),
            (
                "Orig (conflict app 2026-01-02 030405).md",
                "conflict\n".into(),
            ),
            (
                "Linker.md",
                with_id(
                    LINKER,
                    "In: [[Orig]] and [[Child]] and [c](Orig/Child.md) and [[Grand]] and [d](Orig/Deep/Grand.md#x)\n",
                ),
            ),
        ]
    }

    fn subtree_fixture(label: &str) -> (crate::paths::test_support::TempDir, Vault) {
        let files = subtree_files();
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        fixture(label, &refs)
    }

    fn copy_files() -> [&'static str; 5] {
        [
            "Orig (copy).md",
            "Orig (copy)/",
            "Orig (copy)/Child.md",
            "Orig (copy)/Deep/",
            "Orig (copy)/Deep/Grand.md",
        ]
    }

    #[test]
    fn a_page_and_its_subpages_are_copied_beside_it_with_new_ids_and_the_same_links() {
        let (dir, mut vault) = subtree_fixture("dup-tree");
        let original: Vec<PageId> = vec![ORIG.into(), CHILD.into(), GRAND.into()];
        let docs_before = docs(&vault);
        let linkers_before: Vec<_> = original.iter().map(|id| backlinks(&vault, id)).collect();
        let before = tree(&vault, "");
        let pages_before = vault.index().state.pages.len();

        let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, "Orig (copy).md");
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);

        // Files and folders: the page, its subpages and nothing else (no attachment, no conflict copy).
        let mut expected: Vec<String> = before
            .iter()
            .cloned()
            .chain(copy_files().map(String::from))
            .collect();
        expected.sort();
        assert_eq!(tree(&vault, ""), expected);

        // Identity: the caller's id for the page, new ids for the subpages, each written to its file.
        let copy_root = id_at(&vault, "Orig (copy).md");
        let copy_child = id_at(&vault, "Orig (copy)/Child.md");
        let copy_grand = id_at(&vault, "Orig (copy)/Deep/Grand.md");
        assert_eq!(copy_root, NEW);
        let copies = [copy_root.clone(), copy_child.clone(), copy_grand.clone()];
        for (copy, path) in copies.iter().zip([
            "Orig (copy).md",
            "Orig (copy)/Child.md",
            "Orig (copy)/Deep/Grand.md",
        ]) {
            assert!(!original.contains(copy));
            assert_eq!(
                read_page_text(&text(&vault, path)).id.as_deref(),
                Some(copy.as_str()),
                "{path}"
            );
        }
        assert_eq!(
            copies
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            3
        );
        // The folder `Orig/Deep` is a page too, and has its copy.
        assert_eq!(vault.index().state.pages.len(), pages_before + 4);
        let reopened = open(&dir);
        assert_eq!(reopened.index().state.pages.len(), pages_before + 4);
        let deep = id_at(&reopened, "Orig (copy)/Deep");
        assert!(deep != id_at(&reopened, "Orig/Deep") && !copies.contains(&deep));
        assert_eq!(
            duplicate_id_reports(&reopened),
            0,
            "{:?}",
            reopened.reports()
        );
        assert_eq!(id_at(&reopened, "Orig (copy)/Child.md"), copy_child);

        // The page: titled "(copy)", beside the original, a child of the same parent, not starred.
        let meta = &vault.index().state.pages[&copy_root];
        assert_eq!(
            (meta.title.as_str(), meta.parent_id.clone()),
            ("Orig (copy)", None)
        );
        assert!(!text(&vault, "Orig (copy).md").contains("favorite"));
        assert!(text(&vault, "Orig.md").contains("favorite"));
        assert!(!text(&vault, "Orig (copy).md").contains("title:"));
        // The subpages keep their names and their place under the copy; block ids are kept.
        assert_eq!(
            vault.index().state.pages[&copy_child].parent_id.as_ref(),
            Some(&copy_root)
        );
        assert!(text(&vault, "Orig (copy).md").contains("Intro ^blk1"));
        assert!(text(&vault, "Orig (copy)/Child.md").contains(" ^cid\n"));

        // Links. Every original page's block tree is as it was: it still names the originals.
        assert_eq!(
            docs(&vault)
                .iter()
                .filter(|(id, _)| original.contains(id) || *id == NOTES || *id == LINKER)
                .map(|(id, doc)| (id.clone(), doc.clone()))
                .collect::<Vec<_>>(),
            docs_before
                .iter()
                .filter(|(id, _)| original.contains(id) || *id == NOTES || *id == LINKER)
                .map(|(id, doc)| (id.clone(), doc.clone()))
                .collect::<Vec<_>>()
        );
        // Whoever linked to an original still does, and nothing but the copies was added.
        for (id, before) in original.iter().zip(&linkers_before) {
            let after: std::collections::BTreeMap<_, _> = backlinks(&vault, id)
                .into_iter()
                .filter(|(source, _)| !copies.contains(source))
                .collect();
            assert_eq!(&after, before, "{id}");
        }
        // Inside the copy every link names what the same link of the original names.
        let after = docs(&vault);
        for (copy, original) in copies.iter().zip(&original) {
            let (mut now, mut then) = (Vec::new(), Vec::new());
            link_targets(&after[copy], &mut now);
            link_targets(&docs_before[original], &mut then);
            assert_eq!(now, then, "{copy}");
        }
        assert!(
            !now_empty_links(&after[&copy_child]),
            "the copy's links resolve"
        );

        // Journal: the copies are creations of this writer.
        for path in [
            "Orig (copy).md",
            "Orig (copy)/Child.md",
            "Orig (copy)/Deep/Grand.md",
        ] {
            let rev = revision_of(&std::fs::read(vault.root.join(path)).unwrap());
            assert_eq!(
                vault.class_of(path, &rev),
                Some(WriterClass::Coordinated),
                "{path}"
            );
        }
        // The outcome names each copy with the revision on disk.
        for (copy, path) in copies.iter().zip([
            "Orig (copy).md",
            "Orig (copy)/Child.md",
            "Orig (copy)/Deep/Grand.md",
        ]) {
            assert_eq!(
                out.revisions[copy],
                revision_of(&std::fs::read(vault.root.join(path)).unwrap()),
                "{path}"
            );
        }
        assert_eq!(
            text(&vault, "Orig (conflict app 2026-01-02 030405).md"),
            "conflict\n"
        );
    }

    fn now_empty_links(doc: &serde_json::Value) -> bool {
        let mut targets = Vec::new();
        link_targets(doc, &mut targets);
        targets.is_empty()
    }

    #[test]
    fn a_database_stays_a_database_with_its_rows() {
        let db = "---\nid: \"Dd3_x9Lm-0aBcD2e\"\nkind: database\ndatabase:\n  properties:\n    - {id: p1, name: Status, type: text}\n  views: []\n---\n";
        let (_dir, mut vault) = fixture(
            "dup-db",
            &[
                ("Db.md", db),
                ("Db/Row1.md", "---\nStatus: Todo\n---\nrow one\n"),
                ("Db/Row2.md", "---\nStatus: Done\n---\nrow two\n"),
            ],
        );
        let original = id_at(&vault, "Db.md");
        let out = vault.duplicate_page(&original, &NEW.to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        let pages = &vault.index().state.pages;
        let copy = &pages[NEW];
        assert_eq!(copy.title, "Db (copy)");
        assert_eq!(copy.kind, basa_core::model::PageKind::Database);
        assert_eq!(copy.database, pages[&original].database);
        let rows = |parent: &str| -> Vec<(String, basa_core::model::PageId, String)> {
            children_of(pages, Some(parent), false)
                .iter()
                .map(|row| {
                    (
                        row.title.clone(),
                        row.id.clone(),
                        format!("{:?}", row.properties),
                    )
                })
                .collect()
        };
        let (then, now) = (rows(&original), rows(NEW));
        assert_eq!(now.len(), 2);
        // The same rows with the same values, under new ids.
        assert_eq!(
            then.iter().map(|r| (&r.0, &r.2)).collect::<Vec<_>>(),
            now.iter().map(|r| (&r.0, &r.2)).collect::<Vec<_>>()
        );
        assert!(now.iter().all(|row| !then.iter().any(|old| old.1 == row.1)));
        assert!(now[0].2.contains("Todo"), "{now:?}");
    }

    #[test]
    fn a_name_the_folder_has_gets_a_numeric_suffix_and_the_title_stays() {
        let (_dir, mut vault) = fixture(
            "dup-clash",
            &[
                ("Orig.md", &with_id(ORIG, "o\n")),
                ("Orig (copy).md", "a page called that already\n"),
                ("Orig (copy)/Inner.md", "i\n"),
            ],
        );
        let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, "Orig (copy) 2.md");
        assert_eq!(
            text(&vault, "Orig (copy) 2.md"),
            format!("---\nid: \"{NEW}\"\ntitle: Orig (copy)\n---\no\n")
        );
        assert_eq!(vault.index().state.pages[NEW].title, "Orig (copy)");
        let out = vault.duplicate_page(&ORIG.to_owned(), &"Dp3_x9Lm-0aBcD2e".to_owned(), "app");
        assert_eq!(out.path, "Orig (copy) 3.md", "{out:?}");
        assert_eq!(
            text(&vault, "Orig (copy).md"),
            "a page called that already\n"
        );
    }

    #[test]
    fn the_copy_sits_right_after_the_original_when_the_set_is_keyed_and_has_no_key_when_it_is_not()
    {
        let (_dir, mut vault) = fixture(
            "dup-keys",
            &[
                ("A.md", &keyed("Aa3_x9Lm-0aBcD2e", "9", "a\n")),
                ("Orig.md", &keyed(ORIG, "i", "o\n")),
                ("B.md", &keyed("Bb3_x9Lm-0aBcD2e", "r", "b\n")),
                ("Plain/P.md", "p\n"),
                ("Plain/Q.md", "q\n"),
            ],
        );
        let (a, b) = (text(&vault, "A.md"), text(&vault, "B.md"));
        let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        // `between(i, r)`; only the copy is written, and it does not carry the original's key.
        assert_eq!(text(&vault, "Orig (copy).md"), keyed(NEW, "m", "o\n"));
        assert_eq!((text(&vault, "A.md"), text(&vault, "B.md")), (a, b));
        assert_eq!(text(&vault, "Orig.md"), keyed(ORIG, "i", "o\n"));
        let order: Vec<_> = children_of(&vault.index.state.pages, None, false)
            .iter()
            .map(|p| p.path.clone())
            .filter(|p| p.ends_with(".md"))
            .collect();
        assert_eq!(order, ["A.md", "Orig.md", "Orig (copy).md", "B.md"]);

        // A set with no key: no key for the copy, no sibling written.
        let p = id_at(&vault, "Plain/P.md");
        let (p_bytes, q_bytes) = (text(&vault, "Plain/P.md"), text(&vault, "Plain/Q.md"));
        let out = vault.duplicate_page(&p, &"Dp3_x9Lm-0aBcD2e".to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            text(&vault, "Plain/P (copy).md"),
            "---\nid: \"Dp3_x9Lm-0aBcD2e\"\n---\np\n"
        );
        assert_eq!(
            (text(&vault, "Plain/P.md"), text(&vault, "Plain/Q.md")),
            (p_bytes, q_bytes)
        );
    }

    #[test]
    fn a_keyed_set_whose_original_has_no_key_is_renumbered_with_the_copy_after_the_original() {
        let (_dir, mut vault) = fixture(
            "dup-renumber",
            &[
                ("A.md", &keyed("Aa3_x9Lm-0aBcD2e", "9", "a\n")),
                ("B.md", &keyed("Bb3_x9Lm-0aBcD2e", "r", "b\n")),
                ("Orig.md", &with_id(ORIG, "o\n")),
            ],
        );
        let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        let order: Vec<_> = children_of(&vault.index.state.pages, None, false)
            .iter()
            .map(|p| p.path.clone())
            .collect();
        assert_eq!(order, ["A.md", "B.md", "Orig.md", "Orig (copy).md"]);
        assert!(
            vault
                .index()
                .state
                .pages
                .values()
                .all(|page| page.order_key.is_some())
        );
        assert!(
            out.revisions.contains_key(&id_at(&vault, "A.md")),
            "{:?}",
            out.revisions
        );
    }

    #[test]
    fn a_copy_that_cannot_be_made_is_refused_and_changes_nothing() {
        let big = "x".repeat(4_100_000);
        let (_dir, mut vault) = fixture(
            "dup-refused",
            &[
                ("Orig.md", &with_id(ORIG, "o\n")),
                ("Orig/Child.md", "c\n"),
                ("Big.md", &with_id("Bg3_x9Lm-0aBcD2e", &big)),
                ("Fixed.md", "---\nkey: [unclosed\n---\nbody\n"),
            ],
        );
        let note = vault.today("2026-11-14", "app").unwrap();
        let journal = vault.index().state.pages[&note.id]
            .parent_id
            .clone()
            .unwrap();
        let before = tree(&vault, "");
        let (big_id, fixed) = (id_at(&vault, "Big.md"), id_at(&vault, "Fixed.md"));
        let cases: Vec<(PageId, PageId, &str, RejectCode)> = vec![
            (
                ORIG.into(),
                "not valid!".into(),
                "invalid id",
                RejectCode::Invalid,
            ),
            (
                ORIG.into(),
                "Bg3_x9Lm-0aBcD2e".into(),
                "taken id",
                RejectCode::Exists,
            ),
            (
                ORIG.into(),
                ORIG.into(),
                "the original's id",
                RejectCode::Exists,
            ),
            (
                "Zz3_x9Lm-0aBcD2e".into(),
                NEW.into(),
                "unknown page",
                RejectCode::NotFound,
            ),
            (
                note.id.clone(),
                NEW.into(),
                "daily note",
                RejectCode::Invalid,
            ),
            (journal, NEW.into(), "journal", RejectCode::Invalid),
            (fixed, NEW.into(), "read-only page", RejectCode::ReadOnly),
            (
                big_id,
                NEW.into(),
                "a page too large to open",
                RejectCode::ReadOnly,
            ),
        ];
        for (id, new_id, why, code) in cases {
            let out = vault.duplicate_page(&id, &new_id, "app");
            assert_eq!(
                (out.outcome, out.code),
                (Outcome::Rejected, Some(code)),
                "{why}: {out:?}"
            );
            assert_eq!(tree(&vault, ""), before, "{why}");
        }
        let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "bad writer!");
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::Invalid))
        );
        // A subtree with a page too large is refused whole.
        let (_dir, mut vault) = fixture(
            "dup-big-child",
            &[("Orig.md", &with_id(ORIG, "o\n")), ("Orig/Big.md", &big)],
        );
        let before = tree(&vault, "");
        let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "app");
        assert_eq!(
            (out.outcome, out.code),
            (Outcome::Rejected, Some(RejectCode::OverLimit)),
            "{out:?}"
        );
        assert_eq!(tree(&vault, ""), before);
    }

    #[test]
    fn the_copies_made_so_far_are_removed_when_a_later_one_fails() {
        let (_dir, mut vault) = subtree_fixture("dup-undo");
        let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        let files = [
            ("Orig (copy).md", NEW.to_owned()),
            (
                "Orig (copy)/Child.md",
                id_at(&vault, "Orig (copy)/Child.md"),
            ),
            (
                "Orig (copy)/Deep/Grand.md",
                id_at(&vault, "Orig (copy)/Deep/Grand.md"),
            ),
        ];
        let made: Vec<_> = files
            .iter()
            .map(|(path, id)| (path.to_string(), out.revisions[id].clone()))
            .collect();
        let created: Vec<(Copy, Vec<u8>)> = files
            .iter()
            .map(|(path, id)| {
                (
                    Copy {
                        id: id.clone(),
                        new_id: id.clone(),
                        new_folder: path.trim_end_matches(".md").to_owned(),
                        new_file: Some(path.to_string()),
                        bytes: None,
                    },
                    Vec::new(),
                )
            })
            .chain([(
                Copy {
                    id: "x".into(),
                    new_id: "x".into(),
                    new_folder: "Orig (copy)/Deep".into(),
                    new_file: None,
                    bytes: None,
                },
                Vec::new(),
            )])
            .collect();
        let guard = LockGuard::acquire(&vault.root).unwrap();
        assert!(undo(&mut vault, &guard, "app", &made, &created));
        drop(guard);
        assert!(!exists(&vault, "Orig (copy).md") && !exists(&vault, "Orig (copy)"));
        assert!(exists(&vault, "Orig.md") && exists(&vault, "Orig/Deep/Grand.md"));
        // Each removal is a coordinated delete in the journal.
        assert!(matches!(
            vault
                .journal
                .classify("Orig (copy)/Child.md", None)
                .unwrap(),
            crate::journal::Classification::Coordinated(_)
        ));
    }

    #[test]
    fn a_duplicate_waits_for_the_lock_and_a_writer_in_between_only_sees_whole_copies() {
        let (_dir, mut vault) = subtree_fixture("dup-waits");
        let root = vault.root.clone();
        let before = tree(&vault, "");
        let guard = LockGuard::acquire(&root).unwrap();
        let worker = std::thread::spawn(move || {
            let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "app");
            (vault, out)
        });
        std::thread::sleep(Duration::from_millis(600));
        assert!(
            !worker.is_finished(),
            "the copy ran while another writer held the lock"
        );
        assert_eq!(tree_at(&root, ""), before);
        drop(guard);
        let (_vault, out) = worker.join().unwrap();
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");

        for round in 0..6 {
            let (_dir, mut vault) = subtree_fixture(&format!("dup-polled-{round}"));
            let root = vault.root.clone();
            let stop = std::sync::Arc::new(AtomicBool::new(false));
            let poller = {
                let (root, stop) = (root.clone(), stop.clone());
                std::thread::spawn(move || {
                    let mut polls = 0;
                    while !stop.load(Ordering::Relaxed) {
                        let Ok(_guard) = LockGuard::acquire_within(&root, Duration::from_millis(2))
                        else {
                            continue;
                        };
                        polls += 1;
                        let files = tree_at(&root, "");
                        let copies: Vec<_> = files
                            .iter()
                            .filter(|f| f.starts_with("Orig (copy") && !f.ends_with('/'))
                            .collect();
                        let linker = std::fs::read_to_string(root.join("Linker.md")).unwrap();
                        // Either no copy at all, or the three files of one copy: never a part of it.
                        assert!(copies.is_empty() || copies.len() == 3, "{copies:?}");
                        // The link repair comes after the copies: a repaired page means whole copies.
                        assert!(
                            !linker.contains("[[Orig/Child]]") || copies.len() == 3,
                            "{linker}"
                        );
                    }
                    polls
                })
            };
            let out = vault.duplicate_page(&ORIG.to_owned(), &NEW.to_owned(), "app");
            assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
            stop.store(true, Ordering::Relaxed);
            assert!(poller.join().unwrap() > 0);
        }
    }

    const DB: &str = "Dd3_x9Lm-0aBcD2e";
    const TPLS: &str = "Tp3_x9Lm-0aBcD2e";
    const TPL: &str = "Tt3_x9Lm-0aBcD2e";
    const TPL_NOTES: &str = "Tn3_x9Lm-0aBcD2e";

    fn values(title: &str) -> basa_core::templates::TemplateValues {
        use basa_core::daily::Date;
        use basa_core::templates::{DateTime, TemplateValues};
        TemplateValues {
            title: title.into(),
            date: DateTime {
                date: Date::new(2026, 11, 15),
                hour: 8,
                minute: 30,
                second: 0,
            },
        }
    }

    fn into(
        parent: super::CopyParent,
        title: &str,
        fill: bool,
        keys: serde_json::Value,
    ) -> super::CopyTarget {
        super::CopyTarget::Into {
            parent,
            title: title.into(),
            fill: fill.then(|| values(title)),
            keys: keys.as_object().cloned().unwrap_or_default(),
        }
    }

    fn db_text() -> String {
        format!(
            "---\nid: \"{DB}\"\nkind: database\ndatabase:\n  properties:\n    - {{id: p1, name: Status, type: text}}\n    - {{id: p2, name: Due, type: date}}\n  views: []\n---\n"
        )
    }

    fn template_files() -> Vec<(&'static str, String)> {
        vec![
            ("Db.md", db_text()),
            (
                "Templates.md",
                format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
            ),
            (
                "Templates/Application.md",
                format!(
                    "---\nid: \"{TPL}\"\nhideTasks: true\ntemplateFor: \"{DB}\"\nStatus: \"Applied for {{{{title}}}}\"\nDue: \"{{{{date}}}}\"\n---\n# {{{{title}}}}\n\nCreated {{{{date:D MMM}}}}.\n"
                ),
            ),
            (
                "Templates/Application/Notes.md",
                with_id(TPL_NOTES, "Notes of {{date:YYYY}} for {{title}}\n"),
            ),
            ("Plain.md", "plain {{title}}\n".into()),
        ]
    }

    fn template_fixture(label: &str) -> (crate::paths::test_support::TempDir, Vault) {
        let files = template_files();
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        fixture(label, &refs)
    }

    #[test]
    fn a_row_made_from_a_template_has_its_body_values_subpages_and_filled_tokens() {
        use basa_core::model::PropValue;
        let (_dir, mut vault) = template_fixture("tpl-row");
        let before = (
            text(&vault, "Templates/Application.md"),
            text(&vault, "Templates/Application/Notes.md"),
        );
        let target = into(
            super::CopyParent::Page(DB.into()),
            "Acme",
            true,
            serde_json::json!({"templateFor": null}),
        );
        let out = vault.copy_page(&TPL.to_owned(), &NEW.to_owned(), &target, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, "Db/Acme.md");
        let row = text(&vault, "Db/Acme.md");
        assert!(
            row.contains(&format!("id: \"{NEW}\"")) && !row.contains("templateFor"),
            "{row}"
        );
        assert!(!row.contains("hideTasks"), "{row}");
        assert!(
            row.contains("# Acme") && row.contains("Created 15 Nov."),
            "{row}"
        );
        assert!(!row.contains("{{"), "{row}");
        let page = &vault.index().state.pages[NEW];
        assert_eq!(
            (page.title.as_str(), page.parent_id.as_deref()),
            ("Acme", Some(DB))
        );
        assert_eq!(
            page.properties.get("p1"),
            Some(&PropValue::Text("Applied for Acme".into()))
        );
        assert_eq!(
            page.properties.get("p2"),
            Some(&PropValue::Text("2026-11-15".into()))
        );
        assert!(page.extra.get("templateFor").is_none(), "{:?}", page.extra);
        // the subpage came along, filled, under an id of the vault's
        let notes = text(&vault, "Db/Acme/Notes.md");
        assert!(notes.ends_with("Notes of 2026 for Acme\n"), "{notes}");
        assert_ne!(id_at(&vault, "Db/Acme/Notes.md"), TPL_NOTES);
        // the template is as it was
        assert_eq!(
            before,
            (
                text(&vault, "Templates/Application.md"),
                text(&vault, "Templates/Application/Notes.md")
            )
        );
        assert_eq!(duplicate_id_reports(&vault), 0);
    }

    #[test]
    fn a_page_made_from_a_template_is_written_after_its_subpages_and_a_page_saved_as_one_is_too() {
        let (_dir, mut vault) = template_fixture("tpl-order");
        let paths = |vault: &Vault| -> Vec<String> {
            vault
                .journal
                .commits(0)
                .unwrap()
                .into_iter()
                .filter(|c| c.kind == crate::journal::Kind::Created)
                .map(|c| c.path)
                .collect()
        };
        let target = into(
            super::CopyParent::Page(DB.into()),
            "Acme",
            true,
            serde_json::json!({"templateFor": null}),
        );
        let out = vault.copy_page(&TPL.to_owned(), &NEW.to_owned(), &target, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        // the page that carries the marker of a repeating page is the last file made: while it is missing, no copy is claimed
        assert_eq!(paths(&vault), ["Db/Acme/Notes.md", "Db/Acme.md"]);

        let target = into(
            super::CopyParent::Templates,
            "Application copy",
            false,
            serde_json::json!({}),
        );
        let out = vault.copy_page(
            &TPL.to_owned(),
            &"Cp5_x9Lm-0aBcD2e".to_owned(),
            &target,
            "app",
        );
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(
            &paths(&vault)[2..],
            [
                "Templates/Application copy/Notes.md",
                "Templates/Application copy.md"
            ]
        );
    }

    #[test]
    fn a_second_page_from_the_same_template_gets_a_numbered_file_and_the_title_it_was_given() {
        let (_dir, mut vault) = template_fixture("tpl-twice");
        let target = into(
            super::CopyParent::Top,
            "Acme",
            true,
            serde_json::json!({"templateFor": null}),
        );
        for (id, path) in [(NEW, "Acme.md"), ("Cp4_x9Lm-0aBcD2e", "Acme 2.md")] {
            let out = vault.copy_page(&TPL.to_owned(), &id.to_owned(), &target, "app");
            assert_eq!(
                (out.outcome, out.path.as_str()),
                (Outcome::Applied, path),
                "{out:?}"
            );
        }
        assert_eq!(vault.index().state.pages["Cp4_x9Lm-0aBcD2e"].title, "Acme");
        assert!(
            text(&vault, "Acme 2.md").contains("title: Acme"),
            "{}",
            text(&vault, "Acme 2.md")
        );
    }

    #[test]
    fn saving_a_page_as_a_template_makes_the_templates_page_once() {
        let (_dir, mut vault) = fixture(
            "tpl-save",
            &[("Db.md", &db_text()), ("Plain.md", "plain {{title}}\n")],
        );
        let plain = id_at(&vault, "Plain.md");
        let target = into(
            super::CopyParent::Templates,
            "Plain",
            false,
            serde_json::json!({"templateFor": DB}),
        );
        let out = vault.copy_page(&plain, &NEW.to_owned(), &target, "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, "Templates/Plain.md");
        let templates = text(&vault, "Templates.md");
        assert!(templates.contains("kind: templates"), "{templates}");
        let pages = &vault.index().state.pages;
        let templates_id = basa_core::templates::find_templates_page(&vault.index().state)
            .expect("Templates page")
            .id
            .clone();
        // the page made and the copy are both reported
        assert!(
            out.revisions.contains_key(&templates_id) && out.revisions.contains_key(NEW),
            "{:?}",
            out.revisions
        );
        assert_eq!(pages[NEW].parent_id.as_deref(), Some(templates_id.as_str()));
        assert_eq!(
            pages[NEW].extra.get("templateFor"),
            Some(&serde_json::json!(DB))
        );
        // the body is copied as it is: a template keeps its placeholders
        assert!(text(&vault, "Templates/Plain.md").ends_with("plain {{title}}\n"));
        assert_eq!(text(&vault, "Plain.md"), "plain {{title}}\n");
        // the second save reuses the page
        let out = vault.copy_page(&plain, &"Cp4_x9Lm-0aBcD2e".to_owned(), &target, "app");
        assert_eq!(
            (out.outcome, out.path.as_str()),
            (Outcome::Applied, "Templates/Plain 2.md"),
            "{out:?}"
        );
        assert!(!out.revisions.contains_key(&templates_id));
        assert!(!exists(&vault, "Templates 2.md"));
    }

    #[test]
    fn a_page_called_templates_does_not_stop_the_templates_page_from_being_made() {
        let (_dir, mut vault) = fixture(
            "tpl-name",
            &[("Templates.md", "a notes page\n"), ("Plain.md", "p\n")],
        );
        let plain = id_at(&vault, "Plain.md");
        let target = into(
            super::CopyParent::Templates,
            "Plain",
            false,
            serde_json::json!({}),
        );
        let out = vault.copy_page(&plain, &NEW.to_owned(), &target, "app");
        assert_eq!(
            (out.outcome, out.path.as_str()),
            (Outcome::Applied, "Templates 2/Plain.md"),
            "{out:?}"
        );
        assert_eq!(text(&vault, "Templates.md"), "a notes page\n");
        let templates = basa_core::templates::find_templates_page(&vault.index().state)
            .expect("Templates page");
        assert_eq!(
            (templates.path.as_str(), templates.title.as_str()),
            ("Templates 2.md", "Templates")
        );
    }

    #[test]
    fn an_empty_template_of_a_database_is_made_under_the_templates_page() {
        let (_dir, mut vault) = fixture("tpl-new", &[("Db.md", &db_text()), ("Plain.md", "p\n")]);
        let out = vault.create_template(&NEW.to_owned(), "Interview", &DB.to_owned(), "app");
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert_eq!(out.path, "Templates/Interview.md");
        assert_eq!(out.revisions.len(), 2, "{:?}", out.revisions);
        let page = &vault.index().state.pages[NEW];
        assert_eq!(
            (page.title.as_str(), page.extra.get("templateFor")),
            ("Interview", Some(&serde_json::json!(DB)))
        );
        let before = tree(&vault, "");
        let plain = id_at(&vault, "Plain.md");
        for (id, database, code) in [
            (NEW, DB.to_owned(), RejectCode::Exists),
            ("Cp4_x9Lm-0aBcD2e", "nope".to_owned(), RejectCode::Invalid),
            ("Cp4_x9Lm-0aBcD2e", plain, RejectCode::Invalid),
            ("bad id", DB.to_owned(), RejectCode::Invalid),
        ] {
            let out = vault.create_template(&id.to_owned(), "x", &database, "app");
            assert_eq!(
                (out.outcome, out.code),
                (Outcome::Rejected, Some(code)),
                "{database}: {out:?}"
            );
            assert_eq!(tree(&vault, ""), before);
        }
        // a second template gets a numbered name and no second Templates page
        let out = vault.create_template(
            &"Cp4_x9Lm-0aBcD2e".to_owned(),
            "Interview",
            &DB.to_owned(),
            "app",
        );
        assert_eq!(
            (out.outcome, out.path.as_str()),
            (Outcome::Applied, "Templates/Interview 2.md"),
            "{out:?}"
        );
    }

    #[test]
    fn a_copy_into_a_bad_parent_is_refused_and_changes_nothing() {
        let (_dir, mut vault) = subtree_fixture("tpl-bad-parent");
        let before = tree(&vault, "");
        let orig = ORIG.to_owned();
        for (parent, why) in [
            (super::CopyParent::Page(ORIG.into()), "the page itself"),
            (super::CopyParent::Page(CHILD.into()), "its own subpage"),
            (super::CopyParent::Page(GRAND.into()), "a deeper subpage"),
            (super::CopyParent::Page("nope".into()), "an unknown page"),
        ] {
            let out = vault.copy_page(
                &orig,
                &NEW.to_owned(),
                &into(parent, "X", true, serde_json::json!({})),
                "app",
            );
            assert_eq!(out.outcome, Outcome::Rejected, "{why}: {out:?}");
            assert_eq!(tree(&vault, ""), before, "{why}");
        }
    }

    const PROJ: &str = "Pj3_x9Lm-0aBcD2e";
    const EDIT: &str = "Ee3_x9Lm-0aBcD2e";
    const PUBLISH: &str = "Pp3_x9Lm-0aBcD2e";
    const BRAND: &str = "Bg3_x9Lm-0aBcD2e";
    const VIDEOS: &str = "Vv3_x9Lm-0aBcD2e";
    const SHORTS: &str = "Ss3_x9Lm-0aBcD2e";
    const SERIES: &str = "Sr3_x9Lm-0aBcD2e";

    /// The imported "Project Template": a root page and two subpages that link to each other and to a page
    /// outside the template, by bare name, by path, as an embed and as a Markdown link. Instances go two
    /// levels deep, three levels deep and to the top level, where `[[Editing Checklist]]` is closest to the
    /// root and so would win that bare name for every other page.
    fn project_fixture(label: &str) -> (crate::paths::test_support::TempDir, Vault) {
        let files: Vec<(&str, String)> = vec![
            (
                "Templates.md",
                format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
            ),
            (
                "Templates/Project.md",
                with_id(
                    PROJ,
                    "Plan: [[Editing Checklist]] then [[Publishing Checklist]], by path [[Templates/Project/Publishing Checklist]], \
                     embedded ![[Editing Checklist]], Markdown [m](<Project/Editing Checklist.md>); \
                     outside [[Brand Guide]] and [b](<../Brand Guide.md>)\n",
                ),
            ),
            (
                "Templates/Project/Editing Checklist.md",
                with_id(
                    EDIT,
                    "- [ ] cut\n\nNext: [[Publishing Checklist]]; back to [[Project]]; guide [[Brand Guide]]\n",
                ),
            ),
            (
                "Templates/Project/Publishing Checklist.md",
                with_id(PUBLISH, "Back: [[Editing Checklist]] and [[Project]]\n"),
            ),
            ("Brand Guide.md", with_id(BRAND, "Brand.\n")),
            ("Videos.md", with_id(VIDEOS, "")),
            ("Shorts.md", with_id(SHORTS, "")),
            ("Shorts/Series.md", with_id(SERIES, "")),
        ];
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        fixture(label, &refs)
    }

    /// The pages the page at `from` links to, by the vault's link index, are the pages at `to`, in order.
    fn assert_links(vault: &Vault, from: &str, to: &[&str]) {
        let doc = serde_json::to_value(&vault.index().state.docs[&id_at(vault, from)]).unwrap();
        let mut got = Vec::new();
        link_targets(&doc, &mut got);
        let want: Vec<String> = to
            .iter()
            .map(|path| format!("page:{}", id_at(vault, path)))
            .collect();
        assert_eq!(got, want, "the links of {from}");
    }

    /// The root page at `root` and its two subpages in `sub` link to each other and to the outside page.
    fn assert_project_family(vault: &Vault, root: &str, sub: &str) {
        let (edit, publish) = (
            format!("{sub}/Editing Checklist.md"),
            format!("{sub}/Publishing Checklist.md"),
        );
        let brand = "Brand Guide.md";
        assert_links(
            vault,
            root,
            &[&edit, &publish, &publish, &edit, &edit, brand, brand],
        );
        assert_links(vault, &edit, &[&publish, root, brand]);
        assert_links(vault, &publish, &[&edit, root]);
    }

    #[test]
    fn every_instance_of_a_template_links_to_its_own_subpages_and_the_outside_link_stays() {
        let (dir, mut vault) = project_fixture("tpl-links");
        assert_project_family(&vault, "Templates/Project.md", "Templates/Project");
        let outside = text(&vault, "Brand Guide.md");

        let mut made: Vec<(&str, &str)> = Vec::new();
        for (parent, title, root, sub, id) in [
            (
                super::CopyParent::Page(VIDEOS.into()),
                "Video 1",
                "Videos/Video 1.md",
                "Videos/Video 1",
                NEW,
            ),
            (
                super::CopyParent::Page(SERIES.into()),
                "Short 1",
                "Shorts/Series/Short 1.md",
                "Shorts/Series/Short 1",
                "Cp4_x9Lm-0aBcD2e",
            ),
            // at the top level, closest to the root of all: its pages win every bare name that is not a path
            (
                super::CopyParent::Top,
                "Short 2",
                "Short 2.md",
                "Short 2",
                "Cp5_x9Lm-0aBcD2e",
            ),
        ] {
            let target = into(
                parent,
                title,
                true,
                serde_json::json!({"templateFor": null}),
            );
            let out = vault.copy_page(&PROJ.to_owned(), &id.to_owned(), &target, "app");
            assert_eq!(
                (out.outcome, out.path.as_str()),
                (Outcome::Applied, root),
                "{out:?}"
            );
            made.push((root, sub));
        }

        // Each instance's links name its own copies, whichever instance was made last; so do the template's.
        for (root, sub) in &made {
            assert_project_family(&vault, root, sub);
            assert_ne!(id_at(&vault, root), PROJ);
            assert_ne!(id_at(&vault, &format!("{sub}/Editing Checklist.md")), EDIT);
        }
        assert_project_family(&vault, "Templates/Project.md", "Templates/Project");
        // the outside page is not touched
        assert_eq!(text(&vault, "Brand Guide.md"), outside);
        assert_eq!(duplicate_id_reports(&vault), 0);
        // what a restart reads from the files is what the link index said after each copy
        let reopened = open(&dir);
        for (root, sub) in &made {
            assert_project_family(&reopened, root, sub);
        }
        assert_project_family(&reopened, "Templates/Project.md", "Templates/Project");
    }

    #[test]
    fn a_page_saved_as_a_template_links_to_the_templates_own_subpages() {
        let files: Vec<(&str, String)> = vec![
            (
                "Source.md",
                with_id(
                    "So3_x9Lm-0aBcD2e",
                    "Start [[Sub A]] and [[Sub B]], [m](<Source/Sub B.md>), outside [[Brand Guide]]\n",
                ),
            ),
            (
                "Source/Sub A.md",
                with_id(
                    "Sa3_x9Lm-0aBcD2e",
                    "Next [[Sub B]], up [[Source]], outside [[Brand Guide]]\n",
                ),
            ),
            (
                "Source/Sub B.md",
                with_id("Sb3_x9Lm-0aBcD2e", "Back [[Sub A]]\n"),
            ),
            ("Brand Guide.md", with_id(BRAND, "Brand.\n")),
        ];
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let (_dir, mut vault) = fixture("tpl-save-links", &refs);
        let target = into(
            super::CopyParent::Templates,
            "Saved",
            false,
            serde_json::json!({"templateFor": null}),
        );
        let out = vault.copy_page(
            &"So3_x9Lm-0aBcD2e".to_owned(),
            &NEW.to_owned(),
            &target,
            "app",
        );
        assert_eq!(
            (out.outcome, out.path.as_str()),
            (Outcome::Applied, "Templates/Saved.md"),
            "{out:?}"
        );

        let brand = "Brand Guide.md";
        for (root, sub) in [
            ("Source.md", "Source"),
            ("Templates/Saved.md", "Templates/Saved"),
        ] {
            let (a, b) = (format!("{sub}/Sub A.md"), format!("{sub}/Sub B.md"));
            assert_links(&vault, root, &[&a, &b, &b, brand]);
            assert_links(&vault, &a, &[&b, root, brand]);
            assert_links(&vault, &b, &[&a]);
        }
        assert_ne!(
            id_at(&vault, "Templates/Saved/Sub A.md"),
            "Sa3_x9Lm-0aBcD2e"
        );
    }
}
