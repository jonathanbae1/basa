//! Applying an editor `write` to the session's acknowledged state.

use super::{EditError, SessionState, WriteMessage};
use crate::model::DocNode;
use std::collections::{HashMap, HashSet};

/// Apply a write to the acknowledged tree without changing the session.
/// Page and revision checks belong to the caller.
pub fn apply_write(
    state: &SessionState,
    write: &WriteMessage,
) -> Result<(DocNode, Vec<String>), EditError> {
    if state.ids.len() != state.doc.children().len() {
        return Err(EditError::Internal {
            message: "session block ids do not match document".into(),
        });
    }
    let mut nodes: HashMap<&str, &DocNode> =
        HashMap::with_capacity(state.ids.len() + write.blocks.len());
    for (id, node) in state.ids.iter().zip(state.doc.children()) {
        if nodes.insert(id, node).is_some() {
            return Err(EditError::Internal {
                message: "duplicate session block id".into(),
            });
        }
    }
    let mut changed = HashSet::with_capacity(write.blocks.len());
    for block in &write.blocks {
        let id = block.id.as_str();
        if !changed.insert(id) {
            return Err(EditError::DuplicateId { id: id.into() });
        }
        if !nodes.contains_key(id) {
            let prefix = format!("b{}-", state.generation);
            let valid = id
                .strip_prefix(&prefix)
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
            if write.order.is_none() || !valid {
                return Err(EditError::UnknownBlock { id: id.into() });
            }
        }
        nodes.insert(id, &block.node);
    }
    let ids = write.order.as_ref().unwrap_or(&state.ids);
    let mut seen = HashSet::with_capacity(ids.len());
    for id in ids {
        if !seen.insert(id.as_str()) {
            return Err(EditError::DuplicateId { id: id.clone() });
        }
        if !nodes.contains_key(id.as_str()) {
            return Err(EditError::BadOrder { id: id.clone() });
        }
    }
    for block in &write.blocks {
        if !seen.contains(block.id.as_str()) {
            return Err(EditError::BadOrder {
                id: block.id.clone(),
            });
        }
    }
    let mut doc = state.doc.clone();
    if write.order.is_some() || !write.blocks.is_empty() {
        doc.content = Some(ids.iter().map(|id| (*nodes[id.as_str()]).clone()).collect());
    }
    if let Some(attrs) = &write.doc_attrs {
        doc.attrs = Some(attrs.clone());
    }
    crate::doc::validate_doc(&doc).map_err(|error| EditError::InvalidDoc {
        message: format!("{error:?}"),
    })?;
    Ok((doc, ids.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit_session::WriteBlock;
    use serde_json::json;

    fn para(text: &str) -> DocNode {
        DocNode::new("paragraph").with_content(vec![DocNode::text(text)])
    }
    fn state() -> SessionState {
        SessionState {
            revision: "r".into(),
            doc: DocNode::new("doc").with_content(vec![para("a"), para("b"), para("c")]),
            ids: ids(&["b1-0", "b1-1", "b1-2"]),
            generation: 1,
        }
    }
    fn ids(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|x| (*x).into()).collect()
    }
    fn write(blocks: &[(&str, &str)], order: Option<&[&str]>) -> WriteMessage {
        WriteMessage {
            request_id: "w".into(),
            page_id: "p".into(),
            base_revision: "r".into(),
            blocks: blocks
                .iter()
                .map(|(id, text)| WriteBlock {
                    id: (*id).into(),
                    node: para(text),
                })
                .collect(),
            order: order.map(ids),
            doc_attrs: None,
        }
    }
    fn check(w: WriteMessage, expected_ids: &[&str], texts: &[&str]) {
        let (doc, actual_ids) = apply_write(&state(), &w).unwrap();
        assert_eq!(actual_ids, ids(expected_ids));
        assert_eq!(
            doc.children(),
            texts.iter().map(|t| para(t)).collect::<Vec<_>>()
        );
    }
    #[test]
    fn apply_write_type_in_b1_1() {
        check(
            write(&[("b1-1", "B")], None),
            &["b1-0", "b1-1", "b1-2"],
            &["a", "B", "c"],
        );
    }
    #[test]
    fn apply_write_split_b1_1_in_the_middle() {
        check(
            write(
                &[("b1-1", "x"), ("b1-3", "y")],
                Some(&["b1-0", "b1-1", "b1-3", "b1-2"]),
            ),
            &["b1-0", "b1-1", "b1-3", "b1-2"],
            &["a", "x", "y", "c"],
        );
    }
    #[test]
    fn apply_write_split_b1_1_at_its_very_start() {
        check(
            write(&[("b1-3", "")], Some(&["b1-0", "b1-3", "b1-1", "b1-2"])),
            &["b1-0", "b1-3", "b1-1", "b1-2"],
            &["a", "", "b", "c"],
        );
    }
    #[test]
    fn apply_write_join_b1_1_into_b1_0() {
        check(
            write(&[("b1-0", "ab")], Some(&["b1-0", "b1-2"])),
            &["b1-0", "b1-2"],
            &["ab", "c"],
        );
    }
    #[test]
    fn apply_write_paste_two_paragraphs_into_b1_1() {
        check(
            write(
                &[("b1-1", "paste1"), ("b1-3", "paste2")],
                Some(&["b1-0", "b1-1", "b1-3", "b1-2"]),
            ),
            &["b1-0", "b1-1", "b1-3", "b1-2"],
            &["a", "paste1", "paste2", "c"],
        );
    }
    #[test]
    fn apply_write_drag_b1_0_after_b1_2() {
        check(
            write(&[], Some(&["b1-1", "b1-2", "b1-0"])),
            &["b1-1", "b1-2", "b1-0"],
            &["b", "c", "a"],
        );
    }
    #[test]
    fn apply_write_insert_a_block_above_the_first() {
        check(
            write(&[("b1-3", "x")], Some(&["b1-3", "b1-0", "b1-1", "b1-2"])),
            &["b1-3", "b1-0", "b1-1", "b1-2"],
            &["x", "a", "b", "c"],
        );
    }
    #[test]
    fn apply_write_delete_b1_1() {
        check(
            write(&[], Some(&["b1-0", "b1-2"])),
            &["b1-0", "b1-2"],
            &["a", "c"],
        );
    }
    #[test]
    fn apply_write_delete_every_block() {
        check(write(&[], Some(&[])), &[], &[]);
    }
    #[test]
    fn apply_write_an_empty_write_delete_then_undo() {
        let s = state();
        assert_eq!(apply_write(&s, &write(&[], None)).unwrap(), (s.doc, s.ids));
    }
    #[test]
    fn apply_write_doc_attributes_only() {
        let mut s = state();
        s.doc.attrs = Some(json!({"old":true}).as_object().unwrap().clone());
        let mut w = write(&[], None);
        w.doc_attrs = Some(json!({"definitions":[1]}).as_object().unwrap().clone());
        let (doc, result_ids) = apply_write(&s, &w).unwrap();
        assert_eq!(doc.attrs, w.doc_attrs);
        assert_eq!(doc.children(), s.doc.children());
        assert_eq!(result_ids, s.ids);
    }
    #[test]
    fn apply_write_blocks_and_doc_attributes_together() {
        let mut w = write(&[("b1-1", "B")], None);
        w.doc_attrs = Some(json!({"x":1}).as_object().unwrap().clone());
        let (doc, result_ids) = apply_write(&state(), &w).unwrap();
        assert_eq!(doc.attrs, w.doc_attrs);
        assert_eq!(doc.children()[1], para("B"));
        assert_eq!(result_ids, state().ids);
    }
    #[test]
    fn apply_write_an_id_the_host_minted() {
        let mut s = state();
        s.generation = 2;
        s.ids = ids(&["b2-0", "h2-0", "b2-1"]);
        let (doc, result_ids) =
            apply_write(&s, &write(&[], Some(&["h2-0", "b2-1", "b2-0"]))).unwrap();
        assert_eq!(result_ids, ids(&["h2-0", "b2-1", "b2-0"]));
        assert_eq!(doc.children(), &[para("b"), para("c"), para("a")]);
    }
    #[test]
    fn apply_write_an_editor_id_in_a_later_generation() {
        let mut s = state();
        s.generation = 2;
        s.ids = ids(&["b2-0", "b2-1", "b2-2"]);
        for id in ["b3-0", "b1-3", "h2-9", "b2-x"] {
            assert_eq!(
                apply_write(
                    &s,
                    &write(&[(id, "x")], Some(&["b2-0", "b2-1", "b2-2", id]))
                ),
                Err(EditError::UnknownBlock { id: id.into() })
            );
        }
    }
    #[test]
    fn apply_write_changed_block_with_an_unknown_id_and_no_order() {
        assert_eq!(
            apply_write(&state(), &write(&[("b1-9", "x")], None)),
            Err(EditError::UnknownBlock { id: "b1-9".into() })
        );
    }
    #[test]
    fn apply_write_changed_block_missing_from_order() {
        assert_eq!(
            apply_write(&state(), &write(&[("b1-1", "x")], Some(&["b1-0", "b1-2"]))),
            Err(EditError::BadOrder { id: "b1-1".into() })
        );
    }
    #[test]
    fn apply_write_order_names_an_id_neither_known_nor_in_blocks() {
        assert_eq!(
            apply_write(&state(), &write(&[], Some(&["b1-0", "b1-7", "b1-2"]))),
            Err(EditError::BadOrder { id: "b1-7".into() })
        );
    }
    #[test]
    fn apply_write_duplicate_id_in_order() {
        assert_eq!(
            apply_write(&state(), &write(&[], Some(&["b1-0", "b1-0", "b1-2"]))),
            Err(EditError::DuplicateId { id: "b1-0".into() })
        );
        assert_eq!(
            apply_write(&state(), &write(&[("b1-0", "x"), ("b1-0", "y")], None)),
            Err(EditError::DuplicateId { id: "b1-0".into() })
        );
    }
    #[test]
    fn apply_write_a_block_that_carries_a_block_id_attribute() {
        let mut w = write(&[("b1-1", "x")], None);
        w.blocks[0].node.attrs = Some(json!({"blockId":"persistent"}).as_object().unwrap().clone());
        let (doc, _) = apply_write(&state(), &w).unwrap();
        assert_eq!(doc.children()[1], w.blocks[0].node);
    }
    #[test]
    fn apply_write_the_tree_does_not_read_back() {
        use crate::envelope::{LIMITS, parse_page};
        use crate::markdown::writeback::{WriteBackError, write_back};
        use crate::markdown::{NoNamer, NoResolver};
        // a checklist has no other marker (`+` makes it one), so a new checklist right after a kept
        // one is written as one list with it, and the file reads back with one block fewer
        let base = b"+ [ ] x\n";
        let page = parse_page(base, &NoResolver, LIMITS);
        let s = SessionState {
            revision: "r".into(),
            doc: page.doc.clone().unwrap(),
            ids: ids(&["b1-0"]),
            generation: 1,
        };
        let mut w = write(&[("b1-1", "")], Some(&["b1-0", "b1-1"]));
        w.blocks[0].node = page.doc.as_ref().unwrap().children()[0].clone();
        let (doc, _) = apply_write(&s, &w).unwrap();
        assert_eq!(
            write_back(base, &page, &doc, &NoNamer, &NoResolver),
            Err(WriteBackError::BlockSequence)
        );
    }
}
