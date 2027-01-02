//! The request, never the model, defines the read boundary. Calendar input is a snapshot;
//! nothing in the assistant can access a calendar service or deliver a draft.
use std::collections::{BTreeMap, BTreeSet};

use basa_core::{
    database,
    envelope::{LIMITS, parse_page},
    markdown::NoResolver,
    model::PageKind,
    ops::Revision,
    rich_blocks,
    search::fold_text,
    tasks,
    vault_paths::{basename, extension, strip_extension},
};
use basa_vault::{
    assistant::{Action, Edit, Place},
    personal::{self, Todo},
    retrieval::{
        Reader,
        access::Scope,
        call::{self, Clock},
    },
    session::Vault,
};
use serde_json::{Map, Value, json};

use super::{
    AssistantTurnEventKind, FfiAssistantEvent, FfiAssistantRequest, FfiAssistantScope, context,
    convert, lock,
    protocol::Call,
    provider,
    registry::Tool,
    talk::{PAGE_LIMIT, Planned, Talk},
};

const LIMIT: usize = 100;
pub(super) const ROW_SCOPE: &str = "Only included pages were available. Connect the database or its parent, or enable workspace search to check all records.";

/// What this turn gave the model, which is all it may cite.
#[derive(Default)]
pub(super) struct Seen {
    /// The pages it can cite, at the revision they had when it got them.
    citable: BTreeMap<String, Option<Revision>>,
    /// Pages whose title or text went out since the sources were last recorded.
    pub unrecorded: Vec<String>,
    /// The model saw only a prefix or an excerpt, not the full write base.
    pub excerpted: BTreeSet<String>,
    /// A lookup succeeded.
    pub looked: bool,
    /// A search succeeded, and whether any search or read gave something.
    pub searched: bool,
    pub hits: bool,
    /// Something without a page was read: tasks, events or earlier conversations.
    pub unpaged: bool,
    /// Something a search or count covered was left out.
    pub(super) gaps: bool,
    /// Databases whose word search was cut short, and those counted completely.
    cut: BTreeSet<String>,
    counted: BTreeSet<String>,
}

impl Seen {
    /// Whether something a search or count covered is still missing.
    pub fn incomplete(&self) -> bool {
        self.gaps || !self.cut.is_subset(&self.counted)
    }
}

#[derive(Default)]
pub(super) struct Access<'a> {
    pub(super) request: Option<&'a FfiAssistantRequest>,
    pub scope: Scope<'a>,
    queried_databases: Vec<String>,
    pub lookups: Vec<String>,
    pub rows_limited: bool,
    pub tasks: BTreeMap<String, Todo>,
    pub fields: BTreeMap<String, Option<Revision>>,
    pub seen: Seen,
}

fn revision(vault: &Vault, id: &str) -> Option<Revision> {
    let page = vault.index().state.pages.get(id)?;
    vault.scanned_revision(&page.path).cloned()
}

/// Every page named by an id in a result, which is what went to the model.
fn named<'v>(vault: &Vault, value: &'v Value, into: &mut Vec<&'v str>) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                match value.as_str() {
                    Some(id)
                        if matches!(key.as_str(), "id" | "page")
                            && vault.index().state.pages.contains_key(id) =>
                    {
                        into.push(id);
                    }
                    _ => named(vault, value, into),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| named(vault, item, into)),
        _ => {}
    }
}

impl<'a> Access<'a> {
    pub fn new(request: &'a FfiAssistantRequest) -> Self {
        Self {
            request: Some(request),
            scope: match request.scope {
                FfiAssistantScope::Workspace => Scope::workspace(),
                FfiAssistantScope::Provided => Scope::default(),
            },
            ..Self::default()
        }
    }

    /// Grants a page of the request once it was read. An open page that is also connected counts as connected.
    pub fn include(&mut self, id: &str) {
        let Some(request) = self.request else {
            return;
        };
        if let Some(connected) = request.added_page_ids.iter().find(|added| *added == id) {
            self.scope.connect(connected);
        } else if let Some(open) = request.page_id.as_deref().filter(|open| *open == id) {
            self.scope.open(open);
        }
    }

    pub fn workspace(&self) -> bool {
        self.request
            .is_some_and(|r| r.scope == FfiAssistantScope::Workspace)
    }

    /// Records that a page's title or text goes to the model; a `citable` one may support the answer.
    pub fn sent(&mut self, vault: &Vault, id: &str, citable: bool) {
        if !self.seen.unrecorded.iter().any(|seen| seen == id) {
            self.seen.unrecorded.push(id.to_owned());
        }
        if citable {
            self.seen
                .citable
                .entry(id.to_owned())
                .or_insert_with(|| revision(vault, id));
        }
    }

    /// Whether the page was given to the model, is still granted, and has not changed since.
    pub fn can_cite(&self, vault: &Vault, id: &str) -> bool {
        self.seen.citable.get(id).is_some_and(|given| {
            self.scope.view(vault).permits_indexed(id) && *given == revision(vault, id)
        })
    }

    /// Nothing of the person's was given to the model and nothing may be looked up.
    pub fn nothing_given(&self) -> bool {
        !self.workspace() && self.seen.citable.is_empty()
    }

    pub fn can_propose(&self, vault: &Vault, planned: &Planned) -> bool {
        let view = self.scope.view(vault);
        let allowed = |place: &Place| match place {
            Place::Under(parent) if self.workspace() => view.permits(parent),
            Place::Under(parent) => view.permits_indexed(parent),
            Place::Section(_) => self.workspace(),
            Place::Top => true,
        };
        match planned {
            Planned::Change { page, .. }
            | Planned::Fields { page, .. }
            | Planned::Trash { page, .. } => view.permits(page),
            Planned::Tree { page, place, .. } => view.permits(page) && allowed(place),
            Planned::Create { place, .. } => allowed(place),
            Planned::Task { .. } => self.workspace(),
        }
    }

    pub fn is_row_container(&self, vault: &Vault, id: &str) -> bool {
        self.queried_databases.iter().any(|db| {
            db == id || basa_core::tree::is_descendant_of(&vault.index().state.pages, db, id)
        })
    }

    fn events(&self) -> Value {
        let Some(request) = self.request.filter(|_| self.workspace()) else {
            return json!({"error":"Calendar not included"});
        };
        let mut invalid = 0;
        let events: Vec<_> = request.events.iter().take(LIMIT).filter_map(|event| {
            if !valid_event(event) {
                invalid += 1;
                return None;
            }
            Some(json!({"title":event.title,"calendar":event.calendar,"start":event.start,"end":event.end}))
        }).collect();
        json!({"events":events,"included":!request.events.is_empty(),"cut":request.events.len()>LIMIT,"invalid":invalid})
    }

    fn task_list(&mut self, vault: &Vault) -> Value {
        let mut result = json!({});
        let state = &vault.index().state;
        let view = self.scope.view(vault);
        let mut items = tasks::collect_tasks(state)
            .into_iter()
            .filter(|t| view.permits_indexed(&t.page_id));
        let pages: Vec<_> = items.by_ref().take(LIMIT).map(|task| {
            json!({"page":task.page_id,"title":task.text,"done":task.checked,"due":task.due,"time":task.remind_at})
        }).collect();
        result["page_tasks"] = Value::Array(pages);
        result["page_tasks_cut"] = (items.next().is_some()).into();
        if self.workspace() {
            match personal::load(vault.root()) {
                Ok(data) => {
                    result["lists"] = json!(data.lists);
                    result["personal_cut"] = (data.tasks.len() > LIMIT).into();
                    let mut personal = Vec::new();
                    for task in data.tasks.into_iter().take(LIMIT) {
                        let task = self.tasks.entry(task.id.clone()).or_insert(task);
                        personal.push(json!({"id":task.id,"title":task.title,"notes":task.notes,"list":task.list,
                            "priority":personal::PRIORITIES.get(usize::from(task.priority)),"tags":task.tags,
                            "due":task.due,"time":task.time,"done":task.done,"repeat":task.repeat,"reminder_ms":task.reminder}));
                    }
                    result["personal"] = Value::Array(personal);
                }
                Err(problem) => result["error"] = problem.into(),
            }
        }
        result
    }

    /// The databases a page embeds, under the key the model is told them by.
    fn embeds(&self, vault: &Vault, page: &str) -> Option<(&'static str, Vec<Value>)> {
        let (key, found) = if self.workspace() {
            ("embedded_databases", self.embedded(vault, page))
        } else {
            (
                "embedded_name_candidates",
                self.name_candidates(vault, page),
            )
        };
        (!found.is_empty()).then_some((key, found))
    }

    /// An embed names its database by title, and the page it leads to may be one the person did not include. So for
    /// included pages the answer is every included database of that name, whatever else has it.
    fn name_candidates(&self, vault: &Vault, page: &str) -> Vec<Value> {
        let doc = vault
            .assistant_read(page)
            .ok()
            .and_then(|(text, _)| parse_page(text.as_bytes(), &NoResolver, LIMITS).doc);
        let mut names: Vec<(String, Option<Value>)> = Vec::new();
        if let Some(doc) = &doc {
            basa_core::doc::walk(doc, &mut |node, _| {
                if node.kind == "pageLink"
                    && node.attr("embed") == Some(&Value::Bool(true))
                    && let Some(name) = node.attr("target").and_then(Value::as_str)
                    && !names.iter().any(|(seen, _)| seen == name)
                {
                    names.push((name.to_owned(), node.attr("label").cloned()));
                }
                true
            });
        }
        if names.is_empty() {
            return Vec::new();
        }
        let view = self.scope.view(vault);
        let pages = &vault.index().state.pages;
        let databases: Vec<_> = pages
            .values()
            .filter(|page| page.kind == PageKind::Database && view.permits_indexed(&page.id))
            .collect();
        let stem = |path: &str| {
            let name = basename(path);
            fold_text(if extension(name) == "md" {
                strip_extension(name)
            } else {
                name
            })
        };
        names
            .into_iter()
            .filter_map(|(name, label)| {
                let wanted = stem(&name);
                let found: Vec<_> = databases
                    .iter()
                    .filter(|page| {
                        fold_text(page.display_title()) == wanted || stem(&page.path) == wanted
                    })
                    .collect();
                let several = found.len() > 1;
                let candidates: Vec<_> = found
                    .into_iter()
                    .map(|page| {
                        let mut candidate = json!({"id":page.id,"title":page.display_title()});
                        if several
                            && let Some(parent) = page.parent_id.as_ref()
                            && view.permits_indexed(parent)
                        {
                            candidate["under"] = pages[parent].display_title().into();
                        }
                        candidate
                    })
                    .collect();
                (!candidates.is_empty())
                    .then(|| json!({"embed":name,"label":label,"candidates":candidates}))
            })
            .collect()
    }

    /// Use resolved Markdown nodes rather than matching link-like text in code examples.
    fn embedded(&self, vault: &Vault, page: &str) -> Vec<Value> {
        let state = &vault.index().state;
        let mut databases = Vec::new();
        let view = self.scope.view(vault);
        if let Some(doc) = state.docs.get(page) {
            basa_core::doc::walk(doc, &mut |node, _| {
                if node.kind == "pageLink"
                    && node.attr("embed") == Some(&Value::Bool(true))
                    && let Some(id) = node.attr("id").and_then(Value::as_str)
                    && view.permits(id)
                    && let Some(target) = state.pages.get(id)
                    && target.kind == PageKind::Database
                    && !databases.iter().any(|entry: &Value| entry["id"] == id)
                    && vault.assistant_read(id).is_ok()
                {
                    databases.push(
                        json!({"id":id,"title":target.display_title(),"label":node.attr("label")}),
                    );
                }
                true
            });
        }
        databases
    }

    fn rows(&mut self, vault: &Vault, id: &str, query: &str) -> Value {
        let state = &vault.index().state;
        let view = self.scope.view(vault);
        if !view.permits(id) {
            if self.workspace() {
                return json!({"error":"No accessible page with that id"});
            }
            self.rows_limited = true;
            return json!({"error":ROW_SCOPE});
        }
        if !state
            .pages
            .get(id)
            .is_some_and(|p| p.kind == PageKind::Database)
        {
            let embeds = if vault.assistant_read(id).is_ok() {
                self.embeds(vault, id)
            } else {
                None
            };
            let limited = !self.workspace()
                && embeds.is_none()
                && !state.pages.values().any(|page| {
                    page.parent_id.as_deref() == Some(id)
                        && page.kind == PageKind::Database
                        && view.permits_indexed(&page.id)
                });
            self.rows_limited |= limited;
            let mut result = json!({"error":if limited { ROW_SCOPE } else {
                "Not a database. Use a child or embedded database id and a query, not the containing page."
            }});
            if let Some((key, found)) = embeds {
                result[key] = found.into();
            }
            return result;
        }
        if !self.queried_databases.iter().any(|db| db == id) {
            self.queried_databases.push(id.to_owned());
        }
        let limited = !view.subtree(id);
        self.rows_limited |= limited;
        match vault.assistant_rows(id, query, |row| view.permits(row)) {
            Ok(mut result) => {
                if limited {
                    result["scope"] = json!(ROW_SCOPE);
                    if result["rows"].as_array().is_some_and(Vec::is_empty) {
                        result["error"] = json!(ROW_SCOPE);
                    }
                }
                if result["cut"] == true || result["unavailable"] == true {
                    result["note"] =
                        json!("Not every match is here. This is no total: use query_database.");
                } else if !query.trim().is_empty()
                    && result["rows"].as_array().is_some_and(Vec::is_empty)
                {
                    // The record can say it in other words.
                    result["note"] = json!(
                        "No record shows these words. Before you say there is none, filter with query_database."
                    );
                }
                result
            }
            Err(error) => json!({"error":error.to_string()}),
        }
    }
}

/// The one page `wanted` names, by id or else by its exact title, among the granted ones.
fn resolve(vault: &Vault, access: &Access<'_>, wanted: &str) -> Result<String, &'static str> {
    let view = access.scope.view(vault);
    if view.permits(wanted) {
        return Ok(wanted.to_owned());
    }
    let mut matches = vault
        .index()
        .state
        .pages
        .values()
        .filter(|page| page.display_title() == wanted && view.permits(&page.id));
    let first = matches.next();
    if matches.next().is_some() {
        return Err("Ambiguous title; use the page id");
    }
    first
        .map(|page| page.id.clone())
        .ok_or("No accessible page with that id or title")
}

impl Talk<'_> {
    pub(super) fn shown(&mut self, vault: &Vault, id: &str, limit: usize) -> Value {
        let folder = vault.index().folder_only.contains(id);
        let mut shown = if folder {
            json!({"id":id, "title":vault.index().state.pages[id].display_title(), "kind":"folder"})
        } else {
            self.pages[id].shown(id, limit)
        };
        if shown["cut"] == true {
            self.access.seen.excerpted.insert(id.to_owned());
        } else {
            self.access.seen.excerpted.remove(id);
        }
        let embeds = self.access.embeds(vault, id);
        let embeds_found = embeds.is_some();
        if let Some((key, found)) = embeds {
            shown[key] = found.into();
        }
        let pages = &vault.index().state.pages;
        if pages[id].kind == PageKind::Database
            && let Ok(mut fields) = vault.assistant_fields(id)
            && let Some(schema) = fields.get_mut("schema")
        {
            shown["schema"] = schema.take();
        }
        let view = self.access.scope.view(vault);
        if (folder || !self.access.workspace()) && view.subtree(id) {
            if pages[id].kind != PageKind::Database {
                let children = basa_core::tree::children_of(pages, Some(id), false);
                let mut available = children.into_iter().filter(|p| view.permits_indexed(&p.id));
                let shown_children: Vec<_> = available
                    .by_ref()
                    .take(24)
                    .map(|p| {
                        let kind = if vault.index().folder_only.contains(&p.id) {
                            "folder"
                        } else if p.kind == PageKind::Database {
                            "database"
                        } else {
                            "page"
                        };
                        json!({"id":p.id,"title":p.display_title(),"kind":kind})
                    })
                    .collect();
                if !shown_children.is_empty() {
                    shown["children"] = Value::Array(shown_children);
                    shown["children_cut"] = available.next().is_some().into();
                }
            }
        } else if !self.access.workspace()
            && !embeds_found
            && shown["text"].as_str().is_some_and(|s| s.contains("![["))
        {
            shown["scope"] = json!(ROW_SCOPE);
        }
        let mut ids = Vec::new();
        named(vault, &shown, &mut ids);
        for id in ids {
            self.access.sent(vault, id, true);
        }
        shown
    }

    /// Runs one read the model asked for, showing it as it goes. A refused or failed call is a result it is told.
    pub(super) fn execute(&mut self, call: &Call) -> Value {
        let label = self.label(call);
        (self.emit)(AssistantTurnEventKind::ToolStarted, label.clone());
        let (mut result, count) = self.dispatch(call);
        if let Some(error) = result.get("error") {
            let reason = error
                .as_str()
                .or_else(|| error["message"].as_str())
                .unwrap_or("failed");
            (self.emit)(
                AssistantTurnEventKind::ToolError,
                format!("{label} · {}", provider::clip(reason)),
            );
        } else {
            let text = match count {
                Some(1) => format!("{label} · 1 result"),
                Some(count) => format!("{label} · {count} results"),
                None => label,
            };
            (self.emit)(AssistantTurnEventKind::ToolFinished, text);
        }
        result["id"] = call.id.as_str().into();
        result["tool"] = call.tool.name.into();
        result
    }

    /// What the call is shown as. It names only pages the person granted.
    fn label(&self, call: &Call) -> String {
        let vault = lock(&self.shared.vault);
        let title = |key: &str| {
            let wanted = call.arguments.get(key)?.as_str()?;
            let id = resolve(&vault, &self.access, wanted).ok()?;
            let view = self.access.scope.view(&vault);
            view.permits_indexed(&id)
                .then(|| vault.index().state.pages[&id].display_title().to_owned())
        };
        let query = || {
            let query = call.arguments.get("query").and_then(Value::as_str);
            provider::clip(query.unwrap_or_default())
        };
        match call.tool.tool {
            Tool::FindPassages => format!("Searching for {}", query()),
            Tool::SearchConversations => format!("Searching earlier chats for {}", query()),
            Tool::ReadPage => {
                format!("Reading {}", title("page").as_deref().unwrap_or("a page"))
            }
            Tool::QueryRows | Tool::QueryDatabase => format!(
                "Querying {}",
                title("database").as_deref().unwrap_or("a database")
            ),
            Tool::OutlinePage => {
                format!("Outlining {}", title("page").as_deref().unwrap_or("a page"))
            }
            Tool::ReadParts => {
                let view = self.access.scope.view(&vault);
                let mut titles: Vec<&str> = call
                    .arguments
                    .get("parts")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["page"].as_str())
                    .filter(|id| view.permits_indexed(id))
                    .map(|id| vault.index().state.pages[id].display_title())
                    .collect();
                titles.dedup();
                titles.truncate(3);
                if titles.is_empty() {
                    "Reading a page".into()
                } else {
                    format!("Reading {}", titles.join(", "))
                }
            }
            Tool::WorkspaceMap => "Browsing the workspace".into(),
            Tool::PageProperties => format!(
                "Checking properties of {}",
                title("page").as_deref().unwrap_or("a page")
            ),
            Tool::ListTasks => "Checking tasks".into(),
            Tool::CalendarEvents => "Checking calendar events".into(),
            Tool::WidgetSchema => "Loading block catalog".into(),
        }
    }

    /// The result of one call, and how many things a search found.
    fn dispatch(&mut self, call: &Call) -> (Value, Option<usize>) {
        let text = |key: &str| {
            call.arguments
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        match call.tool.tool {
            Tool::ReadPage => (self.read(text("page")), None),
            Tool::FindPassages
            | Tool::QueryDatabase
            | Tool::OutlinePage
            | Tool::ReadParts
            | Tool::WorkspaceMap => self.retrieve(call),
            Tool::QueryRows => {
                let shared = self.shared;
                let vault = lock(&shared.vault);
                let id = resolve(&vault, &self.access, text("database"))
                    .unwrap_or_else(|_| text("database").to_owned());
                let result = self.access.rows(&vault, &id, text("query"));
                let Some(count) = result["rows"].as_array().map(Vec::len) else {
                    return (result, None);
                };
                self.access.lookups.push(format!("Rows: {id} ({count})"));
                // A row projection is a source, not authorization to edit its unread body.
                for row in result["rows"].as_array().into_iter().flatten() {
                    if let Some(id) = row["id"].as_str()
                        && !self.order.iter().any(|seen| seen == id)
                    {
                        self.order.push(id.to_owned());
                    }
                }
                let mut ids = vec![id.as_str()];
                named(&vault, &result, &mut ids);
                for id in ids {
                    self.access.sent(&vault, id, true);
                }
                self.access.seen.looked = true;
                self.access.seen.searched = true;
                self.access.seen.hits |= count > 0;
                self.access.seen.gaps |= result["unavailable"] == true;
                if result["cut"] == true {
                    self.access.seen.cut.insert(id.clone());
                }
                (result, Some(count))
            }
            Tool::PageProperties => (self.properties(text("page")), None),
            Tool::ListTasks => {
                let shared = self.shared;
                let vault = lock(&shared.vault);
                self.access.lookups.push("Tasks".into());
                let result = self.access.task_list(&vault);
                let mut ids = Vec::new();
                named(&vault, &result, &mut ids);
                for id in ids {
                    self.access.sent(&vault, id, true);
                }
                let count = ["page_tasks", "personal"]
                    .iter()
                    .filter_map(|key| result[*key].as_array())
                    .map(Vec::len)
                    .sum();
                self.note_unpaged(count);
                (result, None)
            }
            Tool::CalendarEvents => {
                self.access.lookups.push("Calendar events".into());
                let result = self.access.events();
                if let Some(events) = result["events"].as_array() {
                    let count = events.len();
                    self.note_unpaged(count);
                }
                (result, None)
            }
            Tool::SearchConversations => {
                let Some(request) = self.access.request.filter(|r| r.use_earlier) else {
                    return (
                        json!({"error":"Earlier conversations were not allowed"}),
                        None,
                    );
                };
                let result = context::recall(self.shared, self.config, request, text("query"));
                if result.get("error").is_none() {
                    self.access.lookups.push("Earlier conversations".into());
                    let count = result
                        .as_object()
                        .and_then(|object| object.values().find_map(Value::as_array))
                        .map_or(0, Vec::len);
                    self.note_unpaged(count);
                }
                (result, None)
            }
            Tool::WidgetSchema => {
                if !self.allow_edits {
                    return (json!({"error":"Editing is off"}), None);
                }
                (
                    json!({"widget_schema": rich_blocks::schema()["blocks"]["ui"].take()}),
                    None,
                )
            }
        }
    }

    fn note_unpaged(&mut self, count: usize) {
        self.access.seen.looked = true;
        self.access.seen.searched = true;
        self.access.seen.unpaged = true;
        self.access.seen.hits |= count > 0;
    }

    fn read(&mut self, wanted: &str) -> Value {
        let shared = self.shared;
        let vault = lock(&shared.vault);
        let id = match resolve(&vault, &self.access, wanted) {
            Ok(id) => id,
            Err(error) => return json!({"error":error}),
        };
        if let Err(error) = self.give(&vault, &id) {
            return json!({"error":error});
        }
        let title = vault.index().state.pages[&id].display_title();
        self.access.lookups.push(format!("Read: {title}"));
        self.access.seen.looked = true;
        self.access.seen.hits = true;
        let limit = PAGE_LIMIT.min(context::tool_result_bytes(self.config).max(4_000));
        json!({"read": self.shown(&vault, &id, limit)})
    }

    fn properties(&mut self, id: &str) -> Value {
        let shared = self.shared;
        let vault = lock(&shared.vault);
        let view = self.access.scope.view(&vault);
        if !view.permits(id)
            || vault
                .index()
                .state
                .pages
                .get(id)
                .and_then(|p| database::find_database_of(&vault.index().state, p))
                .is_some_and(|db| !view.permits(&db.id))
        {
            return json!({"error":"Page not included"});
        }
        drop(view);
        self.access.lookups.push(format!("Properties: {id}"));
        let result = vault.assistant_fields(id).and_then(|fields| {
            let schema = vault.assistant_schema_revision(id)?;
            self.access.fields.entry(id.to_owned()).or_insert(schema);
            Ok(fields)
        });
        match result {
            Ok(fields) => {
                self.access.sent(&vault, id, true);
                self.access.seen.looked = true;
                self.access.seen.hits = true;
                json!({"page":id,"properties":fields})
            }
            Err(error) => json!({"error":error.to_string()}),
        }
    }

    /// Answers a retrieval call over what this question may read. What it returns is a source to cite; only
    /// `read_page` makes a page one that can be edited.
    fn retrieve(&mut self, call: &Call) -> (Value, Option<usize>) {
        let Some(request) = self.access.request else {
            return (json!({"error":"Lookups are not available"}), None);
        };
        let clock = Clock {
            today: request.local_date.clone(),
            now: convert::now_ms(),
        };
        let mut arguments: Map<String, Value> = call.arguments.clone();
        if call.tool.tool == Tool::FindPassages {
            arguments
                .entry("ranking")
                .or_insert_with(|| "relevance".into());
        }
        // A short context takes a smaller result than the usual one.
        if !arguments.contains_key("max_bytes") {
            let room = context::tool_result_bytes(self.config) / 2;
            arguments
                .entry("max_tokens")
                .or_insert_with(|| room.clamp(2_000, 4_000).into());
        }
        let shared = self.shared;
        let vault = lock(&shared.vault);
        let view = self.access.scope.view(&vault);
        let reply = call::call(&Reader::new(&view), call.tool.name, arguments, &clock);
        drop(view);
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                let error =
                    json!({"reason":error.reason,"message":error.message,"detail":error.detail});
                return (json!({"error":error}), None);
            }
        };
        let mut count = None;
        let evidence = call.tool.evidence
            && !(call.tool.tool == Tool::ReadParts
                && reply["items"]
                    .as_array()
                    .is_some_and(|items| items.iter().all(|item| item.get("error").is_some())));
        match call.tool.tool {
            Tool::FindPassages => {
                let query = call.arguments.get("query").and_then(Value::as_str);
                self.access
                    .lookups
                    .push(format!("Search: {}", query.unwrap_or_default()));
            }
            _ => self
                .access
                .lookups
                .push(format!("Retrieve: {}", call.tool.name)),
        }
        if call.tool.tool == Tool::QueryDatabase {
            if let Some(id) = reply["database"]["id"].as_str()
                && !self.access.queried_databases.iter().any(|db| db == id)
            {
                self.access.queried_databases.push(id.to_owned());
            }
            self.access.rows_limited |= gap(&reply, |reason| reason == "scope");
        }
        if matches!(call.tool.tool, Tool::FindPassages | Tool::QueryDatabase) {
            let items = reply["items"].as_array().map_or(0, Vec::len);
            let total = reply["total"]
                .as_u64()
                .map_or(items, |total| usize::try_from(total).unwrap_or(usize::MAX));
            count = Some(total);
            self.access.seen.searched = true;
            self.access.seen.hits |= total > 0;
            // "scope" has its own notice, and "budget" only pages the items; the counts stay whole.
            let gaps = gap(&reply, |reason| !matches!(reason, "scope" | "budget"))
                || reply["counts_complete"] == false;
            self.access.seen.gaps |= gaps;
            if !gaps
                && call.tool.tool == Tool::QueryDatabase
                && let Some(id) = reply["database"]["id"].as_str()
            {
                self.access.seen.counted.insert(id.to_owned());
            }
        }
        let mut ids = Vec::new();
        named(&vault, &reply, &mut ids);
        for id in ids {
            self.access.sent(&vault, id, evidence);
        }
        if evidence {
            self.access.seen.looked = true;
            self.access.seen.hits |=
                call.tool.tool != Tool::QueryDatabase && call.tool.tool != Tool::FindPassages;
            let items = reply["items"].as_array().into_iter().flatten();
            let sources = items
                .map(|item| &item["source"])
                .chain([&reply["database"], &reply["page"]["source"]]);
            for id in sources.filter_map(|source| source["id"].as_str()) {
                if !self.order.iter().any(|seen| seen == id) {
                    self.order.push(id.to_owned());
                }
            }
        }
        let mut delivered = json!({"result":reply});
        if call.tool.tool == Tool::FindPassages && count == Some(0) {
            delivered["note"] = json!(
                "No match for all of these words together. Use fewer literal words from the original request. For records, discover the database and filter its columns instead of file dates."
            );
        }
        (delivered, count)
    }
}

fn gap(reply: &Value, wanted: impl Fn(&str) -> bool) -> bool {
    reply["gaps"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|gap| gap["reason"].as_str().is_some_and(&wanted))
}

fn valid_endpoint(text: &str) -> bool {
    let Some(day) = text.get(..10) else {
        return false;
    };
    if convert::validate_local_date(day).is_err() {
        return false;
    }
    match text.as_bytes().get(10..) {
        Some([]) => true,
        Some([b'T', h, i, b':', m, n]) => {
            [h, i, m, n].iter().all(|v| v.is_ascii_digit())
                && (*h < b'2' || (*h == b'2' && *i < b'4'))
                && *m < b'6'
        }
        _ => false,
    }
}

fn valid_event(event: &FfiAssistantEvent) -> bool {
    !event.title.trim().is_empty()
        && event.title.chars().count() <= 256
        && event.calendar.chars().count() <= 128
        && event.start.len() == event.end.len()
        && valid_endpoint(&event.start)
        && valid_endpoint(&event.end)
        && event.start < event.end
}

/// An unsent calendar draft from a proposed action.
pub(super) fn draft(action: &Map<String, Value>) -> Option<FfiAssistantEvent> {
    let text = |key: &str| {
        action
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let event = FfiAssistantEvent {
        title: text("title"),
        start: text("start"),
        end: text("end"),
        calendar: text("calendar"),
    };
    valid_event(&event).then_some(event)
}

pub(super) fn effects(vault: &Vault, edit: &Edit) -> Vec<String> {
    let mut effects = Vec::new();
    match edit.action {
        Some(Action::Trash { ref manifest }) => {
            let root = manifest
                .moves
                .last()
                .map(|(from, _)| from.as_str())
                .or_else(|| {
                    vault
                        .index()
                        .state
                        .pages
                        .get(&edit.page_id)
                        .map(|page| page.path.as_str())
                });
            // The reviewed inventory still identifies the right descendants after a move.
            let base = root.map(strip_extension).unwrap_or_default();
            for file in &manifest.files {
                if Some(file.path.as_str()) != root {
                    let path = file
                        .path
                        .strip_prefix(base)
                        .and_then(|s| s.strip_prefix('/'))
                        .unwrap_or(&file.path);
                    effects.push(path.strip_suffix(".md").unwrap_or(path).to_owned());
                }
            }
            for dir in &manifest.dirs {
                if dir != base {
                    let prefix = format!("{dir}/");
                    let first = manifest.files.partition_point(|file| file.path < prefix);
                    if !manifest
                        .files
                        .get(first)
                        .is_some_and(|file| file.path.starts_with(&prefix))
                    {
                        let path = dir
                            .strip_prefix(base)
                            .and_then(|s| s.strip_prefix('/'))
                            .unwrap_or(dir);
                        effects.push(format!("{path}/"));
                    }
                }
            }
        }
        Some(Action::Rename { .. } | Action::Move { .. }) => {
            effects.push("Subpages move with this page. Links and ordering may be updated.".into());
        }
        Some(Action::Properties { .. }) => {
            effects.push("Changes saved fields and may affect database views.".into());
        }
        Some(Action::PersonalTask) => effects
            .push("Changes a synced personal task. Check its reminder and repeat schedule.".into()),
        None => {
            match &edit.creates {
                Some(Place::Section(_)) => effects.push(
                    "Creates the Topics page if missing. Undo leaves that page in place.".into(),
                ),
                Some(Place::Under(id))
                    if vault
                        .index()
                        .state
                        .pages
                        .get(id)
                        .is_some_and(|p| p.kind == PageKind::Database) =>
                {
                    effects.push("Adds a database row.".into());
                }
                _ => {}
            }
            if edit.before.contains("- [") || edit.after.contains("- [") {
                effects.push("Page checkboxes can affect Tasks and scheduled reminders.".into());
            }
            if edit.after.contains("```button") || edit.after.contains("```ui") {
                effects.push("Interactive buttons can change data when pressed.".into());
            }
        }
    }
    effects
}
