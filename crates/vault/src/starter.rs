//! `Vault::create_from_folder`: a starter (the files of a folder of the app, `basa_core::starter`) is copied into
//! the vault as one operation under the vault lock; it is `Vault::copy_page`
//! for pages that are not in the vault yet.
//!
//! Steps, all under one `LockGuard`:
//!
//! 1. Refuse before anything changes: a bad writer or id, an id the index has, a parent that is gone, in the trash
//!    or a canvas.
//! 2. Name the root `<title>.md` in the parent's folder (a numeric suffix when the name is taken); its rows and
//!    subpages keep their paths below the root's new folder. Draw an id for every other page.
//! 3. Fill the pages that are not templates (`{{date+N}}` days from today, then `{{title}}`, `{{date}}`, `{{time}}`)
//!    and give every copy its `id:`, no `favorite:` and no `order:` (the root's `order:` is KEY-10's, when its sibling
//!    set is keyed). A template keeps its placeholders: they are filled when a row is made from it. Its
//!    `templateFor` is the id of the copy of the database it names.
//! 4. Write the root, then its rows and subpages, then the templates under the Templates page (made when the
//!    vault has none), each as an ordinary creation write. A failed write removes the files already made.
//! 5. Rewrite the links between the starter's pages as `Vault::copy_page` does for `CopyTarget::Into`: a link
//!    names the copy of the page it named in the starter (`Before::remapped`), by path when its bare name
//!    would be ambiguous. Links are read against the starter, not the vault, so a page of the vault that has the
//!    same name changes nothing.

use crate::duplicate::{
    CopyParent, Keys, ensure_templates_page, onto_page, plan_keys, resolve_parent, undo_files,
};
use crate::lock::LockGuard;
use crate::move_page::{Captured, acquire, apply_key_writes, free_name, relink_bytes};
use crate::rename::{Linking, applied, merge_warnings, push_warning, write_page};
use crate::session::{RenameOutcome, Vault};
use basa_core::commands::normalize_title;
use basa_core::envelope::{self, LIMITS};
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::model::PageId;
use basa_core::ops::{Change, Outcome, RejectCode, Revision, Snapshot, WriteOutcome, WriteRequest};
use basa_core::page_file::is_valid_id;
use basa_core::relink;
use basa_core::starter::{
    Part, Starter, StarterPage, StarterResolver, TEMPLATES_DIR, expand_day_offsets,
};
use basa_core::templates::{TemplateValues, fill_bytes};
use basa_core::vault_paths::{basename, dirname, join_path, safe_file_name, strip_extension};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The longest file name the filesystems under a vault take, in bytes (as `rename`).
const MAX_NAME_BYTES: usize = 255;

/// Where the root of a starter goes.
#[derive(Clone, Copy)]
enum Place<'a> {
    /// A new page `new_id`, last under the parent (`None`: the top level).
    New(Option<&'a PageId>),
    /// The existing empty page `new_id`, which keeps its file, its id and its place (`apply_from_folder`).
    Onto,
}

pub(crate) fn create_from_folder(
    vault: &mut Vault,
    new_id: &PageId,
    parent: Option<&PageId>,
    title: &str,
    values: &TemplateValues,
    starter: &Starter,
    writer: &str,
) -> RenameOutcome {
    run(
        vault,
        new_id,
        Place::New(parent),
        title,
        values,
        starter,
        writer,
    )
}

/// `Vault::apply_from_folder`: the starter fills the empty page `id` instead of making a new one. Its rows and
/// subpages go below the page, its templates under the Templates page, and the page itself is written last, so
/// a failure before that leaves it as it was.
pub(crate) fn apply_from_folder(
    vault: &mut Vault,
    id: &PageId,
    title: &str,
    values: &TemplateValues,
    starter: &Starter,
    writer: &str,
) -> RenameOutcome {
    run(vault, id, Place::Onto, title, values, starter, writer)
}

fn run(
    vault: &mut Vault,
    new_id: &PageId,
    place: Place<'_>,
    title: &str,
    values: &TemplateValues,
    starter: &Starter,
    writer: &str,
) -> RenameOutcome {
    let guard = match acquire(vault) {
        Ok(guard) => guard,
        Err((code, message)) => return RenameOutcome::rejected("", code, message),
    };
    // Planned against the vault as it is on disk now, not as the last scan saw it.
    vault.refresh(&[], &[]);
    let (outcome, changed) = locked(vault, &guard, new_id, place, title, values, starter, writer);
    drop(guard);
    if changed {
        vault.refresh(&[], &[]);
    }
    outcome
}

/// One page of the starter as it was written.
struct Written {
    /// The page's path in the starter.
    source: String,
    id: PageId,
    path: String,
    bytes: Vec<u8>,
    revision: Revision,
}

fn refuse(code: RejectCode, message: impl Into<String>) -> (RenameOutcome, bool) {
    (RenameOutcome::rejected("", code, message), false)
}

/// The directories of `path` that are below `base` (`base` itself when `include_base`), parents first.
fn dirs_below(path: &str, base: &str, include_base: bool) -> Vec<String> {
    let mut dirs = Vec::new();
    let mut dir = dirname(path);
    while dir.len() > base.len() && dir.starts_with(base) {
        dirs.push(dir.to_owned());
        dir = dirname(dir);
    }
    if include_base && !base.is_empty() {
        dirs.push(base.to_owned());
    }
    dirs.reverse();
    dirs
}

#[allow(clippy::too_many_arguments)]
fn locked(
    vault: &mut Vault,
    guard: &LockGuard,
    new_id: &PageId,
    place: Place<'_>,
    title: &str,
    values: &TemplateValues,
    starter: &Starter,
    writer: &str,
) -> (RenameOutcome, bool) {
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
    let display = normalize_title(title);
    // The root's file, its folder, its name and its sibling keys.
    let (onto, folder, name, new_root, keys) = match place {
        Place::Onto => match onto_page(vault, new_id) {
            Ok(onto) => {
                let root = strip_extension(&onto.path).to_owned();
                let keys = Keys {
                    copy: onto.order_key.clone(),
                    others: Vec::new(),
                };
                let folder = dirname(&onto.path).to_owned();
                (Some(onto), folder, basename(&root).to_owned(), root, keys)
            }
            Err((code, message)) => return refuse(code, message),
        },
        Place::New(parent) => {
            if vault.index.state.pages.contains_key(new_id) {
                return refuse(
                    RejectCode::Exists,
                    format!("a page has the id {new_id} already"),
                );
            }
            let target = parent.map_or(CopyParent::Top, |parent| CopyParent::Page(parent.clone()));
            let resolved = match resolve_parent(vault, guard, writer, new_id, &target) {
                Ok(resolved) => resolved,
                Err((code, message)) => return refuse(code, message),
            };
            let name = match free_name(vault, &resolved.folder, &safe_file_name(&display, 120)) {
                Ok(name) => name,
                Err(error) => return refuse(RejectCode::Io, error.to_string()),
            };
            if name.len() + ".md".len() > MAX_NAME_BYTES {
                return refuse(
                    RejectCode::Invalid,
                    format!("the file name would be over {MAX_NAME_BYTES} bytes"),
                );
            }
            let new_root = join_path(&[&resolved.folder, &name]);
            let keys = match plan_keys(vault, new_id, resolved.id.as_ref(), new_id) {
                Ok(keys) => keys,
                Err((code, message)) => return refuse(code, message),
            };
            (None, resolved.folder, name, new_root, keys)
        }
    };

    // An id for every page: the caller's for the root.
    let mut ids: BTreeMap<String, PageId> = BTreeMap::new();
    let mut used: BTreeSet<PageId> = BTreeSet::from([new_id.clone()]);
    for page in &starter.pages {
        let id = if page.part == Part::Root {
            new_id.clone()
        } else {
            loop {
                let fresh = vault.next_page_id();
                if used.insert(fresh.clone()) {
                    break fresh;
                }
            }
        };
        ids.insert(page.path.clone(), id);
    }

    let mut written: Vec<Written> = Vec::new();
    // Files this call made, for `undo_files`, and the folders it may have made.
    let mut made: Vec<(String, Revision)> = Vec::new();
    let mut folders: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut revisions: BTreeMap<PageId, Revision> = BTreeMap::new();
    let mut templates_folder: Option<String> = None;
    // The name each top-level template got: its file stem to the name in the Templates folder.
    let mut template_names: BTreeMap<String, String> = BTreeMap::new();

    // The root is first in the starter; a page that is filled is written last, so a failure before that leaves it as it was.
    let mut writing: Vec<&StarterPage> = starter.pages.iter().collect();
    if onto.is_some() {
        writing.rotate_left(1);
    }
    for page in writing {
        let id = ids[&page.path].clone();
        let (path, set) = match page.part {
            Part::Root => {
                let mut set = Map::new();
                set.insert(
                    "title".into(),
                    if display == name {
                        Value::Null
                    } else {
                        Value::String(display.clone())
                    },
                );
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
                (format!("{new_root}.md"), set)
            }
            Part::Below => {
                let below = page
                    .path
                    .strip_prefix(&format!("{}/", starter.root_stem))
                    .unwrap_or(&page.path);
                (join_path(&[&new_root, below]), Map::new())
            }
            Part::Template => {
                if templates_folder.is_none() {
                    let (templates_id, made_page) =
                        match ensure_templates_page(vault, guard, writer) {
                            Ok(found) => found,
                            Err((code, message)) => {
                                return rolled_back(
                                    vault, guard, writer, &made, &folders, code, message,
                                );
                            }
                        };
                    let Some(folder) = vault
                        .index
                        .layout
                        .get(&templates_id)
                        .map(|placement| placement.folder.clone())
                    else {
                        return rolled_back(
                            vault,
                            guard,
                            writer,
                            &made,
                            &folders,
                            RejectCode::Internal,
                            format!("page {templates_id} has no folder"),
                        );
                    };
                    if let Some(revision) = made_page {
                        if let Some(meta) = vault.index.state.pages.get(&templates_id) {
                            made.push((meta.path.clone(), revision.clone()));
                        }
                        revisions.insert(templates_id, revision);
                    }
                    templates_folder = Some(folder);
                }
                let folder = templates_folder.clone().unwrap_or_default();
                let below = page
                    .path
                    .strip_prefix(&format!("{TEMPLATES_DIR}/"))
                    .unwrap_or(&page.path);
                let (first, rest) = below
                    .split_once('/')
                    .map_or((below, None), |(first, rest)| (first, Some(rest)));
                let stem = strip_extension(first).to_owned();
                if !template_names.contains_key(&stem) {
                    let named = match free_name(vault, &folder, &safe_file_name(&stem, 120)) {
                        Ok(named) => named,
                        Err(error) => {
                            return rolled_back(
                                vault,
                                guard,
                                writer,
                                &made,
                                &folders,
                                RejectCode::Io,
                                error.to_string(),
                            );
                        }
                    };
                    template_names.insert(stem.clone(), named);
                }
                let named = &template_names[&stem];
                let mut set = Map::new();
                if let Some(database) = &page.template_for {
                    set.insert("templateFor".into(), Value::String(ids[database].clone()));
                }
                let path = match rest {
                    // a top-level template keeps its own title when the file name had to change
                    None => {
                        let own = page.title.clone().unwrap_or_else(|| stem.clone());
                        set.insert(
                            "title".into(),
                            if normalize_title(&own) == *named {
                                Value::Null
                            } else {
                                Value::String(own)
                            },
                        );
                        format!("{}.md", join_path(&[&folder, named]))
                    }
                    Some(rest) => join_path(&[&folder, named, rest]),
                };
                (path, set)
            }
        };
        let bytes = page_bytes(page, &id, values, starter.literal, set);
        let (bytes, for_relink) = if starter.literal {
            (bytes, None)
        } else {
            (bytes.clone(), Some(bytes))
        };
        let request = WriteRequest {
            path: path.clone(),
            base: onto
                .as_ref()
                .filter(|_| page.part == Part::Root)
                .map(|onto| onto.revision.clone()),
            change: Change::Replace { bytes },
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
        if let (true, Some(revision)) = (applied(&done.outcome), done.outcome.revision) {
            made.push((path.clone(), revision.clone()));
            if page.part == Part::Template {
                folders.extend(dirs_below(
                    &path,
                    templates_folder.as_deref().unwrap_or(""),
                    false,
                ));
            } else {
                folders.extend(dirs_below(&path, &folder, false));
            }
            revisions.insert(id.clone(), revision.clone());
            if let Some(bytes) = for_relink {
                written.push(Written {
                    source: page.path.clone(),
                    id,
                    path,
                    bytes,
                    revision,
                });
            }
        } else {
            let message = done
                .outcome
                .message
                .unwrap_or_else(|| format!("{path} was not created"));
            let code = done.outcome.code.unwrap_or(RejectCode::Io);
            return rolled_back(vault, guard, writer, &made, &folders, code, message);
        }
    }
    vault.refresh(&[], &[]);

    // Step 5: the links between the pages of the starter.
    let copies: BTreeMap<PageId, PageId> = ids
        .iter()
        .map(|(source, id)| (source.clone(), id.clone()))
        .collect();
    let mut repairs: Vec<Linking> = Vec::new();
    let mut failed: Vec<WriteOutcome> = Vec::new();
    let relation_resolver = basa_core::relation::Resolver::new(&vault.index.state);
    for page in &written {
        let resolver = StarterResolver::new(starter, dirname(&page.source));
        let parsed = envelope::parse_page(&page.bytes, &resolver, LIMITS);
        if parsed.read_only.is_some() {
            continue;
        }
        let before = match relink::capture(&parsed, &page.bytes, &resolver, None) {
            Ok(before) => before,
            Err(error) => {
                failed.push(WriteOutcome::rejected(
                    &page.path,
                    RejectCode::Internal,
                    error.to_string(),
                ));
                continue;
            }
        };
        if before.pages().next().is_none() {
            continue;
        }
        let captured = Captured {
            id: page.id.clone(),
            bytes: page.bytes.clone(),
            revision: page.revision.clone(),
            before: before.remapped(&copies),
        };
        match relink_bytes(vault, &captured, &page.path, &relation_resolver) {
            Ok(Some(bytes)) => repairs.push(Linking {
                id: page.id.clone(),
                path: page.path.clone(),
                base: page.revision.clone(),
                bytes,
            }),
            Ok(None) => {}
            Err(message) => failed.push(WriteOutcome::rejected(
                &page.path,
                RejectCode::Internal,
                message,
            )),
        }
    }
    repairs.sort_by(|a, b| a.path.cmp(&b.path));
    let mut retargeted = Vec::new();
    for write in &repairs {
        let done = write_page(vault, guard, writer, write);
        merge_warnings(&mut warnings, &done.outcome.warnings);
        if applied(&done.outcome) {
            if let Some(revision) = &done.outcome.revision {
                revisions.insert(write.id.clone(), revision.clone());
            }
        } else {
            push_warning(&mut warnings, "retarget");
            retargeted.push(done.outcome);
        }
    }
    for outcome in failed {
        push_warning(&mut warnings, "retarget");
        retargeted.push(outcome);
    }
    apply_key_writes(
        vault,
        guard,
        writer,
        &keys.others,
        &mut revisions,
        &mut warnings,
    );
    let outcome = RenameOutcome {
        outcome: Outcome::Applied,
        path: format!("{new_root}.md"),
        revisions,
        retargeted,
        code: None,
        message: None,
        warnings,
    };
    (outcome, true)
}

/// The refusal of a write that failed after others succeeded: the files made so far are removed.
fn rolled_back(
    vault: &mut Vault,
    guard: &LockGuard,
    writer: &str,
    made: &[(String, Revision)],
    folders: &[String],
    code: RejectCode,
    message: String,
) -> (RenameOutcome, bool) {
    let undone = undo_files(vault, guard, writer, made, folders);
    let message = if undone {
        message
    } else {
        format!("{message}; the pages made so far could not all be removed")
    };
    (RenameOutcome::rejected("", code, message), true)
}

/// The bytes of a page of the starter as it is written: a page that is not a template is filled (unless the starter is
/// `literal`), every page gets its id and no `favorite:`, and `set` says the rest.
fn page_bytes(
    page: &StarterPage,
    id: &PageId,
    values: &TemplateValues,
    literal: bool,
    mut set: Map<String, Value>,
) -> Vec<u8> {
    let source = if page.part == Part::Template || literal {
        page.text.clone().into_bytes()
    } else {
        fill_bytes(
            expand_day_offsets(&page.text, values.date.date).as_bytes(),
            values,
        )
    };
    let mut head = Map::new();
    head.insert("id".into(), Value::String(id.clone()));
    head.insert("favorite".into(), Value::Null);
    head.insert("hideTasks".into(), Value::Null);
    if !set.contains_key("order") {
        head.insert("order".into(), Value::Null);
    }
    head.append(&mut set);
    // a database page that stores its id names itself by it in its self-relations; the copy has a new one
    let stored = basa_core::frontmatter::split_frontmatter(&String::from_utf8_lossy(&source))
        .data
        .and_then(|data| data.get("id").and_then(Value::as_str).map(str::to_owned));
    if let Some(stored) = stored {
        head.extend(basa_core::retarget::database_self_relations(
            &source, &stored, id,
        ));
    }
    patch_frontmatter(&source, &head).bytes
}
