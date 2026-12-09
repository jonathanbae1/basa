//! The data model, block tree operations and anchors.
//! Probe output is compared with the snapshots under `tests/data/probes/`.
#![allow(unused, clippy::all)]

#[macro_use]
mod probe_harness;

snapshots!(
    p_model_serde,
    p_model_req,
    p_model_req2,
    p_defaults,
    p_disp,
    p_traits,
    p_doc,
    p_doc2,
    p_anchors,
    p_anchors2,
    p_anchors3,
);

#[test]
fn empty_reverse_id_still_marks_a_reverse_relation() {
    use basa_core::model::{PropDef, PropType, RelationDef};

    let mut column = PropDef {
        kind: PropType::Relation,
        relation: Some(RelationDef {
            reverse_of: Some(String::new()),
            ..RelationDef::default()
        }),
        ..PropDef::default()
    };
    assert!(column.is_reverse_relation());
    assert!(column.is_computed());

    column.kind = PropType::Text;
    assert!(!column.is_reverse_relation());
    assert!(!column.is_computed());
}
