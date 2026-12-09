//! Byte-exact edits of the frontmatter of a file.
//!
//! `patch_frontmatter` changes the frontmatter of a file so that it reads as the map the caller
//! means while touching as few bytes as it can: a changed scalar is replaced in its own token,
//! a removed key takes its lines with it, a new key is appended after the last one, and
//! comments, blank lines, quoting and line terminators elsewhere stay. When the layout is not
//! one the editor can follow (a flow mapping, an anchor, a repeated key...), the whole block is
//! written again in the opener's line terminator.

use std::collections::HashSet;
use std::ops::Range;

use saphyr_parser::{Event, Parser, ScalarStyle};
use serde_json::{Map, Value};

use crate::frontmatter::emit::{self, Quote};
use crate::frontmatter::{self, TAB_AFTER_COLON};

const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Keys whose string values are always written in double quotes.
const FORCED_KEYS: [&str; 4] = ["id", "order", "favorite", "hideTasks"];

fn is_forced(key: &str, _text: &str) -> bool {
    FORCED_KEYS.contains(&key)
}

/// The result of a patch: the new bytes of the file, and whether the whole block was written
/// again because the old one could not be edited in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patched {
    pub bytes: Vec<u8>,
    pub rewritten_whole: bool,
}

/// Sets the keys of `set` in the frontmatter of `file`; a null value removes the key.
pub fn patch_frontmatter(file: impl AsRef<[u8]>, set: &Map<String, Value>) -> Patched {
    let bytes = file.as_ref();
    let unchanged = || Patched {
        bytes: bytes.to_vec(),
        rewritten_whole: false,
    };
    let Some(block) = frontmatter::find_block(bytes) else {
        let after = apply(&Map::new(), set);
        if after.is_empty() {
            return unchanged();
        }
        let bom = if bytes.starts_with(&BOM) {
            BOM.len()
        } else {
            0
        };
        let mut out = bytes[..bom].to_vec();
        out.extend_from_slice(block_text(&after, first_line_break(bytes)).as_bytes());
        out.extend_from_slice(&bytes[bom..]);
        return Patched {
            bytes: out,
            rewritten_whole: false,
        };
    };
    let Ok(block_str) = std::str::from_utf8(&bytes[block.start..block.end]) else {
        return unchanged();
    };
    let Some(before) = frontmatter::split_frontmatter(block_str).data else {
        return unchanged();
    };
    let after = apply(&before, set);
    let nothing_changes = same_map(&before, &after);
    if nothing_changes {
        return unchanged();
    }
    if after.is_empty() {
        let mut out = bytes[..block.start].to_vec();
        out.extend_from_slice(&bytes[block.end..]);
        return Patched {
            bytes: out,
            rewritten_whole: false,
        };
    }
    let eol = if bytes[block.interior - 2..block.interior] == *b"\r\n" {
        "\r\n"
    } else {
        "\n"
    };
    let interior = &block_str[block.interior - block.start..block.closer - block.start];
    if let Some(edited) = edit_in_place(interior, &before, &after, eol) {
        let mut out = bytes[..block.interior].to_vec();
        out.extend_from_slice(edited.as_bytes());
        out.extend_from_slice(&bytes[block.closer..]);
        return Patched {
            bytes: out,
            rewritten_whole: false,
        };
    }
    let mut out = bytes[..block.start].to_vec();
    out.extend_from_slice(block_text(&after, eol).as_bytes());
    out.extend_from_slice(&bytes[block.end..]);
    Patched {
        bytes: out,
        rewritten_whole: true,
    }
}

/// The key spans of a frontmatter text: each key with the byte range of the lines it owns
/// (comments above it included, the terminator of its last line not). `None` when the text
/// is not laid out as a block mapping the editor can follow.
pub fn split_frontmatter_keys(yaml: &str) -> Option<Vec<(String, Range<usize>)>> {
    let layout = read_layout(yaml)?;
    Some(
        layout
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.key.clone(),
                    layout.lines[entry.first].start..layout.lines[entry.last].end,
                )
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------------------------
// The map after the change
// ---------------------------------------------------------------------------------------------

/// `before` with the keys of `set` applied: a null removes, a present key keeps its place, a
/// new key is appended in the order of `set`, except that when `order` comes before `id` in
/// `set` the two exchange places, so that `id` is appended first.
fn apply(before: &Map<String, Value>, set: &Map<String, Value>) -> Map<String, Value> {
    let mut changes: Vec<(&String, &Value)> = set.iter().collect();
    let position = |name: &str| changes.iter().position(|(key, _)| key.as_str() == name);
    if let (Some(id), Some(order)) = (position("id"), position("order"))
        && order < id
    {
        changes.swap(id, order);
    }
    let mut after = before.clone();
    for (key, value) in changes {
        if value.is_null() {
            after.shift_remove(key);
        } else {
            after.insert(key.clone(), value.clone());
        }
    }
    after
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

/// Maps are the same when they hold the same keys in the same order with the same values.
fn same_map(left: &Map<String, Value>, right: &Map<String, Value>) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right.iter())
            .all(|((ka, va), (kb, vb))| ka == kb && same_value(va, vb))
}

// ---------------------------------------------------------------------------------------------
// Writing the whole block
// ---------------------------------------------------------------------------------------------

/// `---`, the mapping, `---`, every line break being `eol`.
fn block_text(map: &Map<String, Value>, eol: &str) -> String {
    let body = emit::mapping_text(map, &is_forced).replace('\n', eol);
    format!("---{eol}{body}{eol}---{eol}")
}

/// CRLF when the first line break of the file is a CRLF, else LF.
fn first_line_break(bytes: &[u8]) -> &'static str {
    match bytes.iter().position(|byte| matches!(byte, b'\r' | b'\n')) {
        Some(at) if bytes[at..].starts_with(b"\r\n") => "\r\n",
        _ => "\n",
    }
}

// ---------------------------------------------------------------------------------------------
// Reading the layout of the interior
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Plain,
    Single,
    Double,
}

/// What an entry's value looks like in the text.
#[derive(Clone, Copy)]
enum Old {
    /// A scalar token; `blank` for an empty text, a null or an empty quoted string.
    Scalar {
        style: Style,
        start: usize,
        end: usize,
        blank: bool,
    },
    /// A literal or folded block scalar.
    Block,
    /// A block or flow collection.
    Collection,
}

struct Line {
    start: usize,
    /// End of the content, before the terminator.
    end: usize,
    /// Start of the next line.
    next: usize,
}

struct Entry {
    key: String,
    /// The text of a plain key as written, when the quick reader would name the key by it.
    written: String,
    /// The first and last line the entry owns.
    first: usize,
    last: usize,
    /// Byte after the colon of the key.
    colon_end: usize,
    old: Old,
    /// The line of the key itself.
    key_line: usize,
    /// The key has no value at all (`a:`).
    empty_value: bool,
}

struct Layout {
    lines: Vec<Line>,
    entries: Vec<Entry>,
}

/// An event of the parser with the positions turned into character indexes.
enum Kind {
    DocumentStart(bool),
    Scalar {
        text: String,
        style: ScalarStyle,
        props: bool,
    },
    Alias,
    Start {
        props: bool,
        mapping: bool,
    },
    End,
    StreamEnd,
    Other,
}

struct Ev {
    kind: Kind,
    start: usize,
    end: usize,
    column: usize,
}

/// Parses the text into events. A tab after a colon, which the parser refuses, is read as a
/// space, as the reader of page frontmatter does.
fn parse_events(text: &str) -> Option<Vec<Ev>> {
    let mut current = text.to_string();
    loop {
        let mut events = Vec::new();
        let mut failure = None;
        for next in Parser::new_from_str(&current) {
            let (event, span) = match next {
                Ok(pair) => pair,
                Err(error) => {
                    failure = Some((error.info().to_string(), error.marker().index()));
                    break;
                }
            };
            let kind = match event {
                Event::DocumentStart(explicit) => Kind::DocumentStart(explicit),
                Event::Scalar(value, style, anchor, tag) => Kind::Scalar {
                    text: value.into_owned(),
                    style,
                    props: anchor != 0 || tag.is_some(),
                },
                Event::Alias(_) => Kind::Alias,
                Event::MappingStart(anchor, tag) => Kind::Start {
                    props: anchor != 0 || tag.is_some(),
                    mapping: true,
                },
                Event::SequenceStart(anchor, tag) => Kind::Start {
                    props: anchor != 0 || tag.is_some(),
                    mapping: false,
                },
                Event::MappingEnd | Event::SequenceEnd => Kind::End,
                Event::StreamEnd => Kind::StreamEnd,
                _ => Kind::Other,
            };
            events.push(Ev {
                kind,
                start: span.start.index(),
                end: span.end.index(),
                column: span.start.col(),
            });
        }
        let Some((message, at)) = failure else {
            return Some(events);
        };
        if !message.starts_with(TAB_AFTER_COLON) {
            return None;
        }
        current = frontmatter::blank_the_tabs(&current, at)?;
    }
}

fn build_lines(text: &str) -> Vec<Line> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            let end = if at > start && bytes[at - 1] == b'\r' {
                at - 1
            } else {
                at
            };
            lines.push(Line {
                start,
                end,
                next: at + 1,
            });
            start = at + 1;
        }
    }
    if start < bytes.len() {
        lines.push(Line {
            start,
            end: bytes.len(),
            next: bytes.len(),
        });
    }
    lines
}

/// The byte after the closing quote of the quoted scalar that starts at `start`.
fn closing_quote(text: &str, start: usize, quote: u8) -> usize {
    let bytes = text.as_bytes();
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if quote == b'"' => at += 2,
            byte if byte == quote && quote == b'\'' && bytes.get(at + 1) == Some(&b'\'') => at += 2,
            byte if byte == quote => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

fn has_lone_cr_or_mark(text: &str) -> bool {
    let bytes = text.as_bytes();
    text.contains('\u{feff}')
        || bytes
            .iter()
            .enumerate()
            .any(|(at, byte)| *byte == b'\r' && bytes.get(at + 1) != Some(&b'\n'))
}

/// Finds the entries of a frontmatter text and the lines each one owns.
fn read_layout(text: &str) -> Option<Layout> {
    if has_lone_cr_or_mark(text) {
        return None;
    }
    let events = parse_events(text)?;
    let ascii = text.is_ascii();
    let offsets: Vec<usize> = if ascii {
        Vec::new()
    } else {
        text.char_indices()
            .map(|(at, _)| at)
            .chain(std::iter::once(text.len()))
            .collect()
    };
    let byte = |index: usize| {
        if ascii {
            index.min(text.len())
        } else {
            offsets[index.min(offsets.len() - 1)]
        }
    };
    let lines = build_lines(text);
    let line_of = |at: usize| {
        lines
            .partition_point(|line| line.start <= at)
            .saturating_sub(1)
    };

    let mut stream = events.iter();
    if !matches!(stream.next()?.kind, Kind::Other) {
        return None;
    }
    match stream.next()?.kind {
        Kind::DocumentStart(false) => {}
        // Blank lines and comments alone are not a document.
        Kind::StreamEnd => {
            return Some(Layout {
                lines,
                entries: Vec::new(),
            });
        }
        _ => return None,
    }
    let root = stream.next()?;
    match &root.kind {
        Kind::Start {
            props: false,
            mapping: true,
        } if root.end == root.start => {}
        Kind::Scalar {
            text: empty,
            style: ScalarStyle::Plain,
            props: false,
        } if empty.is_empty() => {
            return Some(Layout {
                lines,
                entries: Vec::new(),
            });
        }
        _ => return None,
    }

    struct Raw {
        key: String,
        written: String,
        key_line: usize,
        colon_end: usize,
        content_end: usize,
        old: Old,
        empty_value: bool,
    }
    let mut raws: Vec<Raw> = Vec::new();
    loop {
        let key_event = stream.next()?;
        let Kind::Scalar {
            text: key_text,
            style,
            props: false,
        } = &key_event.kind
        else {
            if matches!(key_event.kind, Kind::End) {
                break;
            }
            return None;
        };
        if key_event.column != 0 || matches!(style, ScalarStyle::Literal | ScalarStyle::Folded) {
            return None;
        }
        let key_start = byte(key_event.start);
        let key_end = byte(key_event.end);
        let after_key = &text[key_end..];
        let blanks = after_key
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        if !after_key[blanks..].starts_with(':') {
            return None;
        }
        let colon_end = key_end + blanks + 1;
        let key = frontmatter::scalar_key_text(key_text, *style == ScalarStyle::Plain);
        let written = key_text.clone();

        let value = stream.next()?;
        let mut content_end = colon_end;
        let (old, empty_value) = match &value.kind {
            Kind::Scalar {
                text: token,
                style,
                props: false,
            } => {
                let start = byte(value.start);
                // The parser's span of a quoted scalar runs on over what follows the quote.
                let end = match style {
                    ScalarStyle::SingleQuoted => closing_quote(text, start, b'\''),
                    ScalarStyle::DoubleQuoted => closing_quote(text, start, b'"'),
                    _ => byte(value.end),
                };
                content_end = content_end.max(end);
                match style {
                    ScalarStyle::Literal | ScalarStyle::Folded => (Old::Block, false),
                    _ => {
                        let plain = *style == ScalarStyle::Plain;
                        let blank = if plain {
                            frontmatter::plain_reads_as_null(token)
                        } else {
                            token.is_empty()
                        };
                        let style = match style {
                            ScalarStyle::Plain => Style::Plain,
                            ScalarStyle::SingleQuoted => Style::Single,
                            _ => Style::Double,
                        };
                        (
                            Old::Scalar {
                                style,
                                start,
                                end,
                                blank,
                            },
                            plain && token.is_empty(),
                        )
                    }
                }
            }
            Kind::Start { props: false, .. } => {
                let mut flow = vec![value.end > value.start];
                while !flow.is_empty() {
                    let inner = stream.next()?;
                    match &inner.kind {
                        Kind::Scalar { props: false, .. } => {
                            content_end = content_end.max(byte(inner.end));
                        }
                        Kind::Start { props: false, .. } => flow.push(inner.end > inner.start),
                        Kind::End => {
                            if flow.pop() == Some(true) {
                                content_end = content_end.max(byte(inner.start) + 1);
                            }
                        }
                        _ => return None,
                    }
                }
                (Old::Collection, false)
            }
            _ => return None,
        };
        let content_end = text[..content_end]
            .trim_end_matches([' ', '\t', '\r', '\n'])
            .len()
            .max(colon_end);
        raws.push(Raw {
            key,
            written,
            key_line: line_of(key_start),
            colon_end,
            content_end,
            old,
            empty_value,
        });
    }
    // Only the end of the document may follow the root mapping.
    if stream.any(|event| !matches!(event.kind, Kind::Other | Kind::StreamEnd)) {
        return None;
    }

    let blank = |at: usize| {
        text[lines[at].start..lines[at].end]
            .bytes()
            .all(|b| b == b' ' || b == b'\t')
    };
    let comment = |at: usize| {
        text[lines[at].start..lines[at].end]
            .trim_start_matches([' ', '\t'])
            .starts_with('#')
    };
    let indented = |at: usize| text[lines[at].start..lines[at].end].starts_with([' ', '\t']);

    let mut entries: Vec<Entry> = Vec::with_capacity(raws.len());
    let mut seen = HashSet::new();
    for index in 0..raws.len() {
        let raw = &raws[index];
        if !seen.insert(raw.key.clone()) {
            return None;
        }
        let last_content = line_of(raw.content_end.saturating_sub(1));
        let limit = raws
            .get(index + 1)
            .map_or(lines.len(), |next| next.key_line);
        let mut last = last_content;
        let mut at = last + 1;
        if raw.empty_value {
            while at < limit && comment(at) {
                last = at;
                at += 1;
            }
        }
        while at < limit {
            if blank(at) {
                at += 1;
            } else if comment(at) && indented(at) {
                last = at;
                at += 1;
            } else {
                break;
            }
        }
        if index + 1 == raws.len()
            && at < lines.len()
            && text[lines[at].start..lines[at].end].trim_end() == "..."
        {
            last = at;
        }
        let first = if let Some(previous) = entries.last() {
            previous.last + 1
        } else {
            let mut first = raw.key_line;
            while first > 0 && comment(first - 1) {
                first -= 1;
            }
            first
        };
        entries.push(Entry {
            key: raw.key.clone(),
            written: raw.written.clone(),
            first,
            last,
            colon_end: raw.colon_end,
            old: raw.old,
            key_line: raw.key_line,
            empty_value: raw.empty_value,
        });
    }
    // Text before the first key other than blank lines and comments is not an entry.
    if let Some(first) = entries.first()
        && (0..first.first).any(|at| !blank(at) && !comment(at))
    {
        return None;
    }
    Some(Layout { lines, entries })
}

// ---------------------------------------------------------------------------------------------
// Editing in place
// ---------------------------------------------------------------------------------------------

fn with_eol(text: &str, eol: &str) -> String {
    if eol == "\n" {
        text.to_string()
    } else {
        text.replace('\n', eol)
    }
}

/// The new interior of the block, or `None` when this layout or this change needs the whole
/// block written again.
fn edit_in_place(
    interior: &str,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
    eol: &str,
) -> Option<String> {
    let layout = read_layout(interior)?;
    // The quick reader names `null: 1` by its text and the full reader by its meaning; the
    // map in hand decides which name an entry goes by.
    let names: Vec<&str> = layout
        .entries
        .iter()
        .map(|entry| {
            if before.contains_key(&entry.key) {
                entry.key.as_str()
            } else {
                entry.written.as_str()
            }
        })
        .collect();
    if layout.entries.len() != before.len() || names.iter().any(|name| !before.contains_key(*name))
    {
        return None;
    }
    let blank = |at: usize| {
        interior[layout.lines[at].start..layout.lines[at].end]
            .bytes()
            .all(|b| b == b' ' || b == b'\t')
    };
    let mut out = String::with_capacity(interior.len() + 64);

    // Every kept or new entry is a body and the terminator of its last line. Old entries keep
    // their own terminators; whatever is added after the last one uses the opener's.
    let terminator =
        |entry: &Entry| &interior[layout.lines[entry.last].end..layout.lines[entry.last].next];
    let mut pieces: Vec<(String, &str)> = Vec::new();
    let entry_count = layout.entries.len();
    for (index, entry) in layout.entries.iter().enumerate() {
        let name = names[index];
        let body = &interior[layout.lines[entry.first].start..layout.lines[entry.last].end];
        // A key with no value that owns column-0 comments, and is followed by another key, leaves
        // the line break of the last comment behind as a blank line when it goes or changes.
        let leaves_blank = entry.empty_value
            && index + 1 < entry_count
            && interior[layout.lines[entry.last].start..layout.lines[entry.last].end]
                .starts_with('#');
        let key_terminator =
            &interior[layout.lines[entry.key_line].end..layout.lines[entry.key_line].next];
        match after.get(name) {
            None => {
                if leaves_blank {
                    pieces.push((String::new(), terminator(entry)));
                }
            }
            Some(value) if same_value(&before[name], value) => {
                pieces.push((body.to_string(), terminator(entry)));
            }
            Some(value) => {
                let text = rewrite_entry(interior, &layout, entry, name, value, eol)?;
                if leaves_blank {
                    pieces.push((text, key_terminator));
                    pieces.push((String::new(), terminator(entry)));
                } else {
                    pieces.push((text, terminator(entry)));
                }
            }
        }
    }
    // The head: lines above the first entry, without the blank lines at the very top. When no
    // old entry is kept, the blank lines at its end go too and its last line gives its line
    // break to what follows.
    let head_end = layout
        .entries
        .first()
        .map_or(layout.lines.len(), |entry| entry.first);
    let mut at = 0;
    while at < head_end && blank(at) {
        at += 1;
    }
    let mut head_stop = head_end;
    if pieces.is_empty() {
        while head_stop > at && blank(head_stop - 1) {
            head_stop -= 1;
        }
    }
    let mut head_piece = None;
    if pieces.is_empty() && head_stop > at {
        head_stop -= 1;
        let line = &layout.lines[head_stop];
        head_piece = Some((interior[line.start..line.end].to_string(), eol));
    }
    for line in &layout.lines[at..head_stop] {
        out.push_str(&interior[line.start..line.next]);
    }
    pieces.extend(head_piece);
    let last_terminator = layout
        .lines
        .last()
        .map_or(eol, |line| &interior[line.end..line.next]);
    let mut added = false;
    for (key, value) in after {
        if !before.contains_key(key) {
            if !added && let Some(previous) = pieces.last_mut() {
                previous.1 = eol;
            }
            added = true;
            pieces.push((
                with_eol(&emit::entry_text(key, value, &is_forced), eol),
                eol,
            ));
        }
    }
    let comments: Vec<&Line> = layout.entries.last().map_or_else(Vec::new, |last| {
        layout.lines[last.last + 1..]
            .iter()
            .filter(|line| {
                !interior[line.start..line.end]
                    .bytes()
                    .all(|b| b == b' ' || b == b'\t')
            })
            .collect()
    });
    let count = pieces.len();
    for (index, (body, term)) in pieces.into_iter().enumerate() {
        out.push_str(&body);
        let is_last = index + 1 == count;
        let term = match (is_last, added, comments.is_empty()) {
            (false, ..) => term,
            (true, _, false) => eol,
            (true, true, true) => last_terminator,
            (true, false, true) => term,
        };
        out.push_str(term);
        if is_last && !comments.is_empty() {
            out.push_str(eol);
            for line in &comments {
                out.push_str(&interior[line.start..line.next]);
            }
        }
    }
    Some(out)
}

/// The text of an entry after its value changes to `new`.
fn rewrite_entry(
    interior: &str,
    layout: &Layout,
    entry: &Entry,
    name: &str,
    new: &Value,
    eol: &str,
) -> Option<String> {
    let first_start = layout.lines[entry.first].start;
    let last_end = layout.lines[entry.last].end;
    let forced = FORCED_KEYS.contains(&name);
    match &entry.old {
        Old::Block => None,
        Old::Scalar {
            style,
            start,
            end,
            blank: false,
        } if matches!(new, Value::String(_) | Value::Bool(_) | Value::Number(_)) => {
            let token = &interior[*start..*end];
            let replacement = match new {
                Value::String(text) if forced => emit::forced_string(text),
                Value::String(text) => {
                    let quote = match style {
                        Style::Plain => Quote::Plain,
                        Style::Single => Quote::Single,
                        Style::Double => Quote::Double,
                    };
                    emit::string_token(text, quote)
                }
                Value::Bool(flag) => flag.to_string(),
                Value::Number(number) => {
                    let value = number.as_f64()?;
                    if *style == Style::Plain {
                        emit::number_token(value, token)?
                    } else {
                        emit::number_text(value)
                    }
                }
                _ => return None,
            };
            let replacement = with_eol(&replacement, eol);
            let mut out = interior[first_start..*start].to_string();
            let line = &layout.lines[layout
                .lines
                .partition_point(|line| line.start <= end.saturating_sub(1))
                .saturating_sub(1)];
            match replacement.split_once(eol) {
                // A block scalar header takes whatever followed the old token on its line.
                Some((header, lines)) if replacement.starts_with('|') => {
                    out.push_str(header);
                    out.push_str(&interior[*end..line.end]);
                    out.push_str(eol);
                    out.push_str(lines);
                    out.push_str(&interior[line.end..last_end]);
                }
                _ => {
                    out.push_str(&replacement);
                    out.push_str(&interior[*end..last_end]);
                }
            }
            Some(out)
        }
        _ => {
            let mut out = interior[first_start..entry.colon_end].to_string();
            out.push_str(&with_eol(
                &emit::value_after_colon(name, new, &is_forced),
                eol,
            ));
            Some(out)
        }
    }
}
