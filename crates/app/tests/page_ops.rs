//! `move_page`, `rename_page` and `untrash_page` (spec/AGENT-API.md 4.25 to 4.27), through the command line and
//! through `basa mcp`, on a temporary vault. Each scenario runs once per door and asserts on the files of the vault
//! and on what `read_page`, `list_pages` and `backlinks` answer afterwards, so "nothing changed" is checked on the
//! bytes and not on the reply.

mod support;

use serde_json::{Value, json};
use support::{McpClient, Reply, TestVault};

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
                let command: &[&str] = match tool {
                    "move_page" => &["page", "move"],
                    "rename_page" => &["page", "rename"],
                    "untrash_page" => &["page", "untrash"],
                    "trash_page" => &["page", "trash"],
                    "read_page" => &["page", "read"],
                    "list_pages" => &["page", "list"],
                    "backlinks" => &["page", "backlinks"],
                    "append_to_page" => &["page", "append"],
                    other => panic!("no command for {other}"),
                };
                let mut words: Vec<String> = command
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect();
                let mut args = args.as_object().expect("arguments are an object").clone();
                if let Some(page) = args.remove("page") {
                    words.push(page.as_str().unwrap().into());
                }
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

    fn label(&self) -> &'static str {
        match self {
            Door::Cli(_) => "cli",
            Door::Mcp(_) => "mcp",
        }
    }
}

const NOTES: &str = "---\nid: notes\n---\nRead [[Plan]] and the [plan file](Plan.md).\n";

fn vault(label: &str) -> TestVault {
    TestVault::with_files(
        label,
        &[
            ("Archive.md", b"---\nid: archive\n---\nOld things.\n"),
            (
                "Archive/Other.md",
                b"---\nid: other\n---\nSomething else.\n",
            ),
            ("Plan.md", b"---\nid: plan\n---\n# Plan\n\nShip it.\n"),
            ("Plan/Step.md", b"---\nid: step\n---\nStep one.\n"),
            ("Notes.md", NOTES.as_bytes()),
        ],
    )
}

/// The command line, then `basa mcp`; the server starts when its turn comes, so its index scans the vault the command
/// line left behind.
fn doors(v: &TestVault) -> impl Iterator<Item = Door> + '_ {
    (0..2).map(move |i| {
        if i == 0 {
            Door::Cli(v.cli_as("page-ops-cli"))
        } else {
            Door::Mcp(v.mcp("page-ops-mcp"))
        }
    })
}

/// The path `read_page` gives for a page id, which also proves the id still names the page.
#[track_caller]
fn path_of(door: &mut Door, id: &str) -> String {
    let read = door.call("read_page", json!({ "page": id }));
    read.expect_read();
    read.str("path").unwrap().to_string()
}

#[track_caller]
fn child_ids(door: &mut Door, parent: &str) -> Vec<String> {
    let list = door.call("list_pages", json!({ "parent": parent }));
    list.expect_read();
    list.get("/pages")
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_string())
        .collect()
}

fn retargeted_ids(reply: &Reply) -> Vec<String> {
    reply
        .get("/retargeted")
        .as_array()
        .unwrap_or_else(|| panic!("no retargeted in {}", reply.describe()))
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_page_moves_under_another_page_and_back_to_the_top_level() {
    let v = vault("page-ops-move");
    for mut door in doors(&v) {
        let label = door.label();
        let base = v.hash("Plan.md");
        let down = door.call(
            "move_page",
            json!({ "page": "Plan.md", "base_revision": base, "parent": "Archive.md", "position": 0 }),
        );
        down.expect("applied", None);
        assert_eq!(
            down.str("path"),
            Some("Archive/Plan.md"),
            "{label}: {}",
            down.describe()
        );
        assert_eq!(down.str("moved_from"), Some("Plan.md"));
        assert_eq!(down.str("id"), Some("plan"));
        assert_eq!(down.get("/noop"), &json!(false));
        // The reply's revision is the page's next base, and the file has it.
        assert_eq!(down.rev(), v.hash("Archive/Plan.md"), "{label}");
        // Files: the page and its subpage moved, nothing is left behind.
        assert!(
            v.exists("Archive/Plan.md") && v.exists("Archive/Plan/Step.md"),
            "{label}"
        );
        assert!(!v.exists("Plan.md") && !v.exists("Plan"), "{label}");
        // Index: by id, the page is read at its new path, first among Archive's children (position 0).
        assert_eq!(path_of(&mut door, "plan"), "Archive/Plan.md", "{label}");
        assert_eq!(
            path_of(&mut door, "step"),
            "Archive/Plan/Step.md",
            "{label}"
        );
        assert_eq!(
            child_ids(&mut door, "archive"),
            ["plan", "other"],
            "{label}"
        );
        assert_eq!(child_ids(&mut door, "plan"), ["step"], "{label}");
        // The link by path in Notes stopped resolving and was rewritten; the reply lists the page with its revision.
        let notes = v.read_text("Notes.md");
        assert!(
            notes.contains("[plan file](Archive/Plan.md)") && notes.contains("[[Plan]]"),
            "{label}: {notes}"
        );
        assert_eq!(retargeted_ids(&down), ["notes"], "{label}");
        assert_eq!(
            down.get("/retargeted/0/revision"),
            &json!(v.hash("Notes.md")),
            "{label}"
        );
        assert_eq!(down.get("/retargeted/0/path"), &json!("Notes.md"));
        // A position keys the new siblings: Archive's other child is written once, and listed apart from the links.
        if label == "cli" {
            assert_eq!(
                down.get("/reordered/0/id"),
                &json!("other"),
                "{label}: {}",
                down.describe()
            );
            assert!(
                v.read_text("Archive/Other.md").contains("order:"),
                "{label}"
            );
            assert_eq!(
                down.get("/reordered/0/revision"),
                &json!(v.hash("Archive/Other.md")),
                "{label}"
            );
        } else {
            assert_eq!(
                down.get("/reordered"),
                &Value::Null,
                "{label}: the set was keyed already"
            );
        }

        // Back to the top level with the revision of the reply; null is the top level.
        let up = door.call(
            "move_page",
            json!({ "page": "plan", "base_revision": down.rev(), "parent": null }),
        );
        up.expect("applied", None);
        assert_eq!(
            up.str("path"),
            Some("Plan.md"),
            "{label}: {}",
            up.describe()
        );
        assert!(v.exists("Plan.md") && v.exists("Plan/Step.md"), "{label}");
        assert!(
            !v.exists("Archive/Plan.md") && !v.exists("Archive/Plan"),
            "{label}"
        );
        assert_eq!(path_of(&mut door, "step"), "Plan/Step.md", "{label}");
        assert_eq!(v.read_text("Notes.md"), NOTES, "{label}");
        // Archive keeps its other child; the top level has the page again.
        assert_eq!(child_ids(&mut door, "archive"), ["other"], "{label}");
    }
}

#[test]
fn a_rename_rewrites_the_links_that_stop_resolving_and_lists_the_pages() {
    let v = vault("page-ops-rename");
    for mut door in doors(&v) {
        let label = door.label();
        let base = v.hash("Plan.md");
        let renamed = door.call(
            "rename_page",
            json!({ "page": "Plan.md", "base_revision": base, "title": "Roadmap" }),
        );
        renamed.expect("applied", None);
        assert_eq!(
            renamed.str("path"),
            Some("Roadmap.md"),
            "{label}: {}",
            renamed.describe()
        );
        assert_eq!(renamed.str("renamed_from"), Some("Plan.md"));
        assert_eq!(renamed.str("title"), Some("Roadmap"));
        assert_eq!(renamed.str("id"), Some("plan"));
        assert_eq!(renamed.rev(), v.hash("Roadmap.md"), "{label}");
        assert!(
            v.exists("Roadmap/Step.md") && !v.exists("Plan.md") && !v.exists("Plan"),
            "{label}"
        );
        // The page that linked by title and by path still reaches the page: its bytes say so, `backlinks` agrees, and
        // the reply names the page with the revision its file has now.
        let notes = v.read_text("Notes.md");
        assert_eq!(
            notes, "---\nid: notes\n---\nRead [[Roadmap]] and the [plan file](Roadmap.md).\n",
            "{label}"
        );
        let backlinks = door.call("backlinks", json!({ "page": "plan" }));
        backlinks.expect_read();
        let linking: Vec<&str> = backlinks
            .get("/backlinks")
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["id"].as_str().unwrap())
            .collect();
        assert!(
            linking.contains(&"notes"),
            "{label}: {}",
            backlinks.describe()
        );
        let linked = door.call("read_page", json!({ "page": "Notes.md" }));
        assert!(
            linked.str("content").unwrap().contains("[[Roadmap]]"),
            "{label}"
        );
        assert_eq!(retargeted_ids(&renamed), ["notes"], "{label}");
        assert_eq!(
            renamed.get("/retargeted/0/revision"),
            &json!(v.hash("Notes.md")),
            "{label}"
        );
        assert_eq!(linked.rev(), v.hash("Notes.md"));
        assert_eq!(path_of(&mut door, "step"), "Roadmap/Step.md", "{label}");

        // And back, with the revision of the reply.
        let back = door.call(
            "rename_page",
            json!({ "page": "plan", "base_revision": renamed.rev(), "title": "Plan" }),
        );
        back.expect("applied", None);
        assert_eq!(back.str("path"), Some("Plan.md"), "{label}");
        assert_eq!(v.read_text("Notes.md"), NOTES, "{label}");
    }
}

#[test]
fn a_rename_to_a_taken_name_or_an_empty_title_changes_nothing() {
    let v = vault("page-ops-rename-refused");
    for mut door in doors(&v) {
        let label = door.label();
        let before = v.snapshot();
        let base = v.hash("Plan.md");
        let taken = door.call(
            "rename_page",
            json!({ "page": "Plan.md", "base_revision": base, "title": "Notes" }),
        );
        taken.expect("rejected", Some("exists"));
        assert_eq!(
            taken.reason(),
            Some("name_taken"),
            "{label}: {}",
            taken.describe()
        );
        let empty = door.call(
            "rename_page",
            json!({ "page": "Plan.md", "base_revision": base, "title": "  " }),
        );
        empty.expect_error("invalid");
        assert_eq!(empty.reason(), Some("bad_title"), "{label}");
        assert_eq!(v.snapshot(), before, "{label}");
    }
}

#[test]
fn a_stale_base_revision_changes_nothing() {
    let v = vault("page-ops-stale");
    for mut door in doors(&v) {
        let label = door.label();
        // Another writer appends after the caller read the page.
        let stale = v.hash("Plan.md");
        let other = v.cli_as("someone-else");
        other
            .append("Plan.md", &stale, "Late news.")
            .expect("applied", None);
        let current = v.hash("Plan.md");
        assert_ne!(stale, current);
        let before = v.snapshot();

        // A move and a rename never merge: a conflict without a copy, against the current revision.
        let moved = door.call(
            "move_page",
            json!({ "page": "Plan.md", "base_revision": stale, "parent": "Archive.md" }),
        );
        moved.expect("conflict", None);
        assert_eq!(moved.conflict_file(), None, "{label}");
        assert_eq!(moved.get("/conflict/file"), &Value::Null);
        assert_eq!(moved.get("/conflict/regions"), &json!([]));
        assert_eq!(moved.revision(), Some(current.as_str()), "{label}");
        assert_eq!(moved.str("against"), Some(current.as_str()), "{label}");
        assert_eq!(moved.str("base"), Some(stale.as_str()), "{label}");
        assert_eq!(moved.reason(), Some("stale_move"), "{label}");
        assert!(moved.str("hint").unwrap().contains("not moved"), "{label}");
        let renamed = door.call(
            "rename_page",
            json!({ "page": "Plan.md", "base_revision": stale, "title": "Roadmap" }),
        );
        renamed.expect("conflict", None);
        assert_eq!(renamed.reason(), Some("stale_rename"), "{label}");
        assert_eq!(
            v.snapshot(),
            before,
            "{label}: a stale base moved or renamed something"
        );

        // With on_conflict reject the same call is a rejection with code conflict (exit 3 on the command line).
        let rejected = door.call(
            "move_page",
            json!({ "page": "Plan.md", "base_revision": stale, "parent": null, "on_conflict": "reject" }),
        );
        rejected.expect("rejected", Some("conflict"));
        assert_eq!(rejected.get("/detail/why"), &json!("stale_move"), "{label}");
        assert_eq!(rejected.revision(), Some(current.as_str()), "{label}");
        let rejected = door.call(
            "rename_page",
            json!({ "page": "Plan.md", "base_revision": stale, "title": "Roadmap", "on_conflict": "reject" }),
        );
        rejected.expect("rejected", Some("conflict"));
        assert_eq!(
            rejected.get("/detail/why"),
            &json!("stale_rename"),
            "{label}"
        );
        assert_eq!(v.snapshot(), before, "{label}");
        assert!(v.conflict_copies("").is_empty(), "{label}");

        // The current revision goes through, and the next round starts from the same page.
        let ok = door.call(
            "rename_page",
            json!({ "page": "Plan.md", "base_revision": current, "title": "Roadmap" }),
        );
        ok.expect("applied", None);
        let ok = door.call(
            "rename_page",
            json!({ "page": "plan", "base_revision": ok.rev(), "title": "Plan" }),
        );
        ok.expect("applied", None);
    }
}

#[test]
fn a_move_the_vault_refuses_is_rejected_and_changes_nothing() {
    let v = TestVault::with_files(
        "page-ops-move-refused",
        &[
            ("Plan.md", b"---\nid: plan\n---\nShip it.\n"),
            ("Plan/Step.md", b"---\nid: step\n---\nStep one.\n"),
            (
                "Loose/Child.md",
                b"---\nid: child\n---\nIn a folder with no page.\n",
            ),
        ],
    );
    for mut door in doors(&v) {
        let label = door.label();
        let before = v.snapshot();
        let base = v.hash("Plan.md");
        // Into the page's own subpage.
        let cycle = door.call(
            "move_page",
            json!({ "page": "Plan.md", "base_revision": base, "parent": "step" }),
        );
        cycle.expect("rejected", Some("invalid"));
        assert_eq!(cycle.reason(), Some("refused"), "{label}");
        assert_eq!(
            cycle.revision(),
            Some(base.as_str()),
            "{label}: a refusal names the file's revision"
        );
        assert!(
            cycle
                .str("message")
                .unwrap()
                .contains("itself or its own subpages"),
            "{label}"
        );
        // Under a page that does not exist.
        let missing = door.call(
            "move_page",
            json!({ "page": "Plan.md", "base_revision": base, "parent": "nope" }),
        );
        missing.expect("rejected", Some("not_found"));
        // A position past the new siblings.
        let past = door.call(
            "move_page",
            json!({ "page": "Plan.md", "base_revision": base, "parent": "child", "position": 5 }),
        );
        past.expect("rejected", None);
        // A folder-only page has no file and so no revision to name.
        let list = door.call("list_pages", json!({}));
        let folder = list
            .get("/pages")
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["path"].is_null())
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let folder_only = door.call(
            "move_page",
            json!({ "page": folder, "base_revision": base, "parent": "plan" }),
        );
        folder_only.expect("rejected", Some("invalid"));
        assert_eq!(folder_only.reason(), Some("folder_only_page"), "{label}");
        assert_eq!(v.snapshot(), before, "{label}");
    }
}

#[test]
fn untrash_puts_back_the_page_and_its_subpages() {
    let v = vault("page-ops-untrash");
    for mut door in doors(&v) {
        let label = door.label();
        let base = v.hash("Plan.md");
        door.call(
            "trash_page",
            json!({ "page": "Plan.md", "base_revision": base }),
        )
        .expect("applied", None);
        assert!(!v.exists("Plan.md") && !v.exists("Plan"), "{label}");
        assert!(
            v.exists(".trash/Plan.md") && v.exists(".trash/Plan/Step.md"),
            "{label}"
        );

        // The subpage went with its parent and cannot be restored alone.
        let alone = door.call("untrash_page", json!({ "page": "step" }));
        alone.expect("rejected", Some("invalid"));
        assert_eq!(
            alone.reason(),
            Some("trashed_with_parent"),
            "{label}: {}",
            alone.describe()
        );
        assert!(
            alone.str("hint").unwrap().contains("Untrash the parent"),
            "{label}"
        );
        assert!(v.exists(".trash/Plan/Step.md"), "{label}");

        let restored = door.call("untrash_page", json!({ "page": "plan" }));
        restored.expect("applied", None);
        assert_eq!(
            restored.str("path"),
            Some("Plan.md"),
            "{label}: {}",
            restored.describe()
        );
        assert_eq!(restored.str("restored_from"), Some(".trash/Plan.md"));
        assert_eq!(
            restored.get("/subpages"),
            &json!([{ "id": "step", "path": "Plan/Step.md" }]),
            "{label}"
        );
        assert_eq!(restored.rev(), v.hash("Plan.md"), "{label}");
        assert_eq!(restored.str("id"), Some("plan"));
        assert!(v.exists("Plan.md") && v.exists("Plan/Step.md"), "{label}");
        assert!(
            !v.exists(".trash/Plan.md") && !v.exists(".trash/Plan/Step.md"),
            "{label}"
        );
        // Both pages answer again, by id, and the restored revision is the base of the next write.
        assert_eq!(path_of(&mut door, "plan"), "Plan.md", "{label}");
        assert_eq!(path_of(&mut door, "step"), "Plan/Step.md", "{label}");
        let appended = door.call(
            "append_to_page",
            json!({ "page": "Plan.md", "base_revision": restored.rev(), "content": "Back again." }),
        );
        appended.expect("applied", None);

        // The page in the trash can be named by its path, and a live page is not in the trash.
        door.call(
            "trash_page",
            json!({ "page": "Plan.md", "base_revision": appended.rev() }),
        )
        .expect("applied", None);
        let by_path = door.call("untrash_page", json!({ "page": ".trash/Plan.md" }));
        by_path.expect("applied", None);
        assert_eq!(by_path.str("path"), Some("Plan.md"), "{label}");
        let live = door.call("untrash_page", json!({ "page": "plan" }));
        live.expect("rejected", Some("invalid"));
        assert_eq!(live.reason(), Some("not_in_trash"), "{label}");
        let unknown = door.call("untrash_page", json!({ "page": "nope" }));
        unknown.expect("rejected", Some("not_found"));
    }
}
