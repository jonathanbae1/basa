//! The agent door fills reverse relations and rollups as it fills formulas, shows the settings of number formats and
//! buttons in the schema, and refuses to write a property the database computes (`invalid`, `computed_property`, with a
//! hint) or a sub-item parent that would make a cycle (`invalid`, `sub_item_cycle`). The command line, MCP and the hub's
//! HTTP door run the same code, so each check is made through all three and the replies are compared.

mod serve_common;
mod support;

use serde_json::{Value, json};
use serve_common::*;
use support::{Reply, TestVault};

const PROJECTS: &str = r#"---
id: projdb
kind: database
database:
  properties:
    - {id: tasks, name: Tasks, type: relation, relation: {database: taskdb, reverseOf: proj}}
    - {id: hours, name: Total hours, type: rollup, decimals: 1, rollup: {relation: tasks, property: hrs, function: sum}}
    - {id: budget, name: Budget, type: number, numberFormat: currency, currency: KRW}
    - {id: go, name: Kick off, type: button, button: {label: Start, actions: [{do: open, page: "[[Tasks]]"}]}}
    - {id: twice, name: Twice, type: formula, result: number, formula: 'prop("Budget") * 2'}
  views:
    - id: board
      name: By budget
      type: board
      filters: [{id: f1, prop: budget, op: gt, value: 100}]
      sorts: [{prop: budget, dir: desc}]
      groupBy: tasks
      subGroupBy: twice
      properties: [budget, go, tasks]
      hidden: [hours]
      widths: {title: 120, budget: 90}
---
"#;

const TASKS: &str = r"---
id: taskdb
kind: database
database:
  subItems: parent
  properties:
    - {id: proj, name: Project, type: relation, relation: {database: projdb}}
    - {id: hrs, name: Hours, type: number}
    - {id: parent, name: Parent item, type: relation, relation: {database: taskdb, limit: 1}}
  views: []
---
";

fn vault(label: &str) -> TestVault {
    let row = |body: &str| format!("---\n{body}\n---\n");
    let files: Vec<(&str, String)> = vec![
        ("Projects.md", PROJECTS.into()),
        ("Projects/Alpha.md", row("Budget: 1000")),
        ("Projects/Beta.md", row("Budget: 250")),
        ("Tasks.md", TASKS.into()),
        ("Tasks/T1.md", row("Project: [\"[[Alpha]]\"]\nHours: 3")),
        ("Tasks/T2.md", row("Project: [\"[[Alpha]]\"]\nHours: 4.5")),
        ("Tasks/T3.md", row("Project: [\"[[Beta]]\"]\nHours: 1")),
        ("Tasks/Sub.md", row("\"Parent item\": [\"[[T1]]\"]")),
    ];
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    TestVault::with_files(label, &files)
}

/// A reply of the HTTP door as the harness's `Reply`.
fn as_reply(response: &Resp) -> Reply {
    let json = response.json();
    Reply {
        exit: None,
        is_error: None,
        raw: json.to_string(),
        json,
        stderr: String::new(),
        problem: None,
    }
}

/// The three doors over one vault: each takes a tool name and its arguments and gives the reply.
struct Doors {
    v: TestVault,
    server: Server,
    token: String,
    mcp: support::McpClient,
}

impl Doors {
    fn new(label: &str) -> Doors {
        let v = vault(label);
        init(&v);
        let token = add_token(&v, "agent", true);
        let server = Server::start(&v);
        let mcp = v.mcp("scribe");
        Doors {
            v,
            server,
            token,
            mcp,
        }
    }

    /// The same call through the command line (`cli` is its arguments), MCP and HTTP, in that order.
    fn all(&mut self, tool: &str, arguments: Value, cli: &[&str]) -> [Reply; 3] {
        let cli_reply = self.v.cli().run_write(cli);
        let mcp_reply = self.mcp.call(tool, arguments.clone());
        let http_reply = as_reply(&self.server.call(&self.token, tool, &arguments));
        [cli_reply, mcp_reply, http_reply]
    }
}

fn cells<'a>(reply: &'a Reply, row: &str) -> &'a Value {
    reply.json["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", reply.raw))
        .iter()
        .find(|r| r["path"] == row)
        .unwrap_or_else(|| panic!("no row {row} in {}", reply.raw))
        .get("values")
        .unwrap()
}

fn sorted(value: &Value) -> Vec<String> {
    let mut items: Vec<String> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    items.sort();
    items
}

#[test]
fn list_rows_fills_reverse_relations_and_rollups_and_names_formats_and_buttons_through_every_door()
{
    let mut d = Doors::new("computed-cells");
    let cli = d.v.cli().run(&["db", "rows", "Projects.md"]);
    let mcp = d
        .mcp
        .call("list_rows", json!({ "database": "Projects.md" }));
    let http = as_reply(&d.server.call(
        &d.token,
        "list_rows",
        &json!({ "database": "Projects.md" }),
    ));
    assert_eq!(mcp.json, cli.json, "MCP answers as the command line does");
    assert_eq!(
        http.json, cli.json,
        "the HTTP door answers as the command line does"
    );

    // the reverse relation lists the tasks that link to the row, a rollup sums their hours
    let alpha = cells(&cli, "Projects/Alpha.md");
    assert_eq!(sorted(&alpha["Tasks"]), ["T1", "T2"], "{}", cli.raw);
    assert_eq!(alpha["Total hours"], json!(7.5), "{}", cli.raw);
    assert_eq!(alpha["Twice"], json!(2000));
    assert_eq!(alpha["Kick off"], Value::Null, "a button holds no value");
    let beta = cells(&cli, "Projects/Beta.md");
    assert_eq!(beta["Tasks"], json!(["T3"]));
    assert_eq!(beta["Total hours"], json!(1));

    // the schema names the settings
    let schema = |name: &str| {
        cli.json["properties"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()
            .clone()
    };
    let budget = schema("Budget");
    assert_eq!(
        (&budget["number_format"], &budget["currency"]),
        (&json!("currency"), &json!("KRW"))
    );
    assert_eq!(schema("Kick off")["button"]["label"], "Start");
    assert_eq!(schema("Kick off")["computed"], true);
    assert_eq!(schema("Budget")["computed"], false);
    assert_eq!(schema("Total hours")["decimals"], 1);
    assert_eq!(
        schema("Total hours")["rollup"],
        json!({ "relation": "Tasks", "property": "Hours", "function": "sum" })
    );
    assert_eq!(schema("Tasks")["relation"]["reverse_of"], "Project");
    assert_eq!(schema("Tasks")["relation"]["database"], "Tasks");
    assert_eq!(schema("Tasks")["relation"]["partner_id"], "proj");
    assert_eq!(schema("Twice")["formula"], r#"prop("Budget") * 2"#);
    assert_eq!(schema("Twice")["result"], "number");

    let described = d.all(
        "describe_database",
        json!({ "database": "Projects.md" }),
        &["db", "describe", "Projects.md"],
    );
    for reply in described {
        reply.expect_read();
        assert_eq!(reply.json["properties"], cli.json["properties"]);
        assert_eq!(
            reply.json["views"],
            json!([{
                "id": "board", "name": "By budget", "type": "board",
                "filters": [{"id": "f1", "prop": "budget", "op": "gt", "value": 100.0}],
                "sorts": [{"prop": "budget", "dir": "desc"}],
                "groupBy": "tasks", "subGroupBy": "twice", "dateProp": null,
                "properties": ["budget", "go", "tasks"], "hidden": ["hours"],
                "widths": {"title": 120.0, "budget": 90.0},
            }])
        );
    }
    let task_def = d.v.cli().run(&["db", "describe", "Tasks.md"]);
    assert_eq!(
        task_def.json["properties"][0]["relation"],
        json!({
            "database_id": "projdb", "database": "Projects", "partner_id": "tasks", "partner": "Tasks",
        })
    );

    // `page read` of a row gives the same cells
    let read = d.v.cli().run(&["page", "read", "Projects/Alpha.md"]);
    assert_eq!(
        read.json["properties"]["Total hours"],
        json!(7.5),
        "{}",
        read.raw
    );
    assert_eq!(sorted(&read.json["properties"]["Tasks"]), ["T1", "T2"]);
    let read_http = d
        .server
        .call(
            &d.token,
            "read_page",
            &json!({ "page": "Projects/Alpha.md" }),
        )
        .json();
    assert_eq!(read_http["properties"], read.json["properties"]);
}

#[test]
fn a_computed_property_is_refused_with_its_reason_and_a_hint_through_every_door() {
    let mut d = Doors::new("computed-refuse");
    let row = "Projects/Alpha.md";
    let before = files(&d.v);
    let base = d.v.hash(row);
    let cases = [
        (
            "Tasks",
            json!(["[[T3]]"]),
            Some("set Project on rows of Tasks instead"),
        ),
        ("Total hours", json!(9), Some("rollup")),
        ("Kick off", json!("x"), Some("button")),
        ("Twice", json!(1), Some("computed")),
    ];
    for (name, value, hint) in cases {
        let properties = json!({ name: value });
        let args = json!({ "row": row, "base_revision": base, "properties": properties });
        let json_text = properties.to_string();
        let cli: Vec<&str> = vec![
            "db",
            "update-row",
            row,
            "--base-revision",
            &base,
            "--properties",
            &json_text,
        ];
        let replies = d.all("update_row", args, &cli);
        for (i, reply) in replies.iter().enumerate() {
            reply.expect("rejected", Some("invalid"));
            assert_eq!(
                reply.reason(),
                Some("computed_property"),
                "door {i}, {name}: {}",
                reply.describe()
            );
            assert_eq!(reply.get("/detail/name"), &json!(name));
            let text = reply
                .str("hint")
                .unwrap_or_else(|| panic!("door {i}, {name}: no hint: {}", reply.describe()));
            assert!(text.contains(hint.unwrap()), "door {i}, {name}: {text}");
        }
        assert_eq!(
            replies[1].json, replies[2].json,
            "MCP and HTTP agree on {name}"
        );
    }

    // a new row cannot be given a computed value either
    let properties = json!({ "Tasks": ["[[T1]]"] });
    let args = json!({ "title": "Gamma", "parent": "Projects.md", "properties": properties });
    let text = properties.to_string();
    let replies = d.all(
        "create_page",
        args,
        &[
            "page",
            "create",
            "--title",
            "Gamma",
            "--parent",
            "Projects.md",
            "--properties",
            &text,
        ],
    );
    for (i, reply) in replies.iter().enumerate() {
        reply.expect("rejected", Some("invalid"));
        assert_eq!(
            reply.reason(),
            Some("computed_property"),
            "door {i}: {}",
            reply.describe()
        );
        assert!(
            reply
                .str("hint")
                .is_some_and(|h| h.contains("set Project on rows of Tasks instead")),
            "{}",
            reply.describe()
        );
    }

    assert_eq!(files(&d.v), before, "no refused write changed a file");
    assert!(!d.v.exists("Projects/Gamma.md"));
}

#[test]
fn a_parent_that_would_make_a_cycle_of_sub_items_is_refused_through_every_door() {
    let mut d = Doors::new("computed-cycle");
    let before = files(&d.v);
    // Sub is a sub-item of T1: T1 under Sub, and T1 under T1, would loop
    for (row, parent) in [("Tasks/T1.md", "[[Sub]]"), ("Tasks/T1.md", "[[T1]]")] {
        let base = d.v.hash(row);
        let properties = json!({ "Parent item": [parent] });
        let args = json!({ "row": row, "base_revision": base, "properties": properties });
        let text = properties.to_string();
        let replies = d.all(
            "update_row",
            args,
            &[
                "db",
                "update-row",
                row,
                "--base-revision",
                &base,
                "--properties",
                &text,
            ],
        );
        for (i, reply) in replies.iter().enumerate() {
            reply.expect("rejected", Some("invalid"));
            assert_eq!(
                reply.reason(),
                Some("sub_item_cycle"),
                "door {i}, {parent}: {}",
                reply.describe()
            );
            assert!(reply.str("hint").is_some(), "{}", reply.describe());
        }
    }
    assert_eq!(files(&d.v), before);

    // a parent that makes no cycle is written
    let base = d.v.hash("Tasks/T2.md");
    let applied = d.v.cli().run_write(&[
        "db",
        "update-row",
        "Tasks/T2.md",
        "--base-revision",
        &base,
        "--properties",
        r#"{"Parent item":["[[T1]]"]}"#,
    ]);
    applied.expect("applied", None);
    assert!(d.v.read_text("Tasks/T2.md").contains("[[T1]]"));
}

/// A copied database keeps its property ids (`crates/vault/src/duplicate.rs`), so a reverse property
/// is told apart by the database it mirrors, not by the forward property's id.
#[test]
fn a_copied_database_with_the_same_property_ids_has_its_own_reverse_property() {
    let projects = r"---
id: projdb
kind: database
database:
  properties:
    - {id: tasks, name: Tasks, type: relation, relation: {database: taskdb, reverseOf: proj}}
    - {id: tasks2, name: Tasks copy, type: relation, relation: {database: taskdb2, reverseOf: proj}}
  views: []
---
";
    let tasks = |id: &str| {
        format!(
            "---\nid: {id}\nkind: database\ndatabase:\n  properties:\n    - {{id: proj, name: Project, type: relation, relation: {{database: projdb}}}}\n    - {{id: hrs, name: Hours, type: number}}\n  views: []\n---\n"
        )
    };
    let row = |link: &str| format!("---\nProject: [\"[[{link}]]\"]\n---\n");
    let files: Vec<(&str, String)> = vec![
        ("Projects.md", projects.into()),
        ("Projects/Alpha.md", "---\n---\n".into()),
        ("Projects/Beta.md", "---\n---\n".into()),
        ("Tasks.md", tasks("taskdb")),
        ("Tasks/T1.md", row("Alpha")),
        ("Tasks/T3.md", row("Beta")),
        ("Tasks Copy.md", tasks("taskdb2")),
        ("Tasks Copy/C1.md", row("Alpha")),
        ("Tasks Copy/C2.md", row("Beta")),
        ("Tasks Copy/C3.md", row("Beta")),
    ];
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    let v = TestVault::with_files("computed-copy", &files);

    let reply = v.cli().run(&["db", "rows", "Projects.md"]);
    let alpha = cells(&reply, "Projects/Alpha.md");
    let beta = cells(&reply, "Projects/Beta.md");
    assert_eq!(alpha["Tasks"], json!(["T1"]), "{}", reply.raw);
    assert_eq!(alpha["Tasks copy"], json!(["C1"]), "{}", reply.raw);
    assert_eq!(beta["Tasks"], json!(["T3"]), "{}", reply.raw);
    assert_eq!(sorted(&beta["Tasks copy"]), ["C2", "C3"], "{}", reply.raw);
    let schema = |name: &str| {
        reply.json["properties"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(schema("Tasks")["relation"]["database"], "Tasks");
    assert_eq!(schema("Tasks copy")["relation"]["database"], "Tasks Copy");

    // each reverse property's hint names the database it mirrors
    let base = v.hash("Projects/Alpha.md");
    for (name, database) in [("Tasks", "Tasks"), ("Tasks copy", "Tasks Copy")] {
        let properties = json!({ name: ["[[T1]]"] }).to_string();
        let refused = v.cli().run_write(&[
            "db",
            "update-row",
            "Projects/Alpha.md",
            "--base-revision",
            &base,
            "--properties",
            &properties,
        ]);
        refused.expect("rejected", Some("invalid"));
        assert_eq!(
            refused.reason(),
            Some("computed_property"),
            "{}",
            refused.describe()
        );
        assert_eq!(
            refused.get("/detail/forward_database"),
            &json!(database),
            "{}",
            refused.describe()
        );
        assert_eq!(refused.get("/detail/forward_property"), &json!("Project"));
        let hint = refused.str("hint").unwrap();
        assert!(
            hint.contains(&format!("set Project on rows of {database} instead")),
            "{hint}"
        );
    }
}
