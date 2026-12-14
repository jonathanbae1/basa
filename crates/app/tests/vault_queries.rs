//! Vault-wide queries through the real CLI and stdio MCP binaries (AGENT-API 4.22–4.24).

mod support;

use basa_core::links::backlinks_to;
use basa_vault::base_store::state_dir_for;
use basa_vault::journal::{unix_ms, utc_date};
use basa_vault::session::{OpenOptions, Vault};
use serde_json::{Value, json};
use std::fs;
use support::{Cli, McpClient, Reply, TestVault, fixture};

const DAY_MS: u64 = 86_400_000;

fn read_both(cli: &Cli, mcp: &mut McpClient, words: &[&str], tool: &str, args: Value) -> Value {
    let cli = cli.run(words);
    let mcp = mcp.call(tool, args);
    cli.expect_read();
    mcp.expect_read();
    assert_eq!(cli.json, mcp.json, "{tool}: CLI and MCP disagree");
    cli.json
}

fn changes(cli: &Cli, mcp: &mut McpClient, flags: &[&str], args: Value) -> Value {
    let mut words = vec!["vault", "changes"];
    words.extend_from_slice(flags);
    read_both(cli, mcp, &words, "changes_since", args)
}

fn append(vault: &TestVault, writer: &str, path: &str, text: &str) -> Reply {
    let cli = vault.cli_as(writer);
    let base = cli.read(path).expect_read().rev();
    let write = cli.append(path, &base, text);
    write.expect("applied", None);
    write
}

#[test]
fn changes_are_ordered_filtered_and_paginated_and_exclude_direct_writes() {
    let paths = [
        "Projects/Plan.md",
        "Projects-Archive/Plan.md",
        "Projects/Sub/Leaf.md",
    ];
    let ids = ["current-plan", "old-plan", "leaf"];
    let people = ["writer-a", "writer-b", "writer-a"];
    let v = TestVault::empty("queries-journal");
    for (path, id) in paths.into_iter().zip(ids) {
        v.write(
            path,
            format!("---\nid: {id}\n---\nOriginal text.\n").as_bytes(),
        );
    }
    let cli = v.cli();
    let mut mcp = v.mcp("query-reader");
    let empty = changes(&cli, &mut mcp, &[], json!({}));
    assert_eq!(empty["changes"], json!([]));
    let start = empty["next_cursor"].as_str().unwrap();
    let writes: Vec<_> = paths
        .into_iter()
        .zip(people)
        .map(|(path, writer)| append(&v, writer, path, "Coordinated edit."))
        .collect();
    // The direct overwrite even changes the stored id. The old journal entry still names the original page.
    fs::write(
        v.path(paths[0]),
        "---\nid: not-the-original\n---\nDirect edit.\n",
    )
    .unwrap();
    let all = changes(&cli, &mut mcp, &[], json!({}));
    let entries = all["changes"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    for (i, entry) in entries.iter().enumerate() {
        assert_eq!(entry["path"], paths[i]);
        assert_eq!(entry["page_id"], ids[i]);
        assert_eq!(entry["writer"], people[i]);
        assert_eq!(entry["outcome"], "applied");
        assert_eq!(entry["revision"], writes[i].rev());
        assert!(entry["time_ms"].as_u64().unwrap() > 0);
        if i > 0 {
            assert!(
                entry["time_ms"].as_u64().unwrap() >= entries[i - 1]["time_ms"].as_u64().unwrap()
            );
        }
    }
    let by_folder = changes(
        &cli,
        &mut mcp,
        &["--folder", "Projects/"],
        json!({"folder": "Projects/"}),
    );
    assert_eq!(by_folder["changes"], json!([entries[0], entries[2]]));
    let by_writer = changes(
        &cli,
        &mut mcp,
        &["--by-writer", "writer-b"],
        json!({"writer": "writer-b"}),
    );
    assert_eq!(by_writer["changes"], json!([entries[1]]));

    let mut cursor = start.to_owned();
    for entry in entries {
        let page = changes(
            &cli,
            &mut mcp,
            &["--cursor", &cursor, "--limit", "1"],
            json!({"cursor": cursor, "limit": 1}),
        );
        assert_eq!(page["changes"], json!([entry]));
        cursor = page["next_cursor"].as_str().unwrap().to_owned();
    }
    let caught_up = changes(
        &cli,
        &mut mcp,
        &["--cursor", &cursor],
        json!({"cursor": cursor}),
    );
    assert_eq!(caught_up["changes"], json!([]));
    assert_eq!(caught_up["next_cursor"], cursor);

    let filtered_first = changes(
        &cli,
        &mut mcp,
        &["--by-writer", "writer-a", "--limit", "1"],
        json!({"writer": "writer-a", "limit": 1}),
    );
    let cursor = filtered_first["next_cursor"].as_str().unwrap();
    let filtered_next = changes(
        &cli,
        &mut mcp,
        &[
            "--by-writer",
            "writer-a",
            "--cursor",
            cursor,
            "--limit",
            "1",
        ],
        json!({"writer": "writer-a", "cursor": cursor, "limit": 1}),
    );
    assert_eq!(filtered_first["changes"], json!([entries[0]]));
    assert_eq!(filtered_next["changes"], json!([entries[2]]));

    let expired = format!("v1:{}:1", unix_ms() / DAY_MS - 8);
    let cli = cli.run(&["vault", "changes", "--cursor", &expired]);
    let mcp = mcp.call("changes_since", json!({"cursor": expired}));
    for reply in [&cli, &mcp] {
        reply.expect("rejected", Some("invalid"));
        assert_eq!(reply.reason(), Some("cursor_expired"));
        assert!(reply.str("hint").unwrap().contains("without a cursor"));
    }
    assert_eq!(cli.json, mcp.json);
}

#[test]
fn journal_cursor_keeps_its_position_across_same_millisecond_commits_and_rotation() {
    let v = TestVault::with_files(
        "queries-journal-rotation",
        &[
            ("Plan.md", b"---\nid: plan\n---\nPlan.\n"),
            ("Next.md", b"---\nid: next\n---\nNext.\n"),
        ],
    );
    let first = append(&v, "writer-a", "Plan.md", "First.");
    let second = append(&v, "writer-a", "Plan.md", "Second.");
    let journal = state_dir_for(&v.vault, Some(&v.state))
        .unwrap()
        .join("journal");
    let now = unix_ms();
    let yesterday = now - DAY_MS;
    let mut lines = String::new();
    let mut segments: Vec<_> = fs::read_dir(&journal)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    segments.sort();
    // Put the two real writes in yesterday's segment, all with the exact same timestamp.
    for file in segments {
        for line in fs::read_to_string(&file).unwrap().lines() {
            let mut row: Value = serde_json::from_str(line).unwrap();
            row["t"] = json!(yesterday);
            lines.push_str(&row.to_string());
            lines.push('\n');
        }
        fs::remove_file(file).unwrap();
    }
    fs::write(
        journal.join(format!("{}.jsonl", utc_date(yesterday))),
        &lines,
    )
    .unwrap();
    let first_commit = lines
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|line| line["phase"] == "commit")
        .unwrap();
    let older_time = now - 3 * DAY_MS;
    let mut older_commit = first_commit;
    older_commit["t"] = json!(older_time);
    older_commit["path"] = json!("Older.md");
    let older = journal.join(format!("{}.jsonl", utc_date(older_time)));
    fs::write(&older, format!("{older_commit}\n")).unwrap();

    let cli = v.cli();
    let mut mcp = v.mcp("query-reader");
    let page = changes(&cli, &mut mcp, &["--limit", "2"], json!({"limit": 2}));
    assert_eq!(page["changes"][0]["path"], "Older.md");
    assert_eq!(page["changes"][1]["path"], "Plan.md");
    assert_eq!(page["changes"][1]["revision"], first.rev());
    let cursor = page["next_cursor"].as_str().unwrap();

    fs::remove_file(older).unwrap(); // Model pruning before resuming in yesterday's segment.
    let third = append(&v, "writer-b", "Next.md", "Third."); // Opens a new segment today.
    let resumed = changes(
        &cli,
        &mut mcp,
        &["--cursor", cursor],
        json!({"cursor": cursor}),
    );
    let rows = resumed["changes"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["path"], "Plan.md");
    assert_eq!(rows[0]["revision"], second.rev());
    assert_eq!(rows[0]["time_ms"], yesterday);
    assert_eq!(rows[1]["path"], "Next.md");
    assert_eq!(rows[1]["revision"], third.rev());
}

fn addressed_block(cli: &Cli, item: &Value) -> Value {
    let page = cli.read_blocks(item["path"].as_str().unwrap());
    page.expect_read();
    let mut matches = page.json["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|block| block["address"] == item["address"]);
    let block = matches
        .next()
        .unwrap_or_else(|| panic!("address did not resolve: {item}"));
    assert!(matches.next().is_none(), "ambiguous address: {item}");
    assert_eq!(block["block_id"], item["block_id"]);
    assert_eq!(&page.json["id"], item.get("page_id").unwrap_or(&item["id"]));
    assert_eq!(page.json["title"], item["title"]);
    block.clone()
}

#[test]
fn backlinks_match_core_and_point_at_the_linking_blocks() {
    let v = TestVault::from_dir("queries-backlinks", &fixture("vaults/index-known/input"));
    let mut beacon = v.read_text("Beacon.md");
    beacon.push_str("\n\n## Links\n\n- Nested passage with [[Atlas]].\n\n^nested-links\n");
    v.write("Beacon.md", beacon.as_bytes());
    let vault = Vault::open(
        &v.vault,
        OpenOptions {
            state_root: Some(v.state.clone()),
        },
    )
    .unwrap();
    let state = &vault.index().state;
    let atlas = state
        .pages
        .values()
        .find(|meta| meta.path == "Atlas.md")
        .unwrap();
    let expected: Vec<_> = backlinks_to(state, &atlas.id)
        .into_iter()
        .flat_map(|b| {
            b.contexts
                .into_iter()
                .map(move |snippet| (&b.source.path, snippet))
        })
        .collect();
    assert_eq!(expected.len(), 4);
    let cli = v.cli();
    let mut mcp = v.mcp("query-reader");
    let reply = read_both(
        &cli,
        &mut mcp,
        &["page", "backlinks", "Atlas.md"],
        "backlinks",
        json!({"page": "Atlas.md"}),
    );
    let entries = reply["backlinks"].as_array().unwrap();
    assert_eq!(entries.len(), expected.len());
    for (entry, (path, snippet)) in entries.iter().zip(expected) {
        assert_eq!(entry["path"], *path);
        assert_eq!(entry["snippet"], snippet);
        let block = addressed_block(&cli, entry);
        assert!(block["markdown"].as_str().unwrap().contains("[[Atlas]]"));
        if snippet.starts_with("Nested passage") {
            assert_eq!(entry["block_id"], "nested-links");
            assert_eq!(
                entry["address"],
                json!({"heading_path": ["Links"], "index": 0})
            );
        }
    }
}

fn tasks(
    cli: &Cli,
    mcp: &mut McpClient,
    flags: &[&str],
    args: Value,
    expected: &[&str],
    total: usize,
) -> Value {
    let mut words = vec!["tasks"];
    words.extend_from_slice(flags);
    let reply = read_both(cli, mcp, &words, "list_tasks", args);
    let labels: Vec<_> = reply["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["text"].as_str().unwrap())
        .collect();
    assert_eq!(labels, expected);
    assert_eq!(reply["total"], total);
    reply
}

#[test]
fn tasks_filter_by_status_due_date_tag_and_subtree_and_locate_nested_items() {
    let v = TestVault::with_files("queries-tasks", &[
        ("Elsewhere.md", "---\nid: elsewhere\n---\n- [ ] Outside #focus 📅 2026-12-04\n".as_bytes()),
        ("Projects.md", concat!("---\nid: projects\n---\n## Week\n\n- [ ] Overdue #Focus 📅 2026-12-01\n",
            "  - [ ] Nested #review 📅 2026-12-08\n- [x] Done early #Focus 📅 2026-12-02\n",
            "- [ ] Undated\n\n^checklist\n").as_bytes()),
        ("Projects/Child.md", "---\nid: child\ntags: [focus, inherited]\n---\n- [ ] Due today 📅 2026-12-05\n- [ ] Too late 📅 2026-12-12\n".as_bytes()),
        ("Projects/Hidden.md", "---\nid: hidden\nhideTasks: true\n---\n- [ ] Hidden #focus 📅 2026-12-01\n".as_bytes()),
    ]);
    let cli = v.cli();
    let mut mcp = v.mcp("query-reader");
    let open = [
        "Outside #focus",
        "Overdue #Focus",
        "Nested #review",
        "Undated",
        "Due today",
        "Too late",
    ];
    tasks(&cli, &mut mcp, &[], json!({}), &open, 6);
    tasks(
        &cli,
        &mut mcp,
        &["--status", "done"],
        json!({"status":"done"}),
        &["Done early #Focus"],
        1,
    );
    let all = tasks(
        &cli,
        &mut mcp,
        &["--status", "all"],
        json!({"status":"all"}),
        &[
            "Outside #focus",
            "Overdue #Focus",
            "Nested #review",
            "Done early #Focus",
            "Undated",
            "Due today",
            "Too late",
        ],
        7,
    );
    tasks(
        &cli,
        &mut mcp,
        &["--overdue", "true", "--date", "2026-12-05"],
        json!({"overdue":true,"date":"2026-12-05"}),
        &open[..2],
        2,
    );
    tasks(
        &cli,
        &mut mcp,
        &["--tag", "#FOCUS"],
        json!({"tag":"#FOCUS"}),
        &[open[0], open[1], open[4], open[5]],
        4,
    );
    tasks(
        &cli,
        &mut mcp,
        &["--parent", "Projects.md"],
        json!({"parent":"Projects.md"}),
        &open[1..],
        5,
    );
    tasks(
        &cli,
        &mut mcp,
        &["--due-after", "2026-12-04", "--due-before", "2026-12-08"],
        json!({"due_after":"2026-12-04","due_before":"2026-12-08"}),
        &[open[4]],
        1,
    );
    tasks(
        &cli,
        &mut mcp,
        &["--offset", "2", "--limit", "2"],
        json!({"offset":2,"limit":2}),
        &open[2..4],
        6,
    );

    let rows = all["tasks"].as_array().unwrap();
    assert_eq!(
        rows[1],
        json!({
            "page_id": "projects", "path": "Projects.md", "title": "Projects", "block_id": "checklist",
            "index": 0, "revision": cli.read("Projects.md").expect_read().rev(),
            "address": {"heading_path": ["Week"], "index": 0}, "item_path": [0], "item_index": 0,
            "text": "Overdue #Focus", "tags": ["Focus"], "due": "2026-12-01", "done": false,
        })
    );
    assert_eq!(rows[2]["item_path"], json!([0, 1, 0]));
    assert_eq!(rows[2]["item_index"], 0);
    assert_eq!(rows[2]["address"], rows[1]["address"]);
    assert_eq!(rows[3]["item_path"], json!([1]));
    assert_eq!(rows[3]["item_index"], 1);
    assert_eq!(rows[3]["done"], true);
    assert!(rows[4].get("due").is_none());
    assert_eq!(rows[5]["tags"], json!(["focus", "inherited"]));
    for row in rows {
        let block = addressed_block(&cli, row);
        assert!(
            block["markdown"]
                .as_str()
                .unwrap()
                .contains(row["text"].as_str().unwrap())
        );
    }
    let cli = cli.run(&["tasks", "--due-before", "2026-02-30"]);
    let mcp = mcp.call("list_tasks", json!({"due_before": "2026-02-30"}));
    for reply in [&cli, &mcp] {
        reply.expect_error("invalid");
        assert_eq!(reply.reason(), Some("bad_date"));
        assert_eq!(reply.get("/detail/argument"), "due_before");
    }
}

#[test]
fn personal_task_moves_require_the_listed_id_and_exact_revision() {
    let task = basa_vault::personal::Todo {
        id: "call".into(),
        title: "전화".into(),
        notes: "private".into(),
        done: true,
        ..Default::default()
    };
    let path = "Basa Tasks/task-call.json";
    let bytes = serde_json::to_vec(&task).unwrap();
    let v = TestVault::with_files("personal", &[(path, &bytes)]);
    let cli = v.cli();
    let mut mcp = v.mcp("task-writer");
    let list = read_both(
        &cli,
        &mut mcp,
        &["personal-tasks"],
        "list_personal_tasks",
        json!({}),
    );
    let row = &list["tasks"][0];
    assert_eq!(row["id"], "call");
    assert!(row.get("notes").is_none());
    let base = row["revision"].as_str().unwrap();
    assert_eq!(base, v.hash(path));
    let moved = cli.run(&[
        "personal-task",
        "reschedule",
        "call",
        "--base-revision",
        base,
        "--due",
        "2026-12-16",
        "--time",
        "15:00",
    ]);
    moved.expect("applied", None);
    let clear = |id: &str, rev: &str| json!({"id":id,"base_revision":rev,"due":"clear"});
    mcp.call("reschedule_personal_task", clear("call", base))
        .expect("rejected", Some("conflict"));
    mcp.call("reschedule_personal_task", clear("../call", &moved.rev()))
        .expect("rejected", Some("invalid"));
    assert_eq!(v.hash(path), moved.rev());
    let list = cli.run(&["personal-tasks"]);
    assert_eq!(list.get("/tasks/0/time"), "15:00");
    assert_eq!(list.json["tasks"][0]["done"], false);
    mcp.call("reschedule_personal_task", clear("call", &moved.rev()))
        .expect("applied", None);
    let list = cli.run(&["personal-tasks"]);
    assert!(list.json["tasks"][0]["due"].is_null());
    assert!(list.json["tasks"][0]["time"].is_null());
}

#[test]
fn reschedule_uses_the_listed_page_index_and_rejects_stale_revisions() {
    let source = "---\nid: trip\n---\n+ [ ] Socks\n\n- [ ] Call 📅 2026-12-15 09:30\n";
    let v = TestVault::with_files("reschedule", &[("Trip.md", source.as_bytes())]);
    let cli = v.cli();
    let mut mcp = v.mcp("task-writer");
    let list = read_both(&cli, &mut mcp, &["tasks"], "list_tasks", json!({}));
    let row = &list["tasks"][0];
    assert_eq!(row["index"], 1);
    let rev = row["revision"].as_str().unwrap();
    let applied = cli.run(&[
        "task",
        "reschedule",
        "trip",
        "--index",
        "1",
        "--base-revision",
        rev,
        "--due",
        "2026-12-16",
    ]);
    applied.expect("applied", None);
    let request = |base: &str| json!({"page":"trip","index":1,"base_revision":base,"due":"2026-12-17","remind_at":"clear"});
    let stale = mcp.call("reschedule_task", request(rev));
    stale.expect("rejected", Some("conflict"));
    assert_eq!(v.hash("Trip.md"), applied.rev());
    let current = cli.run(&["tasks"]);
    assert_eq!(current.get("/tasks/0/remind_at"), "09:30");
    let next = mcp.call("reschedule_task", request(&applied.rev()));
    next.expect("applied", None);
    let list = cli.run(&["tasks"]);
    assert_eq!(list.get("/tasks/0/due"), "2026-12-17");
    assert!(list.json["tasks"][0].get("remind_at").is_none());
}

#[test]
fn list_tasks_reports_the_reminder_time_and_skips_checklist_items() {
    let v = TestVault::with_files(
        "queries-reminders",
        &[(
            "Trip.md",
            concat!(
                "---\nid: trip\n---\n",
                "- [ ] Call Meta 📅 2026-12-15 09:30 #work\n- [ ] Book 📅 2026-12-16\n\n",
                "+ [ ] Socks 📅 2026-12-15 08:00\n+ [x] Passport\n\n",
                "- [ ] Pay 📅 2026-12-17 9:00\n"
            )
            .as_bytes(),
        )],
    );
    let cli = v.cli();
    let mut mcp = v.mcp("query-reader");
    let reply = tasks(
        &cli,
        &mut mcp,
        &["--status", "all"],
        json!({"status":"all"}),
        &["Call Meta #work", "Book", "Pay 9:00"],
        3,
    );
    let rows = reply["tasks"].as_array().unwrap();
    assert_eq!(rows[0]["due"], "2026-12-15");
    assert_eq!(rows[0]["remind_at"], "09:30");
    assert_eq!(rows[1]["due"], "2026-12-16");
    assert!(rows[1].get("remind_at").is_none(), "{}", rows[1]);
    assert_eq!(rows[2]["due"], "2026-12-17");
    assert!(rows[2].get("remind_at").is_none(), "{}", rows[2]);
    // the to-do after the checklist is still addressed by its own list position
    assert_eq!(rows[2]["item_path"], json!([0]));
    for row in rows {
        let block = addressed_block(&cli, row);
        assert!(
            block["markdown"]
                .as_str()
                .unwrap()
                .contains(row["text"].as_str().unwrap().split(' ').next().unwrap())
        );
    }
    // the date filters compare the date alone
    tasks(
        &cli,
        &mut mcp,
        &["--due-before", "2026-12-16"],
        json!({"due_before":"2026-12-16"}),
        &["Call Meta #work"],
        1,
    );
    tasks(
        &cli,
        &mut mcp,
        &["--due-after", "2026-12-15", "--due-before", "2026-12-17"],
        json!({"due_after":"2026-12-15","due_before":"2026-12-17"}),
        &["Book"],
        1,
    );
}
