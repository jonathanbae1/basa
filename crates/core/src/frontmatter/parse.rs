//! The full reader of frontmatter: the YAML 1.2 core schema read from the events of
//! `saphyr-parser` into a JSON map.
//!
//! The parser decides what is valid YAML and its messages are forwarded unchanged. This file
//! adds what the parser lacks: a byte order mark and a lone carriage return are ordinary
//! characters, a tab after a colon is a blank, one document only, depth and alias limits, the
//! tag table, and the conversion of keys to text.

use std::borrow::Cow;
use std::collections::HashMap;

use saphyr_parser::{Event, Parser, ScalarStyle, Tag};
use serde_json::{Map, Value};

use super::jsnum::js_number_to_string;
use super::scalar::{Plain, resolve_plain};

/// Collections nested inside each other, the root included.
const MAX_DEPTH: usize = 128;
/// Alias nodes in one document, values and keys alike.
const MAX_ALIASES: usize = 100;

const BOM: char = '\u{feff}';
const CORE_TAG_PREFIX: &str = "tag:yaml.org,2002:";
pub(crate) const TAB_AFTER_COLON: &str = "':' must be followed by a valid YAML whitespace";

#[derive(Debug)]
pub(super) enum ReadError {
    /// The text is not YAML, or breaks a limit; the message is shown to the user.
    Syntax(String),
    /// The text is YAML, but its root is not a mapping.
    NotMapping,
}

fn syntax(message: &str) -> ReadError {
    ReadError::Syntax(message.to_string())
}

/// Reads the whole text as one YAML document whose root is a mapping.
pub(super) fn read_mapping(yaml: &str) -> Result<Map<String, Value>, ReadError> {
    let without_prefix = drop_prefix_mark(yaml);
    let (mut text, stand_ins) = hide_marks(&without_prefix)?;
    let tree = loop {
        match build_tree(&text, &stand_ins) {
            Err(Failure::Parser { message, at }) if message.starts_with(TAB_AFTER_COLON) => {
                match blank_the_tabs(&text, at) {
                    Some(repaired) => text = repaired,
                    None => return Err(ReadError::Syntax(message)),
                }
            }
            Err(Failure::Parser { message, .. }) => return Err(ReadError::Syntax(message)),
            Err(Failure::Read(error)) => return Err(error),
            Ok(tree) => break tree,
        }
    };
    let mut converter = Converter {
        anchors: HashMap::new(),
        aliases: 0,
    };
    match converter.value(&tree)? {
        Value::Object(map) => Ok(map),
        Value::Null => Ok(Map::new()),
        _ => Err(ReadError::NotMapping),
    }
}

// ---------------------------------------------------------------------------------------------
// Preparing the text
// ---------------------------------------------------------------------------------------------

/// Removes a byte order mark that opens a line when every line before it is blank, only spaces
/// and tabs, or a comment; at most one mark per line goes.
fn drop_prefix_mark(text: &str) -> Cow<'_, str> {
    if !text.contains(BOM) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut prefix = true;
    let mut dropped = false;
    for line in text.split_inclusive('\n') {
        let mut line = line;
        if prefix && let Some(rest) = line.strip_prefix(BOM) {
            line = rest;
            dropped = true;
        }
        if prefix {
            let body = line.strip_suffix('\n').unwrap_or(line);
            let body = body.strip_suffix('\r').unwrap_or(body);
            let body = body.trim_start_matches(' ');
            prefix =
                body.trim_matches(|c| c == ' ' || c == '\t').is_empty() || body.starts_with('#');
        }
        out.push_str(line);
    }
    if dropped {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(text)
    }
}

/// The characters that stand in for a lone carriage return and for a byte order mark while the
/// parser reads the text.
#[derive(Default)]
struct StandIns {
    cr: Option<char>,
    bom: Option<char>,
}

impl StandIns {
    fn restore(&self, text: &str) -> String {
        text.chars()
            .map(|c| {
                if Some(c) == self.cr {
                    '\r'
                } else if Some(c) == self.bom {
                    BOM
                } else {
                    c
                }
            })
            .collect()
    }

    fn is_empty(&self) -> bool {
        self.cr.is_none() && self.bom.is_none()
    }
}

/// Replaces every lone carriage return and every byte order mark by a private-use character
/// that does not occur in the text. A carriage return before a line feed stays.
fn hide_marks(text: &str) -> Result<(String, StandIns), ReadError> {
    let bytes = text.as_bytes();
    let has_lone_cr = bytes
        .iter()
        .enumerate()
        .any(|(at, byte)| *byte == b'\r' && bytes.get(at + 1) != Some(&b'\n'));
    let has_mark = text.contains(BOM);
    if !has_lone_cr && !has_mark {
        return Ok((text.to_string(), StandIns::default()));
    }
    let mut used = vec![false; 0xF8FF - 0xE000 + 1];
    for c in text.chars() {
        if ('\u{e000}'..='\u{f8ff}').contains(&c) {
            used[c as usize - 0xE000] = true;
        }
    }
    let mut free = used
        .iter()
        .enumerate()
        .filter(|(_, taken)| !**taken)
        .map(|(at, _)| char::from_u32(0xE000 + at as u32).unwrap_or(BOM));
    let mut stand_ins = StandIns::default();
    let mut missing = false;
    if has_lone_cr {
        stand_ins.cr = free.next();
        missing |= stand_ins.cr.is_none();
    }
    if has_mark {
        stand_ins.bom = free.next();
        missing |= stand_ins.bom.is_none();
    }
    if missing {
        return Err(syntax("no free character to hide U+FEFF or CR"));
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, stand_ins.cr, stand_ins.bom) {
            ('\r', Some(stand_in), _) if chars.peek() != Some(&'\n') => out.push(stand_in),
            (BOM, _, Some(stand_in)) => out.push(stand_in),
            _ => out.push(c),
        }
    }
    Ok((out, stand_ins))
}

/// The text with the tabs of the blank run that ends at the character index `at` turned into
/// spaces, or `None` when there is no tab to turn.
pub(crate) fn blank_the_tabs(text: &str, at: usize) -> Option<String> {
    let mut chars: Vec<char> = text.chars().collect();
    let mut end = at.min(chars.len());
    let mut changed = false;
    while end > 0 && matches!(chars[end - 1], ' ' | '\t') {
        end -= 1;
        if chars[end] == '\t' {
            chars[end] = ' ';
            changed = true;
        }
    }
    changed.then(|| chars.into_iter().collect())
}

// ---------------------------------------------------------------------------------------------
// Events into a tree
// ---------------------------------------------------------------------------------------------

enum Failure {
    /// An error of the parser: its message, and the character index it points at.
    Parser {
        message: String,
        at: usize,
    },
    Read(ReadError),
}

#[derive(Clone, Copy, PartialEq)]
enum TagKind {
    None,
    /// `!!int` and `!!float`.
    Number,
    Bool,
    Null,
    /// `!!str` and every tag the reader does not know.
    Text,
}

struct ScalarNode {
    text: String,
    plain: bool,
    tag: TagKind,
    anchor: usize,
}

enum Node {
    Scalar(ScalarNode),
    Alias(usize),
    Seq(Vec<Node>, usize),
    Map(Vec<(Node, Node)>, usize),
}

enum Frame {
    Seq(Vec<Node>, usize),
    Map(Vec<Node>, usize),
}

fn tag_kind(tag: Option<&Cow<'_, Tag>>) -> TagKind {
    let Some(tag) = tag else {
        return TagKind::None;
    };
    // Handles are resolved by the parser, so `!!int`, `!e!int` under a `%TAG` and the verbatim
    // form all end up as the same full name.
    let full = format!("{}{}", tag.handle, tag.suffix);
    match full.strip_prefix(CORE_TAG_PREFIX) {
        Some("int" | "float") => TagKind::Number,
        Some("bool") => TagKind::Bool,
        Some("null") => TagKind::Null,
        _ => TagKind::Text,
    }
}

/// Parses the text and builds the tree of its one document, enforcing the depth limit and the
/// single-document rule as the events arrive.
fn build_tree(text: &str, stand_ins: &StandIns) -> Result<Node, Failure> {
    let mut frames: Vec<Frame> = Vec::new();
    let mut root: Option<Node> = None;
    let mut documents = 0usize;
    for next in Parser::new_from_str(text) {
        let event = match next {
            Ok((event, _span)) => event,
            Err(error) => {
                return Err(Failure::Parser {
                    message: error.to_string(),
                    at: error.marker().index(),
                });
            }
        };
        let finished = match event {
            Event::DocumentStart(_) => {
                documents += 1;
                if documents > 1 {
                    return Err(Failure::Read(syntax("source contains multiple documents")));
                }
                continue;
            }
            Event::StreamEnd => break,
            Event::Nothing | Event::StreamStart | Event::DocumentEnd => continue,
            Event::Alias(id) => Node::Alias(id),
            Event::Scalar(value, style, anchor, tag) => Node::Scalar(ScalarNode {
                text: if stand_ins.is_empty() {
                    value.into_owned()
                } else {
                    stand_ins.restore(&value)
                },
                plain: style == ScalarStyle::Plain,
                tag: tag_kind(tag.as_ref()),
                anchor,
            }),
            Event::SequenceStart(anchor, _) | Event::MappingStart(anchor, _) => {
                if frames.len() + 1 > MAX_DEPTH {
                    return Err(Failure::Read(syntax("collections nested too deeply")));
                }
                frames.push(if matches!(event, Event::SequenceStart(..)) {
                    Frame::Seq(Vec::new(), anchor)
                } else {
                    Frame::Map(Vec::new(), anchor)
                });
                continue;
            }
            Event::SequenceEnd => match frames.pop() {
                Some(Frame::Seq(items, anchor)) => Node::Seq(items, anchor),
                _ => continue,
            },
            Event::MappingEnd => match frames.pop() {
                Some(Frame::Map(flat, anchor)) => {
                    let mut pairs = Vec::with_capacity(flat.len() / 2);
                    let mut flat = flat.into_iter();
                    while let (Some(key), Some(value)) = (flat.next(), flat.next()) {
                        pairs.push((key, value));
                    }
                    Node::Map(pairs, anchor)
                }
                _ => continue,
            },
        };
        match frames.last_mut() {
            Some(Frame::Seq(items, _)) => items.push(finished),
            Some(Frame::Map(flat, _)) => flat.push(finished),
            None => root = Some(finished),
        }
    }
    Ok(root.unwrap_or(Node::Scalar(ScalarNode {
        text: String::new(),
        plain: true,
        tag: TagKind::None,
        anchor: 0,
    })))
}

// ---------------------------------------------------------------------------------------------
// The tree into JSON
// ---------------------------------------------------------------------------------------------

/// A converted anchored node: its value, and the text it gives as a key when it is a scalar.
struct Anchored {
    value: Value,
    key: Option<String>,
}

struct Converter {
    /// Converted anchored nodes by anchor id, filled in when the conversion of a node ends.
    anchors: HashMap<usize, Anchored>,
    aliases: usize,
}

fn scalar_plain(scalar: &ScalarNode) -> Plain {
    match scalar.tag {
        TagKind::None if scalar.plain => resolve_plain(&scalar.text),
        TagKind::None | TagKind::Text => Plain::Str(scalar.text.clone()),
        TagKind::Number => match resolve_plain(&scalar.text) {
            number @ Plain::Num(_) => number,
            _ => Plain::Num(f64::NAN),
        },
        TagKind::Bool => Plain::Bool(scalar.text.starts_with(['t', 'T'])),
        TagKind::Null => Plain::Null,
    }
}

/// The text a key has once converted: null is empty, a number is written as JavaScript writes it.
pub(super) fn key_text(plain: Plain) -> String {
    match plain {
        Plain::Null => String::new(),
        Plain::Bool(flag) => flag.to_string(),
        Plain::Num(number) => js_number_to_string(number),
        Plain::Str(text) => text,
    }
}

impl Converter {
    fn alias(&mut self, id: usize) -> Result<&Anchored, ReadError> {
        self.aliases += 1;
        if self.aliases > MAX_ALIASES {
            return Err(syntax("excessive alias count"));
        }
        self.anchors
            .get(&id)
            .ok_or_else(|| syntax("unresolved alias"))
    }

    fn remember(&mut self, anchor: usize, value: &Value, key: Option<String>) {
        if anchor != 0 {
            self.anchors.insert(
                anchor,
                Anchored {
                    value: value.clone(),
                    key,
                },
            );
        }
    }

    fn value(&mut self, node: &Node) -> Result<Value, ReadError> {
        let (value, anchor, key) = match node {
            Node::Alias(id) => return self.alias(*id).map(|anchored| anchored.value.clone()),
            Node::Scalar(scalar) => {
                let plain = scalar_plain(scalar);
                let key = (scalar.anchor != 0).then(|| key_text(plain.clone()));
                (plain.into_json(), scalar.anchor, key)
            }
            Node::Seq(items, anchor) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.value(item)?);
                }
                (Value::Array(out), *anchor, None)
            }
            Node::Map(pairs, anchor) => {
                let mut out = Map::new();
                for (key, value) in pairs {
                    let key = self.key(key)?;
                    out.insert(key, self.value(value)?);
                }
                (Value::Object(out), *anchor, None)
            }
        };
        self.remember(anchor, &value, key);
        Ok(value)
    }

    fn key(&mut self, node: &Node) -> Result<String, ReadError> {
        match node {
            Node::Scalar(scalar) => {
                let plain = scalar_plain(scalar);
                let text = key_text(plain.clone());
                self.remember(scalar.anchor, &plain.into_json(), Some(text.clone()));
                Ok(text)
            }
            Node::Alias(id) => self
                .alias(*id)?
                .key
                .clone()
                .ok_or_else(|| syntax("collection used as a key")),
            Node::Seq(..) | Node::Map(..) => Err(syntax("collection used as a key")),
        }
    }
}
