use super::*;
use crate::model::{RelationDef, SelectOption};
use serde_json::json;

fn db() -> DatabaseDef {
    let mut properties: Vec<_> = [
        ("status", "Status", PropType::Select),
        ("tags", "Tags", PropType::MultiSelect),
        ("due", "Due", PropType::Date),
        ("link", "Link", PropType::Url),
        ("rel", "Related", PropType::Relation),
        ("total", "Total", PropType::Formula),
        ("notes", "Notes", PropType::Text),
        ("n", "Count", PropType::Number),
        ("done", "Done", PropType::Checkbox),
        ("made", "Made", PropType::Created),
        ("ed", "Edited", PropType::Edited),
        ("roll", "Roll", PropType::Rollup),
        ("btn", "Go", PropType::Button),
        ("rev", "Reverse", PropType::Relation),
        ("dupe1", "Dupe", PropType::Text),
        ("dupe2", "dupe", PropType::Text),
        ("weird", "Wéird Ñame", PropType::Text),
        ("title", "Title", PropType::Text),
    ]
    .into_iter()
    .map(|(id, name, kind)| PropDef {
        id: id.into(),
        name: name.into(),
        kind,
        ..Default::default()
    })
    .collect();
    for (i, names) in [(&["Applied", "Interview"][..]), (&["a", "b", "c"][..])]
        .into_iter()
        .enumerate()
    {
        properties[i].options = names
            .iter()
            .enumerate()
            .map(|(i, name)| SelectOption {
                id: format!("o{}", i + 1),
                name: (*name).into(),
                color: "gray".into(),
            })
            .collect();
    }
    properties[13].relation = Some(RelationDef {
        database: Some("x".into()),
        reverse_of: Some("y".into()),
        limit: None,
    });
    DatabaseDef {
        properties,
        ..Default::default()
    }
}
fn object(value: Value) -> Map<String, Value> {
    let Value::Object(object) = value else {
        panic!("test needs an object")
    };
    object
}

fn write(extra: Value, prop: &str, value: Value) -> Value {
    Value::Object(write_template_value(
        &db(),
        &object(extra),
        prop,
        &serde_json::from_value(value).unwrap(),
    ))
}

#[test]
fn read_template_values_takes_keys_named_like_properties() {
    let read = read_template_values(
        &db(),
        &object(json!({"templateFor":"db", "status":"Applied", "Due":"2026-12-01", "other":1})),
    );
    assert_eq!(
        json!(read.properties),
        json!({"status":"o1","due":"2026-12-01"})
    );
    assert_eq!(json!(read.extra), json!({"templateFor":"db","other":1}));
}

#[test]
fn read_template_values_adds_a_missing_option_with_a_stable_id() {
    let database = db();
    let input = object(json!({"Status":"Zeta", "Tags":["new", "a", "new"]}));
    for _ in 0..2 {
        let read = read_template_values(&database, &input);
        assert_eq!(
            read.database.properties[0].options[2],
            SelectOption {
                id: "template-option-1".into(),
                name: "Zeta".into(),
                color: "orange".into()
            }
        );
        assert_eq!(read.database.properties[1].options[3].color, "yellow");
        assert_eq!(
            json!(read.properties),
            json!({"status":"template-option-1", "tags":["template-option-2","o1"]})
        );
    }
    assert_eq!(database.properties[0].options.len(), 2);
}

#[test]
fn read_template_values_keeps_a_value_the_property_cannot_hold() {
    let extra =
        object(json!({"Due":"next {{date}}","Tags":[],"Notes":["x"],"Count":"abc","Total":5}));
    let read = read_template_values(&db(), &extra);
    assert!(read.properties.is_empty());
    assert_eq!(read.extra, extra);
}

#[test]
fn read_template_values_equals_adopt_rows_with_a_counter() {
    let mut database = db();
    database.properties[5].formula = Some("1".into());
    let cases = [
        json!({}),
        json!({"templateFor":"db", "x":1}),
        json!({"STATUS":"Applied","due":"2026-12-01","TAGS":["a","b"]}),
        json!({"Status":"Applied","status":"Interview"}),
        json!({"Status":"Interview2"}),
        json!({"Status":"applied"}),
        json!({"Status":" Applied "}),
        json!({"Status":""}),
        json!({"Status":5}),
        json!({"Status":["Applied"]}),
        json!({"Tags":["a","zzz","b","a"]}),
        json!({"Tags":"a"}),
        json!({"Tags":["a",1,null]}),
        json!({"Tags":[]}),
        json!({"Tags":["new1","new2","new1"]}),
        json!({"Due":"2026-12-01"}),
        json!({"Due":"2026-12-01T09:30"}),
        json!({"Due":"2026-12-01/2026-12-05"}),
        json!({"Due":"next {{date}}"}),
        json!({"Due":5}),
        json!({"Due":""}),
        json!({"Due":"1970-01-01T00:00:00.000Z"}),
        json!({"Link":"https://example.com"}),
        json!({"Link":4}),
        json!({"Notes":"Call {{date}}"}),
        json!({"Notes":7}),
        json!({"Notes":true}),
        json!({"Notes":["x"]}),
        json!({"Notes":null}),
        json!({"Notes":""}),
        json!({"Notes":"  "}),
        json!({"Count":3}),
        json!({"Count":"3"}),
        json!({"Count":"abc"}),
        json!({"Count":-2.5}),
        json!({"Count":true}),
        json!({"Done":true}),
        json!({"Done":false}),
        json!({"Done":"true"}),
        json!({"Done":"yes"}),
        json!({"Done":1}),
        json!({"Related":["[[a]]","[[b]]"]}),
        json!({"Related":["a"]}),
        json!({"Related":"[[a]]"}),
        json!({"Total":5,"Made":"x","Edited":"y","Roll":"r","Go":"g","Reverse":["q"]}),
        json!({"Dupe":"x","dupe":"y"}),
        json!({"wéird ñame":"ok","WÉIRD ÑAME":"ok2"}),
        json!({"Title":"T"}),
        json!({"title":"T"}),
        json!({"id":"abc","order":1}),
        json!({"Notes":{"a":1}}),
        json!({"Status":"Zeta"}),
        json!({"Status":"zeta"}),
        json!({"Count":null}),
        json!({"Notes":false}),
        json!({"Related":[]}),
        json!({"Status":"n","Tags":["m"]}),
        json!({"Due":"{{date}}"}),
    ];
    for extra in cases.map(object) {
        let row = RowFields {
            extra,
            ..Default::default()
        };
        let result = read_template_values(&database, &row.extra);
        let mut ids = (1..).map(|n| format!("template-option-{n}"));
        let adopted = adopt_rows(
            &database,
            std::slice::from_ref(&row),
            &mut || ids.next().unwrap(),
            &[],
        );
        let expected = adopted.rows.into_iter().next().unwrap_or(row);
        assert_eq!(result.database, adopted.database);
        assert_eq!(result.properties, expected.properties);
        assert_eq!(result.extra, expected.extra);
    }
}

#[test]
fn write_template_value_names_an_option_and_writes_strings() {
    for (prop, value, expected) in [
        ("status", "o1", json!({"Status":"Applied"})),
        ("due", "2026-12-01", json!({"Due":"2026-12-01"})),
        (
            "link",
            "https://example.com",
            json!({"Link":"https://example.com"}),
        ),
        ("notes", "{{date}}", json!({"Notes":"{{date}}"})),
    ] {
        assert_eq!(write(json!({}), prop, json!(value)), expected);
    }
}

#[test]
fn write_template_value_writes_a_relation_as_links() {
    assert_eq!(
        write(json!({}), "rel", json!(["a", "b"])),
        json!({"Related":["[[a]]","[[b]]"]})
    );
}

#[test]
fn write_template_value_removes_when_empty_and_keeps_the_place() {
    let next = write(json!({"a":1,"Due":"x","b":2}), "due", json!("2026-12-01"));
    assert_eq!(
        next.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["a", "Due", "b"]
    );
    assert_eq!(write(next, "due", Value::Null), json!({"a":1,"b":2}));
}

#[test]
fn write_template_value_ignores_computed_and_unknown() {
    for prop in ["total", "made", "ed", "missing"] {
        assert_eq!(write(json!({"a":1}), prop, json!("x")), json!({"a":1}));
    }
    assert_eq!(write(json!({}), "roll", json!("r")), json!({"Roll":"r"}));
    assert_eq!(write(json!({}), "btn", json!("b")), json!({"Go":"b"}));
    assert_eq!(
        write(json!({}), "rev", json!("x")),
        json!({"Reverse":["[[x]]"]})
    );
}

#[test]
fn write_template_value_does_not_touch_its_input() {
    let extra = object(json!({"Due":"2026-12-01"}));
    let next = write_template_value(&db(), &extra, "due", &PropValue::Null);
    assert_eq!(extra["Due"], json!("2026-12-01"));
    assert!(next.is_empty());
}

#[test]
fn write_template_value_select_by_first_found_name() {
    assert_eq!(
        write(json!({}), "status", json!(["missing", "o2", "o1"])),
        json!({"Status":"Interview"})
    );
    assert_eq!(
        write(json!({"Status":"old"}), "status", json!("missing")),
        json!({})
    );
}

#[test]
fn write_template_value_multi_select_drops_unknown_ids() {
    assert_eq!(
        write(json!({}), "tags", json!(["o1", "missing", "o1", "o2"])),
        json!({"Tags":["a","a","b"]})
    );
    assert_eq!(write(json!({"Tags":["old"]}), "tags", json!([])), json!({}));
}

#[test]
fn write_template_value_number_only_finite() {
    for number in [0.0, -2.5, 1e21] {
        assert_eq!(write(json!({}), "n", json!(number))["Count"], json!(number));
    }
    assert_eq!(write(json!({"Count":3}), "n", json!("3")), json!({}));
    let extra = object(json!({"Count":3}));
    assert!(write_template_value(&db(), &extra, "n", &PropValue::Number(f64::NAN)).is_empty());
}

#[test]
fn write_template_value_checkbox_only_true() {
    assert_eq!(write(json!({}), "done", json!(true)), json!({"Done":true}));
    assert_eq!(write(json!({"Done":true}), "done", json!(false)), json!({}));
    assert_eq!(write(json!({}), "done", json!("true")), json!({}));
}

#[test]
fn write_template_value_relation_wraps_every_string() {
    assert_eq!(
        write(json!({}), "rel", json!(["[[a]]", "", "b"])),
        json!({"Related":["[[[[a]]]]","[[b]]"]})
    );
    assert_eq!(
        write(json!({}), "rel", json!(5)),
        json!({"Related":["[[5]]"]})
    );
}

#[test]
fn write_template_value_text_joins_a_list() {
    assert_eq!(
        write(json!({}), "notes", json!(["a", "b"])),
        json!({"Notes":"a,b"})
    );
    assert_eq!(write(json!({}), "notes", json!([""])), json!({"Notes":""}));
    assert_eq!(write(json!({}), "link", json!("  ")), json!({"Link":"  "}));
}

#[test]
fn write_template_value_keeps_the_spelling_of_the_key() {
    assert_eq!(
        write(json!({"status":"Applied"}), "status", json!("o2")),
        json!({"status":"Interview"})
    );
    let two = json!({"Dupe":"x","dupe":"y"});
    assert_eq!(
        write(two.clone(), "dupe1", json!("z")),
        json!({"Dupe":"z","dupe":"y"})
    );
    assert_eq!(
        write(two, "dupe2", json!("z")),
        json!({"Dupe":"x","dupe":"z"})
    );
}

#[test]
fn write_template_value_removes_the_key_when_empty() {
    let next = write(
        json!({"alpha":1,"DUE":"x","beta":2,"gamma":3}),
        "due",
        json!(""),
    );
    assert_eq!(
        next.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["alpha", "beta", "gamma"]
    );
}
