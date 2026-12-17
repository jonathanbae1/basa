use super::{Writer, js_space, longest_ticks, string, text, valid_id};
use crate::{
    markdown::PALETTE,
    model::{DocMark, DocNode},
};
use serde_json::Value;
use std::{borrow::Cow, fmt::Write};

pub(super) fn is_inline(kind: &str) -> bool {
    matches!(
        kind,
        "text"
            | "htmlInline"
            | "footnoteRef"
            | "hardBreak"
            | "inlineMath"
            | "pageLink"
            | "dateMention"
            | "image"
            | "fileAttachment"
    )
}

fn rank(mark: &DocMark) -> Option<usize> {
    [
        "link",
        "bold",
        "italic",
        "strike",
        "underline",
        "highlight",
        "textColor",
    ]
    .iter()
    .position(|s| *s == mark.kind)
}

fn attr<'a>(mark: &'a DocMark, key: &str) -> Option<&'a Value> {
    mark.attrs.as_ref()?.get(key)
}
fn shortcut(mark: &DocMark) -> bool {
    attr(mark, "shortcut").and_then(Value::as_bool) == Some(true)
}

fn same(a: &DocMark, b: &DocMark) -> bool {
    a.kind == b.kind
        && match a.kind.as_str() {
            "link" => {
                ["href", "title", "ref"]
                    .into_iter()
                    .all(|k| attr(a, k) == attr(b, k))
                    && (attr(a, "ref").and_then(Value::as_str).is_none()
                        || shortcut(a) == shortcut(b))
            }
            "highlight" | "textColor" => attr(a, "color") == attr(b, "color"),
            _ => true,
        }
}

fn mark_edge(out: &mut String, mark: &DocMark, opening: bool) {
    let palette = attr(mark, "color")
        .and_then(Value::as_str)
        .and_then(|key| PALETTE.iter().find(|p| p.0 == key));
    let word = match (mark.kind.as_str(), opening) {
        ("link", true) => "[",
        ("link", false) => {
            out.push(']');
            link_end(
                out,
                &text(attr(mark, "href"), ""),
                attr(mark, "title").and_then(Value::as_str),
                attr(mark, "ref").and_then(Value::as_str),
                shortcut(mark),
            );
            return;
        }
        ("bold", _) => "**",
        ("italic", _) => "*",
        ("strike", _) => "~~",
        ("underline", true) => "<u>",
        ("underline", false) => "</u>",
        ("highlight", true) if palette.is_some() => {
            let _ = write!(out, "<mark style=\"background: #{}\">", palette.unwrap().2);
            return;
        }
        ("highlight", false) if palette.is_some() => "</mark>",
        ("highlight", _) => "==",
        ("textColor", true) => {
            let _ = write!(
                out,
                "<span style=\"color: #{}\">",
                palette.unwrap_or(&PALETTE[0]).1
            );
            return;
        }
        ("textColor", false) => "</span>",
        _ => return,
    };
    out.push_str(word);
}

struct Segments<'a> {
    out: String,
    pending: String,
    open: Vec<&'a DocMark>,
    keep: usize,
}

impl<'a> Segments<'a> {
    fn transition(&mut self, marks: &[&'a DocMark]) {
        let count = self
            .open
            .iter()
            .zip(marks)
            .take_while(|(a, b)| same(a, b))
            .count();
        let shared = if self.pending.is_empty() {
            count
        } else {
            count.min(self.keep)
        };
        for mark in self.open.drain(shared..).rev() {
            mark_edge(&mut self.out, mark, false);
        }
        self.out.push_str(&self.pending);
        self.pending.clear();
        for mark in &marks[shared..] {
            mark_edge(&mut self.out, mark, true);
        }
        self.open.extend_from_slice(&marks[shared..]);
        self.keep = self.open.len();
    }
}

impl Writer<'_> {
    pub(super) fn inline(&self, nodes: &[DocNode], single_line: bool) -> String {
        let mut sink = Segments {
            out: String::new(),
            pending: String::new(),
            open: Vec::new(),
            keep: 0,
        };
        let mut marks: Vec<&DocMark> = Vec::new();
        let mut pending_break = None;
        for node in nodes {
            if node.kind == "hardBreak" {
                sink.transition(&[]);
                finish_line(&mut sink.out, pending_break);
                if single_line {
                    sink.out.push_str("<br>");
                } else {
                    pending_break = Some(sink.out.len());
                    sink.out.push_str("\\\n");
                }
                continue;
            }
            let marks_enabled = matches!(node.kind.as_str(), "text" | "htmlInline" | "footnoteRef");
            let data = match node.kind.as_str() {
                "text" => Cow::Borrowed(node.text.as_deref().unwrap_or("")),
                "htmlInline" => text(node.attr("html"), ""),
                "footnoteRef" => Cow::Owned(format!("[^{}]", text(node.attr("label"), ""))),
                "inlineMath" => Cow::Owned(format!(
                    "${}$",
                    text(node.attr("latex"), "").trim_matches(js_space)
                )),
                "dateMention" => Cow::Owned(format!("[[{}]]", text(node.attr("date"), ""))),
                "pageLink" => Cow::Owned(self.wiki(node)),
                _ => continue,
            };
            if data.is_empty() {
                continue;
            }
            marks.clear();
            let mut code = false;
            if marks_enabled {
                for mark in node.marks.iter().flatten() {
                    code |= mark.kind == "code" && node.kind == "text";
                    if rank(mark).is_some() {
                        marks.push(mark);
                    }
                }
                marks.sort_by_key(|mark| rank(mark));
            }
            if marks_enabled && (!marks.is_empty() || code || !sink.open.is_empty()) {
                let start = data.len() - data.trim_start_matches(js_space).len();
                let common = sink
                    .open
                    .iter()
                    .zip(&marks)
                    .take_while(|(a, b)| same(a, b))
                    .count();
                if start > 0 {
                    sink.keep = sink.keep.min(common);
                    sink.pending.push_str(&data[..start]);
                }
                if start == data.len() {
                    continue;
                }
                let core = data[start..].trim_end_matches(js_space);
                sink.transition(&marks);
                if code {
                    let ticks = "`".repeat(longest_ticks(core) + 1);
                    let pad = if core.starts_with('`') || core.ends_with('`') {
                        " "
                    } else {
                        ""
                    };
                    let _ = write!(sink.out, "{ticks}{pad}{core}{pad}{ticks}");
                } else if node.kind == "text" {
                    sink.out.push_str(&escape_text(core));
                } else {
                    sink.out.push_str(core);
                }
                sink.pending.push_str(&data[start + core.len()..]);
            } else {
                sink.transition(&[]);
                if node.kind == "text" {
                    sink.out.push_str(&escape_text(&data));
                } else {
                    sink.out.push_str(&data);
                }
            }
        }
        sink.transition(&[]);
        finish_line(&mut sink.out, pending_break);
        sink.out
    }

    fn wiki(&self, node: &DocNode) -> String {
        let named = string(node, "id")
            .filter(|id| !id.is_empty())
            .and_then(|id| self.0.link_target(id).or_else(|| self.0.title_of(id)));
        let label = text(node.attr("label"), "");
        let target = named
            .as_deref()
            .or_else(|| string(node, "target"))
            .unwrap_or(&label);
        let mut out = if super::flag(node, "embed") {
            "![[".to_owned()
        } else {
            "[[".to_owned()
        };
        out.extend(target.chars().filter(|c| !matches!(c, '[' | ']' | '|')));
        if let Some(anchor) = string(node, "anchor") {
            let _ = write!(out, "#{anchor}");
        }
        if let Some(alias) = string(node, "alias") {
            out.push('|');
            out.extend(alias.chars().filter(|c| !matches!(c, '[' | ']')));
        }
        out.push_str("]]");
        out
    }
}

pub(super) fn link_end(
    out: &mut String,
    dest: &str,
    title: Option<&str>,
    reference: Option<&str>,
    shortcut: bool,
) {
    if let Some(label) = reference {
        if !shortcut {
            let _ = write!(out, "[{label}]");
        }
        return;
    }
    out.push('(');
    if dest
        .chars()
        .any(|c| js_space(c) || matches!(c, '(' | ')' | '<' | '>'))
    {
        out.push('<');
        for c in dest.chars() {
            match c {
                '<' => out.push_str("%3C"),
                '>' => out.push_str("%3E"),
                _ => out.push(c),
            }
        }
        out.push('>');
    } else {
        out.push_str(dest);
    }
    if let Some(title) = title.filter(|s| !s.is_empty()) {
        out.push_str(" \"");
        for c in title.chars() {
            if matches!(c, '"' | '\\') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
    }
    out.push(')');
}

fn math_opener(s: &str) -> usize {
    let size = if s.starts_with("$$") { 2 } else { 1 };
    let payload = &s[size..];
    if payload.starts_with(js_space) || size == 2 && payload.starts_with('$') {
        return 0;
    }
    let end = payload
        .match_indices(&s[..size])
        .find_map(|(i, _)| (i == 0 || payload.as_bytes()[i - 1] != b'\\').then_some(i));
    if let Some(end) = end
        && end > 0
        && !payload[..end].ends_with(js_space)
        && (size == 2
            || !payload
                .as_bytes()
                .get(end + size)
                .is_some_and(u8::is_ascii_digit))
    {
        size
    } else {
        0
    }
}

fn entity(rest: &str) -> bool {
    let rest = rest.strip_prefix('#').unwrap_or(rest);
    rest.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && rest
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
            .starts_with(';')
}

/// Escapes Markdown inline syntax in plain text.
pub fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    let mut previous = '\0';
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|(_, c)| *c);
        let bmp_word = |c: char| c <= '\u{ffff}' && c.is_alphanumeric();
        let escaped = match c {
            '\\' | '*' | '`' | '<' => true,
            '_' => !(bmp_word(previous) && next.is_some_and(bmp_word)),
            '[' => next == Some('['),
            ']' => matches!(next, Some('(' | '[')),
            '&' => entity(&s[i + 1..]),
            '~' | '=' if next == Some(c) => {
                out.push('\\');
                out.push(c);
                out.push('\\');
                out.push(c);
                chars.next();
                previous = c;
                continue;
            }
            '$' => {
                let size = math_opener(&s[i..]);
                if size == 2 {
                    out.push_str("\\$\\$");
                    chars.next();
                    previous = c;
                    continue;
                }
                size == 1
            }
            _ => false,
        };
        if escaped {
            out.push('\\');
        }
        out.push(c);
        previous = c;
    }
    out
}

// Block parsing precedes inline parsing. Inspect each completed line, not the
// first text node: `1.` followed by bold ` Item` renders as `1. **Item**`.
// Replacing only the preceding break keeps this linear even for large pastes.
fn finish_line(out: &mut String, pending_break: Option<usize>) {
    let Some(at) = pending_break else { return };
    let start = at + "\\\n".len();
    let line = &out[start..];
    if line.is_empty()
        || line.starts_with([' ', '\t', '|', '<'])
        || line.trim_end().bytes().all(|b| matches!(b, b'=' | b'-'))
        || escape_position(line).is_some()
    {
        out.replace_range(at..start, "<br>");
    }
}

pub(super) fn protect_start(mut s: String) -> String {
    if let Some(at) = escape_position(&s) {
        s.insert(at, '\\');
    }
    s
}

fn escape_position(s: &str) -> Option<usize> {
    let trimmed = s.trim_start_matches(js_space);
    let offset = s.len() - trimmed.len();
    let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
    let escape_initial = trimmed.starts_with(['>'])
        || trimmed.starts_with("---")
        || trimmed.starts_with("$$")
        || ((1..=6).contains(&hashes)
            && (trimmed[hashes..].is_empty() || trimmed[hashes..].starts_with(js_space)))
        || trimmed
            .strip_prefix(['-', '+'])
            .is_some_and(list_marker_end)
        || trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
            .is_some_and(|(label, rest)| {
                !label.contains(['[', '\n', '\r']) && rest.starts_with(':')
            });
    if escape_initial {
        return Some(offset);
    }
    if offset == 0
        && s.strip_prefix('^')
            .is_some_and(|id| valid_id(id.trim_end_matches([' ', '\t', '\n', '\r'])))
    {
        return Some(0);
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0
        && trimmed[digits..]
            .strip_prefix(['.', ')'])
            .is_some_and(list_marker_end))
    .then_some(offset + digits)
}

// A marker followed by a space opens a list item, and so does a marker alone on its line: `-` on its own reads back
// as an empty bullet.
fn list_marker_end(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with(js_space)
}
