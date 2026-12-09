//! The comparators of the contract. Each takes what was recorded and what the code does now and
//! returns one line per breaking difference. Only additions pass.

use super::shape::Shape;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

// ---- input schemas ----

/// Keywords of a schema node that say nothing about which calls are accepted.
const PROSE: &[&str] = &["description", "title", "examples", "$comment"];
/// A lower bound may only go down; an upper bound may only go up.
const LOWER: &[&str] = &["minimum", "minLength", "minItems", "minProperties"];
const UPPER: &[&str] = &["maximum", "maxLength", "maxItems", "maxProperties"];
/// Recorded values that must stay as they are; a constraint that is new narrows what is accepted.
const EXACT: &[&str] = &["pattern", "format", "const", "multipleOf", "uniqueItems"];

/// A tool's recorded form: its input schema without prose, and its annotations.
pub fn tool_record(tool: &Value) -> Value {
    let mut out = Map::new();
    out.insert("input_schema".into(), strip_prose(&tool["inputSchema"]));
    if let Some(a) = tool.get("annotations") {
        out.insert("annotations".into(), a.clone());
    }
    Value::Object(out)
}

/// A schema node without `description` and the other prose keywords, recursively.
pub fn strip_prose(node: &Value) -> Value {
    let Value::Object(map) = node else {
        return node.clone();
    };
    let mut out = Map::new();
    for (key, value) in map {
        if PROSE.contains(&key.as_str()) {
            continue;
        }
        let value = match key.as_str() {
            "properties" => {
                let mut props = Map::new();
                for (name, schema) in value.as_object().into_iter().flatten() {
                    props.insert(name.clone(), strip_prose(schema));
                }
                Value::Object(props)
            }
            "items" => strip_prose(value),
            _ => value.clone(),
        };
        out.insert(key.clone(), value);
    }
    Value::Object(out)
}

/// The recorded tools against `tools/list` of a door (the `tools` array of its result).
pub fn tools_problems(recorded: &Value, listed: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let current: BTreeMap<&str, &Value> = listed
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| Some((t.get("name")?.as_str()?, t)))
        .collect();
    for (name, record) in recorded.as_object().into_iter().flatten() {
        let Some(tool) = current.get(name.as_str()) else {
            out.push(format!("{name}: tool removed"));
            continue;
        };
        let now = tool_record(tool);
        if let Some(a) = record.get("annotations")
            && now.get("annotations") != Some(a)
        {
            out.push(format!(
                "{name}: annotations changed from {a} to {:?}",
                now.get("annotations")
            ));
        }
        schema_problems(
            name,
            &record["input_schema"],
            &now["input_schema"],
            &mut out,
        );
    }
    out
}

fn as_list(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(items) => items.clone(),
        Value::Null => Vec::new(),
        other => vec![other.clone()],
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
}

pub fn schema_problems(path: &str, recorded: &Value, current: &Value, out: &mut Vec<String>) {
    let (Some(rec), Some(cur)) = (recorded.as_object(), current.as_object()) else {
        if recorded != current {
            out.push(format!("{path}: schema {recorded} is now {current}"));
        }
        return;
    };
    for (key, rv) in rec {
        let key = key.as_str();
        let cv = cur.get(key);
        match key {
            _ if PROSE.contains(&key) => {}
            "type" => {
                let mut a = as_list(rv);
                let mut b = cv.map(as_list).unwrap_or_default();
                a.sort_by_key(std::string::ToString::to_string);
                b.sort_by_key(std::string::ToString::to_string);
                if a != b {
                    out.push(format!(
                        "{path}: type {rv} is now {}",
                        cv.cloned().unwrap_or(Value::Null)
                    ));
                }
            }
            "properties" => {
                let now = cv.and_then(Value::as_object);
                for (name, schema) in rv.as_object().into_iter().flatten() {
                    match now.and_then(|n| n.get(name)) {
                        Some(n) => schema_problems(&format!("{path}.{name}"), schema, n, out),
                        None => out.push(format!("{path}.{name}: property removed")),
                    }
                }
            }
            "items" => match cv {
                Some(n) => schema_problems(&format!("{path}[]"), rv, n, out),
                None => out.push(format!("{path}[]: items schema removed")),
            },
            "required" => {} // checked below, against the current list
            "enum" => match cv.and_then(Value::as_array) {
                None => {} // no enum: every value is accepted
                Some(now) => {
                    for v in rv.as_array().into_iter().flatten() {
                        if !now.contains(v) {
                            out.push(format!("{path}: enum value {v} removed"));
                        }
                    }
                }
            },
            _ if LOWER.contains(&key) => {
                if let (Some(r), Some(c)) = (number(rv), cv.and_then(number))
                    && c > r
                {
                    out.push(format!("{path}: {key} raised from {r} to {c}"));
                }
            }
            _ if UPPER.contains(&key) => {
                if let (Some(r), Some(c)) = (number(rv), cv.and_then(number))
                    && c < r
                {
                    out.push(format!("{path}: {key} lowered from {r} to {c}"));
                }
            }
            "additionalProperties" => {
                if rv != &json!(false) && cv == Some(&json!(false)) {
                    out.push(format!("{path}: additionalProperties closed"));
                }
            }
            "default" => {
                if cv != Some(rv) {
                    out.push(format!(
                        "{path}: default {rv} is now {}",
                        cv.cloned().unwrap_or(Value::Null)
                    ));
                }
            }
            _ => {
                // EXACT keywords and any keyword this comparator does not know: must not change.
                if cv != Some(rv) {
                    out.push(format!(
                        "{path}: {key} {rv} is now {}",
                        cv.cloned().unwrap_or(Value::Null)
                    ));
                }
            }
        }
    }
    // what the current schema requires may not exceed what was required before
    let recorded_required: Vec<Value> = rec.get("required").map(as_list).unwrap_or_default();
    for name in cur.get("required").map(as_list).unwrap_or_default() {
        if !recorded_required.contains(&name) {
            out.push(format!("{path}: {name} is now required"));
        }
    }
    // constraints that are new narrow what is accepted
    for (key, cv) in cur {
        let key = key.as_str();
        if rec.contains_key(key) || PROSE.contains(&key) {
            continue;
        }
        match key {
            "properties" | "required" | "default" => {}
            "additionalProperties" => {
                if cv == &json!(false) {
                    out.push(format!("{path}: additionalProperties closed"));
                }
            }
            "enum" | "items" => out.push(format!("{path}: new {key} constraint {cv}")),
            _ if LOWER.contains(&key) || UPPER.contains(&key) || EXACT.contains(&key) => {
                out.push(format!("{path}: new constraint {key} {cv}"));
            }
            "type" => out.push(format!("{path}: type {cv} was not recorded")),
            _ => out.push(format!("{path}: new keyword {key} {cv}")),
        }
    }
}

// ---- call records ----

/// What is recorded of one reply: the exact values of the fields a caller branches on, its boolean
/// flags, and its shape.
pub fn fields_of(reply: &Value) -> Value {
    let get = |pointer: &str| reply.pointer(pointer).cloned().unwrap_or(Value::Null);
    let mut flags = Map::new();
    if let Some(top) = reply.as_object() {
        for (k, v) in top {
            match v {
                Value::Bool(b) => {
                    flags.insert(k.clone(), json!(b));
                }
                Value::Object(inner) if k == "conflict" || k == "detail" => {
                    for (ik, iv) in inner {
                        if let Value::Bool(b) = iv {
                            flags.insert(format!("{k}.{ik}"), json!(b));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    json!({
        "outcome": get("/outcome"),
        "code": get("/code"),
        "reason": get("/detail/reason"),
        "why": get("/detail/why"),
        "flags": Value::Object(flags),
        "shape": Shape::of(reply).to_json(),
    })
}

/// One call as every door that made it answered. `doors` is `(door, signal, reply)`, where the
/// signal is `{"exit": n}` (command line), `{"is_error": b}` (MCP) or `{"status": n}` (HTTP).
/// Doors that answered alike share one entry of `variants`.
pub fn call_record(tool: &str, args: &Value, doors: &[(&str, Value, &Value)]) -> Value {
    let mut signals = Map::new();
    let mut variants: Vec<(Value, Vec<Value>)> = Vec::new();
    for (door, signal, reply) in doors {
        signals.insert((*door).to_string(), signal.clone());
        let fields = fields_of(reply);
        match variants.iter_mut().find(|(f, _)| *f == fields) {
            Some((_, names)) => names.push(json!(door)),
            None => variants.push((fields, vec![json!(door)])),
        }
    }
    let variants: Vec<Value> = variants
        .into_iter()
        .map(|(mut fields, names)| {
            fields["doors"] = Value::Array(names);
            fields
        })
        .collect();
    json!({ "tool": tool, "args": args, "signals": Value::Object(signals), "variants": variants })
}

/// The fields a record holds for one door.
fn fields_for<'a>(record: &'a Value, door: &str) -> Option<&'a Value> {
    record["variants"].as_array()?.iter().find(|v| {
        v["doors"]
            .as_array()
            .is_some_and(|d| d.iter().any(|n| n == door))
    })
}

/// The recorded call against the same call now. Only what the recorded call holds is checked:
/// every door it was recorded through must answer with the same exit code, `isError` or status,
/// `outcome`, `code`, `detail.reason`, `detail.why` and flags, and with a reply that holds the
/// recorded shape.
pub fn record_problems(id: &str, recorded: &Value, current: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["tool", "args"] {
        if recorded[key] != current[key] {
            out.push(format!(
                "{id}: {key} was {} and is now {}",
                recorded[key], current[key]
            ));
        }
    }
    for (door, signal) in recorded["signals"].as_object().into_iter().flatten() {
        if current["signals"].get(door) != Some(signal) {
            out.push(format!(
                "{id}: {door} signal was {signal} and is now {}",
                current["signals"].get(door).cloned().unwrap_or(Value::Null)
            ));
        }
        let (Some(was), Some(now)) = (fields_for(recorded, door), fields_for(current, door)) else {
            out.push(format!("{id}: {door} has no recorded or no current reply"));
            continue;
        };
        for key in ["outcome", "code", "reason", "why"] {
            if was[key] != now[key] {
                out.push(format!(
                    "{id}: {door} {key} was {} and is now {}",
                    was[key], now[key]
                ));
            }
        }
        for (flag, value) in was["flags"].as_object().into_iter().flatten() {
            if now["flags"].get(flag) != Some(value) {
                out.push(format!(
                    "{id}: {door} flag {flag} was {value} and is now {}",
                    now["flags"].get(flag).cloned().unwrap_or(Value::Null)
                ));
            }
        }
        match (
            Shape::from_json(&was["shape"]),
            Shape::from_json(&now["shape"]),
        ) {
            (Ok(r), Ok(c)) => {
                for p in r.missing_in(&c) {
                    out.push(format!("{id}: {door} reply {p}"));
                }
            }
            (r, c) => out.push(format!(
                "{id}: unreadable shape (recorded {:?}, current {:?})",
                r.err(),
                c.err()
            )),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Value {
        json!([{
            "name": "list_rows",
            "annotations": { "readOnlyHint": true },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "database": { "type": "string", "description": "prose is free to change" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50 },
                    "on_conflict": { "type": "string", "enum": ["copy", "reject"] },
                    "base_revision": { "type": ["string", "null"], "pattern": "^[0-9a-f]{64}$" },
                    "ops": { "type": "array", "items": { "type": "object",
                        "properties": { "op": { "type": "string" } }, "required": ["op"],
                        "additionalProperties": false } }
                },
                "required": ["database"],
                "additionalProperties": false
            }
        }])
    }

    fn recorded() -> Value {
        let mut m = Map::new();
        for t in tools().as_array().unwrap() {
            m.insert(t["name"].as_str().unwrap().into(), tool_record(t));
        }
        Value::Object(m)
    }

    /// `tools()` after `edit` changed it.
    fn changed(edit: impl FnOnce(&mut Value)) -> Value {
        let mut t = tools();
        edit(&mut t[0]["inputSchema"]);
        t
    }

    #[test]
    fn an_identical_or_purely_additive_schema_passes() {
        assert!(tools_problems(&recorded(), &tools()).is_empty());
        let added = changed(|s| {
            s["properties"]["extra"] = json!({ "type": "string", "enum": ["a"] });
            s["properties"]["limit"]["maximum"] = json!(500);
            s["properties"]["limit"]["minimum"] = json!(0);
            s["properties"]["on_conflict"]["enum"] = json!(["copy", "reject", "ask"]);
            s["properties"]["database"]["description"] = json!("reworded");
            s["required"] = json!([]);
        });
        assert_eq!(tools_problems(&recorded(), &added), Vec::<String>::new());
    }

    #[test]
    fn a_removed_tool_or_property_fails() {
        assert_eq!(tools_problems(&recorded(), &json!([])).len(), 1);
        let removed = changed(|s| {
            s["properties"].as_object_mut().unwrap().remove("limit");
        });
        assert!(tools_problems(&recorded(), &removed)[0].contains("limit: property removed"));
    }

    #[test]
    fn a_changed_property_type_fails() {
        let retyped = changed(|s| s["properties"]["limit"]["type"] = json!("string"));
        assert!(tools_problems(&recorded(), &retyped)[0].contains("type"));
        let nested = changed(|s| {
            s["properties"]["ops"]["items"]["properties"]["op"]["type"] = json!("integer");
        });
        assert!(tools_problems(&recorded(), &nested)[0].contains("[].op"));
    }

    #[test]
    fn a_new_required_argument_fails() {
        let required = changed(|s| s["required"] = json!(["database", "limit"]));
        let p = tools_problems(&recorded(), &required);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("\"limit\" is now required"));
        let nested = changed(|s| {
            s["properties"]["ops"]["items"]["required"] = json!(["op", "markdown"]);
        });
        assert!(tools_problems(&recorded(), &nested)[0].contains("is now required"));
    }

    #[test]
    fn a_narrowed_enum_fails() {
        let narrowed = changed(|s| s["properties"]["on_conflict"]["enum"] = json!(["copy"]));
        assert!(
            tools_problems(&recorded(), &narrowed)[0].contains("enum value \"reject\" removed")
        );
        let added_enum =
            changed(|s| s["properties"]["database"]["enum"] = json!(["Opportunities.md"]));
        assert!(tools_problems(&recorded(), &added_enum)[0].contains("new enum"));
    }

    #[test]
    fn a_lowered_maximum_or_raised_minimum_fails() {
        let lowered = changed(|s| s["properties"]["limit"]["maximum"] = json!(100));
        assert!(
            tools_problems(&recorded(), &lowered)[0].contains("maximum lowered from 200 to 100")
        );
        let raised = changed(|s| s["properties"]["limit"]["minimum"] = json!(2));
        assert!(tools_problems(&recorded(), &raised)[0].contains("minimum raised"));
        let new_bound = changed(|s| s["properties"]["database"]["maxLength"] = json!(10));
        assert!(tools_problems(&recorded(), &new_bound)[0].contains("new constraint maxLength"));
    }

    #[test]
    fn a_changed_pattern_default_or_closed_object_fails() {
        let pattern =
            changed(|s| s["properties"]["base_revision"]["pattern"] = json!("^[0-9a-f]{40}$"));
        assert!(tools_problems(&recorded(), &pattern)[0].contains("pattern"));
        let default = changed(|s| s["properties"]["limit"]["default"] = json!(10));
        assert!(tools_problems(&recorded(), &default)[0].contains("default"));
        let mut open = tools();
        open[0]["inputSchema"]["additionalProperties"] = json!(true);
        let rec = {
            let mut m = Map::new();
            m.insert("list_rows".into(), tool_record(&open[0]));
            Value::Object(m)
        };
        let closed = tools();
        assert!(tools_problems(&rec, &closed)[0].contains("closed"));
    }

    fn one(reply: &Value, signal: Value) -> Value {
        call_record(
            "edit_page",
            &json!({ "page": "A.md" }),
            &[("cli", signal, reply)],
        )
    }

    fn applied() -> Value {
        json!({ "outcome": "applied", "path": "A.md", "noop": false, "cleared": [], "results": [{ "block_id": null }] })
    }

    fn call() -> Value {
        one(&applied(), json!({ "exit": 0 }))
    }

    #[test]
    fn an_identical_call_or_one_with_a_new_reply_key_passes() {
        assert!(record_problems("c", &call(), &call()).is_empty());
        let mut reply = applied();
        reply["results"][0]["extra"] = json!(1);
        reply["added"] = json!("x");
        assert!(record_problems("c", &call(), &one(&reply, json!({ "exit": 0 }))).is_empty());
    }

    #[test]
    fn a_removed_reply_key_fails() {
        let mut reply = applied();
        reply["results"] = json!([{}]);
        let p = record_problems("c", &call(), &one(&reply, json!({ "exit": 0 })));
        assert!(
            p.iter()
                .any(|l| l.contains("results[].block_id: key removed")),
            "{p:?}"
        );
        let mut top = applied();
        top.as_object_mut().unwrap().remove("noop");
        let p = record_problems("c", &call(), &one(&top, json!({ "exit": 0 })));
        assert!(p.iter().any(|l| l.contains("$.noop: key removed")), "{p:?}");
        assert!(p.iter().any(|l| l.contains("flag noop")), "{p:?}");
    }

    #[test]
    fn a_changed_reply_type_fails() {
        let mut reply = applied();
        reply["path"] = json!(7);
        let p = record_problems("c", &call(), &one(&reply, json!({ "exit": 0 })));
        assert!(
            p.iter()
                .any(|l| l.contains("$.path: was string, is now integer")),
            "{p:?}"
        );
        let mut nullable = applied();
        nullable["path"] = Value::Null;
        let p = record_problems("c", &call(), &one(&nullable, json!({ "exit": 0 })));
        assert!(
            p.iter()
                .any(|l| l.contains("$.path: was string, is now null")),
            "{p:?}"
        );
    }

    #[test]
    fn a_changed_exit_code_or_is_error_fails() {
        let p = record_problems("c", &call(), &one(&applied(), json!({ "exit": 2 })));
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("cli signal was {\"exit\":0} and is now {\"exit\":2}"));
        let mcp = call_record(
            "edit_page",
            &json!({ "page": "A.md" }),
            &[("mcp", json!({ "is_error": false }), &applied())],
        );
        let mcp_error = call_record(
            "edit_page",
            &json!({ "page": "A.md" }),
            &[("mcp", json!({ "is_error": true }), &applied())],
        );
        assert!(record_problems("c", &mcp, &mcp_error)[0].contains("mcp signal"));
        let http = call_record(
            "edit_page",
            &json!({ "page": "A.md" }),
            &[("http", json!({ "status": 200 }), &applied())],
        );
        let moved = call_record(
            "edit_page",
            &json!({ "page": "A.md" }),
            &[("http", json!({ "status": 400 }), &applied())],
        );
        assert!(record_problems("c", &http, &moved)[0].contains("http signal"));
    }

    #[test]
    fn a_changed_outcome_code_reason_or_flag_fails() {
        let rejected = json!({ "outcome": "rejected", "code": "conflict", "path": "A.md", "noop": false,
            "cleared": [], "detail": { "reason": "conflict", "why": "regions" } });
        let was = one(&rejected, json!({ "exit": 3 }));
        let change = |key: &str, value: Value| {
            let mut now = rejected.clone();
            match key {
                "reason" => now["detail"]["reason"] = value,
                "why" => now["detail"]["why"] = value,
                _ => now[key] = value,
            }
            record_problems("c", &was, &one(&now, json!({ "exit": 3 })))
        };
        assert!(
            change("outcome", json!("conflict"))[0]
                .contains("outcome was \"rejected\" and is now \"conflict\"")
        );
        assert!(change("code", json!("invalid"))[0].contains("code was"));
        assert!(change("reason", json!("other"))[0].contains("reason was"));
        assert!(change("why", json!("deleted"))[0].contains("why was"));
        assert!(change("noop", json!(true))[0].contains("flag noop was false and is now true"));
    }

    #[test]
    fn doors_that_answered_alike_share_a_variant_and_each_is_checked() {
        let reply = applied();
        let mut other = applied();
        other["extra"] = json!(true);
        let rec = call_record(
            "edit_page",
            &json!({}),
            &[
                ("cli", json!({ "exit": 0 }), &reply),
                ("mcp", json!({ "is_error": false }), &reply),
                ("http", json!({ "status": 200 }), &other),
            ],
        );
        assert_eq!(rec["variants"].as_array().unwrap().len(), 2);
        assert!(record_problems("c", &rec, &rec).is_empty());
        // the http door loses its extra key while the cli stays
        let now = call_record(
            "edit_page",
            &json!({}),
            &[
                ("cli", json!({ "exit": 0 }), &reply),
                ("mcp", json!({ "is_error": false }), &reply),
                ("http", json!({ "status": 200 }), &reply),
            ],
        );
        let p = record_problems("c", &rec, &now);
        assert!(
            p.iter()
                .any(|l| l.contains("http reply $.extra: key removed")),
            "{p:?}"
        );
    }
}
