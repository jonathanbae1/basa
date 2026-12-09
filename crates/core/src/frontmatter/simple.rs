//! The quick reader of frontmatter: an answer for a small ASCII grammar, a refusal for
//! everything else.
//!
//! Where it answers, its map is the data of the page, even where the full reader would read
//! the same text differently; the callers rely on that.

use serde_json::{Map, Value};

use super::scalar::{Plain, resolve_plain};

/// The 25 code points JavaScript's `trim` removes.
pub(super) fn is_js_space(c: char) -> bool {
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

fn all_blank(text: &str) -> bool {
    text.chars().all(is_js_space)
}

fn is_blank_char(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// Trims what `trim` trims, except the four characters that end a line in some editors.
fn trim_item(text: &str) -> &str {
    text.trim_matches(|c| is_js_space(c) && !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
}

fn key_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | ' ' | '-')
}

fn scalar_first(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')
}

fn scalar_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | ',' | '.' | '/' | ' ' | '-')
}

/// What a quick scalar read as: an ordinary value or an empty text.
enum Item {
    Value(Value),
    Empty,
}

/// A plain scalar already trimmed of spaces and tabs. `None` declines.
fn scalar(raw: &str, in_list: bool) -> Option<Item> {
    if raw == "~" && !in_list {
        return Some(Item::Value(Value::Null));
    }
    if raw.is_empty() {
        return Some(Item::Empty);
    }
    let mut chars = raw.chars();
    if !chars.next().is_some_and(scalar_first) || !raw.chars().all(scalar_char) {
        return None;
    }
    if let Some(rest) = raw.strip_prefix('-')
        && rest.starts_with([' ', '\t'])
    {
        return None;
    }
    let digits = raw.strip_prefix(['-', '+']).unwrap_or(raw);
    if digits.starts_with("0x")
        || digits.starts_with("0X")
        || digits.starts_with("0o")
        || digits.starts_with("0O")
    {
        return None;
    }
    if matches!(
        raw,
        "+.inf" | "+.Inf" | "+.INF" | "-.inf" | "-.Inf" | "-.INF"
    ) {
        return Some(Item::Value(Value::String(raw.to_string())));
    }
    let plain = resolve_plain(raw);
    if in_list && plain == Plain::Null {
        return None;
    }
    Some(Item::Value(plain.into_json()))
}

/// `KEY ws* ":" REST`: the key and what follows the colon, or `None` when the line is not a key line.
fn split_key_line(line: &str) -> Option<(&str, &str)> {
    let mut chars = line.char_indices();
    let (_, first) = chars.next()?;
    if !key_start(first) {
        return None;
    }
    let key_end = chars
        .find(|(_, c)| !key_char(*c))
        .map_or(line.len(), |(at, _)| at);
    let after = line[key_end..].trim_start_matches(is_blank_char);
    let rest = after.strip_prefix(':')?;
    Some((line[..key_end].trim_end_matches(' '), rest))
}

/// `INDENT "-" (space|tab)+ ITEM`: the indent and the item, or `None`.
fn split_item_line(line: &str) -> Option<(&str, &str)> {
    let body = line.trim_start_matches(is_blank_char);
    let indent = &line[..line.len() - body.len()];
    let item = body.strip_prefix('-')?;
    let trimmed = item.trim_start_matches(is_blank_char);
    (trimmed.len() < item.len()).then_some((indent, trimmed))
}

/// The inline list `[a, b]`, or `None` when it is outside the grammar.
fn inline_list(rest: &str) -> Option<Value> {
    let inner = rest.strip_prefix('[')?.strip_suffix(']')?;
    if trim_item(inner).is_empty() {
        return Some(Value::Array(Vec::new()));
    }
    let mut items = Vec::new();
    for piece in inner.split(',') {
        match scalar(trim_item(piece), true)? {
            Item::Value(value) => items.push(value),
            Item::Empty => return None,
        }
    }
    Some(Value::Array(items))
}

/// The map of the text when it is in the quick grammar, else `None`.
pub(super) fn parse_simple(yaml: &str) -> Option<Map<String, Value>> {
    let mut map = Map::new();
    if all_blank(yaml) {
        return Some(map);
    }
    // The key a block list may extend, and the indent its items must repeat.
    let mut open_list: Option<String> = None;
    let mut indent: Option<&str> = None;
    for line in yaml.split('\n') {
        if all_blank(line) {
            continue;
        }
        if let Some((key, rest)) = split_key_line(line) {
            if !rest.is_empty() && !rest.starts_with(is_blank_char) {
                return None;
            }
            let rest = rest.trim_matches(is_blank_char);
            if map.contains_key(key) {
                return None;
            }
            open_list = None;
            if rest.is_empty() {
                map.insert(key.to_string(), Value::Null);
                open_list = Some(key.to_string());
                indent = None;
            } else if rest.starts_with('[') {
                map.insert(key.to_string(), inline_list(rest)?);
            } else {
                match scalar(rest, false)? {
                    Item::Value(value) => map.insert(key.to_string(), value),
                    Item::Empty => return None,
                };
            }
            continue;
        }
        let (line_indent, item) = split_item_line(line)?;
        let key = open_list.as_ref()?;
        match indent {
            None => indent = Some(line_indent),
            Some(first) if first != line_indent => return None,
            Some(_) => {}
        }
        let Item::Value(value) = scalar(item.trim_end_matches(is_blank_char), true)? else {
            return None;
        };
        let slot = map.get_mut(key)?;
        match slot {
            Value::Array(items) => items.push(value),
            _ => *slot = Value::Array(vec![value]),
        }
    }
    Some(map)
}
