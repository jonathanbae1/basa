use super::*;
use crate::model::PageMeta;

fn node(id: &str, depth: usize, children: usize) -> SubItemNode {
    SubItemNode {
        id: id.into(),
        parent: None,
        depth,
        children,
        cyclic: false,
    }
}

#[test]
fn shown_nodes_leaves_out_everything_under_a_collapsed_row() {
    let nodes = [
        node("a", 0, 1),
        node("b", 1, 1),
        node("c", 2, 0),
        node("d", 0, 0),
    ];
    for (collapsed, expected) in [
        (&["a"][..], &["a", "d"][..]),
        (&["b"][..], &["a", "b", "d"][..]),
        (&[][..], &["a", "b", "c", "d"][..]),
    ] {
        let collapsed = collapsed.iter().map(|id| (*id).to_owned()).collect();
        let shown = shown_nodes(&nodes, &collapsed);
        assert_eq!(
            shown
                .iter()
                .map(|node| node.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        assert!(std::ptr::eq(shown[0], &raw const nodes[0]));
    }
}

#[test]
fn nested_mode_ignores_unknown_modes_but_requires_nonempty_key() {
    let mut db = DatabaseDef::default();
    assert!(!is_nested(&db, &ViewDef::default()));
    db.sub_items = Some(String::new());
    assert!(!is_nested(&db, &ViewDef::default()));
    db.sub_items = Some("stored".into());
    assert!(is_nested(
        &db,
        &ViewDef {
            sub_items: Some("unknown".into()),
            ..Default::default()
        }
    ));
    assert!(!is_nested(
        &db,
        &ViewDef {
            sub_items: Some("flat".into()),
            ..Default::default()
        }
    ));
}

fn ids() -> impl FnMut() -> String {
    let mut n = 0;
    move || {
        n += 1;
        format!("id{n}")
    }
}

#[test]
fn with_self_relation_builds_parent_item_and_sub_items() {
    let db = with_self_relation(
        &DatabaseDef::default(),
        "db",
        SelfRelation::SubItems,
        &mut ids(),
    );
    let [parent, children] = db.properties.as_slice() else {
        panic!("expected a relation pair")
    };
    assert_eq!(db.sub_items.as_deref(), Some("id1"));
    assert_eq!(
        (&parent.name[..], parent.kind, &parent.id[..]),
        ("Parent item", PropType::Relation, "id1")
    );
    assert_eq!(
        parent.relation,
        Some(RelationDef {
            database: Some("db".into()),
            limit: Some(1),
            reverse_of: None
        })
    );
    assert_eq!((&children.name[..], &children.id[..]), ("Sub-items", "id2"));
    assert_eq!(
        children.relation,
        Some(RelationDef {
            database: Some("db".into()),
            limit: None,
            reverse_of: Some(parent.id.clone())
        })
    );
}

#[test]
fn with_self_relation_builds_blocked_by_and_blocking_without_a_limit() {
    let db = with_self_relation(
        &DatabaseDef::default(),
        "db",
        SelfRelation::Dependencies,
        &mut ids(),
    );
    assert_eq!(db.dependencies.as_deref(), Some("id1"));
    assert_eq!(db.properties[0].name, "Blocked by");
    assert_eq!(db.properties[0].relation.as_ref().unwrap().limit, None);
    assert_eq!(db.properties[1].name, "Blocking");
    assert_eq!(
        db.properties[1]
            .relation
            .as_ref()
            .unwrap()
            .reverse_of
            .as_deref(),
        Some("id1")
    );
}

#[test]
fn with_self_relation_numbers_taken_names() {
    let db = DatabaseDef {
        properties: ["parent item", "Sub-items", "Sub-items 2"]
            .into_iter()
            .map(|name| PropDef {
                name: name.into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let next = with_self_relation(&db, "db", SelfRelation::SubItems, &mut ids());
    assert_eq!(
        (&next.properties[3].name[..], &next.properties[4].name[..]),
        ("Parent item 2", "Sub-items 3")
    );
}

#[test]
fn plan_turn_on_is_one_database_set_and_the_key_is_set_once() {
    let mut state = WorkspaceState::default();
    let mut db = PageMeta::new("db".into(), None, "DB.md".into());
    db.database = Some(DatabaseDef {
        views: vec![ViewDef {
            properties: Some(vec![]),
            ..Default::default()
        }],
        ..Default::default()
    });
    state.pages.insert(db.id.clone(), db);
    let plan = plan_turn_on(&state, "db", SelfRelation::SubItems, &mut ids(), 1.0).unwrap();
    let [Command::DatabaseSet { id, database, .. }] = plan.as_slice() else {
        panic!("expected one database.set")
    };
    assert_eq!(id, "db");
    assert_eq!(database.sub_items.as_deref(), Some("id1"));
    assert_eq!(
        database.views[0].properties.as_ref().unwrap(),
        &["id1", "id2"]
    );
    state.pages.get_mut("db").unwrap().database = Some(database.clone());
    assert_eq!(
        plan_turn_on(
            &state,
            "db",
            SelfRelation::SubItems,
            &mut || panic!("ids already exist"),
            1.0
        ),
        Some(plan)
    );
}

#[test]
fn shown_nodes_ignores_a_collapsed_marker_on_a_leaf() {
    let nodes = [node("a", 0, 1), node("d", 0, 0), node("e", 1, 0)];
    assert_eq!(
        shown_nodes(&nodes, &BTreeSet::from(["d".to_owned()])),
        [&nodes[0], &nodes[1], &nodes[2]]
    );
}
