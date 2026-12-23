//! The request, never the model, defines the read boundary. Calendar input is a snapshot;
//! nothing in the assistant can access a calendar service or deliver a draft.
use std::collections::BTreeMap;

use basa_core::{database, model::PageKind, ops::Revision, tasks};
use basa_vault::{
    assistant::{Action, Edit, Place},
    personal::{self, Todo},
    session::Vault,
};
use serde_json::{Value, json};

use super::{
    FfiAssistantEvent, FfiAssistantRequest, FfiAssistantScope, convert, lock,
    scope::Grants,
    talk::{Planned, Talk},
};

const LIMIT: usize = 100;
pub(super) const ROW_SCOPE: &str = "Only included pages were available. Connect the database or its parent, or enable workspace search to check all records.";

#[derive(Default)]
pub(super) struct Access<'a> {
    request: Option<&'a FfiAssistantRequest>,
    pub grants: Grants<'a>,
    queried_databases: Vec<String>,
    pub lookups: Vec<String>,
    pub rows_limited: bool,
    pub tasks: BTreeMap<String, Todo>,
    pub fields: BTreeMap<String, Option<Revision>>,
}

impl<'a> Access<'a> {
    pub fn new(request: &'a FfiAssistantRequest) -> Self {
        Self {
            request: Some(request),
            grants: Grants::new(request),
            ..Self::default()
        }
    }

    pub fn workspace(&self) -> bool {
        self.request
            .is_some_and(|r| r.scope == FfiAssistantScope::Workspace)
    }

    pub fn can_propose(&self, vault: &Vault, planned: &Planned) -> bool {
        let view = self.grants.view(vault);
        let allowed = |place: &Place| match place {
            Place::Under(parent) => view.permits_indexed(parent),
            Place::Section(_) => self.workspace(),
            Place::Top => true,
        };
        match planned {
            Planned::Change { page, .. } | Planned::Fields { page, .. } => view.permits(page),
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
        let view = self.grants.view(vault);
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

    pub fn quoted(&self, answer: &Value) -> bool {
        self.request.is_some_and(|r| {
            std::iter::once(r.prompt.as_str())
                .chain(r.selection.as_deref())
                .chain(
                    r.history
                        .iter()
                        .filter(|turn| turn.role == super::FfiAssistantRole::Person)
                        .map(|turn| turn.text.as_str()),
                )
                .any(|text| super::protocol::quoted(text, answer))
        })
    }

    /// Use resolved Markdown nodes rather than matching link-like text in code examples.
    fn embeds(&self, vault: &Vault, page: &str) -> Vec<Value> {
        let state = &vault.index().state;
        let mut databases = Vec::new();
        let view = self.grants.view(vault);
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
        let view = self.grants.view(vault);
        if !view.permits(id) {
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
                Vec::new()
            };
            let limited = !self.workspace()
                && embeds.is_empty()
                && !state.pages.values().any(|page| {
                    page.parent_id.as_deref() == Some(id)
                        && page.kind == PageKind::Database
                        && view.permits_indexed(&page.id)
                });
            self.rows_limited |= limited;
            return json!({"error":if limited { ROW_SCOPE } else {
                "Not a database. Use a child or embedded database id and a query, not the containing page."
            }, "embedded_databases":embeds});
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
                result
            }
            Err(error) => json!({"error":error.to_string()}),
        }
    }
}

impl Talk<'_> {
    pub(super) fn shown(&self, vault: &Vault, id: &str, limit: usize) -> Value {
        let folder = vault.index().folder_only.contains(id);
        let mut shown = if folder {
            json!({"id":id, "title":vault.index().state.pages[id].display_title(), "kind":"folder"})
        } else {
            self.pages[id].shown(id, limit)
        };
        let embeds = self.access.embeds(vault, id);
        if !embeds.is_empty() {
            shown["embedded_databases"] = Value::Array(embeds);
        }
        let view = self.access.grants.view(vault);
        let pages = &vault.index().state.pages;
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
            && shown.get("embedded_databases").is_none()
            && shown["text"].as_str().is_some_and(|s| s.contains("![["))
        {
            shown["scope"] = json!(ROW_SCOPE);
        }
        shown
    }

    pub(super) fn structured(
        &mut self,
        properties: &[&str],
        rows: &[(&str, &str)],
        tasks: bool,
        events: bool,
        found: &mut Vec<Value>,
    ) {
        if events {
            self.access.lookups.push("Calendar events".into());
            found.push(self.access.events());
        }
        if properties.is_empty() && rows.is_empty() && !tasks {
            return;
        }
        let vault = lock(&self.shared.vault);
        for &id in properties {
            let view = self.access.grants.view(&vault);
            if !view.permits(id)
                || vault
                    .index()
                    .state
                    .pages
                    .get(id)
                    .and_then(|p| database::find_database_of(&vault.index().state, p))
                    .is_some_and(|db| !view.permits(&db.id))
            {
                found.push(json!({"error":"Page not included"}));
                continue;
            }
            self.access.lookups.push(format!("Properties: {id}"));
            let result = vault.assistant_fields(id).and_then(|fields| {
                let schema = vault.assistant_schema_revision(id)?;
                self.access.fields.entry(id.to_owned()).or_insert(schema);
                Ok(fields)
            });
            found.push(match result {
                Ok(fields) => json!({"page":id,"properties":fields}),
                Err(error) => json!({"error":error.to_string()}),
            });
        }
        for &(id, query) in rows {
            let result = self.access.rows(&vault, id, query);
            if let Some(matches) = result["rows"].as_array() {
                self.access
                    .lookups
                    .push(format!("Rows: {id} ({})", matches.len()));
                // A row projection is a source, not authorization to edit its unread body.
                for row in matches {
                    if let Some(id) = row["id"].as_str()
                        && !self.order.iter().any(|seen| seen == id)
                    {
                        self.order.push(id.to_owned());
                    }
                }
            }
            found.push(result);
        }
        if tasks {
            self.access.lookups.push("Tasks".into());
            found.push(self.access.task_list(&vault));
        }
    }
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

pub(super) fn drafts(value: Option<&Value>, problems: &mut Vec<String>) -> Vec<FfiAssistantEvent> {
    let Some(value) = value else {
        return Vec::new();
    };
    let Some(items) = value.as_array() else {
        problems.push("Calendar drafts must be a list".into());
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let text = |key: &str| item[key].as_str().unwrap_or_default().to_owned();
            let event = FfiAssistantEvent {
                title: text("title"),
                start: text("start"),
                end: text("end"),
                calendar: text("calendar"),
            };
            if item.as_object().is_some_and(|map| {
                map.keys()
                    .all(|key| matches!(key.as_str(), "title" | "start" | "end" | "calendar"))
            }) && valid_event(&event)
            {
                Some(event)
            } else {
                problems.push("Invalid calendar draft. No event was sent".into());
                None
            }
        })
        .collect()
}

pub(super) fn effects(vault: &Vault, edit: &Edit) -> Vec<String> {
    let mut effects = Vec::new();
    match edit.action {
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
