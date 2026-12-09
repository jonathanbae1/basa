use super::{database_logic::TABLE, run};
use crate::host::{Kind, set_handler};
use basa_core::db_actions::{self as actions, PICKER_TYPES};
use basa_core::model::{DatabaseDef, PropDef, PropType, ViewDef};
use basa_core::timeline::{self, Span, Zoom};
use basa_core::{cell_values, sub_item_view, template_values, view_columns};
use serde_json::{Value, json};

fn call(name: &str, args: Value) -> Value {
    serde_json::from_str(&run(name, &args.to_string())).unwrap()
}
fn eq(name: &str, arguments: Value, expected: Value) {
    assert_eq!(call(name, arguments), json!({"ok": expected}), "{name}");
}

fn fixture() -> (Value, DatabaseDef, ViewDef, PropDef) {
    let a = PropDef {
        id: "a".into(),
        name: "A".into(),
        kind: PropType::Date,
        ..Default::default()
    };
    let b = PropDef {
        id: "b".into(),
        name: "B".into(),
        kind: PropType::Select,
        ..Default::default()
    };
    let view = ViewDef {
        id: "view".into(),
        name: "View".into(),
        kind: "table".into(),
        date_prop: Some("a".into()),
        ..Default::default()
    };
    let db = DatabaseDef {
        properties: vec![a.clone(), b],
        views: vec![view.clone()],
        ..Default::default()
    };
    let pages = json!({
        "db": {"id":"db", "database":db, "title":"Task board", "path":"Tasks.md"},
        "r": {"id":"r", "parentId":"db", "title":"Task", "path":"Tasks/Task.md", "properties":{"a":"2026-11-10"}},
        "tpl": {"id":"tpl", "title":"Template", "path":"Templates/T.md", "extra":{"templateFor":"db"}},
        "proj": {"id":"proj", "path":"Projects.md", "database":{"properties":[{"id":"rev","name":"Tasks","type":"relation","relation":{"database":"db","reverseOf":"rel"}}],"views":[]}},
        "pr": {"id":"pr", "parentId":"proj", "title":"Project", "path":"Projects/Project.md"},
    });
    (pages, db, view, a)
}

#[test]
fn every_named_export_rejects_malformed_arguments() {
    for &(name, _) in TABLE {
        let result = call(name, json!([{}]));
        let message = result["error"]["message"]
            .as_str()
            .unwrap_or_else(|| panic!("{name} accepted bad args: {result}"));
        assert!(message.starts_with("argument "), "{name}: {message}");
    }
    for (name, args, message) in [
        ("dayKey", json!([1.5]), "argument 0 must be an integer"),
        (
            "daysFor",
            json!([null, "day"]),
            "argument 0 must be a number",
        ),
        (
            "daysFor",
            json!([1, "decade"]),
            "argument 1: unknown zoom decade",
        ),
        (
            "frozenCount",
            json!([1.5, 3]),
            "argument 0 must be an integer",
        ),
        ("dayKey", json!([100_000_001]), "Invalid time value"),
    ] {
        assert_eq!(call(name, args)["error"]["message"], message);
    }
}

#[test]
fn all_database_logic_names_and_constants_are_advertised() {
    let exports = call("exports", json!([]));
    let names = exports["ok"]["functions"].as_array().unwrap();
    for &(name, _) in TABLE {
        assert_eq!(names.iter().filter(|entry| **entry == name).count(), 1);
    }
    let constants = call("constants", json!([]));
    let constants = &constants["ok"];
    assert_eq!(constants["PICKER_TYPES"], json!(PICKER_TYPES));
    assert_eq!(
        constants["ZOOMS"],
        json!(["day", "week", "month", "quarter", "year"])
    );
    assert_eq!(constants["DEFAULT_ZOOM"], "month");
    assert_eq!(
        constants["DAY_WIDTH"],
        json!({"day":44.0,"week":18.0,"month":6.0,"quarter":2.4,"year":0.9})
    );
    assert_eq!(constants["MAX_TICKS"], 2000);
}

#[test]
fn timeline_adapters_use_the_core_and_the_per_instant_offset() {
    let (state, mut db, mut view, date) = fixture();
    let today = 20767;
    let span = Span {
        start: today,
        end: today + 3,
    };
    let cases = [
        ("dayNumber", json!(["2026-11-10"]), json!(today)),
        ("dayKey", json!([today]), json!("2026-11-10")),
        (
            "canDrag",
            json!([date, null]),
            json!(timeline::can_drag(Some(&date), None)),
        ),
        ("daysFor", json!([9.450_000_000_000_001, "year"]), json!(11)),
        (
            "dragSpan",
            json!([span, "move", 3]),
            json!(timeline::drag_span(span, timeline::DragMode::Move, 3)),
        ),
        (
            "daysFor",
            json!([-22, "day"]),
            json!(timeline::days_for(-22.0, Zoom::Day)),
        ),
        (
            "dropCommand",
            json!(["r", span, date, null, 7]),
            json!(timeline::drop_command("r", span, &date, None, 7.0)),
        ),
        (
            "axisRange",
            json!([[span], today, "week"]),
            json!(timeline::axis_range(&[span], today, Zoom::Week)),
        ),
        (
            "axisOf",
            json!([today, today + 3, "month"]),
            json!(timeline::axis_of(today, today + 3, Zoom::Month)),
        ),
        (
            "openingScroll",
            json!([[span], today, 20720, "quarter", 700]),
            json!(timeline::opening_scroll(
                &[span],
                today,
                20720,
                Zoom::Quarter,
                700.0
            )),
        ),
        (
            "clampSpan",
            json!([span, today + 1, today + 2]),
            json!(timeline::clamp_span(span, today + 1, today + 2)),
        ),
        (
            "arrowPath",
            json!([100, 18, 90, 54, 36]),
            json!(timeline::arrow_path(100.0, 18.0, 90.0, 54.0, 36.0)),
        ),
        ("dependencyEdges", json!([state, db, ["r"]]), json!([])),
    ];
    for (name, args, expected) in cases {
        eq(name, args, expected);
    }
    let created = PropDef {
        id: "created".into(),
        name: "Created".into(),
        kind: PropType::Created,
        ..Default::default()
    };
    view.date_prop = Some(created.id.clone());
    db.properties.push(created.clone());
    let args = json!([state, "db", db, view, [{"id":"r", "createdAt":1_794_353_400_000_i64}], "2026-11-10"]);
    set_handler(Some(Box::new(|kind, input| {
        assert_eq!(kind, Kind::UtcOffset);
        assert_eq!(input, "1794353400000");
        Some("540".into())
    })));
    let result = call("timelineBars", args.clone());
    set_handler(Some(Box::new(|_, _| Some("not a number".into()))));
    let invalid = call("timelineBars", args);
    set_handler(None);
    assert_eq!(
        result["ok"],
        json!({"start":created,"end":null,"bars":[{"id":"r","start":20768,"end":20768}],"undated":[]})
    );
    assert!(
        invalid["error"]["message"]
            .as_str()
            .unwrap()
            .contains("offset")
    );
}

#[test]
fn view_and_cell_adapters_keep_wire_shapes() {
    let (state, db, view, a) = fixture();
    let anchor = view_columns::Anchor {
        id: "b".into(),
        side: view_columns::Side::After,
    };
    let row = super::page_from(&state["r"]).unwrap();
    let cases = [
        (
            "shownIndexes",
            json!([db, view]),
            json!(view_columns::shown_indexes(&db, &view)),
        ),
        (
            "hiddenIndexes",
            json!([db, view]),
            json!(view_columns::hidden_indexes(&db, &view)),
        ),
        (
            "toggleShown",
            json!([db, view, "a"]),
            json!(view_columns::toggle_shown(&db, &view, "a")),
        ),
        (
            "moveShown",
            json!([db, view, "a", anchor]),
            json!(view_columns::move_shown(&db, &view, "a", &anchor)),
        ),
        (
            "frozenCount",
            json!([-1, 2]),
            json!(view_columns::frozen_count(Some(-1), 2)),
        ),
        (
            "groupKeyOf",
            json!([null]),
            json!(view_columns::group_key_of(None)),
        ),
        (
            "reorderGroups",
            json!([["a", "b"], "a", anchor]),
            json!(["b", "a"]),
        ),
        (
            "toggleGroupHidden",
            json!([view, ""]),
            json!(view_columns::toggle_group_hidden(&view, "")),
        ),
        (
            "withCalc",
            json!([view, "title", "countAll"]),
            json!(view_columns::with_calc(&view, "title", Some("countAll"))),
        ),
        (
            "isNested",
            json!([db, view]),
            json!(sub_item_view::is_nested(&db, &view)),
        ),
        (
            "shownNodes",
            json!([[{"id":"a","depth":0,"children":1,"cyclic":false},{"id":"b","parent":"a","depth":1,"children":0,"cyclic":false},{"id":"c","depth":0,"children":0,"cyclic":false}],["a"]]),
            json!([0, 2]),
        ),
        (
            "readTemplateValues",
            json!([db, {"A":"2026-11-10"}]),
            json!(template_values::read_template_values(
                &db,
                json!({"A":"2026-11-10"}).as_object().unwrap()
            )),
        ),
        (
            "isTemplateComputed",
            json!([a]),
            json!(template_values::is_computed(&a)),
        ),
        (
            "cellValue",
            json!([a, state["r"], null]),
            cell_values::cell_value(&a, &row, None),
        ),
        (
            "cellValues",
            json!([db, [state["r"]], null]),
            json!(cell_values::cell_values(&db, &[row], None)),
        ),
        (
            "hasComputed",
            json!([db]),
            json!(cell_values::has_computed(&db)),
        ),
        ("templatesOf", json!([state, "db"]), json!(["tpl"])),
        (
            "templateTitle",
            json!([" Template "]),
            json!(actions::template_title(" Template ")),
        ),
        (
            "templateTarget",
            json!([state, "tpl"]),
            json!({"id":"db","database":db}),
        ),
        (
            "freeName",
            json!([db, "A"]),
            json!(actions::free_name(&db, "A")),
        ),
        ("linksOf", json!([["[[a]]", "b"]]), json!(["[[a]]", "b"])),
        (
            "isReverseRelation",
            json!([a]),
            json!(actions::is_reverse_relation(&a)),
        ),
        (
            "isComputedProp",
            json!([a]),
            json!(actions::is_computed_prop(&a)),
        ),
        (
            "reverseOfProp",
            json!([state, "db", "rel"]),
            json!({"dbId":"proj", "prop":{"id":"rev","name":"Tasks","type":"relation","options":[],"relation":{"database":"db","reverseOf":"rel"}}}),
        ),
    ];
    for (name, args, expected) in cases {
        eq(name, args, expected);
    }
}

#[test]
fn action_wire_distinguishes_null_empty_and_issued_plans() {
    let (state, db, _, a) = fixture();
    let anchor = json!({"id":"b","side":"after"});
    let prop =
        json!({"id":"rel","name":"Project","type":"relation","relation":{"database":"proj"}});
    let reverse = state["proj"]["database"]["properties"][0].clone();
    let success = [
        (
            "planTurnOn",
            json!([state, "db", "subItems", 7]),
            "database.set",
        ),
        (
            "planDatabaseSet",
            json!([state, "db", db, [], 7]),
            "database.set",
        ),
        (
            "planMoveViewProperty",
            json!([state, "db", "view", "a", anchor, 7]),
            "database.set",
        ),
        (
            "planInsertProperty",
            json!([state, "db", { "id":"x", "name":"X", "type":"text" }, anchor, "view", 7]),
            "database.set",
        ),
        (
            "planSetDescription",
            json!([state, "db", " details ", 7]),
            "database.set",
        ),
        (
            "planSetDefaultTemplate",
            json!([state, "db", "tpl", 7]),
            "database.set",
        ),
        (
            "planSetValue",
            json!([state, "r", "a", "2026-11-12", 7]),
            "page.setProperties",
        ),
        (
            "planSetOptionValue",
            json!([state, "db", "r", "b", "Open", [], false, 7]),
            "database.set",
        ),
        (
            "planCreateRow",
            json!([state, "db", {}, "Row", 7]),
            "page.create",
        ),
        (
            "planCreateRowFromTemplate",
            json!([state, "db", "tpl", {"a":"2026-11-10"}, 7, 540]),
            "page.createFromTemplate",
        ),
        (
            "planCreateDefaultRow",
            json!([state, "db", {}, 7, 540]),
            "page.create",
        ),
        (
            "planCreateTemplate",
            json!([state, "db", 7]),
            "page.createTemplate",
        ),
        (
            "planRemoveProperty",
            json!([state, "db", "a", 7]),
            "database.set",
        ),
        (
            "planSetReverseShown",
            json!([state, "db", prop, false, "Related to {title}", 7]),
            "database.set",
        ),
        (
            "planSetRelationLink",
            json!([state, "db", "r", prop, "pr", true, 7]),
            "page.setProperties",
        ),
        (
            "planSetReverseLink",
            json!([state, "pr", reverse, "r", true, 7]),
            "page.setProperties",
        ),
    ];
    let mut linked = state.clone();
    linked["db"]["database"]["properties"]
        .as_array_mut()
        .unwrap()
        .push(prop.clone());
    for (name, mut args, kind) in success {
        if name == "planSetReverseLink" {
            args[0] = linked.clone();
        }
        let reply = call(name, args);
        let plan = &reply["ok"];
        assert_eq!(plan["commands"][0]["type"], kind, "{name}: {reply}");
        assert_eq!(plan["commands"][0]["now"], 7.0);
        if name.starts_with("planCreate") {
            assert_eq!(plan["id"], plan["commands"][0]["id"]);
        }
    }
    for (name, args) in [
        ("planTurnOn", json!([state, "missing", "subItems", 7])),
        ("planDatabaseSet", json!([state, "missing", db, [], 7])),
        (
            "planMoveViewProperty",
            json!([state, "db", "missing", "a", anchor, 7]),
        ),
        (
            "planInsertProperty",
            json!([state, "missing", a, anchor, null, 7]),
        ),
        ("planSetDescription", json!([state, "missing", "x", 7])),
        ("planSetDefaultTemplate", json!([state, "missing", null, 7])),
        (
            "planSetOptionValue",
            json!([state, "db", "r", "b", " ", [], false, 7]),
        ),
        ("planRemoveProperty", json!([state, "missing", "a", 7])),
        (
            "planSetReverseShown",
            json!([state, "db", a, true, "Related to {title}", 7]),
        ),
        (
            "planSetRelationLink",
            json!([state, "db", "r", prop, "missing", true, 7]),
        ),
        (
            "planSetReverseLink",
            json!([state, "pr", reverse, "r", true, 7]),
        ),
    ] {
        eq(name, args, Value::Null);
    }
    eq(
        "planSetReverseShown",
        json!([state, "db", prop, true, "Related to {title}", 7]),
        json!({"commands":[]}),
    );
    linked["db"]["database"]["subItems"] = json!("rel");
    eq(
        "planSetRelationLink",
        json!([linked, "db", "r", prop, "r", true, 7]),
        json!({"refused":"subItemCycle"}),
    );
}

#[test]
fn dependency_edges_keep_detached_rows_and_caller_order() {
    let database = json!({
        "properties": [{"id":"links","name":"Blocked by","type":"relation","relation":{"database":"db"}}],
        "views": [], "dependencies":"links"
    });
    let pages = json!({
        "db":{"id":"db","kind":"database","database":database},
        "a":{"id":"a","title":"Alpha","parentId":"db"},
        "b":{"id":"b","title":"Beta","parentId":"db","properties":{"links":["Alpha"]}}
    });
    let detached = json!({"id":"z","properties":{"links":["Beta","Alpha","Alpha"]}});
    eq(
        "dependencyEdges",
        json!([pages, database, [detached, "b", "a", "b"]]),
        json!([
            {"from":"b","to":"z"}, {"from":"a","to":"z"}, {"from":"a","to":"z"},
            {"from":"a","to":"b"}, {"from":"a","to":"b"},
        ]),
    );
}
