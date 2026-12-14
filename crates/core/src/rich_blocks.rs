//! Read-only projections of ordinary Markdown. Never serialize these back over source.
use crate::daily::{Date, date_parts};
use crate::model::DocNode;
use regex::Regex;
use saphyr_parser::{Event, Parser};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

const LIMIT: usize = 16 * 1024;

fn object(required: &[&str], properties: &Value) -> Value {
    json!({"type":"object","required":required,"additionalProperties":false,"properties":properties})
}

fn array(items: &Value, min: usize, max: usize) -> Value {
    json!({"type":"array","items":items,"minItems":min,"maxItems":max})
}

// The public descriptor and the parser share the same closed set of fields. Callout
// schemas describe the projection of the pipe-separated metadata and plain body.
static BLOCKS: LazyLock<Value> = LazyLock::new(|| {
    let text = json!({"type":"string","pattern":r"\S"});
    let number = json!({"type":"number","minimum":-9_007_199_254_740_991_i64,"maximum":9_007_199_254_740_991_i64});
    let time = json!({"type":"string","format":"date-time"});
    let field = object(&["label", "value"], &json!({"label":text,"value":text}));
    let stat = object(
        &["label", "value"],
        &json!({"label":text,"value":number,"unit":text,"delta":number}),
    );
    let event = object(
        &["date", "label"],
        &json!({"date":{"type":"string","format":"date"},"label":text,"detail":text}),
    );
    let point = object(&["label", "value"], &json!({"label":text,"value":number}));
    let table = object(
        &["table", "label", "value"],
        &json!({"table":{"type":"string","format":"block-id"},"label":text,"value":text}),
    );
    let database = object(
        &["database", "view", "label", "value"],
        &json!({"database":text,"view":text,"label":text,"value":text}),
    );
    let mut chart = object(
        &["type"],
        &json!({"title":text,"type":{"enum":["bar","line","area","donut"]},
            "from":{"oneOf":[table,database]},"data":array(&point,1,256)}),
    );
    chart["anyOf"] = json!([{"required":["from"]},{"required":["data"]}]);
    json!({
        "status": {"syntax":"callout","header":"[!status|state:...] Title",
            "body":"Label: value per hard line or paragraph",
            "schema":object(&["state","fields"], &json!({"title":text,"fields":array(&field,1,32),
                "state":{"enum":["on track","at risk","blocked","done"]}}))},
        "source": {"syntax":"callout","header":"[!source|url:...|kind:...] Title",
            "body":"Plain quote; kind maps to sourceKind",
            "schema":object(&["url","sourceKind","quote"], &json!({"title":text,"quote":text,
                "url":{"type":"string","format":"http-url"},"sourceKind":text}))},
        "stats": {"syntax":"fence","schema":object(&["items"], &json!({"title":text,"items":array(&stat,2,4)}))},
        "timeline": {"syntax":"fence","schema":object(&["items"], &json!({"title":text,"items":array(&event,1,128)}))},
        "chart": {"syntax":"fence","schema":chart,
            "description":"Prefer from over data. Donut values must be nonnegative with a positive total."},
        "agent-run": {"syntax":"fence","description":"finish cannot precede start",
            "schema":object(&["agent","start","finish","result","summary","steps"],
                &json!({"title":text,"agent":text,"start":time,"finish":time,"result":text,
                    "summary":text,"steps":array(&text,1,64)}))}
    })
});

pub fn schema() -> Value {
    json!({"maxBytes":LIMIT,"fenceBody":"YAML mapping without aliases or tags","blocks":&*BLOCKS})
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

fn valid_string(s: &str, format: Option<&str>) -> bool {
    match format {
        Some("date") => day(s).is_some(),
        Some("date-time") => instant(s).is_some(),
        Some("http-url") => http_url(s),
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
        // Table and database sources have disjoint required keys and closed objects.
        return options
            .iter()
            .any(|r| validate(r, v, path).is_ok())
            .then_some(())
            .ok_or_else(|| {
                format!("{path}: expected table or database/view with label and value")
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

fn callout(kind: &str, body: &str, meta: &str, title: &str) -> Result<Value, String> {
    let mut map = Map::new();
    for field in meta.split('|') {
        let (key, value) = field.split_once(':').ok_or("expected key:value metadata")?;
        let key = match (kind, key.trim()) {
            ("status", "state") => "state",
            ("source", "url") => "url",
            ("source", "kind") => "sourceKind",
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
        let mut fields = Vec::new();
        for line in body.lines().filter(|line| !line.trim().is_empty()) {
            let (label, value) = line.split_once(':').ok_or("expected Label: value")?;
            fields.push(json!({"label":label.trim(),"value":value.trim()}));
        }
        map.insert("fields".into(), Value::Array(fields));
    } else {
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
    crate::frontmatter::read_mapping(body).map(Value::Object)
}

pub fn parse(kind: &str, body: &str, meta: &str, title: &str) -> Result<Value, String> {
    let spec = BLOCKS.get(kind).ok_or("unknown rich block")?;
    if body.len() + meta.len() + title.len() > LIMIT {
        return Err(format!("{kind}: exceeds {LIMIT} bytes"));
    }
    let mut value = if spec["syntax"] == "callout" {
        callout(kind, body, meta, title)?
    } else {
        yaml(body)?
    };
    validate(&spec["schema"], &value, kind)?;
    if kind == "agent-run"
        && instant(value["finish"].as_str().unwrap()) < instant(value["start"].as_str().unwrap())
    {
        return Err("finish precedes start".into());
    }
    if kind == "chart"
        && value["type"] == "donut"
        && let Some(data) = value["data"].as_array()
    {
        let mut values = data.iter().map(|row| row["value"].as_f64().unwrap());
        if values.clone().any(|n| n < 0.0) || !values.any(|n| n > 0.0) {
            return Err("donut needs nonnegative values and a positive total".into());
        }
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

fn visit(node: &DocNode, warnings: &mut Vec<String>) {
    let attr = |key| node.attr(key).and_then(Value::as_str).unwrap_or_default();
    let (kind, syntax) = match node.kind.as_str() {
        "callout" => (attr("kind"), "callout"),
        "codeBlock" => (attr("language"), "fence"),
        _ => ("", ""),
    };
    if !kind.is_empty() && BLOCKS[kind]["syntax"] == syntax {
        let mut body = String::new();
        if let Err(error) =
            plain(node, &mut body).and_then(|()| parse(kind, &body, attr("meta"), attr("title")))
        {
            if error.starts_with(kind) {
                warnings.push(error);
            } else {
                warnings.push(format!("{kind}: {error}"));
            }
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
            ("stats", "items: [{label: a, value: 1}]"),
            (
                "stats",
                "items: [{label: a, value: .nan}, {label: b, value: 2}]",
            ),
            ("stats", "items: [&item {label: a, value: 1}, *item]"),
            ("timeline", "items: [{date: 2025-02-29, label: Invalid}]"),
            ("chart", "type: pie\ndata: [{label: a, value: 1}]"),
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

    #[test]
    fn nested_warnings_only_for_known_syntax() {
        let bytes = b"> ```stats\n> items: []\n> ```\n\n```status\nordinary\n```\n\n> [!status|state:done]\n> missing colon\n";
        let page = parse_page(bytes, &NoResolver, LIMITS);
        let errors = warnings(page.doc.as_ref().unwrap());
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].starts_with("stats.items:"));
        assert!(errors[1].starts_with("status:"));
    }

    #[test]
    fn writeback_keeps_rich_source_even_when_neighbour_changes() {
        for block in [
            "> [!status|state:at risk] Plan\n> Owner: Kim  \n> Needs you: Check",
            "> [!source|url:https://example.org|kind:article] Reading\n> A quote",
            "~~~~stats\n# Keep formatting\nitems:\n  - label: 'A'\n    value: 1.00\n  - {label: B, value: 2}\n~~~~",
            "```timeline\nitems: [{date: '2024-02-29', label: Leap}]\n```",
            "```chart\ntype: line\ndata: [{label: A, value: 2}]\n```",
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
}
