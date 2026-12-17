//! The frontmatter of a page file: locating the block, splitting it from the body, reading its
//! data, joining it again, and the key tables and tag rules that apply to it.

use std::ops::Range;

use serde_json::{Map, Value};

pub(crate) mod emit;
mod jsnum;
mod parse;
mod scalar;
mod simple;
#[cfg(test)]
mod tests;

pub(crate) use jsnum::js_number_to_string;
pub(crate) use parse::{TAB_AFTER_COLON, blank_the_tabs};

/// Keys the application reads into page fields; they are not part of `extra`.
pub const MANAGED_KEYS: &[&str] = &["title", "icon", "kind", "tags", "tag", "database", "cover"];
/// Keys the application stores for itself.
pub const BASA_KEYS: &[&str] = &["id", "order", "favorite", "hideTasks"];

const MAX_EXTRA_ENTRIES: usize = 200;
const MAX_EXTRA_KEY_UNITS: usize = 200;
const MAX_EXTRA_LIST_ITEMS: usize = 1000;
const MAX_EXTRA_DEPTH: usize = 8;
const MAX_TAG_CHARS: usize = 100;

/// The key of `data` that `name` designates: the same spelling if there is one, else the first
/// key that differs only in case.
pub fn find_key<'a>(data: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    if let Some((key, _)) = data.get_key_value(name) {
        return Some(key.as_str());
    }
    let lowered = name.to_lowercase();
    data.keys()
        .map(String::as_str)
        .find(|key| key.to_lowercase() == lowered)
}

/// The tags a `tags:` value holds. A list takes its string items one by one; a string is split
/// on commas and white space. Anything else gives no tags. Repeats are dropped.
pub fn read_tags(value: &Value) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    let mut keep = |candidate: &str| {
        if let Some(tag) = normalize_tag(candidate)
            && !tags.contains(&tag)
        {
            tags.push(tag);
        }
    };
    match value {
        Value::Array(items) => items.iter().filter_map(Value::as_str).for_each(&mut keep),
        Value::String(text) => text
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|piece| !piece.is_empty())
            .for_each(&mut keep),
        _ => {}
    }
    tags
}

/// A tag without its leading `#`, or `None` when it is not a valid tag: one to a hundred
/// letters, digits, `_`, `-` or `/`, and not only ASCII digits.
pub fn normalize_tag(tag: &str) -> Option<String> {
    let trimmed = tag.trim();
    let name = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let count = name.chars().count();
    let valid = (1..=MAX_TAG_CHARS).contains(&count)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
        && !name.chars().all(|c| c.is_ascii_digit());
    valid.then(|| name.to_string())
}

/// The unmanaged part of a page's data: keys the application does not own, bounded in number,
/// key length, list length and nesting depth.
pub fn normalize_extra(raw: &Value) -> Map<String, Value> {
    let mut extra = Map::new();
    let Value::Object(entries) = raw else {
        return extra;
    };
    for (key, value) in entries {
        if extra.len() >= MAX_EXTRA_ENTRIES {
            break;
        }
        let padded = key.chars().next().is_some_and(simple::is_js_space)
            || key.chars().next_back().is_some_and(simple::is_js_space);
        if key.is_empty()
            || padded
            || key.encode_utf16().count() > MAX_EXTRA_KEY_UNITS
            || MANAGED_KEYS.contains(&key.as_str())
            || BASA_KEYS.contains(&key.as_str())
        {
            continue;
        }
        if let Some(clean) = clean_extra(value, 0) {
            extra.insert(key.clone(), clean);
        }
    }
    extra
}

/// A value of `extra` with the containers that nest too deep removed.
fn clean_extra(value: &Value, depth: usize) -> Option<Value> {
    match value {
        Value::Array(items) => {
            if depth >= MAX_EXTRA_DEPTH {
                return None;
            }
            let kept = items
                .iter()
                .filter_map(|item| clean_extra(item, depth + 1))
                .take(MAX_EXTRA_LIST_ITEMS);
            Some(Value::Array(kept.collect()))
        }
        Value::Object(map) => {
            if depth >= MAX_EXTRA_DEPTH {
                return None;
            }
            let kept = map
                .iter()
                .filter_map(|(key, item)| Some((key.clone(), clean_extra(item, depth + 1)?)));
            Some(Value::Object(kept.collect()))
        }
        scalar => Some(scalar.clone()),
    }
}

/// The quick reader: the whole map when the text is in a small ASCII grammar, else `None`.
pub fn parse_simple(yaml: &str) -> Option<Map<String, Value>> {
    simple::parse_simple(yaml)
}

/// The full reader. The error text is the message shown to the user.
pub fn read_mapping(yaml: &str) -> Result<Map<String, Value>, String> {
    parse::read_mapping(yaml).map_err(|error| match error {
        parse::ReadError::NotMapping => {
            "The properties at the top of the file are not a list of keys.".to_string()
        }
        parse::ReadError::Syntax(message) => {
            format!("The properties at the top of the file could not be read: {message}")
        }
    })
}

/// The full reader for the settings inside a block such as `chart`; the error text names the block, not the file.
pub(crate) fn read_block_mapping(yaml: &str) -> Result<Map<String, Value>, String> {
    parse::read_mapping(yaml).map_err(|error| match error {
        parse::ReadError::NotMapping => {
            "The block's settings are not a list of `key: value` lines.".to_string()
        }
        parse::ReadError::Syntax(message) => {
            format!("The block's settings could not be read: {message}")
        }
    })
}

/// Where the frontmatter block of a file lies, in bytes.
pub(crate) struct Block {
    /// The first byte of the opener line (after a byte order mark).
    pub(crate) start: usize,
    /// First byte after the opener line, terminator included.
    pub(crate) interior: usize,
    /// First byte of the closer line.
    pub(crate) closer: usize,
    /// First byte after the closer line, terminator included.
    pub(crate) end: usize,
}

/// The text of a key written as a plain scalar or as a quoted one, as the reader reads it.
pub(crate) fn scalar_key_text(text: &str, plain: bool) -> String {
    if plain {
        parse::key_text(scalar::resolve_plain(text))
    } else {
        text.to_string()
    }
}

/// True when a plain scalar with this text reads as null.
pub(crate) fn plain_reads_as_null(text: &str) -> bool {
    scalar::resolve_plain(text) == scalar::Plain::Null
}

fn is_blank(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// The end of the line that starts at `at`: the index of its line feed (or the end of the
/// bytes) and the index after its terminator.
fn line_bounds(bytes: &[u8], at: usize) -> (usize, usize) {
    match bytes[at..].iter().position(|byte| *byte == b'\n') {
        Some(offset) => (at + offset, at + offset + 1),
        None => (bytes.len(), bytes.len()),
    }
}

pub(crate) fn find_block(bytes: &[u8]) -> Option<Block> {
    let start = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let rest = bytes.get(start..)?;
    let after_dashes = rest.strip_prefix(b"---")?;
    let blanks = after_dashes
        .iter()
        .take_while(|byte| is_blank(**byte))
        .count();
    let terminator = &after_dashes[blanks..];
    let opener_length = if terminator.starts_with(b"\n") {
        3 + blanks + 1
    } else if terminator.starts_with(b"\r\n") {
        3 + blanks + 2
    } else {
        return None;
    };
    let interior = start + opener_length;
    let mut at = interior;
    while at < bytes.len() {
        let (line_end, next) = line_bounds(bytes, at);
        let mut line = &bytes[at..line_end];
        if line_end < bytes.len() {
            line = line.strip_suffix(b"\r").unwrap_or(line);
        }
        if let Some(tail) = line
            .strip_prefix(b"---")
            .or_else(|| line.strip_prefix(b"..."))
            && tail.iter().all(|byte| is_blank(*byte))
        {
            return Some(Block {
                start,
                interior,
                closer: at,
                end: next,
            });
        }
        at = next;
    }
    None
}

/// The byte range of the frontmatter block, opener line through closer line terminator, or
/// `None`. A leading byte order mark is skipped and is not in the range.
pub fn split_frontmatter_bytes(bytes: &[u8]) -> Option<Range<usize>> {
    find_block(bytes).map(|block| block.start..block.end)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SplitFile {
    pub data: Option<Map<String, Value>>,
    pub head: String,
    pub yaml: String,
    pub body: String,
    pub error: Option<String>,
}

/// Splits a page file into its frontmatter and its body and reads the frontmatter.
pub fn split_frontmatter(text: &str) -> SplitFile {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(block) = find_block(text.as_bytes()) else {
        return SplitFile {
            data: None,
            head: String::new(),
            yaml: String::new(),
            body: text.to_string(),
            error: None,
        };
    };
    let mut yaml = &text[block.interior..block.closer];
    if let Some(without_break) = yaml.strip_suffix('\n') {
        yaml = without_break.strip_suffix('\r').unwrap_or(without_break);
    }
    let (data, error) = if yaml.chars().all(simple::is_js_space) {
        (Some(Map::new()), None)
    } else if let Some(map) = simple::parse_simple(yaml) {
        (Some(map), None)
    } else {
        match read_mapping(yaml) {
            Ok(map) => (Some(map), None),
            Err(message) => (None, Some(message)),
        }
    };
    SplitFile {
        data,
        head: text[block.start..block.end].to_string(),
        yaml: yaml.to_string(),
        body: text[block.end..].to_string(),
        error,
    }
}

/// A frontmatter block followed by the body; the body alone when there is no data.
pub fn join_frontmatter(data: &Map<String, Value>, body: &str) -> String {
    if data.is_empty() {
        return body.to_string();
    }
    format!(
        "---\n{}\n---\n{}",
        emit::mapping_text(data, &|_, _| false),
        body
    )
}
