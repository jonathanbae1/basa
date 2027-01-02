//! Editor command wire format and pure planning/overlay.
//!
//! Plans carry the caller's revision, not a hash of the bytes used for validation.
//! Only the host can settle a plan; the overlay predicts metadata alone.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::database::row_ids;
use crate::envelope::{LIMITS, Page, parse_page};
use crate::markdown::{NoResolver, Resolver};
use crate::model::{DatabaseDef, PageId, PageKind, PageMeta, PropType, PropValue, WorkspaceState};
use crate::ops::{Change, RejectCode, Rejection, Revision, Snapshot, WriteRequest};
use crate::page_file::{is_valid_id, managed_frontmatter, render_page_text, write_property};
use crate::reorder::{KeyWrite, ReorderError, SiblingKey, plan_reorder};
use crate::report::ReadOnlyReason;
use crate::starter::{Starter, StarterFile};
use crate::template_commands::RunDue;
use crate::templates::TemplateValues;
use crate::tree::{Pages, children_of, effective_parent};
use crate::vault_paths::{
    basename, dirname, is_page_file, join_path, safe_file_name, strip_extension,
};

use crate::{field_commands, mention_commands, template_commands, trash_commands, tree_commands};

type Properties = BTreeMap<String, PropValue>;
type Extra = Map<String, Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CreateKind {
    Page,
    Database,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum Command {
    #[serde(rename = "page.create")]
    PageCreate {
        id: PageId,
        parent_id: Option<PageId>,
        now: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        kind: Option<CreateKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        database: Option<DatabaseDef>,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        properties: Option<Properties>,
    },
    #[serde(rename = "page.rename")]
    PageRename { id: PageId, title: String, now: f64 },
    /// Updates the supplied IDs without removing unlisted properties.
    #[serde(rename = "page.setProperties")]
    PageSetProperties {
        id: PageId,
        values: Properties,
        now: f64,
    },
    #[serde(rename = "page.setFields")]
    PageSetFields {
        id: PageId,
        #[serde(skip_serializing_if = "Option::is_none")]
        properties: Option<Properties>,
        #[serde(skip_serializing_if = "Option::is_none")]
        extra: Option<Extra>,
        now: f64,
    },
    #[serde(rename = "database.set")]
    DatabaseSet {
        id: PageId,
        database: DatabaseDef,
        now: f64,
    },
    #[serde(rename = "page.reorder")]
    PageReorder { id: PageId, new_index: usize },
    #[serde(rename = "page.setFolder")]
    PageSetFolder { id: PageId, folder: bool, now: f64 },
    #[serde(rename = "page.setIcon")]
    PageSetIcon {
        id: PageId,
        icon: Option<String>,
        now: f64,
    },
    #[serde(rename = "page.setCover")]
    PageSetCover {
        id: PageId,
        cover: Option<String>,
        now: f64,
    },
    #[serde(rename = "page.setFavorite")]
    PageSetFavorite {
        id: PageId,
        favorite: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    #[serde(rename = "page.setHideTasks")]
    PageSetHideTasks { id: PageId, hide: bool, now: f64 },
    #[serde(rename = "task.setChecked")]
    TaskSetChecked {
        page_id: PageId,
        index: usize,
        checked: bool,
        now: f64,
    },
    #[serde(rename = "task.setDue")]
    TaskSetDue {
        page_id: PageId,
        index: usize,
        #[serde(deserialize_with = "Deserialize::deserialize")]
        due: Option<String>,
        remind_at: Option<String>,
        now: f64,
    },
    #[serde(rename = "page.trash")]
    PageTrash { id: PageId, now: f64 },
    #[serde(rename = "page.restore")]
    PageRestore { id: PageId },
    #[serde(rename = "page.deleteForever")]
    PageDeleteForever { id: PageId },
    #[serde(rename = "trash.empty")]
    TrashEmpty,
    #[serde(rename = "page.move")]
    PageMove {
        id: PageId,
        parent_id: Option<PageId>,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
    },
    #[serde(rename = "page.duplicate")]
    PageDuplicate {
        id: PageId,
        new_id: PageId,
        now: f64,
    },
    #[serde(rename = "page.createFromTemplate")]
    PageCreateFromTemplate {
        id: PageId,
        template_id: PageId,
        parent_id: Option<PageId>,
        now: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tz_offset_minutes: Option<i32>,
    },
    #[serde(rename = "page.saveAsTemplate")]
    PageSaveAsTemplate {
        page_id: PageId,
        id: PageId,
        now: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        template_for: Option<PageId>,
    },
    #[serde(rename = "page.createTemplate")]
    PageCreateTemplate {
        id: PageId,
        template_for: PageId,
        now: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    #[serde(rename = "page.createFromFolder")]
    PageCreateFromFolder {
        id: PageId,
        parent_id: Option<PageId>,
        now: f64,
        files: Vec<StarterFile>,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tz_offset_minutes: Option<i32>,
        /// Copy the files as they are, without filling placeholders (`Starter::literal`).
        #[serde(skip_serializing_if = "Option::is_none")]
        literal: Option<bool>,
    },
    #[serde(rename = "page.applyTemplate")]
    PageApplyTemplate {
        id: PageId,
        #[serde(skip_serializing_if = "Option::is_none")]
        template_id: Option<PageId>,
        #[serde(skip_serializing_if = "Option::is_none")]
        folder_files: Option<Vec<StarterFile>>,
        now: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        tz_offset_minutes: Option<i32>,
    },
    /// Turns one occurrence of the title of `target_id` in `page_id` into a page link. `block`, `from` and `to` locate
    /// it as `links::unlinked_mentions` reports it: the top-level block and the character range in that block's
    /// plain text, which must still read `text`.
    #[serde(rename = "page.linkMention")]
    PageLinkMention {
        page_id: PageId,
        target_id: PageId,
        block: usize,
        from: usize,
        to: usize,
        text: String,
        now: f64,
    },
    #[serde(rename = "templates.runDue")]
    TemplatesRunDue {
        today: String,
        now: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        tz_offset_minutes: Option<i32>,
    },
}

impl Command {
    pub fn page_id(&self) -> Option<&PageId> {
        match self {
            Self::TrashEmpty | Self::TemplatesRunDue { .. } => None,
            Self::TaskSetChecked { page_id, .. }
            | Self::TaskSetDue { page_id, .. }
            | Self::PageLinkMention { page_id, .. } => Some(page_id),
            Self::PageCreate { id, .. }
            | Self::PageRename { id, .. }
            | Self::PageSetProperties { id, .. }
            | Self::PageSetFields { id, .. }
            | Self::DatabaseSet { id, .. }
            | Self::PageReorder { id, .. }
            | Self::PageSetFolder { id, .. }
            | Self::PageSetIcon { id, .. }
            | Self::PageSetCover { id, .. }
            | Self::PageSetFavorite { id, .. }
            | Self::PageSetHideTasks { id, .. }
            | Self::PageTrash { id, .. }
            | Self::PageRestore { id }
            | Self::PageDeleteForever { id }
            | Self::PageMove { id, .. }
            | Self::PageDuplicate { id, .. }
            | Self::PageCreateFromTemplate { id, .. }
            | Self::PageSaveAsTemplate { id, .. }
            | Self::PageCreateTemplate { id, .. }
            | Self::PageCreateFromFolder { id, .. }
            | Self::PageApplyTemplate { id, .. } => Some(id),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PageFile {
    pub path: String,
    pub revision: Revision,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct PageFiles {
    pub files: BTreeMap<PageId, PageFile>,
}

impl PageFiles {
    pub fn get(&self, id: &str) -> Option<&PageFile> {
        self.files.get(id)
    }
}

#[derive(Debug, PartialEq)]
pub enum Planned {
    Write(WriteRequest),
    Rename {
        id: PageId,
        title: String,
        from: String,
        to: String,
        retarget: Vec<WriteRequest>,
    },
    TrashFolder {
        id: PageId,
    },
    Restore {
        id: PageId,
    },
    DeleteForever {
        id: PageId,
    },
    EmptyTrash,
    Move {
        id: PageId,
        parent_id: Option<PageId>,
        index: Option<usize>,
    },
    Duplicate {
        id: PageId,
        new_id: PageId,
    },
    CreateFromTemplate {
        template_id: PageId,
        new_id: PageId,
        parent_id: Option<PageId>,
        title: String,
        values: TemplateValues,
    },
    SaveAsTemplate {
        id: PageId,
        new_id: PageId,
        title: String,
        template_for: Option<PageId>,
    },
    CreateTemplate {
        new_id: PageId,
        title: String,
        template_for: PageId,
    },
    CreateFromFolder {
        new_id: PageId,
        parent_id: Option<PageId>,
        title: String,
        values: TemplateValues,
        starter: Starter,
    },
    ApplyTemplate {
        id: PageId,
        template_id: PageId,
        title: String,
        values: TemplateValues,
    },
    ApplyFromFolder {
        id: PageId,
        title: String,
        values: TemplateValues,
        starter: Starter,
    },
    RunDue(Box<RunDue>),
}

pub(crate) fn invalid(reason: &str, message: impl Into<String>) -> Rejection {
    Rejection::new(RejectCode::Invalid, reason, message)
}

pub(crate) fn require_page<'a>(pages: &'a Pages, id: &str) -> Result<&'a PageMeta, Rejection> {
    pages
        .get(id)
        .ok_or_else(|| Rejection::new(RejectCode::NotFound, "not_found", "page not found"))
}

pub(crate) fn check_new_id(pages: &Pages, id: &str) -> Result<(), Rejection> {
    if !is_valid_id(id) {
        Err(invalid("invalid_id", "invalid page id"))
    } else if pages.contains_key(id) {
        Err(Rejection::new(
            RejectCode::Exists,
            "exists",
            "page id already exists",
        ))
    } else {
        Ok(())
    }
}

pub(crate) fn parse_writable(file: &PageFile) -> Result<Page, Rejection> {
    parse_writable_with(file, &NoResolver)
}

pub(crate) fn parse_writable_with(
    file: &PageFile,
    resolver: &dyn Resolver,
) -> Result<Page, Rejection> {
    let parsed = parse_page(&file.bytes, resolver, LIMITS);
    if let Some(reason) = parsed.read_only {
        let (code, message) = match reason {
            ReadOnlyReason::OverLimit => ("over_limit", "page is too large"),
            ReadOnlyReason::InvalidUtf8 => ("invalid_utf8", "page is not valid UTF-8"),
            ReadOnlyReason::FrontmatterError => ("frontmatter_error", "frontmatter is unreadable"),
            ReadOnlyReason::DepthLimit => ("depth_limit", "page is too deeply nested"),
            ReadOnlyReason::NodeLimit => ("node_limit", "page has too many nodes"),
            ReadOnlyReason::UnknownType => {
                ("unknown_type", "page contains an unsupported node or mark")
            }
        };
        return Err(Rejection::new(RejectCode::ReadOnly, code, message));
    }
    Ok(parsed)
}

pub(crate) fn require_file<'a>(files: &'a PageFiles, id: &str) -> Result<&'a PageFile, Rejection> {
    files
        .get(id)
        .ok_or_else(|| Rejection::new(RejectCode::NotFound, "not_found", "page file not found"))
}

fn request(path: String, base: Option<Revision>, change: Change) -> Planned {
    Planned::Write(WriteRequest {
        path,
        base,
        change,
        writer: String::from("app"),
        snapshot: Snapshot::IfDue,
        resolves: Vec::new(),
        on_conflict: crate::ops::OnConflict::default(),
        conflict_name: None,
        tag: None,
    })
}

pub(crate) fn write(file: &PageFile, change: Change) -> Planned {
    request(file.path.clone(), Some(file.revision.clone()), change)
}

pub(crate) fn patch(file: &PageFile, key: &str, value: Value) -> Planned {
    write(
        file,
        Change::FrontmatterPatch {
            set: Map::from_iter([(key.to_owned(), value)]),
        },
    )
}

pub fn normalize_title(title: &str) -> String {
    let trimmed = title.trim();
    let mut words = trimmed
        .split([' ', '\t', '\n', '\r'])
        .filter(|word| !word.is_empty());
    let mut result = String::with_capacity(trimmed.len());
    if let Some(first) = words.next() {
        result.push_str(first);
        for word in words {
            result.push(' ');
            result.push_str(word);
        }
    }
    result
}

pub(crate) fn folder_of(page: &PageMeta) -> &str {
    if is_page_file(&page.path) {
        strip_extension(&page.path)
    } else {
        &page.path
    }
}

pub(crate) fn free_path(pages: &Pages, folder: &str, title: &str) -> String {
    let stem = safe_file_name(title, 200);
    let folded_dir = folder.to_lowercase();
    let occupied: BTreeSet<_> = pages
        .values()
        .filter(|page| dirname(&page.path).to_lowercase() == folded_dir)
        .flat_map(|page| {
            let base = basename(&page.path).to_lowercase();
            [base.clone(), format!("{base}.md")]
        })
        .collect();
    let plain = format!("{stem}.md");
    if !occupied.contains(&plain.to_lowercase()) {
        return join_path(&[folder, &plain]);
    }
    for n in 2.. {
        let numbered = format!("{stem} {n}.md");
        if !occupied.contains(&numbered.to_lowercase()) {
            return join_path(&[folder, &numbered]);
        }
    }
    unreachable!()
}

fn rename_path(page: &PageMeta, title: &str) -> Result<String, Rejection> {
    let name = format!("{}.md", safe_file_name(title, 200));
    if name.len() > 255 {
        return Err(invalid(
            "invalid",
            "the title makes a file name over 255 bytes",
        ));
    }
    Ok(join_path(&[dirname(&page.path), &name]))
}

fn schema<'a>(pages: &'a Pages, page: &PageMeta) -> Option<&'a DatabaseDef> {
    pages.get(page.parent_id.as_ref()?)?.database.as_ref()
}

fn reject_managed<'a>(keys: impl IntoIterator<Item = &'a str>) -> Result<(), Rejection> {
    for key in keys {
        if ["id", "order", "favorite", "hideTasks"]
            .iter()
            .any(|name| key.eq_ignore_ascii_case(name))
        {
            return Err(
                invalid("managed_key", format!("{key} is managed by Basa")).with("name", key)
            );
        }
    }
    Ok(())
}

/// Only Basa writes an ID: a person's edit of a value is refused.
fn reject_assigned(database: Option<&DatabaseDef>, values: &Properties) -> Result<(), Rejection> {
    let assigned = database
        .into_iter()
        .flat_map(|db| &db.properties)
        .find(|prop| prop.kind == PropType::Id && values.contains_key(&prop.id));
    match assigned {
        Some(prop) => Err(invalid(
            "computed_property",
            format!("{} is assigned by Basa and cannot be set", prop.name),
        )
        .with("name", prop.name.as_str())),
        None => Ok(()),
    }
}

fn check_schema(database: &DatabaseDef) -> Result<(), Rejection> {
    reject_managed(database.properties.iter().map(|prop| prop.name.as_str()))
}

fn clear(value: &PropValue) -> bool {
    match value {
        PropValue::Null => true,
        PropValue::Text(text) => text.is_empty(),
        PropValue::List(items) => items.is_empty(),
        _ => false,
    }
}

/// Validation is shared by plan and overlay. Only the byte planner requires known property IDs.
fn check_properties(
    database: Option<&DatabaseDef>,
    values: &Properties,
    strict: bool,
) -> Result<(), Rejection> {
    for (id, value) in values {
        let Some(property) =
            database.and_then(|db| db.properties.iter().find(|prop| prop.id == *id))
        else {
            if strict {
                return Err(invalid(
                    "unknown_property",
                    "property is not in the parent database",
                ));
            }
            continue;
        };
        let name = property.name.as_str();
        if property.is_computed() {
            return Err(invalid(
                "computed_property",
                format!("{name} is computed and has no stored value"),
            )
            .with("name", name));
        }
        if clear(value) {
            continue;
        }
        let options: &[String] = match (property.kind, value) {
            (PropType::Select, PropValue::Text(id)) => std::slice::from_ref(id),
            (PropType::MultiSelect, PropValue::List(ids)) => ids,
            (PropType::Number, PropValue::Number(_))
            | (PropType::Checkbox, PropValue::Bool(_))
            | (PropType::Date, PropValue::Text(_)) => continue,
            (
                PropType::Number
                | PropType::Checkbox
                | PropType::Select
                | PropType::MultiSelect
                | PropType::Date,
                _,
            ) => {
                return Err(
                    invalid("invalid_value", format!("{name} cannot hold {value:?}"))
                        .with("name", name),
                );
            }
            _ => continue,
        };
        for option_id in options {
            if !property
                .options
                .iter()
                .any(|option| &option.id == option_id)
            {
                return Err(invalid(
                    "unknown_option",
                    format!("{name} has no option {option_id:?}"),
                )
                .with("name", name)
                .with("value", option_id.as_str()));
            }
        }
    }
    Ok(())
}

fn create_meta(pages: &Pages, command: &Command, strict: bool) -> Result<PageMeta, Rejection> {
    let Command::PageCreate {
        id,
        parent_id,
        now,
        title,
        kind,
        database,
        index,
        properties,
    } = command
    else {
        unreachable!()
    };
    check_new_id(pages, id)?;
    let parent = parent_id
        .as_ref()
        .map(|id| require_page(pages, id))
        .transpose()?;
    let dir = parent.map_or("", |page| {
        if page.kind == PageKind::Canvas {
            strip_extension(&page.path)
        } else {
            folder_of(page)
        }
    });
    let title = normalize_title(title.as_deref().unwrap_or_default());
    let mut created = PageMeta::new(id.clone(), parent_id.clone(), free_path(pages, dir, &title));
    created.title = title;
    created.created_at = *now;
    created.updated_at = *now;
    created.order = index.unwrap_or_default() as f64;
    created.id_stored = true;
    if *kind == Some(CreateKind::Database) {
        let database = database.clone().unwrap_or_default();
        if strict {
            check_schema(&database)?;
        }
        created.kind = PageKind::Database;
        created.database = Some(database);
    }
    if let Some(values) = properties {
        check_properties(schema(pages, &created), values, strict)?;
        update_properties(&mut created.properties, values);
    }
    if let Some(database) = schema(pages, &created) {
        row_ids::assign(
            database,
            pages
                .values()
                .filter(|page| page.parent_id == created.parent_id),
            &mut created.properties,
        );
    }
    Ok(created)
}

fn update_properties(current: &mut Properties, values: &Properties) {
    for (id, value) in values {
        if clear(value) {
            current.remove(id);
        } else {
            current.insert(id.clone(), value.clone());
        }
    }
}

fn property_patch(
    page: &PageMeta,
    database: Option<&DatabaseDef>,
    values: &Properties,
    replace: bool,
) -> Result<Extra, Rejection> {
    check_properties(database, values, true)?;
    let mut set = Map::new();
    for prop in database.into_iter().flat_map(|db| &db.properties) {
        let value = values.get(&prop.id);
        if value.is_some()
            || (replace && !prop.is_computed() && page.properties.contains_key(&prop.id))
        {
            set.insert(
                prop.name.clone(),
                value
                    .filter(|val| !clear(val))
                    .and_then(|v| write_property(prop, Some(v)))
                    .unwrap_or(Value::Null),
            );
        }
    }
    Ok(set)
}

fn normalized_extra(extra: &Extra) -> Extra {
    crate::frontmatter::normalize_extra(&Value::Object(extra.clone()))
}

pub(crate) fn reorder_error(error: ReorderError) -> Rejection {
    let (code, reason) = match error {
        ReorderError::UnknownPage { .. } => (RejectCode::NotFound, "not_found"),
        ReorderError::IndexOutOfRange { .. } => (RejectCode::Invalid, "invalid_index"),
        ReorderError::ReadOnlyMoved { .. } => (RejectCode::ReadOnly, "read_only"),
        ReorderError::ReadOnlySibling { .. } => (RejectCode::ReadOnly, "read_only_sibling"),
        ReorderError::Internal { .. } => (RejectCode::Internal, "internal"),
    };
    Rejection::new(code, reason, error.to_string())
}

fn reorder(
    pages: &Pages,
    files: Option<&PageFiles>,
    id: &PageId,
    new_index: usize,
) -> Result<Vec<KeyWrite>, Rejection> {
    let page = require_page(pages, id)?;
    let siblings = children_of(
        pages,
        effective_parent(pages, page).map(String::as_str),
        false,
    )
    .into_iter()
    .filter(|page| !tree_commands::in_trash(pages, page))
    .map(|page| {
        let file = files.and_then(|files| files.get(&page.id));
        let (writable, stored) = match file.map(parse_writable) {
            Some(Ok(parsed)) => (
                true,
                parsed
                    .frontmatter
                    .as_ref()
                    .and_then(|head| head.get("order"))
                    .and_then(Value::as_str)
                    .is_some_and(crate::order_key::is_valid_key),
            ),
            Some(Err(_)) => (false, false),
            None => (true, files.is_none()),
        };
        SiblingKey {
            id: page.id.clone(),
            key: page.order_key.clone(),
            stored,
            writable,
            folder_only: file.is_none(),
        }
    })
    .collect::<Vec<_>>();
    plan_reorder(&siblings, id, new_index).map_err(reorder_error)
}

pub fn database_value(page: &PageMeta, database: &DatabaseDef) -> Value {
    let mut entry = PageMeta::new(page.id.clone(), None, String::new());
    entry.kind = PageKind::Database;
    entry.database = Some(database.clone());
    managed_frontmatter(&entry, "Untitled", None)
        .remove("database")
        .expect("database page has schema")
}

pub fn plan(
    state: &WorkspaceState,
    files: &PageFiles,
    command: &Command,
) -> Result<Vec<Planned>, Rejection> {
    if let Some(result) = template_commands::plan(state, files, command)
        .or_else(|| field_commands::plan(state, files, command))
        .or_else(|| mention_commands::plan(state, files, command))
        .or_else(|| tree_commands::plan(state, files, command))
        .or_else(|| trash_commands::plan(state, files, command))
    {
        return result;
    }
    let pages = &state.pages;
    if let Command::PageCreate { .. } = command {
        let page = create_meta(pages, command, true)?;
        let head = managed_frontmatter(
            &page,
            strip_extension(basename(&page.path)),
            schema(pages, &page),
        );
        let bytes = render_page_text(head, None, "").into_bytes();
        return Ok(vec![request(page.path, None, Change::Replace { bytes })]);
    }
    let id = command.page_id().expect("handled commands without a page");
    let page = require_page(pages, id)?;
    let step = match command {
        Command::PageRename { title, .. } => {
            let title = normalize_title(title);
            if title == page.title {
                return Ok(Vec::new());
            }
            let to = rename_path(page, &title)?;
            Planned::Rename {
                id: id.clone(),
                title,
                to,
                from: page.path.clone(),
                retarget: Vec::new(),
            }
        }
        Command::PageSetProperties { values, .. } => {
            let file = require_file(files, id)?;
            parse_writable(file)?;
            reject_assigned(schema(pages, page), values)?;
            let set = property_patch(page, schema(pages, page), values, false)?;
            write(file, Change::FrontmatterPatch { set })
        }
        Command::PageSetFields {
            properties, extra, ..
        } => {
            if let Some(extra) = extra {
                reject_managed(extra.keys().map(String::as_str))?;
            }
            let file = require_file(files, id)?;
            parse_writable(file)?;
            let mut set = match properties {
                Some(values) => property_patch(page, schema(pages, page), values, true)?,
                None => Map::new(),
            };
            if let Some(extra) = extra {
                let next = normalized_extra(extra);
                for key in page.extra.keys().filter(|key| !next.contains_key(*key)) {
                    set.insert(key.clone(), Value::Null);
                }
                set.extend(next);
            }
            write(file, Change::FrontmatterPatch { set })
        }
        Command::DatabaseSet { database, .. } => {
            if page.kind != PageKind::Database {
                return Err(invalid("not_database", "page is not a database"));
            }
            check_schema(database)?;
            let file = require_file(files, id)?;
            parse_writable(file)?;
            patch(file, "database", database_value(page, database))
        }
        Command::PageReorder { new_index, .. } => {
            return Ok(reorder(pages, Some(files), id, *new_index)?
                .into_iter()
                .map(|step| {
                    if step.create_folder_page {
                        let path = format!("{}.md", pages[&step.id].path);
                        let head = Map::from_iter([
                            ("order".into(), step.key.into()),
                            ("id".into(), step.id.into()),
                        ]);
                        request(
                            path,
                            None,
                            Change::Replace {
                                bytes: render_page_text(head, None, "").into_bytes(),
                            },
                        )
                    } else {
                        patch(
                            files.get(&step.id).expect("file-backed sibling"),
                            "order",
                            step.key.into(),
                        )
                    }
                })
                .collect());
        }
        _ => unreachable!("delegated command"),
    };
    Ok(vec![step])
}

fn reduce_one(pages: &mut Pages, command: &Command) -> Result<Vec<PageId>, Rejection> {
    if matches!(command, Command::TemplatesRunDue { .. }) {
        return Err(invalid("no_page", "the command names no page"));
    }
    if let Some(result) = template_commands::reduce(pages, command) {
        return result;
    }
    if let Some(result) = field_commands::reduce(pages, command) {
        return result;
    }
    if let Some(result) = mention_commands::reduce(pages, command) {
        return result;
    }
    if let Some(result) = tree_commands::reduce(pages, command) {
        return result;
    }
    if let Some(result) = trash_commands::reduce(pages, command) {
        return result;
    }
    let id = command.page_id().expect("handled commands without a page");
    if let Command::PageCreate { .. } = command {
        let page = create_meta(pages, command, false)?;
        pages.insert(id.clone(), page);
        return Ok(vec![id.clone()]);
    }
    let page = require_page(pages, id)?;
    match command {
        Command::PageRename { title, now, .. } => {
            let title = normalize_title(title);
            if title == page.title {
                return Ok(Vec::new());
            }
            let path = rename_path(page, &title)?;
            let page = pages.get_mut(id).unwrap();
            page.title = title;
            page.path = path;
            page.updated_at = *now;
        }
        Command::PageSetProperties { values, now, .. } => {
            reject_assigned(schema(pages, page), values)?;
            check_properties(schema(pages, page), values, false)?;
            let page = pages.get_mut(id).unwrap();
            update_properties(&mut page.properties, values);
            page.updated_at = *now;
        }
        Command::PageSetFields {
            properties,
            extra,
            now,
            ..
        } => {
            if let Some(extra) = extra {
                reject_managed(extra.keys().map(String::as_str))?;
            }
            if let Some(values) = properties {
                check_properties(schema(pages, page), values, false)?;
            }
            let page = pages.get_mut(id).unwrap();
            if let Some(values) = properties {
                page.properties.clear();
                update_properties(&mut page.properties, values);
            }
            if let Some(extra) = extra {
                page.extra = normalized_extra(extra);
            }
            page.updated_at = *now;
        }
        Command::DatabaseSet { database, now, .. } => {
            if page.kind != PageKind::Database {
                return Err(invalid("not_database", "page is not a database"));
            }
            check_schema(database)?;
            let page = pages.get_mut(id).unwrap();
            page.database = Some(database.clone());
            page.updated_at = *now;
        }
        Command::PageReorder { new_index, .. } => {
            return Ok(apply_keys(pages, reorder(pages, None, id, *new_index)?));
        }
        _ => unreachable!("delegated command"),
    }
    Ok(vec![id.clone()])
}

pub(crate) fn apply_keys(pages: &mut Pages, keys: Vec<KeyWrite>) -> Vec<PageId> {
    keys.into_iter()
        .map(|write| {
            pages.get_mut(&write.id).unwrap().order_key = Some(write.key);
            write.id
        })
        .collect()
}

pub fn reduce(
    pages: &Pages,
    commands: &[Command],
) -> Result<BTreeMap<PageId, Option<PageMeta>>, Rejection> {
    if commands.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut proposed = pages.clone();
    let mut touched = BTreeSet::new();
    for command in commands {
        touched.extend(reduce_one(&mut proposed, command)?);
    }
    Ok(touched
        .into_iter()
        .map(|id| {
            let page = proposed.remove(&id);
            (id, page)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bridge_command_tags_round_trip_and_address_the_right_page() {
        let examples = [
            (
                json!({"type":"page.create","id":"p","parentId":null,"now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"page.rename","id":"p","title":"Name","now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"page.setProperties","id":"p","values":{},"now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"page.setFields","id":"p","extra":{},"now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"database.set","id":"p","database":{"properties":[],"views":[]},"now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"page.reorder","id":"p","newIndex":2}),
                Some("p"),
            ),
            (
                json!({"type":"page.setIcon","id":"p","icon":null,"now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"page.setCover","id":"p","cover":"cover.png","now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"page.setFavorite","id":"p","favorite":true,"index":0}),
                Some("p"),
            ),
            (
                json!({"type":"page.setHideTasks","id":"p","hide":true,"now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"task.setChecked","pageId":"task-page","index":2,"checked":false,"now":0.0}),
                Some("task-page"),
            ),
            (json!({"type":"page.trash","id":"p","now":0.0}), Some("p")),
            (json!({"type":"page.restore","id":"p"}), Some("p")),
            (json!({"type":"page.deleteForever","id":"p"}), Some("p")),
            (json!({"type":"trash.empty"}), None),
            (
                json!({"type":"page.move","id":"p","parentId":null}),
                Some("p"),
            ),
            (
                json!({"type":"page.duplicate","id":"source","newId":"copy","now":0.0}),
                Some("source"),
            ),
            (
                json!({"type":"page.createFromTemplate","id":"p","templateId":"t","parentId":null,"now":0.0,"tzOffsetMinutes":60}),
                Some("p"),
            ),
            (
                json!({"type":"page.saveAsTemplate","pageId":"source","id":"copy","now":0.0}),
                Some("copy"),
            ),
            (
                json!({"type":"page.createTemplate","id":"p","templateFor":"db","now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"page.createFromFolder","id":"p","parentId":null,"files":[{"path":"P.md","text":"# Start"}],"now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"page.applyTemplate","id":"p","templateId":"t","now":0.0}),
                Some("p"),
            ),
            (
                json!({"type":"templates.runDue","today":"2026-12-07","now":0.0}),
                None,
            ),
        ];
        for (wire, id) in examples {
            let command: Command = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(command.page_id().map(String::as_str), id, "{wire}");
            assert_eq!(serde_json::to_value(command).unwrap(), wire);
        }
        let implicit: Command =
            serde_json::from_value(json!({"type":"page.create","id":"p","now":0.0,"title":null}))
                .unwrap();
        assert_eq!(
            serde_json::to_value(implicit).unwrap(),
            json!({"type":"page.create","id":"p","parentId":null,"now":0.0})
        );
        let implicit_icon: Command =
            serde_json::from_value(json!({"type":"page.setIcon","id":"p","now":0.0})).unwrap();
        assert_eq!(
            serde_json::to_value(implicit_icon).unwrap()["icon"],
            Value::Null
        );
        for bad in [
            json!({"type":"page.impossible"}),
            json!({"type":"page.reorder","id":"p","newIndex":-1}),
        ] {
            assert!(serde_json::from_value::<Command>(bad).is_err());
        }
    }

    #[test]
    fn create_and_rename_have_different_path_rules() {
        let page = PageMeta::new("existing".into(), None, "Old.md".into());
        let state = WorkspaceState {
            pages: Pages::from([(page.id.clone(), page)]),
            ..Default::default()
        };
        let files = PageFiles::default();
        for (title, path, bytes) in [
            ("", "Untitled.md", "---\nid: \"p\"\n---\n"),
            ("oLd", "oLd 2.md", "---\ntitle: oLd\nid: \"p\"\n---\n"),
            (
                "  New / title ",
                "New title.md",
                "---\ntitle: New / title\nid: \"p\"\n---\n",
            ),
        ] {
            let create = Command::PageCreate {
                id: "p".into(),
                title: Some(title.into()),
                now: 42.0,
                index: Some(100),
                parent_id: None,
                kind: None,
                database: None,
                properties: None,
            };
            let steps = plan(&state, &files, &create).unwrap();
            let [Planned::Write(write)] = steps.as_slice() else {
                panic!("{steps:?}");
            };
            assert_eq!(write.path, path);
            assert_eq!(write.base, None);
            assert_eq!(
                write.change,
                Change::Replace {
                    bytes: bytes.as_bytes().to_vec()
                }
            );
            let overlay = reduce(&state.pages, &[create]).unwrap();
            assert_eq!(overlay["p"].as_ref().unwrap().order, 100.0);
        }
        // a folder-only page at `Folder` owns the name `Folder.md` too
        let folder = PageMeta::new("folder".into(), None, "Folder".into());
        let with_folder = WorkspaceState {
            pages: Pages::from([(folder.id.clone(), folder)]),
            ..Default::default()
        };
        let create = Command::PageCreate {
            id: "p".into(),
            title: Some("Folder".into()),
            now: 42.0,
            index: None,
            parent_id: None,
            kind: None,
            database: None,
            properties: None,
        };
        let steps = plan(&with_folder, &files, &create).unwrap();
        let [Planned::Write(write)] = steps.as_slice() else {
            panic!("{steps:?}");
        };
        assert_eq!(write.path, "Folder 2.md");
        for (length, allowed) in [(84, true), (85, false)] {
            let rename = Command::PageRename {
                id: "existing".into(),
                title: "한".repeat(length),
                now: 42.0,
            };
            let result = plan(&state, &files, &rename);
            if allowed {
                let steps = result.unwrap();
                let [Planned::Rename { to, .. }] = steps.as_slice() else {
                    panic!("{steps:?}");
                };
                assert_eq!(to.len(), 255);
            } else {
                assert_eq!(result.unwrap_err().reason(), Some("invalid"));
            }
        }
    }

    #[test]
    fn row_field_validation_and_disk_option_names() {
        let mut db = PageMeta::new("db".into(), None, "Db.md".into());
        db.database = Some(serde_json::from_value(json!({"properties":[
            {"id":"made","name":"Made","type":"created"},
            {"id":"labels","name":"Labels","type":"multiSelect","options":[{"id":"known","name":"Known","color":"blue"}]}
        ],"views":[]})).unwrap());
        db.kind = PageKind::Database;
        let row = PageMeta::new("row".into(), Some("db".into()), "Db/Row.md".into());
        let state = WorkspaceState {
            pages: Pages::from([(db.id.clone(), db), (row.id.clone(), row)]),
            ..Default::default()
        };
        let files = PageFiles {
            files: BTreeMap::from([(
                "row".into(),
                PageFile {
                    path: "Db/Row.md".into(),
                    revision: "the-caller-base".into(),
                    bytes: b"Row\n".to_vec(),
                },
            )]),
        };
        let update = |values| -> Command {
            serde_json::from_value(
                json!({"type":"page.setProperties","id":"row","now":1,"values":values}),
            )
            .unwrap()
        };
        for (values, reason) in [
            (json!({"made":null}), "computed_property"),
            (json!({"labels":["unknown"]}), "unknown_option"),
            (json!({"labels":true}), "invalid_value"),
        ] {
            let command = update(values);
            assert_eq!(
                plan(&state, &files, &command).unwrap_err().reason(),
                Some(reason)
            );
            assert_eq!(
                reduce(&state.pages, &[command]).unwrap_err().reason(),
                Some(reason)
            );
        }
        for (value, stored) in [
            (json!(["known"]), json!(["Known"])),
            (json!([]), Value::Null),
        ] {
            let steps = plan(&state, &files, &update(json!({"labels":value}))).unwrap();
            let [Planned::Write(write)] = steps.as_slice() else {
                panic!("{steps:?}");
            };
            assert_eq!(write.base.as_deref(), Some("the-caller-base"));
            assert_eq!(
                write.change,
                Change::FrontmatterPatch {
                    set: Map::from_iter([("Labels".into(), stored)])
                }
            );
        }
        let unknown = update(json!({"absent":"kept locally"}));
        assert_eq!(
            plan(&state, &files, &unknown).unwrap_err().reason(),
            Some("unknown_property")
        );
        let overlay = reduce(&state.pages, &[unknown]).unwrap();
        assert_eq!(
            overlay["row"].as_ref().unwrap().properties["absent"],
            PropValue::Text("kept locally".into())
        );
    }
}
