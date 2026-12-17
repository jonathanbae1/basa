//! Operations on the block tree of a page: validation, unknown node types, traversal, plain
//! text, inline text, dates for display, emptiness and file ids.
//!
//! Every traversal keeps its own stack instead of recursing, because a page body can be nested
//! far deeper than the limits allow before `validate_doc` has said so.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::model::{DocNode, KNOWN_MARK_TYPES, KNOWN_NODE_TYPES, MAX_DOC_DEPTH, MAX_DOC_NODES};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocError {
    NotADoc,
    TooDeep,
    TooLarge,
}

/// Checks that the root is a `doc` and that the tree stays inside the node and depth limits.
///
/// The tree is walked depth first with the children of a node taken from the last to the first,
/// so when both limits are exceeded the answer is the violation met first in that order.
pub fn validate_doc(doc: &DocNode) -> Result<(), DocError> {
    if doc.kind != "doc" {
        return Err(DocError::NotADoc);
    }
    let mut visited = 0usize;
    let mut pending: Vec<(&DocNode, usize)> = vec![(doc, 0)];
    while let Some((node, depth)) = pending.pop() {
        visited += 1;
        if visited > MAX_DOC_NODES {
            return Err(DocError::TooLarge);
        }
        if depth > MAX_DOC_DEPTH {
            return Err(DocError::TooDeep);
        }
        pending.extend(node.children().iter().map(|child| (child, depth + 1)));
    }
    Ok(())
}

/// The node types and mark types in the tree that the schema does not know, sorted and without
/// repeats.
pub fn find_unknown_types(doc: &DocNode) -> Vec<String> {
    let mut unknown = BTreeSet::new();
    let mut pending = vec![doc];
    while let Some(node) = pending.pop() {
        if !KNOWN_NODE_TYPES.contains(&node.kind.as_str()) {
            unknown.insert(node.kind.clone());
        }
        let marks = node.marks.iter().flatten().map(|mark| &mark.kind);
        unknown.extend(
            marks
                .filter(|kind| !KNOWN_MARK_TYPES.contains(&kind.as_str()))
                .cloned(),
        );
        pending.extend(node.children());
    }
    unknown.into_iter().collect()
}

/// Pre-order walk. `visit` receives the node and its parent; answering `false` skips the
/// children of that node and nothing else.
pub fn walk<'a>(doc: &'a DocNode, visit: &mut dyn FnMut(&'a DocNode, Option<&'a DocNode>) -> bool) {
    let mut pending: Vec<(&'a DocNode, Option<&'a DocNode>)> = vec![(doc, None)];
    while let Some((node, parent)) = pending.pop() {
        if visit(node, parent) {
            pending.extend(
                node.children()
                    .iter()
                    .rev()
                    .map(|child| (child, Some(node))),
            );
        }
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `2026-03-04` as `Mar 4, 2026`; the day is not checked against the month. Any other text is
/// returned as it is.
pub fn readable_date(key: &str) -> String {
    let bytes = key.as_bytes();
    let shaped = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(at, byte)| matches!(at, 4 | 7) || byte.is_ascii_digit());
    if shaped {
        let month = usize::from(bytes[5] - b'0') * 10 + usize::from(bytes[6] - b'0');
        let day = u32::from(bytes[8] - b'0') * 10 + u32::from(bytes[9] - b'0');
        if (1..=12).contains(&month) && day >= 1 {
            return format!("{} {}, {}", MONTHS[month - 1], day, &key[..4]);
        }
    }
    key.to_string()
}

/// An attribute read as text: a string as it is, any other value as its compact JSON, and
/// `None` for an absent or null attribute.
pub(crate) fn attr_text(node: &DocNode, key: &str) -> Option<String> {
    match node.attr(key)? {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

/// The text a node contributes to a line of running text.
pub fn inline_text(node: &DocNode) -> String {
    let mut out = String::new();
    let mut pending = vec![node];
    while let Some(current) = pending.pop() {
        match current.kind.as_str() {
            "text" => out.push_str(current.text.as_deref().unwrap_or("")),
            "hardBreak" => out.push('\n'),
            "pageLink" => {
                if let Some(text) =
                    attr_text(current, "alias").or_else(|| attr_text(current, "label"))
                {
                    out.push_str(&text);
                }
            }
            "dateMention" => {
                if let Some(date) = attr_text(current, "date") {
                    out.push_str(&readable_date(&date));
                }
            }
            "inlineMath" => {
                if let Some(latex) = attr_text(current, "latex") {
                    out.push_str(&latex);
                }
            }
            _ => pending.extend(current.children().iter().rev()),
        }
    }
    out
}

/// The text of the blocks of a document, one line per block, lines joined with `\n`.
pub fn doc_to_plain_text(doc: &DocNode) -> String {
    let mut lines: Vec<String> = Vec::new();
    push_lines(doc, &mut lines, &no_mark, &mut Vec::new());
    lines.join("\n")
}

/// A block of [`doc_to_plain_text_marked`] with the text that stands for it: `range` is the bytes of the
/// block in the plain text.
pub struct MarkedBlock {
    pub range: std::ops::Range<usize>,
    pub mark: String,
}

fn no_mark(_: &DocNode) -> Option<String> {
    None
}

/// The text of [`doc_to_plain_text`] and, for each block to which `mark` gives a text, where its lines are.
/// A marked block is not searched for other marked blocks, and a block without lines is not listed.
pub fn doc_to_plain_text_marked(
    doc: &DocNode,
    mark: impl Fn(&DocNode) -> Option<String>,
) -> (String, Vec<MarkedBlock>) {
    let mut lines: Vec<String> = Vec::new();
    let mut spans = Vec::new();
    push_lines(doc, &mut lines, &mark, &mut spans);
    let mut starts = Vec::with_capacity(lines.len() + 1);
    let mut at = 0;
    for line in &lines {
        starts.push(at);
        at += line.len() + 1;
    }
    starts.push(at);
    let blocks = spans
        .into_iter()
        .map(|(first, end, mark)| MarkedBlock {
            range: starts[first]..starts[end] - 1,
            mark,
        })
        .collect();
    (lines.join("\n"), blocks)
}

/// Appends the lines of `root`; `marked` gets the line span `(first, end)` and the text of each block that
/// `mark` names.
fn push_lines(
    root: &DocNode,
    lines: &mut Vec<String>,
    mark: &impl Fn(&DocNode) -> Option<String>,
    marked: &mut Vec<(usize, usize, String)>,
) {
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if let Some(text) = mark(node) {
            let first = lines.len();
            push_lines(node, lines, &no_mark, &mut Vec::new());
            if lines.len() > first {
                marked.push((first, lines.len(), text));
            }
            continue;
        }
        match node.kind.as_str() {
            "paragraph" | "heading" | "codeBlock" | "detailsSummary" => {
                let line = inline_text(node);
                if !line.is_empty() {
                    lines.push(line);
                }
                continue;
            }
            "image" => push_attr_line(lines, node, "alt"),
            "fileAttachment" => push_attr_line(lines, node, "name"),
            "blockMath" => push_attr_line(lines, node, "latex"),
            "rawBlock" => push_attr_line(lines, node, "text"),
            _ => {}
        }
        pending.extend(node.children().iter().rev());
    }
}

fn push_attr_line(lines: &mut Vec<String>, node: &DocNode, key: &str) {
    if let Some(text) = attr_text(node, key).filter(|text| !text.is_empty()) {
        lines.push(text);
    }
}

/// True when the root has no children, or one paragraph without children.
pub fn is_doc_empty(doc: &DocNode) -> bool {
    match doc.children() {
        [] => true,
        [only] => only.kind == "paragraph" && only.children().is_empty(),
        _ => false,
    }
}

fn is_file_node(node: &DocNode) -> bool {
    node.kind == "image" || node.kind == "fileAttachment"
}

/// The distinct `fileId` values of images and file attachments, sorted. An empty id counts.
pub fn file_ids_in_doc(doc: &DocNode) -> Vec<String> {
    let mut ids = BTreeSet::new();
    let mut pending = vec![doc];
    while let Some(node) = pending.pop() {
        if is_file_node(node)
            && let Some(Value::String(id)) = node.attr("fileId")
        {
            ids.insert(id.clone());
        }
        pending.extend(node.children());
    }
    ids.into_iter().collect()
}

/// A copy of the tree in which every `fileId` of an image or file attachment that is a key of
/// `ids` is replaced by its value. One lookup per node: the replacement is not looked up again.
pub fn remap_file_ids(doc: &DocNode, ids: &BTreeMap<String, String>) -> DocNode {
    let mut copy = doc.clone();
    let mut pending = vec![&mut copy];
    while let Some(node) = pending.pop() {
        if is_file_node(node)
            && let Some(attrs) = node.attrs.as_mut()
            && let Some(Value::String(id)) = attrs.get_mut("fileId")
            && let Some(replacement) = ids.get(id.as_str())
        {
            *id = replacement.clone();
        }
        if let Some(children) = node.content.as_mut() {
            pending.extend(children.iter_mut());
        }
    }
    copy
}
