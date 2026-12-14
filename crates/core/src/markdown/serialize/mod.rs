//! Canonical body emission. Source-preserving edits live in `writeback`.

mod inline;

use super::{Namer, js_space, trailing_id, valid_id};
use crate::model::DocNode;
use serde_json::Value;
use std::{borrow::Cow, fmt::Write};

pub use inline::escape_text;

pub fn callout_icon(value: &str) -> Option<String> {
    let icon = value.trim_matches(js_space);
    (!icon.is_empty() && icon.encode_utf16().count() <= 16 && !icon.contains(['|', ']', '\n']))
        .then(|| icon.to_owned())
}

pub fn page_to_markdown(title: &str, doc: &DocNode, namer: &dyn Namer) -> String {
    let title = title.trim_matches(js_space);
    let title = if title.is_empty() {
        crate::model::UNTITLED
    } else {
        title
    };
    let mut out = format!("# {}\n", inline::escape_text(title));
    let body = doc_to_markdown(doc, namer);
    if !body.is_empty() {
        out.push('\n');
        out.push_str(&body);
    }
    out
}

pub fn doc_to_markdown(doc: &DocNode, namer: &dyn Namer) -> String {
    let mut out = serialize_blocks(doc.children(), namer);
    let mut definitions = String::new();
    let mut previous_multiline = None;
    for source in definition_sources(doc) {
        let multiline = source.contains('\n');
        if let Some(previous) = previous_multiline {
            definitions.push_str(if previous || multiline { "\n\n" } else { "\n" });
        }
        definitions.push_str(source);
        previous_multiline = Some(multiline);
    }
    if !definitions.is_empty() {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&definitions);
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

pub(super) fn definition_sources(doc: &DocNode) -> impl Iterator<Item = &str> {
    doc.attr("definitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|def| def.get("source").and_then(Value::as_str))
}

pub(crate) fn serialize_blocks(blocks: &[DocNode], namer: &dyn Namer) -> String {
    render_blocks(blocks, namer, None)
}

pub(super) fn render_blocks(
    blocks: &[DocNode],
    namer: &dyn Namer,
    list_markers: Option<&[u8]>,
) -> String {
    let body = Writer(namer, list_markers).blocks(blocks, true);
    let trimmed = body.trim_matches(js_space);
    if trimmed.len() == body.len() {
        body
    } else {
        trimmed.to_owned()
    }
}

pub(super) fn blank(node: &DocNode) -> bool {
    node.kind == "paragraph"
        && block_id(node).is_none()
        && node.children().iter().all(|child| {
            child.kind == "text"
                && child
                    .text
                    .as_deref()
                    .unwrap_or("")
                    .bytes()
                    .all(|b| matches!(b, b' ' | b'\t'))
        })
}

pub(super) fn block_id(node: &DocNode) -> Option<&str> {
    string(node, "blockId").filter(|id| valid_id(id))
}

fn string<'a>(node: &'a DocNode, key: &str) -> Option<&'a str> {
    node.attr(key).and_then(Value::as_str)
}
fn number(node: &DocNode, key: &str) -> Option<f64> {
    node.attr(key).and_then(Value::as_f64)
}
fn flag(node: &DocNode, key: &str) -> bool {
    node.attr(key).and_then(Value::as_bool) == Some(true)
}

fn text<'a>(value: Option<&'a Value>, default: &'a str) -> Cow<'a, str> {
    match value {
        None | Some(Value::Null) => Cow::Borrowed(default),
        Some(Value::String(s)) => Cow::Borrowed(s),
        Some(Value::Bool(b)) => Cow::Borrowed(if *b { "true" } else { "false" }),
        Some(Value::Number(n)) => Cow::Owned(n.as_f64().map_or_else(|| n.to_string(), js_number)),
        Some(Value::Array(values)) => Cow::Owned(
            values
                .iter()
                .map(|v| text(Some(v), ""))
                .collect::<Vec<_>>()
                .join(","),
        ),
        Some(Value::Object(_)) => Cow::Borrowed("[object Object]"),
    }
}

fn js_number(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let magnitude = value.abs();
    if !(1e-6..1e21).contains(&magnitude) {
        let mut s = format!("{value:e}");
        if let Some(i) = s.find('e')
            && s.as_bytes().get(i + 1) != Some(&b'-')
        {
            s.insert(i + 1, '+');
        }
        s
    } else if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

fn list(kind: &str) -> bool {
    matches!(kind, "bulletList" | "orderedList" | "taskList")
}

/// True when a Markdown reader would read `next`, written right after `previous` with the same marker,
/// as more items of `previous`: two lists of one kind in a row. A bullet list followed by a to-do
/// list is one Markdown list that reads back as the same two runs (FORMAT, `Group`).
pub(super) fn joins(previous: &DocNode, next: &DocNode) -> bool {
    list(&previous.kind)
        && previous.kind == next.kind
        && flag(previous, "checklist") == flag(next, "checklist")
}

/// Whether `node` takes the other marker of its kind, so that it stays a list of its own after
/// `previous` (the block before it and whether that block took the other marker).
fn alternate(previous: Option<(&DocNode, bool)>, node: &DocNode) -> bool {
    previous.is_some_and(|(previous, other)| !other && joins(previous, node))
}
fn ordered_start(node: &DocNode) -> f64 {
    number(node, "start").unwrap_or(1.0).trunc().max(0.0)
}

fn fence(body: &str, info: &str, length: usize) -> String {
    let delimiter = "`".repeat(length);
    format!("{delimiter}{info}\n{body}\n{delimiter}")
}

fn longest_ticks(body: &str) -> usize {
    let (mut longest, mut run) = (0, 0);
    for b in body.bytes() {
        run = if b == b'`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

fn quote(body: &str) -> String {
    let mut out = String::new();
    for (i, line) in body.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push('>');
        if !line.is_empty() {
            out.push(' ');
            out.push_str(line);
        }
    }
    out
}

// Canonical export normalizes list markers. Editing a source file instead
// needs the boundaries planned against its retained neighbours.
struct Writer<'a>(&'a dyn Namer, Option<&'a [u8]>);

impl Writer<'_> {
    fn blocks(&self, nodes: &[DocNode], top: bool) -> String {
        let stop = nodes
            .iter()
            .rposition(|node| !blank(node))
            .map_or(0, |i| i + 1);
        let mut out = String::new();
        let mut has_slot = false;
        let mut previous = None;
        for (index, node) in nodes[..stop].iter().enumerate() {
            let other = match self.1 {
                None => false,
                Some(markers) if top => matches!(markers[index], b'*' | b')'),
                Some(_) => alternate(previous, node),
            };
            let block = if blank(node) {
                "<br>".to_owned()
            } else {
                self.block(node, top, other)
            };
            if block.is_empty() && node.kind != "paragraph" {
                continue;
            }
            previous = Some((node, other));
            if has_slot {
                out.push_str("\n\n");
            }
            out.push_str(&block);
            has_slot = true;
        }
        out
    }

    /// `other` writes a list with the other marker of its kind (`alternate`).
    fn block(&self, node: &DocNode, top: bool, other: bool) -> String {
        let children = node.children();
        let mut out = match node.kind.as_str() {
            "paragraph" => inline::protect_start(self.inline(children, false)),
            "heading" => {
                let level = number(node, "level").unwrap_or(1.0).clamp(1.0, 6.0) as usize;
                let inside = self.inline(children, true);
                let mut header = format!("{} {inside}", "#".repeat(level));
                if !inside.is_empty()
                    && let Some(id) = block_id(node)
                {
                    let _ = write!(header, " ^{id}");
                }
                return header;
            }
            "blockquote" => quote(&self.blocks(children, false)),
            "callout" => {
                let tone = text(node.attr("tone"), "note");
                let kind = string(node, "kind")
                    .filter(|kind| !kind.is_empty())
                    .unwrap_or(&tone);
                let mut body = format!("[!{kind}");
                if let Some(icon) = string(node, "icon").and_then(callout_icon) {
                    let _ = write!(body, "|icon:{icon}");
                }
                if let Some(meta) = string(node, "meta").filter(|m| !m.is_empty()) {
                    let _ = write!(body, "|{meta}");
                }
                body.push(']');
                if let Some(fold @ ("+" | "-")) = string(node, "fold") {
                    body.push_str(fold);
                }
                if let Some(title) = string(node, "title").filter(|s| !s.is_empty()) {
                    let _ = write!(body, " {title}");
                }
                body.push('\n');
                body.push_str(&self.blocks(children, false));
                quote(&body)
            }
            kind if list(kind) => self.list(node, other),
            "codeBlock" => {
                let code: String = children.iter().filter_map(|n| n.text.as_deref()).collect();
                fence(
                    &code,
                    string(node, "language").unwrap_or(""),
                    (longest_ticks(&code) + 1).max(3),
                )
            }
            "htmlEmbed" => {
                let html = string(node, "html").unwrap_or("");
                fence(html, "html embed", (longest_ticks(html) + 1).max(3))
            }
            "button" => {
                let json = string(node, "json").unwrap_or("");
                let compact = serde_json::from_str::<Value>(json).map(|v| v.to_string());
                fence(compact.as_deref().unwrap_or(json), "button", 3)
            }
            "horizontalRule" => "---".into(),
            "tableOfContents" => "<!-- toc -->".into(),
            "blockMath" => format!(
                "$$\n{}\n$$",
                text(node.attr("latex"), "").trim_matches(js_space)
            ),
            "rawBlock" => text(node.attr("text"), "").into_owned(),
            "columns" => self.columns(children),
            "details" => self.details(node),
            "figure" => self.figure(node),
            "image" | "fileAttachment" => self.media(node),
            "table" => self.table(node),
            _ => self.inline(children, false),
        };
        if !out.is_empty()
            && let Some(id) = block_id(node)
        {
            if trailing_id(&node.kind) {
                let _ = write!(out, " ^{id}");
            } else if top {
                let _ = write!(out, "\n\n^{id}");
            }
        }
        out
    }

    fn list(&self, list_node: &DocNode, other: bool) -> String {
        let mut out = String::new();
        // A checklist has no other marker: `+` is what makes it one (TASK-7).
        let bullet = if other { '*' } else { '-' };
        for (index, item) in list_node.children().iter().enumerate() {
            let (marker, indent) = match list_node.kind.as_str() {
                "orderedList" => {
                    let delim = if other { ')' } else { '.' };
                    let marker = format!(
                        "{}{delim} ",
                        js_number(ordered_start(list_node) + index as f64)
                    );
                    let indent = marker.len();
                    (marker, indent)
                }
                "taskList" => {
                    let state = if flag(item, "checked") {
                        'x'
                    } else {
                        string(item, "state")
                            .and_then(|s| {
                                let mut chars = s.chars();
                                let c = chars.next()?;
                                (chars.next().is_none()
                                    && !js_space(c)
                                    && !matches!(c, '[' | ']' | '^'))
                                .then_some(c)
                            })
                            .unwrap_or(' ')
                    };
                    let bullet = if flag(list_node, "checklist") {
                        '+'
                    } else {
                        bullet
                    };
                    (format!("{bullet} [{state}] "), 2)
                }
                _ => (format!("{bullet} "), 2),
            };
            let mut body = String::new();
            let mut children = item.children();
            if list_node.kind == "bulletList"
                && children.first().is_some_and(blank)
                && children
                    .get(1)
                    .is_some_and(|n| matches!(n.kind.as_str(), "image" | "fileAttachment"))
            {
                children = &children[1..];
            }
            let mut previous = None;
            for (i, child) in children.iter().enumerate() {
                if i > 0 {
                    body.push_str(if list(&child.kind) { "\n" } else { "\n\n" });
                }
                let other = self.1.is_some() && alternate(previous, child);
                if i == 0 && list_node.kind == "bulletList" && blank(child) {
                    body.push_str("<br>");
                } else {
                    body.push_str(&self.block(child, false, other));
                }
                previous = Some((child, other));
            }
            if index > 0 {
                out.push('\n');
            }
            out.push_str(&marker);
            for (i, line) in body.split('\n').enumerate() {
                if i > 0 {
                    out.push('\n');
                    if !line.is_empty() {
                        out.extend(std::iter::repeat_n(' ', indent));
                    }
                }
                out.push_str(line);
            }
        }
        out
    }

    fn columns(&self, slots: &[DocNode]) -> String {
        let mut out = "<div data-columns>\n".to_owned();
        for (i, column) in slots.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str("<div data-column");
            if let Some(w) = number(column, "width").filter(|w| w.is_finite() && *w > 0.0) {
                let _ = write!(out, " data-width=\"{w}\"");
            }
            let _ = write!(
                out,
                ">\n\n{}\n\n</div>",
                self.blocks(column.children(), false)
            );
        }
        out.push_str("\n</div>");
        out
    }

    fn details(&self, node: &DocNode) -> String {
        let slots = node.children();
        let mut heading = String::new();
        if let Some(slot) = slots.first() {
            heading = self
                .inline(slot.children(), false)
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            if let Some(level) =
                number(slot, "level").filter(|l| l.fract() == 0.0 && (1.0..=6.0).contains(l))
            {
                heading = format!("<h{level}>{heading}</h{level}>");
            }
        }
        let open = if flag(node, "open") { " open" } else { "" };
        let body = slots
            .get(1)
            .map_or_else(String::new, |n| self.blocks(n.children(), false));
        format!("<details{open}>\n<summary>{heading}</summary>\n\n{body}\n\n</details>")
    }

    fn figure(&self, node: &DocNode) -> String {
        let align = match string(node, "align") {
            Some("left") => " data-align=\"left\"",
            Some("center") => " data-align=\"center\"",
            Some("right") => " data-align=\"right\"",
            _ => "",
        };
        let image = node
            .children()
            .iter()
            .find(|c| c.kind == "image")
            .map_or_else(String::new, |c| self.media(c));
        let caption = node
            .children()
            .iter()
            .find(|c| c.kind == "figcaption")
            .map_or_else(String::new, |c| self.inline(c.children(), false));
        format!(
            "<figure{align}>\n\n{image}\n\n<figcaption>\n\n{caption}\n\n</figcaption>\n\n</figure>"
        )
    }

    fn media(&self, node: &DocNode) -> String {
        if node.kind == "image" {
            let path = string(node, "fileId").and_then(|id| self.0.file_path(id));
            let path = path
                .as_deref()
                .or_else(|| string(node, "src"))
                .unwrap_or("");
            let alt = text(node.attr("alt"), "").replace(['[', ']'], "");
            if path.is_empty() && string(node, "ref").is_none() {
                return if alt.is_empty() {
                    "*[image]*".into()
                } else {
                    format!("*[image: {alt}]*")
                };
            }
            let mut result = format!("![{alt}");
            if let Some(width) = number(node, "width").filter(|w| (40.0..=4000.0).contains(w)) {
                let _ = write!(result, "|{}", width.round());
            }
            result.push(']');
            inline::link_end(
                &mut result,
                path,
                string(node, "title"),
                string(node, "ref"),
                flag(node, "shortcut"),
            );
            result
        } else {
            let label = inline::escape_text(&text(node.attr("name"), "file"));
            let id = text(node.attr("fileId"), "");
            if let Some(path) = self.0.file_path(&id).filter(|p| !p.is_empty()) {
                let mut out = format!("[{label}]");
                inline::link_end(&mut out, &path, None, None, false);
                out
            } else {
                format!("*[attachment: {label}]*")
            }
        }
    }

    fn table(&self, node: &DocNode) -> String {
        let rows = node.children();
        if rows.is_empty() {
            return String::new();
        }
        let width = rows
            .iter()
            .map(|r| r.children().len())
            .max()
            .unwrap_or(0)
            .max(1);
        let mut out = String::new();
        if let Some(widths) = node
            .attr("widths")
            .and_then(Value::as_array)
            .filter(|ws| ws.len() == width)
        {
            let ints: Option<Vec<_>> = widths
                .iter()
                .map(|w| w.as_u64().filter(|n| *n > 0))
                .collect();
            if let Some(ints) = ints {
                out.push_str("<!-- table-widths: ");
                for (i, w) in ints.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "{w}");
                }
                out.push_str(" -->\n");
            }
        }
        if rows.len() > 1
            && rows[1..].iter().all(|r| {
                r.children()
                    .first()
                    .is_some_and(|c| c.kind == "tableHeader")
            })
        {
            out.push_str("<!-- header-column -->\n");
        }
        let align = node.attr("align").and_then(Value::as_array);
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            out.push('|');
            for i in 0..width {
                out.push(' ');
                if let Some(cell) = row.children().get(i) {
                    let body = self.cell_blocks(cell.children());
                    let mut previous = '\0';
                    for c in body.trim_matches(js_space).chars() {
                        if c == '|' && previous != '\\' {
                            out.push('\\');
                        }
                        out.push(c);
                        previous = c;
                    }
                }
                out.push_str(" |");
            }
            if index == 0 {
                out.push_str("\n|");
                for i in 0..width {
                    out.push_str(match align.and_then(|a| a.get(i)).and_then(Value::as_str) {
                        Some("left") => " :--- |",
                        Some("right") => " ---: |",
                        Some("center") => " :---: |",
                        _ => " --- |",
                    });
                }
            }
        }
        out
    }

    fn cell_blocks(&self, nodes: &[DocNode]) -> String {
        let mut body = String::new();
        let mut previous = None;
        for child in nodes {
            let nested = list(&child.kind);
            if previous == Some(false) && !nested {
                body.push_str("<br>");
            }
            body.push_str(&self.cell_block(child));
            previous = Some(nested);
        }
        body
    }

    fn cell_block(&self, node: &DocNode) -> String {
        match node.kind.as_str() {
            "image" | "fileAttachment" => self.media(node),
            kind if list(kind) => {
                let (tag, mut out) = match kind {
                    "orderedList" => {
                        let start = ordered_start(node);
                        (
                            "ol",
                            if start == 1.0 {
                                "<ol>".into()
                            } else {
                                format!("<ol start=\"{}\">", js_number(start))
                            },
                        )
                    }
                    "taskList" if flag(node, "checklist") => (
                        "ul",
                        "<ul data-type=\"taskList\" data-checklist=\"true\">".into(),
                    ),
                    "taskList" => ("ul", "<ul data-type=\"taskList\">".into()),
                    _ => ("ul", "<ul>".into()),
                };
                for item in node.children() {
                    if kind == "taskList" {
                        let _ = write!(out, "<li data-checked=\"{}\">", flag(item, "checked"));
                    } else {
                        out.push_str("<li>");
                    }
                    out.push_str(&self.cell_blocks(item.children()));
                    out.push_str("</li>");
                }
                let _ = write!(out, "</{tag}>");
                out
            }
            _ if node.children().iter().all(|c| inline::is_inline(&c.kind)) => {
                self.inline(node.children(), true)
            }
            _ => self.cell_blocks(node.children()),
        }
    }
}
