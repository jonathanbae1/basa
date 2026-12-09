use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::{
    aggregate::functions_for,
    database::{VIEW_LABELS, type_name},
    load::is_valid_date,
    model::{DatabaseDef, FilterRule, PropType, PropValue, SortRule, ViewDef},
    report::Report,
};

use super::{
    notion_meta::{MetaDatabase, array},
    report::finding,
};

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

struct Mapping<'a> {
    database: &'a DatabaseDef,
    slots: &'a BTreeMap<String, String>,
}

impl Mapping<'_> {
    fn prop(&self, key: &str) -> Option<&str> {
        if key == "title" {
            Some("title")
        } else {
            self.slots.get(key).map(String::as_str)
        }
    }
    fn find(&self, id: &str) -> Option<&crate::model::PropDef> {
        self.database.properties.iter().find(|p| p.id == id)
    }
    fn option(&self, prop: &str, name: &str) -> Option<&str> {
        self.find(prop)?
            .options
            .iter()
            .find(|o| o.name == name)
            .map(|o| o.id.as_str())
    }
}

fn rule(mapping: &Mapping<'_>, leaf: &Value) -> Result<FilterRule, String> {
    let key = s(&leaf["property"]);
    let prop = mapping.prop(key).ok_or_else(|| {
        format!("a filter on property {key}, which is not imported is not imported")
    })?;
    let filter = &leaf["filter"];
    let compare = s(&filter["operator"]);
    let argument = &filter["value"];
    let raw = &argument["value"];
    let mut result = FilterRule {
        prop: prop.into(),
        ..FilterRule::default()
    };
    let valued = |raw: &Value| {
        raw.as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("the comparison {compare} with no value is not imported"))
    };
    let op = match compare {
        "number_equals"
        | "number_does_not_equal"
        | "number_greater_than"
        | "number_less_than"
        | "number_greater_than_or_equal_to"
        | "number_less_than_or_equal_to" => {
            let number = raw
                .as_f64()
                .or_else(|| s(raw).parse::<f64>().ok().filter(|n| n.is_finite()))
                .ok_or_else(|| {
                    format!(
                        "the number {} is not imported",
                        raw.as_str().map_or_else(|| raw.to_string(), str::to_owned)
                    )
                })?;
            result.value = PropValue::Number(number);
            match compare {
                "number_equals" => "is",
                "number_does_not_equal" => "isNot",
                "number_greater_than" => "gt",
                "number_less_than" => "lt",
                "number_greater_than_or_equal_to" => "gte",
                _ => "lte",
            }
        }
        "string_is" | "string_is_not" | "string_contains" | "string_does_not_contain" => {
            result.value = PropValue::Text(valued(raw)?);
            match compare {
                "string_is" => "is",
                "string_is_not" => "isNot",
                "string_contains" => "contains",
                _ => "notContains",
            }
        }
        "enum_is" | "enum_contains" | "enum_is_not" | "enum_does_not_contain" => {
            let name = valued(raw)?;
            let option = mapping.option(prop, &name).ok_or_else(|| {
                format!("the option {name}, which the property does not have is not imported")
            })?;
            result.value = PropValue::Text(option.into());
            if matches!(compare, "enum_is" | "enum_contains") {
                "is"
            } else {
                "isNot"
            }
        }
        "checkbox_is" => {
            if raw == true
                || s(raw).eq_ignore_ascii_case("yes")
                || s(raw).eq_ignore_ascii_case("true")
            {
                "checked"
            } else {
                "unchecked"
            }
        }
        "is_empty" => "empty",
        "is_not_empty" => "notEmpty",
        "date_is"
        | "date_is_before"
        | "date_is_after"
        | "date_is_on_or_before"
        | "date_is_on_or_after" => {
            if argument["type"] == "relative" {
                const RELATIVE_DATES: [(&str, &str); 7] = [
                    ("one_month_ago", "monthAgo"),
                    ("one_month_from_now", "monthAhead"),
                    ("one_week_ago", "weekAgo"),
                    ("one_week_from_now", "weekAhead"),
                    ("today", "today"),
                    ("tomorrow", "tomorrow"),
                    ("yesterday", "yesterday"),
                ];
                let relative = s(raw);
                let (_, converted) = RELATIVE_DATES
                    .iter()
                    .find(|(key, _)| *key == relative)
                    .ok_or_else(|| format!("the relative date {relative} is not imported"))?;
                result.relative = Some((*converted).into());
            } else {
                let date = raw.as_str().unwrap_or_else(|| s(&raw["start_date"]));
                let day = date
                    .get(..10)
                    .filter(|s| is_valid_date(s))
                    .ok_or_else(|| format!("the date {date} is not imported"))?;
                result.value = PropValue::Text(day.into());
            }
            match compare {
                "date_is" => "is",
                "date_is_before" => "lt",
                "date_is_after" => "gt",
                "date_is_on_or_before" => "lte",
                _ => "gte",
            }
        }
        _ => return Err(format!("the comparison {compare} is not imported")),
    };
    result.op = op.into();
    Ok(result)
}

fn leaves<'a>(node: &'a Value, outer_or: bool, mode: &mut bool, out: &mut Vec<&'a Value>) {
    if let Some(children) = node["filters"].as_array() {
        if children.len() > 1 && (node["operator"] == "or") != outer_or {
            *mode = true;
        }
        for item in children {
            leaves(item, outer_or, mode, out);
        }
    } else if node.is_object() {
        out.push(node);
    }
}

fn aggregate(raw: &str) -> Option<&str> {
    Some(match raw {
        "count" | "count_all" => "countAll",
        "count_values" => "countValues",
        "count_unique" => "countUnique",
        "count_empty" => "countEmpty",
        "count_not_empty" => "countNotEmpty",
        "percent_empty" => "percentEmpty",
        "percent_not_empty" => "percentNotEmpty",
        "percent_checked" => "percentChecked",
        "percent_unchecked" => "percentUnchecked",
        "checked" | "unchecked" | "sum" | "average" | "median" | "min" | "max" | "range" => raw,
        _ => return None,
    })
}

pub(super) fn convert(
    meta: &MetaDatabase,
    database: &DatabaseDef,
    slots: &BTreeMap<String, String>,
    new_id: &mut dyn FnMut() -> String,
    reports: &mut Vec<Report>,
) -> Vec<ViewDef> {
    let mapping = Mapping { database, slots };
    let db = meta.name();
    let shared_order = meta.row_order(meta.views.first());
    let mut views = Vec::new();
    for (i, captured) in meta.views.iter().enumerate() {
        let source = s(&captured["type"]);
        let name = captured["name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| {
                VIEW_LABELS
                    .iter()
                    .find(|(key, _)| *key == source)
                    .map_or("Table", |(_, label)| *label)
            });
        let kind = match source {
            "table" | "board" | "calendar" | "gallery" | "list" | "timeline" => source,
            _ => "table",
        };
        let prefix = format!("{db}: view {name}");
        if source != kind {
            reports.push(finding(
                "view_type_approximated",
                format!("{prefix} of type {source} is imported as table"),
            ));
        }
        let mut view = ViewDef {
            id: new_id(),
            name: name.into(),
            kind: kind.into(),
            ..ViewDef::default()
        };
        let query = &captured["query2"];
        let format = &captured["format"];
        let filter = &query["filter"];
        let outer_or = filter["operator"] == "or";
        let mut nested = false;
        let mut flat = Vec::new();
        leaves(filter, outer_or, &mut nested, &mut flat);
        if nested {
            reports.push(finding("view_filter_not_flattened", format!("{prefix}: nested filter groups do not fit one level; all its filters are combined with {}", if outer_or { "or" } else { "and" })));
        }
        let mut drop = |detail: String| {
            reports.push(finding(
                "view_detail_dropped",
                format!("{prefix}: {detail}"),
            ));
        };
        for leaf in flat {
            let id = mapping.prop(s(&leaf["property"])).map(|_| new_id());
            match rule(&mapping, leaf) {
                Ok(mut r) => {
                    r.id = id.expect("only mapped properties yield filters");
                    view.filters.push(r);
                }
                Err(cause) => drop(format!("filter: {cause}")),
            }
        }
        if outer_or && view.filters.len() > 1 {
            view.filter_mode = Some("or".into());
        }
        for sort in array(&query["sort"]) {
            let prop = match s(&sort["timestamp"]) {
                "created_time" => Some("created"),
                "last_edited_time" => Some("updated"),
                _ => mapping.prop(s(&sort["property"])),
            };
            if let Some(prop) = prop {
                view.sorts.push(SortRule {
                    prop: prop.into(),
                    dir: if sort["direction"] == "descending" {
                        "desc"
                    } else {
                        "asc"
                    }
                    .into(),
                });
            } else {
                drop("a sort on a property that is not imported is not imported".into());
            }
        }
        if i != 0
            && view.sorts.is_empty()
            && captured["page_sort"].is_array()
            && meta.row_order(Some(captured)) != shared_order
        {
            drop("manual row order is not imported".into());
        }
        if kind == "table" {
            view.wrap = format["table_wrap"] == true;
            view.frozen = format["table_frozen_column_index"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok()?.checked_add(1));
        }
        let property_list = match kind {
            "table" => &format["table_properties"],
            "board" => &format["board_properties"],
            "calendar" => &format["calendar_properties"],
            "gallery" => &format["gallery_properties"],
            "list" => &format["list_properties"],
            "timeline" => &format["timeline_properties"],
            _ => &Value::Null,
        };
        if let Some(list) = property_list.as_array() {
            let mut shown = Vec::new();
            let mut seen = BTreeSet::new();
            let mut widths = BTreeMap::new();
            for item in list {
                if let Some(id) = mapping.prop(s(&item["property"])) {
                    if seen.insert(id) && id != "title" && item["visible"] == true {
                        shown.push(id.into());
                    }
                    if kind == "table"
                        && let Some(width) = item["width"].as_f64()
                    {
                        widths.insert(id.into(), width);
                    }
                }
            }
            if kind == "table" {
                let mut unlisted: Vec<_> = database
                    .properties
                    .iter()
                    .filter(|p| !seen.contains(p.id.as_str()) && !slots.iter().any(|(key, id)| *id == p.id && meta.collection["schema"][key]["hideByDefaultInUnconfiguredViews"] == true))
                    .collect();
                unlisted.sort_by(|a, b| a.name.cmp(&b.name));
                shown.extend(unlisted.into_iter().map(|p| p.id.clone()));
            }
            view.properties = Some(shown);
            view.widths = (!widths.is_empty()).then_some(widths);
        }
        if kind == "board" {
            let group = &format["board_columns_by"]["property"];
            if let Some(key) = group.as_str() {
                view.group_by = mapping.prop(key).map(str::to_owned);
                if view.group_by.is_none() {
                    drop(format!(
                        "board group property {key}, which is not imported is not imported"
                    ));
                }
            }
            if let Some(groups) = format["board_columns"].as_array()
                && let Some(prop) = &view.group_by
            {
                let mut order = Vec::new();
                for column in groups {
                    let option = s(&column["value"]["value"]);
                    let id = if option.is_empty() {
                        Some("")
                    } else {
                        mapping.option(prop, option)
                    };
                    if let Some(id) = id {
                        if column["hidden"] == true {
                            view.group_hidden.push(id.into());
                        }
                        order.push(id.into());
                    } else {
                        drop(format!(
                            "board column {option}, which is not an option is not imported"
                        ));
                    }
                }
                view.group_order = Some(order);
            }
        }
        if matches!(kind, "calendar" | "timeline") {
            let axis = if kind == "calendar" {
                &format["calendar_by"]
            } else {
                &query["timeline_by"]
            };
            if let Some(key) = axis.as_str() {
                view.date_prop = mapping
                    .prop(key)
                    .and_then(|id| mapping.find(id))
                    .filter(|p| p.kind == PropType::Date)
                    .map(|p| p.id.clone());
                if view.date_prop.is_none() {
                    drop(format!(
                        "the {kind}'s date property {key}, which is not a date property that was imported is not imported"
                    ));
                }
            }
            if kind == "timeline" {
                if view.date_prop.is_none() {
                    view.date_prop = database
                        .properties
                        .iter()
                        .find(|p| p.kind == PropType::Date)
                        .map(|p| p.id.clone());
                }
                if let Some(zoom) = format["timeline_preference"]["zoomLevel"].as_str() {
                    if matches!(zoom, "day" | "week" | "month" | "quarter" | "year") {
                        view.zoom = Some(zoom.into());
                    } else {
                        drop(format!("the timeline zoom level {zoom} is not imported"));
                    }
                }
            }
        }
        for calc in array(&query["aggregations"]) {
            if kind != "table" {
                drop(format!(
                    "a calculation (a {kind} view shows none) is not imported"
                ));
                continue;
            }
            let key = s(&calc["property"]);
            let raw_fn = s(&calc["aggregator"]);
            let Some(id) = mapping.prop(key) else {
                drop(format!(
                    "a calculation ({raw_fn}) on property {key}, which is not imported is not imported"
                ));
                continue;
            };
            let Some(function) = aggregate(raw_fn) else {
                drop(format!("the calculation {raw_fn} is not imported"));
                continue;
            };
            let prop_kind = mapping.find(id).map_or("title", |p| type_name(p.kind));
            if !functions_for(prop_kind).contains(&function) {
                drop(format!(
                    "the calculation {raw_fn} on a {prop_kind} property is not imported"
                ));
                continue;
            }
            view.calcs
                .get_or_insert_with(BTreeMap::new)
                .insert(id.into(), function.into());
        }
        views.push(view);
    }
    views
}
