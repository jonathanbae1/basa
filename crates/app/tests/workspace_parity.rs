//! The words and the reach of the CLI and MCP beside the app: `--workspace` and the older
//! `--vault`, meetings, the trash, Favorites and workspace folders, new databases and My tasks,
//! through the real binaries.

mod support;

use serde_json::{Value, json};
use std::process::{Command, Stdio};
use support::{Cli, McpClient, TestVault};

/// Runs `basa` with exactly these words: no `--vault` is added.
fn basa(state: &std::path::Path, words: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_basa"))
        .args(words)
        .env("BASA_STATE_DIR", state)
        .stdin(Stdio::null())
        .output()
        .expect("run basa");
    (
        out.status.code().expect("exit code"),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn reply(state: &std::path::Path, words: &[&str]) -> (i32, Value) {
    let (code, out, err) = basa(state, words);
    let json = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{words:?}: {e}: {out}{err}"));
    (code, json)
}

/// The same read through both doors, which must agree.
fn both(cli: &Cli, mcp: &mut McpClient, words: &[&str], tool: &str, args: Value) -> Value {
    let cli = cli.run(words);
    let mcp = mcp.call(tool, args);
    cli.expect_read();
    mcp.expect_read();
    assert_eq!(cli.json, mcp.json, "{tool}: CLI and MCP disagree");
    cli.json
}

fn titles(list: &Value, key: &str) -> Vec<String> {
    list[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["title"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn workspace_is_the_documented_spelling_and_vault_still_works() {
    let v = TestVault::with_files("spelling", &[("Plan.md", b"---\nid: plan\n---\nText.\n")]);
    let dir = v.vault.to_str().unwrap();
    let (code, new) = reply(&v.state, &["page", "list", "--workspace", dir]);
    assert_eq!(code, 0, "{new}");
    assert_eq!(titles(&new, "pages"), ["Plan"]);
    assert_eq!(reply(&v.state, &["page", "list", "--vault", dir]).1, new);

    let (code, twice) = reply(
        &v.state,
        &["page", "list", "--vault", dir, "--workspace", dir],
    );
    assert_eq!((code, &twice["code"]), (2, &json!("invalid")), "{twice}");
    assert_eq!(twice["message"], "--workspace was given twice");

    let (code, none) = reply(&v.state, &["page", "list"]);
    assert_eq!(code, 2, "{none}");
    assert!(
        none["message"].as_str().unwrap().contains("--workspace"),
        "{none}"
    );
    assert!(
        none["hint"].as_str().unwrap().contains("--workspace"),
        "{none}"
    );

    let (code, missing) = reply(
        &v.state,
        &["page", "list", "--workspace", &format!("{dir}-missing")],
    );
    assert_eq!(code, 4, "{missing}");
    assert!(
        missing["message"].as_str().unwrap().contains("workspace"),
        "{missing}"
    );

    for command in ["check", "changes", "conflicts"] {
        let (code, new) = reply(&v.state, &["workspace", command, "--workspace", dir]);
        assert_eq!(code, 0, "{command}: {new}");
        assert_eq!(
            reply(&v.state, &["vault", command, "--vault", dir]),
            (0, new),
            "{command}"
        );
        assert_eq!(
            basa(&v.state, &["help", "vault", command]).1,
            basa(&v.state, &["help", "workspace", command]).1,
            "{command}"
        );
    }
    let help = basa(&v.state, &["help", "workspace", "check"]).1;
    assert!(
        help.contains("basa workspace check --workspace <dir>"),
        "{help}"
    );
}

#[test]
fn the_mcp_server_starts_with_workspace_and_names_it_when_it_is_missing() {
    let v = TestVault::empty("spelling-mcp");
    let dir = v.vault.to_str().unwrap();
    // Standard input is closed, so a server that starts ends at once with code 0.
    let (code, _, err) = basa(&v.state, &["mcp", "--workspace", dir]);
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = basa(&v.state, &["mcp"]);
    assert_eq!(code, 2);
    assert!(err.contains("--workspace <dir> is required"), "{err}");
}

const MEETING: &str = "## Summary\n\nThe beta starts in January.\n\n## Actions\n\n\
- [ ] Sarah: write the invitation\n- [x] Book the room\n\n\
<details>\n<summary>Transcript</summary>\n\n**0:00** We start in January.\n\n\
**41:05 Sarah** The pangolin budget is agreed.\n\n</details>\n";

#[test]
fn meetings_are_listed_searched_read_filed_and_trashed() {
    let recorded = format!("---\nid: recorded\nmeetingStartedMs: 1800000000000\n---\n{MEETING}");
    let renamed = format!("---\nid: renamed\n---\n{MEETING}");
    let v = TestVault::with_files(
        "meetings",
        &[
            ("Beta kickoff.md", recorded.as_bytes()),
            ("Meeting 2026-12-02 09:30.md", renamed.as_bytes()),
            (
                "Meeting 2026-12-03 09:30.md",
                b"---\nid: not-one\n---\nOnly the title says meeting. pangolin\n",
            ),
            ("Projects.md", b"---\nid: projects\n---\nProjects.\n"),
        ],
    );
    let cli = v.cli_as("agent");
    let mut mcp = v.mcp("agent");

    let list = both(
        &cli,
        &mut mcp,
        &["page", "list", "--show", "meetings"],
        "list_pages",
        json!({ "show": "meetings" }),
    );
    assert_eq!(
        titles(&list, "pages"),
        ["Beta kickoff", "Meeting 2026-12-02 09:30"],
        "{list}"
    );
    let first = &list["pages"][0];
    assert_eq!(first["length"], "41:05");
    assert_eq!(
        (&first["actions"], &first["open_actions"]),
        (&json!(2), &json!(1))
    );
    assert!(
        first["started"].as_str().unwrap().starts_with("2027-01-"),
        "{first}"
    );
    assert_eq!(list["pages"][1]["started"], "2026-12-02 09:30");

    // A score depends on how old the page is at the time of the call, so the doors are compared by
    // what they found.
    let found = cli.run(&["search", "pangolin", "--meetings", "true"]).json;
    let over_mcp = mcp.call(
        "search_pages",
        json!({ "query": "pangolin", "meetings": true }),
    );
    let mut hits = titles(&found, "results");
    assert_eq!(titles(&over_mcp.json, "results"), hits);
    hits.sort();
    assert_eq!(
        hits,
        ["Beta kickoff", "Meeting 2026-12-02 09:30"],
        "{found}"
    );
    let all = cli.run(&["search", "pangolin"]);
    assert_eq!(all.get("/results").as_array().unwrap().len(), 3);

    let read = cli.read("recorded");
    read.expect_read();
    for part in ["## Summary", "## Actions", "pangolin budget"] {
        assert!(read.str("content").unwrap().contains(part), "{part}");
    }

    // A moved meeting is still one, and parent narrows the list to where it went.
    // Over MCP, so that the server that is asked next has made the change itself.
    mcp.call(
        "move_page",
        json!({ "page": "recorded", "base_revision": read.rev(), "parent": "projects" }),
    )
    .expect("applied", None);
    let under = both(
        &cli,
        &mut mcp,
        &["page", "list", "--show", "meetings", "--parent", "projects"],
        "list_pages",
        json!({ "show": "meetings", "parent": "projects" }),
    );
    assert_eq!(titles(&under, "pages"), ["Beta kickoff"], "{under}");

    // Trashing takes it out of the meetings and into the trash, from which it comes back.
    let base = cli.read("recorded").rev();
    mcp.call(
        "trash_page",
        json!({ "page": "recorded", "base_revision": base }),
    )
    .expect("applied", None);
    let list = cli.run(&["page", "list", "--show", "meetings"]);
    assert_eq!(titles(&list.json, "pages"), ["Meeting 2026-12-02 09:30"]);
    let trash = both(
        &cli,
        &mut mcp,
        &["page", "list", "--show", "trash"],
        "list_pages",
        json!({ "show": "trash" }),
    );
    assert_eq!(titles(&trash, "pages"), ["Beta kickoff"], "{trash}");
    assert!(trash["pages"][0]["trashed_at"].as_f64().unwrap() > 0.0);
    mcp.call("untrash_page", json!({ "page": "recorded" }))
        .expect("applied", None);
    let trash = cli.run(&["page", "list", "--show", "trash"]);
    assert_eq!(trash.get("/total"), 0);

    for show in ["trash", "favorites"] {
        let refused = cli.run(&["page", "list", "--show", show, "--parent", "projects"]);
        refused.expect_error("invalid");
        assert_eq!(refused.get("/detail/argument"), "parent");
    }
    cli.run(&["page", "list", "--show", "archive"])
        .expect_error("invalid");
}

#[test]
fn meetings_of_the_same_minute_are_ordered_by_the_recorded_instant() {
    let page = |id: &str, ms: u64| format!("---\nid: {id}\nmeetingStartedMs: {ms}\n---\n{MEETING}");
    // The earlier recording has the id that would come first in a tie.
    let earlier = page("aaa", 1_800_000_000_000);
    let later = page("bbb", 1_800_000_030_000);
    let v = TestVault::with_files(
        "meeting-order",
        &[
            ("Earlier.md", earlier.as_bytes()),
            ("Later.md", later.as_bytes()),
        ],
    );
    let list = v.cli().run(&["page", "list", "--show", "meetings"]).json;
    assert_eq!(titles(&list, "pages"), ["Later", "Earlier"], "{list}");
    assert_eq!(list["pages"][0]["started"], list["pages"][1]["started"]);
}

#[test]
fn a_page_becomes_a_workspace_folder_and_a_favorite() {
    let v = TestVault::with_files("folder", &[("Work.md", b"---\nid: work\n---\nNotes.\n")]);
    let cli = v.cli_as("agent");
    let mut mcp = v.mcp("agent");
    let base = cli.read("work").rev();
    let on = mcp.call(
        "update_page_settings",
        json!({ "page": "work", "base_revision": base, "folder": true, "favorite": true }),
    );
    on.expect("applied", None);
    let list = both(
        &cli,
        &mut mcp,
        &["page", "list", "--show", "favorites"],
        "list_pages",
        json!({ "show": "favorites" }),
    );
    assert_eq!(titles(&list, "pages"), ["Work"]);
    assert_eq!(list["pages"][0]["folder"], true);
    assert_eq!(list["pages"][0]["favorite"], true);

    cli.run(&[
        "page",
        "settings",
        "work",
        "--base-revision",
        &on.rev(),
        "--folder",
        "false",
    ])
    .expect("applied", None);
    let list = cli.run(&["page", "list"]);
    assert!(list.get("/pages/0/folder").is_null(), "{}", list.describe());

    let refused = cli.run(&[
        "page",
        "settings",
        "work",
        "--base-revision",
        &base,
        "--folder",
        "maybe",
    ]);
    assert_eq!(refused.code(), Some("invalid"), "{}", refused.describe());
}

#[test]
fn a_database_is_made_only_by_a_writer_the_person_granted() {
    let v = TestVault::with_files("database", &[("Home.md", b"---\nid: home\n---\nHome.\n")]);
    let plain = v.cli_as("plain");
    let refused = plain.run(&["page", "create", "--title", "Tracker", "--kind", "database"]);
    refused.expect("rejected", Some("invalid"));
    assert_eq!(refused.reason(), Some("schema_not_granted"));
    assert_eq!(plain.run(&["page", "list"]).get("/total"), 1);

    let mut mcp = v.mcp_granted("builder");
    let cli = v.cli_as("builder");
    let made = mcp.call(
        "create_page",
        json!({ "title": "Tracker", "kind": "database" }),
    );
    made.expect("applied", None);
    let database = made.str("id").unwrap().to_owned();
    let schema = mcp.call("describe_database", json!({ "database": database }));
    schema.expect_read();
    assert_eq!(
        schema.get("/views/0/name"),
        "Table",
        "{}",
        schema.describe()
    );
    assert_eq!(schema.get("/properties"), &json!([]));

    cli.run_write(&[
        "db",
        "add-property",
        &database,
        "--base-revision",
        &made.rev(),
        "--name",
        "Status",
        "--type",
        "text",
    ])
    .expect("applied", None);
    let row = cli.run_write(&[
        "db",
        "create-row",
        &database,
        "--title",
        "Acme",
        "--properties",
        r#"{"Status":"Applied"}"#,
    ]);
    row.expect("applied", None);

    let nested = cli.run_write(&[
        "page", "create", "--title", "Inner", "--parent", &database, "--kind", "database",
    ]);
    nested.expect("rejected", Some("invalid"));
    assert_eq!(nested.reason(), Some("database_row"));
}

#[test]
fn personal_tasks_carry_lists_priorities_reminders_and_repeats() {
    let v = TestVault::empty("tasks-settings");
    let cli = v.cli_as("agent");
    let mut mcp = v.mcp("agent");
    let made = mcp.call(
        "create_personal_task",
        json!({
            "title": "Call the venue", "due": "2026-12-24", "list": "Offsite",
            "priority": "high", "tags": ["#phone"], "remind": "2026-12-24 09:00",
            "repeat": "weekly"
        }),
    );
    made.expect("applied", None);
    let list = both(
        &cli,
        &mut mcp,
        &["personal-tasks"],
        "list_personal_tasks",
        json!({}),
    );
    assert_eq!(list["lists"], json!(["Offsite"]));
    let task = &list["tasks"][0];
    for (key, value) in [
        ("list", json!("Offsite")),
        ("priority", json!("high")),
        ("tags", json!(["phone"])),
        ("remind", json!("2026-12-24 09:00")),
        ("repeat", json!("weekly")),
    ] {
        assert_eq!(task[key], value, "{key}: {list}");
    }

    let id = task["id"].as_str().unwrap().to_owned();
    let base = task["revision"].as_str().unwrap().to_owned();
    // The name of an existing list is matched whatever its case; no second list appears.
    let changed = cli.run(&[
        "personal-task",
        "update",
        &id,
        "--base-revision",
        &base,
        "--list",
        "offsite",
        "--priority",
        "none",
        "--remind",
        "",
        "--repeat",
        "none",
        "--tag",
        "",
    ]);
    changed.expect("applied", None);
    let list = cli.run(&["personal-tasks"]);
    assert_eq!(list.get("/lists"), &json!(["Offsite"]));
    assert_eq!(list.get("/tasks/0/list"), "Offsite");
    for key in ["priority", "remind", "repeat", "tags"] {
        assert!(
            list.get(&format!("/tasks/0/{key}")).is_null(),
            "{key}: {}",
            list.describe()
        );
    }

    let now = changed.rev();
    let remind = cli.run(&[
        "personal-task",
        "update",
        &id,
        "--base-revision",
        &now,
        "--remind",
        "tomorrow 9am",
    ]);
    remind.expect("rejected", Some("invalid"));
    assert_eq!(remind.reason(), Some("invalid_time"));
    let priority = cli.run(&[
        "personal-task",
        "create",
        "--title",
        "x",
        "--priority",
        "urgent",
    ]);
    priority.expect_error("invalid");
    let nothing = cli.run(&["personal-task", "update", &id, "--base-revision", &now]);
    nothing.expect("rejected", Some("invalid"));
    let stale = cli.run(&[
        "personal-task",
        "update",
        &id,
        "--base-revision",
        &base,
        "--list",
        "Home",
    ]);
    stale.expect("rejected", Some("conflict"));
    assert_eq!(
        cli.run(&["personal-tasks"]).get("/lists"),
        &json!(["Offsite"])
    );
}

#[test]
fn a_task_setting_the_apps_could_not_keep_is_refused_and_nothing_is_written() {
    let v = TestVault::empty("tasks-bounds");
    let cli = v.cli_as("agent");
    let mut mcp = v.mcp("agent");
    let long_list = "l".repeat(201);
    let long_tag = "t".repeat(101);
    let many: Vec<String> = (0..51).map(|n| format!("t{n}")).collect();
    for (argument, value, reason) in [
        ("list", json!(long_list), "bad_list"),
        ("tags", json!(["New York"]), "bad_tag"),
        ("tags", json!(["one,two"]), "bad_tag"),
        ("tags", json!([long_tag]), "bad_tag"),
        ("tags", json!(many), "bad_tag"),
    ] {
        let mut arguments = json!({ "title": "Trip" });
        arguments[argument] = value;
        let refused = mcp.call("create_personal_task", arguments);
        refused.expect("rejected", Some("invalid"));
        assert_eq!(refused.reason(), Some(reason), "{}", refused.describe());
        assert_eq!(refused.get("/detail/argument"), argument);
    }
    assert_eq!(cli.run(&["personal-tasks"]).get("/total"), 0);

    let made = mcp.call(
        "create_personal_task",
        json!({ "title": "Trip", "tags": &many[..50], "list": &long_list[..200] }),
    );
    made.expect("applied", None);
    let id = made.str("id").unwrap().to_owned();
    let base = made.rev();
    let refused = cli.run(&[
        "personal-task",
        "update",
        &id,
        "--base-revision",
        &base,
        "--tag",
        "New York",
    ]);
    refused.expect("rejected", Some("invalid"));
    let list = cli.run(&["personal-tasks"]);
    assert_eq!(list.get("/tasks/0/revision"), base.as_str());
}

#[test]
fn the_skill_is_printed_installed_and_an_edited_copy_kept() {
    let v = TestVault::empty("skill");
    let (code, text, _) = basa(&v.state, &["skill", "print"]);
    assert_eq!(code, 0);
    assert!(text.starts_with("---\nname: basa\n"), "{text}");

    let skills = v.scratch().join("skills");
    let to = skills.to_str().unwrap();
    let install = |extra: &[&str]| {
        let mut words = vec!["skill", "install", "--to", to];
        words.extend_from_slice(extra);
        reply(&v.state, &words)
    };
    let (code, first) = install(&[]);
    assert_eq!(
        (code, &first["result"]),
        (0, &json!("installed")),
        "{first}"
    );
    let file = skills.join("basa/SKILL.md");
    assert_eq!(first["path"], file.display().to_string());
    assert_eq!(install(&[]).1["result"], "unchanged");
    std::fs::write(&file, "my own words").unwrap();
    let (code, kept) = install(&[]);
    assert_eq!((code, &kept["result"]), (0, &json!("kept")), "{kept}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "my own words");
    assert_eq!(install(&["--force"]).1["result"], "updated");

    for bad in [
        &["skill"][..],
        &["skill", "install", "--to"],
        &["skill", "remove"],
    ] {
        let (code, refused) = reply(&v.state, bad);
        assert_eq!(
            (code, &refused["code"]),
            (2, &json!("invalid")),
            "{refused}"
        );
    }
}
