//! Projections of ordinary Markdown for display blocks. Loading, validating and writing a page never
//! serializes a projection over source: the bytes a block has stay as they are. [`canonical`] returns
//! the normal YAML text of a fence block, and only an explicit user action writes it.
use crate::aggregate;
use crate::daily::{Date, date_parts};
use crate::frontmatter::emit::{Quote, number_text, string_text};
use crate::model::DocNode;
use regex::Regex;
use saphyr_parser::{Event, Parser};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

const LIMIT: usize = 16 * 1024;
const MAX_NUMBER: i64 = 9_007_199_254_740_991;

/// Types whose data rows are `{label, value}` or, with `series`, `{label, values}`.
const SERIES_TYPES: [&str; 9] = [
    "bar", "column", "line", "area", "pie", "donut", "radar", "polar", "cloud",
];
const CHART_TYPES: [&str; 13] = [
    "bar", "column", "line", "area", "pie", "donut", "radar", "polar", "cloud", "scatter",
    "bubble", "heatmap", "calendar",
];

fn object(required: &[&str], properties: &Value) -> Value {
    json!({"type":"object","required":required,"additionalProperties":false,"properties":properties})
}

fn array(items: &Value, min: usize, max: usize) -> Value {
    json!({"type":"array","items":items,"minItems":min,"maxItems":max})
}

fn one_of(options: &[&Value], expected: &str) -> Value {
    json!({"oneOf":options,"expected":expected})
}

// The public descriptor and the parser share the same closed set of fields. Callout
// schemas describe the projection of the pipe-separated metadata and plain body.
static BLOCKS: LazyLock<Value> = LazyLock::new(|| {
    let text = json!({"type":"string","pattern":r"\S"});
    let number = json!({"type":"number","minimum":-MAX_NUMBER,"maximum":MAX_NUMBER});
    let size = json!({"type":"number","minimum":0,"maximum":MAX_NUMBER});
    let boolean = json!({"type":"boolean"});
    let time = json!({"type":"string","format":"date-time"});
    let date = json!({"type":"string","format":"date"});
    let link = json!({"type":"string","format":"wiki-link"});
    let text_or_number = one_of(&[&text, &number], "expected text or a number");
    let texts = |max| array(&text, 1, max);

    let field = object(&["label", "value"], &json!({"label":text,"value":text}));
    let mut stat = object(
        &["label"],
        &json!({"label":text,"value":text_or_number,"unit":text,"delta":number,
            "good":{"enum":["up","down"]},"note":text,
            "from":object(&["database","view","calc"], &json!({"database":text,"view":text,
                "calc":{"enum":aggregate::FUNCTIONS},"property":text}))}),
    );
    stat["exactlyOne"] = json!(["value", "from"]);

    let mut timeline = object(
        &[],
        &json!({"title":text,
            "items":array(&object(&["date","label"], &json!({"date":{"type":"string","format":"event-date"},
                "label":text,"detail":text,
                "state":{"enum":["done","planned","at risk","blocked"]},"link":link})),1,128),
            "from":object(&["database","view","date","label"],
                &json!({"database":text,"view":text,"date":text,"label":text}))}),
    );
    timeline["exactlyOne"] = json!(["items", "from"]);

    let option = object(
        &["name"],
        &json!({"name":text,"summary":text,"pros":texts(16),"cons":texts(16),
            "facts":{"type":"map","values":text_or_number,"minProperties":1,"maxProperties":16}}),
    );

    let point = object(
        &["label", "value"],
        &json!({"label":text,"value":number,"link":link}),
    );
    let series_row = object(
        &["label", "values"],
        &json!({"label":text,"values":array(&number,1,4),"link":link}),
    );
    let scatter = object(
        &["x", "y"],
        &json!({"x":number,"y":number,"size":size,"label":text,"link":link}),
    );
    let bubble = object(
        &["x", "y", "size"],
        &json!({"x":number,"y":number,"size":size,"label":text,"link":link}),
    );
    let heat = object(
        &["x", "y", "value"],
        &json!({"x":text,"y":text,"value":number}),
    );
    let day_value = object(&["date", "value"], &json!({"date":date,"value":number}));
    let table = object(
        &["table", "label", "value"],
        &json!({"table":{"type":"string","format":"block-id"},"label":text,
            "value":one_of(&[&text, &texts(4)], "expected a name or a list of up to 4 names")}),
    );
    let database = object(
        &["database", "view", "label", "value"],
        &json!({"database":text,"view":text,"label":text,
            "value":one_of(&[&text, &texts(4)], "expected a name or a list of up to 4 names")}),
    );
    let row = one_of(
        &[&point, &series_row, &scatter, &heat, &day_value],
        "expected {label, value}, {label, values}, {x, y}, {x, y, value} or {date, value}",
    );
    let mut chart = object(
        &["type"],
        &json!({"title":text,"type":{"enum":CHART_TYPES},
            "series":texts(4),"stacked":boolean,"unit":text,
            "scheme":{"enum":["green","blue","purple","orange","red"]},
            "animate":object(&[], &json!({"duration":{"type":"number","minimum":0,"maximum":5000},"play":boolean})),
            "from":one_of(&[&table, &database], "expected table or database/view with label and value"),
            "data":array(&row,1,256)}),
    );
    chart["anyOf"] = json!([{"required":["from"]},{"required":["data"]}]);
    let data_items = json!({
        "point":{"types":SERIES_TYPES,"item":point},
        "series":{"types":SERIES_TYPES,"item":series_row},
        "scatter":{"types":["scatter"],"item":scatter},
        "bubble":{"types":["bubble"],"item":bubble},
        "heatmap":{"types":["heatmap"],"item":heat},
        "calendar":{"types":["calendar"],"item":day_value}
    });
    json!({
        "status": {"syntax":"callout","header":"[!status|state:...|owner:...|due:...|updated:...] Title",
            "body":"Label: value per hard line or paragraph; - [ ] tasks become needs; other Markdown is allowed",
            "schema":object(&["state","fields"], &json!({"title":text,"owner":text,"due":date,"updated":date,
                "fields":array(&field,0,32),"needs":array(&text,1,32),
                "state":{"enum":["on track","at risk","blocked","paused","done"]}}))},
        "source": {"syntax":"callout","header":"[!source|url:...|kind:...|read:...|confidence:...] Title",
            "body":"Optional plain quote; kind maps to sourceKind",
            "schema":object(&["url","sourceKind"], &json!({"title":text,"quote":text,
                "url":{"type":"string","format":"http-url"},"sourceKind":text,"read":date,
                "confidence":{"enum":["low","medium","high"]}}))},
        "stats": {"syntax":"fence","description":"Give each item either value or from",
            "schema":object(&["items"], &json!({"title":text,"items":array(&stat,1,6)}))},
        "timeline": {"syntax":"fence","description":"Give either items or from. An item may be written - YYYY-MM-DD: text. A date is YYYY-MM-DD, YYYY-MM or start..end",
            "schema":timeline},
        "chart": {"syntax":"fence","schema":chart,"dataItems":data_items,
            "description":"Prefer from over data. Pie and donut values must be nonnegative with a positive total. Rows follow the type; with series each row has one value per series name; a bubble row needs size."},
        "compare": {"syntax":"fence","description":"pick must equal the name of one option; names are unique",
            "schema":object(&["options","pick"], &json!({"title":text,"options":array(&option,2,4),"pick":text,"why":text}))},
        "agent-run": {"syntax":"fence","description":"finish cannot precede start when both are given",
            "schema":object(&["agent","result"],
                &json!({"title":text,"agent":text,"start":time,"finish":time,"result":text,
                    "summary":text,"steps":texts(64),"changes":array(&link,1,64)}))}
    })
});

pub fn schema() -> Value {
    json!({"maxBytes":LIMIT,"fenceBody":"YAML mapping without aliases or tags","blocks":&*BLOCKS,
        "aliases":"A fence named basa-<name> reads as the fence <name>"})
}

/// The block kind a fence language or callout kind names: the kind itself, or for a fence the same
/// name with a `basa-` prefix.
fn resolve(name: &str) -> Option<&'static str> {
    let blocks = BLOCKS.as_object()?;
    if let Some((kind, _)) = blocks.get_key_value(name) {
        return Some(kind);
    }
    let (kind, spec) = blocks.get_key_value(name.strip_prefix("basa-")?)?;
    (spec["syntax"] == "fence").then_some(kind.as_str())
}

fn day(s: &str) -> Option<i64> {
    let date = date_parts(s)?;
    let days = date.days();
    (date.year > 0 && Date::from_days(days) == date).then_some(days)
}

// Compare instants rather than local clock strings. Keep the original offset for display.
fn instant(s: &str) -> Option<(i64, u32)> {
    static ISO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^([0-9]{4}-[0-9]{2}-[0-9]{2})T([01][0-9]|2[0-3]):([0-5][0-9]):([0-5][0-9])",
            r"(?:\.([0-9]{1,9}))?(?:Z|([+-])([01][0-9]|2[0-3]):([0-5][0-9]))$"
        ))
        .unwrap()
    });
    let c = ISO.captures(s)?;
    let n = |i: usize| c[i].parse::<i64>().unwrap();
    let offset = match c.get(6).map(|m| m.as_str()) {
        None => 0,
        Some(sign) => (n(7) * 60 + n(8)) * if sign == "+" { 1 } else { -1 },
    };
    let nanos = c.get(5).map_or(0, |m| {
        m.as_str().parse::<u32>().unwrap() * 10_u32.pow(9 - m.len() as u32)
    });
    Some((
        day(&c[1])? * 86400 + (n(2) * 60 + n(3) - offset) * 60 + n(4),
        nanos,
    ))
}

fn http_url(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || s.chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !authority.ends_with(']') => {
            if port.parse::<u16>().is_err() || port.starts_with('+') {
                return false;
            }
            host
        }
        _ => authority,
    };
    if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return ip.parse::<std::net::Ipv6Addr>().is_ok();
    }
    host.trim_end_matches('.').split('.').all(|part| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part.chars().all(|c| c.is_alphanumeric() || c == '-')
    })
}

fn wiki_link(s: &str) -> bool {
    s.strip_prefix("[[")
        .and_then(|rest| rest.strip_suffix("]]"))
        .is_some_and(|inner| !inner.trim().is_empty() && !inner.contains(['[', ']', '\n', '\r']))
}

/// A day, a month (`YYYY-MM`) or a range of days `start..end` whose end is not before its start.
fn event_date(s: &str) -> bool {
    if let Some((start, end)) = s.split_once("..") {
        return matches!((day(start), day(end)), (Some(a), Some(b)) if a <= b);
    }
    if day(s).is_some() {
        return true;
    }
    s.split_once('-').is_some_and(|(year, month)| {
        year.len() == 4
            && year.bytes().all(|b| b.is_ascii_digit())
            && year != "0000"
            && matches!(
                month,
                "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12"
            )
    })
}

fn valid_string(s: &str, format: Option<&str>) -> bool {
    match format {
        Some("date") => day(s).is_some(),
        Some("date-time") => instant(s).is_some(),
        Some("http-url") => http_url(s),
        Some("wiki-link") => wiki_link(s),
        Some("event-date") => event_date(s),
        Some("block-id") => {
            (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }
        None => !s.trim().is_empty(),
        _ => false,
    }
}

fn validate(rule: &Value, v: &Value, path: &str) -> Result<(), String> {
    if let Some(options) = rule["enum"].as_array() {
        return options
            .contains(v)
            .then_some(())
            .ok_or_else(|| format!("{path}: expected {}", rule["enum"]));
    }
    if let Some(options) = rule["oneOf"].as_array() {
        return options
            .iter()
            .any(|r| validate(r, v, path).is_ok())
            .then_some(())
            .ok_or_else(|| {
                format!(
                    "{path}: {}",
                    rule["expected"]
                        .as_str()
                        .unwrap_or("expected a supported shape")
                )
            });
    }
    let valid = match rule["type"].as_str() {
        Some("object") if v.is_object() => {
            for key in rule["required"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
            {
                if v.get(key).is_none() {
                    return Err(format!("{path}: missing {key}"));
                }
            }
            if let Some(options) = rule["anyOf"].as_array()
                && !options
                    .iter()
                    .any(|r| v.get(r["required"][0].as_str().unwrap()).is_some())
            {
                return Err(format!("{path}: supply from or data"));
            }
            if let Some(keys) = rule["exactlyOne"].as_array() {
                let names: Vec<&str> = keys.iter().filter_map(Value::as_str).collect();
                if names.iter().filter(|key| v.get(**key).is_some()).count() != 1 {
                    return Err(format!("{path}: supply either {}", names.join(" or ")));
                }
            }
            for (key, value) in v.as_object().unwrap() {
                let Some(field) = rule["properties"].get(key) else {
                    return Err(format!("{path}: unsupported field {key}"));
                };
                validate(field, value, &format!("{path}.{key}"))?;
            }
            true
        }
        Some("array") if v.is_array() => {
            let list = v.as_array().unwrap();
            let min = rule["minItems"].as_u64().unwrap();
            let max = rule["maxItems"].as_u64().unwrap();
            if !(min..=max).contains(&(list.len() as u64)) {
                return Err(format!("{path}: expected {min} to {max} entries"));
            }
            for (i, item) in list.iter().enumerate() {
                validate(&rule["items"], item, &format!("{path}[{i}]"))?;
            }
            true
        }
        Some("boolean") => v.is_boolean(),
        Some("map") if v.is_object() => {
            let map = v.as_object().unwrap();
            let min = rule["minProperties"].as_u64().unwrap();
            let max = rule["maxProperties"].as_u64().unwrap();
            if !(min..=max).contains(&(map.len() as u64)) {
                return Err(format!("{path}: expected {min} to {max} entries"));
            }
            for (key, value) in map {
                if key.trim().is_empty() {
                    return Err(format!("{path}: expected nonempty names"));
                }
                validate(&rule["values"], value, &format!("{path}.{key}"))?;
            }
            true
        }
        Some("string") => v
            .as_str()
            .is_some_and(|s| valid_string(s, rule["format"].as_str())),
        Some("number") => v.as_f64().is_some_and(|n| {
            (rule["minimum"].as_f64().unwrap()..=rule["maximum"].as_f64().unwrap()).contains(&n)
        }),
        _ => false,
    };
    if !valid {
        let expected = rule["format"]
            .as_str()
            .unwrap_or_else(|| rule["type"].as_str().unwrap());
        return Err(format!("{path}: expected valid {expected}"));
    }
    Ok(())
}

/// The projection of a callout block. The status body is Markdown text: `Label: value` lines are fields,
/// `- [ ] task` lines are requests, and any other line is not part of the projection.
fn callout(kind: &str, body: &str, meta: &str, title: &str) -> Result<Value, String> {
    let mut map = Map::new();
    for field in meta.split('|') {
        let (key, value) = field.split_once(':').ok_or("expected key:value metadata")?;
        let key = match (kind, key.trim()) {
            ("status", key @ ("state" | "owner" | "due" | "updated")) => key,
            ("source", "url") => "url",
            ("source", "kind") => "sourceKind",
            ("source", key @ ("read" | "confidence")) => key,
            _ => return Err("unsupported metadata".into()),
        };
        if map.insert(key.into(), json!(value.trim())).is_some() {
            return Err(format!("duplicate {key}"));
        }
    }
    if !title.is_empty() {
        map.insert("title".into(), json!(title));
    }
    if kind == "status" {
        let (mut fields, mut needs) = (Vec::new(), Vec::new());
        for line in body.lines().map(str::trim).filter(|line| !line.is_empty()) {
            if let Some(task) = line.strip_prefix("- [ ]") {
                needs.push(json!(task.trim()));
            } else if !line.starts_with(['-', '*', '+']) && line.contains(':') {
                let (label, value) = line.split_once(':').unwrap();
                fields.push(json!({"label":label.trim(),"value":value.trim()}));
            }
        }
        map.insert("fields".into(), Value::Array(fields));
        if !needs.is_empty() {
            map.insert("needs".into(), Value::Array(needs));
        }
    } else if !body.trim().is_empty() {
        map.insert("quote".into(), json!(body));
    }
    Ok(Value::Object(map))
}

fn yaml(body: &str) -> Result<Value, String> {
    // Do not expand aliases: even a short document can describe an enormous tree.
    if body.contains(['*', '!']) {
        for event in Parser::new_from_str(body) {
            match event.map_err(|e| e.to_string())?.0 {
                Event::Alias(_)
                | Event::Scalar(_, _, _, Some(_))
                | Event::MappingStart(_, Some(_))
                | Event::SequenceStart(_, Some(_)) => {
                    return Err("YAML aliases and tags are not supported".into());
                }
                _ => {}
            }
        }
    }
    crate::frontmatter::read_block_mapping(body).map(Value::Object)
}

/// Rewrites timeline items written `- 2026-12-14: Text` as `{date, label}`.
fn expand_short_items(items: &mut [Value]) {
    for item in items {
        let Some(map) = item.as_object() else {
            continue;
        };
        if map.len() != 1 {
            continue;
        }
        let (date, label) = map.iter().next().unwrap();
        if event_date(date) && label.is_string() {
            *item = json!({"date":date,"label":label});
        }
    }
}

fn numbers(row: &Value) -> impl Iterator<Item = f64> + '_ {
    let values = row["values"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    values
        .iter()
        .chain(row.get("value"))
        .filter_map(Value::as_f64)
}

/// The rules of a chart that depend on its type: the shape of the data rows, series and totals.
fn check_chart(spec: &Value, chart: &Value) -> Result<(), String> {
    let kind = chart["type"].as_str().unwrap();
    let has_series = chart.get("series").is_some();
    let groups: Vec<(&String, &Value)> = spec["dataItems"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, group)| group["types"].as_array().unwrap().iter().any(|t| t == kind))
        .collect();
    let (name, group) = *groups
        .iter()
        .find(|(name, _)| (name.as_str() == "series") == has_series)
        .unwrap_or(&groups[0]);
    if has_series && name != "series" {
        return Err(format!("chart: series does not apply to {kind}"));
    }
    let width = chart["series"].as_array().map(Vec::len);
    if let Some(rows) = chart["data"].as_array() {
        for (i, row) in rows.iter().enumerate() {
            let path = format!("chart.data[{i}]");
            validate(&group["item"], row, &path)?;
            if width.is_some_and(|w| row["values"].as_array().unwrap().len() != w) {
                return Err(format!("{path}: expected one value for each series name"));
            }
        }
        if matches!(kind, "pie" | "donut") {
            let values: Vec<f64> = rows.iter().flat_map(numbers).collect();
            if values.iter().any(|n| *n < 0.0) || !values.iter().any(|n| *n > 0.0) {
                return Err(format!(
                    "{kind} needs nonnegative values and a positive total"
                ));
            }
        }
    }
    if let (Some(width), Some(from)) = (width, chart.get("from")) {
        let sources = from["value"].as_array().map_or(1, Vec::len);
        if width != sources {
            return Err("chart: series needs one name for each value in from".into());
        }
    }
    Ok(())
}

fn check_compare(compare: &Value) -> Result<(), String> {
    let names: Vec<&str> = compare["options"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|option| option["name"].as_str())
        .collect();
    if names
        .iter()
        .enumerate()
        .any(|(i, name)| names[..i].contains(name))
    {
        return Err("compare: option names must be unique".into());
    }
    if !names.contains(&compare["pick"].as_str().unwrap()) {
        return Err("compare: pick must equal the name of an option".into());
    }
    Ok(())
}

pub fn parse(kind: &str, body: &str, meta: &str, title: &str) -> Result<Value, String> {
    let kind = resolve(kind).ok_or("unknown rich block")?;
    let spec = &BLOCKS[kind];
    if body.len() + meta.len() + title.len() > LIMIT {
        return Err(format!("{kind}: exceeds {LIMIT} bytes"));
    }
    let mut value = if spec["syntax"] == "callout" {
        callout(kind, body, meta, title)?
    } else {
        yaml(body)?
    };
    if kind == "timeline"
        && let Some(items) = value.get_mut("items").and_then(Value::as_array_mut)
    {
        expand_short_items(items);
    }
    validate(&spec["schema"], &value, kind)?;
    match kind {
        "agent-run" => {
            if let (Some(start), Some(finish)) = (value["start"].as_str(), value["finish"].as_str())
                && instant(finish) < instant(start)
            {
                return Err("finish precedes start".into());
            }
        }
        "chart" => check_chart(spec, &value)?,
        "compare" => check_compare(&value)?,
        _ => {}
    }
    value["kind"] = json!(kind);
    if spec["syntax"] == "callout" && title.is_empty() {
        value["title"] = json!("");
    }
    Ok(value)
}

fn plain(node: &DocNode, out: &mut String) -> Result<(), String> {
    for (i, child) in node.children().iter().enumerate() {
        match child.kind.as_str() {
            "text" => {
                let text = child.text.as_deref().unwrap_or_default();
                if out.len() + text.len() > LIMIT {
                    return Err(format!("exceeds {LIMIT} bytes"));
                }
                out.push_str(text);
            }
            "hardBreak" => out.push('\n'),
            "paragraph" => {
                if i > 0 {
                    out.push('\n');
                }
                plain(child, out)?;
            }
            _ => return Err("expected plain text".into()),
        }
        if out.len() > LIMIT {
            return Err(format!("exceeds {LIMIT} bytes"));
        }
    }
    Ok(())
}

/// The text of a status body for [`callout`]: paragraphs as lines and open or done tasks as
/// `- [ ] text` or `- [x] text`. Other blocks are not part of the projection.
fn status_text(node: &DocNode, out: &mut String) -> Result<(), String> {
    for child in node.children() {
        let before = out.len();
        let line = |out: &mut String, text: &str| {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(text);
        };
        match child.kind.as_str() {
            "text" | "hardBreak" => out.push_str(&crate::doc::inline_text(child)),
            "paragraph" => line(out, &crate::doc::inline_text(child)),
            "taskList" => {
                for item in child.children() {
                    let mark = if item.attr("checked") == Some(&json!(true)) {
                        "x"
                    } else {
                        " "
                    };
                    let text = item
                        .children()
                        .first()
                        .map(crate::doc::inline_text)
                        .unwrap_or_default();
                    line(out, &format!("- [{mark}] {}", text.replace('\n', " ")));
                }
            }
            _ => {}
        }
        if out.len() > LIMIT && out.len() > before {
            return Err(format!("exceeds {LIMIT} bytes"));
        }
    }
    Ok(())
}

/// The kind and the parsed projection of a node that is a display block: a callout or a fence of one of
/// the kinds above. `None` for every other node.
fn read(node: &DocNode) -> Option<(&'static str, Result<Value, String>)> {
    let attr = |key| node.attr(key).and_then(Value::as_str).unwrap_or_default();
    let (name, syntax) = match node.kind.as_str() {
        "callout" => (attr("kind"), "callout"),
        "codeBlock" => (attr("language"), "fence"),
        _ => return None,
    };
    let kind = resolve(name).filter(|kind| BLOCKS[*kind]["syntax"] == syntax)?;
    let mut body = String::new();
    let read = if kind == "status" {
        status_text(node, &mut body)
    } else {
        plain(node, &mut body)
    };
    Some((
        kind,
        read.and_then(|()| parse(kind, &body, attr("meta"), attr("title"))),
    ))
}

fn visit(node: &DocNode, warnings: &mut Vec<String>) {
    if let Some((kind, Err(error))) = read(node) {
        if error.starts_with(kind) {
            warnings.push(error);
        } else {
            warnings.push(format!("{kind}: {error}"));
        }
    }
    for child in node.children() {
        visit(child, warnings);
    }
}

pub fn warnings(doc: &DocNode) -> Vec<String> {
    let mut result = Vec::new();
    visit(doc, &mut result);
    result
}

/// The longest summary, in characters.
const SUMMARY_LIMIT: usize = 120;

/// The text with its whitespace, line breaks included, collapsed to single spaces.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => one_line(text),
        Value::Number(number) => number.as_f64().map(number_text).unwrap_or_default(),
        _ => String::new(),
    }
}

fn stat_summary(item: &Value) -> String {
    let label = text_of(&item["label"]);
    let Some(from) = item.get("from") else {
        return [&item["value"], &item["unit"]]
            .into_iter()
            .map(text_of)
            .filter(|part| !part.is_empty())
            .fold(label, |line, part| format!("{line} {part}"));
    };
    // A bound item is named by its calculation and property: the core has no index to compute it.
    match from["property"].as_str() {
        Some(property) => format!(
            "{label}: {} of {}",
            text_of(&from["calc"]),
            one_line(property)
        ),
        None => format!("{label}: {}", text_of(&from["calc"])),
    }
}

fn chart_summary(chart: &Value) -> String {
    let kind = chart["type"].as_str().unwrap_or_default();
    let mut name = kind.to_owned();
    name[..1].make_ascii_uppercase();
    let title = chart.get("title").map(text_of);
    if let Some(from) = chart.get("from") {
        let source = if from.get("table").is_some() {
            "a table"
        } else {
            "a database view"
        };
        let line = format!("{name} chart of {source}");
        return match title {
            Some(title) => format!("{line}: {title}"),
            None => line,
        };
    }
    let rows = chart["data"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut parts: Vec<String> = title.into_iter().collect();
    parts.push(match rows.len() {
        1 => "1 point".to_owned(),
        count => format!("{count} points"),
    });
    let highest = rows
        .iter()
        .filter_map(|row| {
            Some((
                row["value"].as_f64()?,
                row.get("label").or(row.get("date"))?,
            ))
        })
        .fold(None, |best: Option<(f64, &Value)>, row| {
            best.filter(|best| best.0 >= row.0).or(Some(row))
        });
    if let Some((value, label)) = highest {
        parts.push(format!(
            "highest {} ({})",
            text_of(label),
            number_text(value)
        ));
    }
    format!("{name} chart: {}", parts.join(", "))
}

fn timeline_summary(timeline: &Value) -> String {
    let Some(items) = timeline["items"].as_array() else {
        return "Timeline of a database view".into();
    };
    // An event date is YYYY-MM-DD, YYYY-MM or start..end, and the three order as text.
    let dates = items.iter().filter_map(|item| item["date"].as_str());
    let first = dates
        .clone()
        .map(|date| date.split_once("..").map_or(date, |(start, _)| start))
        .min();
    let last = dates
        .map(|date| date.split_once("..").map_or(date, |(_, end)| end))
        .max();
    let count = match items.len() {
        1 => "1 item".to_owned(),
        count => format!("{count} items"),
    };
    match (first, last) {
        (Some(first), Some(last)) if first != last => {
            format!("Timeline: {count}, {first} to {last}")
        }
        (Some(day), _) => format!("Timeline: {count}, {day}"),
        _ => format!("Timeline: {count}"),
    }
}

fn compare_summary(compare: &Value) -> String {
    let pick = compare["pick"].as_str().unwrap_or_default();
    let mut names = vec![format!("{} (picked)", one_line(pick))];
    names.extend(
        compare["options"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter(|option| option["name"] != compare["pick"])
            .map(|option| text_of(&option["name"])),
    );
    format!("Compare: {}", names.join(", "))
}

fn status_summary(status: &Value) -> String {
    let mut line = format!("Status {}", text_of(&status["state"]));
    let title = text_of(&status["title"]);
    if !title.is_empty() {
        line = format!("{line}: {title}");
    }
    match status["needs"].as_array().map(Vec::len) {
        Some(needs) if needs > 0 => format!("{line} · Needs you: {needs}"),
        _ => line,
    }
}

fn source_summary(source: &Value) -> String {
    let line = format!("Source ({})", text_of(&source["sourceKind"]));
    match text_of(&source["title"]) {
        title if title.is_empty() => format!("{line}: {}", text_of(&source["url"])),
        title => format!("{line}: {title}"),
    }
}

fn run_summary(run: &Value) -> String {
    let line = format!("{}: {}", text_of(&run["agent"]), text_of(&run["result"]));
    match text_of(&run["summary"]) {
        summary if summary.is_empty() => line,
        summary => format!("{line} · {summary}"),
    }
}

/// One line, at most 120 characters, that says what a display block holds: the projection that [`parse`]
/// returned. A value that a bound block takes from the database is named, not computed.
pub fn summary(value: &Value) -> String {
    let line = match value["kind"].as_str() {
        Some("stats") => value["items"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(stat_summary)
            .collect::<Vec<_>>()
            .join(" · "),
        Some("chart") => chart_summary(value),
        Some("timeline") => timeline_summary(value),
        Some("compare") => compare_summary(value),
        Some("status") => status_summary(value),
        Some("source") => source_summary(value),
        Some("agent-run") => run_summary(value),
        _ => String::new(),
    };
    // Keep one character fewer than the limit, for the ellipsis, when the line is longer.
    let mut starts = line.char_indices().map(|(at, _)| at);
    match starts.nth(SUMMARY_LIMIT - 1) {
        Some(cut) if starts.next().is_some() => format!("{}…", &line[..cut]),
        _ => line,
    }
}

/// The summary of a node that is a valid display block. `None` for every other node, and for a display
/// block that does not parse.
pub fn node_summary(node: &DocNode) -> Option<String> {
    match read(node)? {
        (_, Ok(value)) => Some(summary(&value)),
        _ => None,
    }
}

/// Where a flow collection stops fitting on a line and the writer breaks it into a block.
const WIDTH: usize = 78;

fn scalar_text(value: &Value, flow: bool) -> String {
    match value {
        Value::String(text) if text.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) => {
            let quoted = Value::String(text.clone()).to_string();
            quoted
                .replace('\u{85}', "\\u0085")
                .replace('\u{2028}', "\\u2028")
                .replace('\u{2029}', "\\u2029")
        }
        Value::String(text) if flow && text.contains([',', '[', ']', '{', '}']) => {
            string_text(text, Quote::Single, "", false)
        }
        Value::String(text) => string_text(text, Quote::Auto, "", false),
        Value::Number(n) => number_text(n.as_f64().unwrap_or_default()),
        other => other.to_string(),
    }
}

fn key_text(key: &str) -> String {
    string_text(key, Quote::Auto, "", true)
}

/// The rule that orders and describes the keys of `value`: the rule itself, or the first alternative of a
/// `oneOf` that names every key.
fn rule_for<'a>(rule: &'a Value, value: &Value) -> &'a Value {
    if let (Some(options), Some(map)) = (rule["oneOf"].as_array(), value.as_object()) {
        for option in options {
            let option = rule_for(option, value);
            if let Some(properties) = option["properties"].as_object()
                && map.keys().all(|key| properties.contains_key(key))
            {
                return option;
            }
        }
    }
    rule
}

/// The keys of a mapping in the order of its rule (the author's order for a mapping without one).
fn entries<'a>(rule: &Value, map: &'a Map<String, Value>) -> Vec<(&'a String, &'a Value)> {
    let mut list: Vec<_> = map.iter().collect();
    if let Some(properties) = rule["properties"].as_object() {
        let rank = |key: &String| properties.keys().position(|name| name == key);
        list.sort_by_key(|(key, _)| rank(key));
    }
    list
}

/// A value in flow style (`[a, b]`, `{k: v}`), when it is made of scalars.
fn flow(value: &Value, rule: &Value) -> String {
    match value {
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|item| flow(item, &rule["items"]))
                .collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => {
            let rule = rule_for(rule, value);
            let parts: Vec<String> = entries(rule, map)
                .into_iter()
                .map(|(key, item)| {
                    let child = if rule["type"] == "map" {
                        &rule["values"]
                    } else {
                        &rule["properties"][key]
                    };
                    format!("{}: {}", key_text(key), flow(item, child))
                })
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        scalar => scalar_text(scalar, true),
    }
}

fn is_flat(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().all(is_flat),
        Value::Object(map) => map.values().all(is_flat),
        scalar => !scalar
            .as_str()
            .is_some_and(|text| text.contains(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'])),
    }
}

/// Block lines for a mapping or a sequence at `indent` spaces.
fn block(value: &Value, rule: &Value, indent: usize, lines: &mut Vec<String>) {
    let pad = " ".repeat(indent);
    let fits = |value: &Value, rule: &Value, used: usize| {
        is_flat(value)
            .then(|| flow(value, rule))
            .filter(|text| used + text.chars().count() <= WIDTH)
    };
    match value {
        Value::Object(map) => {
            let rule = rule_for(rule, value);
            for (key, item) in entries(rule, map) {
                let child = if rule["type"] == "map" {
                    &rule["values"]
                } else {
                    &rule["properties"][key]
                };
                let name = key_text(key);
                let collection = matches!(item, Value::Array(_) | Value::Object(_));
                let inline = if collection {
                    fits(item, child, indent + name.chars().count() + 2)
                } else {
                    Some(scalar_text(item, false))
                };
                if let Some(text) = inline {
                    lines.push(format!("{pad}{name}: {text}"));
                } else {
                    lines.push(format!("{pad}{name}:"));
                    block(item, child, indent + 2, lines);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if !matches!(item, Value::Array(_) | Value::Object(_)) {
                    lines.push(format!("{pad}- {}", scalar_text(item, false)));
                    continue;
                }
                if let Some(text) = fits(item, &rule["items"], indent + 2) {
                    lines.push(format!("{pad}- {text}"));
                } else {
                    let start = lines.len();
                    block(item, &rule["items"], indent + 2, lines);
                    lines[start].replace_range(indent..=indent, "-");
                }
            }
        }
        _ => {}
    }
}

/// The normal YAML text of a fence block's projection (as [`parse`] returns it): keys in the order of the
/// schema, short lists and mappings in flow style, one two-space indent. `parse(kind, canonical(v), "", "")`
/// is `v` again. A callout block has no YAML body, so it gives `None`.
pub fn canonical(value: &Value) -> Option<String> {
    let spec = BLOCKS.get(value["kind"].as_str()?)?;
    if spec["syntax"] != "fence" {
        return None;
    }
    let mut lines = Vec::new();
    let mut body = value.as_object()?.clone();
    body.remove("kind");
    block(&Value::Object(body), &spec["schema"], 0, &mut lines);
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::{LIMITS, parse_page};
    use crate::markdown::{NoNamer, NoResolver, writeback::write_back};

    const RUN: &str = "agent: writer-1\nstart: 2026-04-01T09:00:00+09:00\nfinish: 2026-04-01T00:00:00.25Z\nresult: done\nsummary: Edited\nsteps: [Read, Write]";

    #[test]
    fn projections_preserve_display_text() {
        let status = parse(
            "status",
            "Owner: Kim\nNeeds you: At 12:30",
            "state:on track",
            "Plan",
        )
        .unwrap();
        assert_eq!(
            status["fields"][1],
            json!({"label":"Needs you","value":"At 12:30"})
        );
        let source = parse(
            "source",
            "하나\n둘",
            "url:https://example.org:8443/a|kind:article",
            "",
        )
        .unwrap();
        assert_eq!(source["sourceKind"], "article");
        assert_eq!(source["quote"], "하나\n둘");
        let stats = parse(
            "stats",
            "items: [{label: A, value: 0, delta: -0.5}, {label: B, value: 2}]",
            "",
            "",
        )
        .unwrap();
        assert_eq!(stats["items"][0]["delta"], -0.5);
        let timeline = parse(
            "timeline",
            "items: [{date: 2024-02-29, label: Leap}]",
            "",
            "",
        )
        .unwrap();
        assert_eq!(timeline["items"][0]["date"], "2024-02-29");
        for from in ["table: t-1", "database: db, view: view1"] {
            let body = format!(
                "type: bar\nfrom: {{{from}, label: A, value: B}}\ndata: [{{label: local, value: 1}}]"
            );
            let chart = parse("chart", &body, "", "").unwrap();
            assert_eq!(chart["from"]["label"], "A");
            assert_eq!(chart["data"][0]["value"], 1);
        }
        assert_eq!(
            parse("agent-run", RUN, "", "").unwrap()["steps"][1],
            "Write"
        );
    }

    #[test]
    fn reject_unsupported_data() {
        for url in [
            "javascript:alert(1)",
            "file:///x",
            "https:///path",
            "https://a@b",
            "https://a\\b",
            "http://a:99999",
        ] {
            assert!(parse("source", "text", &format!("url:{url}|kind:article"), "").is_err());
        }
        assert!(parse("status", "A: B", "state:pending", "").is_err());
        assert!(parse("status", "A:", "state:done", "").is_err());
        assert!(
            parse(
                "source",
                &"x".repeat(LIMIT),
                "url:https://example.org|kind:book",
                ""
            )
            .is_err()
        );
        for (kind, body) in [
            ("stats", "items: []"),
            (
                "stats",
                "items: [{label: a, value: .nan}, {label: b, value: 2}]",
            ),
            ("stats", "items: [&item {label: a, value: 1}, *item]"),
            ("timeline", "items: [{date: 2025-02-29, label: Invalid}]"),
            ("chart", "type: radial\ndata: [{label: a, value: 1}]"),
            ("chart", "type: donut\ndata: [{label: a, value: -1}]"),
            (
                "chart",
                "type: bar\nfrom: {database: db, label: a, value: b}",
            ),
            (
                "chart",
                "type: area\ndata: [{label: a, value: 1}]\nactions: []",
            ),
            ("chart", "type: line"),
            ("unknown", "title: ignored"),
        ] {
            assert!(parse(kind, body, "", "").is_err(), "{kind}: {body}");
        }
        for invalid in [
            RUN.replace("09:00:00", "09:00:01"),
            RUN.replace("+09:00", ""),
            RUN.replace("09:00:00", "24:00:00"),
            RUN.replace("[Read, Write]", "[]"),
            RUN.replace("Read", "false"),
            RUN.replace("Read", "'  '"),
        ] {
            assert!(parse("agent-run", &invalid, "", "").is_err());
        }
    }

    fn ok(kind: &str, body: &str) -> Value {
        parse(kind, body, "", "").unwrap_or_else(|error| panic!("{kind}: {error}\n{body}"))
    }

    fn bad(kind: &str, body: &str) -> String {
        parse(kind, body, "", "").expect_err(&format!("{kind} should fail:\n{body}"))
    }

    // Every shape the format documented before display blocks widened.
    #[test]
    fn earlier_documented_shapes_still_parse() {
        let status = parse(
            "status",
            "Owner: Kim\nNeeds you: At 12:30",
            "state:on track",
            "Title",
        )
        .unwrap();
        assert_eq!(status["fields"].as_array().unwrap().len(), 2);
        assert!(status.get("needs").is_none());
        for state in ["on track", "at risk", "blocked", "done"] {
            parse("status", "A: B", &format!("state:{state}"), "").unwrap();
        }
        let source = parse(
            "source",
            "A quote",
            "url:https://example.org/report|kind:article",
            "Title",
        )
        .unwrap();
        assert_eq!(source["quote"], "A quote");
        ok(
            "stats",
            "items: [{label: A, value: 1, unit: ms, delta: -2.5}, {label: B, value: 2}]",
        );
        ok(
            "timeline",
            "items: [{date: 2026-12-01, label: Start, detail: Kick-off}]",
        );
        for kind in ["bar", "line", "area", "donut"] {
            ok(
                "chart",
                &format!("type: {kind}\ndata: [{{label: a, value: 1}}, {{label: b, value: 2}}]"),
            );
        }
        ok(
            "chart",
            "type: bar\nfrom: {table: ports23, label: Place, value: Count}",
        );
        ok(
            "chart",
            "type: bar\nfrom: {database: dbId, view: viewId, label: propId, value: numberPropId}",
        );
        ok("agent-run", RUN);
    }

    #[test]
    fn stats_take_text_values_and_database_sources() {
        let stats = ok(
            "stats",
            "items:\n  - {label: Size, value: 33.7 MiB, good: down, delta: -1.5, note: Since May}\n  - {label: Open, from: {database: db, view: v, calc: countAll}}\n  - {label: Done, from: {database: db, view: v, calc: percentChecked, property: p}}",
        );
        assert_eq!(stats["items"][0]["value"], "33.7 MiB");
        assert_eq!(stats["items"][1]["from"]["calc"], "countAll");
        let six = (0..6)
            .map(|i| format!("{{label: L{i}, value: {i}}}"))
            .collect::<Vec<_>>()
            .join(", ");
        ok("stats", &format!("items: [{six}]"));
        bad("stats", &format!("items: [{six}, {{label: L6, value: 6}}]"));
        bad(
            "stats",
            "items: [{label: A, value: 1, from: {database: d, view: v, calc: sum}}]",
        );
        bad("stats", "items: [{label: A}]");
        bad(
            "stats",
            "items: [{label: A, from: {database: d, view: v, calc: count}}]",
        );
        bad("stats", "items: [{label: A, value: 1, good: sideways}]");
    }

    #[test]
    fn chart_kinds_take_their_own_rows() {
        let column = ok(
            "chart",
            "type: column\nseries: ['2025', '2026']\nstacked: true\nunit: h\nscheme: purple\nanimate: {duration: 0, play: true}\ndata:\n  - {label: A, values: [1, 2], link: '[[Page A]]'}\n  - {label: B, values: [3, 4]}",
        );
        assert_eq!(column["series"][1], "2026");
        assert_eq!(column["animate"]["play"], true);
        for kind in ["pie", "radar", "polar", "cloud"] {
            ok(
                "chart",
                &format!("type: {kind}\ndata: [{{label: a, value: 1, link: '[[A|alias]]'}}]"),
            );
        }
        ok(
            "chart",
            "type: scatter\ndata: [{x: 1, y: -2.5, label: p, link: '[[P]]'}, {x: 3, y: 4}]",
        );
        ok("chart", "type: bubble\ndata: [{x: 1, y: 2, size: 5}]");
        ok("chart", "type: heatmap\ndata: [{x: Mon, y: '9', value: 3}]");
        ok(
            "chart",
            "type: calendar\nscheme: green\ndata: [{date: 2026-12-14, value: 3}, {date: 2024-02-29, value: 1}]",
        );
        ok(
            "chart",
            "type: bar\nseries: [a, b]\nfrom: {table: t1, label: Name, value: [A, B]}",
        );
        ok(
            "chart",
            "type: calendar\nfrom: {database: d, view: v, label: created, value: count}",
        );
        for (body, needle) in [
            ("type: bubble\ndata: [{x: 1, y: 2}]", "size"),
            (
                "type: calendar\ndata: [{date: 2026-02-30, value: 1}]",
                "data[0]",
            ),
            (
                "type: calendar\ndata: [{date: 2026-12-14, value: 1, link: '[[A]]'}]",
                "data[0]",
            ),
            ("type: scatter\ndata: [{label: a, value: 1}]", "data[0]"),
            ("type: heatmap\ndata: [{x: 1, y: 2, value: 3}]", "data[0]"),
            (
                "type: bar\ndata: [{label: a, value: 1, link: 'Page A'}]",
                "data[0]",
            ),
            (
                "type: bar\nseries: [a, b]\ndata: [{label: A, values: [1]}]",
                "one value for each series",
            ),
            (
                "type: bar\nseries: [a]\ndata: [{label: A, value: 1}]",
                "data[0]",
            ),
            (
                "type: scatter\nseries: [a]\ndata: [{x: 1, y: 2}]",
                "series does not apply",
            ),
            (
                "type: bar\nseries: [a, b, c, d, e]\ndata: [{label: A, values: [1]}]",
                "series",
            ),
            (
                "type: bar\nseries: [a, b]\nfrom: {table: t1, label: Name, value: A}",
                "one name for each value",
            ),
            (
                "type: bar\nfrom: {table: t1, label: Name, value: [A, B, C, D, E]}",
                "from",
            ),
            (
                "type: bar\nscheme: pink\ndata: [{label: a, value: 1}]",
                "scheme",
            ),
            (
                "type: bar\nanimate: {duration: 6000}\ndata: [{label: a, value: 1}]",
                "duration",
            ),
            (
                "type: pie\ndata: [{label: a, value: -1}, {label: b, value: 3}]",
                "nonnegative",
            ),
            ("type: pie\ndata: [{label: a, value: 0}]", "positive total"),
        ] {
            let error = bad("chart", body);
            assert!(error.contains(needle), "{body}: {error}");
        }
    }

    #[test]
    fn timeline_takes_short_items_ranges_and_sources() {
        let timeline = ok(
            "timeline",
            "items:\n  - 2026-12-14: Ship it\n  - {date: 2026-12, label: Month, state: at risk, link: '[[Plan]]'}\n  - {date: 2026-12-01..2026-12-14, label: Sprint, state: done}\n  - {date: 2026-12-20..2026-12-20, label: One day}",
        );
        assert_eq!(
            timeline["items"][0],
            json!({"date":"2026-12-14","label":"Ship it"})
        );
        assert_eq!(timeline["items"][1]["state"], "at risk");
        ok(
            "timeline",
            "from: {database: d, view: v, date: due, label: Name}",
        );
        bad(
            "timeline",
            "items: [{date: 2026-12-14..2026-12-01, label: Backwards}]",
        );
        bad("timeline", "items: [{date: 2026-13, label: Month}]");
        bad("timeline", "items: [{date: 2026-12-1, label: Day}]");
        bad(
            "timeline",
            "items: [{date: 2026-12-14, label: A, state: late}]",
        );
        bad(
            "timeline",
            "items: [{date: 2026-12-14, label: A, link: Plan}]",
        );
        bad("timeline", "items: [{2026-02-30: Invalid}]");
        bad("timeline", "items: [{2026-12-14: 5}]");
        bad(
            "timeline",
            "items: [{2026-12-14: A}]\nfrom: {database: d, view: v, date: due, label: Name}",
        );
        bad("timeline", "from: {database: d, view: v, date: due}");
        bad("timeline", "title: Empty");
    }

    #[test]
    fn compare_needs_a_pick_among_its_options() {
        let compare = ok(
            "compare",
            "title: Library\npick: ECharts\nwhy: Covers every kind\noptions:\n  - name: ECharts\n    summary: SVG output\n    pros: [Complete]\n    facts: {Licence: Apache-2.0, Size: 12}\n  - name: Hand-drawn\n    cons: [Every kind by hand, Slow]",
        );
        assert_eq!(compare["options"][0]["facts"]["Size"], 12);
        for (body, needle) in [
            ("pick: C\noptions: [{name: A}, {name: B}]", "pick"),
            ("pick: A\noptions: [{name: A}, {name: A}]", "unique"),
            ("pick: A\noptions: [{name: A}]", "2 to 4"),
            (
                "pick: A\noptions: [{name: A}, {name: B}, {name: C}, {name: D}, {name: E}]",
                "2 to 4",
            ),
            ("options: [{name: A}, {name: B}]", "missing pick"),
            (
                "pick: A\noptions: [{name: A, score: 5}, {name: B}]",
                "unsupported field score",
            ),
            (
                "pick: A\noptions: [{name: A, facts: {}}, {name: B}]",
                "entries",
            ),
        ] {
            let error = bad("compare", body);
            assert!(error.contains(needle), "{body}: {error}");
        }
    }

    #[test]
    fn status_takes_header_keys_tasks_and_other_markdown() {
        let status = parse(
            "status",
            "Owner: Kim\n- [ ] Approve budget\n- [x] Draft\n- Owner: ignored\nA sentence without a colon\n- [ ] Book room",
            "state:paused|owner:Kim|due:2026-12-24|updated:2026-12-17",
            "Plan",
        )
        .unwrap();
        assert_eq!(status["state"], "paused");
        assert_eq!(status["due"], "2026-12-24");
        assert_eq!(status["fields"], json!([{"label":"Owner","value":"Kim"}]));
        assert_eq!(status["needs"], json!(["Approve budget", "Book room"]));
        assert_eq!(
            parse("status", "", "state:done", "").unwrap()["fields"],
            json!([])
        );
        for meta in [
            "state:done|due:2026-02-30",
            "state:done|updated:soon",
            "state:done|owner:Kim|owner:Lee",
            "state:done|priority:high",
        ] {
            assert!(parse("status", "A: B", meta, "").is_err(), "{meta}");
        }
    }

    #[test]
    fn status_tasks_come_from_the_document() {
        let bytes = b"> [!status|state:at risk] Launch\n> Owner: Kim\n>\n> - [ ] Approve [[Budget]]\n> - [x] Draft\n>\n> ## Notes\n> Free text.\n";
        let page = parse_page(bytes, &NoResolver, LIMITS);
        let doc = page.doc.unwrap();
        assert!(warnings(&doc).is_empty(), "{:?}", warnings(&doc));
        let mut text = String::new();
        status_text(&doc.children()[0], &mut text).unwrap();
        assert!(text.contains("- [ ] Approve"), "{text}");
        assert!(text.contains("- [x] Draft"), "{text}");
    }

    #[test]
    fn source_header_keys_and_optional_quote() {
        let source = parse(
            "source",
            "",
            "url:https://example.org|kind:book|read:2026-12-17|confidence:high",
            "",
        )
        .unwrap();
        assert_eq!(source["confidence"], "high");
        assert!(source.get("quote").is_none());
        for meta in [
            "url:https://example.org|kind:book|confidence:certain",
            "url:https://example.org|kind:book|read:yesterday",
            "url:https://example.org|kind:book|read:2026-12-17|read:2026-12-18",
        ] {
            assert!(parse("source", "text", meta, "").is_err(), "{meta}");
        }
    }

    #[test]
    fn agent_run_needs_only_agent_and_result() {
        let run = ok(
            "agent-run",
            "agent: writer\nresult: done\nchanges: ['[[A]]', '[[B|b]]']",
        );
        assert_eq!(run["changes"][1], "[[B|b]]");
        ok(
            "agent-run",
            "agent: writer\nresult: done\nstart: 2026-04-01T09:00:00Z",
        );
        ok(
            "agent-run",
            "agent: writer\nresult: done\nstart: 2026-04-01T09:00:00Z\nfinish: 2026-04-01T09:00:00Z",
        );
        bad("agent-run", "agent: writer");
        bad("agent-run", "agent: writer\nresult: done\nchanges: [A]");
        bad(
            "agent-run",
            "agent: writer\nresult: done\nstart: 2026-04-01T09:00:01Z\nfinish: 2026-04-01T09:00:00Z",
        );
    }

    #[test]
    fn basa_names_read_as_the_same_kinds() {
        for (alias, kind, body) in [
            ("basa-stats", "stats", "items: [{label: A, value: 1}]"),
            (
                "basa-chart",
                "chart",
                "type: bar\ndata: [{label: a, value: 1}]",
            ),
            (
                "basa-timeline",
                "timeline",
                "items: [{date: 2026-12-14, label: A}]",
            ),
            (
                "basa-compare",
                "compare",
                "pick: A\noptions: [{name: A}, {name: B}]",
            ),
            ("basa-agent-run", "agent-run", "agent: w\nresult: r"),
        ] {
            assert_eq!(ok(alias, body)["kind"], kind);
            assert_eq!(ok(alias, body)["kind"], ok(kind, body)["kind"]);
        }
        for name in ["basa-status", "basa-source", "basa-basa-chart", "basa-"] {
            assert!(parse(name, "A: B", "state:done", "").is_err(), "{name}");
        }
        let bytes = b"```basa-stats\nitems: []\n```\n\n> [!basa-status|state:done]\n> A: B\n";
        let page = parse_page(bytes, &NoResolver, LIMITS);
        let errors = warnings(page.doc.as_ref().unwrap());
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].starts_with("stats.items:"));
    }

    fn round(kind: &str, body: &str) -> String {
        let value = ok(kind, body);
        let text = canonical(&value).unwrap();
        assert_eq!(ok(kind, &text), value, "canonical text:\n{text}");
        assert_eq!(
            canonical(&ok(kind, &text)).unwrap(),
            text,
            "canonical is stable"
        );
        text
    }

    #[test]
    fn canonical_text_reads_back_as_the_same_block() {
        let stats = round(
            "stats",
            "items:\n  - label: Size\n    value: 33.7 MiB\n    note: Since May\n  - {delta: -0.5, value: 1.00, label: 'A, B'}\n  - {value: '12', label: Quoted}\n  - label: Open\n    from: {view: v, database: db, calc: countAll}\ntitle: Numbers",
        );
        assert_eq!(
            stats,
            "title: Numbers\nitems:\n  - {label: Size, value: 33.7 MiB, note: Since May}\n  - {label: 'A, B', value: 1, delta: -0.5}\n  - {label: Quoted, value: \"12\"}\n  - {label: Open, from: {database: db, view: v, calc: countAll}}"
        );
        round(
            "chart",
            "data:\n  - {values: [1, 2.5], label: 'true'}\n  - {label: 'a: b', values: [3, 4], link: '[[A]]'}\nseries: [One, '2026']\nanimate: {play: true, duration: 300}\nunit: 'h'\nstacked: true\nscheme: blue\ntype: column\ntitle: 한국어 제목",
        );
        round(
            "chart",
            "type: scatter\ndata: [{y: 2, x: 1, label: p}, {x: 1e3, y: -4}]",
        );
        round(
            "chart",
            "type: bubble\ndata: [{x: 1, y: 2, size: 5, link: '[[P]]'}]",
        );
        round("chart", "type: heatmap\ndata: [{x: Mon, y: '9', value: 3}]");
        round(
            "chart",
            "type: calendar\ndata: [{date: 2026-12-14, value: 3}]",
        );
        round(
            "chart",
            "type: bar\nseries: [A, B]\nfrom: {value: [A, B], label: Name, table: t1}",
        );
        round(
            "chart",
            "type: bar\nfrom: {database: dbId, view: viewId, label: propId, value: n}",
        );
        round(
            "timeline",
            "items:\n  - 2026-12-14: Ship it\n  - {label: Sprint, date: 2026-12-01..2026-12-14, state: at risk, detail: 'Line one\\nline two'}\n  - {date: 2026-12, label: '# not a comment', link: '[[Plan]]'}",
        );
        round(
            "timeline",
            "from: {label: Name, database: d, view: v, date: due}",
        );
        let compare = round(
            "compare",
            "options:\n  - {summary: Fast, name: A}\n  - name: B\n    cons: [Slow, 'Hard, to read']\n    facts: {Licence: MIT, 'Size: kb': 12, Free: 'yes'}\npick: A\nwhy: It is fast\ntitle: Pick",
        );
        assert!(
            compare
                .starts_with("title: Pick\noptions:\n  - {name: A, summary: Fast}\n  - name: B\n"),
            "{compare}"
        );
        assert!(compare.ends_with("pick: A\nwhy: It is fast"), "{compare}");
        round(
            "agent-run",
            "result: done\nagent: writer\nchanges: ['[[A]]']\nsteps: [Read, Write]\nsummary: 'A: b'\nstart: 2026-04-01T09:00:00+09:00\nfinish: 2026-04-01T00:00:00.25Z",
        );
        let long = (0..12)
            .map(|i| format!("Option number {i} is long"))
            .collect::<Vec<_>>();
        let body = format!(
            "pick: A\noptions:\n  - name: A\n    pros: [{}]\n  - name: B",
            long.join(", ")
        );
        assert!(round("compare", &body).contains("    pros:\n      - Option number 0 is long\n"));
    }

    #[test]
    fn canonical_only_describes_fence_blocks() {
        let status = parse("status", "A: B", "state:done", "").unwrap();
        assert_eq!(canonical(&status), None);
        assert_eq!(canonical(&json!({"title":"no kind"})), None);
    }

    #[test]
    fn the_display_blocks_fixture_has_no_warnings() {
        let bytes = include_bytes!("../../../spec/fixtures/vaults/display-blocks/input/Blocks.md");
        let page = parse_page(bytes, &NoResolver, LIMITS);
        assert!(warnings(page.doc.as_ref().unwrap()).is_empty());
    }

    #[test]
    fn nested_warnings_only_for_known_syntax() {
        let bytes = b"> ```stats\n> items: []\n> ```\n\n```status\nordinary\n```\n\n> [!status|state:done]\n> Owner:\n";
        let page = parse_page(bytes, &NoResolver, LIMITS);
        let errors = warnings(page.doc.as_ref().unwrap());
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].starts_with("stats.items:"));
        assert!(errors[1].starts_with("status.fields"), "{errors:?}");
    }

    #[test]
    fn writeback_keeps_rich_source_even_when_neighbour_changes() {
        for block in [
            "> [!status|state:at risk] Plan\n> Owner: Kim  \n> Needs you: Check",
            "> [!source|url:https://example.org|kind:article] Reading\n> A quote",
            "~~~~stats\n# Keep formatting\nitems:\n  - label: 'A'\n    value: 1.00\n  - {label: B, value: 2}\n~~~~",
            "```timeline\nitems: [{date: '2024-02-29', label: Leap}]\n```",
            "```chart\ntype: line\ndata: [{label: A, value: 2}]\n```",
            "```basa-compare\npick: A\noptions:\n  - name: A\n  - {name: B}\n```",
            "> [!status|state:paused|owner:Kim]\n> - [ ] Approve\n> - [x] Draft\n>\n> Other text",
            &format!("```agent-run\n{RUN}\n```"),
            "```stats\nitems: [] # invalid but preserved\n```",
        ] {
            let input = format!("{block}\n\nNeighbour\n").replace('\n', "\r\n");
            let bytes = input.as_bytes();
            let page = parse_page(bytes, &NoResolver, LIMITS);
            let mut doc = page.doc.clone().unwrap();
            assert_eq!(
                warnings(&doc).is_empty(),
                !block.contains("invalid"),
                "{block}"
            );
            let write =
                |doc: &DocNode| write_back(bytes, &page, doc, &NoNamer, &NoResolver).unwrap();
            assert_eq!(write(&doc), bytes);
            let last = doc.content.as_mut().unwrap().last_mut().unwrap();
            last.content.as_mut().unwrap()[0].text = Some("Changed".into());
            assert_eq!(
                write(&doc),
                input.replace("Neighbour", "Changed").as_bytes(),
                "{block}"
            );
        }
    }

    fn summary_of(kind: &str, body: &str, meta: &str, title: &str) -> String {
        summary(&parse(kind, body, meta, title).unwrap())
    }

    #[test]
    fn stats_summary_names_values_and_bound_items() {
        let body = "items:\n  - {label: Installed size, value: 33.7, unit: MiB}\n  - {label: Phase 1, value: 8/13}\n";
        assert_eq!(
            summary_of("stats", body, "", ""),
            "Installed size 33.7 MiB · Phase 1 8/13"
        );
        let body = "items:\n  - {label: Phase 1, from: {database: Tasks, view: All, calc: percentChecked, property: Done}}\n  - {label: Open, from: {database: Tasks, view: All, calc: countAll}}\n";
        assert_eq!(
            summary_of("stats", body, "", ""),
            "Phase 1: percentChecked of Done · Open: countAll"
        );
    }

    #[test]
    fn chart_summary_counts_points_and_names_the_highest() {
        let body = "type: bar\ntitle: Installed size\ndata: [{label: Linear, value: 66}, {label: Notion, value: 259.1}]";
        assert_eq!(
            summary_of("chart", body, "", ""),
            "Bar chart: Installed size, 2 points, highest Notion (259.1)"
        );
        let body = "type: calendar\ndata: [{date: 2026-12-01, value: 3}]";
        assert_eq!(
            summary_of("chart", body, "", ""),
            "Calendar chart: 1 point, highest 2026-12-01 (3)"
        );
        let body = "type: scatter\ndata: [{x: 1, y: 2}, {x: 2, y: 3}]";
        assert_eq!(summary_of("chart", body, "", ""), "Scatter chart: 2 points");
        let body = "type: line\nfrom: {database: db, view: v1, label: A, value: B}";
        assert_eq!(
            summary_of("chart", body, "", ""),
            "Line chart of a database view"
        );
        let body = "type: pie\ntitle: Share\nfrom: {table: t-1, label: A, value: B}";
        assert_eq!(
            summary_of("chart", body, "", ""),
            "Pie chart of a table: Share"
        );
    }

    #[test]
    fn timeline_summary_spans_the_first_and_last_dates() {
        let body = "items:\n  - 2026-12-20: Ship\n  - {date: 2026-12-01..2026-12-05, label: Build}\n  - {date: 2026-12, label: Plan}";
        assert_eq!(
            summary_of("timeline", body, "", ""),
            "Timeline: 3 items, 2026-12 to 2026-12-20"
        );
        assert_eq!(
            summary_of(
                "timeline",
                "items: [{date: 2026-12-14, label: One}]",
                "",
                ""
            ),
            "Timeline: 1 item, 2026-12-14"
        );
        let body = "from: {database: db, view: v1, date: Due, label: Name}";
        assert_eq!(
            summary_of("timeline", body, "", ""),
            "Timeline of a database view"
        );
    }

    #[test]
    fn compare_summary_puts_the_pick_first() {
        let body = "options: [{name: Swift on Mac}, {name: GPUI}, {name: Tauri}]\npick: GPUI";
        assert_eq!(
            summary_of("compare", body, "", ""),
            "Compare: GPUI (picked), Swift on Mac, Tauri"
        );
    }

    #[test]
    fn status_summary_counts_open_requests_only_when_there_are_some() {
        let meta = "state:at risk";
        assert_eq!(
            summary_of("status", "Owner: Kim\n- [ ] Approve", meta, "M5 hub sync"),
            "Status at risk: M5 hub sync · Needs you: 1"
        );
        assert_eq!(
            summary_of("status", "Owner: Kim", "state:done", "Launch"),
            "Status done: Launch"
        );
        assert_eq!(
            summary_of("status", "Owner: Kim", "state:paused", ""),
            "Status paused"
        );
    }

    #[test]
    fn source_summary_falls_back_to_the_address() {
        let meta = "url:https://example.org/a|kind:article";
        assert_eq!(
            summary_of("source", "", meta, "Retrieval beats long context"),
            "Source (article): Retrieval beats long context"
        );
        assert_eq!(
            summary_of("source", "", meta, ""),
            "Source (article): https://example.org/a"
        );
    }

    #[test]
    fn agent_run_summary_joins_result_and_summary() {
        assert_eq!(
            summary_of(
                "agent-run",
                "agent: omp\nresult: partial\nsummary: Finished W1 to W9",
                "",
                ""
            ),
            "omp: partial · Finished W1 to W9"
        );
        assert_eq!(
            summary_of("agent-run", "agent: omp\nresult: done", "", ""),
            "omp: done"
        );
    }

    #[test]
    fn a_long_summary_is_one_line_cut_at_120_characters() {
        let label = "가".repeat(30);
        let body = format!(
            "items: [{{label: {label}, value: \"a\\nb\"}}, {{label: {label}, value: 2}}, {{label: {label}, value: 3}}, {{label: {label}, value: 4}}]"
        );
        let line = summary_of("stats", &body, "", "");
        assert_eq!(line.chars().count(), 120);
        assert!(line.ends_with('…') && !line.contains('\n'), "{line}");
        assert!(line.starts_with(&format!("{label} a b · ")), "{line}");
        let exact = "x".repeat(120 - "Source (a): ".len());
        let source = summary_of("source", "", "url:https://example.org|kind:a", &exact);
        assert_eq!(source.chars().count(), 120);
        assert!(!source.ends_with('…'));
    }

    #[test]
    fn a_node_summary_exists_only_for_a_valid_display_block() {
        let bytes = b"Text.\n\n```chart\ntype: bar\ndata: [{label: A, value: 1}]\n```\n\n```chart\ntype: nope\n```\n\n```rust\nlet a = 1;\n```\n\n> [!status|state:done] Launch\n> Owner: Kim\n";
        let doc = parse_page(bytes, &NoResolver, LIMITS).doc.unwrap();
        let found: Vec<Option<String>> = doc.children().iter().map(node_summary).collect();
        assert_eq!(
            found,
            [
                None,
                Some("Bar chart: 1 point, highest A (1)".to_owned()),
                None,
                None,
                Some("Status done: Launch".to_owned()),
            ]
        );
    }
}
