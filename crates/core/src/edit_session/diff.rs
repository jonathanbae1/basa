//! Diffing top-level document blocks into ordered patch operations.

use std::collections::HashSet;

use super::{EditError, PatchOp};
use crate::model::DocNode;

/// Returns block operations and the resulting ids. The caller must compare document attributes
/// separately and include the complete new attributes as `docAttrs` when they differ.
pub fn diff_docs(
    old: &DocNode,
    old_ids: &[String],
    new: &DocNode,
    mint: &mut dyn FnMut() -> String,
) -> Result<(Vec<PatchOp>, Vec<String>), EditError> {
    let old_blocks = old.children();
    let new_blocks = new.children();
    if old_blocks.len() != old_ids.len() {
        return Err(EditError::Internal {
            message: "block and id counts differ".into(),
        });
    }
    let mut used = HashSet::new();
    for id in old_ids {
        if !used.insert(id.clone()) {
            return Err(EditError::DuplicateId { id: id.clone() });
        }
    }

    // Longest common subsequence anchors equal blocks. Equal candidates are resolved
    // deterministically, preferring to discard an old block on a tie.
    let n = old_blocks.len();
    let m = new_blocks.len();
    let mut lcs = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if old_blocks[i] == new_blocks[j] {
                1 + lcs[i + 1][j + 1]
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut anchors = Vec::new();
    while i < n && j < m {
        if old_blocks[i] == new_blocks[j] {
            anchors.push((i, j));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    anchors.push((n, m));

    let mut ops = Vec::new();
    let mut ids = Vec::with_capacity(m);
    let (mut oi, mut nj) = (0, 0);
    for (end_old, end_new) in anchors {
        let paired = (end_old - oi).min(end_new - nj);
        for k in 0..paired {
            let id = old_ids[oi + k].clone();
            ops.push(PatchOp::Replace {
                id: id.clone(),
                node: new_blocks[nj + k].clone(),
            });
            ids.push(id);
        }
        for id in &old_ids[oi + paired..end_old] {
            ops.push(PatchOp::Delete { id: id.clone() });
        }
        for node in &new_blocks[nj + paired..end_new] {
            let id = mint();
            if !used.insert(id.clone()) {
                return Err(EditError::DuplicateId { id });
            }
            ops.push(PatchOp::Insert {
                id: id.clone(),
                after: ids.last().cloned(),
                node: node.clone(),
            });
            ids.push(id);
        }
        if end_old < n {
            ids.push(old_ids[end_old].clone());
        }
        oi = end_old + 1;
        nj = end_new + 1;
    }
    Ok((ops, ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc(items: &[u8]) -> DocNode {
        DocNode::new("doc").with_content(
            items
                .iter()
                .map(|v| DocNode::new("paragraph").with_content(vec![DocNode::text(v.to_string())]))
                .collect(),
        )
    }
    fn run(old: &DocNode, new: &DocNode) -> (Vec<PatchOp>, Vec<String>) {
        let ids = (0..old.children().len())
            .map(|i| format!("b1-{i}"))
            .collect::<Vec<_>>();
        let mut counter = 0;
        diff_docs(old, &ids, new, &mut || {
            let id = format!("h1-{counter}");
            counter += 1;
            id
        })
        .unwrap()
    }
    fn apply(old: &DocNode, ops: &[PatchOp]) -> (Vec<DocNode>, Vec<String>) {
        let mut nodes = old.children().to_vec();
        let mut ids = (0..nodes.len())
            .map(|i| format!("b1-{i}"))
            .collect::<Vec<_>>();
        for op in ops {
            match op {
                PatchOp::Replace { id, node } => {
                    let i = ids.iter().position(|x| x == id).unwrap();
                    nodes[i] = node.clone();
                }
                PatchOp::Delete { id } => {
                    let i = ids.iter().position(|x| x == id).unwrap();
                    ids.remove(i);
                    nodes.remove(i);
                }
                PatchOp::Insert { id, after, node } => {
                    let i = after
                        .as_ref()
                        .map_or(0, |a| ids.iter().position(|x| x == a).unwrap() + 1);
                    ids.insert(i, id.clone());
                    nodes.insert(i, node.clone());
                }
            }
        }
        (nodes, ids)
    }
    #[test]
    fn equal_docs() {
        let d = doc(&[1, 2]);
        let (ops, ids) = run(&d, &d);
        assert!(ops.is_empty());
        assert_eq!(ids, ["b1-0", "b1-1"]);
    }
    #[test]
    fn changed_block() {
        let (ops, ids) = run(&doc(&[1]), &doc(&[2]));
        assert!(matches!(&ops[..], [PatchOp::Replace { id, .. }] if id == "b1-0"));
        assert_eq!(ids, ["b1-0"]);
    }
    #[test]
    fn insert_between() {
        let (ops, _) = run(&doc(&[1, 3]), &doc(&[1, 2, 3]));
        assert!(
            matches!(&ops[..], [PatchOp::Insert { id, after: Some(a), .. }] if id == "h1-0" && a == "b1-0")
        );
    }
    #[test]
    fn insert_at_top() {
        let (ops, _) = run(&doc(&[2]), &doc(&[1, 2]));
        assert!(matches!(&ops[..], [PatchOp::Insert { after: None, .. }]));
    }
    #[test]
    fn remove_block() {
        let (ops, _) = run(&doc(&[1, 2]), &doc(&[2]));
        assert!(matches!(&ops[..], [PatchOp::Delete { id }] if id == "b1-0"));
    }
    #[test]
    fn insert_pair() {
        let (ops, _) = run(&doc(&[1, 4]), &doc(&[1, 2, 3, 4]));
        assert!(
            matches!(&ops[..], [PatchOp::Insert { id, .. }, PatchOp::Insert { after: Some(a), .. }] if id == a)
        );
    }
    #[test]
    fn gap() {
        let (ops, _) = run(&doc(&[1, 2, 3, 7]), &doc(&[1, 4, 5, 6, 7]));
        assert!(matches!(
            &ops[..],
            [
                PatchOp::Replace { .. },
                PatchOp::Replace { .. },
                PatchOp::Insert { .. }
            ]
        ));
        let (ops, _) = run(&doc(&[1, 2, 3, 4, 7]), &doc(&[1, 5, 7]));
        assert!(matches!(
            &ops[..],
            [
                PatchOp::Replace { .. },
                PatchOp::Delete { .. },
                PatchOp::Delete { .. }
            ]
        ));
    }
    #[test]
    fn move_block() {
        let (ops, _) = run(&doc(&[1, 2]), &doc(&[2, 1]));
        assert!(matches!(
            &ops[..],
            [PatchOp::Delete { .. }, PatchOp::Insert { .. }]
        ));
    }
    #[test]
    fn attributes() {
        let old = doc(&[1]);
        let mut new = old.clone();
        new.attrs = Some(serde_json::from_value(json!({"definitions": ["x"]})).unwrap());
        let (ops, ids) = run(&old, &new);
        assert!(ops.is_empty());
        assert_eq!(ids, ["b1-0"]);
        assert_ne!(old.attrs, new.attrs);
    }
    #[test]
    fn repeated() {
        let old = doc(&[1, 1, 2]);
        let new = doc(&[1, 2, 1]);
        let (ops, ids) = run(&old, &new);
        assert_eq!((ops.clone(), ids.clone()), run(&old, &new));
        assert_eq!(apply(&old, &ops), (new.children().to_vec(), ids));
    }
    #[test]
    fn seeded_property() {
        let mut seed = 0x694a_b51du64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 32) as usize
        };
        for _ in 0..2000 {
            let a = next() % 12;
            let b = next() % 12;
            let old = doc(&(0..a).map(|_| (next() % 8) as u8).collect::<Vec<_>>());
            let new = doc(&(0..b).map(|_| (next() % 8) as u8).collect::<Vec<_>>());
            let (ops, ids) = run(&old, &new);
            assert_eq!(apply(&old, &ops), (new.children().to_vec(), ids.clone()));
            for (idx, id) in ids.iter().enumerate() {
                if let Some(old_idx) = id.strip_prefix("b1-").and_then(|n| n.parse::<usize>().ok())
                    && !ops.iter().any(
                        |op| matches!(op, PatchOp::Replace { id: replaced, .. } if replaced == id),
                    )
                {
                    assert_eq!(old.children()[old_idx], new.children()[idx]);
                }
            }
        }
    }
    #[test]
    fn mint_counter() {
        let old = doc(&[]);
        let new = doc(&[1]);
        let mut counter = 0;
        let mut mint = || {
            let id = format!("h3-{counter}");
            counter += 1;
            id
        };
        assert_eq!(diff_docs(&old, &[], &new, &mut mint).unwrap().1, ["h3-0"]);
        assert_eq!(diff_docs(&old, &[], &new, &mut mint).unwrap().1, ["h3-1"]);
        let mut mint_next = || "h4-0".to_string();
        assert_eq!(
            diff_docs(&old, &[], &new, &mut mint_next).unwrap().1,
            ["h4-0"]
        );
    }
    #[test]
    fn revision_only() {
        let d = doc(&[1, 2]);
        assert!(run(&d, &d).0.is_empty());
    }
}
