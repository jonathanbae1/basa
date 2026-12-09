//! The part of a page that a `#heading` or `^block` anchor names (AN-1 to AN-3).

use crate::doc::inline_text;
use crate::model::DocNode;
use crate::search::fold_text;

/// A block anchor starts with `^`; whatever follows is the block id, untrimmed.
pub fn is_block_anchor(anchor: &str) -> bool {
    anchor.starts_with('^')
}

/// True for a heading whose text equals the anchor once both are trimmed and folded (accents
/// and case removed). Inner white space and punctuation must agree.
pub fn heading_matches(node: &DocNode, anchor: &str) -> bool {
    node.kind == "heading" && fold_text(inline_text(node).trim()) == fold_text(anchor.trim())
}

/// The nodes an anchor selects, as a new `doc` holding only `content`.
///
/// A block anchor selects the first node of the whole tree with that `blockId`. A heading anchor
/// selects the first top-level heading that matches, with the top-level nodes that follow it up
/// to the next heading of the same or a higher rank.
pub fn anchor_slice(doc: &DocNode, anchor: &str) -> Option<DocNode> {
    if let Some(block_id) = anchor.strip_prefix('^') {
        return find_block(doc, block_id)
            .map(|node| DocNode::new("doc").with_content(vec![node.clone()]));
    }
    let top = doc.children();
    let start = top.iter().position(|node| heading_matches(node, anchor))?;
    let rank = level(&top[start]);
    let end = top[start + 1..]
        .iter()
        .position(|node| node.kind == "heading" && level(node) <= rank)
        .map_or(top.len(), |offset| start + 1 + offset);
    Some(DocNode::new("doc").with_content(top[start..end].to_vec()))
}

/// The first node in document order, at any depth, whose `blockId` attribute is the id.
fn find_block<'a>(doc: &'a DocNode, block_id: &str) -> Option<&'a DocNode> {
    let mut pending = vec![doc];
    while let Some(node) = pending.pop() {
        if node.attr("blockId").and_then(|value| value.as_str()) == Some(block_id) {
            return Some(node);
        }
        pending.extend(node.children().iter().rev());
    }
    None
}

/// The heading rank; a level that is missing or not a number counts as 1.
fn level(node: &DocNode) -> f64 {
    node.attr("level")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(1.0)
}
