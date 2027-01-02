//! `create_database`, ID properties, relations made by the schema tools and a board's sub-groups, on a
//! temporary workspace through `basa mcp` and the command line, asserting on the files they leave.

mod support;

use serde_json::{Value, json};
use support::{McpClient, TestVault};

const WRITER: &str = "planner";

#[track_caller]
fn applied(mcp: &mut McpClient, tool: &str, args: Value) -> Value {
    let reply = mcp.call(tool, args);
    reply.expect("applied", None);
    reply.json
}

#[track_caller]
fn row(mcp: &mut McpClient, database: &str, title: &str) -> String {
    let reply = applied(
        mcp,
        "create_row",
        json!({ "database": database, "title": title, "properties": {} }),
    );
    reply["path"].as_str().unwrap().to_string()
}

/// The frontmatter value of `key` in the file, without quotes.
fn value(vault: &TestVault, path: &str, key: &str) -> Option<String> {
    let text = vault.read_text(path);
    let prefix = format!("{key}: ");
    text.lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .map(|value| value.trim_matches('"').to_string())
}

fn property<'a>(reply: &'a Value, name: &str) -> &'a Value {
    reply["properties"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == name)
        .unwrap_or_else(|| panic!("no property {name} in {reply}"))
}

#[test]
fn a_new_database_numbers_its_rows_and_keeps_numbers_unique() {
    let vault = TestVault::empty("project-create");
    let mut mcp = vault.mcp_granted(WRITER);
    let made = applied(
        &mut mcp,
        "create_database",
        json!({
            "title": "Bugs",
            "properties": [
                { "name": "Item ID", "type": "id", "prefix": "BUG" },
                { "name": "Status", "type": "select", "options": [{ "name": "Open" }] },
                { "name": "Area", "type": "select", "options": [{ "name": "Sync" }] },
                { "name": "Parent item", "type": "subItems" },
                { "name": "Blocked by", "type": "dependencies", "reverse": "Blocks" }
            ],
            "views": [{ "name": "Board", "type": "board", "group_by": "Status", "sub_group": "Area" }]
        }),
    );
    let path = made["path"].as_str().unwrap();
    assert_eq!(made["views"].as_array().unwrap().len(), 1);
    assert_eq!(
        made["views"][0]["subGroupBy"],
        property(&made, "Area")["id"]
    );
    assert_eq!(property(&made, "Item ID")["prefix"], "BUG");
    assert_eq!(
        property(&made, "Sub-items")["relation"]["partner"],
        "Parent item"
    );
    assert_eq!(property(&made, "Parent item")["relation"]["limit"], 1);
    assert_eq!(
        property(&made, "Blocks")["relation"]["partner"],
        "Blocked by"
    );
    let database = vault.read_text(path);
    for key in [
        "\"prefix\":\"BUG\"",
        "\"subItems\":\"parent-item\"",
        "\"dependencies\":\"blocked-by\"",
    ] {
        assert!(database.contains(key), "{database}");
    }

    let first = row(&mut mcp, path, "First");
    let second = row(&mut mcp, path, "Second");
    assert_eq!(value(&vault, &first, "Item ID").as_deref(), Some("BUG-1"));
    assert_eq!(value(&vault, &second, "Item ID").as_deref(), Some("BUG-2"));

    let copy = applied(&mut mcp, "duplicate_page", json!({ "page": second }));
    let copy = copy["path"].as_str().unwrap();
    assert_eq!(value(&vault, copy, "Item ID").as_deref(), Some("BUG-3"));

    let child = applied(
        &mut mcp,
        "create_page",
        json!({ "title": "Fourth", "parent": path }),
    );
    let child = child["path"].as_str().unwrap();
    assert_eq!(value(&vault, child, "Item ID").as_deref(), Some("BUG-4"));

    let refused = mcp.call(
        "update_row",
        json!({ "row": first, "base_revision": vault.hash(&first), "properties": { "Item ID": "BUG-9" } }),
    );
    refused.expect("rejected", Some("invalid"));
    assert_eq!(refused.json["detail"]["reason"], "computed_property");
    assert_eq!(value(&vault, &first, "Item ID").as_deref(), Some("BUG-1"));

    let view = applied(
        &mut mcp,
        "save_view",
        json!({ "database": path, "base_revision": vault.hash(path), "view": "Board", "group_by": "Status", "sub_group": "" }),
    );
    assert!(view["view"].get("subGroupBy").is_none(), "{view}");
}

#[test]
fn an_id_property_added_later_numbers_rows_and_a_new_prefix_keeps_the_numbers() {
    let vault = TestVault::empty("project-add-id");
    let mut mcp = vault.mcp_granted(WRITER);
    let made = applied(&mut mcp, "create_database", json!({ "title": "Work" }));
    let path = made["path"].as_str().unwrap();
    let plain = row(&mut mcp, path, "Plain");
    let kept = "Work/Kept.md";
    vault.write(kept, b"---\nKey: A7b\n---\n");

    let mut mcp = vault.mcp(WRITER);
    let named_id = mcp.call(
        "add_property",
        json!({ "database": path, "base_revision": vault.hash(path), "name": "ID", "type": "id" }),
    );
    assert_eq!(named_id.json["detail"]["reason"], "managed_key");

    let added = applied(
        &mut mcp,
        "add_property",
        json!({ "database": path, "base_revision": vault.hash(path), "name": "Key", "type": "id", "prefix": "W" }),
    );
    assert_eq!(added["rows_rewritten"], 1);
    assert_eq!(value(&vault, &plain, "Key").as_deref(), Some("W-1"));
    assert_eq!(value(&vault, kept, "Key").as_deref(), Some("A7b"));

    let renamed = applied(
        &mut mcp,
        "update_property",
        json!({ "database": path, "base_revision": vault.hash(path), "property": "Key", "prefix": "JOB" }),
    );
    assert_eq!(renamed["rows_rewritten"], 1);
    assert_eq!(value(&vault, &plain, "Key").as_deref(), Some("JOB-1"));
    assert_eq!(value(&vault, kept, "Key").as_deref(), Some("A7b"));
}

#[test]
fn a_relation_with_a_reverse_side_is_written_to_both_databases() {
    let vault = TestVault::empty("project-relation");
    vault.grant_schema("planner-cli");
    let cli = vault.cli_as("planner-cli");
    let projects = cli.run_write(&["db", "create", "--title", "Projects"]);
    projects.expect("applied", None);
    let tasks = cli.run_write(&[
        "db",
        "create",
        "--title",
        "Tasks",
        "--properties",
        r#"[{"name":"Project","type":"relation","target":"Projects.md","reverse":"Tasks","limit":1}]"#,
    ]);
    tasks.expect("applied", None);
    assert!(tasks.json.get("reverse_failed").is_none(), "{}", tasks.json);
    assert_eq!(
        tasks.json["properties"][0]["relation"]["database"],
        "Projects"
    );
    assert_eq!(tasks.json["properties"][0]["relation"]["limit"], 1);

    let mut mcp = vault.mcp_granted(WRITER);
    let listed = mcp.call("list_rows", json!({ "database": "Projects.md" }));
    let reverse = property(&listed.json, "Tasks");
    assert_eq!(reverse["relation"]["reverse_of"], "Project");
    assert_eq!(reverse["computed"], true);

    let added = applied(
        &mut mcp,
        "add_property",
        json!({ "database": "Projects.md", "base_revision": vault.hash("Projects.md"), "name": "Depends on", "type": "relation", "target": "Tasks.md", "reverse": "Needed by" }),
    );
    assert_eq!(added["reverse"]["name"], "Needed by");
    assert!(vault.read_text("Tasks.md").contains("Needed by"));

    let one_way = mcp.call(
        "add_property",
        json!({ "database": "Projects.md", "base_revision": vault.hash("Projects.md"), "name": "Note", "type": "text", "target": "Tasks.md" }),
    );
    assert_eq!(one_way.json["detail"]["reason"], "setting_not_for_type");
}
