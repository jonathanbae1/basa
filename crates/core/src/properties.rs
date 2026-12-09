//! Projection between row property ids and a page's ordinary frontmatter.

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::database::{is_web_url, standard_views};
use crate::frontmatter::find_key;
use crate::model::{DatabaseDef, PageId, PageKind, PageMeta, PropDef, PropType, PropValue};
use crate::page_file::{take_properties, write_property};
use crate::tree::{Pages, children_of};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowFields {
    pub id: PageId,
    pub extra: Map<String, Value>,
    pub properties: BTreeMap<String, PropValue>,
}

impl RowFields {
    pub fn from_page(page: &PageMeta) -> Self {
        Self {
            id: page.id.clone(),
            extra: page.extra.clone(),
            properties: page.properties.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Adoption {
    pub database: DatabaseDef,
    pub rows: Vec<RowFields>,
}

#[derive(Debug, Clone)]
pub struct MovedFields {
    pub fields: RowFields,
    pub database: Option<(PageId, DatabaseDef)>,
}

fn empty_json(value: &Value) -> bool {
    value.is_null() || value.as_str() == Some("")
}

fn is_wiki_link(value: &Value) -> bool {
    value
        .as_str()
        .and_then(|s| s.trim().strip_prefix("[[")?.strip_suffix("]]"))
        .is_some_and(|body| !body.is_empty() && !body.contains(['[', ']']))
}

fn frontmatter_date(text: &str) -> bool {
    static DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A[0-9]{4}-[0-9]{2}-[0-9]{2}(?:[ T][0-9]{1,2}:[0-9]{2}(?::[0-9]{2}(?:\.[0-9]+)?)?(?:Z|[+-][0-9]{2}:[0-9]{2})?)?\z").unwrap()
    });
    let text = text.trim();
    text.is_empty() || DATE.is_match(text)
}

pub fn infer_frontmatter_type(values: &[&Value]) -> Option<PropType> {
    use PropType::{Checkbox, Date, MultiSelect, Number, Relation, Select, Text, Url};
    let mut has_array = false;
    let mut any = false;
    let mut wiki = true;
    let mut number = true;
    let mut checkbox = true;
    let mut strings = Vec::new();
    for &value in values.iter().filter(|v| !empty_json(v)) {
        match value {
            Value::Object(_) => return None,
            Value::Array(items) => {
                has_array = true;
                for item in items.iter().filter(|v| !empty_json(v)) {
                    if item.is_object() || item.is_array() {
                        return None;
                    }
                    any = true;
                    wiki &= is_wiki_link(item);
                }
            }
            scalar => {
                any = true;
                wiki &= is_wiki_link(scalar);
                number &= scalar.is_number();
                checkbox &= scalar.is_boolean();
                if let Some(s) = scalar.as_str() {
                    strings.push(s);
                }
            }
        }
    }
    if any && wiki {
        return Some(Relation);
    }
    if has_array {
        return Some(MultiSelect);
    }
    if !any {
        return Some(Text);
    }
    if number {
        return Some(Number);
    }
    if checkbox {
        return Some(Checkbox);
    }
    let count = values.iter().filter(|v| !empty_json(v)).count();
    if strings.len() != count {
        return Some(Text);
    }
    if strings.iter().all(|s| is_web_url(s.trim())) {
        return Some(Url);
    }
    if strings.iter().all(|s| frontmatter_date(s)) {
        return Some(Date);
    }
    if count >= 3
        && strings.iter().all(|s| {
            s.encode_utf16().take(41).count() <= 40 && s.split_whitespace().take(4).count() <= 3
        })
    {
        let unique: HashSet<_> = strings.iter().map(|s| s.trim().to_lowercase()).collect();
        if unique.len() <= (3 * count / 4).min(12) {
            return Some(Select);
        }
    }
    Some(Text)
}

fn inferred_key(rows: &[RowFields], name: &str) -> Option<PropType> {
    let samples: Vec<_> = rows
        .iter()
        .filter_map(|r| {
            let key = find_key(&r.extra, name)?;
            r.extra.get(key)
        })
        .collect();
    infer_frontmatter_type(&samples)
}

pub fn unclaimed_keys(database: &DatabaseDef, rows: &[RowFields]) -> Vec<String> {
    let mut seen: HashSet<_> = database
        .properties
        .iter()
        .map(|p| p.name.to_lowercase())
        .collect();
    rows.iter()
        .flat_map(|r| r.extra.keys())
        .filter(|name| {
            let s = name.as_str();
            !matches!(s.trim(), "cssclass" | "cssclasses")
                && !crate::page_file::reserved_property_name(s)
                && seen.insert(s.to_lowercase())
                && inferred_key(rows, s).is_some()
        })
        .cloned()
        .collect()
}

pub fn adopt_rows(
    schema: &DatabaseDef,
    rows: &[RowFields],
    mint: &mut dyn FnMut() -> String,
    requested: &[String],
) -> Adoption {
    let mut database = schema.clone();
    let mut used: HashSet<_> = database
        .properties
        .iter()
        .map(|p| p.name.to_lowercase())
        .collect();
    for name in requested {
        if used.insert(name.to_lowercase())
            && let Some(kind) = inferred_key(rows, name)
        {
            database.properties.push(PropDef {
                id: mint(),
                name: crate::page_file::truncate_utf16(name, 200).into(),
                kind,
                ..PropDef::default()
            });
        }
    }
    let mut changed = Vec::new();
    for row in rows.iter().filter(|r| !r.extra.is_empty()) {
        let mut fields = row.clone();
        take_properties(
            &mut database,
            &mut fields.extra,
            &mut fields.properties,
            mint,
        );
        if fields.extra.len() != row.extra.len() {
            changed.push(fields);
        }
    }
    Adoption {
        database,
        rows: changed,
    }
}

pub fn release_row(
    stored: &BTreeMap<String, PropValue>,
    untouched: &Map<String, Value>,
    schema: &DatabaseDef,
) -> Map<String, Value> {
    let mut released = untouched.clone();
    for prop in &schema.properties {
        if find_key(&released, &prop.name).is_none()
            && let Some(value) = write_property(prop, stored.get(&prop.id))
        {
            released.insert(prop.name.clone(), value);
        }
    }
    released
}

fn parent_schema<'a>(pages: &'a Pages, id: Option<&str>) -> Option<&'a DatabaseDef> {
    let page = pages.get(id?)?;
    if page.kind == PageKind::Database {
        page.database.as_ref()
    } else {
        None
    }
}

pub fn fields_for_move(
    pages: &Pages,
    row_id: &str,
    destination_id: Option<&str>,
    new_id: &mut dyn FnMut() -> String,
) -> Option<MovedFields> {
    let page = pages.get(row_id)?;
    let old = page.parent_id.as_deref();
    if old == destination_id {
        return None;
    }
    let (source, destination) = (
        parent_schema(pages, old),
        parent_schema(pages, destination_id),
    );
    if source.is_none() && destination.is_none() {
        return None;
    }
    let fields = RowFields {
        id: page.id.clone(),
        properties: BTreeMap::new(),
        extra: source.map_or_else(
            || page.extra.clone(),
            |db| release_row(&page.properties, &page.extra, db),
        ),
    };
    let Some((destination_id, db)) = destination_id.zip(destination) else {
        return Some(MovedFields {
            fields,
            database: None,
        });
    };
    let row = std::slice::from_ref(&fields);
    let keys = unclaimed_keys(db, row);
    let Adoption { database, mut rows } = adopt_rows(db, row, new_id, &keys);
    let grew = database.properties.len() > db.properties.len()
        || database
            .properties
            .iter()
            .zip(&db.properties)
            .any(|(after, before)| after.options.len() > before.options.len());
    let updated = grew.then(|| (destination_id.into(), database));
    Some(MovedFields {
        fields: rows.pop().unwrap_or(fields),
        database: updated,
    })
}

pub fn database_from_subpages(
    pages: &Pages,
    id: &str,
    new_id: &mut dyn FnMut() -> String,
    fallback: fn(&mut dyn FnMut() -> String) -> DatabaseDef,
) -> Adoption {
    let fields: Vec<_> = children_of(pages, Some(id), false)
        .into_iter()
        .map(RowFields::from_page)
        .collect();
    let blank = DatabaseDef::default();
    let keys = unclaimed_keys(&blank, &fields);
    let mut adopted = adopt_rows(&blank, &fields, new_id, &keys);
    if adopted.database.properties.is_empty() {
        adopted.database = fallback(new_id);
    }
    adopted.database.views = standard_views(&adopted.database, new_id);
    adopted
}
