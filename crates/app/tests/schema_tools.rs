//! `add_property`, `update_property` and `save_view` (spec/AGENT-API.md 4.30 to 4.32) and the grant of schema changes,
//! through the command line, through `basa mcp` and through the hub's door, on a temporary copy of the tracker
//! fixture. Each scenario runs once per door and asserts on the bytes of the vault (the database page and every
//! row), so "nothing changed" and "every row followed" are checked on the files, not on the reply.

mod serve_common;
mod support;

use serde_json::{Value, json};
use serve_common::{Server, init, serve_cmd};
use std::collections::BTreeMap;
use support::{McpClient, Reply, TestVault, fixture};

const DB: &str = "Opportunities.md";
const ROW: &str = "Opportunities/Fictional Company 03.md";

enum Door {
    Cli(support::Cli),
    Mcp(McpClient),
}

impl Door {
    #[track_caller]
    fn call(&mut self, tool: &str, args: Value) -> Reply {
        match self {
            Door::Mcp(mcp) => mcp.call(tool, args),
            Door::Cli(cli) => {
                let (command, positional): (&[&str], &str) = match tool {
                    "add_property" => (&["db", "add-property"], "database"),
                    "update_property" => (&["db", "update-property"], "database"),
                    "save_view" => (&["db", "save-view"], "database"),
                    "list_rows" => (&["db", "rows"], "database"),
                    "describe_database" => (&["db", "describe"], "database"),
                    "update_row" => (&["db", "update-row"], "row"),
                    "append_to_page" => (&["page", "append"], "page"),
                    "read_page" => (&["page", "read"], "page"),
                    "restore_page" => (&["page", "restore"], "page"),
                    "revert_change" => (&["change", "revert"], "page"),
                    other => panic!("no command for {other}"),
                };
                let mut words: Vec<String> = Vec::new();
                words.extend(command.iter().map(std::string::ToString::to_string));
                let mut args = args.as_object().expect("arguments are an object").clone();
                if let Some(first) = args.remove(positional) {
                    words.push(first.as_str().unwrap().into());
                }
                for (key, value) in args {
                    let flag = format!("--{}", key.replace('_', "-"));
                    match value {
                        Value::Array(items) if items.iter().all(Value::is_string) => {
                            for item in items {
                                words.push(flag.clone());
                                words.push(item.as_str().unwrap().into());
                            }
                        }
                        Value::String(s) => {
                            words.push(flag);
                            words.push(s);
                        }
                        other => {
                            words.push(flag);
                            words.push(other.to_string());
                        }
                    }
                }
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                cli.run_write(&words)
            }
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Door::Cli(_) => "cli",
            Door::Mcp(_) => "mcp",
        }
    }
}

fn tracker(label: &str) -> TestVault {
    TestVault::from_dir(label, &fixture("vaults/tracker/input"))
}

/// The command line, then `basa mcp`. With `grant`, the person first names both writers in `writers.json`;
/// nothing on either command line grants anything. The server starts when its turn comes, so its index scans the
/// vault the command line left behind.
fn doors(v: &TestVault, grant: bool) -> impl Iterator<Item = Door> + '_ {
    if grant {
        v.grant_schema("schema-cli");
        v.grant_schema("schema-mcp");
    }
    (0..2).map(move |i| {
        if i == 0 {
            Door::Cli(v.cli_as("schema-cli"))
        } else {
            Door::Mcp(v.mcp("schema-mcp"))
        }
    })
}

fn rows_of(v: &TestVault) -> BTreeMap<String, String> {
    v.snapshot()
        .into_iter()
        .filter(|(path, _)| path.starts_with("Opportunities/"))
        .collect()
}

/// Whether a row file's frontmatter has `key` at the top level, quoted or not.
fn has_key(text: &str, key: &str) -> bool {
    text.lines().any(|line| {
        line.starts_with(&format!("{key}: ")) || line.starts_with(&format!("\"{key}\": "))
    })
}

#[track_caller]
fn rows(door: &mut Door, args: Value) -> Vec<Value> {
    let reply = door.call("list_rows", args);
    reply.expect_read();
    reply.get("/rows").as_array().cloned().unwrap_or_default()
}

fn values_of(rows: &[Value], property: &str) -> Vec<Value> {
    rows.iter()
        .map(|row| row["values"][property].clone())
        .collect()
}

#[track_caller]
fn property<'a>(described: &'a Reply, name: &str) -> &'a Value {
    described
        .get("/properties")
        .as_array()
        .and_then(|all| all.iter().find(|p| p["name"] == name))
        .unwrap_or_else(|| panic!("no property {name}: {}", described.describe()))
}

#[test]
fn a_grant_names_one_writer_and_no_other_writer_gets_it() {
    let v = tracker("schema-other-writer");
    v.grant_schema("someone-else");
    for mut door in doors(&v, false) {
        let label = door.label();
        let before = v.snapshot();
        let refused = door.call(
            "add_property",
            json!({ "database": DB, "base_revision": v.hash(DB), "name": "Stage", "type": "text" }),
        );
        assert_eq!(
            refused.reason(),
            Some("schema_not_granted"),
            "{label}: {}",
            refused.describe()
        );
        assert_eq!(v.snapshot(), before, "{label}");
    }
    // a writers.json the person broke is an error naming the file, not a silent refusal or grant
    std::fs::write(v.state.join("writers.json"), "{").unwrap();
    let broken = v.cli_as("schema-cli").run_write(&[
        "db",
        "add-property",
        DB,
        "--base-revision",
        &v.hash(DB),
        "--name",
        "Stage",
        "--type",
        "text",
    ]);
    assert_eq!(
        broken.reason(),
        Some("writers_config"),
        "{}",
        broken.describe()
    );
}

#[test]
fn without_the_grant_each_tool_is_refused_and_nothing_is_written() {
    let v = tracker("schema-ungranted");
    for mut door in doors(&v, false) {
        let label = door.label();
        let base = v.hash(DB);
        let before = v.snapshot();
        let attempts = [
            (
                "add_property",
                json!({ "database": DB, "base_revision": base, "name": "Stage", "type": "text" }),
            ),
            (
                "update_property",
                json!({ "database": DB, "base_revision": base, "property": "Status", "name": "Stage" }),
            ),
            (
                "save_view",
                json!({ "database": DB, "base_revision": base, "view": "Open", "type": "table" }),
            ),
        ];
        for (tool, args) in attempts {
            let reply = door.call(tool, args);
            reply.expect("rejected", Some("invalid"));
            assert_eq!(
                reply.reason(),
                Some("schema_not_granted"),
                "{label} {tool}: {}",
                reply.describe()
            );
            assert!(
                reply.str("hint").is_some_and(|h| h.contains("person")),
                "{label} {tool}"
            );
        }
        assert_eq!(
            v.snapshot(),
            before,
            "{label}: a refused call leaves every file as it was"
        );
        // the grant is never an argument of a call (the command line's flag is the person's, not a tool argument)
        if let Door::Mcp(_) = door {
            let sneaky = door.call(
                "add_property",
                json!({ "database": DB, "base_revision": base, "name": "Stage", "type": "text", "grant_schema": true }),
            );
            assert_eq!(
                sneaky.reason(),
                Some("bad_argument"),
                "{label}: {}",
                sneaky.describe()
            );
            assert_eq!(v.snapshot(), before, "{label}");
        }
        // and a writer cannot opt itself in: the command lines have no grant flag
        if let Door::Cli(cli) = &door {
            let flagged = cli.run_write(&[
                "--grant-schema",
                "db",
                "add-property",
                DB,
                "--base-revision",
                &base,
                "--name",
                "Stage",
                "--type",
                "text",
            ]);
            assert_eq!(
                flagged.reason(),
                Some("bad_argument"),
                "{label}: {}",
                flagged.describe()
            );
            assert_eq!(v.snapshot(), before, "{label}");
        }
        // the schema of the database is still readable, and values are still writable, without the grant
        let described = door.call("describe_database", json!({ "database": DB }));
        described.expect_read();
    }
}

#[test]
fn add_property_adds_a_select_with_options_and_colours() {
    let v = tracker("schema-add");
    for mut door in doors(&v, true) {
        let label = door.label();
        let name = format!("Stage {label}");
        let base = v.hash(DB);
        let added = door.call(
            "add_property",
            json!({
                "database": DB, "base_revision": base, "name": name, "type": "select",
                "options": [{ "name": "Screen", "color": "green" }, { "name": "Onsite" }],
                "description": "Where the process is"
            }),
        );
        added.expect("applied", None);
        assert_eq!(
            added.rev(),
            v.hash(DB),
            "{label}: the reply's revision is the file's"
        );
        assert_ne!(added.rev(), base, "{label}");
        let id = format!("stage-{label}");
        assert_eq!(
            added.get("/property/id"),
            &json!(id),
            "{label}: {}",
            added.describe()
        );
        assert_eq!(added.get("/property/type"), &json!("select"));
        assert_eq!(added.get("/property/options"), &json!(["Screen", "Onsite"]));
        assert_eq!(
            added.get("/property/option_details/0/color"),
            &json!("green")
        );
        assert_eq!(
            added.get("/property/option_details/1/color"),
            &json!("brown"),
            "the palette colour at the option's position"
        );

        let described = door.call("describe_database", json!({ "database": DB }));
        described.expect_read();
        let stored = property(&described, &name);
        assert_eq!(stored["id"], json!(id));
        assert_eq!(stored["option_details"][0]["id"], json!("screen"));
        assert_eq!(stored["description"], json!("Where the process is"));
        // the new column is usable at once: a row takes one of its options by name
        let row = door.call("read_page", json!({ "page": ROW }));
        let set = door.call(
            "update_row",
            json!({ "row": ROW, "base_revision": row.rev(), "properties": { name.clone(): "Onsite" } }),
        );
        set.expect("applied", None);
        assert_eq!(
            set.get(&format!("/properties/{name}")),
            &json!("Onsite"),
            "{label}: {}",
            set.describe()
        );
        // the rows themselves were not touched by the schema write: only the one this test just set
        let untouched = rows(
            &mut door,
            json!({ "database": DB, "filter": [{ "property": name, "op": "empty" }] }),
        );
        assert_eq!(untouched.len(), 11, "{label}");

        // a name another property has (letter case ignored) and a name Basa manages are refused; so is a bad colour
        let base = v.hash(DB);
        let before = v.snapshot();
        let clash = door.call(
            "add_property",
            json!({ "database": DB, "base_revision": base, "name": "status", "type": "text" }),
        );
        clash.expect("rejected", Some("invalid"));
        assert_eq!(clash.reason(), Some("property_exists"), "{label}");
        let managed = door.call(
            "add_property",
            json!({ "database": DB, "base_revision": base, "name": "Order", "type": "text" }),
        );
        assert_eq!(
            managed.reason(),
            Some("managed_key"),
            "{label}: {}",
            managed.describe()
        );
        let colour = door.call(
            "add_property",
            json!({ "database": DB, "base_revision": base, "name": "Tone", "type": "select", "options": [{ "name": "A", "color": "mauve" }] }),
        );
        assert_eq!(colour.reason(), Some("bad_color"), "{label}");
        let options = door.call("add_property", json!({ "database": DB, "base_revision": base, "name": "Tone", "type": "text", "options": [{ "name": "A" }] }));
        assert_eq!(options.reason(), Some("setting_not_for_type"), "{label}");
        assert_eq!(
            v.snapshot(),
            before,
            "{label}: a refused call leaves every file as it was"
        );
    }
}

#[test]
fn a_rename_rewrites_the_key_of_every_row() {
    let v = tracker("schema-rename");
    let mut statuses = Vec::new();
    for mut door in doors(&v, true) {
        let label = door.label();
        let (from, to) = if label == "cli" {
            ("Status", "Stage")
        } else {
            ("Stage", "Status")
        };
        let before = rows(&mut door, json!({ "database": DB, "limit": 200 }));
        assert_eq!(before.len(), 12, "{label}");
        let expected = values_of(&before, from);
        assert!(
            expected.iter().all(serde_json::Value::is_string),
            "{label}: every row has a value: {expected:?}"
        );
        statuses.push(expected.clone());

        let renamed = door.call(
            "update_property",
            json!({ "database": DB, "base_revision": v.hash(DB), "property": from, "name": to }),
        );
        renamed.expect("applied", None);
        assert_eq!(
            renamed.get("/rows_rewritten"),
            &json!(12),
            "{label}: {}",
            renamed.describe()
        );
        assert_eq!(renamed.get("/property/name"), &json!(to));
        assert_eq!(
            renamed.get("/property/id"),
            &json!("status"),
            "{label}: the id is the stable key"
        );
        assert_eq!(renamed.rev(), v.hash(DB), "{label}");

        // every row file holds the new key and no longer the old one
        for (path, _) in rows_of(&v) {
            let text = v.read_text(&path);
            assert!(has_key(&text, to), "{label} {path}: {text}");
            assert!(!has_key(&text, from), "{label} {path}: {text}");
        }
        // and list_rows answers under the new name with the values the rows had
        let after = rows(&mut door, json!({ "database": DB, "limit": 200 }));
        assert_eq!(values_of(&after, to), expected, "{label}");
        assert!(
            values_of(&after, from).iter().all(Value::is_null),
            "{label}: the old name is gone"
        );
        // a view that groups by the property still does: it names the id
        let board = rows(
            &mut door,
            json!({ "database": DB, "view": "By status", "limit": 200 }),
        );
        assert_eq!(board.len(), 12, "{label}");
    }
    assert_eq!(
        statuses[0], statuses[1],
        "the second door renamed it back and saw the same values"
    );
}

#[test]
fn a_case_only_rename_keeps_a_row_whose_key_already_has_the_new_spelling() {
    let v = tracker("schema-rename-case");
    v.grant_schema("owner");
    let row = "Opportunities/Fictional Company 01.md";
    let text = v.read_text(row).replace("\"Notes\":", "\"notes\":");
    assert!(text.contains("\"notes\":"));
    v.write(row, text.as_bytes());
    let cli = v.cli_as("owner");
    let renamed = cli.run_write(&[
        "db",
        "update-property",
        DB,
        "--base-revision",
        &v.hash(DB),
        "--property",
        "Notes",
        "--name",
        "notes",
    ]);
    renamed.expect("applied", None);
    assert_eq!(
        renamed.get("/rows_rewritten"),
        &json!(11),
        "{}",
        renamed.describe()
    );
    assert!(
        v.read_text(row)
            .contains("\"notes\": \"Synthetic example 1\""),
        "the row lost the value under its existing key:\n{}",
        v.read_text(row)
    );
}

#[test]
fn a_rename_onto_a_key_a_row_already_has_is_refused_before_anything_is_written() {
    let v = tracker("schema-rename-clash");
    v.write(
        "Opportunities/Fictional Company 03.md",
        v.read_text(ROW)
            .replace("\"Priority\"", "\"Owner\": \"Kim\"\n\"Priority\"")
            .as_bytes(),
    );
    for mut door in doors(&v, true) {
        let label = door.label();
        let before = v.snapshot();
        let reply = door.call(
            "update_property",
            json!({ "database": DB, "base_revision": v.hash(DB), "property": "Notes", "name": "Owner" }),
        );
        reply.expect("rejected", Some("invalid"));
        assert_eq!(
            reply.reason(),
            Some("row_key_exists"),
            "{label}: {}",
            reply.describe()
        );
        assert_eq!(v.snapshot(), before, "{label}");
    }
}

#[test]
fn a_type_change_converts_the_values_as_the_app_does_or_leaves_them() {
    let v = tracker("schema-convert");
    for mut door in doors(&v, true) {
        let label = door.label();
        // the type of a property needs an explicit choice about the rows' values
        let before = v.snapshot();
        let undecided = door.call(
            "update_property",
            json!({ "database": DB, "base_revision": v.hash(DB), "property": "Notes", "type": "number" }),
        );
        undecided.expect("rejected", Some("invalid"));
        assert_eq!(
            undecided.reason(),
            Some("convert_value_required"),
            "{label}"
        );
        let stray = door.call(
            "update_property",
            json!({ "database": DB, "base_revision": v.hash(DB), "property": "Notes", "name": "Memo", "convert_value": true }),
        );
        assert_eq!(
            stray.reason(),
            Some("bad_argument"),
            "{label}: {}",
            stray.describe()
        );
        assert_eq!(v.snapshot(), before, "{label}");
    }
    // text to number: "Synthetic example 7" becomes 7, the first number of the text (convert_value of the core)
    let mut cli = Door::Cli(v.cli_as("schema-cli"));
    let converted = cli.call(
        "update_property",
        json!({ "database": DB, "base_revision": v.hash(DB), "property": "Notes", "type": "number", "convert_value": true }),
    );
    converted.expect("applied", None);
    assert_eq!(converted.get("/property/type"), &json!("number"));
    assert_eq!(converted.get("/rows_rewritten"), &json!(12));
    let notes = values_of(
        &rows(
            &mut cli,
            json!({ "database": DB, "limit": 200, "sort": [{ "property": "Notes", "dir": "asc" }] }),
        ),
        "Notes",
    );
    assert_eq!(notes, (1..=12).map(|n| json!(n)).collect::<Vec<_>>());
    assert!(
        v.read_text("Opportunities/Fictional Company 07.md")
            .contains("\"Notes\": 7\n")
    );

    // number to text: the stored number becomes its text
    let mut mcp = Door::Mcp(v.mcp_granted("schema-mcp"));
    let text = mcp.call(
        "update_property",
        json!({ "database": DB, "base_revision": v.hash(DB), "property": "Fit Score", "type": "text", "convert_value": true }),
    );
    text.expect("applied", None);
    assert_eq!(
        values_of(
            &rows(&mut mcp, json!({ "database": DB, "limit": 200 })),
            "Fit Score"
        )[0],
        json!("51")
    );
    assert!(
        v.read_text("Opportunities/Fictional Company 01.md")
            .contains("\"Fit Score\": \"51\"\n")
    );

    // text to select: the options are the distinct values, and each row holds its option
    let select = mcp.call(
        "update_property",
        json!({ "database": DB, "base_revision": v.hash(DB), "property": "Company Tier", "type": "select", "convert_value": true }),
    );
    select.expect("applied", None);
    assert_eq!(select.get("/property/options"), &json!(["Exploratory"]));
    assert_eq!(
        select.get("/rows_rewritten"),
        &json!(0),
        "the files already hold the option's name"
    );
    let tier = rows(
        &mut mcp,
        json!({ "database": DB, "limit": 200, "filter": [{ "property": "Company Tier", "op": "is", "value": "Exploratory" }] }),
    );
    assert_eq!(tier.len(), 12);

    // convert_value false changes the type and leaves every row file as it was
    let files = rows_of(&v);
    let kept = mcp.call(
        "update_property",
        json!({ "database": DB, "base_revision": v.hash(DB), "property": "Location", "type": "date", "convert_value": false }),
    );
    kept.expect("applied", None);
    assert_eq!(kept.get("/property/type"), &json!("date"));
    assert_eq!(kept.get("/rows_rewritten"), &json!(0));
    assert_eq!(rows_of(&v), files, "no row was written");
}

#[test]
fn options_are_recoloured_renamed_and_removed_and_the_rows_follow() {
    let v = tracker("schema-options");
    let mut door = Door::Mcp(v.mcp_granted("schema-mcp"));
    let reply = door.call(
        "update_property",
        json!({
            "database": DB, "base_revision": v.hash(DB), "property": "Status",
            "options": [
                { "name": "Applied", "rename_to": "Submitted", "color": "purple" },
                { "name": "Closed", "remove": true },
                { "name": "Withdrawn", "color": "red" }
            ]
        }),
    );
    reply.expect("applied", None);
    let names: Vec<&str> = reply
        .get("/property/options")
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        names,
        [
            "Researching",
            "Submitted",
            "Interview",
            "Offer",
            "Withdrawn"
        ]
    );
    assert_eq!(
        reply.get("/property/option_details/1/id"),
        &json!("status-applied"),
        "a renamed option keeps its id"
    );
    assert_eq!(
        reply.get("/property/option_details/1/color"),
        &json!("purple")
    );
    // 3 rows held Applied, 2 held Closed: those 5 were written
    assert_eq!(
        reply.get("/rows_rewritten"),
        &json!(5),
        "{}",
        reply.describe()
    );
    let all = rows(&mut door, json!({ "database": DB, "limit": 200 }));
    let status = values_of(&all, "Status");
    assert_eq!(
        status.iter().filter(|s| **s == json!("Submitted")).count(),
        3
    );
    assert_eq!(
        status.iter().filter(|s| s.is_null()).count(),
        2,
        "the removed option's rows lost the value"
    );
    assert!(
        !rows_of(&v)
            .keys()
            .any(|path| v.read_text(path).contains("\"Applied\""))
    );
}

#[test]
fn save_view_creates_then_replaces_a_view_by_name_or_id() {
    let v = tracker("schema-views");
    for mut door in doors(&v, true) {
        let label = door.label();
        let name = format!("Open by fit {label}");
        let created = door.call(
            "save_view",
            json!({
                "database": DB, "base_revision": v.hash(DB), "view": name, "type": "table",
                "filter": [{ "property": "Status", "op": "isNot", "value": "Closed" }],
                "sort": [{ "property": "Fit Score", "dir": "desc" }],
                "hidden": ["Notes", "Risks"]
            }),
        );
        created.expect("applied", None);
        let id = format!("open-by-fit-{label}");
        assert_eq!(
            created.get("/created"),
            &json!(true),
            "{label}: {}",
            created.describe()
        );
        assert_eq!(created.get("/view/id"), &json!(id));
        assert_eq!(
            created.get("/view/hidden"),
            &json!(["notes", "risks"]),
            "hidden names are stored as property ids"
        );
        assert_eq!(
            created.get("/view/filters/0/value"),
            &json!("status-closed"),
            "a select value is stored as the option's id"
        );
        assert_eq!(created.rev(), v.hash(DB));
        // the stored view runs: 10 rows are not Closed, the highest fit score first
        let run = rows(
            &mut door,
            json!({ "database": DB, "view": name, "limit": 200 }),
        );
        assert_eq!(run.len(), 10, "{label}");
        assert_eq!(run[0]["values"]["Fit Score"], json!(62), "{label}");

        // replacing by name keeps the id and clears what the call leaves out
        let replaced = door.call(
            "save_view",
            json!({ "database": DB, "base_revision": v.hash(DB), "view": name, "type": "board", "group_by": "Priority" }),
        );
        replaced.expect("applied", None);
        assert_eq!(replaced.get("/created"), &json!(false), "{label}");
        assert_eq!(replaced.get("/view/id"), &json!(id));
        assert_eq!(replaced.get("/view/type"), &json!("board"));
        assert_eq!(replaced.get("/view/groupBy"), &json!("priority"));
        assert_eq!(replaced.get("/view/filters"), &json!([]));
        assert_eq!(replaced.get("/view/hidden"), &json!([]));
        // by id, with a new name and visible columns
        let by_id = door.call(
            "save_view",
            json!({ "database": DB, "base_revision": v.hash(DB), "view": id, "name": format!("Short {label}"), "visible": ["Company", "Status"] }),
        );
        by_id.expect("applied", None);
        assert_eq!(by_id.get("/view/name"), &json!(format!("Short {label}")));
        assert_eq!(
            by_id.get("/view/type"),
            &json!("board"),
            "a replaced view keeps its type when the call leaves it out"
        );
        assert_eq!(by_id.get("/view/properties"), &json!(["company", "status"]));

        let described = door.call("describe_database", json!({ "database": DB }));
        let views = described.get("/views").as_array().unwrap();
        // the two views of the fixture and one per door: three calls on one view made one view
        let expected = if label == "cli" { 3 } else { 4 };
        assert_eq!(
            views.len(),
            expected,
            "{label}: one view per door, not one per call"
        );
        assert_eq!(
            views[0]["name"],
            json!("All opportunities"),
            "the other views are as they were"
        );

        // refusals leave the files alone
        let before = v.snapshot();
        let unknown = door.call("save_view", json!({ "database": DB, "base_revision": v.hash(DB), "view": "X", "filter": [{ "property": "Nope", "op": "is", "value": 1 }] }));
        assert_eq!(
            unknown.reason(),
            Some("unknown_property"),
            "{label}: {}",
            unknown.describe()
        );
        let both = door.call("save_view", json!({ "database": DB, "base_revision": v.hash(DB), "view": "X", "visible": ["Company"], "hidden": ["Notes"] }));
        assert_eq!(both.reason(), Some("columns_conflict"), "{label}");
        let ungroupable = door.call("save_view", json!({ "database": DB, "base_revision": v.hash(DB), "view": "X", "group_by": "Notes" }));
        assert_eq!(ungroupable.reason(), Some("not_groupable"), "{label}");
        let taken = door.call("save_view", json!({ "database": DB, "base_revision": v.hash(DB), "view": "X", "name": "By status" }));
        assert_eq!(taken.reason(), Some("view_exists"), "{label}");
        assert_eq!(v.snapshot(), before, "{label}");
    }
}

#[test]
fn a_stale_base_merges_when_the_schema_is_unchanged_and_conflicts_when_it_is_not() {
    let v = tracker("schema-stale");
    for mut door in doors(&v, true) {
        let label = door.label();
        let tag = label.to_string();
        // the base a reader holds, then a person's edit of the database page's body
        let base = v.hash(DB);
        door.call(
            "append_to_page",
            json!({ "page": DB, "base_revision": base, "content": format!("Note from {label}.") }),
        )
        .expect("applied", None);
        assert_ne!(v.hash(DB), base);
        let merged = door.call("add_property", json!({ "database": DB, "base_revision": base, "name": format!("Merged {tag}"), "type": "text" }));
        merged.expect("merged", None);
        let text = v.read_text(DB);
        assert!(
            text.contains(&format!("Note from {label}.")),
            "{label}: the body edit stays"
        );
        assert!(
            text.contains(&format!("Merged {tag}")),
            "{label}: the property is added"
        );
        assert_eq!(merged.rev(), v.hash(DB), "{label}");

        // the same base again: the schema has changed since, so the second schema write conflicts
        let before = v.hash(DB);
        let conflict = door.call("add_property", json!({ "database": DB, "base_revision": base, "name": format!("Late {tag}"), "type": "text" }));
        conflict.expect("conflict", None);
        assert_eq!(
            v.hash(DB),
            before,
            "{label}: the database page is as the first writer left it"
        );
        let copy = conflict
            .conflict_file()
            .unwrap_or_else(|| panic!("{label}: {}", conflict.describe()))
            .to_string();
        assert!(
            v.exists(&copy),
            "{label}: the conflict copy {copy} was written"
        );
        assert!(!v.read_text(DB).contains(&format!("Late {tag}")), "{label}");

        // on_conflict reject writes no copy
        let copies = v.conflict_copies("").len();
        let rejected = door.call("update_property", json!({ "database": DB, "base_revision": base, "property": "Notes", "name": format!("Memo {tag}"), "on_conflict": "reject" }));
        rejected.expect("rejected", Some("conflict"));
        assert_eq!(v.hash(DB), before, "{label}");
        assert_eq!(v.conflict_copies("").len(), copies, "{label}: no copy");
        // and no row was touched by the refused rename
        assert!(v.read_text(ROW).contains("\"Notes\": "), "{label}");
    }
}

/// Going back to an earlier version is a schema change when that version has another schema, whichever tool does it.
#[test]
fn restore_and_revert_need_the_grant_to_change_a_schema() {
    let v = tracker("schema-versions");
    v.grant_schema("owner");
    let owner = v.cli_as("owner");
    let first = v.hash(DB);
    owner
        .run_write(&[
            "db",
            "add-property",
            DB,
            "--base-revision",
            &first,
            "--name",
            "Stage",
            "--type",
            "text",
        ])
        .expect("applied", None);
    let with_stage = v.hash(DB);
    owner
        .append(DB, &with_stage, "A paragraph.")
        .expect("applied", None);
    let with_text = v.hash(DB);
    let before = v.snapshot();
    let restore = json!({ "page": DB, "revision": first });
    let revert = json!({ "page": DB, "from": first, "to": with_stage });
    for mut door in doors(&v, false) {
        for (tool, args) in [("restore_page", &restore), ("revert_change", &revert)] {
            let refused = door.call(tool, args.clone());
            refused.expect("rejected", Some("invalid"));
            assert_eq!(
                refused.reason(),
                Some("schema_not_granted"),
                "{tool}: {}",
                refused.describe()
            );
        }
        // a change of the text alone needs no grant, and keeps the schema
        door.call(
            "revert_change",
            json!({ "page": DB, "from": with_stage, "to": with_text }),
        )
        .expect("applied", None);
        assert!(v.read_text(DB).contains("- id: stage\n"));
        door.call("restore_page", json!({ "page": DB, "revision": with_text }))
            .expect("applied", None);
        assert_eq!(v.snapshot(), before);
    }
    let batch = v.mcp("schema-mcp").call(
        "apply_batch",
        json!({ "calls": [{ "tool": "revert_change", "arguments": revert }] }),
    );
    assert_eq!(
        batch.get("/detail/call_reply/detail/reason"),
        "schema_not_granted",
        "{}",
        batch.describe()
    );
    assert_eq!(v.snapshot(), before);
    owner
        .run_write(&["page", "restore", DB, "--revision", &first])
        .expect("applied", None);
    assert!(!v.read_text(DB).contains("- id: stage\n"));
}

fn add_token(v: &TestVault, name: &str, schema: bool) -> String {
    let mut args = vec!["token", "add", name, "--agent"];
    if schema {
        args.push("--schema");
    }
    let (code, reply) = serve_cmd(v, &args);
    assert_eq!(code, 0, "token add {name}: {reply}");
    assert_eq!(reply["schema"], json!(schema), "{reply}");
    reply["token"].as_str().expect("a token").to_string()
}

#[test]
fn through_the_hub_only_a_token_with_the_schema_flag_changes_a_schema() {
    let v = tracker("schema-hub");
    init(&v);
    let plain = add_token(&v, "agent", false);
    let granted = add_token(&v, "builder", true);
    // the token file names the flag only where the person set it
    let tokens = std::fs::read_dir(&v.state)
        .unwrap()
        .flatten()
        .flat_map(|entry| walk(&entry.path()))
        .find(|path| path.file_name().is_some_and(|n| n == "tokens.json"))
        .expect("tokens.json");
    let text = std::fs::read_to_string(&tokens).unwrap();
    assert_eq!(text.matches("\"schema\"").count(), 1, "{text}");
    let listed = serve_cmd(&v, &["token", "list"]).1;
    let flags: Vec<(String, bool)> = listed["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["name"].as_str().unwrap().to_string(),
                t["schema"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        flags,
        [("agent".to_string(), false), ("builder".to_string(), true)]
    );

    let server = Server::start(&v);
    let before = v.snapshot();
    let base = v.hash(DB);
    for (tool, args) in [
        (
            "add_property",
            json!({ "database": DB, "base_revision": base, "name": "Stage", "type": "text" }),
        ),
        (
            "update_property",
            json!({ "database": DB, "base_revision": base, "property": "Notes", "name": "Memo" }),
        ),
        (
            "save_view",
            json!({ "database": DB, "base_revision": base, "view": "Open" }),
        ),
    ] {
        let response = server.call(&plain, tool, &args);
        assert_eq!(response.status, 200);
        let reply = response.json();
        assert_eq!(reply["outcome"], "rejected", "{tool}: {reply}");
        assert_eq!(
            reply["detail"]["reason"], "schema_not_granted",
            "{tool}: {reply}"
        );
    }
    assert_eq!(
        v.snapshot(),
        before,
        "a token without the flag changed nothing"
    );
    // the same call over /mcp is refused alike
    let rpc = server.post(
        "/mcp",
        Some(&plain),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "add_property",
            "arguments": { "database": DB, "base_revision": base, "name": "Stage", "type": "text" } } })
        .to_string()
        .as_bytes(),
    );
    assert_eq!(
        rpc.json()["result"]["structuredContent"]["detail"]["reason"],
        "schema_not_granted",
        "{}",
        rpc.text()
    );
    assert_eq!(v.snapshot(), before);

    // the flagged token's call lands, written under its own name
    let added = server.call(
        &granted,
        "add_property",
        &json!({ "database": DB, "base_revision": base, "name": "Stage", "type": "text" }),
    );
    assert_eq!(added.status, 200);
    let reply = added.json();
    assert_eq!(reply["outcome"], "applied", "{reply}");
    assert_eq!(reply["property"]["id"], "stage");
    assert!(v.read_text(DB).contains("- id: stage\n"));
    // and the grant is per token: the other one is still refused on the new revision
    let again = server.call(&plain, "update_property", &json!({ "database": DB, "base_revision": v.hash(DB), "property": "Stage", "name": "Step" }));
    assert_eq!(again.json()["detail"]["reason"], "schema_not_granted");
    server.stop();
}

fn walk(path: &std::path::Path) -> Vec<std::path::PathBuf> {
    if path.is_dir() {
        std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|e| walk(&e.path()))
            .collect()
    } else {
        vec![path.to_path_buf()]
    }
}
