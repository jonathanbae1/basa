//! A page file as page fields and back: reading the frontmatter of a `.md` file into the
//! managed fields of a page, writing them again, and the typed read and write of the values of
//! database properties.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Map, Number, Value};

use crate::frontmatter::{self, BASA_KEYS, MANAGED_KEYS, emit};
use crate::model::{
    COLORS, DatabaseDef, MAX_ICON_LENGTH, MAX_TITLE_LENGTH, PageKind, PageMeta, PropDef, PropType,
    PropValue, SelectOption, ViewDef,
};
use crate::order_key::is_valid_key;
use crate::report::Report;

type Frontmatter = Map<String, Value>;

const MAX_COVER_UNITS: usize = 500;
const MAX_OPTION_NAME_UNITS: usize = 200;
const MAX_RELATION_ITEMS: usize = 500;
const MAX_ID_LENGTH: usize = 64;

/// Names a frontmatter key may not take as a database property: the keys the application reads
/// and writes itself.
const RESERVED_NAMES: [&str; 12] = [
    "title",
    "icon",
    "kind",
    "tags",
    "tag",
    "database",
    "cover",
    "id",
    "order",
    "favorite",
    "hideTasks",
    "aliases",
];

// ---------------------------------------------------------------------------------------------
// Helpers shared with other modules
// ---------------------------------------------------------------------------------------------

/// The 25 code points JavaScript's `trim` removes.
pub(crate) fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

pub(crate) fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The longest prefix of whole characters that is at most `limit` UTF-16 units long.
pub(crate) fn truncate_utf16(text: &str, limit: usize) -> &str {
    let mut used = 0;
    let cut = text.char_indices().find(|(_, c)| {
        used += c.len_utf16();
        used > limit
    });
    cut.map_or(text, |(at, _)| &text[..at])
}

/// A number as Rust prints it: no exponent, `NaN`, `inf`, and `0` for both zeros.
pub(crate) fn number_text(n: f64) -> String {
    if n == 0.0 {
        "0".to_string()
    } else {
        n.to_string()
    }
}

fn is_date_at(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 10
        && bytes[..10].iter().enumerate().all(|(at, byte)| {
            if matches!(at, 4 | 7) {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

/// The day, or the range `first/second`, at the start of the text. White space around the
/// slash is allowed; any text after the dates is ignored.
fn leading_day_or_range(text: &str) -> Option<String> {
    if !is_date_at(text) {
        return None;
    }
    let first = &text[..10];
    let after = js_trim_start(&text[10..]);
    if let Some(rest) = after.strip_prefix('/') {
        let rest = js_trim_start(rest);
        if is_date_at(rest) {
            return Some(format!("{first}/{}", &rest[..10]));
        }
    }
    Some(first.to_string())
}

fn js_trim_start(text: &str) -> &str {
    text.trim_start_matches(is_js_space)
}

/// A date or a range at the very start of the text (no leading white space).
pub(crate) fn day_or_range(text: &str) -> Option<String> {
    leading_day_or_range(text)
}

/// True for an id that is 1 to 64 ASCII letters, digits, `_` or `-`.
pub fn is_valid_id(id: &str) -> bool {
    (1..=MAX_ID_LENGTH).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The trimmed text of a cover value, when it is a string that names a file inside the vault:
/// no `..` and no URL scheme, at most 500 UTF-16 units. The result may be empty.
pub fn valid_cover(value: &Value) -> Option<String> {
    let trimmed = js_trim(value.as_str()?);
    let bytes = trimmed.as_bytes();
    let scheme = bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes
            .iter()
            .position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-')))
            .is_some_and(|end| bytes[end] == b':');
    if trimmed.contains("..") || scheme || utf16_len(trimmed) > MAX_COVER_UNITS {
        return None;
    }
    Some(trimmed.to_string())
}

/// True when a database property may not take this name.
pub fn reserved_property_name(name: &str) -> bool {
    RESERVED_NAMES.contains(&js_trim(name))
}

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Days since 1970-01-01 of a proleptic Gregorian date; `month` is 1 to 12.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let shifted = (month + 9) % 12;
    let day_of_year = (153 * shifted + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The title a page gets from its file name, or the long date of a daily page. The date is
/// built as JavaScript's `new Date(year, month - 1, day)` builds it: a month or day out of range
/// rolls over, and the years 0 to 99 mean 1900 to 1999.
pub fn implied_title(file_base: &str, daily_date: Option<&str>) -> String {
    let date = match daily_date {
        Some(date) if date.len() == 10 && is_date_at(date) => date,
        _ => return file_base.to_string(),
    };
    let number = |range: std::ops::Range<usize>| date[range].parse::<i64>().unwrap_or(0);
    let (mut year, month, day) = (number(0..4), number(5..7), number(8..10));
    if year < 100 {
        year += 1900;
    }
    let months = year * 12 + month - 1;
    let days = days_from_civil(months.div_euclid(12), months.rem_euclid(12) + 1, 1) + day - 1;
    let (year, month, day) = civil_from_days(days);
    let weekday = WEEKDAYS[(days + 4).rem_euclid(7) as usize];
    format!(
        "{weekday}, {} {day}, {year}",
        MONTH_NAMES[(month - 1) as usize]
    )
}

// ---------------------------------------------------------------------------------------------
// Reading a page
// ---------------------------------------------------------------------------------------------

/// What a caller keeps from a read so that the write can reuse the spelling, key order and
/// head of the file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageSource {
    pub key_order: Vec<String>,
    pub raw_data: Option<Frontmatter>,
    pub raw_head: String,
    pub raw_yaml: String,
    pub body: Option<String>,
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReadPage {
    /// The validated frontmatter title; the filename fallback is applied later.
    pub title: Option<String>,
    pub icon: Option<String>,
    pub cover: Option<String>,
    /// Only present when the file names a recognized page kind.
    pub kind: Option<PageKind>,
    pub tags: Vec<String>,
    pub database: Option<DatabaseDef>,
    pub id: Option<String>,
    pub order_key: Option<String>,
    pub favorite_key: Option<String>,
    pub hide_tasks: bool,
    pub data: Frontmatter,
    pub extra: Frontmatter,
    pub source: PageSource,
    pub body: String,
    pub error: Option<String>,
    pub reports: Vec<Report>,
}

impl ReadPage {
    fn empty(source: PageSource, body: String, error: Option<String>) -> ReadPage {
        ReadPage {
            title: None,
            icon: None,
            cover: None,
            kind: None,
            tags: Vec::new(),
            database: None,
            id: None,
            order_key: None,
            favorite_key: None,
            hide_tasks: false,
            data: Map::new(),
            extra: Map::new(),
            source,
            body,
            error,
            reports: Vec::new(),
        }
    }

    /// Copies what the file says into a page. What the file does not say is left as it is,
    /// except the title, icon, cover, tags, extra keys and the flags, which a file always sets.
    pub fn apply_to(&self, page: &mut PageMeta, file_base: &str) {
        page.title = match &self.title {
            Some(title) => title.clone(),
            None => implied_title(file_base, page.daily_date.as_deref()),
        };
        page.icon.clone_from(&self.icon);
        page.cover.clone_from(&self.cover);
        page.tags.clone_from(&self.tags);
        page.extra.clone_from(&self.extra);
        page.hide_tasks = self.hide_tasks;
        page.favorite = self.favorite_key.is_some();
        if let Some(key) = &self.order_key {
            page.order_key = Some(key.clone());
        }
        if let Some(key) = &self.favorite_key {
            page.favorite_key = Some(key.clone());
        }
        if let Some(kind) = self.kind {
            page.kind = kind;
        }
        if let Some(database) = &self.database {
            page.database = Some(database.clone());
        }
        if let Some(id) = &self.id {
            page.id.clone_from(id);
            page.id_stored = true;
        }
    }
}

fn kind_name(kind: PageKind) -> &'static str {
    match kind {
        PageKind::Database => "database",
        PageKind::Canvas => "canvas",
        PageKind::Journal => "journal",
        PageKind::Page => "page",
        PageKind::Templates => "templates",
    }
}

/// The title of a file: line breaks and tabs become one space each run, the length is capped,
/// and a blank title is no title.
fn read_title(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let mut flat = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        if matches!(c, '\t' | '\r' | '\n') {
            if !in_run {
                flat.push(' ');
            }
            in_run = true;
        } else {
            flat.push(c);
            in_run = false;
        }
    }
    let title = truncate_utf16(&flat, MAX_TITLE_LENGTH);
    (!title.chars().all(is_js_space)).then(|| title.to_string())
}

fn read_icon(value: Option<&Value>) -> Option<String> {
    let icon = value?.as_str()?;
    (!icon.is_empty() && icon.chars().count() <= MAX_ICON_LENGTH).then(|| icon.to_string())
}

fn read_kind(value: Option<&Value>) -> Option<PageKind> {
    match value?.as_str()? {
        "journal" => Some(PageKind::Journal),
        "templates" => Some(PageKind::Templates),
        "database" => Some(PageKind::Database),
        _ => None,
    }
}

fn read_aliases(value: Option<&Value>) -> Vec<String> {
    let trimmed = |text: &str| Some(js_trim(text).to_string()).filter(|text| !text.is_empty());
    match value {
        Some(Value::String(text)) => trimmed(text).into_iter().collect(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .filter_map(trimmed)
            .collect(),
        _ => Vec::new(),
    }
}

/// Turns the text of a `.md` file into the managed fields of a page, the unmanaged keys, the
/// raw material a later write needs and the problems found. It never fails: a problem is an
/// error or a report and every other field is filled in as far as it can be.
pub fn read_page_text(text: &str) -> ReadPage {
    let split = frontmatter::split_frontmatter(text);
    if split.head.is_empty() {
        let source = PageSource {
            body: Some(split.body.clone()),
            ..PageSource::default()
        };
        return ReadPage::empty(source, split.body, None);
    }
    let Some(data) = split.data else {
        let source = PageSource {
            raw_head: split.head,
            raw_yaml: split.yaml,
            body: Some(split.body.clone()),
            ..PageSource::default()
        };
        return ReadPage::empty(source, split.body, split.error);
    };

    let kind = read_kind(data.get("kind"));
    let tags = match data.get("tags") {
        Some(value) if !value.is_null() => frontmatter::read_tags(value),
        _ => data
            .get("tag")
            .map(frontmatter::read_tags)
            .unwrap_or_default(),
    };
    let database = if kind == Some(PageKind::Database) {
        data.get("database")
            .and_then(crate::migrations::normalize_database)
    } else {
        None
    };
    let key_of = |name: &str| {
        data.get(name)
            .and_then(Value::as_str)
            .filter(|key| is_valid_key(key))
            .map(str::to_string)
    };
    let id = data
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| is_valid_id(id))
        .map(str::to_string);
    let order_key = key_of("order");
    let favorite_key = key_of("favorite");
    let hide_tasks = data.get("hideTasks") == Some(&Value::Bool(true));

    let invalid = |key: &str, code: &str, valid: bool| -> Option<Report> {
        let value = data.get(key)?;
        (!valid).then(|| Report::Other {
            code: code.to_string(),
            message: format!("the value of `{key}:` is not valid and was ignored: {value}"),
        })
    };
    let reports: Vec<Report> = [
        invalid("id", "invalid_id", id.is_some()),
        invalid("order", "invalid_order", order_key.is_some()),
        invalid("favorite", "invalid_favorite", favorite_key.is_some()),
        invalid("hideTasks", "invalid_hide_tasks", hide_tasks),
    ]
    .into_iter()
    .flatten()
    .collect();

    let source = PageSource {
        key_order: data.keys().cloned().collect(),
        raw_data: Some(data.clone()),
        raw_head: split.head,
        raw_yaml: split.yaml,
        body: Some(split.body.clone()),
        aliases: read_aliases(data.get("aliases")),
    };
    let extra: Frontmatter = data
        .iter()
        .filter(|(key, _)| !is_canonical(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    ReadPage {
        title: read_title(data.get("title")),
        icon: read_icon(data.get("icon")),
        cover: data.get("cover").and_then(valid_cover),
        kind,
        tags,
        database,
        id,
        order_key,
        favorite_key,
        hide_tasks,
        data,
        extra,
        source,
        body: split.body,
        error: None,
        reports,
    }
}

// ---------------------------------------------------------------------------------------------
// Writing a page
// ---------------------------------------------------------------------------------------------

/// A number as a JSON number: integral values become integers, others stay floats; a value
/// that is not finite becomes `null`.
fn json_number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.2e18 {
        Value::Number(Number::from(n as i64))
    } else {
        Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

fn float_number(n: f64) -> Value {
    Number::from_f64(n).map_or(Value::Null, Value::Number)
}

fn non_empty(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn strings(items: &[String]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|item| Value::String(item.clone()))
            .collect(),
    )
}

fn prop_value_json(value: &PropValue) -> Value {
    match value {
        PropValue::Null => Value::Null,
        PropValue::Bool(flag) => Value::Bool(*flag),
        PropValue::Number(number) => float_number(*number),
        PropValue::Text(text) => Value::String(text.clone()),
        PropValue::List(items) => strings(items),
    }
}

fn type_name(kind: PropType) -> Value {
    serde_json::to_value(kind).unwrap_or(Value::Null)
}

fn prop_to_yaml(prop: &PropDef) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), Value::String(prop.id.clone()));
    out.insert("name".into(), Value::String(prop.name.clone()));
    out.insert("type".into(), type_name(prop.kind));
    if !prop.options.is_empty() {
        let options = prop.options.iter().map(|option| {
            let mut entry = Map::new();
            entry.insert("id".into(), Value::String(option.id.clone()));
            entry.insert("name".into(), Value::String(option.name.clone()));
            entry.insert("color".into(), Value::String(option.color.clone()));
            Value::Object(entry)
        });
        out.insert("options".into(), Value::Array(options.collect()));
    }
    if prop.kind == PropType::Formula
        && let Some(formula) = non_empty(prop.formula.as_deref())
    {
        out.insert("formula".into(), Value::String(formula.to_string()));
    }
    let bar = prop.display.as_deref() == Some("bar");
    if bar {
        out.insert("display".into(), Value::String("bar".into()));
        if let Some(max) = prop.max.filter(|max| *max != 0.0) {
            out.insert("max".into(), json_number(max));
        }
    }
    if let Some(description) = non_empty(prop.description.as_deref()) {
        out.insert("description".into(), Value::String(description.to_string()));
    }
    if let Some(format) = non_empty(prop.date_format.as_deref()) {
        out.insert("dateFormat".into(), Value::String(format.to_string()));
    }
    if prop.kind == PropType::Formula
        && let Some(result) = non_empty(prop.result.as_deref())
    {
        out.insert("result".into(), Value::String(result.to_string()));
    }
    if prop.kind == PropType::Relation
        && let Some(relation) = &prop.relation
        && (relation.database.is_some()
            || relation.reverse_of.is_some()
            || relation.limit.is_some())
    {
        let mut entry = Map::new();
        if let Some(database) = &relation.database {
            entry.insert("database".into(), Value::String(database.clone()));
        }
        if let Some(reverse) = &relation.reverse_of {
            entry.insert("reverseOf".into(), Value::String(reverse.clone()));
        }
        if let Some(limit) = relation.limit {
            entry.insert("limit".into(), Value::Number(Number::from(limit)));
        }
        out.insert("relation".into(), Value::Object(entry));
    }
    if prop.kind == PropType::Rollup
        && let Some(rollup) = &prop.rollup
    {
        let mut entry = Map::new();
        entry.insert("relation".into(), Value::String(rollup.relation.clone()));
        entry.insert("property".into(), Value::String(rollup.property.clone()));
        entry.insert("function".into(), Value::String(rollup.function.clone()));
        out.insert("rollup".into(), Value::Object(entry));
    }
    if matches!(
        prop.kind,
        PropType::Number | PropType::Formula | PropType::Rollup
    ) {
        if let Some(format) = non_empty(prop.number_format.as_deref()) {
            out.insert("numberFormat".into(), Value::String(format.to_string()));
        }
        if let Some(currency) = non_empty(prop.currency.as_deref()) {
            out.insert("currency".into(), Value::String(currency.to_string()));
        }
        if let Some(decimals) = prop.decimals {
            out.insert("decimals".into(), Value::Number(Number::from(decimals)));
        }
    }
    if prop.kind == PropType::Button
        && let Some(button) = &prop.button
    {
        out.insert("button".into(), button.clone());
    }
    if prop.kind == PropType::Id
        && let Some(prefix) = non_empty(prop.prefix.as_deref())
    {
        out.insert("prefix".into(), Value::String(prefix.to_string()));
    }
    Value::Object(out)
}

fn view_to_yaml(view: &ViewDef) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), Value::String(view.id.clone()));
    out.insert("name".into(), Value::String(view.name.clone()));
    out.insert("type".into(), Value::String(view.kind.clone()));
    if !view.filters.is_empty() {
        let filters = view.filters.iter().map(|filter| {
            let mut entry = Map::new();
            entry.insert("id".into(), Value::String(filter.id.clone()));
            entry.insert("prop".into(), Value::String(filter.prop.clone()));
            entry.insert("op".into(), Value::String(filter.op.clone()));
            match &filter.relative {
                Some(relative) => entry.insert("relative".into(), Value::String(relative.clone())),
                None => entry.insert("value".into(), prop_value_json(&filter.value)),
            };
            Value::Object(entry)
        });
        out.insert("filters".into(), Value::Array(filters.collect()));
    }
    if !view.sorts.is_empty() {
        let sorts = view.sorts.iter().map(|sort| {
            let mut entry = Map::new();
            entry.insert("prop".into(), Value::String(sort.prop.clone()));
            entry.insert("dir".into(), Value::String(sort.dir.clone()));
            Value::Object(entry)
        });
        out.insert("sorts".into(), Value::Array(sorts.collect()));
    }
    let mut named = |key: &str, value: &Option<String>| {
        if let Some(text) = non_empty(value.as_deref()) {
            out.insert(key.into(), Value::String(text.to_string()));
        }
    };
    named("groupBy", &view.group_by);
    named("dateProp", &view.date_prop);
    if !view.hidden.is_empty() {
        out.insert("hidden".into(), strings(&view.hidden));
    }
    if let Some(widths) = view.widths.as_ref().filter(|widths| !widths.is_empty()) {
        let entries = widths
            .iter()
            .map(|(key, width)| (key.clone(), json_number(*width)));
        out.insert("widths".into(), Value::Object(entries.collect()));
    }
    if let Some(mode) = non_empty(view.filter_mode.as_deref()) {
        out.insert("filterMode".into(), Value::String(mode.to_string()));
    }
    if let Some(properties) = &view.properties {
        out.insert("properties".into(), strings(properties));
    }
    if view.wrap {
        out.insert("wrap".into(), Value::Bool(true));
    }
    if view.page_icons {
        out.insert("pageIcons".into(), Value::Bool(true));
    }
    if let Some(frozen) = view.frozen {
        out.insert("frozen".into(), Value::Number(Number::from(frozen)));
    }
    if let Some(order) = &view.group_order {
        out.insert("groupOrder".into(), strings(order));
    }
    if !view.group_hidden.is_empty() {
        out.insert("groupHidden".into(), strings(&view.group_hidden));
    }
    if let Some(calcs) = view.calcs.as_ref().filter(|calcs| !calcs.is_empty()) {
        let entries = calcs
            .iter()
            .map(|(key, calc)| (key.clone(), Value::String(calc.clone())));
        out.insert("calcs".into(), Value::Object(entries.collect()));
    }
    if let Some(chart) = &view.chart {
        let mut y = Map::new();
        y.insert("function".into(), Value::String(chart.y.function.clone()));
        if let Some(property) = &chart.y.property {
            y.insert("property".into(), Value::String(property.clone()));
        }
        let mut entry = Map::new();
        entry.insert("kind".into(), Value::String(chart.kind.clone()));
        entry.insert("x".into(), Value::String(chart.x.clone()));
        entry.insert("y".into(), Value::Object(y));
        if !chart.sort.is_empty() {
            entry.insert("sort".into(), Value::String(chart.sort.clone()));
        }
        if chart.hide_empty {
            entry.insert("hideEmpty".into(), Value::Bool(true));
        }
        for (key, value) in [
            ("by", &chart.by),
            ("xGroup", &chart.x_group),
            ("size", &chart.size),
        ] {
            if let Some(text) = non_empty(value.as_deref()) {
                entry.insert(key.into(), Value::String(text.to_string()));
            }
        }
        if chart.stacked {
            entry.insert("stacked".into(), Value::Bool(true));
        }
        if let Some(scheme) = &chart.scheme {
            entry.insert("scheme".into(), Value::String(scheme.clone()));
        }
        if let Some(animate) = &chart.animate {
            let mut play = Map::new();
            if let Some(duration) = animate.duration {
                play.insert("duration".into(), Value::Number(Number::from(duration)));
            }
            if animate.play {
                play.insert("play".into(), Value::Bool(true));
            }
            entry.insert("animate".into(), Value::Object(play));
        }
        out.insert("chart".into(), Value::Object(entry));
    }
    let mut named = |key: &str, value: &Option<String>| {
        if let Some(text) = non_empty(value.as_deref()) {
            out.insert(key.into(), Value::String(text.to_string()));
        }
    };
    named("endProp", &view.end_prop);
    named("zoom", &view.zoom);
    named("subItems", &view.sub_items);
    named("subGroupBy", &view.sub_group_by);
    Value::Object(out)
}

fn database_to_yaml(database: &DatabaseDef) -> Value {
    let mut out = Map::new();
    let mut named = |key: &str, value: &Option<String>| {
        if let Some(text) = non_empty(value.as_deref()) {
            out.insert(key.into(), Value::String(text.to_string()));
        }
    };
    named("description", &database.description);
    named("defaultTemplate", &database.default_template);
    named("subItems", &database.sub_items);
    named("dependencies", &database.dependencies);
    out.insert(
        "properties".into(),
        Value::Array(database.properties.iter().map(prop_to_yaml).collect()),
    );
    out.insert(
        "views".into(),
        Value::Array(database.views.iter().map(view_to_yaml).collect()),
    );
    Value::Object(out)
}

/// The managed frontmatter of a page: title, icon, cover, kind, tags, ids, row properties and
/// the database definition, in that order. The unmanaged keys are not part of it.
pub fn managed_frontmatter(
    page: &PageMeta,
    filename_stem: &str,
    parent_database: Option<&DatabaseDef>,
) -> Frontmatter {
    let implied = implied_title(filename_stem, page.daily_date.as_deref());
    let mut out = Map::new();
    let title = page.display_title();
    if title != implied {
        out.insert("title".into(), Value::String(title.to_string()));
    }
    if let Some(icon) = non_empty(page.icon.as_deref()) {
        out.insert("icon".into(), Value::String(icon.to_string()));
    }
    if let Some(cover) = non_empty(page.cover.as_deref()) {
        out.insert("cover".into(), Value::String(cover.to_string()));
    }
    if matches!(
        page.kind,
        PageKind::Journal | PageKind::Templates | PageKind::Database
    ) {
        out.insert(
            "kind".into(),
            Value::String(kind_name(page.kind).to_string()),
        );
    }
    if !page.tags.is_empty() {
        out.insert("tags".into(), strings(&page.tags));
    }
    let own = [
        ("id", page.id_stored.then(|| page.id.clone())),
        ("order", page.order_key.clone()),
        ("favorite", page.favorite_key.clone()),
    ];
    for (key, value) in own {
        if let Some(value) = value {
            out.insert(key.to_string(), Value::String(value));
        }
    }
    if page.hide_tasks {
        out.insert("hideTasks".into(), Value::Bool(true));
    }
    if let Some(database) = parent_database {
        for prop in database
            .properties
            .iter()
            .filter(|prop| !prop.is_computed())
        {
            if let Some(value) = write_property(prop, page.properties.get(&prop.id)) {
                out.insert(prop.name.clone(), value);
            }
        }
    }
    if page.kind == PageKind::Database
        && let Some(database) = &page.database
    {
        out.insert("database".into(), database_to_yaml(database));
    }
    out
}

/// The keys the writer reads as its own; a property name that matches one of them case
/// insensitively does not take the spelling of the file.
fn is_canonical(key: &str) -> bool {
    MANAGED_KEYS.contains(&key) || BASA_KEYS.contains(&key)
}

/// The frontmatter of a page: the keys the file already had in its order and spelling, then
/// new managed keys, then the unmanaged ones, then a new `id` and a new `order`.
pub fn compose_frontmatter(
    managed: Frontmatter,
    extra: &Frontmatter,
    source: Option<&PageSource>,
) -> Frontmatter {
    let key_order: &[String] = source.map_or(&[], |source| &source.key_order);
    // A property named `status` written as `Status` in the file keeps the file's spelling.
    let mut spelled: HashMap<&str, &str> = HashMap::new();
    let mut claimed: HashSet<&str> = HashSet::new();
    for key in managed
        .keys()
        .filter(|key| !is_canonical(key) && !key_order.contains(key))
    {
        let lowered = key.to_lowercase();
        let free = |file_key: &&String| {
            !claimed.contains(file_key.as_str())
                && !managed.contains_key(file_key.as_str())
                && !extra.contains_key(file_key.as_str())
                && file_key.to_lowercase() == lowered
        };
        if let Some(file_key) = key_order.iter().find(free) {
            claimed.insert(file_key.as_str());
            spelled.insert(file_key.as_str(), key.as_str());
        }
    }
    let mut out = Map::new();
    let mut placed_managed: HashSet<&str> = HashSet::new();
    let mut placed_extra: HashSet<&str> = HashSet::new();
    for file_key in key_order {
        if let Some((key, value)) = managed.get_key_value(file_key.as_str()) {
            out.insert(file_key.clone(), value.clone());
            placed_managed.insert(key.as_str());
        } else if let Some(key) = spelled.get(file_key.as_str()) {
            out.insert(file_key.clone(), managed[*key].clone());
            placed_managed.insert(key);
        } else if let Some((key, value)) = extra.get_key_value(file_key.as_str()) {
            out.insert(file_key.clone(), value.clone());
            placed_extra.insert(key.as_str());
        }
    }
    for (key, value) in &managed {
        if !placed_managed.contains(key.as_str()) && key != "id" && key != "order" {
            out.insert(key.clone(), value.clone());
            placed_managed.insert(key.as_str());
        }
    }
    for (key, value) in extra {
        if !placed_extra.contains(key.as_str()) && !out.contains_key(key) {
            out.insert(key.clone(), value.clone());
        }
    }
    for key in ["id", "order"] {
        if let Some(value) = managed.get(key)
            && !placed_managed.contains(key)
        {
            out.insert(key.to_string(), value.clone());
        }
    }
    out
}

/// Maps are the same when they hold the same keys with the same values, in any order.
fn same_map(left: &Frontmatter, right: &Frontmatter) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .all(|(key, value)| right.get(key).is_some_and(|other| same_value(value, other)))
}

fn same_value(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_value(x, y))
        }
        (Value::Object(a), Value::Object(b)) => same_map(a, b),
        _ => left == right,
    }
}

/// Whether a string value of a top-level key is written in double quotes: valid ids and
/// valid order keys only.
fn is_forced_string(key: &str, text: &str) -> bool {
    match key {
        "id" => is_valid_id(text),
        "order" | "favorite" => is_valid_key(text),
        _ => false,
    }
}

/// The text of a page file. A file whose head already says the same keeps its head byte for
/// byte; otherwise the block is written again with LF line breaks.
pub fn render_page_text(
    frontmatter: Frontmatter,
    prior: Option<&PageSource>,
    body: &str,
) -> String {
    if let Some(source) = prior
        && !source.raw_head.is_empty()
        && let Some(raw) = &source.raw_data
        && same_map(&frontmatter, raw)
    {
        return format!("{}{body}", source.raw_head);
    }
    if frontmatter.is_empty() {
        return body.to_string();
    }
    format!(
        "---\n{}\n---\n{body}",
        emit::mapping_text(&frontmatter, &is_forced_string)
    )
}

// ---------------------------------------------------------------------------------------------
// Property values
// ---------------------------------------------------------------------------------------------

/// The value of a property as it is written in frontmatter, or `None` when nothing is written.
pub fn write_property(prop: &PropDef, value: Option<&PropValue>) -> Option<Value> {
    let value = value?;
    if matches!(value, PropValue::Null) || prop.is_computed() {
        return None;
    }
    match prop.kind {
        PropType::Text | PropType::Url | PropType::Date | PropType::Id => match value {
            PropValue::Text(text) => (!text.is_empty()).then(|| Value::String(text.clone())),
            PropValue::Bool(flag) => Some(Value::String(flag.to_string())),
            PropValue::Number(number) => Some(Value::String(number_text(*number))),
            PropValue::List(items) => Some(Value::String(items.join(","))),
            PropValue::Null => None,
        },
        PropType::Number => match value {
            PropValue::Number(number) if number.is_finite() => Some(json_number(*number)),
            _ => None,
        },
        PropType::Checkbox => (*value == PropValue::Bool(true)).then_some(Value::Bool(true)),
        PropType::Select => match value {
            PropValue::Text(id) => prop
                .options
                .iter()
                .find(|option| option.id == *id)
                .map(|option| Value::String(option.name.clone())),
            _ => None,
        },
        PropType::MultiSelect => match value {
            PropValue::List(ids) => {
                let names: Vec<Value> = ids
                    .iter()
                    .filter_map(|id| prop.options.iter().find(|option| option.id == *id))
                    .map(|option| Value::String(option.name.clone()))
                    .collect();
                (!names.is_empty()).then_some(Value::Array(names))
            }
            _ => None,
        },
        PropType::Relation => {
            let items: Vec<String> = match value {
                PropValue::Text(text) => vec![text.clone()],
                PropValue::List(items) => items.clone(),
                PropValue::Bool(flag) => vec![flag.to_string()],
                PropValue::Number(number) => vec![number_text(*number)],
                PropValue::Null => Vec::new(),
            };
            let links: Vec<Value> = items
                .iter()
                .filter(|item| !item.is_empty())
                .map(|item| Value::String(format!("[[{item}]]")))
                .collect();
            (!links.is_empty()).then_some(Value::Array(links))
        }
        PropType::Rollup
        | PropType::Button
        | PropType::Formula
        | PropType::Edited
        | PropType::Created => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReadProperty {
    pub value: PropValue,
    /// The options the read created, in order; the caller appends them to the property.
    pub added: Vec<SelectOption>,
}

/// JavaScript's `Number(text)` for a text that is already trimmed: an empty text is 0, `0x`,
/// `0o` and `0b` prefixes are read, and anything else must be a decimal literal. `NaN` when
/// the text is not a number.
fn js_to_number(text: &str) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let prefixed = |digits: &str, radix: u32| {
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return f64::NAN;
        }
        digits.chars().fold(0.0, |acc, c| {
            acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
        })
    };
    let lower = text.get(..2).map(str::to_ascii_lowercase);
    match lower.as_deref() {
        Some("0x") => return prefixed(&text[2..], 16),
        Some("0o") => return prefixed(&text[2..], 8),
        Some("0b") => return prefixed(&text[2..], 2),
        _ => {}
    }
    let bytes = text.as_bytes();
    let mut at = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let digits = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let whole = digits(at);
    at += whole;
    let mut fraction = 0;
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        fraction = digits(at);
        at += fraction;
    }
    if whole + fraction == 0 {
        return f64::NAN;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        let run = digits(at);
        if run == 0 {
            return f64::NAN;
        }
        at += run;
    }
    if at != bytes.len() {
        return f64::NAN;
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

/// A scalar read as text: strings as they are, numbers and booleans by their text.
fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) => Some(number_text(number.as_f64().unwrap_or(f64::NAN))),
        _ => None,
    }
}

/// Finds the option with this name (ignoring case), or creates it with the next palette colour.
fn option_id(
    prop: &PropDef,
    added: &mut Vec<SelectOption>,
    name: &str,
    new_option_id: &mut dyn FnMut() -> String,
) -> String {
    let lowered = name.to_lowercase();
    if let Some(option) = prop
        .options
        .iter()
        .chain(added.iter())
        .find(|option| option.name.to_lowercase() == lowered)
    {
        return option.id.clone();
    }
    let option = SelectOption {
        id: new_option_id(),
        name: truncate_utf16(name, MAX_OPTION_NAME_UNITS).to_string(),
        color: COLORS[(prop.options.len() + added.len()) % COLORS.len()].to_string(),
    };
    let id = option.id.clone();
    added.push(option);
    id
}

/// The target of a relation item: surrounding `[[ ]]` and an alias after `|` are removed.
fn relation_target(item: &str) -> String {
    let item = js_trim(item);
    let item = item.strip_prefix("[[").unwrap_or(item);
    let item = item.strip_suffix("]]").unwrap_or(item);
    let item = item.split('|').next().unwrap_or(item);
    js_trim(item).to_string()
}

/// Splits on commas that are not inside a `[[...]]` link.
fn split_relation(text: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if let Some(inner) = rest.strip_prefix("[[")
            && let Some(close) = inner.find(']')
            && inner[close..].starts_with("]]")
        {
            at += 2 + close + 2;
        } else if rest.starts_with(',') {
            items.push(&text[start..at]);
            at += 1;
            start = at;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    items.push(&text[start..]);
    items
}

/// Reads the raw frontmatter value of a property into a typed value. Options the value names
/// that the property does not have are returned in `added`.
pub fn read_property(
    prop: &PropDef,
    raw: &Value,
    new_option_id: &mut dyn FnMut() -> String,
) -> ReadProperty {
    let mut added = Vec::new();
    let value = match prop.kind {
        PropType::Text | PropType::Url | PropType::Id => match raw {
            Value::String(text) => Some(js_trim(text).to_string())
                .filter(|text| !text.is_empty())
                .map(PropValue::Text),
            Value::Bool(_) | Value::Number(_) => scalar_text(raw).map(PropValue::Text),
            _ => None,
        },
        PropType::Number => match raw {
            Value::Number(number) => number
                .as_f64()
                .filter(|number| number.is_finite())
                .map(PropValue::Number),
            Value::String(text) if !text.is_empty() => Some(js_to_number(js_trim(text)))
                .filter(|number| number.is_finite())
                .map(PropValue::Number),
            _ => None,
        },
        PropType::Checkbox => Some(PropValue::Bool(match raw {
            Value::Bool(flag) => *flag,
            Value::String(text) => {
                matches!(js_trim(text).to_lowercase().as_str(), "true" | "yes" | "x")
            }
            _ => false,
        })),
        PropType::Date => match raw {
            Value::String(text) => leading_day_or_range(js_trim_start(text)).map(PropValue::Text),
            _ => None,
        },
        PropType::Select => {
            let name = match raw {
                Value::Array(items) => items.first().and_then(scalar_text),
                other => scalar_text(other),
            };
            name.map(|name| js_trim(&name).to_string())
                .filter(|name| !name.is_empty())
                .map(|name| PropValue::Text(option_id(prop, &mut added, &name, new_option_id)))
        }
        PropType::MultiSelect => {
            let names: Option<Vec<String>> = match raw {
                Value::String(text) => Some(
                    text.split(',')
                        .map(|piece| js_trim(piece).to_string())
                        .collect(),
                ),
                Value::Array(items) => items
                    .iter()
                    .filter(|item| !item.is_null())
                    .map(|item| scalar_text(item).map(|text| js_trim(&text).to_string()))
                    .collect(),
                _ => None,
            };
            let mut ids: Vec<String> = Vec::new();
            for name in names
                .unwrap_or_default()
                .iter()
                .filter(|name| !name.is_empty())
            {
                let id = option_id(prop, &mut added, name, new_option_id);
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            (!ids.is_empty()).then_some(PropValue::List(ids))
        }
        PropType::Relation => {
            let items: Option<Vec<String>> = match raw {
                Value::String(text) => Some(
                    split_relation(text)
                        .into_iter()
                        .map(relation_target)
                        .collect(),
                ),
                Value::Array(items) => items
                    .iter()
                    .filter(|item| !item.is_null())
                    .map(|item| scalar_text(item).map(|text| relation_target(&text)))
                    .collect(),
                _ => None,
            };
            let mut targets: Vec<String> = Vec::new();
            for target in items.unwrap_or_default() {
                if !target.is_empty()
                    && !targets.contains(&target)
                    && targets.len() < MAX_RELATION_ITEMS
                {
                    targets.push(target);
                }
            }
            (!targets.is_empty()).then_some(PropValue::List(targets))
        }
        PropType::Rollup
        | PropType::Button
        | PropType::Formula
        | PropType::Edited
        | PropType::Created => None,
    };
    ReadProperty {
        value: value.unwrap_or(PropValue::Null),
        added,
    }
}

/// Moves the values of the database's properties out of `extra` into `properties`. A key whose
/// value read as nothing stays in `extra`, unless it was null or empty.
pub fn take_properties(
    database: &mut DatabaseDef,
    extra: &mut Frontmatter,
    properties: &mut BTreeMap<String, PropValue>,
    new_option_id: &mut dyn FnMut() -> String,
) {
    let count = database.properties.len();
    for index in 0..count {
        if database.properties[index].is_computed() {
            continue;
        }
        let prop = &database.properties[index];
        let Some(key) = frontmatter::find_key(extra, &prop.name).map(str::to_string) else {
            continue;
        };
        let raw = extra[&key].clone();
        let read = read_property(prop, &raw, new_option_id);
        let emptied = raw.is_null() || raw.as_str() == Some("");
        let stored = read.value != PropValue::Null;
        let id = prop.id.clone();
        database.properties[index].options.extend(read.added);
        if stored {
            properties.insert(id, read.value);
        }
        if stored || emptied {
            extra.shift_remove(&key);
        }
    }
}
