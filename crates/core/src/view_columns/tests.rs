use super::*;
use crate::model::PropDef;
use serde_json::json;

fn strings(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).into()).collect()
}
fn database() -> DatabaseDef {
    DatabaseDef {
        properties: ["a", "b", "c", "d"]
            .into_iter()
            .map(|id| PropDef {
                id: id.into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}
fn listed(ids: &[&str]) -> ViewDef {
    ViewDef {
        properties: Some(strings(ids)),
        ..Default::default()
    }
}
fn anchor(id: &str, side: Side) -> Anchor {
    Anchor {
        id: id.into(),
        side,
    }
}

#[test]
fn shown_ids_is_every_property_but_the_hidden_in_database_order() {
    let db = database();
    let view = ViewDef {
        hidden: strings(&["b", "d"]),
        ..Default::default()
    };
    assert_eq!(shown_ids(&db, &view), ["a", "c"]);
    assert_eq!(shown_indexes(&db, &view), [0, 2]);
    assert_eq!(hidden_indexes(&db, &view), [1, 3]);
}

#[test]
fn shown_ids_of_a_listed_view_ignore_title_unknown_ids_and_repeats() {
    let mut view = listed(&["d", "title", "a", "gone", "d"]);
    view.hidden = strings(&["d"]);
    assert_eq!(shown_ids(&database(), &view), ["d", "a"]);
    assert_eq!(hidden_indexes(&database(), &view), [1, 2]);
}

#[test]
fn shown_ids_of_an_empty_list_is_empty() {
    assert!(shown_ids(&database(), &listed(&[])).is_empty());
}

#[test]
fn toggle_shown_writes_hidden_for_an_unlisted_view() {
    let db = database();
    let view = ViewDef {
        hidden: strings(&["b", "b"]),
        ..Default::default()
    };
    let visible = toggle_shown(&db, &view, "b");
    assert!(visible.hidden.is_empty());
    assert_eq!(toggle_shown(&db, &visible, "b").hidden, ["b"]);
    assert!(visible.properties.is_none());
}

#[test]
fn toggle_shown_writes_properties_for_a_listed_view() {
    let db = database();
    let hidden = toggle_shown(&db, &listed(&["d", "b"]), "b");
    assert_eq!(hidden.properties.unwrap(), ["d"]);
    let shown = toggle_shown(&db, &listed(&["d", "b"]), "a");
    assert_eq!(shown.properties.unwrap(), ["d", "b", "a"]);
    assert!(shown.hidden.is_empty());
}

#[test]
fn with_shown_drops_hidden() {
    let view = ViewDef {
        hidden: strings(&["a", "b"]),
        wrap: true,
        ..Default::default()
    };
    let next = with_shown(&view, &strings(&["c", "a"]));
    assert_eq!(next.properties.unwrap(), ["c", "a"]);
    assert!(next.hidden.is_empty() && next.wrap);
}

#[test]
fn toggle_shown_cleans_a_listed_view() {
    let next = toggle_shown(&database(), &listed(&["d", "title", "a", "gone", "d"]), "b");
    assert_eq!(next.properties.unwrap(), ["d", "a", "b"]);
}

#[test]
fn move_shown_makes_the_view_list_its_properties() {
    let view = ViewDef {
        hidden: strings(&["b"]),
        page_icons: true,
        ..Default::default()
    };
    let next = move_shown(&database(), &view, "a", &anchor("d", Side::After)).unwrap();
    assert_eq!(next.properties.unwrap(), ["c", "d", "a"]);
    assert!(next.hidden.is_empty() && next.page_icons);
}

#[test]
fn move_shown_keeps_a_listed_order() {
    let next = move_shown(
        &database(),
        &listed(&["d", "c", "a"]),
        "a",
        &anchor("d", Side::Before),
    )
    .unwrap();
    assert_eq!(next.properties.unwrap(), ["a", "d", "c"]);
}

#[test]
fn move_shown_is_none_when_nothing_would_move() {
    let db = database();
    let view = listed(&["a", "b", "c"]);
    for (mover, target, side) in [
        ("b", "a", Side::After),
        ("b", "b", Side::Before),
        ("d", "a", Side::Before),
        ("a", "d", Side::Before),
    ] {
        assert!(move_shown(&db, &view, mover, &anchor(target, side)).is_none());
    }
}

#[test]
fn with_added_places_beside_the_anchor_or_at_the_end() {
    let view = listed(&["a", "c"]);
    for (target, expected) in [
        (Some(anchor("c", Side::Before)), ["a", "b", "c"]),
        (Some(anchor("a", Side::After)), ["a", "b", "c"]),
        (Some(anchor("z", Side::Before)), ["a", "c", "b"]),
        (None, ["a", "c", "b"]),
    ] {
        assert_eq!(
            with_added(&view, "b", target.as_ref()).properties.unwrap(),
            expected
        );
    }
}

#[test]
fn with_added_leaves_an_unlisted_view() {
    let view = ViewDef {
        hidden: strings(&["n"]),
        ..Default::default()
    };
    assert_eq!(with_added(&view, "n", None), view);
}

#[test]
fn with_added_moves_an_id_the_list_holds() {
    assert_eq!(
        with_added(&listed(&["a", "n", "n", "b"]), "n", None)
            .properties
            .unwrap(),
        ["a", "b", "n"]
    );
    assert_eq!(
        with_added(&listed(&["a", "n"]), "n", Some(&anchor("a", Side::Before)))
            .properties
            .unwrap(),
        ["n", "a"]
    );
}

#[test]
fn without_prop_leaves_the_list_and_hidden() {
    let view = ViewDef {
        hidden: strings(&["b", "b", "h"]),
        date_prop: Some("b".into()),
        ..listed(&["b", "b"])
    };
    let next = without_prop(&view, "b");
    assert_eq!(next.properties, Some(vec![]));
    assert_eq!(next.hidden, ["h"]);
    assert_eq!(next.date_prop.as_deref(), Some("b"));
}

#[test]
fn frozen_count_counts_the_name_column_and_stops_at_the_columns() {
    for (frozen, shown, expected) in [
        (None, 3, 0),
        (Some(1), 3, 1),
        (Some(9), 3, 4),
        (Some(-2), 3, 0),
        (Some(3), 0, 1),
    ] {
        assert_eq!(frozen_count(frozen, shown), expected);
    }
}

#[test]
fn group_key_of_no_value_is_the_empty_string() {
    assert_eq!(group_key_of(None), "");
    assert_eq!(group_key_of(Some("a")), "a");
}

#[test]
fn reorder_groups_moves_a_key_and_is_none_when_nothing_changes() {
    let keys = strings(&["", "a", "b", "c"]);
    assert_eq!(
        reorder_groups(&keys, "c", &anchor("a", Side::Before)).unwrap(),
        ["", "c", "a", "b"]
    );
    assert_eq!(
        reorder_groups(&keys, "", &anchor("c", Side::After)).unwrap(),
        ["a", "b", "c", ""]
    );
    for (mover, target) in [("a", ""), ("a", "a"), ("z", "a"), ("a", "z")] {
        assert!(reorder_groups(&keys, mover, &anchor(target, Side::After)).is_none());
    }
}

#[test]
fn reorder_groups_drops_a_repeated_mover() {
    let keys = strings(&["a", "b", "a"]);
    assert_eq!(
        reorder_groups(&keys, "a", &anchor("b", Side::After)).unwrap(),
        ["b", "a"]
    );
    assert_eq!(reorder_groups(&keys, "a", &anchor("b", Side::Before)), None);
    for raw in [json!({"id":"b","side":"forward"}), json!({"id":"b"})] {
        assert!(reorder_groups(&keys, "a", &serde_json::from_value(raw).unwrap()).is_none());
    }
}

#[test]
fn toggle_group_hidden_adds_removes_and_omits_the_field() {
    let a = toggle_group_hidden(&ViewDef::default(), "a");
    assert_eq!(a.group_hidden, ["a"]);
    let two = toggle_group_hidden(&a, "");
    assert_eq!(two.group_hidden, ["a", ""]);
    assert!(
        json!(toggle_group_hidden(&a, "a"))
            .get("groupHidden")
            .is_none()
    );
}

#[test]
fn with_calc_none_removes_the_entry_and_the_key_when_empty() {
    let view = with_calc(&ViewDef::default(), "title", Some("countAll"));
    assert_eq!(view.calcs.as_ref().unwrap()["title"], "countAll");
    assert!(
        json!(with_calc(&view, "title", None))
            .get("calcs")
            .is_none()
    );
}

#[test]
fn with_calc_keeps_the_other_columns() {
    let view = with_calc(
        &with_calc(&ViewDef::default(), "a", Some("sum")),
        "b",
        Some("countAll"),
    );
    assert_eq!(
        json!(with_calc(&view, "a", Some("average")))["calcs"],
        json!({"a":"average", "b":"countAll"})
    );
}
