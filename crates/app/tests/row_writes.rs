//! `create_row` and `upsert_row` (spec/AGENT-API.md 4.20, 4.21), through the command line and through
//! `basa mcp`, on a temporary copy of the tracker fixture. Each scenario runs once per door and asserts on the
//! bytes of the vault and on the write journal of the state directory, so "nothing was written" is checked on
//! the files, not on the reply.

mod support;

use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use support::{McpClient, Reply, TestVault, fixture, sha256_hex};

const DB: &str = "Opportunities.md";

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
                let command = match tool {
                    "create_row" => "create-row",
                    "upsert_row" => "upsert-row",
                    "list_rows" => "rows",
                    other => panic!("no command for {other}"),
                };
                let mut words: Vec<String> = vec!["db".into(), command.into()];
                let mut args = args.as_object().expect("arguments are an object").clone();
                words.push(
                    args.remove("database")
                        .expect("database")
                        .as_str()
                        .unwrap()
                        .into(),
                );
                for (key, value) in args {
                    words.push(format!("--{}", key.replace('_', "-")));
                    words.push(match value {
                        Value::String(s) => s,
                        other => other.to_string(),
                    });
                }
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                cli.run_write(&words)
            }
        }
    }
}

fn tracker(label: &str) -> TestVault {
    TestVault::from_dir(label, &fixture("vaults/tracker/input"))
}

/// Every journal line of the state directory, in file order: the record of what the core wrote.
fn journal(v: &TestVault) -> String {
    let mut files = Vec::new();
    collect_journals(&v.state, &mut files);
    files.sort();
    files
        .iter()
        .map(|f| fs::read_to_string(f).unwrap())
        .collect::<String>()
}

fn collect_journals(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            collect_journals(&path, out);
        } else if path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|n| n == "journal")
            && path.extension().is_some_and(|e| e == "jsonl")
        {
            out.push(path);
        }
    }
}

/// What a refused or repeated call must leave alone: every vault file's hash and the journal.
fn state_of(v: &TestVault) -> (std::collections::BTreeMap<String, String>, String) {
    (v.snapshot(), journal(v))
}

fn rows_where(door: &mut Door, property: &str, value: &str) -> Vec<Value> {
    let reply = door.call(
        "list_rows",
        json!({ "database": DB, "filter": [{ "property": property, "op": "is", "value": value }] }),
    );
    reply.expect_read();
    reply.get("/rows").as_array().cloned().unwrap_or_default()
}

fn scenario(mut door: Door, v: &TestVault) {
    // create_row writes a row that list_rows returns with the given values
    let created = door.call(
        "create_row",
        json!({
            "database": DB,
            "title": "Acme Corp",
            "properties": { "Company": "Acme Corp", "status": "applied", "Fit Score": 77 },
            "content": "Referred by Kim."
        }),
    );
    created.expect("applied", None);
    assert_eq!(
        created.str("path"),
        Some("Opportunities/Acme Corp.md"),
        "{}",
        created.describe()
    );
    assert_eq!(
        created.get("/properties/Status"),
        "Applied",
        "the option keeps its own spelling"
    );
    assert_eq!(created.get("/properties/Fit Score"), 77);
    assert_eq!(created.get("/properties/Company"), "Acme Corp");
    assert_eq!(created.rev(), v.hash("Opportunities/Acme Corp.md"));
    assert!(
        journal(v).contains("Opportunities/Acme Corp.md"),
        "the journal helper reads the state directory's journal"
    );
    assert!(
        v.read_text("Opportunities/Acme Corp.md")
            .ends_with("---\nReferred by Kim.\n")
    );
    let listed = rows_where(&mut door, "Company", "Acme Corp");
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["title"], "Acme Corp");
    assert_eq!(listed[0]["values"]["Status"], "Applied");
    assert_eq!(listed[0]["values"]["Fit Score"], 77);

    // a bad select option is refused, names the property, the value and the allowed options, and writes nothing
    let before = state_of(v);
    let bad = door.call(
        "create_row",
        json!({ "database": DB, "title": "Nope", "properties": { "Status": "Offr" } }),
    );
    bad.expect("rejected", Some("invalid"));
    assert_eq!(bad.reason(), Some("unknown_option"), "{}", bad.describe());
    assert_eq!(bad.get("/detail/name"), "Status");
    assert_eq!(bad.get("/detail/value"), "Offr");
    assert_eq!(
        bad.names("/detail/options"),
        ["Researching", "Applied", "Interview", "Offer", "Closed"]
    );
    let message = bad.str("message").unwrap();
    for needle in [
        "Status",
        "Offr",
        "Researching",
        "Applied",
        "Interview",
        "Offer",
        "Closed",
    ] {
        assert!(message.contains(needle), "{needle} missing from {message}");
    }
    assert_eq!(state_of(v), before, "a refused create_row writes nothing");

    // a wrong type names the property, the value and what it takes
    let wrong = door.call(
        "create_row",
        json!({ "database": DB, "properties": { "Fit Score": "high" } }),
    );
    wrong.expect("rejected", Some("invalid"));
    assert_eq!(wrong.reason(), Some("bad_value"));
    assert_eq!(wrong.get("/detail/value"), "high");
    assert!(
        wrong
            .str("message")
            .unwrap()
            .contains("Fit Score takes a number"),
        "{}",
        wrong.describe()
    );
    assert_eq!(state_of(v), before);

    // upsert creates on no match, with the match property set to the match value
    let made = door.call(
        "upsert_row",
        json!({
            "database": DB,
            "match": { "property": "Company", "value": "Globex" },
            "properties": { "Status": "Interview" },
            "title": "Globex Platform Engineer",
            "content": "Notes."
        }),
    );
    made.expect("applied", None);
    assert_eq!(made.get("/created"), true);
    assert_eq!(made.get("/noop"), false);
    assert_eq!(
        made.str("path"),
        Some("Opportunities/Globex Platform Engineer.md")
    );
    assert_eq!(made.get("/properties/Company"), "Globex");
    assert_eq!(made.get("/properties/Status"), "Interview");
    assert_eq!(rows_where(&mut door, "Company", "Globex").len(), 1);

    // the same call again writes nothing: file bytes and journal are unchanged, and the reply says noop
    let replay_call = json!({
        "database": DB,
        "match": { "property": "Company", "value": "globex" },
        "properties": { "Status": "Interview", "Company": "Globex" },
        "title": "Globex Platform Engineer",
        "content": "Notes."
    });
    let before = state_of(v);
    let hash = v.hash("Opportunities/Globex Platform Engineer.md");
    let replay = door.call("upsert_row", replay_call.clone());
    replay.expect("applied", None);
    assert_eq!(replay.get("/noop"), true, "{}", replay.describe());
    assert_eq!(replay.get("/created"), false);
    assert_eq!(replay.rev(), hash);
    assert_eq!(replay.str("base"), Some(hash.as_str()));
    assert_eq!(replay.get("/properties/Status"), "Interview");
    assert_eq!(state_of(v), before, "a replayed upsert writes nothing");
    assert_eq!(v.hash("Opportunities/Globex Platform Engineer.md"), hash);

    // a changed value updates the row, against its current revision
    let changed = door.call(
        "upsert_row",
        json!({
            "database": DB,
            "match": { "property": "Company", "value": "Globex" },
            "properties": { "Status": "Offer", "Fit Score": 80 }
        }),
    );
    changed.expect("applied", None);
    assert_eq!(changed.get("/noop"), false, "{}", changed.describe());
    assert_eq!(changed.get("/created"), false);
    assert_eq!(changed.str("base"), Some(hash.as_str()));
    assert_ne!(changed.rev(), hash);
    assert_eq!(
        changed.rev(),
        v.hash("Opportunities/Globex Platform Engineer.md")
    );
    assert_eq!(changed.get("/properties/Status"), "Offer");
    assert_eq!(changed.get("/properties/Fit Score"), 80);
    assert_ne!(
        journal(v),
        before.1,
        "the journal helper sees a write: an update adds lines"
    );
    assert!(
        v.read_text("Opportunities/Globex Platform Engineer.md")
            .contains("Status: Offer")
    );
    assert!(
        rows_where(&mut door, "Status", "Offer")
            .iter()
            .any(|r| r["title"] == "Globex Platform Engineer")
    );

    // an unknown option on an existing row is refused with the allowed ones, and writes nothing
    let before = state_of(v);
    let refused = door.call(
        "upsert_row",
        json!({
            "database": DB,
            "match": { "property": "Company", "value": "Globex" },
            "properties": { "Status": "Maybe" }
        }),
    );
    refused.expect("rejected", Some("invalid"));
    assert_eq!(refused.reason(), Some("unknown_option"));
    assert_eq!(refused.names("/detail/options").len(), 5);
    assert_eq!(state_of(v), before);

    // a body is written on creation only: the same content is a noop, other content is refused
    let same_body = door.call(
        "upsert_row",
        json!({
            "database": DB,
            "match": { "property": "Company", "value": "Globex" },
            "properties": {},
            "content": "Notes.\n"
        }),
    );
    same_body.expect("applied", None);
    assert_eq!(same_body.get("/noop"), true);
    let other_body = door.call(
        "upsert_row",
        json!({
            "database": DB,
            "match": { "property": "Company", "value": "Globex" },
            "properties": { "Status": "Closed" },
            "content": "Rewritten."
        }),
    );
    other_body.expect("rejected", Some("invalid"));
    assert_eq!(other_body.reason(), Some("content_on_update"));
    assert_eq!(
        state_of(v),
        before,
        "a refused body writes no property either"
    );

    // a different title on an existing row is written as the title: key
    let retitled = door.call(
        "upsert_row",
        json!({
            "database": DB,
            "match": { "property": "Company", "value": "Globex" },
            "properties": {},
            "title": "Globex Staff Engineer"
        }),
    );
    retitled.expect("applied", None);
    assert_eq!(retitled.get("/noop"), false);
    assert_eq!(retitled.str("title"), Some("Globex Staff Engineer"));
    assert_eq!(
        rows_where(&mut door, "Company", "Globex")[0]["title"],
        "Globex Staff Engineer"
    );

    // a match on title creates a row with that title, and a replay is a noop
    let by_title = json!({
        "database": DB,
        "match": { "property": "title", "value": "Initech" },
        "properties": { "Status": "Applied" }
    });
    let first = door.call("upsert_row", by_title.clone());
    first.expect("applied", None);
    assert_eq!(first.get("/created"), true);
    assert_eq!(first.str("path"), Some("Opportunities/Initech.md"));
    let before = state_of(v);
    let again = door.call("upsert_row", by_title);
    again.expect("applied", None);
    assert_eq!(again.get("/noop"), true);
    assert_eq!(state_of(v), before);

    // a call that changes its own match value is refused, so repeating it cannot create row after row
    let rows_before = door
        .call("list_rows", json!({ "database": DB }))
        .get("/total")
        .clone();
    let before = state_of(v);
    for _ in 0..2 {
        let moved = door.call(
            "upsert_row",
            json!({
                "database": DB,
                "match": { "property": "Company", "value": "Acme" },
                "properties": { "Company": "Beta" }
            }),
        );
        moved.expect("rejected", Some("invalid"));
        assert_eq!(
            moved.reason(),
            Some("match_conflict"),
            "{}",
            moved.describe()
        );
        assert_eq!(moved.get("/detail/given"), "Beta");
    }
    let retitled = door.call(
        "upsert_row",
        json!({
            "database": DB,
            "match": { "property": "title", "value": "Initech" },
            "title": "Initrode",
            "properties": {}
        }),
    );
    retitled.expect("rejected", Some("invalid"));
    assert_eq!(
        retitled.reason(),
        Some("match_conflict"),
        "{}",
        retitled.describe()
    );
    assert_eq!(state_of(v), before);
    assert_eq!(
        *door
            .call("list_rows", json!({ "database": DB }))
            .get("/total"),
        rows_before
    );

    // a second spelling of the match property cannot slip a different value past the check, on any replay
    for _ in 0..2 {
        let aliased = door.call(
            "upsert_row",
            json!({
                "database": DB,
                "match": { "property": "Company", "value": "Acme" },
                "properties": { "Company": "Acme", "company": "Beta" }
            }),
        );
        aliased.expect("rejected", Some("invalid"));
        assert_eq!(
            aliased.reason(),
            Some("match_conflict"),
            "{}",
            aliased.describe()
        );
    }
    // two spellings of one property are refused for every row write, whatever the values
    let doubled = door.call(
        "create_row",
        json!({ "database": DB, "title": "Doubled", "properties": { "Status": "Applied", "status": "Closed" } }),
    );
    doubled.expect("rejected", Some("invalid"));
    assert_eq!(
        doubled.reason(),
        Some("duplicate_property"),
        "{}",
        doubled.describe()
    );
    assert_eq!(state_of(v), before);
    assert_eq!(
        *door
            .call("list_rows", json!({ "database": DB }))
            .get("/total"),
        rows_before
    );

    // two rows with the same match value: ambiguous, both are listed, nothing is written
    for title in ["Twin A", "Twin B"] {
        door.call(
            "create_row",
            json!({ "database": DB, "title": title, "properties": { "Company": "Twin" } }),
        )
        .expect("applied", None);
    }
    let before = state_of(v);
    let ambiguous = door.call(
        "upsert_row",
        json!({
            "database": DB,
            "match": { "property": "Company", "value": "Twin" },
            "properties": { "Status": "Closed" }
        }),
    );
    ambiguous.expect("rejected", Some("invalid"));
    assert_eq!(
        ambiguous.reason(),
        Some("ambiguous_match"),
        "{}",
        ambiguous.describe()
    );
    let candidates = ambiguous
        .get("/detail/candidates")
        .as_array()
        .unwrap()
        .clone();
    let mut listed: Vec<(String, String)> = candidates
        .iter()
        .map(|c| {
            assert!(c["id"].as_str().is_some_and(|id| !id.is_empty()), "{c}");
            (
                c["path"].as_str().unwrap().into(),
                c["title"].as_str().unwrap().into(),
            )
        })
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        [
            ("Opportunities/Twin A.md".to_string(), "Twin A".to_string()),
            ("Opportunities/Twin B.md".to_string(), "Twin B".to_string())
        ]
    );
    assert_eq!(state_of(v), before, "an ambiguous upsert writes nothing");

    // arguments that cannot name a row are refused before any lookup
    for (match_, why) in [
        (
            json!({ "property": "Company", "value": "" }),
            "an empty value",
        ),
        (json!({ "property": "Company" }), "no value"),
        (
            json!({ "property": "Nope", "value": "x" }),
            "an unknown property",
        ),
    ] {
        let reply = door.call(
            "upsert_row",
            json!({ "database": DB, "match": match_, "properties": {} }),
        );
        assert_eq!(reply.code(), Some("invalid"), "{why}: {}", reply.describe());
    }
    assert_eq!(state_of(v), before);
}

#[test]
fn create_and_upsert_rows_through_the_command_line() {
    let v = tracker("rows-cli");
    scenario(Door::Cli(v.cli_as("agent")), &v);
}

#[test]
fn create_and_upsert_rows_through_mcp() {
    let v = tracker("rows-mcp");
    let door = Door::Mcp(v.mcp("agent"));
    scenario(door, &v);
}

#[test]
fn a_computed_property_is_refused_by_create_row_and_upsert_row() {
    let projects = "---\nid: projdb\nkind: database\ndatabase:\n  properties:\n    - {id: budget, name: Budget, type: number}\n    - {id: twice, name: Twice, type: formula, result: number, formula: 'prop(\"Budget\") * 2'}\n  views: []\n---\n";
    let v = TestVault::with_files("rows-computed", &[("Projects.md", projects.as_bytes())]);
    let mut door = Door::Cli(v.cli_as("agent"));
    let before = state_of(&v);
    let reply = door.call(
        "create_row",
        json!({ "database": "Projects.md", "properties": { "Twice": 4 } }),
    );
    reply.expect("rejected", Some("invalid"));
    assert_eq!(reply.reason(), Some("computed_property"));
    let reply = door.call(
        "upsert_row",
        json!({
            "database": "Projects.md",
            "match": { "property": "Twice", "value": 4 },
            "properties": { "Budget": 2 }
        }),
    );
    assert_eq!(
        reply.get("/detail/reason"),
        "computed_property",
        "{}",
        reply.describe()
    );
    assert_eq!(state_of(&v), before);
    // a page that is not a database is named as such
    v.write("Plain.md", b"# Plain\n");
    let reply = door.call(
        "create_row",
        json!({ "database": "Plain.md", "properties": {} }),
    );
    assert_eq!(
        reply.reason(),
        Some("not_a_database"),
        "{}",
        reply.describe()
    );
}

#[test]
fn the_row_hash_in_the_reply_is_the_sha256_of_the_file() {
    // the revision a noop reports is the file's own: a later update can name it as base_revision
    let v = tracker("rows-revision");
    let mut door = Door::Cli(v.cli_as("agent"));
    let args = json!({
        "database": DB,
        "match": { "property": "Company", "value": "Fictional Company 01" },
        "properties": { "Status": "Researching" }
    });
    let reply = door.call("upsert_row", args);
    reply.expect("applied", None);
    assert_eq!(
        reply.get("/noop"),
        true,
        "the fixture row already has this value: {}",
        reply.describe()
    );
    let path = reply.str("path").unwrap();
    assert_eq!(reply.rev(), sha256_hex(&v.read_bytes(path)));
}
