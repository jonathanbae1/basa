//! Output formats, watch, templates, completions and doctor on the real CLI and stdio MCP, not on display helpers.

mod support;

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::{TestVault, fixture};

fn basa(vault: &TestVault, words: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_basa"));
    command
        .args(words)
        .arg("--vault")
        .arg(&vault.vault)
        .env("BASA_STATE_DIR", &vault.state);
    command
}

fn run(vault: &TestVault, words: &[&str]) -> Output {
    basa(vault, words).output().unwrap()
}

fn text(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn default_json_keeps_the_previous_bytes_and_page_read_formats() {
    let vault = TestVault::with_files(
        "cli-json",
        &[(
            "Example.md",
            b"---\nid: aa00000000000001\ntags: [example]\n---\n\nExample paragraph.\n",
        )],
    );
    for (words, expected) in [
        (&["tags"][..], r#"{"tags":[{"tag":"example","count":1}]}"#),
        (
            &["page", "read", "Example.md", "--format", "blocks"][..],
            r#"{"id":"aa00000000000001","id_persisted":true,"path":"Example.md","title":"Example","kind":"page","revision":"4cf615f7e11316286d454238959cfd52d2dd2f932f26ea8c02bc0aa43772927d","class":"unknown","current":true,"read_only":null,"parent":null,"tags":["example"],"properties":{},"extra":{},"daily_date":null,"conflict_copies":[],"blocks":[{"index":0,"type":"paragraph","block_id":null,"address":{"heading_path":[],"index":0},"markdown":"Example paragraph.","range":[45,65],"grouped":false}]}"#,
        ),
    ] {
        assert_eq!(text(run(&vault, words)), format!("{expected}\n"));
        let mut explicit = vec!["--format", "json"];
        explicit.extend(words);
        assert_eq!(text(run(&vault, &explicit)), format!("{expected}\n"));
    }
    let implicit = run(&vault, &["page", "list"]);
    let explicit = run(&vault, &["page", "--format", "json", "list"]);
    assert!(implicit.status.success());
    assert_eq!(implicit.stdout, explicit.stdout);
    let page = ["page", "read", "Example.md", "--format", "blocks"];
    let mut table = page.to_vec();
    table.extend(["--format", "table"]);
    assert_eq!(text(run(&vault, &page)), text(run(&vault, &table)));
}

#[test]
fn row_and_search_tables_show_results_but_errors_stay_json() {
    let tracker = TestVault::from_dir("cli-rows", &fixture("vaults/tracker/input"));
    let notes = TestVault::from_dir("cli-search", &fixture("vaults/index-known/input"));
    for (vault, words, array, column) in [
        (
            &tracker,
            &["db", "rows", "Opportunities.md"][..],
            "rows",
            "values",
        ),
        (&notes, &["search", "sextant"][..], "results", "score"),
    ] {
        let reply: Value = serde_json::from_str(&text(run(vault, words))).unwrap();
        let path = reply[array][0]["path"].as_str().unwrap();
        let table = text(run(vault, &[&["--format", "table"][..], words].concat()));
        assert!(
            table
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .any(|c| c == column),
            "{table}"
        );
        assert!(
            table.lines().skip(2).any(|line| line.contains(path)),
            "{table}"
        );
        let md = text(run(vault, &[words, &["--format", "md"]].concat()));
        assert!(
            md.lines().next().unwrap().contains(&format!("| {column}")),
            "{md}"
        );
        assert!(md.lines().nth(1).unwrap().starts_with("| ---"), "{md}");
        assert!(
            md.lines()
                .skip(2)
                .any(|line| line.starts_with('|') && line.contains(path)),
            "{md}"
        );
    }
    let broken = ["db", "rows", "Missing.md"];
    let default = run(&tracker, &broken);
    assert_eq!(default.status.code(), Some(4));
    for format in ["table", "md"] {
        let formatted = run(&tracker, &[&broken[..], &["--format", format]].concat());
        assert_eq!(default.status, formatted.status);
        assert_eq!(default.stdout, formatted.stdout);
    }
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn lines(stream: impl Read + Send + 'static) -> Receiver<String> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    receive
}

fn await_line(stream: &Receiver<String>, mut filter: impl FnMut(&str) -> bool) -> String {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        let line = stream
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .expect("timed out waiting for the watch process");
        if filter(&line) {
            return line;
        }
    }
}

fn watch_entry(stream: &Receiver<String>, bucket: &str, path: &str) -> Value {
    let mut found = Value::Null;
    await_line(stream, |line| {
        let batch: Value = serde_json::from_str(line).unwrap();
        if let Some(entry) = batch[bucket]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["path"] == path)
        {
            found = entry.clone();
            true
        } else {
            false
        }
    });
    found
}

#[test]
fn watch_streams_coordinated_and_direct_batches_and_flushes_each_line() {
    let vault = TestVault::empty("cli-watch");
    let mut watcher = Running(
        basa(&vault, &["watch"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = lines(watcher.0.stdout.take().unwrap());
    let stderr = lines(watcher.0.stderr.take().unwrap());
    await_line(&stderr, |line| line.starts_with("basa watch: watching "));
    let written = vault.cli_as("other-writer").run_write(&[
        "page",
        "create",
        "--title",
        "Watched",
        "--content",
        "CLI write",
    ]);
    assert_eq!(written.json["outcome"], "applied", "{written:?}");
    assert_eq!(
        watch_entry(&stdout, "changed", "Watched.md"),
        json!({"path":"Watched.md","class":"coordinated","writer":"other-writer"})
    );
    vault.write("Direct.md", b"A direct change.\n");
    assert_eq!(
        watch_entry(&stdout, "changed", "Direct.md"),
        json!({"path":"Direct.md","class":"direct"})
    );
    std::fs::remove_file(vault.path("Direct.md")).unwrap();
    assert_eq!(
        watch_entry(&stdout, "removed", "Direct.md"),
        json!({"path":"Direct.md","class":"direct"})
    );
    watcher.0.kill().unwrap();
    watcher.0.wait().unwrap();
}

#[test]
fn template_tools_copy_subpages_and_retarget_links_without_overwriting() {
    let vault = TestVault::with_files("cli-templates", &[
        ("Templates.md", b"---\nid: templates\nkind: templates\n---\n"),
        ("Templates/Meeting.md", b"---\nid: meeting\ntags: [meetings]\n---\nHello {{title}}. Go to [[Templates/Meeting/Checklist]].\n"),
        ("Templates/Meeting/Checklist.md", b"---\nid: checklist\n---\nPrepare {{title}} on {{date:YYYY-MM-DD}} at {{time:HH:mm}}.\n"),
        ("Templates/Lead.md", b"---\nid: leadtpl\ntemplateFor: sales\nTopic: '{{title}}'\n---\nA lead for {{title}}.\n"),
        ("Sales.md", b"---\nid: sales\nkind: database\ndatabase:\n  properties:\n    - {id: topic, name: Topic, type: text}\n  views: []\n---\n"),
        ("Occupied.md", b"Keep this existing page.\n"),
    ]);
    let cli = vault.cli();
    let mut mcp = vault.mcp("template-mcp");
    let templates = cli.run(&["template", "list"]).expect_read().json.clone();
    assert_eq!(
        mcp.call("list_templates", json!({})).expect_read().json,
        templates
    );
    assert_eq!(templates["templates"].as_array().unwrap().len(), 2);
    assert!(
        templates["templates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == "leadtpl" && t["template_for"] == "sales")
    );
    let created = cli.run(&[
        "template",
        "apply",
        "Templates/Meeting.md",
        "--title",
        "Occupied",
    ]);
    let reply = &created.json;
    assert_eq!(reply["outcome"], "applied", "{created:?}");
    assert_eq!(reply["path"], "Occupied 2.md");
    assert_eq!(reply["revisions"].as_object().unwrap().len(), 2);
    assert_eq!(vault.read_text("Occupied.md"), "Keep this existing page.\n");
    assert!(vault.read_text("Occupied 2.md").contains("Hello Occupied."));
    let child = vault.read_text("Occupied 2/Checklist.md");
    assert!(
        child.contains("Prepare Occupied on ") && !child.contains("{{"),
        "{child}"
    );
    let backlinks = cli.run(&["page", "backlinks", "Occupied 2/Checklist.md"]);
    assert_eq!(
        backlinks.expect_read().json["backlinks"][0]["path"],
        "Occupied 2.md"
    );

    let row = mcp.call(
        "apply_template",
        json!({"template":"leadtpl", "title":"Acme"}),
    );
    assert_eq!(row.json["outcome"], "applied", "{row:?}");
    assert_eq!(row.json["path"], "Sales/Acme.md");
    let read = cli.run(&["page", "read", "Sales/Acme.md"]);
    assert_eq!(read.json["properties"]["Topic"], "Acme", "{read:?}");
    assert!(!vault.read_text("Sales/Acme.md").contains("templateFor"));
    let refusal = mcp.call("apply_template", json!({"template":"Sales.md"}));
    assert_eq!(
        refusal.json["detail"]["reason"], "not_template",
        "{refusal:?}"
    );
}

#[test]
fn shell_completion_commands_do_not_require_a_vault() {
    for (shell, anchor) in [
        ("zsh", "#compdef basa"),
        ("bash", "complete -o default"),
        ("fish", "complete -c basa"),
    ] {
        let script = text(
            Command::new(env!("CARGO_BIN_EXE_basa"))
                .args(["completions", shell])
                .output()
                .unwrap(),
        );
        assert!(
            script.contains(anchor)
                && ["backlinks", "apply", "doctor", "watch"]
                    .iter()
                    .all(|word| script.contains(word)),
            "{script}"
        );
    }
}

#[test]
fn doctor_passes_on_a_fresh_vault_and_can_print_a_table() {
    let vault = TestVault::empty("cli-doctor");
    let output = run(&vault, &["doctor"]);
    let reply: Value = serde_json::from_str(&text(output)).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    let checks = reply["checks"].as_array().unwrap();
    for name in ["vault", "state_dir", "lock", "journal", "base_store"] {
        let check = checks.iter().find(|check| check["check"] == name).unwrap();
        assert_eq!(check["status"], "ok", "{check}");
    }
    let report = text(run(&vault, &["--format", "table", "doctor"]));
    assert!(
        report
            .lines()
            .any(|line| line.starts_with("lock") && line.contains("taken and released")),
        "{report}"
    );
}

#[cfg(unix)]
#[test]
fn doctor_fails_with_a_fix_for_a_read_only_state_directory() {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    let vault = TestVault::empty("cli-doctor-read-only");
    assert!(run(&vault, &["doctor"]).status.success());
    let state = basa_vault::base_store::state_dir_for(&vault.vault, Some(&vault.state)).unwrap();
    let mode = fs::metadata(&state).unwrap().permissions().mode();
    fs::set_permissions(&state, Permissions::from_mode(0o500)).unwrap();
    let output = run(&vault, &["doctor"]);
    fs::set_permissions(&state, Permissions::from_mode(mode)).unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let check = reply["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["check"] == "state_dir")
        .unwrap();
    assert_eq!(check["status"], "fail", "{reply}");
    assert!(
        check["fix"]
            .as_str()
            .unwrap()
            .contains("Restore read and write permissions"),
        "{reply}"
    );
}
