//! Edit source units, preserve their surroundings, and check the reopened shape.

use super::{
    Namer, Resolver,
    serialize::{blank, block_id, definition_sources, joins, render_blocks},
    trailing_id,
};
use crate::{
    envelope::{LIMITS, Page, SpanKind, parse_page},
    model::DocNode,
};
use serde_json::Value;
use std::borrow::Cow;
use std::ops::Range;

pub(crate) use super::serialize::serialize_blocks;

#[derive(Debug, PartialEq, Eq)]
pub enum WriteBackError {
    Unreadable,
    BlockSequence,
}

pub(crate) struct BaseView<'a> {
    pub(crate) units: Vec<Unit>,
    pub(crate) eol: &'static str,
    pub(crate) placeholder: bool,
    pub(crate) unit_of_block: Vec<usize>,
    bytes: &'a [u8],
    body: usize,
}

pub(crate) struct Unit {
    pub(crate) range: Range<usize>,
    pub(crate) blocks: Range<usize>,
    pub(crate) group: bool,
    pub(crate) parts: SpanParts,
}

pub(crate) struct SpanParts {
    lead: usize,
    last_text: usize,
    tail: usize,
    retained: Vec<Range<usize>>,
    inline: bool,
}

impl<'a> BaseView<'a> {
    pub(crate) fn new(bytes: &'a [u8], page: &Page) -> Option<Self> {
        let blocks = page.doc.as_ref()?.children();
        let placeholder = blocks.len() == 1
            && blocks[0].kind == "paragraph"
            && blocks[0].content.is_none()
            && block_id(&blocks[0]).is_none();
        let mut units = Vec::new();
        let mut unit_of_block = vec![0; blocks.len()];
        let mut body = 0;
        for span in &page.spans {
            let (indexes, group) = match &span.kind {
                SpanKind::Bom | SpanKind::Frontmatter => {
                    body = span.range.end;
                    continue;
                }
                SpanKind::Block(i) => (*i..i + 1, false),
                SpanKind::Group(indices) => (*indices.first()?..indices.last()? + 1, true),
                SpanKind::Opaque => return None,
            };
            for index in indexes.clone() {
                *unit_of_block.get_mut(index)? = units.len();
            }
            let source = bytes.get(span.range.clone())?;
            let inline = span.range.end < bytes.len() && !break_end(source) && !source.is_empty();
            let parts = split_span(source, inline);
            units.push(Unit {
                range: span.range.clone(),
                blocks: indexes,
                group,
                parts,
            });
        }
        if units.is_empty() {
            return None;
        }
        let lf = bytes.iter().filter(|b| **b == b'\n').count();
        let crlf = bytes.windows(2).filter(|b| *b == b"\r\n").count();
        let eol = if crlf > lf / 2 { "\r\n" } else { "\n" };
        Some(Self {
            units,
            eol,
            placeholder,
            unit_of_block,
            bytes,
            body,
        })
    }

    pub(crate) fn span(&self, unit: usize) -> &'a [u8] {
        &self.bytes[self.units[unit].range.clone()]
    }
}

#[derive(Clone, Default)]
pub(crate) enum Edit {
    #[default]
    Keep,
    Replace(String),
    Delete,
    Bytes(Vec<u8>),
}

#[derive(Clone, Default)]
pub(crate) struct UnitEdit {
    pub(crate) before: Vec<String>,
    pub(crate) edit: Edit,
    pub(crate) after: Vec<String>,
}

#[derive(Default)]
pub(crate) struct UnitIntent {
    pub(crate) before: Vec<DocNode>,
    pub(crate) own: Vec<DocNode>,
    pub(crate) after: Vec<DocNode>,
}

impl UnitIntent {
    pub(crate) fn nodes(&self) -> impl Iterator<Item = &DocNode> {
        self.before.iter().chain(&self.own).chain(&self.after)
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct Sig {
    kind: String,
    items: Option<usize>,
    checklist: bool,
    id: Option<String>,
}

pub(crate) fn real_sigs(blocks: &[DocNode]) -> Vec<Sig> {
    let end = blocks
        .iter()
        .rposition(|node| !blank(node))
        .map_or(0, |i| i + 1);
    blocks[..end]
        .iter()
        .map(|node| Sig {
            kind: node.kind.clone(),
            items: matches!(
                node.kind.as_str(),
                "bulletList" | "taskList" | "orderedList"
            )
            .then(|| node.children().len()),
            checklist: node.attr("checklist").and_then(Value::as_bool) == Some(true),
            id: block_id(node).map(str::to_owned),
        })
        .collect()
}

pub(crate) struct Fragment {
    pub(crate) bytes: Vec<u8>,
    pub(crate) page: Page,
    pub(crate) offset: usize,
}

impl Fragment {
    pub(crate) fn sigs(&self) -> Vec<Sig> {
        self.page
            .doc
            .as_ref()
            .map_or_else(Vec::new, |doc| real_sigs(doc.children()))
    }
}

pub(crate) fn parse_fragment(text: &str, resolver: &dyn Resolver) -> Fragment {
    // A blank line prevents YAML recognition; unlike a visible sentinel it does not interfere
    // with setext headings or the fragment's first rendered unit.
    let mut bytes = Vec::with_capacity(text.len() + 1);
    bytes.push(b'\n');
    bytes.extend_from_slice(text.as_bytes());
    let page = parse_page(&bytes, resolver, LIMITS);
    Fragment {
        bytes,
        page,
        offset: 1,
    }
}

pub(crate) fn trimmed_text(text: &str, eol: &str) -> Vec<u8> {
    let text = text.trim_matches(['\n', '\r']);
    let mut out = Vec::with_capacity(text.len());
    let mut tail = text.as_bytes();
    while let Some(i) = tail.iter().position(|b| matches!(b, b'\r' | b'\n')) {
        out.extend_from_slice(&tail[..i]);
        out.extend_from_slice(eol.as_bytes());
        tail = &tail[i + if tail[i..].starts_with(b"\r\n") { 2 } else { 1 }..];
    }
    out.extend_from_slice(tail);
    out
}

#[derive(Clone, Copy)]
struct Line {
    start: usize,
    text_end: usize,
    end: usize,
}

fn lines(source: &[u8]) -> impl Iterator<Item = Line> + '_ {
    let mut current = 0;
    std::iter::from_fn(move || {
        if current == source.len() {
            return None;
        }
        let start = current;
        let text_end = source[start..]
            .iter()
            .position(|b| matches!(b, b'\r' | b'\n'))
            .map_or(source.len(), |i| start + i);
        current = text_end
            + if source[text_end..].starts_with(b"\r\n") {
                2
            } else {
                usize::from(text_end < source.len())
            };
        Some(Line {
            start,
            text_end,
            end: current,
        })
    })
}

fn horizontal(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}
fn strip_left(s: &[u8]) -> &[u8] {
    &s[s.iter().take_while(|b| horizontal(**b)).count()..]
}
fn strip_right(s: &[u8]) -> &[u8] {
    &s[..s.iter().rposition(|b| !horizontal(*b)).map_or(0, |i| i + 1)]
}
fn break_end(s: &[u8]) -> bool {
    matches!(s.last(), Some(b'\r' | b'\n'))
}

fn header_boundary(s: &[u8]) -> bool {
    let s = strip_right(strip_left(s));
    let hashes = s.iter().take_while(|b| **b == b'#').count();
    (1..=6).contains(&hashes) && s.get(hashes).is_none_or(|b| horizontal(*b))
        || (!s.is_empty() && (s.iter().all(|b| *b == b'=') || s.iter().all(|b| *b == b'-')))
        || b"*-_".iter().copied().any(|mark| {
            s.iter().all(|b| *b == mark || horizontal(*b))
                && s.iter().filter(|b| **b == mark).count() >= 3
        })
}

fn def_start(line: &[u8]) -> Option<(bool, bool)> {
    let line = strip_left(line).strip_prefix(b"[")?;
    let mut quote = false;
    for (i, b) in line.iter().enumerate() {
        if quote {
            quote = false;
            continue;
        }
        match b {
            b'\\' => quote = true,
            b'[' => return None,
            b']' if i > 0 && line.get(i + 1) == Some(&b':') => {
                return Some((line[0] == b'^', strip_left(&line[i + 2..]).is_empty()));
            }
            b']' => return None,
            _ => {}
        }
    }
    None
}

fn split_span(source: &[u8], inline: bool) -> SpanParts {
    let rows: Vec<_> = lines(source).collect();
    let mut lead = 0;
    for line in &rows {
        if line.text_end == line.end || !strip_left(&source[line.start..line.text_end]).is_empty() {
            break;
        }
        lead = line.end;
    }
    let mut last_text = lead;
    let mut tail = lead;
    let mut retained = Vec::<Range<usize>>::new();
    let mut previous = &b""[..];
    let mut fenced = None;
    let mut i = 0;
    while i < rows.len() {
        let line = rows[i];
        let raw = &source[line.start..line.text_end];
        let text = strip_left(raw);
        let first = text.first().copied().filter(|b| matches!(b, b'`' | b'~'));
        if let Some(first) = first {
            let length = text.iter().take_while(|b| **b == first).count();
            match fenced {
                None if length >= 3 => fenced = Some((first, length)),
                Some((marker, old))
                    if marker == first
                        && length >= old
                        && strip_left(&text[length..]).is_empty() =>
                {
                    fenced = None;
                }
                _ => {}
            }
        }
        if fenced.is_none()
            && let Some((foot, empty)) = def_start(raw)
            && (previous.is_empty()
                || !foot
                    && (header_boundary(previous)
                        || i.checked_sub(1).is_some_and(|before| {
                            retained
                                .last()
                                .is_some_and(|run| run.end == rows[before].text_end)
                        })))
        {
            let mut end = i;
            let mut expects_dest = empty && !foot;
            let mut next = i + 1;
            while let Some(row) = rows.get(next) {
                let raw = &source[row.start..row.text_end];
                let value = strip_left(raw);
                let indent = raw.len() - value.len();
                if value.is_empty() {
                    next += 1;
                    continue;
                }
                let separated = next > end + 1;
                if expects_dest && !separated
                    || indent > 0 && (foot || matches!(value[0], b'"' | b'\'' | b'('))
                {
                    if def_start(raw).is_some() {
                        break;
                    }
                    end = next;
                    expects_dest = false;
                    next += 1;
                } else if foot
                    && !separated
                    && !header_boundary(value)
                    && !value.starts_with(b">")
                    && def_start(raw).is_none()
                {
                    end = next;
                    next += 1;
                } else {
                    break;
                }
            }
            let range = line.start..rows[end].text_end;
            // A damaged definition-like line still belongs to the editable content.
            // In particular, extra text after its title cannot turn the line into a
            // retained definition and hide the first block from ID insertion.
            if foot
                || std::str::from_utf8(strip_left(&source[range.clone()]))
                    .is_ok_and(super::parse::starts_with_definition)
            {
                tail = range.end;
                retained.push(range);
                previous = &source[rows[end].start..rows[end].text_end];
                i = end + 1;
                continue;
            }
        }
        if !text.is_empty() {
            last_text = line.start + strip_right(raw).len();
            tail = if inline && i + 1 == rows.len() {
                last_text
            } else {
                line.text_end
            };
        }
        previous = text;
        i += 1;
    }
    SpanParts {
        lead,
        last_text,
        tail,
        retained,
        inline,
    }
}

fn text_boundary(out: &mut Vec<u8>, eol: &[u8]) {
    let mut count = 0;
    let mut bytes = out.as_slice();
    while count < 2 {
        if let Some(before) = bytes.strip_suffix(b"\r\n") {
            bytes = before;
        } else if break_end(bytes) {
            bytes = &bytes[..bytes.len() - 1];
        } else {
            break;
        }
        count += 1;
    }
    for _ in count..2 {
        out.extend_from_slice(eol);
    }
}

pub(crate) fn assemble(view: &BaseView<'_>, edits: &[UnitEdit]) -> Vec<u8> {
    assemble_edits(view, edits, true)
}

fn append_retained(
    out: &mut Vec<u8>,
    ranges: &[Range<usize>],
    span: &[u8],
    replacement: &[u8],
    eol: &[u8],
    body: usize,
) {
    let mut previous = None;
    for range in ranges {
        let source = &span[range.clone()];
        // WB-7: a run that already occurs anywhere in the replacement is not added again.
        if !source.is_empty() && replacement.windows(source.len()).any(|sub| sub == source) {
            continue;
        }
        if let Some(end) = previous {
            out.extend_from_slice(&span[end..range.start]);
        } else if out.len() > body {
            text_boundary(out, eol);
        }
        out.extend_from_slice(source);
        previous = Some(range.end);
    }
}

fn without_retained(out: &mut Vec<u8>, span: &[u8], ranges: &[Range<usize>]) {
    let mut seen = 0;
    for run in ranges {
        let beginning = run.start;
        out.extend_from_slice(&span[seen..beginning]);
        let mut after = run.end;
        let n = trailing_breaks(out);
        while n + trailing_breaks(&span[run.end..after]) < 2
            && after < span.len()
            && matches!(span[after], b'\r' | b'\n')
        {
            out.push(span[after]);
            after += 1;
        }
        after += span[after..]
            .iter()
            .take_while(|b| matches!(b, b'\r' | b'\n'))
            .count();
        seen = after;
    }
    out.extend_from_slice(&span[seen..]);
}

fn trailing_breaks(mut s: &[u8]) -> usize {
    let mut n = 0;
    while break_end(s) {
        s = s.strip_suffix(b"\r\n").unwrap_or(&s[..s.len() - 1]);
        n += 1;
    }
    n
}

fn assemble_edits(view: &BaseView<'_>, edits: &[UnitEdit], retain: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(view.bytes.len());
    out.extend_from_slice(&view.bytes[..view.body]);
    let eol = view.eol.as_bytes();
    let mut seam = false;
    let mut inline_next = false;
    let mut eof_append = false;
    for (i, (unit, edit)) in view.units.iter().zip(edits).enumerate() {
        let span = view.span(i);
        let parts = &unit.parts;
        let end = i + 1 == view.units.len();
        if view.placeholder && (!edit.before.is_empty() || !edit.after.is_empty()) {
            out.extend_from_slice(&span[..parts.lead]);
            let mut start = true;
            for added in edit.before.iter().chain(&edit.after) {
                if !start {
                    text_boundary(&mut out, eol);
                }
                out.extend_from_slice(&trimmed_text(added, view.eol));
                start = false;
            }
            if retain && !parts.retained.is_empty() {
                append_retained(&mut out, &parts.retained, span, &[], eol, view.body);
                out.extend_from_slice(&span[parts.tail..]);
            }
            if !break_end(&out) {
                out.extend_from_slice(eol);
            }
            continue;
        }
        for added in &edit.before {
            if out.len() > view.body {
                text_boundary(&mut out, eol);
            }
            out.extend_from_slice(&trimmed_text(added, view.eol));
            seam = true;
            inline_next = false;
        }
        {
            let apply_seam = |out: &mut Vec<u8>| {
                if seam && !inline_next && out.len() > view.body && !span.starts_with(b"\n\n") {
                    text_boundary(out, eol);
                }
            };
            match &edit.edit {
                Edit::Keep => {
                    if !span.is_empty() {
                        apply_seam(&mut out);
                    }
                    if retain {
                        out.extend_from_slice(span);
                    } else {
                        without_retained(&mut out, span, &parts.retained);
                    }
                    seam = false;
                }
                Edit::Bytes(bytes) => {
                    apply_seam(&mut out);
                    out.extend_from_slice(bytes);
                    seam = false;
                }
                Edit::Delete => {
                    if retain && !parts.retained.is_empty() {
                        append_retained(&mut out, &parts.retained, span, &[], eol, view.body);
                        out.extend_from_slice(&span[parts.tail..]);
                        seam = true;
                    }
                    inline_next = false;
                }
                Edit::Replace(text) => {
                    apply_seam(&mut out);
                    let replacement = trimmed_text(text, view.eol);
                    out.extend_from_slice(&span[..parts.lead]);
                    out.extend_from_slice(&replacement);
                    if retain {
                        append_retained(
                            &mut out,
                            &parts.retained,
                            span,
                            &replacement,
                            eol,
                            view.body,
                        );
                        out.extend_from_slice(&span[parts.tail..]);
                    } else if parts.retained.is_empty() {
                        out.extend_from_slice(&span[parts.tail..]);
                    } else {
                        let extra = &span[parts.tail..];
                        let width = if extra.starts_with(b"\r\n") {
                            2
                        } else {
                            usize::from(
                                break_end(&span[..parts.tail])
                                    || extra.starts_with(b"\n")
                                    || extra.starts_with(b"\r"),
                            )
                        };
                        out.extend_from_slice(&extra[..width.min(extra.len())]);
                        if parts.last_text == parts.lead && !replacement.is_empty() {
                            out.extend_from_slice(eol);
                        }
                    }
                    if view.placeholder && !break_end(&out) && !replacement.is_empty() {
                        out.extend_from_slice(eol);
                    }
                    if !end && !parts.inline && !replacement.is_empty() {
                        text_boundary(&mut out, eol);
                    }
                    seam = !out.is_empty();
                    inline_next = parts.inline;
                }
            }
        }
        for added in &edit.after {
            if out.len() > view.body {
                text_boundary(&mut out, eol);
            }
            out.extend_from_slice(&trimmed_text(added, view.eol));
            seam = true;
            inline_next = false;
            eof_append = end;
        }
    }
    if eof_append && break_end(view.bytes) && !break_end(&out) {
        out.extend_from_slice(eol);
    }
    out
}

pub(crate) fn insert_block_id(
    span: &[u8],
    parts: &SpanParts,
    kind: &str,
    id: &str,
    eol: &str,
) -> Option<Vec<u8>> {
    if parts.last_text == parts.lead {
        return None;
    }
    let mut position = parts.last_text;
    if kind == "heading" {
        let last = lines(&span[..position]).last()?;
        let label = &span[last.start..position];
        let body = strip_left(label);
        if body.starts_with(b"#") {
            let hashes = label.iter().rev().take_while(|b| **b == b'#').count();
            if hashes > 0
                && label
                    .len()
                    .checked_sub(hashes + 1)
                    .and_then(|i| label.get(i))
                    .is_some_and(|b| horizontal(*b))
            {
                position = last.start + strip_right(&label[..label.len() - hashes]).len();
            }
        } else if !body.is_empty()
            && (body.iter().all(|b| *b == b'-') || body.iter().all(|b| *b == b'='))
        {
            let line = lines(&span[..last.start]).last()?;
            position = line.start + strip_right(&span[line.start..line.text_end]).len();
        }
    } else if !trailing_id(kind) {
        position += span[position..]
            .iter()
            .take_while(|b| horizontal(**b))
            .count();
    }
    let mut bytes = Vec::with_capacity(span.len() + id.len() + 6);
    bytes.extend_from_slice(&span[..position]);
    if trailing_id(kind) {
        bytes.push(b' ');
    } else {
        bytes.extend_from_slice(eol.as_bytes());
        bytes.extend_from_slice(eol.as_bytes());
    }
    bytes.push(b'^');
    bytes.extend_from_slice(id.as_bytes());
    bytes.extend_from_slice(&span[position..]);
    Some(bytes)
}

/// Plan across source-unit boundaries. An edited list can be immediately
/// beside a byte-preserved one, so alternating inside each replacement alone
/// is insufficient. Prefer changing a replacement over rewriting a neighbour.
fn list_markers(
    view: &BaseView<'_>,
    alignment: &[Option<usize>],
    new: &[DocNode],
    keep: &mut [bool],
) -> Vec<u8> {
    let mut markers: Vec<_> = new
        .iter()
        .map(|node| match node.kind.as_str() {
            "orderedList" => b'.',
            "bulletList" | "taskList" => b'-',
            _ => 0,
        })
        .collect();
    if !markers.iter().any(|&m| m != 0) {
        return markers;
    }
    let mut retained = vec![None; new.len()];
    let mut next = 0;
    for (i, unit) in view.units.iter().enumerate() {
        // Only the first source unit of a changed run gives it a delimiter.
        // Its old index need not equal its new one after an insertion or move.
        let start = if keep[i] {
            let start = alignment[unit.blocks.start].unwrap();
            next = start + unit.blocks.len();
            start
        } else if i == 0 || keep[i - 1] {
            next
        } else {
            continue;
        };
        if markers.get(start).is_none_or(|&m| m == 0) {
            continue;
        }
        let source = strip_left(&view.span(i)[unit.parts.lead..]);
        let marker = source.get(source.iter().take_while(|b| b.is_ascii_digit()).count());
        if keep[i] {
            for j in start..start + unit.blocks.len() {
                retained[j] = Some(i);
                if markers[j] != 0
                    && let Some(&m) = marker
                {
                    markers[j] = m;
                }
            }
        } else if marker == Some(&b')') && markers[start] == b'.' {
            markers[start] = b')';
        }
    }
    for i in 1..new.len() {
        if markers[i] == 0 || markers[i] != markers[i - 1] || !joins(&new[i - 1], &new[i]) {
            continue;
        }
        let other = match markers[i] {
            b'-' => b'*',
            b'*' | b'+' => b'-',
            b'.' => b')',
            b')' => b'.',
            _ => continue,
        };
        if retained[i].is_some()
            && retained[i - 1].is_none()
            && (i == 1 || markers[i - 2] != other || !joins(&new[i - 2], &new[i - 1]))
        {
            markers[i - 1] = other;
        } else {
            markers[i] = other;
            if let Some(unit) = retained[i].take() {
                keep[unit] = false;
            }
        }
    }
    markers
}

/// Retain the aligned ends even when the middle would exceed the matching budget.
fn match_blocks(old: &[DocNode], new: &[DocNode]) -> Vec<Option<usize>> {
    let mut result = vec![None; old.len()];
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    for (i, entry) in result.iter_mut().take(prefix).enumerate() {
        *entry = Some(i);
    }
    for (i, entry) in result.iter_mut().rev().take(suffix).enumerate() {
        *entry = Some(new.len() - 1 - i);
    }
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    if a.is_empty() || b.is_empty() || a.len().saturating_mul(b.len()) > 4_000_000 {
        return result;
    }
    let width = b.len() + 1;
    let mut lengths = vec![0_u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let at = i * width + j;
            lengths[at] = if a[i] == b[j] {
                lengths[at + width + 1] + 1
            } else {
                lengths[at + 1].max(lengths[at + width])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            result[prefix + i] = Some(prefix + j);
            i += 1;
            j += 1;
        } else if lengths[(i + 1) * width + j] >= lengths[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    result
}

pub fn write_back(
    base_bytes: &[u8],
    base_page: &Page,
    new_doc: &DocNode,
    namer: &dyn Namer,
    resolver: &dyn Resolver,
) -> Result<Vec<u8>, WriteBackError> {
    write_back_inner(base_bytes, base_page, new_doc, namer, resolver).map(|(bytes, _)| bytes)
}

/// Also returns the parsed tree used by the block-sequence guard. The editor session uses
/// it to separate normalization by the serializer from subsequent changes to the file.
pub fn write_back_with_readback(
    base_bytes: &[u8],
    base_page: &Page,
    new_doc: &DocNode,
    namer: &dyn Namer,
    resolver: &dyn Resolver,
) -> Result<(Vec<u8>, DocNode), WriteBackError> {
    write_back_inner(base_bytes, base_page, new_doc, namer, resolver)
        .map(|(bytes, doc)| (bytes, doc.into_owned()))
}

fn write_back_inner<'a>(
    base_bytes: &[u8],
    base_page: &'a Page,
    new_doc: &DocNode,
    namer: &dyn Namer,
    resolver: &dyn Resolver,
) -> Result<(Vec<u8>, Cow<'a, DocNode>), WriteBackError> {
    let old_doc = base_page.doc.as_ref().ok_or(WriteBackError::Unreadable)?;
    if old_doc == new_doc {
        return Ok((base_bytes.to_vec(), Cow::Borrowed(old_doc)));
    }
    let view = BaseView::new(base_bytes, base_page).ok_or(WriteBackError::Unreadable)?;
    let new = new_doc.children();
    let alignment = match_blocks(old_doc.children(), new);
    let mut keep: Vec<bool> = view
        .units
        .iter()
        .map(|unit| {
            alignment[unit.blocks.start].is_some_and(|j| {
                unit.blocks
                    .clone()
                    .enumerate()
                    .all(|(index, block)| alignment[block] == Some(j + index))
            })
        })
        .collect();
    let markers = list_markers(&view, &alignment, new, &mut keep);
    let kept = view
        .units
        .iter()
        .enumerate()
        .filter(|(i, _)| keep[*i])
        .filter_map(|(i, unit)| Some((i, alignment[unit.blocks.start]?, unit.blocks.len())));
    let mut edits = vec![UnitEdit::default(); view.units.len()];
    let (mut old_at, mut new_at) = (0, 0);
    for (old_next, new_next, len) in kept.chain(std::iter::once((view.units.len(), new.len(), 0))) {
        let replacement = &new[new_at..new_next];
        let reaches_end = new_next == new.len();
        let render = || {
            let mut text = render_blocks(replacement, namer, Some(&markers[new_at..new_next]));
            if !reaches_end && replacement.last().is_some_and(blank) {
                let blanks = replacement.iter().rev().take_while(|n| blank(n)).count();
                for _ in 0..blanks {
                    if !text.is_empty() {
                        text.push_str("\n\n");
                    }
                    text.push_str("<br>");
                }
            }
            text
        };
        if old_at < old_next {
            for e in &mut edits[old_at..old_next] {
                e.edit = Edit::Delete;
            }
            if !replacement.is_empty() {
                edits[old_at].edit = Edit::Replace(render());
            }
        } else if !replacement.is_empty() {
            if let Some(next) = edits.get_mut(old_next) {
                next.before.push(render());
            } else if let Some(last) = edits.last_mut() {
                last.after.push(render());
            }
        }
        old_at = old_next + 1;
        new_at = new_next + len;
    }
    let retain = old_doc.attr("definitions") == new_doc.attr("definitions");
    let mut bytes = assemble_edits(&view, &edits, retain);
    if !retain {
        let eol = view.eol.as_bytes();
        let mut added = false;
        for definition in definition_sources(new_doc) {
            if bytes.len() > view.body {
                text_boundary(&mut bytes, eol);
            }
            bytes.extend_from_slice(&trimmed_text(definition, view.eol));
            added = true;
        }
        if added && break_end(base_bytes) && !break_end(&bytes) {
            bytes.extend_from_slice(eol);
        }
    }
    let readback = parse_page(&bytes, resolver, LIMITS)
        .doc
        .filter(|doc| real_sigs(doc.children()) == real_sigs(new))
        .ok_or(WriteBackError::BlockSequence)?;
    Ok((bytes, Cow::Owned(readback)))
}
