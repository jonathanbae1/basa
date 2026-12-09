//! The YAML writer: JSON values as the text the npm package `yaml` writes for them with
//! `lineWidth: 0` and plain default types.
//!
//! It is not a general emitter. It reproduces one library's output for the value kinds a
//! frontmatter holds: two-space indentation, block collections, plain scalars wherever a plain
//! scalar reads back as the same string, double quotes otherwise, and literal block scalars for
//! text with line breaks. Every function here returns text with `\n` line breaks.

use serde_json::{Map, Value};

use super::jsnum::js_number_to_string;
use super::scalar::{is_float, is_float_exp, is_int_hex, is_int_oct, plain_reads_as_non_string};

const STEP: &str = "  ";

/// A text at or above this many characters, as JSON, is folded over several lines when it is
/// written in double quotes.
const MIN_MULTI_LINE_JSON: usize = 40;

/// The style a string asks for: `Auto` lets the writer choose, the others keep the style of an
/// existing token when the text allows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Quote {
    Auto,
    Plain,
    Single,
    Double,
}

/// JavaScript's `String(n)`, except that negative zero keeps its sign.
pub(crate) fn number_text(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() {
        "-0".to_string()
    } else {
        js_number_to_string(n)
    }
}

/// The text of a number that replaces an old number token, written the way the old token was
/// written: hexadecimal and octal integers stay so, an exponent stays, trailing zeros of a
/// decimal stay. `None` when the old format cannot hold the number (an integer from 3.4e38 up).
pub(crate) fn number_token(n: f64, old: &str) -> Option<String> {
    let radix_prefix = if is_int_hex(old) {
        Some(("0x", 16))
    } else if is_int_oct(old) {
        Some(("0o", 8))
    } else {
        None
    };
    if let Some((prefix, radix)) = radix_prefix {
        if n.is_finite() && n.fract() == 0.0 && n >= 0.0 {
            if n >= 3.4e38 {
                return None;
            }
            let digits = if radix == 16 {
                format!("{:x}", n as u128)
            } else {
                format!("{:o}", n as u128)
            };
            return Some(format!("{prefix}{digits}"));
        }
        return Some(number_text(n));
    }
    if is_float_exp(old) {
        return Some(exponential(n));
    }
    let plain = number_text(n);
    if is_float(old) && old.ends_with('0') && !plain.contains('e') {
        let wanted = old.len() - old.find('.').map_or(old.len(), |at| at + 1);
        return Some(pad_fraction(plain, wanted));
    }
    Some(plain)
}

/// JavaScript's `toExponential()` without an argument.
fn exponential(n: f64) -> String {
    let scientific = format!("{:e}", n.abs());
    let (mantissa, power) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let sign = if n < 0.0 { "-" } else { "" };
    let power_sign = if power.starts_with('-') { "" } else { "+" };
    format!("{sign}{mantissa}e{power_sign}{power}")
}

fn pad_fraction(mut text: String, wanted: usize) -> String {
    let at = if let Some(at) = text.find('.') {
        at
    } else {
        text.push('.');
        text.len() - 1
    };
    let have = text.len() - at - 1;
    text.extend(std::iter::repeat_n('0', wanted.saturating_sub(have)));
    text
}

// ---------------------------------------------------------------------------------------------
// Strings
// ---------------------------------------------------------------------------------------------

/// True when some line of the text starts like a document marker or a directive.
fn contains_document_marker(text: &str) -> bool {
    let mut rest = text;
    loop {
        if rest.starts_with('%') || rest.starts_with("---") || rest.starts_with("...") {
            return true;
        }
        match rest.find(['\n', '\r', '\u{2028}', '\u{2029}']) {
            Some(at) => rest = &rest[at + rest[at..].chars().next().map_or(1, char::len_utf8)..],
            None => return false,
        }
    }
}

fn has_control_character(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '\u{0}'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))
}

/// `JSON.stringify` of a string.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The indent that continuation lines of a quoted or block string take.
fn continuation_indent<'a>(indent: &'a str, text: &str) -> &'a str {
    if !indent.is_empty() {
        indent
    } else if contains_document_marker(text) {
        STEP
    } else {
        ""
    }
}

/// A string in double quotes. A long text with line breaks is written over several lines, each
/// break as an empty line, with `indent` in front of the continuation lines.
pub(crate) fn double_quoted(text: &str, indent: &str, implicit_key: bool) -> String {
    let json: Vec<char> = json_string(text).chars().collect();
    let json_len: usize = json.iter().map(|c| c.len_utf16()).sum();
    let indent = continuation_indent(indent, text);
    let at = |index: usize| json.get(index).copied();
    let mut out = String::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < json.len() {
        let mut current = json[i];
        if current == ' ' && at(i + 1) == Some('\\') && at(i + 2) == Some('n') {
            // A space before a line break would be folded away, so it is escaped.
            out.extend(&json[start..i]);
            out.push_str("\\ ");
            i += 1;
            start = i;
            current = '\\';
        }
        if current == '\\' {
            match at(i + 1) {
                Some('u') => {
                    out.extend(&json[start..i]);
                    let code: String = json[i + 2..(i + 6).min(json.len())].iter().collect();
                    const NAMED: [(&str, &str); 4] = [
                        ("001b", "\\e"),
                        ("000b", "\\v"),
                        ("0007", "\\a"),
                        ("0000", "\\0"),
                    ];
                    match code.as_str() {
                        other if NAMED.iter().any(|(known, _)| *known == other) => {
                            out.push_str(
                                NAMED
                                    .iter()
                                    .find(|(known, _)| *known == other)
                                    .map_or("", |(_, name)| name),
                            );
                        }
                        other if other.starts_with("00") => {
                            out.push_str("\\x");
                            out.push_str(&other[2..]);
                        }
                        _ => out.extend(&json[i..(i + 6).min(json.len())]),
                    }
                    i += 5;
                    start = i + 1;
                }
                Some('n') => {
                    if implicit_key || at(i + 2) == Some('"') || json_len < MIN_MULTI_LINE_JSON {
                        i += 1;
                    } else {
                        // Folding eats the first line break, so it is written twice.
                        out.extend(&json[start..i]);
                        out.push_str("\n\n");
                        while at(i + 2) == Some('\\')
                            && at(i + 3) == Some('n')
                            && at(i + 4) != Some('"')
                        {
                            out.push('\n');
                            i += 2;
                        }
                        out.push_str(indent);
                        if at(i + 2) == Some(' ') {
                            out.push('\\');
                        }
                        i += 1;
                        start = i + 1;
                    }
                }
                _ => i += 1,
            }
        }
        i += 1;
    }
    if start == 0 {
        json.iter().collect()
    } else {
        out.extend(&json[start.min(json.len())..]);
        out
    }
}

/// Appends `suffix` after every run of line breaks, the one at the end of the text included.
fn after_each_run(text: &str, suffix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        if in_run && c != '\n' {
            out.push_str(suffix);
        }
        in_run = c == '\n';
        out.push(c);
    }
    if in_run {
        out.push_str(suffix);
    }
    out
}

/// Appends `suffix` after every run of line breaks that is followed by more text.
fn after_inner_runs(text: &str, suffix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        if in_run && c != '\n' {
            out.push_str(suffix);
        }
        in_run = c == '\n';
        out.push(c);
    }
    out
}

fn single_quoted(text: &str, indent: &str, implicit_key: bool) -> String {
    let blank_next_to_break = text.contains(" \n")
        || text.contains("\t\n")
        || text.contains("\n ")
        || text.contains("\n\t");
    if (implicit_key && text.contains('\n')) || blank_next_to_break {
        return double_quoted(text, indent, implicit_key);
    }
    let indent = continuation_indent(indent, text);
    let doubled = text.replace('\'', "''");
    format!("'{}'", after_each_run(&doubled, &format!("\n{indent}")))
}

fn quoted(text: &str, indent: &str, implicit_key: bool) -> String {
    let has_double = text.contains('"');
    let has_single = text.contains('\'');
    if has_double && !has_single {
        single_quoted(text, indent, implicit_key)
    } else {
        double_quoted(text, indent, implicit_key)
    }
}

/// A literal block scalar. The header carries the chomping (`-`, nothing, `+`) and an
/// indentation indicator when the first line starts with a space.
fn block_string(text: &str, indent: &str, force_indent: bool) -> String {
    let ends_in_blank_line = {
        let trimmed = text.trim_end_matches([' ', '\t']);
        trimmed.len() < text.len() && trimmed.ends_with('\n')
    };
    if ends_in_blank_line {
        return quoted(text, indent, false);
    }
    let indent = if !indent.is_empty() {
        indent
    } else if force_indent || contains_document_marker(text) {
        STEP
    } else {
        ""
    };
    if text.is_empty() {
        return "|\n".to_string();
    }
    let end_start = text.trim_end_matches(['\n', '\t', ' ']).len();
    let mut tail = text[end_start..].to_string();
    let body = &text[..end_start];
    let chomp = match tail.find('\n') {
        None => "-",
        Some(first) if body.is_empty() || first != tail.len() - 1 => "+",
        Some(_) => "",
    };
    if tail.ends_with('\n') {
        tail.pop();
    }
    let tail = after_inner_runs(&tail, indent);
    let mut start_with_space = false;
    let mut last_break = None;
    for (at, c) in body.char_indices() {
        match c {
            ' ' => start_with_space = true,
            '\n' => last_break = Some(at),
            _ => break,
        }
    }
    let (head, body) = match last_break {
        Some(at) => (after_each_run(&body[..=at], indent), &body[at + 1..]),
        None => (String::new(), body),
    };
    let size = if indent.is_empty() { "1" } else { "2" };
    let header = format!("{}{chomp}", if start_with_space { size } else { "" });
    format!(
        "|{header}\n{indent}{head}{}{tail}",
        after_each_run(body, indent)
    )
}

/// Whether a plain scalar with this text would be misread or break the layout.
fn plain_is_unsafe(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let Some(&first) = chars.first() else {
        return false;
    };
    if matches!(
        first,
        '\n' | '\t'
            | ' '
            | ','
            | '['
            | ']'
            | '{'
            | '}'
            | '#'
            | '&'
            | '*'
            | '!'
            | '|'
            | '>'
            | '\''
            | '"'
            | '%'
            | '@'
            | '`'
    ) {
        return true;
    }
    if matches!(first, '?' | '-') && (chars.len() == 1 || matches!(chars[1], ' ' | '\t')) {
        return true;
    }
    let last = chars[chars.len() - 1];
    if matches!(last, '\n' | '\t' | ' ' | ':') {
        return true;
    }
    chars.windows(2).any(|pair| {
        (matches!(pair[0], '\n' | ':') && matches!(pair[1], ' ' | '\t'))
            || (matches!(pair[0], ' ' | '\t') && pair[1] == '\n')
            || (matches!(pair[0], '\n' | '\t' | ' ') && pair[1] == '#')
    })
}

fn plain_string(text: &str, explicit_plain: bool, indent: &str, implicit_key: bool) -> String {
    if implicit_key && text.contains('\n') {
        return quoted(text, indent, implicit_key);
    }
    if plain_is_unsafe(text) {
        return if implicit_key || !text.contains('\n') {
            quoted(text, indent, implicit_key)
        } else {
            block_string(text, indent, false)
        };
    }
    if !implicit_key && !explicit_plain && text.contains('\n') {
        return block_string(text, indent, false);
    }
    if contains_document_marker(text) {
        if indent.is_empty() {
            return block_string(text, indent, true);
        } else if implicit_key && indent == STEP {
            return quoted(text, indent, implicit_key);
        }
    }
    let folded = after_each_run(text, &format!("\n{indent}"));
    if plain_reads_as_non_string(&folded) {
        return quoted(text, indent, implicit_key);
    }
    folded
}

/// A string as `yaml` writes it. `indent` is the indent of the node's own lines, `implicit_key`
/// is true for the text of a mapping key.
pub(crate) fn string_text(text: &str, quote: Quote, indent: &str, implicit_key: bool) -> String {
    let style = if quote != Quote::Double && has_control_character(text) {
        Quote::Double
    } else {
        quote
    };
    match style {
        Quote::Double => double_quoted(text, indent, implicit_key),
        Quote::Single => single_quoted(text, indent, implicit_key),
        Quote::Plain => plain_string(text, true, indent, implicit_key),
        Quote::Auto => plain_string(text, false, indent, implicit_key),
    }
}

/// The text of a string scalar that replaces a value in place, in the style of the old token.
pub(crate) fn string_token(text: &str, quote: Quote) -> String {
    string_text(text, quote, STEP, false)
}

/// A string that is always in double quotes on its own line: the form of the ids and order keys.
pub(crate) fn forced_string(text: &str) -> String {
    double_quoted(text, "", false)
}

// ---------------------------------------------------------------------------------------------
// Collections
// ---------------------------------------------------------------------------------------------

/// Decides whether a string value of a top-level key is written by [`forced_string`].
pub(crate) type Forced<'a> = &'a dyn Fn(&str, &str) -> bool;

fn is_empty_collection(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

fn scalar_text(value: &Value, indent: &str) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number_text(number.as_f64().unwrap_or(f64::NAN)),
        Value::String(text) => string_text(text, Quote::Auto, indent, false),
        Value::Array(_) | Value::Object(_) => String::new(),
    }
}

fn node_text(value: &Value, indent: &str) -> String {
    match value {
        Value::Array(items) if items.is_empty() => "[]".to_string(),
        Value::Object(map) if map.is_empty() => "{}".to_string(),
        Value::Array(items) => {
            let item_indent = format!("{indent}{STEP}");
            let lines: Vec<String> = items
                .iter()
                .map(|item| format!("- {}", node_text(item, &item_indent)))
                .collect();
            lines.join(&format!("\n{indent}"))
        }
        Value::Object(map) => {
            let lines: Vec<String> = map
                .iter()
                .map(|(key, value)| pair_text(key, value, indent))
                .collect();
            lines.join(&format!("\n{indent}"))
        }
        scalar => scalar_text(scalar, indent),
    }
}

/// The text after `key:` for a value of a pair at `indent`: a space and a scalar, `[]` or `{}`,
/// or a line break and the indented lines of a collection.
fn rest_text(value: &Value, indent: &str) -> String {
    let child = format!("{indent}{STEP}");
    let text = node_text(value, &child);
    if is_empty_collection(value) || !matches!(value, Value::Array(_) | Value::Object(_)) {
        format!(" {text}")
    } else {
        format!("\n{child}{text}")
    }
}

fn pair_text(key: &str, value: &Value, indent: &str) -> String {
    let key = string_text(key, Quote::Auto, &format!("{indent}{STEP}"), true);
    format!("{key}:{}", rest_text(value, indent))
}

/// The text that follows `key:` for a value at the top level of a mapping.
pub(crate) fn value_after_colon(key: &str, value: &Value, forced: Forced<'_>) -> String {
    match value {
        Value::String(text) if forced(key, text) => format!(" {}", forced_string(text)),
        _ => rest_text(value, ""),
    }
}

/// One `key: value` entry at the top level of a mapping, possibly over several lines.
pub(crate) fn entry_text(key: &str, value: &Value, forced: Forced<'_>) -> String {
    let key_text = string_text(key, Quote::Auto, STEP, true);
    format!("{key_text}:{}", value_after_colon(key, value, forced))
}

/// A mapping at the top level, without the final line break.
pub(crate) fn mapping_text(map: &Map<String, Value>, forced: Forced<'_>) -> String {
    let entries: Vec<String> = map
        .iter()
        .map(|(key, value)| entry_text(key, value, forced))
        .collect();
    entries.join("\n")
}
