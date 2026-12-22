//! What an agent is told: per-command help, the primer, hints on errors and conflicts, and the
//! version-history commands and tools (spec/AGENT-API.md sections 2.4, 3.7, 4.13 to 4.15, 6).

mod support;

use serde_json::{Value, json};
use std::process::Command;
use support::example::*;
use support::*;

/// Runs `basa <args>` with no vault and returns (exit code, standard output).
fn run_text(args: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_basa"))
        .args(args)
        .output()
        .expect("run basa");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn every_command_prints_its_own_help_with_an_example() {
    for command in [
        &["page", "list"][..],
        &["page", "read"][..],
        &["page", "create"][..],
        &["page", "edit"][..],
        &["page", "append"][..],
        &["page", "trash"][..],
        &["page", "today"][..],
        &["page", "history"][..],
        &["page", "diff"][..],
        &["page", "restore"][..],
        &["db", "rows"][..],
        &["db", "update-row"][..],
        &["search"][..],
        &["graph"][..],
        &["tags"][..],
        &["import", "notion"][..],
        &["vault", "check"][..],
    ] {
        let mut by_help = vec!["help"];
        by_help.extend(command);
        let (code, help) = run_text(&by_help);
        assert_eq!(code, 0, "{command:?}");
        let mut by_flag = command.to_vec();
        by_flag.push("--help");
        assert_eq!(
            run_text(&by_flag),
            (0, help.clone()),
            "{command:?}: --help differs"
        );
        assert!(help.contains("Example:"), "{command:?}\n{help}");
        assert!(help.contains("--workspace"), "{command:?}");
    }
    let (_, edit) = run_text(&["help", "page", "edit"]);
    for needle in [
        "--base-revision",
        "--ops",
        "heading_path",
        "`basa page read`",
        "conflict",
    ] {
        assert!(edit.contains(needle), "{needle} missing from:\n{edit}");
    }
}

#[test]
fn guide_prints_the_primer_the_agent_needs() {
    let (code, guide) = run_text(&["guide"]);
    assert_eq!(code, 0);
    assert!(guide.starts_with("# Basa for agents"));
    for needle in [
        "base_revision",
        "heading_path",
        "assign_id",
        "resolves",
        "📅",
        "HH:MM",
        "remind_at",
        "+ [ ] Passport",
        "#tag",
        "[[Page Title]]",
        "> [!note]",
        "Inbox",
        "page restore",
    ] {
        assert!(guide.contains(needle), "{needle} missing from the primer");
    }
}

#[test]
fn errors_and_conflicts_name_the_next_step() {
    let v = plan_vault("agent-hints");
    let a = v.cli_as("wa");
    let b = v.cli_as("wb");
    let base = a.read(PLAN_PATH).rev();

    // a missing base_revision says where to get one
    let missing = a.run_write(&["page", "append", PLAN_PATH, "--content", "x"]);
    missing.expect_error("invalid");
    assert!(
        missing.str("hint").unwrap().contains("read_page"),
        "{}",
        missing.describe()
    );

    // a title says how to find the page
    let title = a.run(&["page", "read", "Plan notes"]);
    title.expect_error("invalid");
    assert!(
        title.str("hint").unwrap().contains("search"),
        "{}",
        title.describe()
    );

    // an address that names nothing says to read the blocks
    let nowhere = a.edit_ops(
        PLAN_PATH,
        &base,
        &json!([{ "op": "delete", "target": { "block_id": "nope" } }]),
        &[],
    );
    nowhere.expect("rejected", Some("address"));
    assert!(
        nowhere.str("hint").unwrap().contains("blocks"),
        "{}",
        nowhere.describe()
    );

    // two writers, one block: the loser is told what to do with the copy
    let ops = |text: &str| json!([{ "op": "replace", "target": target(&["Plan", "Week 2"], Some(0)), "markdown": text }]);
    a.edit_ops(PLAN_PATH, &base, &ops("from a"), &[])
        .expect("applied", None);
    let lost = b.edit_ops(PLAN_PATH, &base, &ops("from b"), &[]);
    lost.expect("conflict", None);
    let file = lost.conflict_file().unwrap().to_string();
    let hint = lost
        .str("hint")
        .unwrap_or_else(|| panic!("{}", lost.describe()));
    for needle in [
        file.as_str(),
        "Projects/",
        "Read the page again",
        "resolves",
    ] {
        assert!(hint.contains(needle), "{needle} missing from {hint}");
    }

    // an applied write needs no hint, a merged one explains itself
    let fresh = b.read(PLAN_PATH).rev();
    b.append(PLAN_PATH, &fresh, "b appends")
        .expect("applied", None);
    let merged = a.append(PLAN_PATH, &fresh, "a appends");
    merged.expect("merged", None);
    assert!(merged.str("hint").unwrap().contains("merged"));
}

fn versions(reply: &Reply) -> Vec<(String, String, String)> {
    reply
        .get("/versions")
        .as_array()
        .unwrap_or_else(|| panic!("no versions: {}", reply.describe()))
        .iter()
        .map(|v| {
            (
                v["revision"].as_str().unwrap().to_string(),
                v["writer"].as_str().unwrap().to_string(),
                v["source"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn history_diff_and_restore_over_the_cli() {
    let v = plan_vault("agent-history-cli");
    let a = v.cli_as("wa");
    let b = v.cli_as("wb");
    let base = a.read(PLAN_PATH).rev();
    assert_eq!(base, R1_HASH);
    let edited = a.edit_ops(
        PLAN_PATH,
        &base,
        &json!([{ "op": "replace", "target": target(&["Plan", "Week 2"], Some(0)), "markdown": "Ship the CLI and the MCP server." }]),
        &[],
    );
    edited.expect("applied", None);
    let second = b.append(PLAN_PATH, &edited.rev(), "Appended by b.");
    second.expect("applied", None);

    let history = a.run(&["page", "history", PLAN_PATH]);
    history.expect_read();
    let list = versions(&history);
    assert_eq!(list[0].0, second.rev(), "the current version comes first");
    assert_eq!(list[0].2, "current");
    assert_eq!(list[0].1, "wb");
    assert!(list.iter().any(|(r, w, _)| r == &edited.rev() && w == "wa"));
    assert!(
        list.iter().any(|(r, _, _)| r == R1_HASH),
        "R1 can be read back"
    );
    let first = &history.get("/versions/0");
    assert!(first["time"].as_str().unwrap().ends_with('Z'));
    assert!(first["t_ms"].as_u64().unwrap() > 0);

    // the diff against the current file shows both changes as lines
    let diff = a.run(&["page", "diff", PLAN_PATH, "--from", R1_HASH]);
    diff.expect_read();
    assert_eq!(diff.get("/identical"), &json!(false));
    assert_eq!(diff.get("/from"), &json!(R1_HASH));
    assert_eq!(diff.get("/to"), &json!(second.rev()));
    let lines: Vec<(String, String)> = diff
        .get("/hunks")
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|h| h["lines"].as_array().unwrap().clone())
        .map(|l| {
            (
                l["kind"].as_str().unwrap().into(),
                l["text"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert!(
        lines.contains(&("removed".into(), "Ship the CLI.".into())),
        "{lines:?}"
    );
    assert!(lines.contains(&("added".into(), "Ship the CLI and the MCP server.".into())));
    assert!(lines.contains(&("added".into(), "Appended by b.".into())));
    let same = a.run(&[
        "page",
        "diff",
        PLAN_PATH,
        "--from",
        &second.rev(),
        "--to",
        &second.rev(),
    ]);
    same.expect_read();
    assert_eq!(same.get("/identical"), &json!(true));

    // a listed version can be read back whole, then restored as a normal write
    let old = a.read_revision(PLAN_PATH, R1_HASH);
    old.expect_read();
    assert_eq!(old.get("/current"), &json!(false));
    let restored = v
        .cli_as("wr")
        .run_write(&["page", "restore", PLAN_PATH, "--revision", R1_HASH]);
    restored.expect("applied", None);
    assert_eq!(restored.revision(), Some(R1_HASH));
    assert_eq!(v.read_text(PLAN_PATH), R1);
    let after = versions(&a.run(&["page", "history", PLAN_PATH]));
    assert_eq!(after[0].1, "wr", "the restore is a write by its writer");
    assert!(
        after.iter().any(|(r, _, _)| r == &second.rev()),
        "the version a restore replaced stays in the history"
    );

    // a revision that is not a version of the page says so, and says what to do
    let unknown = "0".repeat(64);
    let missing = a.run(&["page", "diff", PLAN_PATH, "--from", &unknown]);
    missing.expect_error("not_found");
    assert_eq!(missing.reason(), Some("revision"));
    assert!(missing.str("hint").unwrap().contains("page_history"));
    let refused = v
        .cli_as("wr")
        .run_write(&["page", "restore", PLAN_PATH, "--revision", &unknown]);
    assert_eq!(
        refused.outcome(),
        Some("rejected"),
        "{}",
        refused.describe()
    );
    refused.expect_signal();
    assert_eq!(
        v.read_text(PLAN_PATH),
        R1,
        "a refused restore changes nothing"
    );
}

#[test]
fn history_tools_over_mcp_agree_with_the_cli() {
    let v = plan_vault("agent-history-mcp");
    let mut mcp = v.mcp("agent");
    let names = mcp.tools_list();
    for tool in ["page_history", "page_diff", "restore_page"] {
        assert!(names.iter().any(|n| n == tool), "{tool}");
    }
    let read = mcp.call("read_page", json!({ "page": PLAN_PATH }));
    read.expect_read();
    let edited = mcp.call(
        "append_to_page",
        json!({ "page": PLAN_PATH, "base_revision": read.rev(), "content": "Added by the agent." }),
    );
    edited.expect("applied", None);

    let history = mcp.call("page_history", json!({ "page": PLAN_PATH }));
    history.expect_read();
    let list = versions(&history);
    assert_eq!(
        list[0],
        (edited.rev(), "agent".to_string(), "current".to_string())
    );
    assert!(list.iter().any(|(r, _, _)| r == R1_HASH));

    let diff = mcp.call("page_diff", json!({ "page": PLAN_PATH, "from": R1_HASH }));
    diff.expect_read();
    assert!(diff.get("/hunks/0/lines").as_array().map_or(0, Vec::len) > 0);
    let by_cli = v.cli().run(&["page", "diff", PLAN_PATH, "--from", R1_HASH]);
    assert_eq!(
        by_cli.get("/hunks"),
        diff.get("/hunks"),
        "one reply for both doors"
    );

    let restored = mcp.call(
        "restore_page",
        json!({ "page": PLAN_PATH, "revision": R1_HASH }),
    );
    restored.expect("applied", None);
    assert_eq!(v.read_text(PLAN_PATH), R1);
    assert_eq!(
        mcp.call("page_diff", json!({ "page": PLAN_PATH, "from": R1_HASH }))
            .get("/identical"),
        &Value::Bool(true)
    );
    let bad = mcp.call(
        "restore_page",
        json!({ "page": PLAN_PATH, "revision": "xyz" }),
    );
    bad.expect_error("invalid");
    assert_eq!(bad.is_error, Some(true));
    mcp.shutdown();
}

#[test]
fn reading_a_stored_revision_takes_properties_tags_and_extra_from_that_version() {
    let database = "---\nid: jobsdb\nkind: database\ndatabase:\n  properties:\n    - {id: status, name: Status, type: select, options: [{id: pending, name: Pending, color: gray}, {id: approved, name: Approved, color: green}]}\n  views: []\n---\n";
    let row = "Jobs/Acme.md";
    let first = "---\nid: acme\nStatus: Pending\nCustom: first\ntags:\n  - old\n---\nOld body with #oldinline.\n";
    let second = "---\nid: acme\nStatus: Approved\nCustom: second\ntags:\n  - new\n---\nNew body with #newinline.\n";
    let v = TestVault::with_files(
        "stored-version-frontmatter",
        &[("Jobs.md", database.as_bytes()), (row, first.as_bytes())],
    );
    let cli = v.cli();
    let current = cli.read(row);
    current.expect_read();
    let r1 = current.rev();

    v.write(row, second.as_bytes());
    let updated = cli.read(row);
    updated.expect_read();
    assert_eq!(
        updated.get("/properties/Status"),
        &json!("Approved"),
        "{}",
        updated.describe()
    );

    let old = cli.read_revision(row, &r1);
    old.expect_read();
    assert_eq!(old.get("/current"), &json!(false), "{}", old.describe());
    assert_eq!(
        old.get("/properties/Status"),
        &json!("Pending"),
        "{}",
        old.describe()
    );
    assert_eq!(
        old.get("/tags"),
        &json!(["old", "oldinline"]),
        "{}",
        old.describe()
    );
    assert_eq!(
        old.get("/extra"),
        &json!({ "Custom": "first" }),
        "{}",
        old.describe()
    );

    let mut mcp = v.mcp("agent");
    let by_mcp = mcp.call("read_page", json!({ "page": row, "revision": r1 }));
    by_mcp.expect_read();
    assert_eq!(by_mcp.json, old.json, "one reply for both doors");
    mcp.shutdown();
}
