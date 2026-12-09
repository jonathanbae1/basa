//! Tests of the frontmatter readers through their public entry points: the quick reader
//! (`parse_simple`), the full reader (`read_mapping`), `split_frontmatter` and the number text
//! written by `join_frontmatter`.
//!
//! Expected values come from the probe outputs under `tests/data/parser/`.

use std::time::Instant;

use basa_core::frontmatter::{join_frontmatter, parse_simple, read_mapping, split_frontmatter};
use serde_json::{Map, Value, json};

const NOT_MAPPING: &str = "The properties at the top of the file are not a list of keys.";
const PREFIX: &str = "The properties at the top of the file could not be read: ";

fn rows(text: &str) -> Vec<Value> {
    text.lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect()
}

fn reads() -> Vec<Value> {
    rows(include_str!("data/parser/reads.jsonl"))
}

/// What `read_mapping` answers, in the shape of the probe outputs.
fn outcome(text: &str) -> Value {
    match read_mapping(text) {
        Ok(map) => json!({ "ok": Value::Object(map) }),
        Err(message) if message == NOT_MAPPING => json!({ "notMapping": true }),
        Err(message) => json!({ "err": message.strip_prefix(PREFIX).unwrap_or(&message) }),
    }
}

/// Equality of two JSON values, numbers by their double value; objects compare their keys in
/// order only when `ordered` (the probe outputs went through JavaScript objects, which move
/// integer-like keys to the front).
fn same(left: &Value, right: &Value, ordered: bool) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y, ordered))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && if ordered {
                    a.iter()
                        .zip(b.iter())
                        .all(|((ka, va), (kb, vb))| ka == kb && same(va, vb, ordered))
                } else {
                    a.iter().all(|(key, value)| {
                        b.get(key).is_some_and(|other| same(value, other, ordered))
                    })
                }
        }
        _ => left == right,
    }
}

fn expect_outcome(text: &str, expected: &str, ordered: bool, label: &str) {
    let expected: Value = serde_json::from_str(expected).expect("expected JSON");
    let got = outcome(text);
    assert!(
        same(&got, &expected, ordered),
        "{label}: {text:?}\n  got      {got}\n  expected {expected}"
    );
}

fn quick(text: &str) -> Option<Value> {
    parse_simple(text).map(Value::Object)
}

fn framed(text: &str) -> String {
    format!("---\n{text}\n---\nbody")
}

#[test]
fn quick_reader_accept_and_decline_table() {
    let mut checked = 0;
    for row in reads() {
        let Some(expected) = row.get("simple") else {
            continue;
        };
        let text = row["text"].as_str().unwrap();
        let got = quick(text);
        match expected.as_str() {
            None => assert_eq!(got, None, "{text:?}"),
            Some(json) => {
                let expected: Value = serde_json::from_str(json).unwrap();
                assert!(
                    got.as_ref().is_some_and(|got| same(got, &expected, true)),
                    "{text:?}\n  got {got:?}\n  expected {expected}"
                );
            }
        }
        checked += 1;
    }
    assert!(checked > 380, "{checked} cases");
    // QK-1 and QK-9: blank text, and the texts that always go to the full reader.
    for blank in ["", "   ", "\r", "\u{feff}", "\u{a0}\u{2028}"] {
        assert_eq!(quick(blank), Some(json!({})), "{blank:?}");
    }
    for slow in [
        "a: 1 # c",
        "a: \"x\"",
        "a: {b: 1}",
        "a:\n  b: 1",
        "  a: 1",
        "a: 1\r\nb: 2",
        "a: 0x1f",
        "a: .5",
        "a: [x, y,]",
        "a: 1\na: 2",
        "\u{feff}a: 1",
        "a: x\ty",
    ] {
        assert_eq!(quick(slow), None, "{slow:?}");
    }
    assert_eq!(quick("a: 1\n"), Some(json!({"a": 1})));
    assert_eq!(quick("a: 1\n\n"), Some(json!({"a": 1})));
    assert_eq!(quick("a: 1\r\n"), None);
}

#[test]
fn quick_reader_differs_from_full_reader() {
    let table = rows(include_str!("data/parser/divergences.jsonl"));
    assert!(table.len() >= 60);
    for row in table {
        let text = row["text"].as_str().unwrap();
        let Some(simple) = row["simple"]
            .as_str()
            .map(|json| serde_json::from_str::<Value>(json).unwrap())
        else {
            assert_eq!(quick(text), None, "{text:?}");
            continue;
        };
        assert!(
            same(
                &quick(text).expect("the quick reader answers"),
                &simple,
                true
            ),
            "{text:?}"
        );
        expect_outcome(text, row["full"].as_str().unwrap(), false, "full reader");
        // PD-1: a page file takes the quick answer.
        let split = split_frontmatter(&framed(text));
        if split.yaml == text {
            assert_eq!(split.data.map(Value::Object), Some(simple), "{text:?}");
        }
    }
}

#[test]
fn split_frontmatter_order_is_blank_quick_full() {
    let mut texts: Vec<String> = reads()
        .iter()
        .map(|row| row["text"].as_str().unwrap().to_string())
        .collect();
    texts.extend(
        rows(include_str!("data/parser/divergences.jsonl"))
            .iter()
            .map(|row| row["text"].as_str().unwrap().to_string()),
    );
    let mut compared = 0;
    for text in texts {
        let split = split_frontmatter(&framed(&text));
        // The text is the interior only when it survives the opener and closer lines unchanged.
        if split.yaml != text {
            continue;
        }
        compared += 1;
        let expected = if text.chars().all(|c| matches!(c, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')) {
            (Some(Map::new()), None)
        } else if let Some(map) = parse_simple(&text) {
            (Some(map), None)
        } else {
            match read_mapping(&text) {
                Ok(map) => (Some(map), None),
                Err(message) => (None, Some(message)),
            }
        };
        assert_eq!((split.data, split.error), expected, "{text:?}");
    }
    assert!(compared > 1000, "{compared} texts");
}

/// A model of the quick reader written from the grammar of the addendum (QK-1 to QK-7).
mod model {
    use regex::Regex;
    use serde_json::{Map, Value};

    pub fn is_js_space(c: char) -> bool {
        matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
    }

    fn all_blank(text: &str) -> bool {
        text.chars().all(is_js_space)
    }

    fn item_trim(text: &str) -> &str {
        text.trim_matches(|c| is_js_space(c) && !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
    }

    /// The class of a plain scalar and its value, by the core schema.
    fn resolve(text: &str) -> Value {
        let null = Regex::new(r"^(~|null|Null|NULL)?$").unwrap();
        let boolean = Regex::new(r"^(true|True|TRUE|false|False|FALSE)$").unwrap();
        let number = Regex::new(r"^[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?$").unwrap();
        let infinity = Regex::new(r"^[-+]?\.(inf|Inf|INF)$").unwrap();
        if null.is_match(text) {
            Value::Null
        } else if boolean.is_match(text) {
            Value::Bool(text.starts_with(['t', 'T']))
        } else if number.is_match(text) {
            let number: f64 = text.parse().unwrap();
            if !number.is_finite() {
                Value::Null
            } else if number.fract() == 0.0 && (-9_223_372_036_854_775_808.0..0.0).contains(&number)
            {
                Value::from(number as i64)
            } else if number.fract() == 0.0 && (0.0..18_446_744_073_709_551_616.0).contains(&number)
            {
                Value::from(number as u64)
            } else {
                Value::from(number)
            }
        } else if infinity.is_match(text) {
            Value::Null
        } else {
            Value::String(text.to_string())
        }
    }

    enum Scalar {
        Declined,
        Empty,
        Value(Value),
    }

    fn scalar(raw: &str, in_list: bool) -> Scalar {
        if raw == "~" && !in_list {
            return Scalar::Value(Value::Null);
        }
        if raw.is_empty() {
            return Scalar::Empty;
        }
        let first = Regex::new(r"^[A-Za-z0-9_+-]").unwrap();
        let inner = Regex::new(r"^[A-Za-z0-9_+,./ -]*$").unwrap();
        if !first.is_match(raw) || !inner.is_match(raw) {
            return Scalar::Declined;
        }
        if raw.starts_with("- ") || raw.starts_with("-\t") {
            return Scalar::Declined;
        }
        if Regex::new(r"^[-+]?0[xXoO]").unwrap().is_match(raw) {
            return Scalar::Declined;
        }
        if Regex::new(r"^[-+]\.(inf|Inf|INF)$").unwrap().is_match(raw) {
            return Scalar::Value(Value::String(raw.to_string()));
        }
        let value = resolve(raw);
        if in_list && value.is_null() {
            return Scalar::Declined;
        }
        Scalar::Value(value)
    }

    pub fn simple(text: &str) -> Option<Map<String, Value>> {
        let mut out = Map::new();
        if all_blank(text) {
            return Some(out);
        }
        let key_line = Regex::new(r"(?s)^([A-Za-z_][A-Za-z0-9_ -]*)[ \t]*:(.*)$").unwrap();
        let item_line = Regex::new(r"(?s)^([ \t]*)-[ \t]+(.*)$").unwrap();
        let mut last_list: Option<String> = None;
        let mut list_indent: Option<String> = None;
        for line in text.split('\n') {
            if all_blank(line) {
                continue;
            }
            if let Some(found) = key_line.captures(line) {
                let key = found[1].trim_end_matches([' ', '\t']).to_string();
                let rest = &found[2];
                if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
                    return None;
                }
                let rest = rest.trim_matches([' ', '\t']);
                if out.contains_key(&key) {
                    return None;
                }
                last_list = None;
                if rest.is_empty() {
                    out.insert(key.clone(), Value::Null);
                    last_list = Some(key);
                    list_indent = None;
                    continue;
                }
                if rest.starts_with('[') {
                    if !rest.ends_with(']') || rest.len() < 2 {
                        return None;
                    }
                    let inner = &rest[1..rest.len() - 1];
                    if item_trim(inner).is_empty() {
                        out.insert(key, Value::Array(Vec::new()));
                        continue;
                    }
                    let mut items = Vec::new();
                    for part in inner.split(',') {
                        match scalar(item_trim(part), true) {
                            Scalar::Value(value) => items.push(value),
                            _ => return None,
                        }
                    }
                    out.insert(key, Value::Array(items));
                    continue;
                }
                match scalar(rest, false) {
                    Scalar::Value(value) => {
                        out.insert(key, value);
                    }
                    _ => return None,
                }
                continue;
            }
            let found = item_line.captures(line)?;
            let list = last_list.clone()?;
            match &list_indent {
                None => list_indent = Some(found[1].to_string()),
                Some(indent) if *indent != found[1] => return None,
                Some(_) => {}
            }
            let Scalar::Value(value) = scalar(found[2].trim_end_matches([' ', '\t']), true) else {
                return None;
            };
            let slot = out.get_mut(&list)?;
            if slot.is_null() {
                *slot = Value::Array(Vec::new());
            }
            slot.as_array_mut()?.push(value);
        }
        Some(out)
    }
}

#[test]
fn quick_reader_model_agrees() {
    let keys = [
        "a", "b", "title", "my key", "a-b", "_x", "k2", "Status", "null", "Null", "true", "x y",
        "a\tb", "a ", "1a", "-a", "é", "a:b", "a#", "", " ", "A_9",
    ];
    let vals = [
        "x",
        "hello world",
        "1",
        "-1",
        "+1",
        "1.5",
        "1e3",
        "-2.5e-3",
        ".5",
        "5.",
        "0x1f",
        "0o7",
        "0b1",
        "1_000",
        "007",
        ".inf",
        "-.inf",
        "+.INF",
        "null",
        "Null",
        "~",
        "~x",
        "true",
        "False",
        "yes",
        "2026-01-02",
        "v1.2.3",
        "a/b",
        "C++",
        "Ursula K. Le Guin",
        "-",
        "+",
        "--",
        "-x",
        "- x",
        "a,b",
        "a b",
        "a\tb",
        "a:b",
        "a #b",
        "a#b",
        "\"q\"",
        "'q'",
        "@x",
        "[x]",
        "[x, y]",
        "[ x , y ]",
        "[]",
        "[ ]",
        "[,]",
        "[x,]",
        "[,x]",
        "[x,,y]",
        "[1, true, null, ~]",
        "[[x]]",
        "[{a: 1}]",
        "[x",
        "x]",
        "[x] y",
        "[x]#c",
        "[\u{a0}x]",
        "[x\u{a0}]",
        "[\u{feff}x]",
        "[\u{b}x]",
        "[\u{2028}x]",
        "{a: 1}",
        "|",
        "é",
        "1 2",
        "x ",
        " x",
        "x\u{a0}",
        "x\r",
        "1e",
        "e1",
        "a_b",
        "A-B",
        ".",
        "...",
        "---",
        "[a b, c d]",
        "[~]",
        "[null]",
        "1e400",
        "12345678901234567890",
    ];
    let items = [
        "x", "y z", "1", "-1", "true", "null", "~", "", "-", "- x", "a: b", "a#b", "\"q\"", "[x]",
        "0x1", ".5", "é", "x # c", "a/b", "C++", "x\t", "\tx",
    ];
    let indents = ["", "", "", " ", "  ", "   ", "    ", "\t", " \t"];
    let mut state: u32 = 1;
    let mut random = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(state) / 4_294_967_296.0
    };
    let pick = |from: &[&'static str], random: &mut dyn FnMut() -> f64| {
        from[(random() * from.len() as f64) as usize]
    };
    let mut texts: Vec<String> = Vec::new();
    for _ in 0..16_000 {
        let mut text = String::new();
        let lines = (random() * 5.0) as usize;
        for at in 0..lines {
            let r = random();
            if r < 0.55 {
                let colon = pick(
                    &[":", ":", ":", ": ", ": ", ":  ", ":\t", " :", ":  \t"],
                    &mut random,
                );
                text += &format!(
                    "{}{colon}{}",
                    pick(&keys, &mut random),
                    pick(&vals, &mut random)
                );
            } else if r < 0.65 {
                text += &format!("{}:", pick(&keys, &mut random));
            } else if r < 0.88 {
                let dash = pick(&["-", "-", "- ", "-  ", "-\t"], &mut random);
                text += &format!(
                    "{}{dash}{}",
                    pick(&indents, &mut random),
                    pick(&items, &mut random)
                );
            } else if r < 0.93 {
                text += pick(
                    &[
                        "", " ", "\t", "\u{a0}", "\u{2028}", "   ", "\u{feff}", "\u{b}",
                    ],
                    &mut random,
                );
            } else if r < 0.96 {
                text += pick(&["# c", "#", " # c"], &mut random);
            } else {
                text += &format!(
                    "{}{}: {}",
                    pick(&indents, &mut random),
                    pick(&keys, &mut random),
                    pick(&vals, &mut random)
                );
            }
            if at + 1 < lines || random() < 0.4 {
                let r = random();
                text += if r < 0.92 {
                    "\n"
                } else if r < 0.95 {
                    "\r\n"
                } else if r < 0.97 {
                    "\r"
                } else {
                    "\n\n"
                };
            }
        }
        texts.push(text);
    }
    // Mutations: one or two characters inserted, replaced or deleted.
    let pool = [
        "a", "Z", "_", "-", "+", ".", ",", "/", " ", "\t", "\n", "\r", ":", "#", "[", "]", "\"",
        "'", "~", "0", "9", "x", "\u{a0}", "\u{2028}", "\u{feff}", "\u{b}", "\u{85}", "é", "\0",
        "|", ">", "&", "*", "!", "@", "%", "?", "{", "}",
    ];
    for index in 0..4_000 {
        let mut chars: Vec<char> = texts[index * 3].chars().collect();
        for _ in 0..=((random() * 2.0) as usize) {
            let at = (random() * (chars.len() + 1) as f64) as usize;
            let c = pick(&pool, &mut random).chars().next().unwrap();
            match (random() * 3.0) as usize {
                0 => chars.insert(at.min(chars.len()), c),
                1 if at < chars.len() => chars[at] = c,
                _ if at < chars.len() => {
                    chars.remove(at);
                }
                _ => {}
            }
        }
        texts.push(chars.into_iter().collect());
    }
    let mut answered = 0;
    for text in &texts {
        let (got, model) = (parse_simple(text), model::simple(text));
        assert_eq!(
            got.as_ref().map(|map| serde_json::to_string(map).unwrap()),
            model
                .as_ref()
                .map(|map| serde_json::to_string(map).unwrap()),
            "{text:?}"
        );
        answered += usize::from(got.is_some());
    }
    assert!(answered > 1_000, "{answered} answered of {}", texts.len());
}

#[test]
fn read_mapping_results_table() {
    let mut count = 0;
    for row in reads() {
        let ordered = row.get("ordered").is_some();
        expect_outcome(
            row["text"].as_str().unwrap(),
            row["full"].as_str().unwrap(),
            ordered,
            row["label"].as_str().unwrap_or(""),
        );
        count += 1;
    }
    assert!(count > 1_200, "{count} cases");
    // RM-3 and RM-4: what the document may be.
    for empty in [
        "",
        "   \n",
        "# c\n# d",
        "~",
        "null",
        "---",
        "--- ~",
        "...",
        "%YAML 1.2\n---",
        "!!null x",
        ".nan",
        "1e400",
        "!!int abc",
    ] {
        assert_eq!(read_mapping(empty), Ok(Map::new()), "{empty:?}");
    }
    for scalar_root in [
        "hello", "\"x\"", "12", "true", "\"\"", "!!str x", "- a", "[]", "a\nb", "|\n x",
    ] {
        assert_eq!(
            read_mapping(scalar_root),
            Err(NOT_MAPPING.to_string()),
            "{scalar_root:?}"
        );
    }
}

#[test]
fn read_mapping_error_texts_and_positions() {
    let errors: Vec<Value> = reads()
        .into_iter()
        .filter(|row| row["full"].as_str().unwrap().starts_with("{\"err\""))
        .collect();
    assert!(errors.len() >= 80, "{} error rows", errors.len());
    for row in &errors {
        let text = row["text"].as_str().unwrap();
        let expected: Value = serde_json::from_str(row["full"].as_str().unwrap()).unwrap();
        let message = read_mapping(text).expect_err("an error");
        assert_eq!(
            message,
            format!("{PREFIX}{}", expected["err"].as_str().unwrap()),
            "{text:?}"
        );
    }
    // Positions count characters of the text the parser sees: a dropped mark shifts them.
    assert_eq!(
        read_mapping("a: [x"),
        Err(format!(
            "{PREFIX}while parsing a flow sequence, expected ',' or ']' at byte 5 line 2 column 1"
        ))
    );
    assert_eq!(
        read_mapping("\u{feff}a: [x"),
        Err(format!(
            "{PREFIX}while parsing a flow sequence, expected ',' or ']' at byte 5 line 2 column 1"
        ))
    );
    assert_eq!(
        read_mapping("a: 'x"),
        Err(format!(
            "{PREFIX}while scanning a quoted scalar, found unexpected end of stream at byte 3 line 1 column 4"
        ))
    );
    assert_eq!(
        read_mapping("a: b: c"),
        Err(format!(
            "{PREFIX}mapping values are not allowed in this context at byte 4 line 1 column 5"
        ))
    );
    assert_eq!(
        read_mapping("a: x\0y"),
        Err(format!(
            "{PREFIX}found unprintable character at byte 4 line 1 column 5"
        ))
    );
    assert_eq!(
        read_mapping("a: 1\n---\nb: 2"),
        Err(format!("{PREFIX}source contains multiple documents"))
    );
}

/// The lines before the mark in `q_bomfuzz.mjs`.
const PREFIX_LINES: [(&str, &str); 24] = [
    ("blank", ""),
    ("spaces", "  "),
    ("tab", "\t"),
    ("comment", "# c"),
    ("icomment", "  # c"),
    ("yaml", "%YAML 1.2"),
    ("tag", "%TAG !e! tag:e.com,2000:"),
    ("dashes", "---"),
    ("dashesText", "--- x"),
    ("dots", "..."),
    ("cr", "\r"),
    ("bomblank", "\u{feff}"),
    ("bomcomment", "\u{feff}# c"),
    ("bom2", "\u{feff}\u{feff}"),
    ("key", "z: 1"),
    ("flowopen", "z: ["),
    ("quoteopen", "z: \""),
    ("bar", "z: |"),
    ("anchorLine", "&x"),
    ("tagLine", "!!map"),
    ("seqitem", "- x"),
    ("nbsp", "\u{a0}"),
    ("nbspcomment", "\u{a0}# c"),
    ("cmtcr", "# c\r"),
];

#[test]
fn read_mapping_bom_prefix_rule() {
    let categories: Value = serde_json::from_str(include_str!("data/parser/bomfuzz.json")).unwrap();
    let listed = |name: &str| -> Vec<String> {
        categories[name]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry.as_str().unwrap().to_string())
            .collect()
    };
    let (dropped, kept, errors) = (listed("dropped"), listed("kept"), listed("ERR"));
    let mut sequences: Vec<Vec<&str>> = vec![Vec::new()];
    for (first, _) in PREFIX_LINES {
        sequences.push(vec![first]);
        for (second, _) in PREFIX_LINES {
            sequences.push(vec![first, second]);
        }
    }
    assert_eq!(sequences.len(), dropped.len() + kept.len() + errors.len());
    for sequence in sequences {
        let name = if sequence.is_empty() {
            "(none)".to_string()
        } else {
            sequence.join(" , ")
        };
        let lines: Vec<&str> = sequence
            .iter()
            .map(|name| {
                PREFIX_LINES
                    .iter()
                    .find(|(known, _)| known == name)
                    .unwrap()
                    .1
            })
            .collect();
        let text = format!(
            "{}\u{feff}a: 1",
            lines
                .iter()
                .map(|line| format!("{line}\n"))
                .collect::<String>()
        );
        let category = match read_mapping(&text) {
            Ok(map) if map.contains_key("a") => "dropped",
            Ok(map) if map.contains_key("\u{feff}a") => "kept",
            Ok(_) => "other",
            Err(_) => "ERR",
        };
        let expected = if dropped.contains(&name) {
            "dropped"
        } else if kept.contains(&name) {
            "kept"
        } else {
            assert!(errors.contains(&name), "{name} is in no category");
            "ERR"
        };
        assert_eq!(category, expected, "{name}: {text:?}");
    }
    for row in rows(include_str!("data/parser/rawcmp.jsonl")) {
        expect_outcome(
            row["text"].as_str().unwrap(),
            row["basa"].as_str().unwrap(),
            false,
            row["label"].as_str().unwrap(),
        );
    }
}

/// The classification of `q_insert.mjs`: what the reader made of a text with one character
/// inserted, compared with the text without it.
fn classify_insertion(text: &str, base: &Value) -> String {
    match outcome(text) {
        Value::Object(result) if result.contains_key("err") => {
            let message = result["err"].as_str().unwrap();
            format!("basa-ERR:{}", message.chars().take(40).collect::<String>())
        }
        result if same(&result, base, true) => "basa-same".to_string(),
        result => {
            let (now, was) = (
                result["ok"].as_object().cloned().unwrap_or_default(),
                base["ok"].as_object().cloned().unwrap_or_default(),
            );
            let mut diffs: Vec<String> = Vec::new();
            // The keys of the new map come first, then the keys only the old map had.
            let mut names: Vec<&String> = now.keys().collect();
            names.extend(was.keys().filter(|key| !now.contains_key(*key)));
            for key in names {
                if now.get(key) != was.get(key) {
                    diffs.push(match now.get(key) {
                        Some(value) => {
                            serde_json::to_string(&json!({ key.as_str(): value })).unwrap()
                        }
                        None => format!("lost:{key}"),
                    });
                }
            }
            for key in now.keys().filter(|key| !was.contains_key(*key)) {
                diffs.push(format!("newkey:{}", serde_json::to_string(key).unwrap()));
            }
            format!(
                "basa-CHANGED {}",
                diffs.join(" ").chars().take(80).collect::<String>()
            )
        }
    }
}

#[test]
fn read_mapping_bom_and_lone_cr_are_content() {
    let lf = "# top\na: v1 # cm\n\"q\": 'sq'\nb: |\n  lit\nc: >\n  fold\nd: [x, y]\ne: {k: v}\nf:\n  - i1\n  - i2\n";
    let crlf = lf.replace('\n', "\r\n");
    let table = rows(include_str!("data/parser/insert.jsonl"));
    assert!(table.len() > 350);
    for row in table {
        let template = if row["template"] == "crlf" {
            &crlf
        } else {
            &lf.to_string()
        };
        let character = row["char"].as_str().unwrap();
        let position = row["pos"].as_u64().unwrap() as usize;
        let text = format!(
            "{}{character}{}",
            &template[..position],
            &template[position..]
        );
        let base = outcome(template);
        assert_eq!(
            classify_insertion(&text, &base),
            row["basa"].as_str().unwrap(),
            "{character:?} at {position}: {text:?}"
        );
    }
}

fn private_use(skip: usize) -> String {
    ('\u{e000}'..='\u{f8ff}')
        .take(0xF8FF - 0xE000 + 1 - skip)
        .collect()
}

#[test]
fn read_mapping_stand_in_exhaustion() {
    let exhausted = Err(format!("{PREFIX}no free character to hide U+FEFF or CR"));
    let value = |text: &str| read_mapping(text).map(|map| map["a"].clone());
    // All 6,400 characters taken.
    assert!(read_mapping(&format!("a: {}", private_use(0))).is_ok());
    assert_eq!(
        read_mapping(&format!("a: x\ry # {}", private_use(0))).map(|_| ()),
        exhausted.clone().map(|(): ()| ())
    );
    assert_eq!(
        read_mapping(&format!("a: x\u{feff}y # {}", private_use(0))).map(|_| ()),
        exhausted.clone().map(|(): ()| ())
    );
    assert_eq!(
        read_mapping(&format!("a:\tb\n# {}", private_use(0))).map(|map| map["a"].clone()),
        Ok(json!("b"))
    );
    assert_eq!(
        read_mapping(&format!("a: x\ry\u{feff}\n# {}", private_use(1))).map(|_| ()),
        exhausted.clone().map(|(): ()| ())
    );
    // One free character is enough for one kind, two are needed for both.
    assert_eq!(
        value(&format!("a: x\ry # {}", private_use(1))),
        Ok(json!("x\ry"))
    );
    assert_eq!(
        value(&format!("a: x\u{feff}y # {}", private_use(1))),
        Ok(json!("x\u{feff}y"))
    );
    assert_eq!(
        value(&format!("a: x\ry\u{feff}z # {}", private_use(2))),
        Ok(json!("x\ry\u{feff}z"))
    );
    assert_eq!(
        read_mapping(&format!("a: x\ry\u{feff}z # {}", private_use(1))).map(|_| ()),
        exhausted.map(|(): ()| ())
    );
    // Only a CRLF needs nothing, and private-use characters of other planes do not matter.
    assert_eq!(
        value(&format!("a: x\r\n# {}", private_use(0))),
        Ok(json!("x"))
    );
    let astral: String = ('\u{f0000}'..='\u{ffffd}').collect();
    assert_eq!(value(&format!("a: x\ry # {astral}")), Ok(json!("x\ry")));
    // Real private-use characters in values come back unchanged.
    assert_eq!(value("a: \u{e000}\u{f8ff}"), Ok(json!("\u{e000}\u{f8ff}")));
    assert_eq!(value("a: \u{e000}\r"), Ok(json!("\u{e000}\r")));
}

#[test]
fn read_mapping_tab_after_colon() {
    let mut tab_rows = 0;
    for row in reads() {
        let text = row["text"].as_str().unwrap();
        if text.contains(":\t") || text.contains(":  \t") {
            tab_rows += 1;
            expect_outcome(
                text,
                row["full"].as_str().unwrap(),
                row.get("ordered").is_some(),
                "tab",
            );
        }
    }
    assert!(tab_rows >= 30, "{tab_rows} rows");
    assert_eq!(
        read_mapping("a:\tb"),
        Ok(serde_json::from_str::<Map<String, Value>>(r#"{"a":"b"}"#).unwrap())
    );
    assert_eq!(
        read_mapping("a:\t- x"),
        Err(format!(
            "{PREFIX}block sequence entries are not allowed in this context at byte 3 line 1 column 4"
        ))
    );
    assert_eq!(read_mapping("a: \"x:\ty\"").unwrap()["a"], json!("x:\ty"));
    assert_eq!(
        read_mapping("a: |\n  x:\ty").unwrap()["a"],
        json!("x:\ty\n")
    );
    assert_eq!(read_mapping("a: x\ty").unwrap()["a"], json!("x\ty"));
    for entries in [1_usize, 129, 500] {
        let text: String = (0..entries).map(|at| format!("k{at}:\tv{at}\n")).collect();
        let started = Instant::now();
        let map = read_mapping(&text).expect("every tab is repaired");
        assert_eq!(map.len(), entries);
        assert_eq!(
            map[&format!("k{}", entries - 1)],
            json!(format!("v{}", entries - 1))
        );
        assert!(
            started.elapsed().as_secs() < 60,
            "{entries} repairs took {:?}",
            started.elapsed()
        );
    }
}

#[test]
fn read_mapping_every_character_is_kept_except_nul() {
    // Each position, and the code points (as hexadecimal ranges) at which the character is
    // syntax of that position instead of content.
    type Build = fn(char) -> (String, Value);
    type Position<'a> = (&'a str, Build, &'a [(u32, u32)]);
    let positions: [Position; 12] = [
        (
            "plain value",
            |c| (format!("a: x{c}y"), json!({"a": format!("x{c}y")})),
            &[(0, 0), (0xA, 0xA)],
        ),
        (
            "plain value start",
            |c| (format!("a: {c}y"), json!({"a": format!("{c}y")})),
            &[
                (0, 0),
                (9, 0xA),
                (0x20, 0x23),
                (0x25, 0x27),
                (0x2A, 0x2A),
                (0x2C, 0x2C),
                (0x3E, 0x3E),
                (0x40, 0x40),
                (0x5B, 0x5B),
                (0x5D, 0x5D),
                (0x60, 0x60),
                (0x7B, 0x7D),
            ],
        ),
        (
            "dq",
            |c| (format!("a: \"x{c}y\""), json!({"a": format!("x{c}y")})),
            &[(0, 0), (0xA, 0xA), (0x22, 0x22), (0x5C, 0x5C)],
        ),
        (
            "sq",
            |c| (format!("a: 'x{c}y'"), json!({"a": format!("x{c}y")})),
            &[(0, 0), (0xA, 0xA), (0x27, 0x27)],
        ),
        (
            "key",
            |c| (format!("x{c}y: 1"), json!({format!("x{c}y"): 1})),
            &[(0, 0), (0xA, 0xA)],
        ),
        (
            "block",
            |c| (format!("a: |\n  x{c}y"), json!({"a": format!("x{c}y\n")})),
            &[(0, 0), (0xA, 0xA)],
        ),
        (
            "flow item",
            |c| (format!("a: [x{c}y]"), json!({"a": [format!("x{c}y")]})),
            &[
                (0, 0),
                (0xA, 0xA),
                (0x2C, 0x2C),
                (0x5B, 0x5B),
                (0x5D, 0x5D),
                (0x7B, 0x7B),
                (0x7D, 0x7D),
            ],
        ),
        (
            "comment",
            |c| (format!("a: 1 # x{c}y"), json!({"a": 1})),
            &[(0, 0), (0xA, 0xA)],
        ),
        (
            "tab-colon plain",
            |c| (format!("a:\tx{c}y"), json!({"a": format!("x{c}y")})),
            &[(0, 0), (0xA, 0xA)],
        ),
        (
            "tab-colon dq",
            |c| (format!("a:\t\"x{c}y\""), json!({"a": format!("x{c}y")})),
            &[(0, 0), (0xA, 0xA), (0x22, 0x22), (0x5C, 0x5C)],
        ),
        (
            "tab-colon later",
            |c| {
                (
                    format!("a:\tb\nc: x{c}y"),
                    json!({"a": "b", "c": format!("x{c}y")}),
                )
            },
            &[(0, 0), (0xA, 0xA)],
        ),
        (
            "dq escape neighbour",
            |c| (format!("a: \"\\t{c}\""), json!({"a": format!("\t{c}")})),
            &[(0, 0), (0xA, 0xA), (0x22, 0x22), (0x5C, 0x5C)],
        ),
    ];
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut sample: Vec<u32> = (0..0x180).collect();
    sample.extend([
        0x2028,
        0x2029,
        0x85,
        0xA0,
        0xFEFF,
        0xFFFE,
        0xFFFF,
        0xFDD0,
        0xE000,
        0xF8FF,
        0x1F600,
        0x0010_FFFF,
        0x10000,
        0x7F,
        0x9F,
        0x1680,
        0x3000,
        0x200B,
    ]);
    for _ in 0..1_500 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let code = (state % 0x11_0000) as u32;
        if char::from_u32(code).is_some() {
            sample.push(code);
        }
    }
    for (label, build, special) in positions {
        for code in &sample {
            let Some(c) = char::from_u32(*code) else {
                continue;
            };
            let (text, expected) = build(c);
            let is_syntax = special
                .iter()
                .any(|(from, to)| (*from..=*to).contains(code));
            let got = read_mapping(&text);
            let carried = got
                .as_ref()
                .is_ok_and(|map| same(&Value::Object(map.clone()), &expected, true));
            if is_syntax {
                assert!(!carried, "{label}: U+{code:04X} is syntax here: {text:?}");
            } else {
                assert!(
                    carried,
                    "{label}: U+{code:04X} is content: {text:?} gave {got:?}"
                );
            }
        }
    }
}

#[test]
fn read_mapping_depth_and_alias_limits() {
    let syntax = |message: &str| Err(format!("{PREFIX}{message}"));
    // Nested block mappings: the root counts as the first level.
    let blocks = |levels: usize| -> String {
        let mut text = String::new();
        for level in 0..levels - 1 {
            text += &format!("{}k:\n", " ".repeat(level));
        }
        text + &format!("{}k: 1", " ".repeat(levels - 1))
    };
    assert!(read_mapping(&blocks(128)).is_ok());
    assert_eq!(
        read_mapping(&blocks(129)),
        syntax("collections nested too deeply")
    );
    // Flow collections under a key, and a root sequence of flow sequences.
    let flow = |levels: usize| format!("a: {}{}", "[".repeat(levels), "]".repeat(levels));
    assert!(read_mapping(&flow(127)).is_ok());
    assert_eq!(
        read_mapping(&flow(128)),
        syntax("collections nested too deeply")
    );
    assert_eq!(
        read_mapping(&format!("{}{}", "[".repeat(128), "]".repeat(128))),
        Err(NOT_MAPPING.to_string())
    );
    assert_eq!(
        read_mapping(&format!("{}{}", "[".repeat(129), "]".repeat(129))),
        syntax("collections nested too deeply")
    );
    // At most 100 aliases.
    let aliases = |count: usize| {
        format!(
            "a: &a 1\n{}",
            (0..count)
                .map(|at| format!("k{at}: *a\n"))
                .collect::<String>()
        )
    };
    assert_eq!(read_mapping(&aliases(100)).unwrap().len(), 101);
    assert_eq!(read_mapping(&aliases(101)), syntax("excessive alias count"));
    // An alias to an anchor that is still open.
    for open in ["a: &x [*x]", "a: &x {k: *x}", "a: &x\n  b: *x"] {
        assert_eq!(read_mapping(open), syntax("unresolved alias"), "{open:?}");
    }
    // The implicit key is at most 1,024 characters.
    let long_key = |length: usize| format!("{}: 1", "x".repeat(length));
    assert!(read_mapping(&long_key(1024)).is_ok());
    assert_eq!(
        read_mapping(&long_key(1025)),
        syntax("mapping values are not allowed in this context at byte 1025 line 1 column 1026")
    );
    assert!(read_mapping(&format!("\"{}\": 1", "x".repeat(1022))).is_ok());
    assert!(read_mapping(&format!("\"{}\": 1", "x".repeat(1023))).is_err());
    assert!(read_mapping(&format!("{{{}: 1}}", "x".repeat(3000))).is_ok());
    // No limit on sizes.
    let big = format!("a: {}", "x".repeat(2_000_000));
    assert_eq!(
        read_mapping(&big).unwrap()["a"].as_str().unwrap().len(),
        2_000_000
    );
    let many: String = (0..20_000).map(|at| format!("k{at}: {at}\n")).collect();
    assert_eq!(read_mapping(&many).unwrap().len(), 20_000);
}

#[test]
fn read_mapping_alias_and_anchor_rules() {
    let value = |text: &str| read_mapping(text).map(Value::Object);
    assert_eq!(
        value("a: &x 1\nb: &x 2\nc: *x"),
        Ok(json!({"a": 1, "b": 2, "c": 2}))
    );
    assert_eq!(
        value("a: &x [1, 2]\nb: *x"),
        Ok(json!({"a": [1, 2], "b": [1, 2]}))
    );
    assert_eq!(value("&k a: 1\n*k : 2"), Ok(json!({"a": 2})));
    for collection_key in [
        "? [a]\n: 1",
        "[a]: 1",
        "{a: 1}: 1",
        "? - a\n: 1",
        "? {}\n: 1",
        "? []\n: 1",
        "a: &x [1]\n*x : v",
    ] {
        assert_eq!(
            read_mapping(collection_key),
            Err(format!("{PREFIX}collection used as a key")),
            "{collection_key:?}"
        );
    }
    // Which error is found first, by the position of the node that raises it.
    assert_eq!(
        read_mapping("z: &x [*x]\n? [a]\n: 1"),
        Err(format!("{PREFIX}unresolved alias"))
    );
    assert_eq!(
        read_mapping("? [a]\n: 1\nz: &x [*x]"),
        Err(format!("{PREFIX}collection used as a key"))
    );
    assert_eq!(
        read_mapping("a: 1\n---\nb: ["),
        Err(format!("{PREFIX}source contains multiple documents"))
    );
    assert!(
        read_mapping("a: [\n---\nb: 1")
            .unwrap_err()
            .starts_with(&format!("{PREFIX}while parsing"))
    );
}

#[test]
fn read_mapping_tag_matrix() {
    let table = rows(include_str!("data/parser/tagmatrix.jsonl"));
    assert_eq!(table.len(), 1365);
    for row in table {
        let text = row["text"].as_str().unwrap();
        let expected = row["result"].as_str().unwrap();
        match read_mapping(text) {
            Ok(map) => {
                let value = &map["k"];
                let expected: Value = serde_json::from_str(expected)
                    .unwrap_or_else(|_| panic!("{text:?}: {expected}"));
                assert!(
                    same(value, &expected, true),
                    "{text:?}: got {value}, expected {expected}"
                );
            }
            Err(message) => assert!(expected.starts_with("ERR:"), "{text:?}: {message}"),
        }
    }
}

#[test]
fn read_mapping_key_conversion_and_order() {
    let keys = |text: &str| {
        read_mapping(text)
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(keys("10: a\n2: b\n1: c"), ["10", "2", "1"]);
    assert_eq!(keys("b: 1\na: 2\nb: 3"), ["b", "a"]);
    assert_eq!(keys("1: a\n\"1\": b\n1.0: c\n0x1: d\n01: e"), ["1"]);
    assert_eq!(keys("~: a\nb: 1\nnull: c"), ["", "b"]);
    let converted: [(&str, &str); 14] = [
        ("null: v", ""),
        ("True: v", "true"),
        ("01: v", "1"),
        ("-0: v", "0"),
        (".5: v", "0.5"),
        ("1e3: v", "1000"),
        ("1e21: v", "1e+21"),
        ("1e-7: v", "1e-7"),
        ("0x10: v", "16"),
        (".inf: v", "Infinity"),
        ("-.inf: v", "-Infinity"),
        ("123456789012345678901: v", "123456789012345680000"),
        ("\"01\": v", "01"),
        ("!!int abc: v", "NaN"),
    ];
    for (text, key) in converted {
        assert_eq!(keys(text), [key], "{text:?}");
    }
}

#[test]
fn read_mapping_never_panics() {
    let corpus: Vec<String> = reads()
        .iter()
        .map(|row| row["text"].as_str().unwrap().to_string())
        .filter(|text| text.len() < 400)
        .collect();
    let pool: Vec<char> = "\r\n\t :-?#[]{}!&*|>'\"%@`,\u{feff}\u{0}\u{a0}\u{2028}aZ9é~"
        .chars()
        .collect();
    let mut state: u64 = 0x1234_5678_9abc_def1;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..30_000 {
        let mut chars: Vec<char> = corpus[(next() % corpus.len() as u64) as usize]
            .chars()
            .collect();
        for _ in 0..=(next() % 4) {
            let at = (next() % (chars.len() as u64 + 1)) as usize;
            let c = pool[(next() % pool.len() as u64) as usize];
            match next() % 3 {
                0 => chars.insert(at, c),
                1 if at < chars.len() => chars[at] = c,
                _ if at < chars.len() => {
                    chars.remove(at);
                }
                _ => {}
            }
        }
        let text: String = chars.into_iter().collect();
        let _ = read_mapping(&text);
        let _ = parse_simple(&text);
        let _ = split_frontmatter(&framed(&text));
    }
}

#[test]
fn frontmatter_numbers_through_join() {
    // EM-5 and PD-3: numbers are written as JavaScript writes them, negative zero as `-0`.
    let numbers: [(&str, &str); 9] = [
        ("1", "1"),
        ("3.0", "3"),
        ("-0.0", "-0"),
        ("1e21", "1e+21"),
        ("1e-7", "1e-7"),
        ("0.000001", "0.000001"),
        ("12345678901234567890", "12345678901234567000"),
        ("0.30000000000000004", "0.30000000000000004"),
        ("1243288220110277.25", "1243288220110277.3"),
    ];
    for (input, text) in numbers {
        let map: Map<String, Value> = serde_json::from_str(&format!("{{\"k\":{input}}}")).unwrap();
        assert_eq!(
            join_frontmatter(&map, ""),
            format!("---\nk: {text}\n---\n"),
            "{input}"
        );
    }
}
