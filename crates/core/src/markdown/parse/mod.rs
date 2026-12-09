//! Builds the editor tree and source units from the same Markdown token stream.

mod blocks;
mod inline;
mod layout;
pub mod rules;
pub mod support;

use super::{Limits, Resolver, js_space};
use crate::{
    doc::{DocError, find_unknown_types, inline_text, validate_doc},
    envelope::{self, GroupConstruct, Page, Span, SpanKind},
    frontmatter,
    model::DocNode,
    report::{ReadOnlyReason, Report},
};
use markdown_it::{
    MarkdownIt, Node,
    plugins::cmark::block::{code::CodeBlock, fence::CodeFence, reference::Definition},
};
use rules::FootDefinition;
use serde_json::{Value, json};
use std::{borrow::Cow, ops::Range, sync::LazyLock};

struct Mapper<'a> {
    source: &'a str,
    resolver: &'a dyn Resolver,
}

struct Unit {
    start: usize,
    nodes: Vec<DocNode>,
    owner: usize,
    group: Option<GroupConstruct>,
}

fn offset(node: &Node) -> (usize, usize) {
    node.srcmap.map_or((0, 0), |pos| pos.get_byte_offsets())
}

fn attrs(kind: &str, value: Value) -> DocNode {
    match value {
        Value::Object(map) => DocNode::new(kind).with_attrs(map),
        _ => unreachable!(),
    }
}

fn at(node: &mut DocNode, key: &str, value: Value) {
    node.attrs
        .get_or_insert_with(Default::default)
        .insert(key.to_owned(), value);
}

fn parser() -> &'static MarkdownIt {
    static PARSER: LazyLock<MarkdownIt> = LazyLock::new(rules::build_parser);
    &PARSER
}

pub(super) fn starts_with_definition(source: &str) -> bool {
    parser()
        .parse(source)
        .children
        .first()
        .is_some_and(markdown_it::Node::is::<Definition>)
}

fn source_start(source: &str, at: usize) -> usize {
    source[..at].rfind(['\r', '\n']).map_or(0, |p| p + 1)
}

fn line_end(source: &str, at: usize) -> usize {
    source[at..]
        .find(['\r', '\n'])
        .map_or(source.len(), |p| at + p)
}

fn next_line(source: &str, end: usize) -> usize {
    let rest = &source.as_bytes()[end..];
    end + if rest.starts_with(b"\r\n") {
        2
    } else {
        usize::from(!rest.is_empty())
    }
}

fn piece_start(source: &str, at: usize) -> usize {
    let line = source_start(source, at);
    let offset = at
        + source[at..]
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count();
    if source[line..offset]
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t'))
    {
        line
    } else {
        offset
    }
}

fn lf(s: &str) -> Cow<'_, str> {
    if s.contains('\r') {
        Cow::Owned(s.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(s)
    }
}

fn definitions(root: &Node, source: &str) -> Vec<Value> {
    let mut gathered = Vec::new();
    root.walk(|node, _| {
        let (start, end) = offset(node);
        if let Some(foot) = node.cast::<FootDefinition>() {
            gathered.push(json!({"kind":"footnote","label":foot.label,"source":foot.source}));
        } else if let Some(link) = node.cast::<Definition>() {
            let raw = lf(source.get(start..end).unwrap_or_default());
            gathered.push(
                json!({"kind":"link","label":link.label,"source":raw.trim_matches(js_space)}),
            );
        }
    });
    gathered
}

type Partition = (usize, Range<usize>, Option<GroupConstruct>);

fn mapped(source: &str, resolver: &dyn Resolver) -> (DocNode, Vec<Partition>) {
    let parsed = parser().parse(source);
    let mapper = Mapper { source, resolver };
    let mut blocks = Vec::new();
    let mut partitions = Vec::new();
    for unit in mapper.blocks(&parsed.children, true) {
        let first = blocks.len();
        blocks.extend(unit.nodes);
        partitions.push((unit.start, first..blocks.len(), unit.group));
    }
    if blocks.is_empty() {
        blocks.push(DocNode::new("paragraph"));
        partitions.push((0, 0..1, None));
    }
    let mut result = DocNode::new("doc").with_content(blocks);
    let records = definitions(&parsed, source);
    if !records.is_empty() {
        at(&mut result, "definitions", Value::Array(records));
    }
    (result, partitions)
}

pub fn markdown_to_doc(
    source: &str,
    resolver: &dyn Resolver,
    limits: Limits,
) -> Result<DocNode, Report> {
    if source.len() > limits.max_input_bytes {
        return Err(Report::InputTooLarge {
            source: "markdown".into(),
            limit: limits.max_input_bytes as u64,
            actual: source.len() as u64,
        });
    }
    Ok(mapped(source, resolver).0)
}

pub fn markdown_to_page(
    source: &str,
    fallback_title: &str,
    resolver: &dyn Resolver,
    limits: Limits,
) -> Result<(String, DocNode), Report> {
    let mut doc = markdown_to_doc(source, resolver, limits)?;
    let mut title = fallback_title.to_owned();
    if doc
        .children()
        .first()
        .is_some_and(|n| n.kind == "heading" && n.attr("level").and_then(Value::as_u64) == Some(1))
    {
        let blocks = doc.content.as_mut().unwrap();
        let display = inline_text(&blocks.remove(0));
        let display = display.trim_matches(js_space);
        if !display.is_empty() {
            display.clone_into(&mut title);
        }
        if blocks.is_empty() {
            blocks.push(DocNode::new("paragraph"));
        }
    }
    Ok((title, doc))
}

pub fn parse_page_impl(bytes: &[u8], resolver: &dyn Resolver, limits: Limits) -> Page {
    let oversized = || Page {
        spans: vec![Span {
            range: 0..bytes.len(),
            kind: SpanKind::Opaque,
        }],
        doc: None,
        frontmatter: None,
        read_only: Some(ReadOnlyReason::OverLimit),
        groups: Vec::new(),
    };
    if bytes.len() > envelope::MAX_PAGE_BYTES {
        return oversized();
    }
    let bom = usize::from(bytes.starts_with(b"\xef\xbb\xbf")) * 3;
    let front_range = frontmatter::split_frontmatter_bytes(bytes);
    let start = front_range.as_ref().map_or(bom, |r| r.end);
    if bytes.len() - start > limits.max_input_bytes {
        return oversized();
    }
    let (text, map, valid) = envelope::decode(&bytes[start..]);
    let (doc, partitions) = mapped(&text, resolver);
    let mut spans = Vec::with_capacity(partitions.len() + 2);
    let mut groups = Vec::new();
    if bom > 0 {
        spans.push(Span {
            range: 0..bom,
            kind: SpanKind::Bom,
        });
    }
    let (frontmatter, yaml_error, front_valid) = if let Some(range) = front_range {
        let (text, _, valid) = envelope::decode(&bytes[range.clone()]);
        let split = frontmatter::split_frontmatter(&text);
        spans.push(Span {
            range,
            kind: SpanKind::Frontmatter,
        });
        (split.data, split.error.is_some(), valid)
    } else {
        (None, false, true)
    };
    let limit = match validate_doc(&doc) {
        Err(DocError::TooDeep) => Some(ReadOnlyReason::DepthLimit),
        Err(DocError::TooLarge) => Some(ReadOnlyReason::NodeLimit),
        _ => None,
    };
    if limit.is_some() {
        spans.push(Span {
            range: start..bytes.len(),
            kind: SpanKind::Opaque,
        });
    } else {
        let mut beginning = start;
        for (i, (_, range, group)) in partitions.iter().enumerate() {
            let end = partitions
                .get(i + 1)
                .map_or(bytes.len(), |(pos, _, _)| start + map.to_original(*pos));
            let kind = if let Some(group) = group {
                groups.push(*group);
                SpanKind::Group(range.clone().collect())
            } else {
                SpanKind::Block(range.start)
            };
            spans.push(Span {
                range: beginning..end,
                kind,
            });
            beginning = end;
        }
    }
    let read_only = if !valid || !front_valid {
        Some(ReadOnlyReason::InvalidUtf8)
    } else if yaml_error {
        Some(ReadOnlyReason::FrontmatterError)
    } else if limit.is_some() {
        limit
    } else if !find_unknown_types(&doc).is_empty() {
        Some(ReadOnlyReason::UnknownType)
    } else {
        None
    };
    Page {
        spans,
        doc: Some(doc),
        frontmatter,
        read_only,
        groups,
    }
}

pub fn code_block_lines(source: &str) -> Vec<Range<usize>> {
    let mut result = Vec::new();
    parser().parse(source).walk(|node, _| {
        if node.is::<CodeBlock>() || node.is::<CodeFence>() {
            let (start, end) = offset(node);
            result.push(source_start(source, start)..next_line(source, line_end(source, end)));
        }
    });
    result
}
