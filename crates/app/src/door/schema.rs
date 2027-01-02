//! `create_database`, `add_property`, `update_property` and `save_view` (spec/AGENT-API.md 4.30 to 4.32): a database's schema, for a
//! writer the person granted it. Each is one write of the database page's `database:` key, planned by the
//! core's `database.set` (`commands::plan`, the command the app sends) and run through `Vault::write` with the
//! caller's `base_revision`, so a stale base merges or conflicts as every other write of a page does. The rows of
//! a database hold their values under the property's name, so a rename or a type change then rewrites those rows
//! (`update_property`), each as a write of its own, after the database page has landed. `create_database` makes a
//! new database page with the properties and views those tools would add to it.

use super::Door;
use super::args::{
    arg_bool, arg_int, arg_str, now_ms, parse_resolves, reject_unknown_keys, validate_args,
};
use super::pages::empty_database;
use super::replies::{Extras, Failure, from_rejection, render_outcome, write_failure};
use super::rows::{
    find_prop, group_property, parse_filters, parse_sorts, property_schema, unknown_property,
};
use super::table::{PROPERTY_ENTRY, VIEW_ENTRY};
use basa_core::commands::{self, Command, PageFile, PageFiles, Planned};
use basa_core::database::{self, TITLE_PROP, convert_value, options_from_values, row_ids};
use basa_core::frontmatter::{BASA_KEYS, find_key};
use basa_core::model::{
    COLORS, DatabaseDef, PropDef, PropType, PropValue, RelationDef, SelectOption, UNTITLED, ViewDef,
};
use basa_core::ops::{Change, OnConflict, Outcome, Snapshot, WriteRequest};
use basa_core::page_file::{read_property, reserved_property_name, write_property};
use basa_vault::session::PageRef;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// What `add_property` and `create_database` make: `PROPERTY_TYPES`, IDs, relations, and the two pairs of self
/// relations a database keeps sub-items and dependencies in. Formula, rollup, button, created and edited
/// properties are set up in the app.
pub const NEW_PROPERTY_TYPES: &[&str] = &[
    "text",
    "number",
    "select",
    "multiSelect",
    "date",
    "checkbox",
    "url",
    "id",
    "relation",
    "subItems",
    "dependencies",
];

/// The property types `update_property` converts between.
pub const PROPERTY_TYPES: &[&str] = &[
    "text",
    "number",
    "select",
    "multiSelect",
    "date",
    "checkbox",
    "url",
];

const MAX_NAME: usize = 200;
const MAX_PREFIX: usize = 32;

fn stores_text_value(kind: PropType) -> bool {
    matches!(
        kind,
        PropType::Text
            | PropType::Number
            | PropType::Select
            | PropType::MultiSelect
            | PropType::Date
            | PropType::Checkbox
            | PropType::Url
    )
}

fn has_options(kind: PropType) -> bool {
    matches!(kind, PropType::Select | PropType::MultiSelect)
}

/// How a row follows a property's change.
enum Move {
    /// The value stays as the file holds it, under the property's new name.
    Raw,
    /// The value is written again from this typed value under the new definition.
    Typed(PropValue),
}

struct RowRewrite {
    /// The property's name before the call: the key the rows hold today.
    old_name: String,
    /// The property after the call.
    new: PropDef,
    moves: Vec<(String, Move)>,
}

/// What a schema tool asks to write.
struct Edit {
    database: DatabaseDef,
    /// Fields of the reply when the write lands: `property`, or `view` and `created`.
    reply: Map<String, Value>,
    rows: Option<RowRewrite>,
    /// The other side of a new relation, which goes to another database after this one has landed.
    reverse: Option<ForeignReverse>,
}

/// A relation's reverse side and the id of the database that takes it.
type ForeignReverse = (String, PropDef);

/// The properties one call of `add_property` adds.
struct Added {
    property: PropDef,
    /// The reverse side of a relation, already in this database.
    reverse: Option<PropDef>,
    /// The reverse side of a relation to another database.
    foreign: Option<ForeignReverse>,
}

type Plan = fn(&Door, &Map<String, Value>, &str, &DatabaseDef) -> Result<Edit, Failure>;

/// Lowercase ASCII letters and digits of `text` joined by `-`, at most 48 characters; `fallback` when none remain.
fn slug(text: &str, fallback: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(48);
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        fallback.to_string()
    } else {
        out.to_string()
    }
}

/// `base`, or `base-2`, `base-3` ... the first that `taken` does not name.
fn unique(base: String, taken: &dyn Fn(&str) -> bool) -> String {
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| !taken(candidate))
        .expect("an unbounded range has a free name")
}

fn clean_name(raw: &str, argument: &str, what: &str) -> Result<String, Failure> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(Failure::invalid(
            "bad_name",
            format!("{what} must be 1 to {MAX_NAME} characters without control characters"),
        )
        .with("argument", argument));
    }
    Ok(name.to_string())
}

fn check_property_name(db: &DatabaseDef, name: &str, own: Option<&str>) -> Result<(), Failure> {
    if reserved_property_name(name)
        || name.eq_ignore_ascii_case(TITLE_PROP)
        || BASA_KEYS.iter().any(|key| name.eq_ignore_ascii_case(key))
    {
        let instead = if name.eq_ignore_ascii_case("id") {
            "; every page already has an id key, so name an ID column something like Item ID"
        } else {
            ""
        };
        return Err(Failure::invalid(
            "managed_key",
            format!("{name} is managed by Basa and cannot name a property{instead}"),
        )
        .with("name", name));
    }
    if db
        .properties
        .iter()
        .any(|p| Some(p.id.as_str()) != own && p.name.eq_ignore_ascii_case(name))
    {
        return Err(Failure::invalid(
            "property_exists",
            format!("the database already has a property named {name} (names are compared ignoring letter case)"),
        )
        .with("name", name));
    }
    Ok(())
}

/// A stable id for a new property of `db`, made from its name.
fn property_id(db: &DatabaseDef, name: &str) -> String {
    unique(slug(name, "property"), &|id| {
        db.properties.iter().any(|p| p.id == id) || matches!(id, "title" | "created" | "updated")
    })
}

/// Adds `prop` to `db`: a view that lists its columns shows it, as in the app.
fn append_property(db: &mut DatabaseDef, prop: PropDef) {
    for view in &mut db.views {
        if let Some(shown) = &mut view.properties {
            shown.push(prop.id.clone());
        }
    }
    db.properties.push(prop);
}

/// A relation property named `name` of `db`, to the rows of `target`.
fn relation(
    db: &DatabaseDef,
    name: String,
    target: String,
    reverse_of: Option<String>,
    limit: Option<u32>,
) -> PropDef {
    PropDef {
        id: property_id(db, &name),
        name,
        kind: PropType::Relation,
        relation: Some(RelationDef {
            database: Some(target),
            reverse_of,
            limit,
        }),
        ..PropDef::default()
    }
}

fn kind_of(text: &str) -> PropType {
    serde_json::from_value(Value::String(text.to_string()))
        .expect("the signature allows only property types")
}

fn bad_color(color: &str) -> Failure {
    Failure::invalid(
        "bad_color",
        format!("{color} is not a colour; use one of {}", COLORS.join(", ")),
    )
    .with("color", color)
    .with("allowed", json!(COLORS))
}

fn setting_not_for_type(argument: &str, kind: PropType) -> Failure {
    Failure::invalid(
        "setting_not_for_type",
        format!(
            "{argument} does not apply to a {} property",
            database::type_name(kind)
        ),
    )
    .with("argument", argument)
    .with("type", database::type_name(kind))
}

/// The select options of `items` applied to `options`. A new option is added with the next colour of the palette
/// unless it names one; a named existing option is recoloured. With `editing`, an item may also carry `rename_to`
/// or `remove`. Returns whether a value a row can hold changed meaning (an option renamed or removed).
fn apply_options(
    options: &mut Vec<SelectOption>,
    items: &[Value],
    editing: bool,
) -> Result<bool, Failure> {
    let mut values_move = false;
    for (i, item) in items.iter().enumerate() {
        let here = format!("options[{i}]");
        let object = item.as_object().expect("validated as an array of objects");
        reject_unknown_keys(
            object,
            if editing {
                &["name", "color", "rename_to", "remove"]
            } else {
                &["name", "color"]
            },
            &here,
        )?;
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::bad_argument(&here, format!("{here} needs a name")))?;
        let name = clean_name(name, &format!("{here}.name"), "an option name")?;
        let color = match object.get("color") {
            None => None,
            Some(Value::String(color)) if COLORS.contains(&color.as_str()) => Some(color.clone()),
            Some(Value::String(color)) => return Err(bad_color(color)),
            Some(_) => {
                return Err(Failure::bad_argument(
                    &format!("{here}.color"),
                    format!("{here}.color must be a string"),
                ));
            }
        };
        let found = options.iter().position(|o| o.id == name).or_else(|| {
            options
                .iter()
                .position(|o| o.name.eq_ignore_ascii_case(&name))
        });
        let unknown = |found: Option<usize>| {
            found.ok_or_else(|| {
                Failure::invalid(
                    "unknown_option",
                    format!("the property has no option {name}"),
                )
                .with("name", name.as_str())
                .with(
                    "options",
                    json!(options.iter().map(|o| o.name.as_str()).collect::<Vec<_>>()),
                )
            })
        };
        if object
            .get("remove")
            .is_some_and(|v| v != &Value::Bool(false))
        {
            if object.get("remove") != Some(&Value::Bool(true))
                || color.is_some()
                || object.contains_key("rename_to")
            {
                return Err(Failure::bad_argument(
                    &here,
                    format!("{here}: remove is true and is not combined with color or rename_to"),
                ));
            }
            let at = unknown(found)?;
            options.remove(at);
            values_move = true;
            continue;
        }
        if let Some(target) = object.get("rename_to") {
            let target = target.as_str().ok_or_else(|| {
                Failure::bad_argument(
                    &format!("{here}.rename_to"),
                    format!("{here}.rename_to must be a string"),
                )
            })?;
            let target = clean_name(target, &format!("{here}.rename_to"), "an option name")?;
            let at = unknown(found)?;
            if options
                .iter()
                .enumerate()
                .any(|(j, o)| j != at && o.name.eq_ignore_ascii_case(&target))
            {
                return Err(Failure::invalid(
                    "option_exists",
                    format!("the property already has an option {target}"),
                )
                .with("name", target));
            }
            if options[at].name != target {
                values_move = true;
            }
            options[at].name = target;
            if let Some(color) = color {
                options[at].color = color;
            }
            continue;
        }
        if let Some(at) = found {
            if let Some(color) = color {
                options[at].color = color;
            }
        } else {
            let id = unique(slug(&name, "option"), &|id| {
                options.iter().any(|o| o.id == id)
            });
            let color = color.unwrap_or_else(|| COLORS[options.len() % COLORS.len()].to_string());
            options.push(SelectOption { id, name, color });
        }
    }
    Ok(values_move)
}

/// The settings of a property that take one argument each (`number_format`, `currency`, `decimals`, `date_format`,
/// `description`), checked against the type the property will have.
fn apply_settings(prop: &mut PropDef, m: &Map<String, Value>) -> Result<(), Failure> {
    apply_prefix(prop, m)?;
    let numeric = prop.kind == PropType::Number;
    if let Some(format) = arg_str(m, "number_format") {
        if !numeric {
            return Err(setting_not_for_type("number_format", prop.kind));
        }
        prop.number_format = Some(format.to_string());
    }
    if let Some(currency) = arg_str(m, "currency") {
        if !numeric {
            return Err(setting_not_for_type("currency", prop.kind));
        }
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(Failure::bad_argument(
                "currency",
                "currency is an ISO 4217 code such as USD or KRW",
            ));
        }
        prop.currency = Some(currency.to_string());
    }
    if let Some(decimals) = m.get("decimals").and_then(Value::as_u64) {
        if !numeric {
            return Err(setting_not_for_type("decimals", prop.kind));
        }
        prop.decimals = Some(decimals as u8);
    }
    if let Some(format) = arg_str(m, "date_format") {
        if prop.kind != PropType::Date {
            return Err(setting_not_for_type("date_format", prop.kind));
        }
        if format.chars().count() > 100 {
            return Err(Failure::bad_argument(
                "date_format",
                "date_format is at most 100 characters",
            ));
        }
        prop.date_format = Some(format.to_string()).filter(|f| !f.is_empty());
    }
    if let Some(description) = arg_str(m, "description") {
        if description.chars().count() > 2000 {
            return Err(Failure::bad_argument(
                "description",
                "description is at most 2000 characters",
            ));
        }
        prop.description = Some(description.to_string()).filter(|d| !d.is_empty());
    }
    Ok(())
}

fn apply_prefix(prop: &mut PropDef, m: &Map<String, Value>) -> Result<(), Failure> {
    let Some(raw) = arg_str(m, "prefix") else {
        return Ok(());
    };
    if prop.kind != PropType::Id {
        return Err(setting_not_for_type("prefix", prop.kind));
    }
    let prefix = raw.trim();
    if prefix.chars().count() > MAX_PREFIX || prefix.chars().any(char::is_control) {
        return Err(Failure::bad_argument(
            "prefix",
            format!("prefix must be at most {MAX_PREFIX} characters without control characters"),
        ));
    }
    prop.prefix = (!prefix.is_empty()).then(|| prefix.to_string());
    Ok(())
}

/// The property with another type, as the app's type menu makes it: what only the old type reads is dropped.
fn retyped(old: &PropDef, kind: PropType) -> PropDef {
    let mut next = old.clone();
    next.kind = kind;
    next.options = Vec::new();
    next.formula = None;
    next.result = None;
    next.relation = None;
    next.rollup = None;
    next.button = None;
    if kind != PropType::Number {
        next.number_format = None;
        next.currency = None;
        next.decimals = None;
    }
    next
}

fn json_of<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

impl Door {
    /// Schema changes are the person's to grant per writer: never an argument of a call.
    pub(super) fn require_schema(&self) -> Result<(), Failure> {
        if self.schema_granted {
            return Ok(());
        }
        Err(Failure::invalid(
            "schema_not_granted",
            "this writer may not change a database's schema: the person grants that to a writer \
(its entry in writers.json in Basa's state directory, or a hub token made with --schema)",
        )
        .with("writer", self.writer.as_str()))
    }

    pub(super) fn add_property(&mut self, m: &Map<String, Value>) -> Value {
        self.change_schema(m, Self::plan_add_property)
    }

    pub(super) fn update_property(&mut self, m: &Map<String, Value>) -> Value {
        self.change_schema(m, Self::plan_update_property)
    }

    pub(super) fn save_view(&mut self, m: &Map<String, Value>) -> Value {
        self.change_schema(m, Self::plan_save_view)
    }

    pub(super) fn create_database(&mut self, m: &Map<String, Value>) -> Value {
        let mut args = Map::new();
        args.insert(
            "title".into(),
            json!(arg_str(m, "title").unwrap_or(UNTITLED)),
        );
        args.insert("kind".into(), json!("database"));
        if let Some(parent) = m.get("parent") {
            args.insert("parent".into(), parent.clone());
        }
        let mut made: Option<(String, DatabaseDef)> = None;
        let mut foreign = Vec::new();
        let mut reply = self.create_page_with(&args, None, &mut |door, id| {
            let (schema, reverses) = door.new_database(m, id)?;
            foreign = reverses;
            made = Some((id.to_string(), schema.clone()));
            Ok(schema)
        });
        let landed = matches!(reply["outcome"].as_str(), Some("applied" | "merged"));
        if let (true, Some((id, schema)), Value::Object(fields)) = (landed, made, &mut reply) {
            let state = &self.vault.index().state;
            let properties = schema
                .properties
                .iter()
                .map(|p| property_schema(state, &id, &schema, p))
                .collect();
            fields.insert("properties".into(), Value::Array(properties));
            fields.insert("views".into(), json_of(&schema.views));
            let failed: Vec<Value> = foreign
                .into_iter()
                .filter_map(|(target, reverse)| self.add_reverse(&target, reverse).err())
                .collect();
            if !failed.is_empty() {
                fields.insert("reverse_failed".into(), Value::Array(failed));
            }
        }
        reply
    }

    /// The schema of the database `create_database` makes with the page id `id`, and the relation sides that
    /// belong to other databases.
    fn new_database(
        &self,
        m: &Map<String, Value>,
        id: &str,
    ) -> Result<(DatabaseDef, Vec<ForeignReverse>), Failure> {
        let entry = |argument: &str, index: usize, mut failure: Failure| {
            failure.message = format!("{argument}[{index}]: {}", failure.message);
            failure.with("argument", argument)
        };
        let items = |argument: &str| {
            m.get(argument)
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice)
        };
        let mut db = empty_database()?;
        let mut foreign = Vec::new();
        for (i, item) in items("properties").iter().enumerate() {
            let added = validate_args(&PROPERTY_ENTRY, item)
                .and_then(|m| self.add_to(&m, id, &mut db))
                .map_err(|failure| entry("properties", i, failure))?;
            foreign.extend(added.foreign);
        }
        if !items("views").is_empty() {
            db.views.clear();
        }
        for (i, item) in items("views").iter().enumerate() {
            let view = validate_args(&VIEW_ENTRY, item)
                .and_then(|m| {
                    let name = arg_str(&m, "name").unwrap_or_default().trim();
                    view_from(&m, &db, None, name)
                })
                .map_err(|failure| entry("views", i, failure))?;
            db.views.push(view);
        }
        Ok((db, foreign))
    }

    /// Writes the reverse side of a new relation into the database `target`, and gives it as
    /// `describe_database` shows it. The error is an entry of `reverse_failed`.
    fn add_reverse(&mut self, target: &str, mut reverse: PropDef) -> Result<Value, Value> {
        let failed = |error: String| json!({ "database": target, "error": error });
        let mut db = self
            .database_of(target)
            .map_err(|e| failed(e.message))?
            .1
            .clone();
        check_property_name(&db, &reverse.name, None).map_err(|e| failed(e.message))?;
        reverse.id = property_id(&db, &reverse.name);
        append_property(&mut db, reverse.clone());
        let read = self
            .vault
            .read_page(&PageRef::Id(target.to_string()))
            .map_err(|e| failed(e.to_string()))?;
        let change = self
            .database_set(target, &db)
            .map_err(|e| failed(e.message))?;
        let out = self.vault.write(WriteRequest {
            path: read.path,
            base: Some(read.revision),
            change,
            writer: self.writer.clone(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: OnConflict::Reject,
            tag: None,
            conflict_name: None,
        });
        if matches!(out.outcome, Outcome::Applied | Outcome::Merged) {
            Ok(property_schema(
                &self.vault.index().state,
                target,
                &db,
                &reverse,
            ))
        } else {
            Err(failed(out.message.unwrap_or_else(|| {
                "the database changed while it was written".to_string()
            })))
        }
    }

    /// Adds the property `m` describes to `db`, the database with the id `db_id`.
    fn add_to(
        &self,
        m: &Map<String, Value>,
        db_id: &str,
        db: &mut DatabaseDef,
    ) -> Result<Added, Failure> {
        let name = clean_name(arg_str(m, "name").unwrap_or_default(), "name", "name")?;
        check_property_name(db, &name, None)?;
        let choice = arg_str(m, "type").unwrap_or_default();
        let relational = matches!(choice, "relation" | "subItems" | "dependencies");
        let kind = if relational {
            PropType::Relation
        } else {
            kind_of(choice)
        };
        for (argument, read) in [
            ("target", choice == "relation"),
            ("limit", choice == "relation"),
            ("reverse", relational),
        ] {
            if !read && m.contains_key(argument) {
                return Err(setting_not_for_type(argument, kind));
            }
        }
        let options = m.get("options").and_then(Value::as_array);
        if options.is_some() && !has_options(kind) {
            return Err(setting_not_for_type("options", kind));
        }
        if relational {
            return self.add_relation(m, db_id, db, name, choice);
        }
        let mut prop = PropDef {
            id: property_id(db, &name),
            name,
            kind,
            ..PropDef::default()
        };
        if let Some(items) = options {
            apply_options(&mut prop.options, items, false)?;
        }
        apply_settings(&mut prop, m)?;
        append_property(db, prop.clone());
        Ok(Added {
            property: prop,
            reverse: None,
            foreign: None,
        })
    }

    fn add_relation(
        &self,
        m: &Map<String, Value>,
        db_id: &str,
        db: &mut DatabaseDef,
        name: String,
        choice: &str,
    ) -> Result<Added, Failure> {
        let (reverse_default, limit) = match choice {
            "subItems" => (Some("Sub-items"), Some(1)),
            "dependencies" => (Some("Blocking"), None),
            _ => (
                None,
                arg_int(m, "limit").and_then(|n| u32::try_from(n).ok()),
            ),
        };
        let held = match choice {
            "subItems" => db.sub_items.as_deref(),
            "dependencies" => db.dependencies.as_deref(),
            _ => None,
        };
        if let Some(existing) = held.and_then(|id| db.properties.iter().find(|p| p.id == id)) {
            return Err(Failure::invalid(
                "property_exists",
                format!("the database already keeps {choice} in {}", existing.name),
            )
            .with("name", existing.name.as_str()));
        }
        let target = match arg_str(m, "target") {
            Some(text) => self.database_of(text)?.0.id.clone(),
            None => db_id.to_string(),
        };
        let reverse_name = arg_str(m, "reverse")
            .or(reverse_default)
            .map(|raw| clean_name(raw, "reverse", "reverse"))
            .transpose()?;
        let mut prop = relation(db, name, target.clone(), None, limit);
        apply_settings(&mut prop, m)?;
        append_property(db, prop.clone());
        let back = |holder: &DatabaseDef, name: String| {
            check_property_name(holder, &name, None)?;
            let forward = Some(prop.id.clone());
            Ok::<_, Failure>(relation(holder, name, db_id.to_string(), forward, None))
        };
        let (mut reverse, mut foreign) = (None, None);
        match reverse_name {
            Some(name) if target == db_id => {
                let other = back(db, name)?;
                append_property(db, other.clone());
                reverse = Some(other);
            }
            Some(name) => {
                let holder = self.database_of(&target)?.1;
                foreign = Some((target, back(holder, name)?));
            }
            None => {}
        }
        match choice {
            "subItems" => db.sub_items = Some(prop.id.clone()),
            "dependencies" => db.dependencies = Some(prop.id.clone()),
            _ => {}
        }
        Ok(Added {
            property: prop,
            reverse,
            foreign,
        })
    }

    /// The IDs the rows of `db_id` take for the new property `prop`: a row whose frontmatter already has
    /// a value of its name keeps it.
    fn number_rows(&self, db_id: &str, prop: &PropDef) -> RowRewrite {
        let index = self.vault.index();
        let rows = database::rows_of(&index.state, db_id);
        let held: Vec<PropValue> = rows
            .iter()
            .map(|row| {
                let front = index
                    .pages
                    .get(&row.id)
                    .and_then(|p| p.frontmatter.as_ref());
                front
                    .and_then(|front| front.get(find_key(front, &prop.name)?))
                    .map_or(PropValue::Null, |raw| {
                        read_property(prop, raw, &mut String::new).value
                    })
            })
            .collect();
        let held: Vec<Option<&PropValue>> = held.iter().map(Some).collect();
        let moves = row_ids::rewrites(None, prop, &held)
            .into_iter()
            .map(|(at, value)| (rows[at].id.clone(), Move::Typed(PropValue::Text(value))))
            .collect();
        RowRewrite {
            old_name: prop.name.clone(),
            new: prop.clone(),
            moves,
        }
    }

    /// The write every schema tool ends in: the grant, the database, the plan, `database.set` through the vault,
    /// then the rows the plan moves.
    fn change_schema(&mut self, m: &Map<String, Value>, plan: Plan) -> Value {
        let text = arg_str(m, "database").unwrap_or_default();
        let base = arg_str(m, "base_revision").map(str::to_string);
        if let Err(failure) = self.require_schema() {
            return write_failure(&failure, text, base.as_deref(), None);
        }
        let (id, db) = match self.database_of(text) {
            Ok((meta, db)) => (meta.id.clone(), db.clone()),
            Err(failure) => return write_failure(&failure, text, base.as_deref(), None),
        };
        let target = match self.write_target(text, "database") {
            Ok(target) => target,
            Err(failure) => return write_failure(&failure, text, base.as_deref(), None),
        };
        let fail = |failure: Failure| {
            write_failure(&failure, &target.path, base.as_deref(), Some(&target.info))
        };
        let resolves = match parse_resolves(m) {
            Ok(resolves) => resolves,
            Err(failure) => return fail(failure),
        };
        let edit = match plan(self, m, &id, &db) {
            Ok(edit) => edit,
            Err(failure) => return fail(failure),
        };
        let change = match self.database_set(&id, &edit.database) {
            Ok(change) => change,
            Err(failure) => return fail(failure),
        };
        let request = self.request(m, &target.path, base.clone(), change, resolves);
        let out = self.vault.write(request);
        let landed = matches!(out.outcome, Outcome::Applied | Outcome::Merged);
        let mut reply = render_outcome(&out, Some(&target.info), Extras::default());
        if landed && let Value::Object(fields) = &mut reply {
            fields.extend(edit.reply);
            if let Some(rewrite) = &edit.rows {
                let (done, failed) = self.rewrite_rows(rewrite);
                fields.insert("rows_rewritten".into(), json!(done));
                if !failed.is_empty() {
                    fields.insert("rows_failed".into(), Value::Array(failed));
                }
            }
            if let Some((target, reverse)) = edit.reverse {
                match self.add_reverse(&target, reverse) {
                    Ok(schema) => fields.insert("reverse".into(), schema),
                    Err(error) => fields.insert("reverse_failed".into(), json!([error])),
                };
            }
        }
        reply
    }

    /// The change of the app's `database.set` for `database`, planned by the core against the page's file.
    fn database_set(&self, id: &str, database: &DatabaseDef) -> Result<Change, Failure> {
        let read = self
            .vault
            .read_page(&PageRef::Id(id.to_string()))
            .map_err(|e| Failure::internal(format!("the database page cannot be read: {e}")))?;
        let mut files = PageFiles::default();
        files.files.insert(
            id.to_string(),
            PageFile {
                path: read.path,
                revision: read.revision,
                bytes: read.bytes,
            },
        );
        let command = Command::DatabaseSet {
            id: id.to_string(),
            database: database.clone(),
            now: now_ms(),
        };
        let mut steps =
            commands::plan(&self.vault.index().state, &files, &command).map_err(from_rejection)?;
        match (steps.pop(), steps.is_empty()) {
            (Some(Planned::Write(write)), true) => Ok(write.change),
            _ => Err(Failure::internal(
                "database.set planned something other than one write",
            )),
        }
    }

    /// Each row as the plan moves it, one write per row against the row's own current revision, rejecting rather
    /// than copying when a person is editing it at that moment. Returns how many changed and which could not.
    fn rewrite_rows(&mut self, rewrite: &RowRewrite) -> (usize, Vec<Value>) {
        let (mut done, mut failed) = (0, Vec::new());
        for (id, step) in &rewrite.moves {
            match self.rewrite_row(id, rewrite, step) {
                Ok(true) => done += 1,
                Ok(false) => {}
                Err(detail) => failed.push(detail),
            }
        }
        (done, failed)
    }

    fn rewrite_row(&mut self, id: &str, rewrite: &RowRewrite, step: &Move) -> Result<bool, Value> {
        let read = self
            .vault
            .read_page(&PageRef::Id(id.to_string()))
            .map_err(|e| json!({ "id": id, "error": e.to_string() }))?;
        let front = read.page.frontmatter.clone().unwrap_or_default();
        let old_key = find_key(&front, &rewrite.old_name).map(str::to_string);
        let new_name = rewrite.new.name.as_str();
        let mut set = Map::new();
        match step {
            Move::Raw => {
                let Some(key) = &old_key else {
                    return Ok(false);
                };
                // The row already stores the value under the new spelling (a hand-edited key
                // that differs only in case): clearing the old key after setting the new one
                // would erase the value.
                if key == new_name {
                    return Ok(false);
                }
                set.insert(new_name.to_string(), front[key.as_str()].clone());
                set.insert(key.clone(), Value::Null);
            }
            Move::Typed(value) => {
                let written = write_property(&rewrite.new, Some(value)).unwrap_or(Value::Null);
                if let Some(key) = &old_key
                    && key != new_name
                {
                    set.insert(key.clone(), Value::Null);
                }
                set.insert(new_name.to_string(), written);
            }
        }
        set.retain(|key, value| front.get(key).unwrap_or(&Value::Null) != value);
        if set.is_empty() {
            return Ok(false);
        }
        let out = self.vault.write(WriteRequest {
            path: read.path.clone(),
            base: Some(read.revision),
            change: Change::FrontmatterPatch { set },
            writer: self.writer.clone(),
            resolves: vec![],
            snapshot: Snapshot::IfDue,
            on_conflict: OnConflict::Reject,
            tag: None,
            conflict_name: None,
        });
        match out.outcome {
            Outcome::Applied | Outcome::Merged => Ok(true),
            _ => Err(
                json!({ "id": id, "path": read.path, "error": out.message.unwrap_or_else(|| "the row changed while it was rewritten".into()) }),
            ),
        }
    }

    fn plan_add_property(
        &self,
        m: &Map<String, Value>,
        db_id: &str,
        db: &DatabaseDef,
    ) -> Result<Edit, Failure> {
        let mut next = db.clone();
        let added = self.add_to(m, db_id, &mut next)?;
        let state = &self.vault.index().state;
        let mut reply = Map::new();
        reply.insert(
            "property".into(),
            property_schema(state, db_id, &next, &added.property),
        );
        if let Some(reverse) = &added.reverse {
            reply.insert(
                "reverse".into(),
                property_schema(state, db_id, &next, reverse),
            );
        }
        let rows =
            (added.property.kind == PropType::Id).then(|| self.number_rows(db_id, &added.property));
        Ok(Edit {
            database: next,
            reply,
            rows,
            reverse: added.foreign,
        })
    }

    fn plan_update_property(
        &self,
        m: &Map<String, Value>,
        db_id: &str,
        db: &DatabaseDef,
    ) -> Result<Edit, Failure> {
        let state = &self.vault.index().state;
        let reference = arg_str(m, "property").unwrap_or_default();
        let old = db
            .properties
            .iter()
            .find(|p| p.id == reference)
            .or_else(|| find_prop(db, reference))
            .ok_or_else(|| unknown_property(db, reference))?;
        let mut new = old.clone();
        if let Some(raw) = arg_str(m, "name") {
            let name = clean_name(raw, "name", "name")?;
            check_property_name(db, &name, Some(&old.id))?;
            new.name = name;
        }
        let convert = arg_bool(m, "convert_value");
        let kind_changed = match arg_str(m, "type").map(kind_of) {
            Some(kind) if kind != old.kind => {
                if !stores_text_value(old.kind) {
                    return Err(Failure::invalid(
                        "unsupported_type",
                        format!(
                            "a {} property cannot change its type here; change it in the app",
                            database::type_name(old.kind)
                        ),
                    )
                    .with("type", database::type_name(old.kind)));
                }
                let convert = convert.ok_or_else(|| {
                    Failure::invalid(
                        "convert_value_required",
                        "changing a type needs convert_value: true converts every row's value as the app does, \
false only changes the type and leaves the rows' values as they are",
                    )
                    .with("argument", "convert_value")
                })?;
                let rows = database::rows_of(state, db_id);
                let values: Vec<PropValue> = rows
                    .iter()
                    .map(|r| {
                        r.properties
                            .get(&old.id)
                            .cloned()
                            .unwrap_or(PropValue::Null)
                    })
                    .collect();
                new = retyped(&new, kind);
                if has_options(kind) {
                    new.options = if has_options(old.kind) {
                        old.options.clone()
                    } else if convert {
                        let mut taken = 0;
                        let mut options = options_from_values(old, &values, &mut || {
                            taken += 1;
                            format!("option-{taken}")
                        });
                        let mut ids: Vec<String> = Vec::new();
                        for option in &mut options {
                            option.id = unique(slug(&option.name, "option"), &|id| {
                                ids.iter().any(|i| i == id)
                            });
                            ids.push(option.id.clone());
                        }
                        options
                    } else {
                        Vec::new()
                    };
                }
                true
            }
            Some(_) => false,
            None => {
                if convert.is_some() {
                    return Err(Failure::bad_argument(
                        "convert_value",
                        "convert_value applies only with a type",
                    ));
                }
                false
            }
        };
        let convert = kind_changed && convert == Some(true);
        let mut values_move = false;
        if let Some(items) = m.get("options").and_then(Value::as_array) {
            if !has_options(new.kind) {
                return Err(setting_not_for_type("options", new.kind));
            }
            values_move = apply_options(&mut new.options, items, true)?;
        }
        apply_settings(&mut new, m)?;
        let mut next = db.clone();
        let slot = next
            .properties
            .iter_mut()
            .find(|p| p.id == old.id)
            .expect("the property is in the database");
        *slot = new.clone();
        let rows = self.row_moves(db_id, old, &new, convert, values_move)?;
        let mut reply = Map::new();
        reply.insert(
            "property".into(),
            property_schema(state, db_id, &next, &new),
        );
        Ok(Edit {
            database: next,
            reply,
            rows: Some(rows),
            reverse: None,
        })
    }

    /// What the rows do with a rename, a conversion, a renamed or removed option or a new ID prefix.
    fn row_moves(
        &self,
        db_id: &str,
        old: &PropDef,
        new: &PropDef,
        convert: bool,
        values_move: bool,
    ) -> Result<RowRewrite, Failure> {
        let state = &self.vault.index().state;
        let renamed = old.name != new.name;
        let typed = convert || values_move;
        let mut moves = Vec::new();
        let rows = database::rows_of(state, db_id);
        let mut renumbered: BTreeMap<&str, String> = if old.kind == PropType::Id {
            let held: Vec<_> = rows.iter().map(|row| row.properties.get(&old.id)).collect();
            row_ids::rewrites(Some(old), new, &held)
                .into_iter()
                .map(|(at, value)| (rows[at].id.as_str(), value))
                .collect()
        } else {
            BTreeMap::new()
        };
        if !old.is_computed() && (renamed || typed || !renumbered.is_empty()) {
            if renamed {
                // a row that already holds a key of the new name would lose it to the moved value
                let clashes: Vec<&str> = rows
                    .iter()
                    .filter(|row| {
                        self.vault
                            .index()
                            .pages
                            .get(&row.id)
                            .and_then(|p| p.frontmatter.as_ref())
                            .is_some_and(|front| {
                                let own = find_key(front, &old.name);
                                find_key(front, &new.name).is_some_and(|key| Some(key) != own)
                            })
                    })
                    .map(|row| row.path.as_str())
                    .collect();
                if !clashes.is_empty() {
                    return Err(Failure::invalid(
                        "row_key_exists",
                        format!("{} row(s) already have a frontmatter key {}; renaming would overwrite it", clashes.len(), new.name),
                    )
                    .with("name", new.name.as_str())
                    .with("rows", json!(clashes.iter().take(10).collect::<Vec<_>>())));
                }
            }
            for row in rows {
                let value = row
                    .properties
                    .get(&old.id)
                    .cloned()
                    .unwrap_or(PropValue::Null);
                if let Some(value) = renumbered.remove(row.id.as_str()) {
                    moves.push((row.id.clone(), Move::Typed(PropValue::Text(value))));
                } else if typed && value != PropValue::Null {
                    let value = if old.kind == new.kind {
                        value
                    } else {
                        convert_value(old, new, &value)
                    };
                    moves.push((row.id.clone(), Move::Typed(value)));
                } else if renamed {
                    moves.push((row.id.clone(), Move::Raw));
                }
            }
        }
        Ok(RowRewrite {
            old_name: old.name.clone(),
            new: new.clone(),
            moves,
        })
    }

    fn plan_save_view(
        &self,
        m: &Map<String, Value>,
        _db_id: &str,
        db: &DatabaseDef,
    ) -> Result<Edit, Failure> {
        let reference = arg_str(m, "view").unwrap_or_default().trim().to_string();
        if reference.is_empty() {
            return Err(Failure::bad_argument(
                "view",
                "view names a view by its name or id",
            ));
        }
        let by_name = |exact: bool| -> Vec<usize> {
            db.views
                .iter()
                .enumerate()
                .filter(|(_, v)| {
                    if exact {
                        v.name == reference
                    } else {
                        v.name.eq_ignore_ascii_case(&reference)
                    }
                })
                .map(|(i, _)| i)
                .collect()
        };
        let index = if let Some(at) = db.views.iter().position(|v| v.id == reference) {
            Some(at)
        } else {
            let mut hits = by_name(true);
            if hits.is_empty() {
                hits = by_name(false);
            }
            match hits.len() {
                0 => None,
                1 => Some(hits[0]),
                _ => {
                    let candidates: Vec<Value> = hits
                        .iter()
                        .map(|&i| json!({ "id": db.views[i].id, "name": db.views[i].name }))
                        .collect();
                    return Err(Failure::invalid(
                        "ambiguous_view",
                        format!("more than one view is named {reference}; name it by id"),
                    )
                    .with("candidates", Value::Array(candidates)));
                }
            }
        };
        let view = view_from(m, db, index, &reference)?;
        let mut next = db.clone();
        match index {
            Some(at) => next.views[at] = view.clone(),
            None => next.views.push(view.clone()),
        }
        let mut reply = Map::new();
        reply.insert("view".into(), json_of::<ViewDef>(&view));
        reply.insert("created".into(), json!(index.is_none()));
        Ok(Edit {
            database: next,
            reply,
            rows: None,
            reverse: None,
        })
    }
}

/// The view `m` describes: `db.views[index]` replaced, or a new one named `reference`.
fn view_from(
    m: &Map<String, Value>,
    db: &DatabaseDef,
    index: Option<usize>,
    reference: &str,
) -> Result<ViewDef, Failure> {
    let replacing = index.is_some();
    let kind = arg_str(m, "type")
        .map(str::to_string)
        .or_else(|| index.map(|i| db.views[i].kind.clone()))
        .unwrap_or_else(|| "table".to_string());
    let mut view = if let Some(at) = index {
        db.views[at].clone()
    } else {
        let id = unique(slug(reference, "view"), &|id| {
            db.views.iter().any(|v| v.id == id)
        });
        database::new_view(&kind, db, &mut || id.clone())
    };
    view.kind = kind;
    let name = match arg_str(m, "name") {
        Some(name) => clean_name(name, "name", "name")?,
        None if replacing => view.name.clone(),
        None => clean_name(reference, "view", "view")?,
    };
    if db
        .views
        .iter()
        .enumerate()
        .any(|(i, v)| Some(i) != index && v.name.eq_ignore_ascii_case(&name))
    {
        return Err(Failure::invalid(
            "view_exists",
            format!("another view is already named {name}"),
        )
        .with("name", name));
    }
    view.name = name;
    match m.get("filter").and_then(Value::as_array) {
        Some(items) => view.filters = parse_filters(db, items)?,
        None if replacing => view.filters = Vec::new(),
        None => {}
    }
    match m.get("sort").and_then(Value::as_array) {
        Some(items) => view.sorts = parse_sorts(db, items)?,
        None if replacing => view.sorts = Vec::new(),
        None => {}
    }
    match arg_str(m, "group_by") {
        Some(name) => view.group_by = Some(group_property(db, name, "group_by")?.to_string()),
        None if replacing => view.group_by = None,
        None => {}
    }
    match arg_str(m, "sub_group") {
        Some("") => view.sub_group_by = None,
        Some(name) if view.group_by.is_none() => {
            return Err(Failure::invalid(
                "sub_group_without_group",
                "sub_group splits the groups of group_by: give group_by too",
            )
            .with("argument", "sub_group")
            .with("name", name));
        }
        Some(name) => {
            view.sub_group_by = Some(group_property(db, name, "sub_group")?.to_string());
        }
        None if view.group_by.is_none() => view.sub_group_by = None,
        None => {}
    }
    match arg_str(m, "date_property") {
        Some(name) => {
            let prop = find_prop(db, name).ok_or_else(|| unknown_property(db, name))?;
            if prop.kind != PropType::Date {
                return Err(Failure::invalid(
                    "not_a_date_property",
                    format!("{name} is not a date property"),
                )
                .with("name", name)
                .with(
                    "allowed_properties",
                    json!(
                        db.properties
                            .iter()
                            .filter(|p| p.kind == PropType::Date)
                            .map(|p| p.name.as_str())
                            .collect::<Vec<_>>()
                    ),
                ));
            }
            view.date_prop = Some(prop.id.clone());
        }
        None if replacing => view.date_prop = None,
        None => {}
    }
    match arg_str(m, "filter_mode") {
        Some(mode) => view.filter_mode = Some(mode.to_string()),
        None if replacing => view.filter_mode = None,
        None => {}
    }
    let ids_of = |argument: &str| -> Result<Option<Vec<String>>, Failure> {
        let Some(names) = m.get(argument).and_then(Value::as_array) else {
            return Ok(None);
        };
        let mut ids = Vec::new();
        for name in names.iter().filter_map(Value::as_str) {
            if name == TITLE_PROP {
                continue; // the title is always shown
            }
            let prop = find_prop(db, name).ok_or_else(|| unknown_property(db, name))?;
            if !ids.contains(&prop.id) {
                ids.push(prop.id.clone());
            }
        }
        Ok(Some(ids))
    };
    match (ids_of("visible")?, ids_of("hidden")?) {
        (Some(_), Some(_)) => {
            return Err(Failure::invalid(
                "columns_conflict",
                "visible and hidden both choose the columns: give one of them",
            ));
        }
        (Some(visible), None) => {
            view.properties = Some(visible);
            view.hidden = Vec::new();
        }
        (None, Some(hidden)) => {
            view.hidden = hidden;
            view.properties = None;
        }
        (None, None) if replacing => {
            view.properties = None;
            view.hidden = Vec::new();
        }
        (None, None) => {}
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_readable_valid_and_unique() {
        assert_eq!(slug("Fit Score!", "property"), "fit-score");
        assert_eq!(slug("우선순위", "property"), "property");
        assert_eq!(
            unique("status".into(), &|id| id == "status" || id == "status-2"),
            "status-3"
        );
        assert!(slug(&"a ".repeat(100), "x").len() <= 48);
    }

    #[test]
    fn options_are_added_recoloured_renamed_and_removed_by_name() {
        let mut options = Vec::new();
        let new = |name: &str| json!({ "name": name });
        let items = [new("Applied"), json!({ "name": "Offer", "color": "green" })];
        assert!(!apply_options(&mut options, &items, false).unwrap());
        assert_eq!(options[0].id, "applied");
        assert_eq!(options[1].color, "green");
        let edits = [json!({ "name": "applied", "rename_to": "Submitted", "color": "red" })];
        assert!(apply_options(&mut options, &edits, true).unwrap());
        assert_eq!(
            (
                options[0].id.as_str(),
                options[0].name.as_str(),
                options[0].color.as_str()
            ),
            ("applied", "Submitted", "red")
        );
        let removal = [json!({ "name": "Offer", "remove": true })];
        assert!(apply_options(&mut options, &removal, true).unwrap());
        assert_eq!(options.len(), 1);
        let missing = [json!({ "name": "Nope", "rename_to": "X" })];
        assert_eq!(
            apply_options(&mut options, &missing, true)
                .unwrap_err()
                .reason,
            "unknown_option"
        );
        let bad = [json!({ "name": "X", "color": "mauve" })];
        assert_eq!(
            apply_options(&mut options, &bad, false).unwrap_err().reason,
            "bad_color"
        );
        let editing_when_adding = [json!({ "name": "Applied", "remove": true })];
        assert!(apply_options(&mut options, &editing_when_adding, false).is_err());
    }

    #[test]
    fn a_new_type_keeps_what_it_reads_and_drops_the_rest() {
        let old = PropDef {
            id: "p".into(),
            name: "P".into(),
            kind: PropType::Number,
            number_format: Some("percent".into()),
            decimals: Some(2),
            description: Some("d".into()),
            ..PropDef::default()
        };
        let text = retyped(&old, PropType::Text);
        assert_eq!(
            (
                text.number_format,
                text.decimals,
                text.description.as_deref()
            ),
            (None, None, Some("d"))
        );
        assert_eq!(retyped(&old, PropType::Number).decimals, Some(2));
    }
}
