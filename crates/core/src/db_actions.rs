//! Plans for editing a database, its rows, and its templates. Dispatch lives at the host.
use crate::commands::Command;
use crate::database::{new_option, row_ids, rows_of, would_cycle};
use crate::model::{
    DatabaseDef, PageId, PageMeta, PropDef, PropType, PropValue, RelationDef, UNTITLED,
    WorkspaceState,
};
use crate::page_file::js_trim;
use crate::properties::{RowFields, adopt_rows};
use crate::relation::{Resolver, links_of};
use crate::template_values::write_template_value;
use crate::view_columns::{Anchor, move_shown, remove_visibility, with_added};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub const PICKER_TYPES: [PropType; 11] = [
    PropType::Text,
    PropType::Number,
    PropType::Select,
    PropType::MultiSelect,
    PropType::Date,
    PropType::Checkbox,
    PropType::Url,
    PropType::Relation,
    PropType::Id,
    PropType::Rollup,
    PropType::Button,
];

// The editor treats an empty reverse id as absent. The persisted model keeps it as specified.
pub fn is_reverse_relation(prop: &PropDef) -> bool {
    prop.is_reverse_relation()
        && prop.relation.as_ref().and_then(|r| r.reverse_of.as_deref()) != Some("")
}

pub fn is_computed_prop(prop: &PropDef) -> bool {
    if prop.kind == PropType::Relation {
        is_reverse_relation(prop)
    } else {
        prop.is_read_only()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    SubItemCycle,
}

pub enum RelationPlan {
    Send(Vec<Command>),
    Refused(Refusal),
}

pub struct Created {
    pub id: PageId,
    pub commands: Vec<Command>,
}
pub struct TemplateTarget<'a> {
    pub id: &'a str,
    pub database: &'a DatabaseDef,
}

pub(crate) fn database_of<'a>(state: &'a WorkspaceState, id: &str) -> Option<&'a DatabaseDef> {
    state.pages.get(id)?.database.as_ref()
}

pub fn reconcile_views(before: &DatabaseDef, after: &mut DatabaseDef) {
    let previous: HashSet<_> = before
        .properties
        .iter()
        .map(|prop| prop.id.as_str())
        .collect();
    let new_ids: Vec<_> = after
        .properties
        .iter()
        .map(|prop| &prop.id)
        .filter(|id| !previous.contains(id.as_str()))
        .collect();
    if new_ids.is_empty() {
        return;
    }
    for view in &mut after.views {
        if let Some(ids) = &mut view.properties {
            for &id in &new_ids {
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
    }
}

pub fn plan_database_set(
    state: &WorkspaceState,
    db_id: &str,
    after: DatabaseDef,
    add_keys: &[String],
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let before = database_of(state, db_id)?;
    let rows: Vec<_> = rows_of(state, db_id)
        .into_iter()
        .map(RowFields::from_page)
        .collect();
    let mut adoption = adopt_rows(&after, &rows, new_id, add_keys);
    reconcile_views(before, &mut adoption.database);
    number_rows(before, &adoption.database, &rows, &mut adoption.rows);
    let mut commands = Vec::with_capacity(adoption.rows.len() + 1);
    commands.push(Command::DatabaseSet {
        id: db_id.into(),
        database: adoption.database,
        now,
    });
    commands.extend(adoption.rows.into_iter().map(|row| Command::PageSetFields {
        id: row.id,
        properties: Some(row.properties),
        extra: Some(row.extra),
        now,
    }));
    Some(commands)
}

/// Writes the IDs a new `id` property, or a new prefix of one, gives the rows. `changed` holds the
/// rows the adoption already rewrites.
fn number_rows(
    before: &DatabaseDef,
    after: &DatabaseDef,
    rows: &[RowFields],
    changed: &mut Vec<RowFields>,
) {
    for prop in after.properties.iter().filter(|p| p.kind == PropType::Id) {
        let was = before.properties.iter().find(|p| p.id == prop.id);
        let adopted: BTreeMap<&str, usize> = changed
            .iter()
            .enumerate()
            .map(|(at, row)| (row.id.as_str(), at))
            .collect();
        let current: Vec<&RowFields> = rows
            .iter()
            .map(|row| adopted.get(row.id.as_str()).map_or(row, |&at| &changed[at]))
            .collect();
        let values: Vec<_> = current
            .iter()
            .map(|row| row.properties.get(&prop.id))
            .collect();
        let writes: Vec<_> = row_ids::rewrites(was, prop, &values)
            .into_iter()
            .map(|(index, value)| (index, adopted.get(rows[index].id.as_str()).copied(), value))
            .collect();
        for (index, at, value) in writes {
            let at = at.unwrap_or_else(|| {
                changed.push(rows[index].clone());
                changed.len() - 1
            });
            changed[at]
                .properties
                .insert(prop.id.clone(), PropValue::Text(value));
        }
    }
}

pub fn plan_move_view_property(
    state: &WorkspaceState,
    db_id: &str,
    view_id: &str,
    prop_id: &str,
    anchor: &Anchor,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let database = database_of(state, db_id)?;
    let i = database.views.iter().position(|view| view.id == view_id)?;
    let view = move_shown(database, &database.views[i], prop_id, anchor)?;
    let mut next = database.clone();
    next.views[i] = view;
    plan_database_set(state, db_id, next, &[], new_id, now)
}

pub fn plan_insert_property(
    state: &WorkspaceState,
    db_id: &str,
    prop: PropDef,
    anchor: &Anchor,
    view_id: Option<&str>,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let mut next = database_of(state, db_id)?.clone();
    let at = anchor
        .position(next.properties.iter().map(|prop| &prop.id))
        .unwrap_or(next.properties.len());
    if let Some(view) = next
        .views
        .iter_mut()
        .find(|view| Some(view.id.as_str()) == view_id)
    {
        *view = with_added(view, &prop.id, Some(anchor));
    }
    next.properties.insert(at, prop);
    plan_database_set(state, db_id, next, &[], new_id, now)
}

pub fn plan_set_description(
    state: &WorkspaceState,
    db_id: &str,
    text: &str,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let mut after = database_of(state, db_id)?.clone();
    let text = js_trim(text);
    after.description = (!text.is_empty()).then(|| text.to_owned());
    plan_database_set(state, db_id, after, &[], new_id, now)
}

pub fn plan_set_default_template(
    state: &WorkspaceState,
    db_id: &str,
    template_id: Option<&str>,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let mut after = database_of(state, db_id)?.clone();
    after.default_template = template_id.map(str::to_owned);
    plan_database_set(state, db_id, after, &[], new_id, now)
}

fn set_properties(row_id: &str, prop_id: &str, value: PropValue, now: f64) -> Command {
    Command::PageSetProperties {
        id: row_id.into(),
        values: BTreeMap::from([(prop_id.into(), value)]),
        now,
    }
}

fn value_command(
    state: &WorkspaceState,
    row_id: &str,
    prop_id: &str,
    value: PropValue,
    now: f64,
    database_update: Option<(&str, &DatabaseDef)>,
) -> Command {
    if let Some(page) = state.pages.get(row_id)
        && let Some(target) = template_target(state, page)
    {
        let database = database_update
            .filter(|(id, _)| *id == target.id)
            .map_or(target.database, |(_, database)| database);
        return Command::PageSetFields {
            id: row_id.into(),
            properties: None,
            extra: Some(write_template_value(database, &page.extra, prop_id, &value)),
            now,
        };
    }
    set_properties(row_id, prop_id, value, now)
}

pub fn plan_set_value(
    state: &WorkspaceState,
    row_id: &str,
    prop_id: &str,
    value: PropValue,
    now: f64,
) -> Vec<Command> {
    vec![value_command(state, row_id, prop_id, value, now, None)]
}

#[expect(clippy::too_many_arguments, reason = "database action interface")]
pub fn plan_set_option_value(
    state: &WorkspaceState,
    db_id: &str,
    row_id: &str,
    prop_id: &str,
    name: &str,
    selected: &[String],
    multi: bool,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let name = js_trim(name);
    if name.is_empty() {
        return None;
    }
    let database = database_of(state, db_id)?;
    let i = database.properties.iter().position(|p| p.id == prop_id)?;
    let options = &database.properties[i].options;
    let lower = name.to_lowercase();
    let mut commands = Vec::new();
    let option_id = if let Some(option) = options.iter().find(|o| o.name.to_lowercase() == lower) {
        option.id.clone()
    } else {
        let option = new_option(name, options.len(), new_id);
        let id = option.id.clone();
        let mut next = database.clone();
        next.properties[i].options.push(option);
        commands = plan_database_set(state, db_id, next, &[], new_id, now)?;
        id
    };
    let value = if multi {
        let mut ids = selected.to_vec();
        if !ids.contains(&option_id) {
            ids.push(option_id);
        }
        PropValue::List(ids)
    } else {
        PropValue::Text(option_id)
    };
    let update = match commands.first() {
        Some(Command::DatabaseSet { database, .. }) => Some((db_id, database)),
        _ => None,
    };
    commands.push(value_command(state, row_id, prop_id, value, now, update));
    Some(commands)
}

pub fn fresh_page_id(state: &WorkspaceState, new_id: &mut dyn FnMut() -> String) -> PageId {
    loop {
        let id = new_id();
        if !state.pages.contains_key(&id) {
            return id;
        }
    }
}

pub fn plan_create_row(
    state: &WorkspaceState,
    db_id: &str,
    values: &BTreeMap<String, PropValue>,
    title: &str,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Created {
    let id = fresh_page_id(state, new_id);
    let commands = vec![Command::PageCreate {
        id: id.clone(),
        parent_id: Some(db_id.into()),
        now,
        title: Some(title.into()),
        kind: None,
        database: None,
        index: None,
        properties: Some(values.clone()),
    }];
    Created { id, commands }
}

pub fn plan_create_row_from_template(
    state: &WorkspaceState,
    db_id: &str,
    template_id: &str,
    values: &BTreeMap<String, PropValue>,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
    tz_offset_minutes: i32,
) -> Created {
    let id = fresh_page_id(state, new_id);
    let mut commands = vec![Command::PageCreateFromTemplate {
        id: id.clone(),
        template_id: template_id.into(),
        parent_id: Some(db_id.into()),
        now,
        title: None,
        tz_offset_minutes: Some(tz_offset_minutes),
    }];
    if !values.is_empty() {
        commands.push(Command::PageSetProperties {
            id: id.clone(),
            now,
            values: values.clone(),
        });
    }
    Created { id, commands }
}

pub fn plan_create_default_row(
    state: &WorkspaceState,
    db_id: &str,
    values: &BTreeMap<String, PropValue>,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
    tz_offset_minutes: i32,
) -> Created {
    if let Some(id) = database_of(state, db_id).and_then(|db| db.default_template.as_ref())
        && state
            .pages
            .get(id)
            .is_some_and(|page| is_template_of(page, db_id))
    {
        return plan_create_row_from_template(
            state,
            db_id,
            id,
            values,
            new_id,
            now,
            tz_offset_minutes,
        );
    }
    plan_create_row(state, db_id, values, "", new_id, now)
}

pub fn plan_create_template(
    state: &WorkspaceState,
    db_id: &str,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Created {
    let id = fresh_page_id(state, new_id);
    let commands = vec![Command::PageCreateTemplate {
        id: id.clone(),
        template_for: db_id.into(),
        now,
        title: None,
    }];
    Created { id, commands }
}

fn template_for(page: &PageMeta) -> Option<&str> {
    page.extra
        .get("templateFor")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

fn is_template_of(page: &PageMeta, db_id: &str) -> bool {
    page.trashed_at.is_none() && page.archived_at.is_none() && template_for(page) == Some(db_id)
}

pub fn templates_of<'a>(state: &'a WorkspaceState, db_id: &str) -> Vec<&'a PageMeta> {
    let mut pages: Vec<_> = state
        .pages
        .values()
        .filter(|page| is_template_of(page, db_id))
        .collect();
    pages.sort_unstable_by(|a, b| {
        a.order
            .total_cmp(&b.order)
            .then_with(|| (&a.path, &a.id).cmp(&(&b.path, &b.id)))
    });
    pages
}

pub fn template_title(title: &str) -> Option<&str> {
    let title = js_trim(title);
    (!title.is_empty() && title != UNTITLED).then_some(title)
}

pub fn template_target<'a>(
    state: &'a WorkspaceState,
    page: &PageMeta,
) -> Option<TemplateTarget<'a>> {
    let (id, target) = state.pages.get_key_value(template_for(page)?)?;
    Some(TemplateTarget {
        id,
        database: target.database.as_ref()?,
    })
}

pub fn free_name(database: &DatabaseDef, base: &str) -> String {
    let names: HashSet<_> = database
        .properties
        .iter()
        .map(|prop| prop.name.to_lowercase())
        .collect();
    let mut name = base.to_owned();
    for n in 2.. {
        if !names.contains(&name.to_lowercase()) {
            break;
        }
        name = format!("{base} {n}");
    }
    name
}

pub fn reverse_of_prop<'a>(
    state: &'a WorkspaceState,
    source_db_id: &str,
    forward_id: &str,
) -> Option<(&'a str, &'a PropDef)> {
    state
        .pages
        .values()
        .filter_map(|page| {
            let prop = page.database.as_ref()?.properties.iter().find(|prop| {
                prop.relation.as_ref().is_some_and(|r| {
                    r.database.as_deref() == Some(source_db_id)
                        && r.reverse_of.as_deref() == Some(forward_id)
                })
            })?;
            Some((page, prop))
        })
        .min_by_key(|(page, _)| (&page.path, &page.id))
        .map(|(page, prop)| (page.id.as_str(), prop))
}

fn remove_prop(database: &mut DatabaseDef, prop_id: &str) {
    let clear = |field: &mut Option<String>| {
        if field.as_deref() == Some(prop_id) {
            *field = None;
        }
    };
    database.properties.retain(|prop| prop.id != prop_id);
    for view in &mut database.views {
        view.filters.retain(|filter| filter.prop != prop_id);
        view.sorts.retain(|sort| sort.prop != prop_id);
        clear(&mut view.group_by);
        clear(&mut view.date_prop);
        remove_visibility(view, prop_id);
    }
    clear(&mut database.sub_items);
    clear(&mut database.dependencies);
}

pub fn plan_remove_property(
    state: &WorkspaceState,
    db_id: &str,
    prop_id: &str,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let mut source = database_of(state, db_id)?.clone();
    let mut commands = Vec::new();
    if let Some((reverse_db_id, reverse)) = reverse_of_prop(state, db_id, prop_id) {
        if reverse_db_id == db_id {
            remove_prop(&mut source, &reverse.id);
        } else {
            let mut target = database_of(state, reverse_db_id)?.clone();
            remove_prop(&mut target, &reverse.id);
            commands = plan_database_set(state, reverse_db_id, target, &[], new_id, now)?;
        }
    }
    remove_prop(&mut source, prop_id);
    commands.extend(plan_database_set(state, db_id, source, &[], new_id, now)?);
    Some(commands)
}

pub fn plan_set_reverse_shown(
    state: &WorkspaceState,
    db_id: &str,
    prop: &PropDef,
    shown: bool,
    related_label: &str,
    new_id: &mut dyn FnMut() -> String,
    now: f64,
) -> Option<Vec<Command>> {
    let target_id = prop.relation.as_ref()?.database.as_deref()?;
    let target = database_of(state, target_id)?;
    match (shown, reverse_of_prop(state, db_id, &prop.id)) {
        (true, None) => {
            let title = state.pages.get(db_id).map_or(UNTITLED, |page| {
                let title = js_trim(&page.title);
                if title.is_empty() { UNTITLED } else { title }
            });
            let mut next = target.clone();
            next.properties.push(PropDef {
                id: new_id(),
                name: free_name(target, &related_label.replace("{title}", title)),
                kind: PropType::Relation,
                relation: Some(RelationDef {
                    database: Some(db_id.into()),
                    reverse_of: Some(prop.id.clone()),
                    limit: None,
                }),
                ..PropDef::default()
            });
            plan_database_set(state, target_id, next, &[], new_id, now)
        }
        (false, Some((reverse_db, reverse))) => {
            plan_remove_property(state, reverse_db, &reverse.id, new_id, now)
        }
        _ => Some(Vec::new()),
    }
}

pub fn plan_set_relation_link(
    state: &WorkspaceState,
    db_id: &str,
    row_id: &str,
    prop: &PropDef,
    target_id: &str,
    on: bool,
    now: f64,
) -> Option<RelationPlan> {
    let row = state.pages.get(row_id)?;
    let resolver = Resolver::new(state);
    let link = resolver.link_target(prop, target_id)?;
    let mut links = row
        .properties
        .get(&prop.id)
        .map(links_of)
        .unwrap_or_default();
    let matches_target = |text| resolver.resolve(prop, text).page() == Some(target_id);
    if on {
        if links.iter().any(|&text| matches_target(text)) {
            return Some(RelationPlan::Send(Vec::new()));
        }
        if let Some(db) = database_of(state, db_id)
            && db.sub_items.as_deref() == Some(&prop.id)
            && would_cycle(state, db_id, db, row_id, target_id)
        {
            return Some(RelationPlan::Refused(Refusal::SubItemCycle));
        }
        links.push(&link);
        if let Some(limit) = prop
            .relation
            .as_ref()
            .and_then(|r| r.limit)
            .filter(|&limit| limit > 0)
        {
            links.drain(..links.len().saturating_sub(limit as usize));
        }
    } else {
        links.retain(|text| !matches_target(text));
    }
    let value = if links.is_empty() {
        PropValue::Null
    } else {
        PropValue::List(links.into_iter().map(str::to_owned).collect())
    };
    Some(RelationPlan::Send(vec![set_properties(
        row_id, &prop.id, value, now,
    )]))
}

pub fn plan_set_reverse_link(
    state: &WorkspaceState,
    row_id: &str,
    reverse: &PropDef,
    source_row_id: &str,
    on: bool,
    now: f64,
) -> Option<RelationPlan> {
    if !is_reverse_relation(reverse) {
        return None;
    }
    let relation = reverse.relation.as_ref()?;
    let db_id = relation.database.as_deref()?;
    let forward_id = relation.reverse_of.as_deref()?;
    let forward = database_of(state, db_id)?
        .properties
        .iter()
        .find(|p| p.id == forward_id)?;
    plan_set_relation_link(state, db_id, source_row_id, forward, row_id, on, now)
}

#[cfg(test)]
mod tests;
