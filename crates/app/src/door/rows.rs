//! Database views, filters, sorts, property conversion, and row values.

use super::Door;
use super::args::{arg_int, arg_str, local_date, parse_resolves, reject_unknown_keys, valid_date};
use super::replies::{Extras, Failure, num, render_outcome, vault_failure, write_failure};
use super::table::{AGGREGATE_FNS, FILTER_OPS, OFFSET_DEFAULT, ROW_LIMIT_DEFAULT};
use basa_core::address;
use basa_core::aggregate;
use basa_core::database::{self, TITLE_PROP};
use basa_core::formula::Formulas;
use basa_core::frontmatter::find_key;
use basa_core::model::{
    DatabaseDef, FilterRule, MAX_TITLE_LENGTH, PageKind, PageMeta, PropDef, PropType, PropValue,
    SortRule, UNTITLED, ViewDef, WorkspaceState,
};
use basa_core::ops::{Change, Outcome, WriteOutcome};
use basa_core::relation::{Resolved, Resolver};
use basa_core::vault_paths;
use basa_vault::session::PageRef;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

impl Door {
    /// Database reads accept a unique exact title in addition to the normal page reference.
    fn database_for_read(&self, text: &str) -> Result<(&PageMeta, &DatabaseDef), Failure> {
        let meta = match self.lookup(text, "database") {
            Ok(meta) => meta,
            Err(failure) => {
                if text
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"))
                {
                    return Err(failure);
                }
                let mut matches = self.vault.index().state.pages.values().filter(|page| {
                    page.kind == PageKind::Database
                        && page.trashed_at.is_none()
                        && !vault_paths::is_in_trash(&page.path)
                        && page.display_title() == text
                });
                let meta = matches.next().ok_or(failure)?;
                if matches.next().is_some() {
                    return Err(Failure::invalid(
                        "ambiguous_database",
                        format!("more than one database is titled {text}; use its id or path"),
                    )
                    .with("argument", "database")
                    .with("value", text));
                }
                meta
            }
        };
        as_database(meta, text)
    }

    pub(super) fn describe_database(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let (meta, db) = self.database_for_read(arg_str(m, "database").unwrap_or_default())?;
        Ok(json!({
            "database": self.page_fields(meta),
            "properties": properties_schema(&self.vault.index().state, meta, db),
            "views": db.views,
        }))
    }

    pub(super) fn list_rows(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let (meta, db) = self.database_for_read(arg_str(m, "database").unwrap_or_default())?;
        let state = &self.vault.index().state;
        let view = arg_str(m, "view")
            .map(|name| find_view(db, name))
            .transpose()?;
        let group_by = arg_str(m, "group_by")
            .map(|name| group_property(db, name, "group_by"))
            .transpose()?;
        let calculations = m
            .get("aggregate")
            .and_then(Value::as_array)
            .map(|items| parse_aggregates(db, items))
            .transpose()?;
        // the local day, so a view with a relative date or a formula agrees with the editor
        let today = local_date()?;
        let mut rows: Vec<PageMeta> = database::rows_of(state, &meta.id)
            .into_iter()
            .cloned()
            .collect();
        if let Some(view) = view {
            rows = database::visible_rows(&rows, view, db, &today);
        }
        if let Some(Value::Array(filters)) = m.get("filter") {
            let rules = parse_filters(db, filters)?;
            rows.retain(|r| {
                rules
                    .iter()
                    .all(|rule| database::matches_filter(r, rule, db, &today))
            });
        }
        if let Some(Value::Array(sorts)) = m.get("sort") {
            rows = database::sort_rows(&rows, &parse_sorts(db, sorts)?, db, &today);
        }
        let fx = Formulas::in_workspace(state, &meta.id, db, &today);
        let total = rows.len();
        let limit = arg_int(m, "limit").unwrap_or(ROW_LIMIT_DEFAULT) as usize;
        let offset = arg_int(m, "offset").unwrap_or(OFFSET_DEFAULT) as usize;
        let page = &rows[offset.min(total)..offset.saturating_add(limit).min(total)];
        let paged_rows: Vec<Value> = page
            .iter()
            .map(|row| {
                let mut entry = self.page_fields(row);
                let mut values = row_values(db, row);
                computed_values(db, row, &fx, &mut values);
                entry.insert("values".into(), Value::Object(values));
                Value::Object(entry)
            })
            .collect();
        let mut reply = json!({
            "database": self.page_fields(meta),
            "properties": properties_schema(state, meta, db),
            "total": total,
            "rows": paged_rows,
        });
        let requested = calculations.as_deref().unwrap_or_default();
        if group_by.is_some() || calculations.is_some() {
            let every: Vec<&PageMeta> = rows.iter().collect();
            reply["aggregates"] = Value::Array(calculate(&fx, &every, requested)?);
        }
        if let Some(prop) = group_by {
            let view = view.filter(|v| v.group_by.as_deref() == Some(prop));
            let page_ids: HashSet<_> = page.iter().map(|row| row.id.as_str()).collect();
            let groups = database::group_rows_with(&fx, &rows, Some(prop), view)
                .into_iter()
                .map(|group| {
                    let ids: Vec<_> = group
                        .rows
                        .iter()
                        .map(|row| row.id.as_str())
                        .filter(|id| page_ids.contains(id))
                        .collect();
                    Ok(json!({
                        "key": group.key, "label": group.label, "count": group.rows.len(),
                        "color": group.color, "hidden": group.hidden, "rows": ids,
                        "aggregates": calculate(&fx, &group.rows, requested)?,
                    }))
                })
                .collect::<Result<Vec<_>, Failure>>()?;
            reply["groups"] = Value::Array(groups);
        }
        Ok(reply)
    }

    pub(super) fn update_row(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "row").unwrap_or_default();
        let base = arg_str(m, "base_revision").map(str::to_string);
        let target = match self.write_target(text, "row") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, text, base.as_deref(), None),
        };
        let fail =
            |f: Failure| write_failure(&f, &target.path, base.as_deref(), Some(&target.info));
        let (set, db) = match self.row_patch(m, text) {
            Ok(x) => x,
            Err(f) => return fail(f),
        };
        let resolves = match parse_resolves(m) {
            Ok(r) => r,
            Err(f) => return fail(f),
        };
        let request = self.request(
            m,
            &target.path,
            base,
            Change::FrontmatterPatch { set },
            resolves,
        );
        let out = self.vault.write(request);
        let landed = matches!(out.outcome, Outcome::Applied | Outcome::Merged);
        let properties = if landed {
            self.row_values_after(&db, &target.info.id)
        } else {
            None
        };
        render_outcome(
            &out,
            Some(&target.info),
            Extras {
                properties,
                ..Extras::default()
            },
        )
    }

    /// The frontmatter patch of `update_row`, checked against the database's schema (section 4.10).
    fn row_patch(
        &self,
        m: &Map<String, Value>,
        text: &str,
    ) -> Result<(Map<String, Value>, DatabaseDef), Failure> {
        let state = &self.vault.index().state;
        let row = self.lookup(text, "row")?;
        let not_a_row = || {
            Failure::invalid(
                "not_a_row",
                format!("{text} is not a direct child of a database"),
            )
            .with("argument", "row")
            .with("value", text)
        };
        let parent = database::find_database_of(state, row).ok_or_else(not_a_row)?;
        let db = parent.database.clone().ok_or_else(not_a_row)?;
        let Some(Value::Object(props)) = m.get("properties") else {
            return Err(Failure::bad_argument(
                "properties",
                "properties must be an object",
            ));
        };
        if props.is_empty() {
            return Err(Failure::bad_argument(
                "properties",
                "properties must not be empty",
            ));
        }
        let existing = self
            .vault
            .index()
            .pages
            .get(&row.id)
            .and_then(|p| p.frontmatter.as_ref());
        let mut set = Map::new();
        for (key, value) in convert_properties(state, &db, props, existing)? {
            set.insert(key, value);
        }
        self.refuse_sub_item_cycle(parent, &db, row, props)?;
        Ok((set, db))
    }

    /// Setting the parent property of a database with sub-items to the row itself or to one of its
    /// sub-items would make a cycle: refused. A link resolves by the relation's rule.
    fn refuse_sub_item_cycle(
        &self,
        database_page: &PageMeta,
        db: &DatabaseDef,
        row: &PageMeta,
        props: &Map<String, Value>,
    ) -> Result<(), Failure> {
        let state = &self.vault.index().state;
        let Some(parent_prop) = db
            .sub_items
            .as_deref()
            .and_then(|id| db.properties.iter().find(|p| p.id == id))
        else {
            return Ok(());
        };
        let resolver = Resolver::new(state);
        for (name, value) in props {
            if find_prop(db, name).is_none_or(|p| p.id != parent_prop.id) {
                continue;
            }
            for link in value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if let Resolved::Page(id) = resolver.resolve(parent_prop, link)
                    && database::would_cycle(state, &database_page.id, db, &row.id, &id)
                {
                    return Err(Failure::invalid(
                        "sub_item_cycle",
                        format!("{link} is the row itself or one of its sub-items, so it cannot be its parent"),
                    )
                    .with("name", parent_prop.name.as_str())
                    .with("value", link));
                }
            }
        }
        Ok(())
    }
}

/// `meta` with its schema, or `invalid`/`not_a_database` when the page `text` names is not a database.
fn as_database<'a>(
    meta: &'a PageMeta,
    text: &str,
) -> Result<(&'a PageMeta, &'a DatabaseDef), Failure> {
    match (&meta.database, meta.kind) {
        (Some(db), PageKind::Database) => Ok((meta, db)),
        _ => Err(
            Failure::invalid("not_a_database", format!("{text} is not a database"))
                .with("argument", "database")
                .with("value", text),
        ),
    }
}

impl Door {
    /// The database a `database` argument of a write names (an id or a path), with its schema.
    pub(super) fn database_of(&self, text: &str) -> Result<(&PageMeta, &DatabaseDef), Failure> {
        as_database(self.lookup(text, "database")?, text)
    }

    /// A row's values by property name as the file holds them now, for the reply of a write that landed.
    pub(super) fn row_values_after(&self, db: &DatabaseDef, id: &str) -> Option<Value> {
        self.vault
            .read_page(&PageRef::Id(id.to_string()))
            .ok()
            .and_then(|r| r.page.frontmatter)
            .map(|fm| Value::Object(values_from_frontmatter(db, &fm)))
    }

    pub(super) fn create_row(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "database").unwrap_or_default();
        let (database_id, db) = match self.database_of(text) {
            Ok((meta, db)) => (meta.id.clone(), db.clone()),
            Err(f) => return write_failure(&f, text, None, None),
        };
        let properties = match m.get("properties") {
            Some(Value::Object(props)) => props.clone(),
            _ => Map::new(),
        };
        let title = arg_str(m, "title").unwrap_or(UNTITLED);
        self.create_in(m, &database_id, &db, title, properties)
    }

    /// The row `create_page` writes under the database; the reply carries the row's `properties`.
    fn create_in(
        &mut self,
        m: &Map<String, Value>,
        database_id: &str,
        db: &DatabaseDef,
        title: &str,
        properties: Map<String, Value>,
    ) -> Value {
        let mut args = Map::new();
        args.insert("title".into(), json!(title));
        args.insert("parent".into(), json!(database_id));
        args.insert("properties".into(), Value::Object(properties));
        if let Some(content) = arg_str(m, "content") {
            args.insert("content".into(), json!(content));
        }
        self.create_page_in(&args, Some(db))
    }

    pub(super) fn upsert_row(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "database").unwrap_or_default();
        let (database, db) = match self.database_of(text) {
            Ok((meta, db)) => (meta.clone(), db.clone()),
            Err(f) => return write_failure(&f, text, None, None),
        };
        let fail = |f: Failure| write_failure(&f, &database.path, None, None);
        let key = match parse_match(&self.vault.index().state, &db, m) {
            Ok(key) => key,
            Err(f) => return fail(f),
        };
        let today = match local_date() {
            Ok(today) => today,
            Err(f) => return fail(f),
        };
        // the rows `list_rows` returns for the filter {property, op: "is", value}
        let found: Vec<PageMeta> = database::rows_of(&self.vault.index().state, &database.id)
            .into_iter()
            .filter(|row| database::matches_filter(row, &key.rule, &db, &today))
            .cloned()
            .collect();
        let properties = match m.get("properties") {
            Some(Value::Object(props)) => props.clone(),
            _ => Map::new(),
        };
        if let Err(f) = keeps_match(&db, &key, &properties, arg_str(m, "title")) {
            return fail(f);
        }
        match found.as_slice() {
            [] => {
                let mut properties = properties;
                let title = match &key.stored {
                    Some(name) => {
                        if !properties.keys().any(|k| k.eq_ignore_ascii_case(name)) {
                            properties.insert(name.clone(), key.value.clone());
                        }
                        arg_str(m, "title").unwrap_or(UNTITLED).to_string()
                    }
                    None => {
                        arg_str(m, "title").map_or_else(|| value_text(&key.value), str::to_string)
                    }
                };
                let mut reply = self.create_in(m, &database.id, &db, &title, properties);
                mark_created(&mut reply, true);
                reply
            }
            [row] => self.upsert_existing(m, &database, &db, row, &properties),
            rows => {
                let candidates: Vec<Value> = rows
                    .iter()
                    .map(|row| {
                        let fields = self.page_fields(row);
                        json!({ "id": fields["id"], "path": fields["path"], "title": fields["title"] })
                    })
                    .collect();
                fail(
                    Failure::invalid(
                        "ambiguous_match",
                        format!(
                            "{} rows have {} equal to {}; nothing was written",
                            rows.len(),
                            key.name,
                            value_text(&key.value)
                        ),
                    )
                    .with("property", key.name.as_str())
                    .with("value", key.value.clone())
                    .with("candidates", candidates),
                )
            }
        }
    }

    /// The one row `upsert_row` matched: the values that differ are written against the row's current
    /// revision; when none differs nothing is written and the reply is `applied` with `noop: true`.
    fn upsert_existing(
        &mut self,
        m: &Map<String, Value>,
        database: &PageMeta,
        db: &DatabaseDef,
        row: &PageMeta,
        props: &Map<String, Value>,
    ) -> Value {
        let target = match self.write_target(&row.id, "row") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, &row.path, None, None),
        };
        let fail = |f: Failure| write_failure(&f, &target.path, None, Some(&target.info));
        let read = match self.vault.read_page(&PageRef::Id(row.id.clone())) {
            Ok(read) => read,
            Err(e) => return fail(vault_failure(&e, "row", &row.id)),
        };
        let fm = read.page.frontmatter.clone().unwrap_or_default();
        let converted = match convert_properties(&self.vault.index().state, db, props, Some(&fm)) {
            Ok(converted) => converted,
            Err(f) => return fail(f),
        };
        if let Err(f) = self.refuse_sub_item_cycle(database, db, row, props) {
            return fail(f);
        }
        let mut set = Map::new();
        let mut new_title: Option<String> = None;
        for (key, value) in converted {
            if !same_stored(fm.get(&key), &value) {
                set.insert(key, value);
            }
        }
        if let Some(title) = arg_str(m, "title") {
            let title = title.trim();
            if title.is_empty() || title.chars().count() > MAX_TITLE_LENGTH {
                return fail(
                    Failure::invalid(
                        "bad_title",
                        format!("title must be 1 to {MAX_TITLE_LENGTH} characters after trimming"),
                    )
                    .with("argument", "title"),
                );
            }
            if title != row.display_title() {
                let key = find_key(&fm, "title").unwrap_or("title");
                set.insert(key.to_string(), json!(title));
                new_title = Some(title.to_string());
            }
        }
        if let Some(content) = arg_str(m, "content") {
            let start = address::body_start(&read.page).min(read.bytes.len());
            let body = String::from_utf8_lossy(&read.bytes[start..]);
            if unified(&body) != unified(content) {
                return fail(
                    Failure::invalid(
                        "content_on_update",
                        format!(
                            "{} already exists and its body differs from content; upsert_row writes a body only when it creates the row",
                            row.path
                        ),
                    )
                    .with("argument", "content")
                    .with("path", row.path.as_str()),
                );
            }
        }
        let revision = read.revision.clone();
        let out = if set.is_empty() {
            WriteOutcome {
                outcome: Outcome::Applied,
                path: target.path.clone(),
                revision: Some(revision.clone()),
                base: Some(revision),
                against: None,
                against_class: None,
                noop: true,
                cleared: Vec::new(),
                conflict: None,
                code: None,
                message: None,
                results: Vec::new(),
                detail: None,
                warnings: read
                    .page
                    .doc
                    .as_ref()
                    .map(basa_core::rich_blocks::warnings)
                    .unwrap_or_default(),
            }
        } else {
            let request = self.request(
                m,
                &target.path,
                Some(revision),
                Change::FrontmatterPatch { set },
                Vec::new(),
            );
            self.vault.write(request)
        };
        let mut info = target.info.clone();
        if matches!(out.outcome, Outcome::Applied | Outcome::Merged)
            && let Some(title) = new_title
        {
            info.title = title;
        }
        let properties = if matches!(out.outcome, Outcome::Applied | Outcome::Merged) {
            if out.noop {
                Some(Value::Object(values_from_frontmatter(db, &fm)))
            } else {
                self.row_values_after(db, &target.info.id)
            }
        } else {
            None
        };
        let mut reply = render_outcome(
            &out,
            Some(&info),
            Extras {
                properties,
                ..Extras::default()
            },
        );
        mark_created(&mut reply, false);
        reply
    }
}

fn landed(reply: &Value) -> bool {
    matches!(
        reply.get("outcome").and_then(Value::as_str),
        Some("applied" | "merged")
    )
}

/// `created` on an `upsert_row` or `create_row` outcome that landed: whether the call made the row.
fn mark_created(reply: &mut Value, created: bool) {
    if landed(reply)
        && let Value::Object(reply) = reply
    {
        reply.insert("created".into(), json!(created));
    }
}

/// What `upsert_row` looks rows up by: the `list_rows` filter `{property, op: "is", value}`.
struct MatchKey {
    rule: FilterRule,
    /// The property as the caller wrote it.
    name: String,
    /// The property's own name when a stored property is matched; `None` when the match is on `title`.
    stored: Option<String>,
    value: Value,
}

fn parse_match(
    state: &WorkspaceState,
    db: &DatabaseDef,
    m: &Map<String, Value>,
) -> Result<MatchKey, Failure> {
    let Some(Value::Object(object)) = m.get("match") else {
        return Err(Failure::bad_argument("match", "match must be an object"));
    };
    reject_unknown_keys(object, &["property", "value"], "match")?;
    let name = object
        .get("property")
        .and_then(Value::as_str)
        .ok_or_else(|| Failure::bad_argument("match", "match needs a property name"))?;
    let value = match object.get("value") {
        Some(v @ Value::Number(_)) => v.clone(),
        Some(Value::String(s)) if !s.trim().is_empty() => Value::String(s.clone()),
        _ => {
            return Err(Failure::bad_argument(
                "match",
                "match.value must be a non-empty string or a number: an empty value would match every row that has none",
            ));
        }
    };
    let stored = if name == TITLE_PROP {
        None
    } else {
        let def = find_prop(db, name).ok_or_else(|| unknown_property(db, name))?;
        if def.is_read_only() {
            return Err(computed_refusal(state, def));
        }
        Some(def.name.clone())
    };
    let rule = parse_filters(
        db,
        &[json!({ "property": name, "op": "is", "value": value })],
    )?
    .remove(0);
    Ok(MatchKey {
        rule,
        name: name.to_string(),
        stored,
        value,
    })
}

/// An upsert must leave its row matching `key`, or a replay would find no row and create another one.
/// `properties` (or `title`, for a match on the title) may repeat the match value but not change it.
/// Every key of `properties` that names the match property is checked, so a second spelling cannot slip past.
fn keeps_match(
    db: &DatabaseDef,
    key: &MatchKey,
    properties: &Map<String, Value>,
    title: Option<&str>,
) -> Result<(), Failure> {
    let given = match &key.stored {
        Some(name) => properties
            .iter()
            .filter(|(k, _)| find_prop(db, k).is_some_and(|def| &def.name == name))
            .map(|(_, v)| v)
            .find(|v| !still_matches(v, &key.value))
            .cloned(),
        None => title
            .map(|t| Value::String(t.trim().to_string()))
            .filter(|t| !still_matches(t, &key.value)),
    };
    match given {
        Some(value) => Err(Failure::invalid(
            "match_conflict",
            format!(
                "the call sets {} to {} but matches on {}; an upsert cannot change the value it matches on, \
or repeating it would create another row. Use update_row to change {}",
                key.name,
                value_text(&value),
                value_text(&key.value),
                key.name
            ),
        )
        .with("property", key.name.as_str())
        .with("value", key.value.clone())
        .with("given", value)),
        _ => Ok(()),
    }
}

/// Whether a row holding `given` is still found by the match on `wanted`. The `is` filter compares strings
/// ignoring letter case (select, date, title and text alike), so a call may correct the case of the matched value;
/// numbers compare exactly. Anything else, an array or `null` included, is a different value.
fn still_matches(given: &Value, wanted: &Value) -> bool {
    match (given, wanted) {
        (Value::String(a), Value::String(b)) => a.to_lowercase() == b.to_lowercase(),
        _ => given == wanted,
    }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Line endings and trailing newlines do not make a body differ.
fn unified(text: &str) -> String {
    text.replace("\r\n", "\n")
        .trim_end_matches('\n')
        .to_string()
}

/// Whether the row already stores `wanted` (a frontmatter form from `convert_properties`) for a key: a
/// cleared value and an absent key are the same, and `1` is `1.0`.
fn same_stored(current: Option<&Value>, wanted: &Value) -> bool {
    match (current, wanted) {
        (None | Some(Value::Null), Value::Null) => true,
        (Some(Value::Number(a)), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Some(a), b) => a == b,
        (None, _) => false,
    }
}

pub(super) fn unknown_property(db: &DatabaseDef, name: &str) -> Failure {
    let names: Vec<&str> = db.properties.iter().map(|p| p.name.as_str()).collect();
    Failure::invalid(
        "unknown_property",
        format!(
            "the database has no property {name}; its properties are {}",
            names.join(", ")
        ),
    )
    .with("name", name)
    .with("properties", json!(names))
}

fn prop_type_str(kind: PropType) -> &'static str {
    database::type_name(kind)
}

/// The database and forward property a reverse relation mirrors: `(database title, property name)`.
fn reverse_source<'a>(state: &'a WorkspaceState, prop: &PropDef) -> Option<(&'a str, &'a str)> {
    let relation = prop.relation.as_ref()?;
    let forward_id = relation.reverse_of.as_ref()?;
    let source = state.pages.get(relation.database.as_ref()?)?;
    let forward = source
        .database
        .as_ref()?
        .properties
        .iter()
        .find(|p| p.id == *forward_id)?;
    Some((source.display_title(), &forward.name))
}

fn properties_schema(state: &WorkspaceState, meta: &PageMeta, db: &DatabaseDef) -> Vec<Value> {
    db.properties
        .iter()
        .map(|p| property_schema(state, &meta.id, db, p))
        .collect()
}

/// The property schema shared by `list_rows` and `describe_database`.
pub(super) fn property_schema(
    state: &WorkspaceState,
    db_id: &str,
    db: &DatabaseDef,
    p: &PropDef,
) -> Value {
    let mut s = Map::new();
    s.insert("id".into(), json!(p.id));
    s.insert("name".into(), json!(p.name));
    s.insert("type".into(), json!(prop_type_str(p.kind)));
    s.insert(
        "options".into(),
        json!(
            p.options
                .iter()
                .map(|o| o.name.as_str())
                .collect::<Vec<_>>()
        ),
    );
    s.insert("option_details".into(), json!(p.options));
    s.insert("computed".into(), json!(p.is_read_only()));
    if let Some(prefix) = &p.prefix {
        s.insert("prefix".into(), json!(prefix));
    }
    if let Some(formula) = &p.formula {
        s.insert("formula".into(), json!(formula));
    }
    if let Some(result) = &p.result {
        s.insert("result".into(), json!(result));
    }
    if let Some(format) = &p.number_format {
        s.insert("number_format".into(), json!(format));
    }
    if let Some(currency) = &p.currency {
        s.insert("currency".into(), json!(currency));
    }
    if let Some(decimals) = p.decimals {
        s.insert("decimals".into(), json!(decimals));
    }
    if let Some(format) = &p.date_format {
        s.insert("date_format".into(), json!(format));
    }
    if let Some(description) = &p.description {
        s.insert("description".into(), json!(description));
    }
    if let Some(button) = &p.button {
        s.insert("button".into(), button.clone());
    }
    if let Some(relation) = &p.relation {
        let mut r = Map::new();
        if let Some(id) = &relation.database {
            r.insert("database_id".into(), json!(id));
            if let Some(target) = state.pages.get(id) {
                r.insert("database".into(), json!(target.display_title()));
                if relation.reverse_of.is_none()
                    && let Some(partner) = target.database.as_ref().and_then(|db| {
                        db.properties.iter().find(|other| {
                            other.is_reverse_relation()
                                && other.relation.as_ref().is_some_and(|r| {
                                    r.database.as_deref() == Some(db_id)
                                        && r.reverse_of.as_deref() == Some(p.id.as_str())
                                })
                        })
                    })
                {
                    r.insert("partner_id".into(), json!(partner.id));
                    r.insert("partner".into(), json!(partner.name));
                }
            }
        }
        if let Some(id) = &relation.reverse_of {
            r.insert("partner_id".into(), json!(id));
        }
        if let Some((_, forward)) = reverse_source(state, p) {
            r.insert("reverse_of".into(), json!(forward));
            r.insert("partner".into(), json!(forward));
        }
        if let Some(limit) = relation.limit {
            r.insert("limit".into(), json!(limit));
        }
        s.insert("relation".into(), Value::Object(r));
    }
    if let Some(rollup) = &p.rollup {
        let relation = db.properties.iter().find(|r| r.id == rollup.relation);
        let target = relation
            .and_then(|r| r.relation.as_ref())
            .and_then(|r| r.database.as_ref())
            .and_then(|id| state.pages.get(id))
            .and_then(|page| page.database.as_ref());
        let property = match target {
            _ if rollup.property == TITLE_PROP => "title".to_string(),
            Some(target) => target
                .properties
                .iter()
                .find(|t| t.id == rollup.property)
                .map_or_else(|| rollup.property.clone(), |t| t.name.clone()),
            None => rollup.property.clone(),
        };
        s.insert(
            "rollup".into(),
            json!({
                "relation": relation.map_or_else(|| rollup.relation.clone(), |r| r.name.clone()),
                "property": property,
                "function": rollup.function,
            }),
        );
    }
    Value::Object(s)
}

/// One property value as JSON: names for select options, `null` when empty (section 4.9).
fn prop_json(def: &PropDef, value: &PropValue) -> Value {
    let option_name = |text: &str| -> String {
        def.options
            .iter()
            .find(|o| o.id == text)
            .or_else(|| {
                def.options
                    .iter()
                    .find(|o| o.name.eq_ignore_ascii_case(text))
            })
            .map_or_else(|| text.to_string(), |o| o.name.clone())
    };
    match (def.kind, value) {
        (PropType::Formula | PropType::Rollup | PropType::Button, _) => Value::Null,
        (PropType::Checkbox, PropValue::Bool(b)) => Value::Bool(*b),
        (PropType::Checkbox, _) => Value::Bool(false),
        (_, PropValue::Null) => Value::Null,
        (PropType::Select, PropValue::Text(s)) if !s.is_empty() => Value::String(option_name(s)),
        (PropType::MultiSelect, PropValue::List(items)) if !items.is_empty() => Value::Array(
            items
                .iter()
                .map(|i| Value::String(option_name(i)))
                .collect(),
        ),
        (_, PropValue::Bool(b)) => Value::Bool(*b),
        (_, PropValue::Number(n)) => num(*n),
        (_, PropValue::Text(s)) if !s.is_empty() => Value::String(s.clone()),
        (_, PropValue::List(items)) if !items.is_empty() => json!(items),
        _ => Value::Null,
    }
}

/// A row's values by property name, from its index entry.
pub(super) fn row_values(db: &DatabaseDef, row: &PageMeta) -> Map<String, Value> {
    db.properties
        .iter()
        .map(|p| {
            let value = row
                .properties
                .get(&p.id)
                .or_else(|| row.properties.get(&p.name))
                .cloned()
                .unwrap_or(PropValue::Null);
            (p.name.clone(), prop_json(p, &value))
        })
        .collect()
}

/// The cells the row does not store: a formula, a rollup and a reverse relation are computed for
/// `today` over the workspace (a failing one is `{"error": message}`), a created or edited time is
/// shown in UTC.
pub(super) fn computed_values(
    db: &DatabaseDef,
    row: &PageMeta,
    fx: &Formulas,
    values: &mut Map<String, Value>,
) {
    for p in &db.properties {
        let cell = match p.kind {
            PropType::Formula | PropType::Rollup => computed_cell(fx, row, p),
            PropType::Relation if p.is_reverse_relation() => computed_cell(fx, row, p),
            PropType::Created | PropType::Edited => Value::String(database::format_value(
                Some(p),
                &database::value_of(row, &p.id, Some(db)),
            )),
            _ => continue,
        };
        values.insert(p.name.clone(), cell);
    }
}

fn computed_cell(fx: &Formulas, row: &PageMeta, p: &PropDef) -> Value {
    match fx.computed(row, p) {
        Ok(PropValue::Bool(b)) => Value::Bool(b),
        Ok(PropValue::Number(n)) => num(n),
        Ok(PropValue::Text(s)) if !s.is_empty() => Value::String(s),
        Ok(PropValue::List(items)) if !items.is_empty() => json!(items),
        Ok(_) => Value::Null,
        Err(e) => json!({ "error": e.message }),
    }
}

pub(super) fn prop_value_of_json(value: &Value) -> PropValue {
    match value {
        Value::Bool(b) => PropValue::Bool(*b),
        Value::Number(n) => PropValue::Number(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => PropValue::Text(s.clone()),
        Value::Array(items) => PropValue::List(
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
        ),
        _ => PropValue::Null,
    }
}

/// A row's values by property name, from its frontmatter as just written.
fn values_from_frontmatter(db: &DatabaseDef, fm: &Map<String, Value>) -> Map<String, Value> {
    db.properties
        .iter()
        .map(|p| {
            let value = find_key(fm, &p.name)
                .and_then(|k| fm.get(k))
                .map_or(PropValue::Null, prop_value_of_json);
            (p.name.clone(), prop_json(p, &value))
        })
        .collect()
}

pub(super) fn find_view<'a>(db: &'a DatabaseDef, name: &str) -> Result<&'a ViewDef, Failure> {
    db.views
        .iter()
        .find(|v| v.id == name)
        .or_else(|| db.views.iter().find(|v| v.name == name))
        .or_else(|| db.views.iter().find(|v| v.name.eq_ignore_ascii_case(name)))
        .ok_or_else(|| Failure::bad_argument("view", format!("the database has no view {name}")))
}

/// A property by name, exactly and then ignoring case (section 4.10); `title` is the row's title.
pub(super) fn find_prop<'a>(db: &'a DatabaseDef, name: &str) -> Option<&'a PropDef> {
    db.properties.iter().find(|p| p.name == name).or_else(|| {
        db.properties
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    })
}

pub(super) fn can_group(prop: &PropDef) -> bool {
    matches!(
        prop.kind,
        PropType::Select | PropType::MultiSelect | PropType::Checkbox
    ) || (prop.kind == PropType::Formula && prop.result.as_deref() == Some("checkbox"))
}

fn property_error<'a>(
    reason: &str,
    message: String,
    argument: &str,
    name: &str,
    allowed: impl Iterator<Item = &'a str>,
) -> Failure {
    Failure::invalid(reason, message)
        .with("argument", argument)
        .with("name", name)
        .with("allowed_properties", json!(allowed.collect::<Vec<_>>()))
}

pub(super) fn group_property<'a>(
    db: &'a DatabaseDef,
    name: &str,
    argument: &str,
) -> Result<&'a str, Failure> {
    let prop = find_prop(db, name);
    if let Some(prop) = prop.filter(|p| can_group(p)) {
        return Ok(&prop.id);
    }
    let (reason, message) = if prop.is_some() {
        (
            "not_groupable",
            format!("{name} cannot be used for grouping"),
        )
    } else {
        (
            "unknown_property",
            format!("the database has no property {name}"),
        )
    };
    Err(property_error(
        reason,
        message,
        argument,
        name,
        db.properties
            .iter()
            .filter(|p| can_group(p))
            .map(|p| p.name.as_str()),
    ))
}

struct Calculation<'a> {
    prop: Option<&'a PropDef>,
    function: &'static str,
    core_function: &'static str,
}

fn parse_aggregates<'a>(
    db: &'a DatabaseDef,
    items: &[Value],
) -> Result<Vec<Calculation<'a>>, Failure> {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let here = format!("aggregate[{i}]");
            let object = item.as_object().expect("validated as an array of objects");
            reject_unknown_keys(object, &["property", "fn"], &here)?;
            let name = arg_str(object, "property")
                .ok_or_else(|| Failure::bad_argument(&here, format!("{here} needs a property")))?;
            let prop = if name == TITLE_PROP {
                None
            } else {
                Some(find_prop(db, name).ok_or_else(|| {
                    property_error(
                        "unknown_property",
                        format!("the database has no property {name}"),
                        &format!("{here}.property"),
                        name,
                        std::iter::once(TITLE_PROP)
                            .chain(db.properties.iter().map(|p| p.name.as_str())),
                    )
                })?)
            };
            let &(function, core_function) = AGGREGATE_FNS
                .iter()
                .find(|(name, _)| Some(*name) == arg_str(object, "fn"))
                .ok_or_else(|| {
                    let allowed = AGGREGATE_FNS
                        .iter()
                        .map(|&(name, _)| name)
                        .collect::<Vec<_>>();
                    Failure::bad_argument(
                        &format!("{here}.fn"),
                        format!("{here}.fn is one of {}", allowed.join(", ")),
                    )
                })?;
            Ok(Calculation {
                prop,
                function,
                core_function,
            })
        })
        .collect()
}

fn calculate(
    fx: &Formulas,
    rows: &[&PageMeta],
    requests: &[Calculation],
) -> Result<Vec<Value>, Failure> {
    let mut values = HashMap::<&str, Vec<_>>::new();
    requests
        .iter()
        .enumerate()
        .map(|(i, request)| {
            let prop = request.prop;
            let id = prop.map_or(TITLE_PROP, |p| p.id.as_str());
            let name = prop.map_or(TITLE_PROP, |p| p.name.as_str());
            let kind = prop.map_or("title", database::result_type);
            let cells = values
                .entry(id)
                .or_insert_with(|| rows.iter().map(|row| fx.cell(row, id)).collect());
            let value = aggregate::aggregate(request.core_function, Some(kind), prop, cells)
                .map_err(|message| {
                    Failure::bad_argument(&format!("aggregate[{i}].fn"), message).with("name", name)
                })?;
            let value = match value {
                PropValue::Number(n) => num(n),
                other => json!(other),
            };
            Ok(json!({ "property": name, "fn": request.function, "value": value }))
        })
        .collect()
}

pub(super) fn parse_filters(db: &DatabaseDef, items: &[Value]) -> Result<Vec<FilterRule>, Failure> {
    let mut rules = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let here = format!("filter[{i}]");
        let object = item.as_object().expect("validated as an array of objects");
        reject_unknown_keys(object, &["property", "op", "value"], &here)?;
        let name = object
            .get("property")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::bad_argument(&here, format!("{here} needs a property")))?;
        let op = object
            .get("op")
            .and_then(Value::as_str)
            .filter(|op| FILTER_OPS.contains(op))
            .ok_or_else(|| {
                Failure::bad_argument(
                    &here,
                    format!("{here}.op is one of {}", FILTER_OPS.join(", ")),
                )
            })?;
        let def = if name == TITLE_PROP {
            None
        } else {
            Some(find_prop(db, name).ok_or_else(|| {
                Failure::invalid(
                    "unknown_property",
                    format!("the database has no property {name}"),
                )
                .with("name", name)
            })?)
        };
        let mut value = object
            .get("value")
            .map_or(PropValue::Null, prop_value_of_json);
        // The index keeps select options by id; callers name them.
        if let (Some(def), PropValue::Text(text)) = (def, &value)
            && matches!(def.kind, PropType::Select | PropType::MultiSelect)
            && let Some(option) = def
                .options
                .iter()
                .find(|o| o.name.eq_ignore_ascii_case(text))
        {
            value = PropValue::Text(option.id.clone());
        }
        rules.push(FilterRule {
            id: format!("f{i}"),
            prop: def.map_or_else(|| TITLE_PROP.to_string(), |d| d.id.clone()),
            op: op.to_string(),
            value,
            relative: None,
        });
    }
    Ok(rules)
}

pub(super) fn parse_sorts(db: &DatabaseDef, items: &[Value]) -> Result<Vec<SortRule>, Failure> {
    let mut sorts = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let here = format!("sort[{i}]");
        let object = item.as_object().expect("validated as an array of objects");
        reject_unknown_keys(object, &["property", "dir"], &here)?;
        let name = object
            .get("property")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::bad_argument(&here, format!("{here} needs a property")))?;
        let Some(dir @ ("asc" | "desc")) = object.get("dir").and_then(Value::as_str) else {
            return Err(Failure::bad_argument(
                &here,
                format!("{here}.dir is asc or desc"),
            ));
        };
        let prop = if name == TITLE_PROP {
            TITLE_PROP.to_string()
        } else {
            find_prop(db, name)
                .ok_or_else(|| {
                    Failure::invalid(
                        "unknown_property",
                        format!("the database has no property {name}"),
                    )
                    .with("name", name)
                })?
                .id
                .clone()
        };
        sorts.push(SortRule {
            prop,
            dir: dir.to_string(),
        });
    }
    Ok(sorts)
}

/// Validate property values against the schema and turn them into frontmatter entries
/// (`null` clears or removes). The key is the row's existing spelling when it has one.
pub(super) fn convert_properties(
    state: &WorkspaceState,
    db: &DatabaseDef,
    props: &Map<String, Value>,
    existing: Option<&Map<String, Value>>,
) -> Result<Vec<(String, Value)>, Failure> {
    let mut out = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (name, value) in props {
        if name.eq_ignore_ascii_case("id") || name.eq_ignore_ascii_case("order") {
            return Err(Failure::invalid(
                "managed_key",
                format!("{name} is managed by Basa and cannot be set"),
            )
            .with("name", name.as_str()));
        }
        let def = find_prop(db, name).ok_or_else(|| unknown_property(db, name))?;
        if def.is_read_only() {
            return Err(computed_refusal(state, def));
        }
        // two spellings of one property ("Company" and "company") would leave the written value to key order
        if seen.contains(&def.name.as_str()) {
            return Err(Failure::invalid(
                "duplicate_property",
                format!(
                    "properties names {} more than once (in different letter case); give it once",
                    def.name
                ),
            )
            .with("argument", "properties")
            .with("property", def.name.as_str()));
        }
        seen.push(&def.name);
        let converted = property_to_frontmatter(def, value)?;
        let key = existing
            .and_then(|fm| find_key(fm, &def.name))
            .map_or_else(|| def.name.clone(), str::to_string);
        out.push((key, converted));
    }
    Ok(out)
}

/// `invalid`, `computed_property`: the door never writes a value the property computes. A reverse
/// relation names the forward property and database to set instead.
fn computed_refusal(state: &WorkspaceState, def: &PropDef) -> Failure {
    let why = if def.kind == PropType::Id {
        "assigned by Basa"
    } else {
        "computed"
    };
    let mut failure = Failure::invalid(
        "computed_property",
        format!("{} is {why} and cannot be set", def.name),
    )
    .with("name", def.name.as_str())
    .with("type", prop_type_str(def.kind));
    if def.is_reverse_relation()
        && let Some((database, property)) = reverse_source(state, def)
    {
        failure = failure
            .with("forward_property", property)
            .with("forward_database", database);
    }
    failure
}

fn property_to_frontmatter(def: &PropDef, value: &Value) -> Result<Value, Failure> {
    let bad = |expected: &str| {
        Failure::invalid(
            "bad_value",
            format!("{} takes {expected}, not {}", def.name, clip_value(value)),
        )
        .with("name", def.name.as_str())
        .with("type", prop_type_str(def.kind))
        .with("value", value.clone())
        .with("expected", expected)
    };
    if value.is_null() {
        return Ok(Value::Null);
    }
    let option = |text: &str| -> Result<Value, Failure> {
        def.options
            .iter()
            .find(|o| o.name == text)
            .or_else(|| {
                def.options
                    .iter()
                    .find(|o| o.name.eq_ignore_ascii_case(text))
            })
            .map(|o| Value::String(o.name.clone()))
            .ok_or_else(|| {
                let names: Vec<String> = def.options.iter().map(|o| o.name.clone()).collect();
                let allowed = if names.is_empty() {
                    "the property has no options".to_string()
                } else {
                    format!("the options are {}", names.join(", "))
                };
                Failure::invalid(
                    "unknown_option",
                    format!("{} has no option {text:?}; {allowed}", def.name),
                )
                .with("name", def.name.as_str())
                .with("type", prop_type_str(def.kind))
                .with("value", text)
                .with("options", json!(names))
            })
    };
    match def.kind {
        PropType::Text | PropType::Url => value
            .is_string()
            .then(|| value.clone())
            .ok_or_else(|| bad("a string")),
        PropType::Number => value
            .is_number()
            .then(|| value.clone())
            .ok_or_else(|| bad("a number")),
        PropType::Checkbox => match value {
            Value::Bool(true) => Ok(Value::Bool(true)),
            Value::Bool(false) => Ok(Value::Null),
            _ => Err(bad("true or false")),
        },
        PropType::Date => match value.as_str() {
            Some(d) if valid_date(d) => Ok(value.clone()),
            _ => Err(bad("a date YYYY-MM-DD")),
        },
        PropType::Select => option(value.as_str().ok_or_else(|| bad("an option name"))?),
        PropType::MultiSelect => {
            let items = value
                .as_array()
                .ok_or_else(|| bad("an array of option names"))?;
            let names = items
                .iter()
                .map(|v| option(v.as_str().ok_or_else(|| bad("an array of option names"))?))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(if names.is_empty() {
                Value::Null
            } else {
                Value::Array(names)
            })
        }
        PropType::Relation => {
            let items = value
                .as_array()
                .filter(|a| a.iter().all(Value::is_string))
                .ok_or_else(|| bad("an array of link targets"))?;
            Ok(if items.is_empty() {
                Value::Null
            } else {
                value.clone()
            })
        }
        PropType::Formula
        | PropType::Created
        | PropType::Edited
        | PropType::Rollup
        | PropType::Button
        | PropType::Id => unreachable!("refused as read-only before this"),
    }
}

/// A value for a refusal message: its JSON, cut at 60 characters.
fn clip_value(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() <= 60 {
        return text;
    }
    let cut: String = text.chars().take(60).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> DatabaseDef {
        use basa_core::model::SelectOption;
        let opt = |id: &str, name: &str| SelectOption {
            id: id.into(),
            name: name.into(),
            color: "gray".into(),
        };
        let prop = |id: &str, name: &str, kind, options| PropDef {
            id: id.into(),
            name: name.into(),
            kind,
            options,
            ..PropDef::default()
        };
        DatabaseDef {
            properties: vec![
                prop(
                    "p1",
                    "Status",
                    PropType::Select,
                    vec![opt("o1", "Applied"), opt("o2", "Interview")],
                ),
                prop("p2", "Company", PropType::Text, vec![]),
                prop("p3", "Applied", PropType::Date, vec![]),
                prop("p4", "Done", PropType::Checkbox, vec![]),
                prop(
                    "p5",
                    "Skills",
                    PropType::MultiSelect,
                    vec![opt("o3", "Rust"), opt("o4", "Go")],
                ),
                prop("p6", "Calc", PropType::Formula, vec![]),
            ],
            views: vec![],
            ..DatabaseDef::default()
        }
    }

    #[test]
    fn property_values_are_checked_against_the_schema() {
        let db = tracker();
        let ok = |v: Value| {
            convert_properties(
                &WorkspaceState::default(),
                &db,
                v.as_object().unwrap(),
                None,
            )
            .map_err(|f| f.reason)
        };
        assert_eq!(
            ok(json!({"status":"interview","Company":"Acme","Done":false,"Skills":["go"],"Applied":null}))
                .unwrap(),
            vec![
                ("Status".to_string(), json!("Interview")),
                ("Company".to_string(), json!("Acme")),
                ("Done".to_string(), Value::Null),
                ("Skills".to_string(), json!(["Go"])),
                ("Applied".to_string(), Value::Null),
            ]
        );
        assert_eq!(ok(json!({"Status":"Offer"})).unwrap_err(), "unknown_option");
        assert_eq!(ok(json!({"Nope":1})).unwrap_err(), "unknown_property");
        assert_eq!(ok(json!({"id":"x"})).unwrap_err(), "managed_key");
        assert_eq!(ok(json!({"Order":"x"})).unwrap_err(), "managed_key");
        assert_eq!(ok(json!({"Calc":1})).unwrap_err(), "computed_property");
        assert_eq!(
            ok(json!({"Applied":"2026-02-30"})).unwrap_err(),
            "bad_value"
        );
        assert_eq!(ok(json!({"Company":5})).unwrap_err(), "bad_value");
        let f = convert_properties(
            &WorkspaceState::default(),
            &db,
            json!({"Status":"Offer"}).as_object().unwrap(),
            None,
        )
        .unwrap_err();
        assert_eq!(f.detail["options"], json!(["Applied", "Interview"]));
    }

    #[test]
    fn a_refusal_names_the_property_the_value_and_the_allowed_options() {
        let db = tracker();
        let refuse = |v: Value| {
            convert_properties(
                &WorkspaceState::default(),
                &db,
                v.as_object().unwrap(),
                None,
            )
            .unwrap_err()
        };
        let option = refuse(json!({"Status":"Offr"}));
        assert_eq!(
            option.message,
            "Status has no option \"Offr\"; the options are Applied, Interview"
        );
        assert_eq!(option.detail["value"], "Offr");
        assert_eq!(option.detail["type"], "select");
        let many = refuse(json!({"Skills":["Rust","Cobol"]}));
        assert!(
            many.message.contains("Skills has no option \"Cobol\""),
            "{}",
            many.message
        );
        assert_eq!(many.detail["options"], json!(["Rust", "Go"]));
        let wrong = refuse(json!({"Company":5}));
        assert_eq!(wrong.message, "Company takes a string, not 5");
        assert_eq!(wrong.detail["expected"], "a string");
        let property = refuse(json!({"Nope":1}));
        assert!(
            property.message.contains("Status, Company"),
            "{}",
            property.message
        );
        assert_eq!(property.detail["properties"][0], "Status");
    }

    #[test]
    fn stored_values_compare_after_conversion() {
        assert!(same_stored(None, &Value::Null));
        assert!(same_stored(Some(&Value::Null), &Value::Null));
        assert!(!same_stored(None, &json!("x")));
        assert!(same_stored(Some(&json!(1)), &json!(1.0)));
        assert!(same_stored(Some(&json!(["a", "b"])), &json!(["a", "b"])));
        assert!(!same_stored(Some(&json!(["a", "b"])), &json!(["b", "a"])));
        assert!(!same_stored(Some(&json!("x")), &Value::Null));
    }

    #[test]
    fn row_values_name_options_and_null_empty_values() {
        let db = tracker();
        let mut row = PageMeta::new("r".into(), None, "Tracker/Row.md".into());
        row.properties
            .insert("p1".into(), PropValue::Text("o2".into()));
        row.properties
            .insert("Company".into(), PropValue::Text("Acme".into()));
        row.properties
            .insert("p5".into(), PropValue::List(vec!["o4".into()]));
        let values = row_values(&db, &row);
        assert_eq!(values["Status"], "Interview");
        assert_eq!(values["Company"], "Acme");
        assert_eq!(values["Applied"], Value::Null);
        assert_eq!(values["Done"], false);
        assert_eq!(values["Skills"], json!(["Go"]));
        assert_eq!(values["Calc"], Value::Null);
        let fm = json!({"Status":"Applied","company":"Acme"});
        let from_file = values_from_frontmatter(&db, fm.as_object().unwrap());
        assert_eq!(from_file["Status"], "Applied");
        assert_eq!(from_file["Company"], "Acme");
    }

    #[test]
    fn filters_translate_names_to_ids() {
        let db = tracker();
        let rules = parse_filters(
            &db,
            &[
                json!({"property":"status","op":"is","value":"applied"}),
                json!({"property":"title","op":"contains","value":"x"}),
            ],
        )
        .unwrap();
        assert_eq!(rules[0].prop, "p1");
        assert_eq!(rules[0].value, PropValue::Text("o1".into()));
        assert_eq!(rules[1].prop, TITLE_PROP);
        assert!(
            parse_filters(&db, &[json!({"property":"Status","op":"like","value":"x"})]).is_err()
        );
        assert_eq!(
            parse_filters(&db, &[json!({"property":"Nope","op":"is"})])
                .unwrap_err()
                .reason,
            "unknown_property"
        );
        let sorts = parse_sorts(&db, &[json!({"property":"Company","dir":"desc"})]).unwrap();
        assert_eq!(sorts[0].prop, "p2");
        assert!(parse_sorts(&db, &[json!({"property":"Company","dir":"up"})]).is_err());
    }
}
