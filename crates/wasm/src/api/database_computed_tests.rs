//! The exports of `database.rs`: computed values, calculations, chart series, relation
//! resolution and sub-items, over a record of pages and over the mirror.

use crate::call_text;
use serde_json::{Value, json};

fn call(name: &str, args: Value) -> Result<Value, String> {
    let mut envelope: Value = serde_json::from_str(&call_text(name, &args.to_string())).unwrap();
    match envelope.get_mut("ok") {
        Some(value) => Ok(value.take()),
        None => Err(envelope["error"]["message"].as_str().unwrap().to_string()),
    }
}

fn ok(name: &str, args: Value) -> Value {
    call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn projects() -> Value {
    json!({
        "properties": [
            {"id": "budget", "name": "Budget", "type": "number", "numberFormat": "currency", "currency": "USD"},
            {"id": "tasks", "name": "Tasks", "type": "relation", "relation": {"database": "tasks", "reverseOf": "project"}},
            {"id": "spent", "name": "Spent", "type": "rollup", "rollup": {"relation": "tasks", "property": "hours", "function": "sum"}},
            {"id": "ratio", "name": "Ratio", "type": "formula", "result": "number", "formula": "prop(\"Spent\") / prop(\"Budget\")"},
            {"id": "made", "name": "Made", "type": "created"},
        ],
        "views": [],
    })
}

fn tasks() -> Value {
    json!({
        "properties": [
            {"id": "project", "name": "Project", "type": "relation", "relation": {"database": "projects"}},
            {"id": "hours", "name": "Hours", "type": "number"},
            {"id": "pspent", "name": "Project spent", "type": "rollup", "rollup": {"relation": "project", "property": "spent", "function": "sum"}},
        ],
        "views": [],
    })
}

fn page(id: &str, parent: Option<&str>, title: &str, properties: Value) -> Value {
    json!({
        "id": id, "parentId": parent, "title": title, "properties": properties,
        "path": format!("{}/{title}.md", parent.unwrap_or("")), "createdAt": 1_700_000_000_000_u64,
    })
}

/// The pages record the loader sends for a state that is not the mirror.
fn pages() -> Value {
    let mut pages = serde_json::Map::new();
    for (id, kind, database) in [
        ("projects", "database", projects()),
        ("tasks", "database", tasks()),
    ] {
        pages.insert(
            id.into(),
            json!({"id": id, "title": id, "kind": kind, "database": database, "path": format!("{id}.md")}),
        );
    }
    for (id, parent, title, properties) in [
        ("a", "projects", "Alpha", json!({"budget": 100})),
        ("b", "projects", "Beta", json!({"budget": 50})),
        ("c", "projects", "Gamma", json!({})),
        (
            "t1",
            "tasks",
            "T1",
            json!({"project": ["Alpha"], "hours": 10}),
        ),
        (
            "t2",
            "tasks",
            "T2",
            json!({"project": ["Alpha"], "hours": 5}),
        ),
        (
            "t3",
            "tasks",
            "T3",
            json!({"project": ["Beta"], "hours": 20}),
        ),
    ] {
        pages.insert(id.into(), page(id, Some(parent), title, properties));
    }
    Value::Object(pages)
}

fn project_rows() -> Value {
    let pages = pages();
    json!(["a", "b", "c"].map(|id| pages[id].clone()))
}

#[test]
fn computed_values_fill_rollups_reverse_relations_formulas_and_row_times() {
    let values = ok(
        "computedValues",
        json!([
            pages(),
            "projects",
            projects(),
            project_rows(),
            "2026-11-15"
        ]),
    );
    assert_eq!(values["a"]["spent"], json!(15.0));
    assert_eq!(values["b"]["spent"], json!(20.0));
    assert_eq!(values["c"]["spent"], Value::Null);
    assert_eq!(values["a"]["tasks"], json!(["T1", "T2"]));
    assert_eq!(values["c"]["tasks"], Value::Null);
    assert_eq!(values["a"]["ratio"], json!(0.15));
    assert_eq!(values["c"]["ratio"], json!({"error": "Division by zero"}));
    assert_eq!(values["a"]["made"].as_f64(), Some(1.7e12));
    // stored properties are not in the result
    assert!(values["a"].get("budget").is_none());
    // the other database, through a forward relation, reading a rollup of the first
    let rows = json!(["t1", "t3"].map(|id| pages()[id].clone()));
    let values = ok(
        "computedValues",
        json!([pages(), "tasks", tasks(), rows, "2026-11-15"]),
    );
    assert_eq!(values["t1"]["pspent"], json!(15.0));
    assert_eq!(values["t3"]["pspent"], json!(20.0));
    // the definition the caller holds wins over the one on the page
    let mut changed = projects();
    changed["properties"][2]["rollup"]["function"] = json!("max");
    let values = ok(
        "computedValues",
        json!([pages(), "projects", changed, project_rows(), "2026-11-15"]),
    );
    assert_eq!(values["a"]["spent"], json!(10.0));
}

#[test]
fn computed_values_read_the_mirror_when_the_state_is_null() {
    ok(
        "setMirror",
        json!([[
            {"id": "projects", "path": "projects.md", "title": "projects", "icon": null, "parent": null,
             "kind": "database", "database": projects(), "properties": {}},
            {"id": "tasks", "path": "tasks.md", "title": "tasks", "icon": null, "parent": null,
             "kind": "database", "database": tasks(), "properties": {}},
            {"id": "a", "path": "projects/Alpha.md", "title": "Alpha", "icon": null, "parent": "projects", "properties": {"budget": 100}},
            {"id": "t1", "path": "tasks/T1.md", "title": "T1", "icon": null, "parent": "tasks", "properties": {"project": ["Alpha"], "hours": 7}},
        ]]),
    );
    let rows = json!([{"id": "a", "parentId": "projects", "title": "Alpha", "properties": {"budget": 100}}]);
    let values = ok(
        "computedValues",
        json!([null, "projects", projects(), rows, "2026-11-15"]),
    );
    assert_eq!(values["a"]["spent"], json!(7.0));
    assert_eq!(values["a"]["tasks"], json!(["T1"]));
    ok("setMirror", json!([[]]));
}

#[test]
fn visible_rows_and_group_rows_read_rollups_when_given_the_database_id() {
    let view = json!({
        "id": "v", "name": "V", "type": "table",
        "filters": [{"id": "f", "prop": "spent", "op": "gt", "value": 16}],
        "sorts": [{"prop": "spent", "dir": "desc"}],
        "groupBy": null, "dateProp": null, "hidden": [],
    });
    let args = |scope: Value| {
        json!([
            project_rows(),
            view,
            projects(),
            "2026-11-15",
            pages(),
            scope
        ])
    };
    assert_eq!(ok("visibleRows", args(json!("projects"))), json!(["b"]));
    // without the id the rollup is empty, as before
    assert_eq!(
        ok(
            "visibleRows",
            json!([project_rows(), view, projects(), "2026-11-15"])
        ),
        json!([])
    );
    let groups = ok(
        "groupRows",
        json!([
            project_rows(),
            "nothere",
            projects(),
            "2026-11-15",
            null,
            pages(),
            "projects"
        ]),
    );
    assert_eq!(groups[0]["count"], 3);
}

#[test]
fn calc_values_and_chart_series_are_computed_over_the_filtered_rows() {
    let mut view = json!({
        "id": "v", "name": "V", "type": "table", "filters": [], "sorts": [],
        "groupBy": null, "dateProp": null, "hidden": [],
        "calcs": {"budget": "sum", "spent": "max", "title": "countAll", "tasks": "countNotEmpty", "ratio": "sum"},
    });
    let args = |view: &Value| {
        json!([
            pages(),
            "projects",
            projects(),
            view,
            project_rows(),
            "2026-11-15"
        ])
    };
    let calcs = ok("calcValues", args(&view));
    assert_eq!(
        calcs["budget"],
        json!({"function": "sum", "value": 150.0, "text": "$150.00"})
    );
    assert_eq!(calcs["spent"]["value"], json!(20.0));
    assert_eq!(calcs["title"]["value"], json!(3.0));
    assert_eq!(calcs["tasks"]["value"], json!(2.0));
    view["calcs"] = json!({"title": "sum"});
    assert_eq!(
        ok("calcValues", args(&view))["title"]["error"],
        json!("sum is not available for a title property")
    );

    // a chart of the sum of the spent hours by project title
    let chart = json!({
        "id": "c", "name": "C", "type": "chart", "filters": [], "sorts": [],
        "groupBy": null, "dateProp": null, "hidden": [],
        "chart": {"kind": "bar", "x": "title", "y": {"function": "sum", "property": "spent"}, "sort": "value"},
    });
    let series = ok("chartSeries", args(&chart));
    assert_eq!(series["kind"], "bar");
    let points: Vec<(Value, Value)> = series["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["label"].clone(), p["value"].clone()))
        .collect();
    assert_eq!(
        points,
        // a project with no task has rows' worth of empty cells: the sum of no numbers is 0
        [
            (json!("Beta"), json!(20.0)),
            (json!("Alpha"), json!(15.0)),
            (json!("Gamma"), json!(0.0))
        ]
    );
    // a chart that cannot be drawn answers with the reason
    let mut broken = chart.clone();
    broken["chart"]["x"] = json!("nothere");
    assert_eq!(
        ok("chartSeries", args(&broken)),
        json!({"error": "There is no property nothere"})
    );
}

#[test]
fn chart_series_of_the_scatter_and_calendar_kinds_read_computed_columns() {
    let args = |chart: Value| {
        json!([
            pages(),
            "projects",
            projects(),
            {
                "id": "c", "name": "C", "type": "chart", "filters": [], "sorts": [],
                "groupBy": null, "dateProp": null, "hidden": [], "chart": chart,
            },
            project_rows(),
            "2026-11-15"
        ])
    };
    // a rollup is a number column: the project without tasks has no value and is left out
    let scatter = ok(
        "chartSeries",
        args(json!({
            "kind": "scatter", "x": "budget", "y": {"function": "countAll", "property": "spent"},
            "scheme": "orange", "animate": {"duration": 0},
        })),
    );
    assert_eq!(scatter["scheme"], "orange");
    assert_eq!(scatter["animate"], json!({"duration": 0}));
    let points: Vec<(Value, Value)> = scatter["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["x"].clone(), p["y"].clone()))
        .collect();
    assert_eq!(
        points,
        [(json!(100.0), json!(15.0)), (json!(50.0), json!(20.0))]
    );
    assert_eq!(scatter["points"][0]["rows"], json!(["a"]));
    // a text column cannot be an axis
    assert_eq!(
        ok(
            "chartSeries",
            args(json!({"kind": "bubble", "x": "title", "y": {"function": "countAll"}}))
        ),
        json!({"error": "A bubble chart needs a number property for x"})
    );
    // a calendar counts the rows of each day of a date column
    let calendar = ok(
        "chartSeries",
        args(json!({"kind": "calendar", "x": "made", "y": {"function": "countAll"}})),
    );
    assert_eq!(calendar["kind"], "calendar");
    assert!(
        calendar["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["key"].as_str().is_some_and(|key| key.len() == 10))
    );
}

#[test]
fn relations_resolve_by_the_one_rule_and_the_reverse_lookup_gives_ids() {
    let project = tasks()["properties"][0].clone();
    assert_eq!(
        ok("resolveRelation", json!([pages(), project, "Alpha"])),
        json!({"status": "page", "id": "a"})
    );
    assert_eq!(
        ok(
            "resolveRelation",
            json!([pages(), project, "[[projects/Beta]]"])
        ),
        json!({"status": "page", "id": "b"})
    );
    assert_eq!(
        ok("resolveRelation", json!([pages(), project, "Nowhere"])),
        json!({"status": "missing"})
    );
    let mut twice = pages();
    twice["a2"] = page("a2", Some("projects"), "Alpha", json!({}));
    twice["a2"]["path"] = json!("projects/Alpha 2.md");
    assert_eq!(
        ok("resolveRelation", json!([twice, project, "Alpha"])),
        json!({"status": "ambiguous"})
    );
    assert_eq!(
        ok(
            "resolveRelation",
            json!([twice, project, "projects/Alpha 2"])
        ),
        json!({"status": "page", "id": "a2"})
    );
    assert_eq!(
        ok("relationLinkTarget", json!([twice, project, "a2"])),
        json!("projects/Alpha 2")
    );
    assert_eq!(
        ok("relationLinkTarget", json!([twice, project, "b"])),
        json!("Beta")
    );
    assert_eq!(
        ok("relationLinkTarget", json!([twice, project, "nothere"])),
        Value::Null
    );
    assert_eq!(
        ok("reverseRows", json!([pages(), "tasks", project, "a"])),
        json!(["t1", "t2"])
    );
    assert_eq!(
        ok("reverseRows", json!([pages(), "tasks", project, "c"])),
        json!([])
    );
}

#[test]
fn sub_items_nest_and_refuse_a_cycle() {
    let database = json!({
        "properties": [
            {"id": "parent", "name": "Parent item", "type": "relation", "relation": {"database": "items", "limit": 1}},
            {"id": "subs", "name": "Sub-items", "type": "relation", "relation": {"database": "items", "reverseOf": "parent"}},
        ],
        "views": [], "subItems": "parent",
    });
    let mut pages = serde_json::Map::new();
    pages.insert("items".into(), json!({"id": "items", "title": "items", "kind": "database", "database": database, "path": "items.md"}));
    for (id, title, parent) in [
        ("i1", "Item 1", None),
        ("i2", "Item 2", Some("Item 1")),
        ("i3", "Item 3", Some("Item 2")),
        ("i4", "Item 4", Some("Item 1")),
    ] {
        let properties = parent.map_or(json!({}), |p| json!({"parent": [p]}));
        pages.insert(id.into(), page(id, Some("items"), title, properties));
    }
    let pages = Value::Object(pages);
    let tree = ok("subItemTree", json!([pages, "items", database, null]));
    let shape: Vec<(&str, u64)> = tree
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["id"].as_str().unwrap(), n["depth"].as_u64().unwrap()))
        .collect();
    assert_eq!(shape, [("i1", 0), ("i2", 1), ("i3", 2), ("i4", 1)]);
    assert_eq!(tree[0]["children"], 2);
    assert_eq!(tree[1]["parent"], "i1");
    assert_eq!(tree[0]["cyclic"], false);
    // a view that shows only some rows
    let shown = ok(
        "subItemTree",
        json!([pages, "items", database, ["i3", "i4"]]),
    );
    assert_eq!(shown[0]["depth"], 0);
    assert_eq!(shown[0]["parent"], Value::Null);
    assert_eq!(
        ok("wouldCycle", json!([pages, "items", database, "i1", "i3"])),
        json!(true)
    );
    assert_eq!(
        ok("wouldCycle", json!([pages, "items", database, "i1", "i1"])),
        json!(true)
    );
    assert_eq!(
        ok("wouldCycle", json!([pages, "items", database, "i3", "i4"])),
        json!(false)
    );
}

#[test]
fn the_type_lists_and_formats_follow_the_new_types() {
    assert_eq!(
        ok("aggregateFunctions", json!(["checkbox"])),
        json!([
            "showOriginal",
            "countAll",
            "checked",
            "unchecked",
            "percentChecked",
            "percentUnchecked"
        ])
    );
    assert!(
        ok("aggregateFunctions", json!(["number"]))
            .as_array()
            .unwrap()
            .contains(&json!("median"))
    );
    assert_eq!(ok("aggregateFunctions", json!(["button"])), json!([]));
    let rollup = |function: &str| json!({"id": "r", "name": "R", "type": "rollup", "rollup": {"relation": "x", "property": "y", "function": function}});
    assert_eq!(ok("resultType", json!([rollup("sum")])), "number");
    assert_eq!(ok("resultType", json!([rollup("latest")])), "date");
    assert_eq!(ok("resultType", json!([rollup("showOriginal")])), "text");
    assert_eq!(
        ok(
            "resultType",
            json!([{"id": "f", "name": "F", "type": "formula", "result": "checkbox"}])
        ),
        "checkbox"
    );
    assert_eq!(ok("filterOpsFor", json!(["button"])), json!([]));
    // number formats
    let money = json!({"id": "n", "name": "N", "type": "number", "numberFormat": "currency", "currency": "KRW"});
    assert_eq!(
        ok("formatValue", json!([money, 1_234_567])),
        "\u{20a9}1,234,567"
    );
    let percent = json!({"id": "n", "name": "N", "type": "number", "numberFormat": "percent"});
    assert_eq!(ok("formatValue", json!([percent, 0.25])), "25%");
    // the chart and timeline views are views
    let constants = ok("constants", json!([]));
    assert!(
        constants["VIEW_TYPES"]
            .as_array()
            .unwrap()
            .contains(&json!("chart"))
    );
    assert_eq!(constants["VIEW_LABELS"]["timeline"], "Timeline");
    let view = ok("newView", json!(["chart", projects()]));
    assert_eq!(view["chart"]["y"]["function"], "countAll");
}
