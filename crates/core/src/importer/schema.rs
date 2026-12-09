use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::{
    formula,
    model::{
        DatabaseDef, PageId, PropDef, PropType, PropValue, RelationDef, RollupDef, SelectOption,
    },
    page_file::reserved_property_name,
    report::Report,
};

use super::{
    blocks::{annotations, date_days, relations},
    notion_meta::{MetaDatabase, array, id, text},
    report::finding,
    views,
};

fn str_value(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn schema(db: &MetaDatabase) -> impl Iterator<Item = (&String, &Value)> {
    db.collection["schema"].as_object().into_iter().flatten()
}

fn kind(value: &str) -> Option<PropType> {
    Some(match value {
        "text" | "email" | "phone_number" => PropType::Text,
        "number" => PropType::Number,
        "select" | "status" => PropType::Select,
        "multi_select" => PropType::MultiSelect,
        "date" => PropType::Date,
        "checkbox" => PropType::Checkbox,
        "url" => PropType::Url,
        "formula" => PropType::Formula,
        "created_time" => PropType::Created,
        "last_edited_time" => PropType::Edited,
        "relation" => PropType::Relation,
        "rollup" => PropType::Rollup,
        _ => return None,
    })
}

pub(super) fn unique_property(name: &str, used: &mut BTreeSet<String>) -> String {
    let mut result = name.to_owned();
    for n in 2.. {
        if !reserved_property_name(&result) && used.insert(result.to_lowercase()) {
            break;
        }
        result = format!("{name} {n}");
    }
    result
}

fn date_format(raw: &str) -> Option<&str> {
    match raw {
        "full" => Some("MMMM D, YYYY"),
        "month_day_year" => Some("MM/DD/YYYY"),
        "day_month_year" => Some("DD/MM/YYYY"),
        "year_month_day" => Some("YYYY/MM/DD"),
        _ if !raw.is_empty()
            && raw
                .split(|c: char| !c.is_ascii_alphabetic())
                .filter(|s| !s.is_empty())
                .all(|s| {
                    matches!(
                        s,
                        "d" | "dd" | "D" | "DD" | "M" | "MM" | "MMM" | "MMMM" | "YY" | "YYYY"
                    )
                })
            && raw.contains(['d', 'D', 'M', 'Y']) =>
        {
            Some(raw)
        }
        _ => None,
    }
}

fn number_format(raw: &str, p: &mut PropDef) -> bool {
    let currency = match raw {
        "number" => return true,
        "number_with_commas" | "percent" => {
            p.number_format = Some(
                if raw == "percent" {
                    "percent"
                } else {
                    "commas"
                }
                .into(),
            );
            return true;
        }
        "won" => "KRW",
        "dollar" => "USD",
        "euro" => "EUR",
        "pound" => "GBP",
        "yen" => "JPY",
        "rupee" => "INR",
        "canadian_dollar" => "CAD",
        "australian_dollar" => "AUD",
        "yuan" => "CNY",
        "hong_kong_dollar" => "HKD",
        "singapore_dollar" => "SGD",
        "real" => "BRL",
        "rand" => "ZAR",
        _ => return false,
    };
    p.number_format = Some("currency".into());
    p.currency = Some(currency.into());
    true
}

fn rollup_function(name: &str) -> Option<&str> {
    Some(match name {
        "count" | "count_all" => "countAll",
        "count_values" => "countValues",
        "unique" => "countUnique",
        "count_empty" => "countEmpty",
        "count_not_empty" => "countNotEmpty",
        "percent_empty" => "percentEmpty",
        "percent_not_empty" => "percentNotEmpty",
        "earliest_date" => "earliest",
        "latest_date" => "latest",
        "date_range" => "dateRange",
        "show_original" => "showOriginal",
        "percent_checked" => "percentChecked",
        "percent_unchecked" => "percentUnchecked",
        "checked" | "unchecked" | "sum" | "average" | "median" | "min" | "max" | "range" => name,
        _ => return None,
    })
}

pub(super) type Catalog<'a> = BTreeMap<String, (&'a MetaDatabase, PageId)>;

fn relation_target<'a>(
    raw: &Value,
    catalog: &'a Catalog<'_>,
) -> Option<&'a (&'a MetaDatabase, PageId)> {
    let id = id(&raw["collection_id"]).or_else(|| id(&raw["collection_pointer"]["id"]))?;
    catalog.get(&id)
}

fn rollup_target<'a>(
    meta: &MetaDatabase,
    raw: &Value,
    catalog: &'a Catalog<'_>,
) -> Option<&'a MetaDatabase> {
    let relation = &meta.collection["schema"][str_value(&raw["relation_property"])];
    let (target, _) = relation_target(relation, catalog)?;
    let target_key = str_value(&raw["target_property"]);
    if target_key != "title"
        && kind(str_value(&target.collection["schema"][target_key]["type"])).is_none()
    {
        return None;
    }
    rollup_function(str_value(&raw["aggregation"]))?;
    Some(target)
}

pub(super) struct BuiltSchema {
    pub database: DatabaseDef,
    pub slots: BTreeMap<String, String>,
}

pub(super) fn build(
    meta: &MetaDatabase,
    catalog: &Catalog<'_>,
    new_id: &mut dyn FnMut() -> String,
    reports: &mut Vec<Report>,
) -> BuiltSchema {
    let db = meta.name();
    let desc = meta.description();
    let mut result = BuiltSchema {
        database: DatabaseDef {
            description: (!desc.is_empty()).then_some(desc),
            ..DatabaseDef::default()
        },
        slots: BTreeMap::new(),
    };
    let mut names = BTreeSet::new();
    let mut rollups = Vec::new();
    let mut schema_fields: Vec<_> = schema(meta).collect();
    if let Some(order) = meta
        .views
        .iter()
        .filter_map(|view| view["format"]["table_properties"].as_array())
        .map(|fields| {
            fields
                .iter()
                .filter_map(|field| field["property"].as_str())
                .filter(|key| *key != "title")
                .collect::<Vec<_>>()
        })
        .find(|order| !order.is_empty())
    {
        schema_fields.sort_by_key(|(key, _)| {
            order
                .iter()
                .position(|item| *item == key.as_str())
                .unwrap_or(usize::MAX)
        });
    }
    for (key, raw) in schema_fields {
        let source = str_value(&raw["type"]);
        if source == "title" || key == "title" {
            continue;
        }
        let fallback = str_value(&raw["name"]).trim();
        let name = if fallback.is_empty() {
            "Property"
        } else {
            fallback
        };
        let why = match kind(source) {
            None => Some(""),
            Some(PropType::Relation) if relation_target(raw, catalog).is_none() => {
                Some(" (its database is not in this import)")
            }
            Some(PropType::Rollup) if rollup_target(meta, raw, catalog).is_none() => {
                Some(" (its relation, its property or its calculation is not imported)")
            }
            _ => None,
        };
        if let Some(why) = why {
            reports.push(finding(
                "property_not_imported",
                format!("{db}: property {name} of type {source}{why} is not imported"),
            ));
            continue;
        }
        let mapped = kind(source).unwrap();
        let name = unique_property(name, &mut names);
        let mut p = PropDef {
            name,
            kind: mapped,
            description: raw["description"]
                .as_str()
                .filter(|d| !d.is_empty())
                .map(str::to_owned),
            ..PropDef::default()
        };
        if mapped == PropType::Rollup {
            rollups.push((key, p));
            continue;
        }
        p.id = new_id();
        if matches!(source, "email" | "phone_number" | "status") {
            reports.push(finding(
                "property_type_approximated",
                format!(
                    "{db}: property {} of type {source} is imported as {}",
                    p.name,
                    if source == "status" { "select" } else { "text" }
                ),
            ));
        }
        if matches!(
            mapped,
            PropType::Date | PropType::Created | PropType::Edited
        ) && let Some(format) = raw["date_format"].as_str()
        {
            p.date_format = date_format(format).map(str::to_owned);
            if p.date_format.is_none() {
                reports.push(finding(
                    "date_format_dropped",
                    format!("{db}: date format {format} of {} is not imported", p.name),
                ));
            }
        }
        if mapped == PropType::Number
            && let Some(format) = raw["number_format"].as_str()
            && !number_format(format, &mut p)
        {
            reports.push(finding("property_type_approximated", format!("{db}: property {} of type number format {format} is imported as a plain number", p.name)));
        }
        if matches!(mapped, PropType::Select | PropType::MultiSelect) {
            p.options
                .extend(array(&raw["options"]).iter().filter_map(|o| {
                    Some(SelectOption {
                        name: o["value"].as_str()?.into(),
                        id: new_id(),
                        color: o["color"].as_str().unwrap_or("default").into(),
                    })
                }));
        }
        result.slots.insert(key.clone(), p.id.clone());
        result.database.properties.push(p);
    }
    for (key, mut p) in rollups {
        p.id = new_id();
        result.slots.insert(key.clone(), p.id.clone());
        result.database.properties.push(p);
    }
    for (key, raw) in schema(meta).filter(|(_, p)| p["type"] == "formula") {
        let Some(prop_id) = result.slots.get(key) else {
            continue;
        };
        let pos = result
            .database
            .properties
            .iter()
            .position(|p| &p.id == prop_id)
            .unwrap();
        let name = result.database.properties[pos].name.clone();
        let payload = &raw["formula2"];
        let mut expression = String::new();
        for part in array(&payload["code"]) {
            let reference = array(&part[1])
                .iter()
                .find(|segment| segment[0] == "fpp")
                .map(|seg| &seg[1]);
            if let Some(reference) = reference {
                let slot = str_value(&reference["property"]);
                let display = if slot == "title" {
                    Some("title")
                } else {
                    result
                        .slots
                        .get(slot)
                        .and_then(|id| result.database.properties.iter().find(|p| &p.id == id))
                        .map(|p| p.name.as_str())
                };
                if let Some(display) = display {
                    expression.push_str(&format!("prop({})", Value::String(display.into())));
                } else {
                    reports.push(finding("formula_reference_unresolved", format!("{db}: formula {name} has a reference ({}) that is not a property of the database; it is kept as ‣", str_value(&reference["name"]))));
                    expression.push('‣');
                }
            } else {
                expression.push_str(str_value(&part[0]));
            }
        }
        if let Err(e) = formula::check(&expression, &result.database) {
            reports.push(finding(
                "formula_not_accepted",
                format!(
                    "{db}: formula {name} is not evaluated: {}; the text is kept",
                    e.message
                ),
            ));
        }
        let prop = &mut result.database.properties[pos];
        prop.formula = Some(expression);
        prop.result = payload["result_type"]["type"]
            .as_str()
            .map(|s| if s == "string" { "text" } else { s }.into());
    }
    // Options and time loss are determined once per property before translating any view.
    for p in &mut result.database.properties {
        let key = result
            .slots
            .iter()
            .find_map(|(key, id)| (id == &p.id).then_some(key))
            .unwrap();
        if p.kind == PropType::Date
            && meta
                .rows
                .iter()
                .filter_map(|row| row.properties.get(key))
                .flat_map(|v| annotations(v, "d"))
                .any(|d| d["start_time"].as_str().is_some() || d["end_time"].as_str().is_some())
        {
            reports.push(finding("date_time_dropped", format!("{db}: date property {} has values with a time of day; the days are kept and the times are not", p.name)));
        }
    }
    for row in &meta.rows {
        for p in &mut result.database.properties {
            if !matches!(p.kind, PropType::Select | PropType::MultiSelect) {
                continue;
            }
            let key = result
                .slots
                .iter()
                .find_map(|(key, id)| (id == &p.id).then_some(key))
                .unwrap();
            let value = row.properties.get(key).map_or_else(String::new, text);
            for name in option_names(p.kind, &value) {
                if !p.options.iter().any(|o| o.name == name) {
                    p.options.push(SelectOption {
                        id: new_id(),
                        name: name.into(),
                        color: "default".into(),
                    });
                    reports.push(finding("option_not_in_schema", format!("{db}: option {name} of {} is not in the schema: added with the default colour", p.name)));
                }
            }
        }
    }
    result.database.views = views::convert(meta, &result.database, &result.slots, new_id, reports);
    result
}

fn option_names(kind: PropType, raw: &str) -> impl Iterator<Item = &str> {
    let mut whole = Some(raw);
    let mut parts = raw.split(',');
    std::iter::from_fn(move || {
        if kind == PropType::MultiSelect {
            parts.next()
        } else {
            whole.take()
        }
    })
    .map(str::trim)
    .filter(|s| !s.is_empty())
}

pub(super) fn cell(prop: &PropDef, value: &Value) -> Result<PropValue, String> {
    let plain = text(value);
    let plain = plain.trim();
    if plain.is_empty() {
        return Ok(PropValue::Null);
    }
    Ok(match prop.kind {
        PropType::Text | PropType::Url => PropValue::Text(plain.into()),
        PropType::Number => PropValue::Number(
            plain
                .replace(',', "")
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| plain.to_owned())?,
        ),
        PropType::Checkbox => {
            if matches!(plain.to_ascii_lowercase().as_str(), "yes" | "true") {
                PropValue::Bool(true)
            } else {
                PropValue::Null
            }
        }
        PropType::Date => PropValue::Text(
            annotations(value, "d")
                .find_map(date_days)
                .or_else(|| crate::page_file::day_or_range(plain))
                .ok_or_else(|| plain.to_owned())?,
        ),
        PropType::Select => prop
            .options
            .iter()
            .find(|o| o.name == plain)
            .map_or(PropValue::Null, |o| PropValue::Text(o.id.clone())),
        PropType::MultiSelect => {
            let mut seen = BTreeSet::new();
            let ids: Vec<_> = option_names(prop.kind, plain)
                .filter_map(|name| prop.options.iter().find(|o| o.name == name))
                .filter(|o| seen.insert(&o.id))
                .map(|o| o.id.clone())
                .collect();
            if ids.is_empty() {
                PropValue::Null
            } else {
                PropValue::List(ids)
            }
        }
        _ => PropValue::Null,
    })
}

fn max_links(db: &MetaDatabase, key: &str) -> usize {
    db.rows
        .iter()
        .filter_map(|r| r.properties.get(key))
        .map(|value| relations(value).count())
        .max()
        .unwrap_or(0)
}

fn is_reverse(
    meta: &MetaDatabase,
    key: &str,
    raw: &Value,
    other_db: &MetaDatabase,
    other_key: &str,
    other: &Value,
) -> bool {
    let rank = |m: &MetaDatabase, key: &str, p: &Value| {
        (
            p["limit"].as_u64() != Some(1),
            m.collection["format"]["collection_default_arrows_by"] == key,
            max_links(m, key) > 1,
            m.collection_hex(),
        )
    };
    (rank(meta, key, raw), key) > (rank(other_db, other_key, other), other_key)
}

pub(super) fn bind_relations(
    meta: &MetaDatabase,
    database: &mut DatabaseDef,
    slots: &BTreeMap<String, String>,
    catalog: &Catalog<'_>,
    all_slots: &BTreeMap<String, BTreeMap<String, String>>,
) {
    let coll = meta.collection_hex();
    let get_id = |db: &MetaDatabase, key: &str| {
        if key == "title" {
            Some("title".into())
        } else {
            all_slots.get(&db.collection_hex())?.get(key).cloned()
        }
    };
    for (key, raw) in schema(meta) {
        let Some(id) = slots.get(key) else {
            continue;
        };
        let Some(p) = database.properties.iter_mut().find(|p| &p.id == id) else {
            continue;
        };
        if p.kind == PropType::Relation {
            let Some((target, target_id)) = relation_target(raw, catalog) else {
                continue;
            };
            let target_schema = &target.collection["schema"];
            let other_key = str_value(&raw["property"]);
            let other = &target_schema[other_key];
            let paired = other["type"] == "relation" && other["property"] == key.as_str();
            let reverse = paired && is_reverse(meta, key, raw, target, other_key, other);
            p.relation = Some(RelationDef {
                database: Some(target_id.clone()),
                reverse_of: if reverse {
                    get_id(target, other_key)
                } else {
                    None
                },
                limit: raw["limit"].as_u64().and_then(|n| u32::try_from(n).ok()),
            });
            if !reverse && target.collection_hex() == coll {
                if meta.collection["format"]["subitem_property"] == other_key {
                    database.sub_items = Some(id.clone());
                }
                if meta.collection["format"]["collection_default_arrows_by"] == other_key {
                    database.dependencies = Some(id.clone());
                }
            }
        } else if p.kind == PropType::Rollup
            && let Some(target) = rollup_target(meta, raw, catalog)
        {
            let relation = slots.get(str_value(&raw["relation_property"]));
            let prop = get_id(target, str_value(&raw["target_property"]));
            if let (Some(r), Some(p_id), Some(function)) = (
                relation,
                prop,
                rollup_function(str_value(&raw["aggregation"])),
            ) {
                p.rollup = Some(RollupDef {
                    relation: r.clone(),
                    property: p_id,
                    function: function.into(),
                });
            }
        }
    }
}

pub(super) fn row_title(props: &Map<String, Value>) -> String {
    let label = props.get("title").map_or_else(String::new, text);
    if label.trim().is_empty() {
        "Untitled".into()
    } else {
        label
    }
}
