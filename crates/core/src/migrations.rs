use crate::{
    aggregate::is_function,
    model::{
        COLORS, ChartAnimate, ChartDef, ChartY, DatabaseDef, FilterRule, PropDef, PropType,
        PropValue, RelationDef, RollupDef, SelectOption, SortRule, ViewDef,
    },
    page_file::is_valid_id,
};
use serde_json::{Map, Value};
use std::ops::RangeInclusive;

pub const MIN_COLUMN_WIDTH: f64 = 80.0;
pub const MAX_COLUMN_WIDTH: f64 = 1200.0;

type Fields = Map<String, Value>;

fn text(object: &Fields, key: &str, limit: usize) -> Option<String> {
    let text = object.get(key)?.as_str()?;
    let end = text
        .char_indices()
        .nth(limit)
        .map_or(text.len(), |(index, _)| index);
    Some(text[..end].to_owned())
}

fn reference(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| s.chars().take(65).count() <= 64)
}

fn field(object: &Fields, key: &str) -> Option<String> {
    object.get(key).and_then(reference).map(str::to_owned)
}

fn operand(object: &Fields, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(reference)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn id(object: &Fields) -> Option<String> {
    object
        .get("id")?
        .as_str()
        .filter(|s| is_valid_id(s))
        .map(str::to_owned)
}

fn name(object: &Fields) -> String {
    text(object, "name", 200).unwrap_or_default()
}

fn choice(object: &Fields, key: &str, choices: &[&str]) -> Option<String> {
    object
        .get(key)?
        .as_str()
        .filter(|s| choices.contains(s))
        .map(str::to_owned)
}

fn function(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| is_function(s))
}

fn integer(object: &Fields, key: &str, range: RangeInclusive<u32>) -> Option<u32> {
    u32::try_from(object.get(key)?.as_u64()?)
        .ok()
        .filter(|n| range.contains(n))
}

fn flag(object: &Fields, key: &str) -> bool {
    object.get(key).and_then(Value::as_bool) == Some(true)
}

fn records<T>(object: &Fields, key: &str, read: impl FnMut(&Fields) -> Option<T>) -> Vec<T> {
    object
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(read)
        .collect()
}

fn strings(object: &Fields, key: &str) -> Option<Vec<String>> {
    Some(
        object
            .get(key)?
            .as_array()?
            .iter()
            .filter_map(reference)
            .map(str::to_owned)
            .collect(),
    )
}

fn select_option(object: &Fields) -> Option<SelectOption> {
    Some(SelectOption {
        id: id(object)?,
        name: name(object),
        color: choice(object, "color", COLORS).unwrap_or_else(|| "gray".to_owned()),
    })
}

fn relation(object: &Fields) -> Option<RelationDef> {
    let fields = object.get("relation")?.as_object()?;
    let result = RelationDef {
        database: operand(fields, "database"),
        reverse_of: operand(fields, "reverseOf"),
        limit: integer(fields, "limit", 1..=1000),
    };
    (result.database.is_some() || result.reverse_of.is_some() || result.limit.is_some())
        .then_some(result)
}

fn rollup(object: &Fields) -> Option<RollupDef> {
    let fields = object.get("rollup")?.as_object()?;
    Some(RollupDef {
        relation: operand(fields, "relation")?,
        property: operand(fields, "property")?,
        function: function(fields.get("function")?)?.to_owned(),
    })
}

fn property(object: &Fields) -> Option<PropDef> {
    let kind = match object.get("type")?.as_str()? {
        "text" => PropType::Text,
        "number" => PropType::Number,
        "select" => PropType::Select,
        "multiSelect" => PropType::MultiSelect,
        "date" => PropType::Date,
        "checkbox" => PropType::Checkbox,
        "url" => PropType::Url,
        "relation" => PropType::Relation,
        "formula" => PropType::Formula,
        "created" => PropType::Created,
        "edited" => PropType::Edited,
        "rollup" => PropType::Rollup,
        "button" => PropType::Button,
        "id" => PropType::Id,
        _ => return None,
    };
    let mut property = PropDef {
        id: id(object)?,
        name: name(object),
        kind,
        options: records(object, "options", select_option),
        display: choice(object, "display", &["bar"]),
        max: object
            .get("max")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite() && *n > 0.0),
        description: text(object, "description", 2000),
        date_format: text(object, "dateFormat", 100),
        ..PropDef::default()
    };
    match kind {
        PropType::Formula => {
            property.formula = text(object, "formula", 2000);
            property.result = choice(object, "result", &["checkbox", "number", "text", "date"]);
        }
        PropType::Relation => property.relation = relation(object),
        PropType::Rollup => property.rollup = rollup(object),
        PropType::Button => {
            property.button = object
                .get("button")
                .filter(|value| value.is_object())
                .cloned();
        }
        PropType::Id => property.prefix = text(object, "prefix", 32),
        _ => (),
    }
    if matches!(
        kind,
        PropType::Number | PropType::Formula | PropType::Rollup
    ) {
        property.number_format = choice(
            object,
            "numberFormat",
            &["number", "commas", "percent", "currency"],
        );
        property.currency = object
            .get("currency")
            .and_then(Value::as_str)
            .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase()))
            .map(str::to_owned);
        property.decimals = integer(object, "decimals", 0..=6).map(|n| n as u8);
    }
    Some(property)
}

fn filter_value(value: &Value) -> Option<PropValue> {
    Some(match value {
        Value::Null => PropValue::Null,
        Value::Bool(flag) => PropValue::Bool(*flag),
        Value::Number(number) => PropValue::Number(number.as_f64()?),
        Value::String(text) => PropValue::Text(text.clone()),
        Value::Array(items) => PropValue::List(
            items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
        ),
        Value::Object(_) => return None,
    })
}

fn filter(object: &Fields) -> Option<FilterRule> {
    let relative = choice(
        object,
        "relative",
        &[
            "today",
            "tomorrow",
            "yesterday",
            "weekAgo",
            "weekAhead",
            "monthAgo",
            "monthAhead",
        ],
    );
    Some(FilterRule {
        id: id(object)?,
        prop: operand(object, "prop")?,
        op: choice(
            object,
            "op",
            &[
                "is",
                "isNot",
                "contains",
                "notContains",
                "empty",
                "notEmpty",
                "gt",
                "gte",
                "lt",
                "lte",
            ],
        )?,
        value: if relative.is_some() {
            PropValue::Null
        } else {
            filter_value(object.get("value")?)?
        },
        relative,
    })
}

fn sort(object: &Fields) -> Option<SortRule> {
    let dir = if object.get("dir").and_then(Value::as_str) == Some("desc") {
        "desc"
    } else {
        "asc"
    };
    Some(SortRule {
        prop: operand(object, "prop")?,
        dir: dir.to_owned(),
    })
}

fn chart(object: &Fields) -> Option<ChartDef> {
    let y = object.get("y")?.as_object()?;
    Some(ChartDef {
        kind: choice(
            object,
            "kind",
            &[
                "bar", "column", "line", "donut", "area", "pie", "radar", "polar", "scatter",
                "bubble", "heatmap", "calendar", "cloud",
            ],
        )?,
        x: operand(object, "x")?,
        y: ChartY {
            function: function(y.get("function")?)?.to_owned(),
            property: operand(y, "property"),
        },
        sort: choice(object, "sort", &["x", "value"]).unwrap_or_default(),
        hide_empty: flag(object, "hideEmpty"),
        by: operand(object, "by"),
        x_group: choice(object, "xGroup", &["day", "week", "month", "year"]),
        size: operand(object, "size"),
        stacked: flag(object, "stacked"),
        scheme: choice(
            object,
            "scheme",
            &["green", "blue", "purple", "orange", "red"],
        ),
        animate: object
            .get("animate")
            .and_then(Value::as_object)
            .and_then(chart_animate),
    })
}

fn chart_animate(object: &Fields) -> Option<ChartAnimate> {
    let animate = ChartAnimate {
        duration: integer(object, "duration", 0..=5000),
        play: flag(object, "play"),
    };
    (animate != ChartAnimate::default()).then_some(animate)
}

fn view(object: &Fields) -> Option<ViewDef> {
    Some(ViewDef {
        id: id(object)?,
        name: name(object),
        kind: choice(
            object,
            "type",
            &[
                "table", "list", "board", "calendar", "gallery", "timeline", "chart",
            ],
        )?,
        filters: records(object, "filters", filter),
        sorts: records(object, "sorts", sort),
        group_by: field(object, "groupBy"),
        date_prop: field(object, "dateProp"),
        hidden: strings(object, "hidden").unwrap_or_default(),
        widths: object
            .get("widths")
            .and_then(Value::as_object)
            .map(|widths| {
                widths
                    .iter()
                    .filter_map(|(key, value)| {
                        Some((
                            key.clone(),
                            value.as_f64()?.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH),
                        ))
                    })
                    .collect()
            }),
        filter_mode: choice(object, "filterMode", &["and", "or"]),
        properties: strings(object, "properties"),
        wrap: flag(object, "wrap"),
        page_icons: flag(object, "pageIcons"),
        frozen: integer(object, "frozen", 0..=1000),
        group_order: strings(object, "groupOrder"),
        group_hidden: strings(object, "groupHidden").unwrap_or_default(),
        calcs: object.get("calcs").and_then(Value::as_object).map(|calcs| {
            calcs
                .iter()
                .filter(|(key, _)| !key.is_empty())
                .filter_map(|(key, value)| Some((key.clone(), function(value)?.to_owned())))
                .collect()
        }),
        chart: object
            .get("chart")
            .and_then(Value::as_object)
            .and_then(chart),
        end_prop: field(object, "endProp"),
        zoom: choice(object, "zoom", &["day", "week", "month", "quarter", "year"]),
        sub_items: choice(object, "subItems", &["nested", "flat"]),
        sub_group_by: operand(object, "subGroupBy"),
    })
}

pub fn normalize_database(raw: &Value) -> Option<DatabaseDef> {
    let object = raw.as_object()?;
    Some(DatabaseDef {
        properties: records(object, "properties", property),
        views: records(object, "views", view),
        description: text(object, "description", 5000),
        default_template: field(object, "defaultTemplate"),
        sub_items: operand(object, "subItems"),
        dependencies: operand(object, "dependencies"),
    })
}
