//! The operations of the app that agents have too (spec/AGENT-API.md 4.34 to 4.46), through the real command line:
//! each test asserts on the files of the vault, and on what is refused or left out.

mod support;

use serde_json::{Value, json};
use support::TestVault;

fn vault(label: &str, files: &[(&str, &str)]) -> TestVault {
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    TestVault::with_files(label, &files)
}

#[test]
fn a_duplicate_and_a_saved_template_copy_the_subpages_and_leave_the_page() {
    let page = "---\nid: plan\n---\nHello {{title}}.\n";
    let v = vault(
        "ops-copy",
        &[
            ("Plan.md", page),
            ("Plan/Week.md", "---\nid: week\n---\nWeek.\n"),
        ],
    );
    let cli = v.cli_as("claude");
    let copy = cli.run_write(&["page", "duplicate", "Plan.md"]);
    copy.expect("applied", None);
    let path = copy.str("path").unwrap();
    assert!(v.read_text(path).contains("Hello {{title}}."));
    assert_eq!(copy.get("/revisions").as_object().unwrap().len(), 2);
    assert_eq!(copy.revision().unwrap(), v.hash(path));

    // the vault has no Templates page yet: saving makes it
    let saved = cli.run_write(&["template", "save", "Plan.md"]);
    saved.expect("applied", None);
    let listed = cli.run(&["template", "list"]);
    assert_eq!(listed.get("/templates/0/id"), saved.get("/id"));
    let template = saved.str("path").unwrap();
    let made = cli.run_write(&["template", "apply", template, "--title", "Monday"]);
    made.expect("applied", None);
    assert!(
        v.read_text(made.str("path").unwrap())
            .contains("Hello Monday.")
    );
    let again = cli.run_write(&["template", "save", template]);
    again.expect("rejected", Some("invalid"));
    assert_eq!(again.reason(), Some("already_template"));
    assert_eq!(v.read_text("Plan.md"), page);
}

#[test]
fn page_settings_are_one_write_that_keeps_the_body_and_later_edits() {
    let v = vault(
        "ops-settings",
        &[("Plan.md", "---\nid: plan\nicon: \"📌\"\n---\nBody.\n")],
    );
    let cli = v.cli_as("claude");
    let base = v.hash("Plan.md");
    let set = cli.run_write(&[
        "page",
        "settings",
        "Plan.md",
        "--base-revision",
        &base,
        "--icon",
        "",
        "--cover",
        "attachments/a.png",
        "--favorite",
        "true",
        "--hide-tasks",
        "true",
    ]);
    set.expect("applied", None);
    let text = v.read_text("Plan.md");
    for key in ["cover:", "favorite:", "hideTasks: true"] {
        assert!(text.contains(key), "{key} missing from {text}");
    }
    assert!(
        !text.contains("icon:") && text.ends_with("---\nBody.\n"),
        "{text}"
    );

    let nothing = cli.run_write(&["page", "settings", "Plan.md", "--base-revision", &set.rev()]);
    nothing.expect_error("invalid");
    let web = cli.run_write(&[
        "page",
        "settings",
        "Plan.md",
        "--base-revision",
        &set.rev(),
        "--cover",
        "https://example.com/a.png",
    ]);
    web.expect("rejected", Some("invalid"));
    assert_eq!(v.read_text("Plan.md"), text);
}

#[test]
fn a_favorite_that_is_not_there_does_not_block_another() {
    let v = vault(
        "ops-favorites",
        &[
            ("Plan.md", "---\nid: plan\n---\nBody.\n"),
            ("Gone.md", "---\nid: gone\nfavorite: a0\n---\nBody.\n"),
        ],
    );
    let base = v.hash("Plan.md");
    // the server indexed the favorite before its file could no longer be read
    let mut mcp = v.mcp("claude");
    mcp.call("read_page", json!({ "page": "Gone.md" }))
        .expect_read();
    std::fs::remove_file(v.path("Gone.md")).unwrap();
    std::fs::create_dir(v.path("Gone.md")).unwrap();
    let set = mcp.call(
        "update_page_settings",
        json!({ "page": "Plan.md", "base_revision": base, "favorite": true, "icon": "📌" }),
    );
    set.expect("applied", None);
    assert!(v.read_text("Plan.md").contains("favorite:"));
}

#[test]
fn completing_a_task_changes_its_box_only_and_needs_the_listed_revision() {
    let v = vault(
        "ops-task",
        &[(
            "Day.md",
            "---\nid: day\n---\n- [ ] One\n- [ ] Two 📅 2026-12-01\n",
        )],
    );
    let cli = v.cli_as("claude");
    let task = cli.run(&["tasks"]).get("/tasks/1").clone();
    let (base, index) = (
        task["revision"].as_str().unwrap(),
        task["index"].to_string(),
    );
    let words = [
        "task",
        "complete",
        "Day.md",
        "--base-revision",
        base,
        "--index",
        &index,
    ];
    let done = cli.run_write(&words);
    done.expect("applied", None);
    assert_eq!(
        v.read_text("Day.md"),
        "---\nid: day\n---\n- [ ] One\n- [x] Two 📅 2026-12-01\n"
    );
    let stale = cli.run_write(&words);
    stale.expect("rejected", Some("conflict"));
    let rev = done.rev();
    let reopened = [
        &words[..4],
        &[rev.as_str()],
        &words[5..],
        &["--done", "false"],
    ]
    .concat();
    cli.run_write(&reopened).expect("applied", None);
    assert!(v.read_text("Day.md").contains("- [ ] Two"));
}

#[test]
fn a_personal_task_is_added_renamed_and_completed_on_its_own_revision() {
    let v = TestVault::empty("ops-personal");
    let cli = v.cli_as("claude");
    let made = cli.run_write(&[
        "personal-task",
        "create",
        "--title",
        " Call ",
        "--due",
        "2026-12-12",
        "--time",
        "15:00",
    ]);
    let id = made.str("id").unwrap();
    let file = format!("Basa Tasks/task-{id}.json");
    assert_eq!(made.rev(), v.hash(&file));
    assert_eq!(made.get("/title"), "Call");
    let listed = cli.run(&["personal-tasks"]);
    assert_eq!(listed.get("/tasks/0/revision"), &json!(made.rev()));

    // a task that repeats moves on instead of closing, as in the app, and its other fields are kept
    let mut stored: Value = serde_json::from_slice(&v.read_bytes(&file)).unwrap();
    stored["repeat"] = json!("daily");
    stored["notes"] = json!("Ask about parking");
    v.write(&file, &serde_json::to_vec(&stored).unwrap());
    let update = |base: &str, flag: &str, value: &str| {
        cli.run_write(&[
            "personal-task",
            "update",
            id,
            "--base-revision",
            base,
            flag,
            value,
        ])
    };
    let stale = update(&made.rev(), "--done", "true");
    assert_eq!(stale.get("/code"), "conflict");
    let moved = update(&v.hash(&file), "--done", "true");
    assert_eq!(moved.get("/done"), &json!(false));
    assert!(moved.str("due").unwrap() > "2026-12-12");
    let renamed = update(&moved.rev(), "--title", "Call back");
    assert_eq!(renamed.rev(), v.hash(&file));
    let stored: Value = serde_json::from_slice(&v.read_bytes(&file)).unwrap();
    assert_eq!(
        (&stored["title"], &stored["notes"]),
        (&json!("Call back"), &json!("Ask about parking"))
    );
    for time in ["24:00", "9:00", "12:60"] {
        let bad = cli.run_write(&[
            "personal-task",
            "create",
            "--title",
            "x",
            "--due",
            "2026-12-12",
            "--time",
            time,
        ]);
        assert_eq!(bad.reason(), Some("invalid_time"), "{time}");
    }
    assert_eq!(cli.run(&["personal-tasks"]).get("/total"), 1);
}

#[test]
fn files_are_listed_and_read_without_hidden_files_or_personal_tasks() {
    let v = vault(
        "ops-files",
        &[
            (
                "Plan.md",
                "---\nid: plan\n---\n[data](attachments/data.csv)\n",
            ),
            ("attachments/data.csv", "a,b\n1,2\n"),
            (".trash/old.csv", "x"),
        ],
    );
    v.write("attachments/photo.png", b"\x89PNG\x00\xff");
    let cli = v.cli_as("claude");
    let made = cli.run_write(&["personal-task", "create", "--title", "Private"]);
    let task = format!("Basa Tasks/task-{}.json", made.str("id").unwrap());

    let listed = cli.run(&["file", "list"]);
    assert_eq!(listed.get("/total"), 2, "{}", listed.describe());
    assert_eq!(listed.get("/files/0/path"), "attachments/data.csv");
    assert_eq!(listed.get("/files/0/linked_from/0/id"), "plan");
    let read = cli.run(&["file", "read", "attachments/data.csv"]);
    assert_eq!(read.get("/content"), "a,b\n1,2\n");
    let photo = cli.run(&["file", "read", "attachments/photo.png"]);
    assert_eq!(photo.get("/binary"), &json!(true));
    assert!(photo.get("/content").is_null());
    for path in [
        task.as_str(),
        &task.to_lowercase(),
        ".trash/old.csv",
        "attachments/../.trash/old.csv",
        "../outside.txt",
        "Plan.md",
    ] {
        cli.run(&["file", "read", path]).expect_error("invalid");
    }
    cli.run(&["file", "read", "attachments/none.csv"])
        .expect_error("not_found");
}

#[test]
fn one_agent_change_is_undone_and_later_edits_stay() {
    let v = vault(
        "ops-revert",
        &[("Plan.md", "---\nid: plan\n---\nFirst.\n\nSecond.\n")],
    );
    let bot = v.cli_as("bot");
    let base = v.hash("Plan.md");
    bot.edit_content("Plan.md", &base, "Changed.\n\nSecond.\n")
        .expect("applied", None);
    let later = v.cli_as("other");
    later
        .append("Plan.md", &v.hash("Plan.md"), "Third.")
        .expect("applied", None);

    let listed = bot.run(&["change", "list", "--by-writer", "bot"]);
    assert_eq!(listed.get("/total"), 1, "{}", listed.describe());
    let change = listed.get("/changes/0");
    assert_eq!(change["from"], json!(base));
    let words = [
        "change",
        "revert",
        "Plan.md",
        "--from",
        &base,
        "--to",
        change["to"].as_str().unwrap(),
    ];
    bot.run_write(&words).expect("applied", None);
    let text = v.read_text("Plan.md");
    assert!(text.contains("First.") && text.contains("Third."), "{text}");

    bot.edit_content("Plan.md", &v.hash("Plan.md"), "Changed twice.\n")
        .expect("applied", None);
    let before = v.read_text("Plan.md");
    let refused = bot.run_write(&words);
    assert_eq!(
        refused.reason(),
        Some("revert_conflict"),
        "{}",
        refused.describe()
    );
    assert_eq!(v.read_text("Plan.md"), before);
}

#[test]
fn an_unreadable_journal_is_reported_and_not_an_empty_list() {
    let v = vault("ops-journal", &[("Plan.md", "---\nid: plan\n---\nOne.\n")]);
    let cli = v.cli_as("bot");
    cli.append("Plan.md", &v.hash("Plan.md"), "Two.")
        .expect("applied", None);
    let vaults = std::fs::read_dir(v.state.join("vaults")).unwrap();
    for state in vaults.flatten() {
        std::fs::create_dir(state.path().join("journal/2999-01-01.jsonl")).unwrap();
    }
    cli.run(&["change", "list"]).expect_error("io");
}

#[test]
fn conflicts_and_sync_state_are_listed() {
    let copy = "Work/Plan (conflict bot 2026-11-12 093015).md";
    let v = vault(
        "ops-state",
        &[
            ("Work/Plan.md", "---\nid: plan\n---\nOne.\n"),
            (copy, "---\nid: plan\n---\nTwo.\n"),
        ],
    );
    let cli = v.cli_as("bot");
    assert_eq!(
        cli.run(&["vault", "conflicts"]).json,
        json!({ "conflicts": [{ "path": copy, "of": "Work/Plan.md", "page_id": "plan", "title": "Plan" }] })
    );
    cli.run_write(&["sync", "hold", "--reason", "import"]);
    let status = cli.run(&["sync", "status"]);
    assert_eq!(status.get("/hold/holder"), "bot");
    assert_eq!(
        (
            status.get("/configured"),
            status.get("/synced"),
            status.get("/pending")
        ),
        (&json!(false), &json!(false), &json!(0))
    );
}

#[test]
fn text_format_is_for_reading_and_errors_stay_json() {
    let v = vault("ops-text", &[("Plan.md", "---\nid: plan\n---\nFirst.\n")]);
    let run = |words: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_basa"))
            .args(words)
            .args(["--format", "text", "--vault"])
            .arg(&v.vault)
            .env("BASA_STATE_DIR", &v.state)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let base = v.hash("Plan.md");
    assert_eq!(run(&["page", "read", "Plan.md"]), "First.\n");
    assert!(run(&["page", "list"]).starts_with("title"));
    let edit = [
        "page",
        "edit",
        "Plan.md",
        "--base-revision",
        &base,
        "--content",
        "Second.\n",
    ];
    assert!(run(&edit).lines().any(|line| line == "outcome: applied"));
    let diff = run(&["page", "diff", "Plan.md", "--from", &base]);
    assert!(
        diff.contains("- First.\n") && diff.contains("+ Second.\n"),
        "{diff}"
    );
    let history = run(&["db", "describe", "Plan.md"]);
    assert!(serde_json::from_str::<Value>(&history).unwrap()["code"].is_string());
}
