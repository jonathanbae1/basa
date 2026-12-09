//! Source-preserving link rewrites (FORMAT LINK-1/LINK-2).
//! Markdown tokens select destinations; the replacement strings are spliced into the
//! original envelope, not serialized from the document or the YAML values.

use std::borrow::Cow;
use std::fmt::{self, Write as _};
use std::ops::Range;

use markdown_it::Node;
use markdown_it::plugins::cmark::block::reference::Definition;
use markdown_it::plugins::cmark::inline::{image::Image, link::Link};
use serde_json::{Map, Value};

use crate::envelope::{BlockIdx, Page, SpanKind, decode};
use crate::frontmatter::split_frontmatter;
use crate::frontmatter_patch::split_frontmatter_keys;
use crate::markdown::Resolver;
use crate::markdown::parse::rules::{WikiLinkNode, build_parser};
use crate::model::DocNode;
use crate::page_file::js_trim;

#[derive(Debug)]
pub struct BlockEdit {
    pub replacement: Vec<u8>,
    pub index: Option<BlockIdx>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum RetargetError {
    Unreadable,
    Internal { message: String },
}

impl std::error::Error for RetargetError {}

impl fmt::Display for RetargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable => f.write_str("page source is unreadable"),
            Self::Internal { message } => write!(f, "internal error: {message}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind {
    Wiki,
    WikiEmbed,
    Link,
    Image,
    Definition,
}

pub struct Site<'a> {
    pub kind: SiteKind,
    pub target: &'a str,
    pub angle: bool,
    pub aliased: bool,
}

pub(crate) fn target_end(target: &str) -> usize {
    target.find(['#', '^', '?']).unwrap_or(target.len())
}

pub(crate) fn markdown_title(title: &str, angle: bool, encoded: bool) -> String {
    let mut output = String::with_capacity(title.len());
    for c in title.chars() {
        if c.is_ascii_control()
            || matches!(c, '%' | '#' | '?' | '<' | '>' | '\\')
            || (!angle && (matches!(c, ' ' | '(' | ')') || (encoded && !c.is_ascii())))
        {
            for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                write!(output, "%{byte:02X}").unwrap();
            }
        } else {
            output.push(c);
        }
    }
    output
}

fn renamed(site: &Site<'_>, title: &str, old_id: &str, resolver: &dyn Resolver) -> Option<String> {
    let (path, suffix) = site.target.split_at(target_end(site.target));
    let lookup = js_trim(path);
    if lookup.is_empty() {
        return None;
    }
    let wiki = matches!(site.kind, SiteKind::Wiki | SiteKind::WikiEmbed);
    let id = match site.kind {
        SiteKind::Wiki | SiteKind::WikiEmbed => resolver.resolve_page(lookup),
        SiteKind::Link | SiteKind::Definition => resolver.resolve_link(lookup),
        SiteKind::Image => None,
    }?;
    if id != old_id {
        return None;
    }
    let leaf_start = lookup.rfind('/').map_or(0, |at| at + 1);
    let (prefix, leaf) = lookup.split_at(leaf_start);
    let extension = leaf
        .rfind('.')
        .map(|at| &leaf[at..])
        .filter(|ext| ext.eq_ignore_ascii_case(".md") || ext.eq_ignore_ascii_case(".canvas"))
        .unwrap_or_default();
    let new = if wiki {
        Cow::Borrowed(title)
    } else {
        Cow::Owned(markdown_title(title, site.angle, path.contains('%')))
    };
    let space = &path[lookup.len()..];
    Some(format!("{prefix}{new}{extension}{space}{suffix}"))
}

pub fn retarget_links(
    page: &Page,
    source: &[u8],
    before_title: &str,
    after_title: &str,
    resolver: &dyn Resolver,
) -> Result<Vec<BlockEdit>, RetargetError> {
    let Some(old_id) = resolver.resolve_page(before_title) else {
        return Ok(Vec::new());
    };
    edit_spans(page, source, &|_| true, &mut |site| {
        renamed(site, after_title, &old_id, resolver)
    })
}

thread_local! { static LINK_PARSER: markdown_it::MarkdownIt = build_parser(); }

/// Only CRLF shrinks; the positions of the normalized CRLFs compose with the UTF-8 offset map.
fn normalize_lines(text: &str) -> (Cow<'_, str>, Vec<usize>) {
    if !text.contains('\r') {
        return (Cow::Borrowed(text), Vec::new());
    }
    let mut result = String::with_capacity(text.len());
    let mut crlf = Vec::new();
    let mut tail = text;
    while let Some((head, rest)) = tail.split_once('\r') {
        result.push_str(head);
        tail = if let Some(rest) = rest.strip_prefix('\n') {
            crlf.push(result.len());
            rest
        } else {
            rest
        };
        result.push('\n');
    }
    result.push_str(tail);
    (Cow::Owned(result), crlf)
}

fn span_error() -> RetargetError {
    RetargetError::Internal {
        message: "span is outside source".into(),
    }
}

struct Destination<'a> {
    range: Range<usize>,
    site: Site<'a>,
}

fn wiki_destination(markup: &str, start: usize) -> Option<Destination<'_>> {
    let (offset, kind) = if markup.starts_with("![[") {
        (3, SiteKind::WikiEmbed)
    } else {
        (2, SiteKind::Wiki)
    };
    let rest = markup.get(offset..)?.strip_suffix("]]")?;
    let (head, aliased) = match rest.split_once('|') {
        Some((target, _)) => (target.strip_suffix('\\').unwrap_or(target), true),
        None => (rest, false),
    };
    let target = js_trim(head);
    if target.is_empty() || target.starts_with(['#', '^', '?']) {
        return None;
    }
    let from = start + offset + (target.as_ptr() as usize - head.as_ptr() as usize);
    Some(Destination {
        range: from..from + target.len(),
        site: Site {
            kind,
            target,
            angle: false,
            aliased,
        },
    })
}

/// A parsed link's source may have nested brackets, escapes or code in its label. The
/// parser has verified its syntax; walk the label to distinguish destinations from references.
fn label_suffix(raw: &str) -> Option<&str> {
    let label = raw.strip_prefix('!').unwrap_or(raw).strip_prefix('[')?;
    let mut depth = 1;
    let mut chars = label.char_indices().peekable();
    while let Some((offset, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '`' => {
                let mut run = 1;
                while chars.next_if(|(_, c)| *c == '`').is_some() {
                    run += 1;
                }
                let mut search = chars.clone();
                while let Some((_, next)) = search.next() {
                    if next != '`' {
                        continue;
                    }
                    let mut count = 1;
                    while search.next_if(|(_, c)| *c == '`').is_some() {
                        count += 1;
                    }
                    if count == run {
                        chars = search;
                        break;
                    }
                }
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&label[offset + 1..]);
                }
            }
            _ => {}
        }
    }
    None
}

fn markdown_destination(raw: &str, start: usize, kind: SiteKind) -> Option<Destination<'_>> {
    let suffix = label_suffix(raw)?;
    let rest = suffix
        .strip_prefix(if kind == SiteKind::Definition {
            ':'
        } else {
            '('
        })?
        .trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (angle, target) = if let Some(inside) = rest.strip_prefix('<') {
        let end = inside.find('>')?;
        (true, &inside[..end])
    } else {
        let mut nesting = 0;
        let mut escaped = false;
        let end = rest
            .char_indices()
            .find_map(|(offset, c)| {
                if escaped {
                    escaped = false;
                    return None;
                }
                match c {
                    '\\' => escaped = true,
                    '(' => nesting += 1,
                    ')' if nesting > 0 => nesting -= 1,
                    ')' => return Some(offset),
                    c if c.is_ascii_whitespace() => return Some(offset),
                    _ => {}
                }
                None
            })
            .unwrap_or(rest.len());
        (false, &rest[..end])
    };
    if target.is_empty() || target.starts_with(['#', '^', '?']) {
        return None;
    }
    let from = start + (target.as_ptr() as usize - raw.as_ptr() as usize);
    Some(Destination {
        range: from..from + target.len(),
        site: Site {
            kind,
            target,
            angle,
            aliased: false,
        },
    })
}

fn contains_image(node: &Node) -> bool {
    node.is::<Image>() || node.children.iter().any(contains_image)
}

fn destination<'a>(node: &Node, text: &'a str) -> Option<Destination<'a>> {
    let (start, end) = node.srcmap?.get_byte_offsets();
    let raw = text.get(start..end)?;
    if node.is::<WikiLinkNode>() {
        return wiki_destination(raw, start);
    }
    let kind = if node.is::<Definition>() {
        SiteKind::Definition
    } else if node.is::<Image>() {
        SiteKind::Image
    } else if node.is::<Link>() && !node.children.iter().any(contains_image) {
        SiteKind::Link
    } else {
        return None;
    };
    let trimmed = raw.trim_start_matches([' ', '\t']);
    markdown_destination(trimmed, start + raw.len() - trimmed.len(), kind)
}

pub(crate) fn edit_spans(
    page: &Page,
    source: &[u8],
    has_link: &dyn Fn(&DocNode) -> bool,
    decide: &mut dyn FnMut(&Site) -> Option<String>,
) -> Result<Vec<BlockEdit>, RetargetError> {
    let Some(doc) = &page.doc else {
        return Ok(Vec::new());
    };
    let mut units = Vec::new();
    for span in &page.spans {
        let (index, eligible) = match &span.kind {
            SpanKind::Block(index) => (
                Some(*index),
                doc.children().get(*index).is_some_and(has_link),
            ),
            SpanKind::Group(indices) => (
                indices.first().copied(),
                indices
                    .iter()
                    .filter_map(|i| doc.children().get(*i))
                    .any(has_link),
            ),
            _ => continue,
        };
        if source.get(span.range.clone()).is_none() {
            return Err(span_error());
        }
        units.push((span, index, eligible));
    }
    let Some((first, _, _)) = units.first() else {
        return Ok(Vec::new());
    };
    let body_start = first.range.start;
    let bytes = &source[body_start..];
    if !bytes
        .windows(2)
        .any(|pair| matches!(pair, b"[[" | b"](" | b"]:"))
    {
        return Ok(Vec::new());
    }
    let (decoded, offsets, _) = decode(bytes);
    let (text, crlf) = normalize_lines(&decoded);
    let original =
        |at| body_start + offsets.to_original(at + crlf.partition_point(|&pos| pos < at));
    let mut substitutions = Vec::new();
    LINK_PARSER
        .with(|parser| parser.parse(&text))
        .walk(|node, _| {
            let Some(dest) = destination(node, &text) else {
                return;
            };
            let span = original(dest.range.start)..original(dest.range.end);
            let unit = units.partition_point(|(block, _, _)| block.range.end <= span.start);
            let Some((block, _, eligible)) = units.get(unit) else {
                return;
            };
            if span.end > block.range.end || (!eligible && dest.site.kind != SiteKind::Definition) {
                return;
            }
            if let Some(next) = decide(&dest.site).filter(|next| next != dest.site.target) {
                substitutions.push((unit, span, next));
            }
        });
    substitutions.sort_unstable_by_key(|(_, span, _)| (span.start, span.end));
    let mut edits = Vec::new();
    let mut next = substitutions.into_iter().peekable();
    while let Some(&(unit, _, _)) = next.peek() {
        let (block, index, _) = units[unit];
        let mut replacement = Vec::with_capacity(block.range.len());
        let mut at = block.range.start;
        while let Some((_, range, text)) = next.next_if(|(candidate, _, _)| *candidate == unit) {
            if range.start < at {
                continue;
            }
            replacement.extend_from_slice(&source[at..range.start]);
            replacement.extend_from_slice(text.as_bytes());
            at = range.end;
        }
        replacement.extend_from_slice(&source[at..block.range.end]);
        edits.push(BlockEdit {
            index,
            span: block.range.clone(),
            replacement,
        });
    }
    Ok(edits)
}

/// End of a YAML scalar, tracking whether YAML escapes changed its double-quoted spelling.
fn quote_end(text: &str, quote: u8) -> Option<(usize, bool)> {
    let bytes = text.as_bytes();
    let mut pos = 0;
    let mut escaped = false;
    while pos < bytes.len() {
        let byte = bytes[pos];
        if quote == b'"' && byte == b'\\' {
            pos += 2;
            escaped = true;
        } else if byte == quote {
            if quote == b'\'' && bytes.get(pos + 1) == Some(&quote) {
                pos += 2;
            } else {
                return Some((pos, escaped));
            }
        } else {
            pos += 1;
        }
    }
    None
}

fn relation_values(entry: &str) -> Option<&str> {
    let line = entry.split_inclusive('\n').find(|line| {
        let left = line.trim_start();
        !left.is_empty() && !left.starts_with('#')
    })?;
    let key = line.trim_start();
    let rest = match key.as_bytes().first().copied()? {
        quote @ (b'\'' | b'"') => &key[quote_end(&key[1..], quote)?.0 + 2..],
        _ => key,
    };
    let after = rest.split_once(':')?.1;
    Some(&entry[after.as_ptr() as usize - entry.as_ptr() as usize..])
}

fn relation_scalar(
    edits: &mut Vec<BlockEdit>,
    text: &str,
    offset: usize,
    quote: u8,
    property: &str,
    decide: &mut dyn FnMut(&str, &Site) -> Option<String>,
) {
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        let candidate = &rest[open..];
        let Some(close) = candidate[2..].find("]]").map(|n| n + 4) else {
            break;
        };
        let raw = &candidate[..close];
        let start = offset + (raw.as_ptr() as usize - text.as_ptr() as usize);
        if let Some(mut dest) = wiki_destination(raw, start) {
            let decoded;
            if quote == b'\'' && dest.site.target.contains("''") {
                decoded = dest.site.target.replace("''", "'");
                dest.site.target = &decoded;
            }
            if let Some(next) = decide(property, &dest.site).filter(|next| next != dest.site.target)
            {
                let replacement = if quote == b'\'' {
                    next.replace('\'', "''")
                } else {
                    next.replace('\\', "\\\\").replace('"', "\\\"")
                };
                edits.push(BlockEdit {
                    index: None,
                    span: dest.range,
                    replacement: replacement.into_bytes(),
                });
            }
        }
        rest = &candidate[close..];
    }
}

pub(crate) fn edit_relations(
    page: &Page,
    source: &[u8],
    property_names: &[String],
    decide: &mut dyn FnMut(&str, &Site) -> Option<String>,
) -> Vec<BlockEdit> {
    let Some(head) = &page.frontmatter else {
        return Vec::new();
    };
    if property_names.is_empty() {
        return Vec::new();
    }
    let Some(span) = page
        .spans
        .iter()
        .find(|span| span.kind == SpanKind::Frontmatter)
    else {
        return Vec::new();
    };
    let Some(block) = source
        .get(span.range.clone())
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
    else {
        return Vec::new();
    };
    let Some((open, body)) = block.split_once('\n') else {
        return Vec::new();
    };
    let Some((yaml, _)) = body.trim_end_matches(['\r', '\n']).rsplit_once('\n') else {
        return Vec::new();
    };
    let (normalized, crlf) = normalize_lines(yaml);
    let Some(entries) = split_frontmatter_keys(&normalized) else {
        return Vec::new();
    };
    let mut edits = Vec::new();
    for (name, range) in entries {
        let Some(property) = property_names
            .iter()
            .find(|property| crate::frontmatter::find_key(head, property) == Some(name.as_str()))
        else {
            continue;
        };
        let original = |at| at + crlf.partition_point(|&pos| pos < at);
        let range = original(range.start)..original(range.end);
        let Some(mut rest) = relation_values(&yaml[range]) else {
            continue;
        };
        let base = span.range.start + open.len() + 1;
        let sequence = head[&name].is_array();
        let mut flow = false;
        while !rest.is_empty() {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
            match rest.as_bytes().first().copied() {
                Some(quote @ (b'\'' | b'"')) => {
                    rest = &rest[1..];
                    let Some((end, escaped)) = quote_end(rest, quote) else {
                        break;
                    };
                    let content = &rest[..end];
                    if !escaped {
                        let offset = base + (content.as_ptr() as usize - yaml.as_ptr() as usize);
                        relation_scalar(&mut edits, content, offset, quote, property, decide);
                    }
                    rest = &rest[end + 1..];
                    if !sequence {
                        break;
                    }
                }
                Some(b'[') if sequence => {
                    flow = true;
                    rest = &rest[1..];
                }
                Some(b',' | b']') if flow => rest = &rest[1..],
                Some(b'-')
                    if sequence && rest.as_bytes().get(1).is_some_and(u8::is_ascii_whitespace) =>
                {
                    rest = &rest[1..];
                }
                Some(b'|' | b'>') => break,
                Some(b'#') => rest = rest.split_once('\n').map_or("", |(_, next)| next),
                Some(_) if sequence => {
                    let end = if flow {
                        rest.find([',', '\n', ']'])
                    } else {
                        rest.find('\n')
                    };
                    rest = &rest[end.unwrap_or(rest.len())..];
                }
                Some(_) => break,
                None => break,
            }
        }
    }
    edits
}

pub fn database_self_relations(file: &[u8], from: &str, to: &str) -> Map<String, Value> {
    let Ok(text) = std::str::from_utf8(file) else {
        return Map::new();
    };
    let Some(mut head) = split_frontmatter(text).data else {
        return Map::new();
    };
    if head.get("kind").and_then(Value::as_str) != Some("database") {
        return Map::new();
    }
    let Some(mut database) = head.shift_remove("database") else {
        return Map::new();
    };
    let Some(properties) = database.get_mut("properties").and_then(Value::as_array_mut) else {
        return Map::new();
    };
    let mut matched = false;
    for property in properties {
        if property.get("type").and_then(Value::as_str) != Some("relation") {
            continue;
        }
        let Some(target) = property
            .get_mut("relation")
            .and_then(|relation| relation.get_mut("database"))
        else {
            continue;
        };
        if target.as_str() == Some(from) {
            *target = Value::String(to.into());
            matched = true;
        }
    }
    if matched {
        Map::from_iter([("database".into(), database)])
    } else {
        Map::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::{LIMITS, parse_page};
    use crate::relink::{apply_edits, capture, relink};
    use serde_json::json;

    struct ResolveChild(&'static str);
    impl Resolver for ResolveChild {
        fn resolve_page(&self, target: &str) -> Option<String> {
            match target {
                "Child" => Some(self.0.into()),
                "Old/Child" => Some("original".into()),
                _ => None,
            }
        }
        fn resolve_link(&self, href: &str) -> Option<String> {
            self.resolve_page(href.strip_suffix(".md")?)
        }
    }

    #[test]
    fn copy_delinks_a_bare_name_only_when_the_copy_wins_resolution() {
        let source = b"Body ^anchor\n\n[[Child]]\n";
        let resolver = ResolveChild("original");
        let page = parse_page(source, &resolver, LIMITS);
        let before = capture(&page, source, &resolver, None).unwrap();
        for (winner, expected) in [
            ("original", "Body ^anchor\n\n[[Child]]\n"),
            ("copy", "Body ^anchor\n\n[[Old/Child]]\n"),
        ] {
            let resolver = ResolveChild(winner);
            let edits = relink(&page, source, "", &before, &resolver, None, &|_| {
                Some("Old/Child.md".into())
            })
            .unwrap();
            assert_eq!(apply_edits(source, edits), expected.as_bytes());
        }
    }

    #[test]
    fn rename_preserves_bom_crlf_definitions_code_and_escapes() {
        let source = b"\xef\xbb\xbf---\r\ncustom: keep\r\n---\r\n[[Old/Child|shown]] `[[Child]]` \\[[Child]]\r\n\r\n[unused]: <Old/Child.md> \"title\"\r\n";
        let resolver = ResolveChild("original");
        let page = parse_page(source, &resolver, LIMITS);
        let edits = retarget_links(&page, source, "Child", "New (name)", &resolver).unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].index, Some(0));
        assert_eq!(edits[0].span, 27..source.len());
        assert_eq!(apply_edits(source, edits), b"\xef\xbb\xbf---\r\ncustom: keep\r\n---\r\n[[Old/New (name)|shown]] `[[Child]]` \\[[Child]]\r\n\r\n[unused]: <Old/New (name).md> \"title\"\r\n");
    }

    #[test]
    fn rewrites_the_schema_target_without_changing_other_fields() {
        let source = b"---\nkind: database\ndatabase:\n  properties:\n    - {id: direct, type: relation, relation: {database: old}}\n    - {id: reverse, type: relation, relation: {database: old, reverseOf: direct}}\n    - {id: external, type: relation, relation: {database: third}}\n  views: [{name: My View}]\n---\n";
        let patch = database_self_relations(source, "old", "new");
        let db = &patch["database"];
        assert_eq!(db["properties"][0]["relation"], json!({"database":"new"}));
        assert_eq!(
            db["properties"][1]["relation"],
            json!({"database":"new","reverseOf":"direct"})
        );
        assert_eq!(db["properties"][2]["relation"], json!({"database":"third"}));
        assert_eq!(db["views"], json!([{"name":"My View"}]));
        assert!(database_self_relations(source, "absent", "new").is_empty());
    }
}
