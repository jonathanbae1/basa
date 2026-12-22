//! The `ui` fence: an interactive widget saved as a snapshot. The body is one JSON object with a flat
//! list of components, a data model they read by JSON Pointer, and actions from a closed set. Nothing in
//! it is code: the only computation is the arithmetic of [`call`], and an action runs when a person
//! presses its button.
use super::{BLOCKS, LIMIT, MAX_NUMBER, WIDTH, check_chart, validate};
use super::{one_line, text_of, valid_string};
use crate::frontmatter::emit::number_text;
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;

const CHART: &str = "chart";
/// How many components may be nested in each other, the root included.
const MAX_DEPTH: usize = 16;
pub(super) const MAX_DATA_DEPTH: usize = 8;
/// How much the components, and apart from them all the buttons, may take from the data: the bytes of
/// their texts and 16 for each value. A short path can name a large value many times.
const MAX_COPIED: usize = 128 * 1024;

const EXAMPLE: &str = r#"{"title": "Split the dinner bill",
 "summary": "Split the dinner bill: Each 52900 won · Total 184000 · Tip 15 · People 4",
 "catalog": "basa.basic@1",
 "components": [
  {"id": "root", "component": "Column", "children": ["total", "tip", "people", "each"]},
  {"id": "total", "component": "TextField", "label": "Total", "value": {"@path": "/total"}, "variant": "number"},
  {"id": "tip", "component": "Slider", "label": "Tip", "min": 0, "max": 30, "steps": 6, "value": {"@path": "/tip"}},
  {"id": "people", "component": "Slider", "label": "People", "min": 1, "max": 12, "value": {"@path": "/people"}},
  {"id": "each", "component": "Stat", "label": "Each", "value": {"@call": "round", "args": {"value": {"@call": "divide", "args": {"a": {"@call": "multiply", "args": {"values": [{"@path": "/total"}, {"@call": "add", "args": {"values": [1, {"@call": "divide", "args": {"a": {"@path": "/tip"}, "b": 100}}]}}]}}, "b": {"@path": "/people"}}}}}, "unit": "won"}],
 "data": {"total": 184000, "tip": 15, "people": 4}}"#;

/// Replaces every number in a rule by a number that may also come from the data.
fn bind_numbers(rule: &mut Value) {
    if rule.get("type").is_some_and(|kind| kind == "number") {
        *rule = json!({"dynamic":"number"});
        return;
    }
    match rule {
        Value::Object(rules) => rules.values_mut().for_each(bind_numbers),
        Value::Array(rules) => rules.iter_mut().for_each(bind_numbers),
        _ => {}
    }
}

/// Completes the component rules, which name only their own fields: adds the fields every component has,
/// and what a Chart component takes from the `chart` fence.
pub(super) fn complete(blocks: &mut Value) {
    let either = blocks[CHART]["schema"]["anyOf"].clone();
    let components = &mut blocks["ui"]["schema"]["properties"]["components"]["items"]["options"];
    if let Value::Object(components) = &mut *components {
        for (name, rule) in components {
            let mut required = json!(["id", "component"]);
            if let (Value::Array(all), Value::Array(own)) = (&mut required, &mut rule["required"]) {
                all.append(own);
            }
            let mut fields =
                json!({"id":{"type":"string","format":"component-id"},"component":{"enum":[name]}});
            if let (Value::Object(all), Value::Object(own)) =
                (&mut fields, rule["properties"].take())
            {
                all.extend(own);
            }
            fields["weight"] = json!({"type":"number","minimum":0,"maximum":100});
            *rule = json!({"type":"object","required":required,"additionalProperties":false,"properties":fields});
        }
    }
    let chart = &mut components["Chart"];
    bind_numbers(&mut chart["properties"]["data"]);
    chart["anyOf"] = either;
}

// Guidance for callers of `blocks --schema`, not part of page validation.
pub(super) fn describe(rule: &mut Value) {
    rule["description"] = json!(
        "An interactive widget. components is a flat list: one has the id root and each other one is named once by its parent. An input writes the data its value points at. summary is derived from the data, so leave it out. Images, URLs, HTML and scripts are not supported"
    );
    rule["inputs"] = json!({
            "TextField":"text, or with variant number a number or null",
            "CheckBox":"true or false",
            "ChoicePicker":"a list of option values, at most one unless variant is multipleSelection",
            "Slider":"a number or null; steps is the number of divisions, whole numbers when it is left out",
            "DateTimeInput":"YYYY-MM-DD with enableDate, HH:MM with enableTime, YYYY-MM-DDTHH:MM with both; empty text or null is empty"});
    rule["example"] = serde_json::from_str(EXAMPLE).expect("the example is JSON");
}

/// JSON in which a repeated key is an error: keeping one of two values would lose the other on a write.
struct Strict(Value);

struct StrictVisitor;

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor).map(Self)
    }
}

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_string<E: Error>(self, value: String) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(Strict(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(items.into())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut entries = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if entries.contains_key(&key) {
                return Err(A::Error::custom(format!("repeated key {key}")));
            }
            let Strict(value) = map.next_value()?;
            entries.insert(key, value);
        }
        Ok(entries.into())
    }
}

pub(super) fn read(body: &str) -> Result<Value, String> {
    serde_json::from_str::<Strict>(body)
        .map(|Strict(value)| value)
        .map_err(|error| format!("ui: not valid JSON: {error}"))
}

fn in_range(number: f64) -> bool {
    number.abs() <= MAX_NUMBER as f64
}

/// The shape of a value that may come from the data. Whether its path exists is checked by [`resolve`].
pub(super) fn check_dynamic(kind: &str, value: &Value, path: &str) -> Result<(), String> {
    if value.get("@path").is_some() {
        return validate(&BLOCKS["ui"]["path"], value, path);
    }
    if value.get("@call").is_some() && kind != "binding" {
        return validate(&BLOCKS["ui"]["functions"], value, path);
    }
    let valid = match value {
        Value::String(_) => matches!(kind, "text" | "display" | "value"),
        Value::Number(number) => {
            matches!(kind, "number" | "display" | "value") && number.as_f64().is_some_and(in_range)
        }
        Value::Bool(_) | Value::Null => kind == "value",
        Value::Array(items) => kind == "value" && items.iter().all(Value::is_string),
        Value::Object(_) => false,
    };
    valid.then_some(()).ok_or_else(|| {
        let expected = BLOCKS["ui"]["dynamic"][kind].as_str().unwrap_or(kind);
        format!("{path}: expected {expected}")
    })
}

pub(super) fn check_data(data: &Value, path: &str) -> Result<(), String> {
    fn visit(value: &Value, path: &str, depth: usize) -> Result<(), String> {
        if depth > MAX_DATA_DEPTH {
            return Err(format!("{path}: nested deeper than {MAX_DATA_DEPTH}"));
        }
        match value {
            Value::Number(number) if !number.as_f64().is_some_and(in_range) => {
                Err(format!("{path}: number out of range"))
            }
            Value::Array(items) => items
                .iter()
                .enumerate()
                .try_for_each(|(i, item)| visit(item, &format!("{path}[{i}]"), depth + 1)),
            Value::Object(map) => map.iter().try_for_each(|(key, item)| {
                if key.starts_with('@') {
                    return Err(format!("{path}: a name may not start with @ ({key})"));
                }
                visit(item, &format!("{path}.{key}"), depth + 1)
            }),
            _ => Ok(()),
        }
    }
    if !data.is_object() {
        return Err(format!("{path}: expected an object"));
    }
    visit(data, path, 0)
}

fn lookup<'a>(data: &'a Value, bound: &Value) -> Result<&'a Value, String> {
    let pointer = bound["@path"].as_str().unwrap_or_default();
    data.pointer(pointer)
        .ok_or_else(|| format!("data has no value at {pointer}"))
}

/// The number without the noise that binary fractions leave: `0.1 + 0.2` is `0.3`.
fn tidy(number: f64) -> f64 {
    // A whole number has no such noise, and may need all of its sixteen digits.
    if number.fract() == 0.0 {
        return number;
    }
    format!("{number:.14e}").parse().unwrap_or(number)
}

fn number_value(number: Option<f64>) -> Value {
    match number {
        Some(n) if n.fract() == 0.0 && in_range(n) => json!(n as i64),
        Some(n) if in_range(n) => json!(n),
        _ => Value::Null,
    }
}

/// The result of a call, or `None` when an operand is empty or the result is not a number in range.
fn call(value: &Value, data: &Value) -> Result<Option<f64>, String> {
    let args = &value["args"];
    let list = || -> Result<Option<Vec<f64>>, String> {
        let values = args["values"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        values.iter().map(|item| number(item, data)).collect()
    };
    let pair = |f: fn(f64, f64) -> f64| -> Result<Option<f64>, String> {
        let (a, b) = (number(&args["a"], data)?, number(&args["b"], data)?);
        Ok(a.zip(b).map(|(a, b)| f(a, b)))
    };
    let result = match value["@call"].as_str().unwrap_or_default() {
        "add" => list()?.map(|values| values.iter().sum()),
        "multiply" => list()?.map(|values| values.iter().product()),
        "min" => list()?.map(|values| values.into_iter().fold(f64::INFINITY, f64::min)),
        "max" => list()?.map(|values| values.into_iter().fold(f64::NEG_INFINITY, f64::max)),
        "subtract" => pair(|a, b| a - b)?,
        "divide" => pair(|a, b| a / b)?,
        "round" => {
            let scale = 10_f64.powi(args["digits"].as_i64().unwrap_or(0) as i32);
            number(&args["value"], data)?.map(|n| match n.fract() {
                0.0 => n,
                _ => tidy(n * scale).round() / scale,
            })
        }
        other => return Err(format!("unknown function {other}")),
    };
    Ok(result.filter(|n| in_range(*n)))
}

fn number(value: &Value, data: &Value) -> Result<Option<f64>, String> {
    if value.get("@call").is_some() {
        return call(value, data);
    }
    let found = if value.is_object() {
        lookup(data, value)?
    } else {
        value
    };
    match found {
        Value::Number(n) => Ok(n.as_f64()),
        Value::Bool(b) => Ok(Some(f64::from(u8::from(*b)))),
        Value::Null => Ok(None),
        _ => Err(format!("expected a number at {}", value["@path"])),
    }
}

/// What a dynamic value stands for with this data, without a copy of the data.
fn peek<'a>(kind: &str, value: &'a Value, data: &'a Value) -> Result<Cow<'a, Value>, String> {
    if value.get("@call").is_some() {
        let result = call(value, data)?.map(tidy);
        return Ok(Cow::Owned(number_value(result)));
    }
    if kind == "number" {
        return Ok(Cow::Owned(number_value(number(value, data)?)));
    }
    if !value.is_object() {
        return Ok(Cow::Borrowed(value));
    }
    let found = lookup(data, value)?;
    match found {
        Value::Object(_) => Err(format!("{} holds an object", value["@path"])),
        Value::Array(items) if !items.iter().all(Value::is_string) => {
            Err(format!("{} is not a list of texts", value["@path"]))
        }
        _ => Ok(Cow::Borrowed(found)),
    }
}

/// Takes the size of a value from what may still be copied.
fn charge(value: &Value, left: &mut usize) -> Result<(), String> {
    let size = 16 + value.as_str().map_or(0, str::len);
    *left = left
        .checked_sub(size)
        .ok_or_else(|| format!("takes more than {} KiB from the data", MAX_COPIED / 1024))?;
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    items.iter().try_for_each(|item| charge(item, left))
}

/// The literal that a dynamic value stands for with this data.
fn resolve(kind: &str, value: &Value, data: &Value, left: &mut usize) -> Result<Value, String> {
    let found = peek(kind, value, data)?;
    charge(&found, left)?;
    if matches!(kind, "text" | "display")
        && let Some(items) = found.as_array()
    {
        let texts: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
        return Ok(texts.join(", ").into());
    }
    Ok(found.into_owned())
}

fn is_clock(text: &str) -> bool {
    let two = |s: &str, below: u8| {
        s.len() == 2
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u8>().is_ok_and(|n| n < below)
    };
    text.split_once(':')
        .is_some_and(|(hour, minute)| two(hour, 24) && two(minute, 60))
}

/// Whether the text is what a date and time input with these parts writes.
fn is_moment(input: &Value, text: &str) -> bool {
    let day = |text: &str| valid_string(text, Some("date"));
    match (input["enableDate"] == true, input["enableTime"] == true) {
        (true, true) => text
            .split_once('T')
            .is_some_and(|(date, time)| day(date) && is_clock(time)),
        (true, false) => day(text),
        (false, _) => is_clock(text),
    }
}

/// The rules of a component that do not depend on the data and that its schema cannot say.
fn check_static(component: &Value) -> Result<(), String> {
    match component["component"].as_str().unwrap_or_default() {
        "Slider" => {
            let min = component["min"].as_f64().unwrap_or(0.0);
            if component["max"].as_f64().is_none_or(|max| max <= min) {
                return Err("max must be greater than min".into());
            }
        }
        "ChoicePicker" => {
            let options = component["options"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if options
                .iter()
                .enumerate()
                .any(|(i, option)| options[..i].iter().any(|o| o["value"] == option["value"]))
            {
                return Err("option values must be unique".into());
            }
        }
        "DateTimeInput" => {
            if component["enableDate"] != true && component["enableTime"] != true {
                return Err("set enableDate or enableTime to true".into());
            }
            let (min, max) = (component["min"].as_str(), component["max"].as_str());
            if [min, max]
                .iter()
                .flatten()
                .any(|text| !is_moment(component, text))
            {
                return Err("min and max need the format of the value".into());
            }
            if min.zip(max).is_some_and(|(min, max)| max < min) {
                return Err("max precedes min".into());
            }
        }
        "Button" => {
            let actions = component["actions"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if actions.len() > 1 && actions.iter().any(|action| action["do"] == "agent") {
                return Err("an agent action must be the only action".into());
            }
        }
        // A bound number stands as 1 while the parts the author wrote are checked.
        "Chart" => check_plot(&plot(component, |_| Ok(json!(1)))?)?,
        _ => {}
    }
    Ok(())
}

/// Whether the data an input points at is a value that the input can show and write.
fn check_input(component: &Value, value: &Value) -> Result<(), String> {
    let (valid, expected) = match component["component"].as_str().unwrap_or_default() {
        "TextField" if component["variant"] == "number" => (
            value.is_number() || value.is_null(),
            "a number or null in data",
        ),
        "TextField" => (value.is_string(), "text in data (\"\" when empty)"),
        "CheckBox" => (value.is_boolean(), "true or false in data"),
        "Slider" => (
            value.is_number() || value.is_null(),
            "a number or null in data",
        ),
        "ChoicePicker" => {
            let options = component["options"].as_array();
            let picked = value.as_array().map(Vec::as_slice);
            let most = if component["variant"] == "multipleSelection" {
                usize::MAX
            } else {
                1
            };
            let valid = picked.is_some_and(|picked| {
                picked.len() <= most
                    && picked.iter().enumerate().all(|(i, pick)| {
                        !picked[..i].contains(pick)
                            && options.is_some_and(|all| all.iter().any(|o| o["value"] == *pick))
                    })
            });
            (valid, "a list of option values in data")
        }
        "DateTimeInput" => (
            value.is_null()
                || value
                    .as_str()
                    .is_some_and(|text| text.is_empty() || is_moment(component, text)),
            "a date or time in data in the format of the input",
        ),
        _ => return Ok(()),
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "expected {expected} at {}",
            component["value"]["@path"]
        ))
    }
}

/// The fields of a `chart` block in a Chart component, with each bound number replaced by what `bind`
/// gives. A row in which one of them is empty is left out.
fn plot(
    component: &Value,
    bind: impl Fn(&Value) -> Result<Value, String>,
) -> Result<Value, String> {
    let mut chart = component.as_object().cloned().unwrap_or_default();
    for key in ["id", "component", "weight"] {
        chart.shift_remove(key);
    }
    if let Some(rows) = chart.get_mut("data").and_then(Value::as_array_mut) {
        let mut full = Vec::with_capacity(rows.len());
        for mut row in std::mem::take(rows) {
            let mut empty = false;
            for cell in row.as_object_mut().into_iter().flat_map(Map::values_mut) {
                let numbers = match cell {
                    Value::Array(numbers) => numbers.as_mut_slice(),
                    one => std::slice::from_mut(one),
                };
                for bound in numbers.iter_mut().filter(|cell| cell.is_object()) {
                    *bound = bind(bound)?;
                    empty |= bound.is_null();
                }
            }
            if !empty {
                full.push(row);
            }
        }
        *rows = full;
    }
    Ok(Value::Object(chart))
}

fn check_plot(chart: &Value) -> Result<(), String> {
    validate(&BLOCKS[CHART]["schema"], chart, CHART)
        .and_then(|()| check_chart(&BLOCKS[CHART], chart))
}

/// The numbers of a chart that come from the data.
fn plot_bindings(component: &Value) -> impl Iterator<Item = &Value> {
    let rows = component["data"].as_array().into_iter().flatten();
    rows.filter_map(Value::as_object)
        .flat_map(Map::values)
        .flat_map(|cell| match cell {
            Value::Array(numbers) => numbers.as_slice(),
            one => std::slice::from_ref(one),
        })
        .filter(|cell| cell.is_object())
}

/// Whether every component can show this data. What the buttons would do with it is not looked at: they
/// must not make a state invalid that a person can reach.
fn check_state(components: &[Value], data: &Value) -> Result<(), String> {
    let mut left = MAX_COPIED;
    for component in components {
        let named = |error: String| format!("ui: component {}: {error}", text_of(&component["id"]));
        let rule = component_rule(component);
        for (key, value) in component.as_object().into_iter().flatten() {
            if let Some(kind) = rule["properties"][key]["dynamic"].as_str() {
                let found = peek(kind, value, data).map_err(named)?;
                charge(&found, &mut left).map_err(named)?;
                if kind == "binding" {
                    check_input(component, &found).map_err(named)?;
                }
            }
        }
        if component["component"] == "Chart" {
            for bound in plot_bindings(component) {
                peek("number", bound, data).map_err(named)?;
            }
        }
    }
    Ok(())
}

/// The actions with literal values. A `setData` is written into `data`, so a later action sees it, and
/// the value it replaced goes to `undo`. The second part is the text length of what was written.
fn run(
    actions: &[Value],
    data: &mut Value,
    left: &mut usize,
    undo: &mut Vec<(String, Value)>,
) -> Result<(Vec<Value>, usize), String> {
    let mut ready = Vec::with_capacity(actions.len());
    let mut written = String::new();
    for action in actions {
        let mut action = action.clone();
        for key in ["values", "context"] {
            if let Some(values) = action.get_mut(key).and_then(Value::as_object_mut) {
                for value in values.values_mut() {
                    *value = resolve("value", value, data, left)?;
                }
            }
        }
        if let Some(markdown) = action.get_mut("markdown") {
            *markdown = match resolve("text", markdown, data, left)? {
                Value::Null => json!(""),
                Value::String(text) => text.into(),
                Value::Number(n) => number_text(n.as_f64().unwrap_or_default()).into(),
                other => other.to_string().into(),
            };
        }
        if action["do"] == "setData" {
            for (pointer, value) in action["values"].as_object().into_iter().flatten() {
                let target = data
                    .pointer_mut(pointer)
                    .ok_or_else(|| format!("data has no value at {pointer}"))?;
                if value.is_array() && pointer.matches('/').count() >= MAX_DATA_DEPTH {
                    return Err(format!("{pointer} is too deep for a list"));
                }
                spaced(value, &mut written);
                undo.push((pointer.clone(), std::mem::replace(target, value.clone())));
            }
        }
        ready.push(action);
    }
    Ok((ready, written.len()))
}

/// The value of every dynamic property of every component, by component id. A button that cannot run with
/// this data has `actions: null` and says why in `unavailable`. `data` is the same after as before.
fn resolve_all(widget: &Value, data: &mut Value) -> Result<Map<String, Value>, String> {
    let components = widget["components"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let (mut left, mut to_copy) = (MAX_COPIED, MAX_COPIED);
    // The most that the text of the widget can measure before a button writes anything.
    let most = if components.iter().any(|c| c["component"] == "Button") {
        let keys = data.as_object().map_or(0, Map::len);
        text(widget, "", data).len() + 6 * super::SUMMARY_LIMIT + 2 * keys + 1
    } else {
        0
    };
    let mut all = Map::new();
    for component in components {
        let rule = component_rule(component);
        let mut values = Map::new();
        for (key, value) in component.as_object().into_iter().flatten() {
            if let Some(kind) = rule["properties"][key]["dynamic"].as_str() {
                values.insert(key.clone(), resolve(kind, value, data, &mut left)?);
            }
        }
        match component["component"].as_str().unwrap_or_default() {
            "Button" => {
                let actions = component["actions"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let mut undo = Vec::new();
                let mut rest = to_copy;
                let ready =
                    run(actions, data, &mut rest, &mut undo).and_then(|(ready, written)| {
                        if !undo.is_empty() {
                            check_state(components, data)?;
                            if most + written > LIMIT
                                && text(widget, &summary_line(widget, data), data).len() > LIMIT
                            {
                                return Err(format!("the widget would exceed {LIMIT} bytes"));
                            }
                        }
                        Ok(ready)
                    });
                for (pointer, old) in undo.into_iter().rev() {
                    if let Some(target) = data.pointer_mut(&pointer) {
                        *target = old;
                    }
                }
                match ready {
                    Ok(ready) => {
                        to_copy = rest;
                        values.insert("actions".into(), ready.into());
                    }
                    Err(reason) => {
                        values.insert("actions".into(), Value::Null);
                        let reason = reason.strip_prefix("ui: ").unwrap_or(&reason);
                        values.insert("unavailable".into(), reason.into());
                    }
                }
            }
            "Chart" => {
                let mut chart = plot(component, |bound| {
                    peek("number", bound, data).map(Cow::into_owned)
                })?;
                // A pie may have no positive total now, or no row a number.
                let drawn = check_plot(&chart).is_ok();
                chart["kind"] = json!(CHART);
                values.insert(CHART.into(), drawn.then_some(chart).into());
            }
            "Slider" => {
                values.insert("step".into(), step(component));
            }
            _ => {}
        }
        all.insert(text_of(&component["id"]), Value::Object(values));
    }
    Ok(all)
}

/// The buttons of a parsed widget that cannot run with its data, one line for each.
pub(super) fn unavailable(widget: &Value) -> impl Iterator<Item = String> {
    let values = widget["values"].as_object().into_iter().flatten();
    values.filter_map(|(id, values)| {
        let reason = values["unavailable"].as_str()?;
        Some(format!(
            "ui: button {id} cannot run with this data: {reason}"
        ))
    })
}

/// How far a slider moves at a time: its range divided by `steps`, or else whole numbers when both ends
/// are whole, or else a hundredth of the range.
fn step(slider: &Value) -> Value {
    let (min, max) = (
        slider["min"].as_f64().unwrap_or(0.0),
        slider["max"].as_f64().unwrap_or(1.0),
    );
    number_value(Some(match slider["steps"].as_f64() {
        Some(steps) => (max - min) / steps,
        None if min.fract() == 0.0 && max.fract() == 0.0 => 1.0,
        None => (max - min) / 100.0,
    }))
}

fn component_rule(component: &Value) -> &'static Value {
    let name = component["component"].as_str().unwrap_or_default();
    &BLOCKS["ui"]["schema"]["properties"]["components"]["items"]["options"][name]
}

fn children(component: &Value) -> impl Iterator<Item = &str> {
    let list = |key: &str| {
        component[key]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    list("children")
        .iter()
        .chain(component.get("child"))
        .chain(list("tabs").iter().map(|tab| &tab["child"]))
        .filter_map(Value::as_str)
}

/// The components from the root down, in reading order. An error when they are not one tree.
fn tree(components: &[Value]) -> Result<Vec<&Value>, String> {
    let mut by_id = HashMap::with_capacity(components.len());
    for component in components {
        let id = component["id"].as_str().unwrap_or_default();
        if by_id.insert(id, component).is_some() {
            return Err(format!("ui: two components have the id {id}"));
        }
    }
    let root = *by_id
        .get("root")
        .ok_or("ui: no component has the id root")?;
    let mut parents: HashMap<&str, &str> = HashMap::with_capacity(components.len());
    for component in components {
        let id = component["id"].as_str().unwrap_or_default();
        for child in children(component) {
            let Some(found) = by_id.get(child) else {
                return Err(format!(
                    "ui: component {id} names {child}, which does not exist"
                ));
            };
            if child == "root" || parents.insert(child, id).is_some() {
                return Err(format!("ui: component {child} needs exactly one parent"));
            }
            if component["component"] == "Button"
                && !matches!(found["component"].as_str(), Some("Text" | "Icon"))
            {
                return Err(format!(
                    "ui: the child of button {id} must be a Text or an Icon"
                ));
            }
        }
    }
    let mut order = Vec::with_capacity(components.len());
    let mut open = vec![(root, 1)];
    while let Some((component, depth)) = open.pop() {
        if depth > MAX_DEPTH {
            return Err(format!("ui: components nest deeper than {MAX_DEPTH}"));
        }
        order.push(component);
        let next = open.len();
        open.extend(children(component).map(|id| (by_id[id], depth + 1)));
        open[next..].reverse();
    }
    if order.len() < components.len() {
        let lost = components
            .iter()
            .find(|component| !order.iter().any(|seen| std::ptr::eq(*seen, *component)))
            .map(|component| text_of(&component["id"]))
            .unwrap_or_default();
        return Err(format!("ui: component {lost} is not reachable from root"));
    }
    Ok(order)
}

/// Checks what the schema cannot say about a widget with its present data. A text field over a number
/// without a variant becomes one with the variant `number`.
pub(super) fn settle(widget: &mut Value) -> Result<(), String> {
    let data = std::mem::take(&mut widget["data"]);
    let components = widget["components"]
        .as_array_mut()
        .ok_or("ui: expected components")?;
    tree(components)?;
    for component in components.iter_mut() {
        if component["component"] == "TextField"
            && component.get("variant").is_none()
            && lookup(&data, &component["value"]).is_ok_and(Value::is_number)
        {
            component["variant"] = json!("number");
        }
        check_static(component)
            .map_err(|error| format!("ui: component {}: {error}", text_of(&component["id"])))?;
    }
    check_state(components, &data)?;
    widget["data"] = data;
    Ok(())
}

/// Adds `values` to a widget that [`settle`] accepted: for each component id, its dynamic properties as
/// literals.
pub(super) fn add_values(widget: &mut Value) -> Result<(), String> {
    let mut data = std::mem::take(&mut widget["data"]);
    let values = resolve_all(widget, &mut data)?;
    widget["data"] = data;
    widget["values"] = Value::Object(values);
    Ok(())
}

fn shown(value: &Value) -> String {
    match value {
        Value::Null => "–".into(),
        Value::Bool(value) => value.to_string(),
        other => text_of(other),
    }
}

/// The title with the values of the widget: the numbers it shows first, then what the person entered.
pub(super) fn summary(widget: &Value) -> String {
    summary_of(widget, &widget["data"])
}

fn summary_line(widget: &Value, data: &Value) -> String {
    super::shorten(summary_of(widget, data))
}

fn summary_of(widget: &Value, data: &Value) -> String {
    let read = |kind: &str, value: &Value| {
        resolve(kind, value, data, &mut MAX_COPIED.clone()).unwrap_or_default()
    };
    let components = widget["components"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let (mut stats, mut inputs) = (Vec::new(), Vec::new());
    for component in tree(components).unwrap_or_default() {
        let name = component["component"].as_str().unwrap_or_default();
        if !matches!(
            name,
            "Stat" | "CheckBox" | "ChoicePicker" | "TextField" | "Slider" | "DateTimeInput"
        ) {
            continue;
        }
        let kind = if name == "Stat" { "display" } else { "binding" };
        let value = &read(kind, &component["value"]);
        let label = match text_of(&read("text", &component["label"])) {
            label if label.is_empty() => component["value"]["@path"]
                .as_str()
                .and_then(|path| path.rsplit('/').next())
                .map(one_line)
                .unwrap_or_default(),
            label => label,
        };
        let entered = match name {
            "Stat" => {
                let unit = text_of(&component["unit"]);
                let line = format!("{label} {} {unit}", shown(value));
                stats.push(line.trim_end().to_owned());
                continue;
            }
            "CheckBox" if *value == true => "✓".into(),
            "ChoicePicker" => {
                let picked = value.as_array().map(Vec::as_slice).unwrap_or_default();
                let options = component["options"].as_array().into_iter().flatten();
                options
                    .filter(|option| picked.contains(&option["value"]))
                    .map(|option| text_of(&option["label"]))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
            "CheckBox" => String::new(),
            _ => text_of(value),
        };
        if !entered.is_empty() {
            inputs.push(format!("{label} {entered}"));
        }
    }
    stats.append(&mut inputs);
    let title = text_of(&widget["title"]);
    if stats.is_empty() {
        return title;
    }
    format!("{title}: {}", stats.join(" · "))
}

/// JSON on one line with a space after each colon and comma.
fn spaced(value: &Value, out: &mut String) {
    match value {
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                spaced(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                entry(key, item, out);
            }
            out.push('}');
        }
        Value::Number(n) => out.push_str(&number_text(n.as_f64().unwrap_or_default())),
        other => out.push_str(&other.to_string()),
    }
}

fn entry(key: &str, value: &Value, out: &mut String) {
    out.push_str(&Value::from(key).to_string());
    out.push_str(": ");
    spaced(value, out);
}

/// The normal text of a widget with `summary` from its present data. `None` when the widget is not valid
/// or its text is too long. Only this state counts, not what a button would make of it.
pub(super) fn canonical(widget: &Value) -> Option<String> {
    let own = widget.as_object()?.iter();
    let mut widget: Value = own
        .filter(|(key, _)| !matches!(key.as_str(), "values" | "kind"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map<_, _>>()
        .into();
    validate(&BLOCKS["ui"]["schema"], &widget, "ui").ok()?;
    settle(&mut widget).ok()?;
    let data = &widget["data"];
    let out = text(&widget, &summary_line(&widget, data), data);
    (out.len() <= LIMIT).then_some(out)
}

/// The text of a widget with this summary and data: one component on a line, and a data entry on a line
/// when the data does not fit on one.
fn text(widget: &Value, summary: &str, data: &Value) -> String {
    let mut out = String::from("{");
    for (key, value) in [
        ("title", &widget["title"]),
        ("summary", &json!(summary)),
        ("catalog", &widget["catalog"]),
    ] {
        entry(key, value, &mut out);
        out.push_str(",\n ");
    }
    out.push_str("\"components\": [");
    let components = widget["components"].as_array().into_iter().flatten();
    for (i, component) in components.enumerate() {
        out.push_str(if i > 0 { ",\n  " } else { "\n  " });
        let map = component.as_object().into_iter();
        let ordered = map.flat_map(|map| super::entries(component_rule(component), map));
        for (i, (key, value)) in ordered.enumerate() {
            out.push_str(if i > 0 { ", " } else { "{" });
            entry(key, value, &mut out);
        }
        out.push('}');
    }
    out.push_str("],\n ");
    let start = out.len();
    entry("data", data, &mut out);
    if out[start..].chars().count() > WIDTH {
        out.truncate(start);
        out.push_str("\"data\": {");
        for (i, (key, value)) in data.as_object().into_iter().flatten().enumerate() {
            out.push_str(if i > 0 { ",\n  " } else { "\n  " });
            entry(key, value, &mut out);
        }
        out.push('}');
    }
    out.push('}');
    out
}

#[cfg(test)]
#[path = "ui_tests.rs"]
mod tests;
