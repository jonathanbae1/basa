//! The real CLI and stdio MCP expose the tracker schema and agree with the core board and footer.

mod support;

use basa_core::aggregate::aggregate;
use basa_core::database::{self, TITLE_PROP};
use basa_core::formula::Formulas;
use basa_core::model::{PageMeta, PropValue};
use basa_vault::session::{OpenOptions, PageRef, Vault};
use serde_json::{Value, json};
use support::{McpClient, Reply, TestVault, fixture};

const DATABASE: &str = "Opportunities.md";
const TODAY: &str = "2026-12-07"; // This fixture's saved board and calculations have no relative dates.

fn tracker(label: &str) -> (TestVault, Vault) {
    let test = TestVault::from_dir(label, &fixture("vaults/tracker/input"));
    let vault = Vault::open(
        &test.vault,
        OpenOptions {
            state_root: Some(test.state.clone()),
        },
    )
    .unwrap();
    (test, vault)
}

fn database(vault: &Vault) -> &PageMeta {
    let id = vault.resolve(&PageRef::Path(DATABASE.into())).unwrap();
    &vault.index().state.pages[&id]
}

#[track_caller]
fn same(test: &TestVault, mcp: &mut McpClient, cli: &[&str], tool: &str, args: Value) -> Reply {
    let cli = test.cli().run(cli);
    let mcp = mcp.call(tool, args);
    cli.expect_signal();
    mcp.expect_signal();
    assert_eq!(cli.json, mcp.json);
    cli
}

#[test]
fn describe_lists_every_saved_property_and_view_without_writing() {
    let (test, vault) = tracker("describe-describe");
    let before = test.snapshot();
    let mut mcp = test.mcp("b1");
    let meta = database(&vault);
    let db = meta.database.as_ref().unwrap();
    let result = same(
        &test,
        &mut mcp,
        &["db", "describe", DATABASE],
        "describe_database",
        json!({"database": DATABASE}),
    );
    result.expect_read();
    assert_eq!(result.json["database"]["path"], DATABASE);
    for reference in [meta.id.as_str(), "Opportunities"] {
        let by_reference = same(
            &test,
            &mut mcp,
            &["db", "describe", reference],
            "describe_database",
            json!({ "database": reference }),
        );
        assert_eq!(by_reference.json, result.json);
    }
    let properties = result.json["properties"].as_array().unwrap();
    assert_eq!(properties.len(), 34);
    assert_eq!(properties.len(), db.properties.len());
    for (entry, prop) in properties.iter().zip(&db.properties) {
        assert_eq!(entry["id"], prop.id);
        assert_eq!(entry["name"], prop.name);
        assert_eq!(entry["type"], database::type_name(prop.kind));
        assert_eq!(entry["option_details"], json!(prop.options));
    }
    assert_eq!(result.json["views"], json!(db.views));
    assert_eq!(result.json["views"][1]["groupBy"], "status");
    let listing = same(
        &test,
        &mut mcp,
        &["db", "rows", "Opportunities"],
        "list_rows",
        json!({"database": "Opportunities"}),
    );
    listing.expect_read();
    assert_eq!(listing.json["properties"], result.json["properties"]);
    assert_eq!(test.snapshot(), before);
}

#[test]
fn grouped_tracker_rows_keep_flat_paging_and_calculate_over_the_whole_result() {
    let (test, vault) = tracker("describe-group");
    let mut mcp = test.mcp("b1");
    let meta = database(&vault);
    let state = &vault.index().state;
    let db = meta.database.as_ref().unwrap();
    let view = db.views.iter().find(|view| view.id == "board").unwrap();
    let rows: Vec<_> = database::rows_of(state, &meta.id)
        .into_iter()
        .cloned()
        .collect();
    let rows = database::visible_rows(&rows, view, db, TODAY);
    let groups = database::group_rows(&rows, view.group_by.as_deref(), db, TODAY, Some(view));
    let requests = [
        ("Fit Score", "fit-score", "sum", "sum"),
        ("fit score", "fit-score", "avg", "average"),
        ("Fit Score", "fit-score", "min", "min"),
        ("Fit Score", "fit-score", "max", "max"),
        ("Date Found", "date-found", "earliest", "earliest"),
        ("Date Found", "date-found", "latest", "latest"),
        (
            "Applied Date",
            "applied-date",
            "count_values",
            "countValues",
        ),
        ("title", TITLE_PROP, "count", "countAll"),
    ];
    let aggregate_args =
        json!(requests.map(|(name, _, function, _)| json!({"property": name, "fn": function})));
    let result = same(
        &test,
        &mut mcp,
        &[
            "db",
            "rows",
            DATABASE,
            "--view",
            "By status",
            "--group-by",
            "sTaTuS",
            "--aggregate",
            &aggregate_args.to_string(),
            "--offset",
            "1",
            "--limit",
            "2",
        ],
        "list_rows",
        json!({"database": DATABASE, "view": "By status", "group_by": "sTaTuS", "aggregate": aggregate_args, "offset": 1, "limit": 2}),
    );
    result.expect_read();
    let result = result.json;
    assert_eq!(result["total"], 12);
    let page_ids: Vec<_> = rows[1..3].iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        result["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        page_ids
    );

    let fx = Formulas::in_workspace(state, &meta.id, db, TODAY);
    let check_calculations = |result: &Value, rows: &[&PageMeta]| {
        let result = result.as_array().unwrap();
        assert_eq!(result.len(), requests.len());
        for (actual, (_, id, function, core_fn)) in result.iter().zip(requests) {
            let property = db.properties.iter().find(|p| p.id == id);
            let kind = property.map_or("title", database::result_type);
            let cells: Vec<_> = rows.iter().map(|row| fx.cell(row, id)).collect();
            let expected = aggregate(core_fn, Some(kind), property, &cells).unwrap();
            assert_eq!(
                actual["property"],
                property.map_or("title", |p| p.name.as_str())
            );
            assert_eq!(actual["fn"], function);
            match expected {
                PropValue::Number(n) => assert_eq!(actual["value"].as_f64(), Some(n)),
                other => assert_eq!(actual["value"], json!(other)),
            }
        }
    };
    check_calculations(&result["aggregates"], &rows.iter().collect::<Vec<_>>());
    let entries = result["groups"].as_array().unwrap();
    assert_eq!(entries.len(), groups.len());
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry["count"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [0, 3, 3, 2, 2, 2]
    );
    for (entry, group) in entries.iter().zip(groups) {
        assert_eq!(entry["key"], json!(group.key));
        assert_eq!(entry["label"], group.label);
        assert_eq!(entry["count"], group.rows.len());
        let ids: Vec<_> = group
            .rows
            .iter()
            .map(|row| row.id.as_str())
            .filter(|id| page_ids.contains(id))
            .collect();
        assert_eq!(entry["rows"], json!(ids));
        check_calculations(&entry["aggregates"], &group.rows);
    }

    let filter = json!([{"property": "Status", "op": "is", "value": "Applied"}]);
    let agg = json!([{"property": "title", "fn": "count"}]);
    let filtered = same(
        &test,
        &mut mcp,
        &[
            "db",
            "rows",
            DATABASE,
            "--filter",
            &filter.to_string(),
            "--aggregate",
            &agg.to_string(),
            "--limit",
            "1",
        ],
        "list_rows",
        json!({"database": DATABASE, "filter": filter, "aggregate": agg, "limit": 1}),
    );
    filtered.expect_read();
    assert_eq!(
        filtered.json["aggregates"],
        json!([{"property": "title", "fn": "count", "value": 3}])
    );
    assert!(filtered.json.get("groups").is_none());
}

#[test]
fn invalid_group_and_aggregate_arguments_include_useful_errors() {
    let (test, _) = tracker("describe-invalid");
    let mut mcp = test.mcp("b1");
    for (flag, argument, input, allowed) in [
        ("--group-by", "group_by", json!("Missing"), "Status"),
        (
            "--aggregate",
            "aggregate",
            json!([{"property": "Missing", "fn": "sum"}]),
            "Fit Score",
        ),
    ] {
        let raw = input
            .as_str()
            .map_or_else(|| input.to_string(), str::to_owned);
        let reply = same(
            &test,
            &mut mcp,
            &["db", "rows", DATABASE, flag, &raw],
            "list_rows",
            json!({"database": DATABASE, (argument): input}),
        );
        reply.expect_error("invalid");
        assert_eq!(reply.reason(), Some("unknown_property"));
        assert_eq!(reply.get("/detail/name"), "Missing");
        assert!(
            reply
                .names("/detail/allowed_properties")
                .iter()
                .any(|name| name == allowed)
        );
    }
    let reply = same(
        &test,
        &mut mcp,
        &[
            "db",
            "rows",
            DATABASE,
            "--aggregate",
            r#"[{"property":"Company","fn":"sum"}]"#,
        ],
        "list_rows",
        json!({"database": DATABASE, "aggregate": [{"property": "Company", "fn": "sum"}]}),
    );
    reply.expect_error("invalid");
    assert_eq!(reply.get("/detail/argument"), "aggregate[0].fn");
    assert!(
        reply.json["message"]
            .as_str()
            .unwrap()
            .contains("not available for a text property")
    );
}
