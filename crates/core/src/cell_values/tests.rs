use super::*;
use crate::model::RelationDef;
use serde_json::json;

fn prop(id: &str, kind: PropType) -> PropDef {
    PropDef {
        id: id.into(),
        kind,
        ..Default::default()
    }
}
fn row(id: &str) -> PageMeta {
    PageMeta::new(id.into(), None, format!("{id}.md"))
}

#[test]
fn cell_value_by_property_type() {
    let mut row = row("r");
    row.created_at = 10.0;
    row.updated_at = 20.0;
    row.properties.insert("n".into(), PropValue::Number(0.0));
    row.properties
        .insert("b".into(), PropValue::Text("not a value".into()));
    let values = Computed::from([(
        "r".into(),
        BTreeMap::from([
            ("f".into(), json!({"error": "broken"})),
            ("u".into(), json!(["a"])),
            ("reverse".into(), json!(false)),
            ("created".into(), json!("ignored")),
        ]),
    )]);
    let reverse = PropDef {
        relation: Some(RelationDef {
            reverse_of: Some("forward".into()),
            ..Default::default()
        }),
        ..prop("reverse", PropType::Relation)
    };
    for (property, expected) in [
        (prop("n", PropType::Number), json!(0.0)),
        (prop("f", PropType::Formula), json!({"error": "broken"})),
        (prop("u", PropType::Rollup), json!(["a"])),
        (reverse, json!(false)),
        (prop("created", PropType::Created), json!(10.0)),
        (prop("edited", PropType::Edited), json!(20.0)),
        (prop("b", PropType::Button), Value::Null),
        (prop("title", PropType::Text), Value::Null),
    ] {
        assert_eq!(
            cell_value(&property, &row, Some(&values)),
            expected,
            "{}",
            property.id
        );
    }
}

#[test]
fn cell_value_computed_missing_is_null() {
    let mut row = row("r");
    row.properties.insert(
        "f".into(),
        PropValue::Text("stored formula is ignored".into()),
    );
    let p = prop("f", PropType::Formula);
    assert_eq!(cell_value(&p, &row, None), Value::Null);
    assert_eq!(cell_value(&p, &row, Some(&Computed::new())), Value::Null);
    let values = Computed::from([("r".into(), BTreeMap::from([("other".into(), json!(5))]))]);
    assert_eq!(cell_value(&p, &row, Some(&values)), Value::Null);
}

#[test]
fn cell_values_is_cell_value_per_cell() {
    let mut a = row("a");
    a.properties.insert("n".into(), PropValue::Number(12.0));
    let db = DatabaseDef {
        properties: vec![prop("n", PropType::Number), prop("f", PropType::Formula)],
        ..Default::default()
    };
    let values = Computed::from([("b".into(), BTreeMap::from([("f".into(), json!("y"))]))]);
    assert_eq!(
        json!(cell_values(&db, &[a, row("b")], Some(&values))),
        json!({"a":{"n":12.0,"f":null},"b":{"n":null,"f":"y"}})
    );
}
