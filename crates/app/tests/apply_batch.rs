//! `apply_batch` and `idempotency_key` (spec/AGENT-API.md 4.25), through the real binary.
//!
//! The crash tests run `basa batch apply` with the test-only fault hook (`BASA_BATCH_FAULT`, built into the `basa` these
//! tests run) so that the process aborts between the file commits of a batch, and then look at the vault from a fresh
//! process: a read of a file the batch had not reached, a sync walk, a hub start, and the same call repeated with its
//! key. "Nothing is written" is asserted on the bytes of the vault and on the journal, not on a reply.

mod serve_common;
mod support;

use serde_json::{Value, json};
use serve_common::{Server, add_token, init, wait_for};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use support::TestVault;

const PAGES: [&str; 3] = ["A.md", "B.md", "C.md"];
const KEY: &str = "claude:conv-1:7";

fn vault(label: &str) -> TestVault {
    TestVault::with_files(
        label,
        &[
            ("A.md", b"---\nid: aaaa\n---\n# A\n\nfirst\n"),
            ("B.md", b"---\nid: bbbb\n---\n# B\n\nsecond\n"),
            ("C.md", b"---\nid: cccc\n---\n# C\n\nthird\n"),
        ],
    )
}

/// The batch every crash test runs: one append to each page, three file effects.
fn calls(v: &TestVault) -> Value {
    let cli = v.cli_as("claude");
    let call = |page: &str| {
        let revision = cli.read(page).rev();
        json!({ "tool": "append_to_page", "arguments": {
            "page": page,
            "base_revision": revision,
            "content": format!("- [ ] filed in {page}"),
        } })
    };
    Value::Array(PAGES.iter().map(|page| call(page)).collect())
}

fn batch_command(v: &TestVault, calls: &Value, key: Option<&str>) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_basa"));
    command
        .args(["batch", "apply", "--writer", "claude", "--vault"])
        .arg(&v.vault)
        .arg("--calls")
        .arg(calls.to_string())
        .env("BASA_STATE_DIR", &v.state)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(key) = key {
        command.args(["--idempotency-key", key]);
    }
    command
}

fn reply_of(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "not JSON ({e}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

/// Runs the batch to its end.
#[track_caller]
fn apply(v: &TestVault, calls: &Value, key: Option<&str>) -> (i32, Value) {
    let output = batch_command(v, calls, key).output().unwrap();
    (output.status.code().unwrap_or(-1), reply_of(&output))
}

/// Runs the batch and aborts the process at `point`.
#[track_caller]
fn apply_and_abort(v: &TestVault, calls: &Value, key: Option<&str>, point: &str) {
    let output = batch_command(v, calls, key)
        .env("BASA_BATCH_FAULT", point)
        .output()
        .unwrap();
    assert!(
        output.status.code().is_none(),
        "the process was to abort at {point}, it exited {:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
}

fn state_dir(v: &TestVault) -> PathBuf {
    let mut dirs: Vec<PathBuf> = fs::read_dir(v.state.join("vaults"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    assert_eq!(dirs.len(), 1, "one vault in the state root: {dirs:?}");
    dirs.remove(0)
}

fn batch_records(v: &TestVault, suffix: &str) -> Vec<String> {
    let dir = state_dir(v).join("batches");
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(suffix))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn journal(v: &TestVault) -> String {
    if !v.state.join("vaults").exists() {
        return String::new();
    }
    let dir = state_dir(v).join("journal");
    let mut names: Vec<_> = fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    names.sort();
    names
        .iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect()
}

/// The `commit` lines of the journal tagged with the batch.
fn batch_commits(v: &TestVault, id: &str) -> usize {
    let tag = format!("\"op\":\"batch:{id}\"");
    journal(v)
        .lines()
        .filter(|line| line.contains("\"phase\":\"commit\"") && line.contains(&tag))
        .count()
}

fn hashes(v: &TestVault) -> BTreeMap<String, String> {
    PAGES
        .iter()
        .map(|page| (page.to_string(), v.hash(page)))
        .collect()
}

/// What a batch that ran to its end leaves, computed once on a copy of the vault.
struct Expected {
    files: BTreeMap<String, String>,
    results: Value,
}

fn expected() -> Expected {
    let reference = vault("batch-expected");
    let calls = calls(&reference);
    let (code, reply) = apply(&reference, &calls, Some(KEY));
    assert_eq!(code, 0, "{reply}");
    Expected {
        files: hashes(&reference),
        results: reply["results"].clone(),
    }
}

/// The vault is whole: every file at its result revision, one `commit` line per effect, the record done.
#[track_caller]
fn assert_landed(v: &TestVault, expected: &Expected) -> String {
    assert_eq!(
        hashes(v),
        expected.files,
        "every file at its result revision"
    );
    assert!(
        batch_records(v, ".pending.json").is_empty(),
        "no record is left pending"
    );
    let done = batch_records(v, ".done.json");
    assert_eq!(done.len(), 1, "one finished record: {done:?}");
    let id = done[0].strip_suffix(".done.json").unwrap().to_string();
    assert_eq!(
        batch_commits(v, &id),
        PAGES.len(),
        "one commit line per effect:\n{}",
        journal(v)
    );
    id
}

const ABORTS: [&str; 4] = [
    "intent_before_dir_sync",
    "effects:0",
    "effects:1",
    "effects:2",
];

#[test]
fn a_clean_batch_lands_every_file_and_records_itself() {
    let v = vault("batch-clean");
    let calls = calls(&v);
    let (code, reply) = apply(&v, &calls, Some(KEY));
    assert_eq!(code, 0, "{reply}");
    assert_eq!(reply["outcome"], "applied");
    assert_eq!(reply["results"].as_array().unwrap().len(), 3);
    assert!(
        reply["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["outcome"] == "applied")
    );
    for page in PAGES {
        assert!(
            v.read_text(page).contains(&format!("filed in {page}")),
            "{page}"
        );
    }
    let id = reply["batch"].as_str().unwrap();
    assert!(batch_records(&v, ".done.json")[0].starts_with(id));
    assert_eq!(batch_commits(&v, id), 3);
    assert!(batch_records(&v, ".pending.json").is_empty());
}

#[test]
fn killed_before_the_intent_is_durable_nothing_changed_and_the_batch_can_run_again() {
    let v = vault("batch-before-intent");
    let before = v.snapshot();
    let calls = calls(&v);
    let journal_before = journal(&v);
    apply_and_abort(&v, &calls, Some(KEY), "intent_before_rename");
    assert_eq!(v.snapshot(), before, "no file changed");
    assert!(batch_records(&v, ".pending.json").is_empty(), "no record");
    assert_eq!(journal(&v), journal_before, "the journal is as it was");
    let (code, reply) = apply(&v, &calls, Some(KEY));
    assert_eq!(code, 0, "the same call runs: {reply}");
    assert!(
        reply.get("replayed").is_none(),
        "nothing was remembered: {reply}"
    );
}

#[test]
fn a_fresh_read_of_a_file_the_batch_had_not_reached_sees_the_result() {
    let want = expected();
    for point in ABORTS {
        let v = vault("batch-read");
        let calls = calls(&v);
        apply_and_abort(&v, &calls, Some(KEY), point);
        let read = v.cli_as("claude").read("C.md");
        read.expect_read();
        assert_eq!(
            read.revision(),
            Some(want.files["C.md"].as_str()),
            "{point}: {}",
            read.describe()
        );
        assert_landed(&v, &want);
    }
}

#[test]
fn the_same_call_repeated_with_its_key_returns_the_original_reply_after_every_abort() {
    let want = expected();
    for point in ABORTS {
        let v = vault("batch-repeat");
        let calls = calls(&v);
        apply_and_abort(&v, &calls, Some(KEY), point);
        let (code, reply) = apply(&v, &calls, Some(KEY));
        assert_eq!(code, 0, "{point}: {reply}");
        assert_eq!(reply["replayed"], true, "{point}: {reply}");
        assert_eq!(reply["results"], want.results, "{point}");
        assert_landed(&v, &want);
        let before = v.snapshot();
        let journal_before = journal(&v);
        let (_, again) = apply(&v, &calls, Some(KEY));
        assert_eq!(again["replayed"], true);
        assert_eq!(v.snapshot(), before, "a repeat writes nothing");
        assert_eq!(journal(&v), journal_before);
    }
}

#[test]
fn a_hub_started_after_an_abort_serves_the_result() {
    let want = expected();
    for point in ABORTS {
        let v = vault("batch-hub-start");
        init(&v);
        let token = add_token(&v, "laptop", false);
        let calls = calls(&v);
        apply_and_abort(&v, &calls, Some(KEY), point);
        let server = Server::start(&v);
        let manifest = server.manifest(&token);
        for page in PAGES {
            let entry = manifest["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["path"] == page)
                .unwrap_or_else(|| panic!("{point}: no entry for {page}: {manifest}"));
            assert_eq!(entry["rev"], want.files[page].as_str(), "{point}: {page}");
        }
        assert_landed(&v, &want);
    }
}

#[test]
fn a_sync_cycle_after_an_abort_pushes_the_whole_batch() {
    let want = expected();
    for point in ["effects:0", "effects:1", "effects:2"] {
        let hub = vault("batch-sync-hub");
        init(&hub);
        let token = add_token(&hub, "laptop", false);
        let server = Server::start(&hub);
        let url = format!("http://{}", server.addr);
        let device = TestVault::empty("batch-sync-device");
        let token_file = device.scratch().join("token");
        fs::write(&token_file, format!("{token}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&token_file, fs::Permissions::from_mode(0o600)).unwrap();
        }
        let sync = |extra: &[&str]| {
            let out = Command::new(env!("CARGO_BIN_EXE_basa"))
                .arg("sync")
                .args(extra)
                .arg("--vault")
                .arg(&device.vault)
                .arg("--token-file")
                .arg(&token_file)
                .env("BASA_STATE_DIR", &device.state)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let reply = reply_of(&out);
            assert_eq!(out.status.code(), Some(0), "{point}: {reply}");
            reply
        };
        sync(&["--hub", &url, "--device", "laptop"]);
        assert_eq!(hashes(&device).len(), 3, "the device took the hub's pages");

        let calls = calls(&device);
        apply_and_abort(&device, &calls, Some(KEY), point);
        let report = sync(&[]);
        assert_eq!(report["pushed"]["puts"], 3, "{point}: {report}");
        assert_eq!(
            hashes(&hub),
            want.files,
            "{point}: the hub holds all three files at their result"
        );
        assert_landed(&device, &want);
    }
}

#[test]
fn a_server_and_a_hub_that_stay_open_never_show_part_of_a_batch() {
    let want = expected();
    let v = vault("batch-stay-open");
    init(&v);
    let token = add_token(&v, "laptop", false);
    let calls = calls(&v);
    let server = Server::start(&v);
    let mut mcp = v.mcp("claude");
    let _ = mcp.call("list_pages", json!({}));

    // a second process lands one file of three and is killed
    apply_and_abort(&v, &calls, Some(KEY), "effects:1");

    // every manifest the hub publishes from here shows none or all of the three files
    let mut seen = Vec::new();
    wait_for("the hub publishes the batch", 30, || {
        let manifest = server.manifest(&token);
        let revs: Vec<String> = PAGES
            .iter()
            .map(|page| {
                manifest["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|entry| entry["path"] == *page)
                    .map(|entry| entry["rev"].as_str().unwrap().to_string())
                    .unwrap()
            })
            .collect();
        let new = PAGES
            .iter()
            .zip(&revs)
            .filter(|(page, rev)| **rev == want.files[**page])
            .count();
        seen.push(new);
        assert!(
            new == 0 || new == 3,
            "a manifest shows {new} of 3 files at their result"
        );
        (new == 3).then_some(())
    });

    // the server's next read of a file the batch had not reached is the result
    let read = mcp.call("read_page", json!({ "page": "C.md" }));
    read.expect_read();
    assert_eq!(
        read.revision(),
        Some(want.files["C.md"].as_str()),
        "{}",
        read.describe()
    );
    // and what its watcher saw of the first file was not taken for a person's direct write
    let first = mcp.call("read_page", json!({ "page": "A.md" }));
    assert_ne!(
        first.get("/class"),
        &json!("direct"),
        "{}",
        first.describe()
    );
    assert_landed(&v, &want);
}

#[test]
fn a_direct_write_to_one_target_after_the_abort_survives_and_the_batch_says_so() {
    let v = vault("batch-conflict");
    let calls = calls(&v);
    apply_and_abort(&v, &calls, Some(KEY), "effects:0");
    let by_hand = b"---\nid: aaaa\n---\n# A\n\nwritten by hand\n";
    v.write("A.md", by_hand);
    let read = v.cli_as("claude").read("B.md");
    read.expect_read();
    assert_eq!(v.read_bytes("A.md"), by_hand, "the direct write survives");
    assert!(
        v.read_text("B.md").contains("filed in B.md"),
        "the other effects landed"
    );
    let copies = v.conflict_copies("");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(copies[0].starts_with("A (conflict claude "), "{copies:?}");
    assert!(v.read_text(&copies[0]).contains("filed in A.md"));
    let (code, reply) = apply(&v, &calls, Some(KEY));
    assert_eq!(code, 0, "{reply}");
    assert_eq!(reply["replayed"], true);
    assert_eq!(reply["settled_with_conflict"][0]["path"], "A.md", "{reply}");
    assert_eq!(
        reply["settled_with_conflict"][0]["copy"],
        copies[0].as_str(),
        "{reply}"
    );
}

#[cfg(unix)]
#[test]
fn a_batch_that_cannot_be_settled_fences_every_door_until_it_can() {
    use std::os::unix::fs::PermissionsExt;
    let want = expected();
    let v = vault("batch-fence");
    let calls = calls(&v);
    apply_and_abort(&v, &calls, Some(KEY), "effects:1");
    let records = state_dir(&v).join("batches");
    // the state directory refuses the finished record
    fs::set_permissions(&records, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::File::create(records.join("probe")).is_ok() {
        // a process that ignores permissions (root) cannot show the fence
        let _ = fs::remove_file(records.join("probe"));
        fs::set_permissions(&records, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let cli = v.cli_as("claude");
    let read = cli.read("A.md");
    read.expect_error("io");
    assert_eq!(read.reason(), Some("batch_pending"), "{}", read.describe());
    assert_eq!(
        read.get("/detail/batch").as_str(),
        batch_records(&v, ".pending.json")[0].strip_suffix(".pending.json")
    );
    let write = cli.append("A.md", &v.hash("A.md"), "never");
    write.expect_error("io");
    assert_eq!(
        write.reason(),
        Some("batch_pending"),
        "{}",
        write.describe()
    );
    let mut mcp = McpAttempt::start(&v);
    assert!(mcp.refused(), "the MCP server does not open the vault");
    fs::set_permissions(&records, fs::Permissions::from_mode(0o755)).unwrap();
    let read = cli.read("A.md");
    read.expect_read();
    assert_landed(&v, &want);
    mcp.finish();
}

/// `basa mcp` started on a vault with a batch that cannot be settled: it exits with the error and serves nothing.
#[cfg(unix)]
struct McpAttempt {
    output: Output,
}

#[cfg(unix)]
impl McpAttempt {
    fn start(v: &TestVault) -> McpAttempt {
        let output = Command::new(env!("CARGO_BIN_EXE_basa"))
            .args(["mcp", "--writer", "claude", "--vault"])
            .arg(&v.vault)
            .env("BASA_STATE_DIR", &v.state)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        McpAttempt { output }
    }

    fn refused(&mut self) -> bool {
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&self.output.stdout),
            String::from_utf8_lossy(&self.output.stderr)
        );
        !self.output.status.success() && text.contains("cannot be finished")
    }

    fn finish(self) {}
}

#[test]
fn a_refused_third_call_leaves_every_file_and_the_journal_unchanged() {
    let v = vault("batch-refused");
    let mut calls = calls(&v);
    // the third call names a revision of C that is not C's
    calls[2]["arguments"]["base_revision"] = json!(v.hash("A.md"));
    let before = v.snapshot();
    let journal_before = journal(&v);
    let (code, reply) = apply(&v, &calls, Some(KEY));
    assert_eq!(code, 3, "{reply}");
    assert_eq!(reply["outcome"], "rejected", "{reply}");
    assert_eq!(reply["code"], "conflict", "{reply}");
    assert_eq!(reply["detail"]["failed_call"], 2, "{reply}");
    assert_eq!(
        reply["detail"]["call_reply"]["outcome"], "rejected",
        "{reply}"
    );
    assert_eq!(v.snapshot(), before, "no file changed");
    assert_eq!(journal(&v), journal_before, "the journal is as it was");
    assert!(
        batch_records(&v, ".pending.json").is_empty() && batch_records(&v, ".done.json").is_empty()
    );
    // a refusal is not remembered: the corrected batch runs under the same key
    let fixed = self::calls(&v);
    let (code, reply) = apply(&v, &fixed, Some(KEY));
    assert_eq!(code, 0, "{reply}");
    assert!(reply.get("replayed").is_none());
}

#[test]
fn a_later_call_names_an_earlier_result_with_ref() {
    let v = vault("batch-ref");
    let calls = json!([
        { "tool": "create_page", "arguments": { "title": "Notes", "content": "first" } },
        { "tool": "append_to_page", "arguments": {
            "page": { "$ref": "0.path" },
            "base_revision": { "$ref": "0.revision" },
            "content": "second"
        } },
        { "tool": "update_page_tags", "arguments": {
            "page": { "$ref": "0.id" },
            "base_revision": { "$ref": "1.revision" },
            "mode": "add", "tags": ["filed"]
        } }
    ]);
    let (code, reply) = apply(&v, &calls, None);
    assert_eq!(code, 0, "{reply}");
    let text = v.read_text("Notes.md");
    assert!(
        text.contains("first") && text.contains("second") && text.contains("filed"),
        "{text}"
    );
    assert_eq!(reply["results"][2]["revision"], v.hash("Notes.md").as_str());

    for (bad, why) in [
        (json!({ "$ref": "1.revision" }), "does not run before"),
        (json!({ "$ref": "0.title" }), "use revision, id or path"),
        (json!({ "$ref": "zero.revision" }), "call index"),
    ] {
        let calls = json!([
            { "tool": "create_page", "arguments": { "title": "Other" } },
            { "tool": "append_to_page", "arguments": { "page": "Notes.md", "base_revision": bad, "content": "x" } }
        ]);
        let (code, reply) = apply(&v, &calls, None);
        assert_eq!(code, 2, "{reply}");
        assert_eq!(reply["detail"]["reason"], "bad_ref", "{reply}");
        assert!(reply["message"].as_str().unwrap().contains(why), "{reply}");
        assert!(!v.exists("Other.md"), "the first call did not land either");
    }
}

#[test]
fn a_batch_holds_write_tools_of_at_most_100_calls() {
    let v = vault("batch-shape");
    let before = v.snapshot();
    for (calls, reason) in [
        (
            json!([{ "tool": "read_page", "arguments": { "page": "A.md" } }]),
            "not_batchable",
        ),
        (
            json!([{ "tool": "apply_batch", "arguments": { "calls": [] } }]),
            "not_batchable",
        ),
        (
            json!([{ "tool": "sync_hold", "arguments": { "reason": "x" } }]),
            "not_batchable",
        ),
        (json!([{ "tool": "wat", "arguments": {} }]), "bad_argument"),
        (
            json!([{ "tool": "create_page", "arguments": { "title": "T", "idempotency_key": "k" } }]),
            "bad_argument",
        ),
        (
            json!([{ "tool": "edit_page", "arguments": { "page": "A.md", "base_revision": "0".repeat(64), "content": "x", "on_conflict": "copy" } }]),
            "bad_argument",
        ),
        (json!([]), "bad_argument"),
    ] {
        let (code, reply) = apply(&v, &calls, None);
        assert_eq!(code, 2, "{calls}: {reply}");
        assert_eq!(reply["detail"]["reason"], reason, "{calls}: {reply}");
    }
    let many: Vec<Value> = (0..101)
        .map(|i| json!({ "tool": "create_page", "arguments": { "title": format!("P{i}") } }))
        .collect();
    let (code, reply) = apply(&v, &Value::Array(many), None);
    assert_eq!(code, 2, "{reply}");
    assert_eq!(v.snapshot(), before);
    let hundred: Vec<Value> = (0..100)
        .map(|i| json!({ "tool": "create_page", "arguments": { "title": format!("P{i}") } }))
        .collect();
    let (code, reply) = apply(&v, &Value::Array(hundred), None);
    assert_eq!(code, 0, "{reply}");
    assert_eq!(v.snapshot().len(), before.len() + 100);
}

#[test]
fn a_batch_of_unchanged_pages_writes_nothing_and_says_noop() {
    let v = vault("batch-noop");
    let calls = json!([{ "tool": "edit_page", "arguments": {
        "page": "A.md",
        "base_revision": v.hash("A.md"),
        "content": "# A\n\nfirst\n"
    } }]);
    let before = v.snapshot();
    let journal_before = journal(&v);
    let (code, reply) = apply(&v, &calls, Some("k:1:1"));
    assert_eq!(code, 0, "{reply}");
    assert_eq!(reply["noop"], true, "{reply}");
    assert_eq!(v.snapshot(), before);
    assert_eq!(journal(&v), journal_before);
    let (_, again) = apply(&v, &calls, Some("k:1:1"));
    assert_eq!(again["replayed"], true);
}

#[test]
fn a_batch_of_existing_daily_notes_writes_nothing_and_says_noop() {
    let v = vault("batch-today-noop");
    let calls = json!([{ "tool": "todays_note", "arguments": { "date": "2026-12-01" } }]);
    let (code, first) = apply(&v, &calls, None);
    assert_eq!(code, 0, "{first}");
    assert_eq!(first["noop"], false, "{first}");
    let before = v.snapshot();
    let journal_before = journal(&v);
    let (code, second) = apply(&v, &calls, None);
    assert_eq!(code, 0, "{second}");
    assert_eq!(second["noop"], true, "{second}");
    assert_eq!(v.snapshot(), before);
    assert_eq!(journal(&v), journal_before);
}

#[test]
fn a_batch_moves_and_trashes_pages_all_or_nothing() {
    let v = vault("batch-structure");
    let cli = v.cli_as("claude");
    let calls = json!([
        { "tool": "trash_page", "arguments": { "page": "A.md", "base_revision": cli.read("A.md").rev() } },
        { "tool": "move_page", "arguments": { "page": "C.md", "base_revision": cli.read("C.md").rev(), "parent": "B.md" } },
        { "tool": "create_page", "arguments": { "title": "Index", "content": "[[B]]" } }
    ]);
    let (code, reply) = apply(&v, &calls, None);
    assert_eq!(code, 0, "{reply}");
    assert!(!v.exists("A.md"));
    assert!(
        v.exists("B/C.md"),
        "{:?}",
        v.snapshot().keys().collect::<Vec<_>>()
    );
    assert!(v.exists("Index.md"));
    assert!(
        v.snapshot()
            .keys()
            .any(|path| path.starts_with(".trash/") && path.ends_with("A.md"))
    );
    let id = reply["batch"].as_str().unwrap();
    assert!(batch_commits(&v, id) >= 4, "{}", journal(&v));
}

// ---- idempotency_key on every write ----

#[test]
fn the_same_write_twice_with_one_key_writes_nothing_the_second_time() {
    let v = vault("batch-key");
    let cli = v.cli_as("claude");
    let base = cli.read("A.md").rev();
    let write = |base: &str| {
        cli.run_write(&[
            "page",
            "append",
            "A.md",
            "--base-revision",
            base,
            "--content",
            "- [ ] filed",
            "--idempotency-key",
            "claude:conv-9:3",
        ])
    };
    let first = write(&base);
    first.expect("applied", None);
    let landed = v.snapshot();
    let journal_after_first = journal(&v);

    let second = write(&base);
    second.expect("applied", None);
    assert_eq!(
        second.get("/replayed"),
        &json!(true),
        "{}",
        second.describe()
    );
    assert_eq!(second.revision(), first.revision());
    assert_eq!(second.get("/results"), first.get("/results"));
    assert_eq!(v.snapshot(), landed, "the second call wrote nothing");
    assert_eq!(journal(&v), journal_after_first, "and journaled nothing");

    // a filing that read the page again has a newer base_revision and is still the same call
    let third = write(&v.hash("A.md"));
    assert_eq!(third.get("/replayed"), &json!(true), "{}", third.describe());
    assert_eq!(v.snapshot(), landed);
    assert_eq!(v.read_text("A.md").matches("filed").count(), 1);

    // the same key for other content is refused, and writes nothing
    let other = cli.run_write(&[
        "page",
        "append",
        "A.md",
        "--base-revision",
        &v.hash("A.md"),
        "--content",
        "something else",
        "--idempotency-key",
        "claude:conv-9:3",
    ]);
    other.expect("rejected", Some("invalid"));
    assert_eq!(
        other.reason(),
        Some("idempotency_mismatch"),
        "{}",
        other.describe()
    );
    assert_eq!(v.snapshot(), landed);

    // the key belongs to the writer
    let chatgpt = v.cli_as("chatgpt").run_write(&[
        "page",
        "append",
        "A.md",
        "--base-revision",
        &v.hash("A.md"),
        "--content",
        "also filed",
        "--idempotency-key",
        "claude:conv-9:3",
    ]);
    chatgpt.expect("applied", None);
    assert!(chatgpt.get("/replayed").is_null());
    assert_eq!(v.read_text("A.md").matches("filed").count(), 2);
}

#[test]
fn a_write_that_did_not_land_is_not_remembered() {
    let v = vault("batch-key-refused");
    let cli = v.cli_as("claude");
    let stale = "a".repeat(64);
    let refused = cli.run_write(&[
        "page",
        "append",
        "A.md",
        "--base-revision",
        &stale,
        "--content",
        "x",
        "--on-conflict",
        "reject",
        "--idempotency-key",
        "k:1:1",
    ]);
    assert_eq!(refused.code(), Some("conflict"), "{}", refused.describe());
    let retry = cli.run_write(&[
        "page",
        "append",
        "A.md",
        "--base-revision",
        &v.hash("A.md"),
        "--content",
        "x",
        "--on-conflict",
        "reject",
        "--idempotency-key",
        "k:1:1",
    ]);
    retry.expect("applied", None);
    assert!(retry.get("/replayed").is_null(), "{}", retry.describe());
}

#[test]
fn a_bad_key_is_refused_before_anything_is_written() {
    let v = vault("batch-key-bad");
    let before = v.snapshot();
    let cli = v.cli_as("claude");
    let long = "k".repeat(201);
    for key in ["", long.as_str()] {
        let reply = cli.run_write(&[
            "page",
            "append",
            "A.md",
            "--base-revision",
            &v.hash("A.md"),
            "--content",
            "x",
            "--idempotency-key",
            key,
        ]);
        reply.expect_error("invalid");
        assert_eq!(reply.reason(), Some("bad_argument"), "{}", reply.describe());
    }
    assert_eq!(v.snapshot(), before);
}

#[test]
fn the_keys_and_the_batch_work_through_mcp_and_the_hub_door() {
    let v = vault("batch-doors");
    init(&v);
    let calls = calls(&v);
    let mut mcp = v.mcp("claude");
    let tools = mcp.tools_list();
    assert!(tools.iter().any(|tool| tool == "apply_batch"));
    let first = mcp.call(
        "apply_batch",
        json!({ "calls": calls, "idempotency_key": "mcp:1:1" }),
    );
    first.expect("applied", None);
    let second = mcp.call(
        "apply_batch",
        json!({ "calls": calls, "idempotency_key": "mcp:1:1" }),
    );
    second.expect("applied", None);
    assert_eq!(second.get("/replayed"), &json!(true));
    assert_eq!(second.get("/results"), first.get("/results"));
    drop(mcp);

    let hub = vault("batch-doors-hub");
    init(&hub);
    let token_hub = add_token(&hub, "agent", true);
    let device_token = add_token(&hub, "laptop", false);
    let server = Server::start(&hub);
    let calls = self::calls(&hub);
    let response = server.call(
        &token_hub,
        "apply_batch",
        &json!({ "calls": calls, "idempotency_key": "hub:1:1" }),
    );
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["outcome"], "applied", "{}", response.text());
    let manifest_after = server.manifest(&device_token);
    for page in PAGES {
        let entry = manifest_after["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["path"] == page)
            .unwrap();
        assert_eq!(
            entry["rev"],
            hub.hash(page).as_str(),
            "the manifest is rebuilt once, after the batch: {page}"
        );
    }
    let again = server.call(
        &token_hub,
        "apply_batch",
        &json!({ "calls": calls, "idempotency_key": "hub:1:1" }),
    );
    assert_eq!(again.json()["replayed"], true, "{}", again.text());
}

#[test]
fn a_device_pull_during_a_hub_batch_sees_all_of_it_or_none() {
    let v = vault("batch-pull");
    init(&v);
    let token = add_token(&v, "agent", true);
    let device_token = add_token(&v, "laptop", false);
    let server = Server::start(&v);
    let before: Vec<String> = PAGES.iter().map(|page| v.hash(page)).collect();
    let calls = calls(&v);
    let addr = server.addr.clone();
    let reader_token = device_token;
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = stop.clone();
    let reader = std::thread::spawn(move || {
        let mut shown = Vec::new();
        while !flag.load(std::sync::atomic::Ordering::Relaxed) {
            let response = serve_common::http(
                &addr,
                "GET",
                "/v1/manifest",
                Some(&reader_token),
                &[],
                &[],
                None,
            );
            let manifest: Value = response.json();
            let revs: Vec<String> = ["A.md", "B.md", "C.md"]
                .iter()
                .map(|page| {
                    manifest["entries"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|e| e["path"] == *page)
                        .unwrap()["rev"]
                        .as_str()
                        .unwrap()
                        .to_string()
                })
                .collect();
            shown.push(revs);
        }
        shown
    });
    let response = server.call(&token, "apply_batch", &json!({ "calls": calls }));
    assert_eq!(response.status, 200, "{}", response.text());
    std::thread::sleep(std::time::Duration::from_millis(200));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let shown = reader.join().unwrap();
    let after: Vec<String> = PAGES.iter().map(|page| v.hash(page)).collect();
    assert!(!shown.is_empty());
    for revs in &shown {
        assert!(
            *revs == before || *revs == after,
            "a pull saw part of the batch: {revs:?}"
        );
    }
    assert_eq!(shown.last().unwrap(), &after, "and then saw all of it");
}

fn template_vault(label: &str) -> TestVault {
    TestVault::with_files(
        label,
        &[
            (
                "Templates.md",
                b"---\nid: templates\nkind: templates\n---\n",
            ),
            (
                "Templates/Meeting.md",
                b"---\nid: meeting\n---\nHello {{title}}.\n",
            ),
        ],
    )
}

#[test]
fn apply_template_takes_a_key_and_is_a_call_of_a_batch() {
    let v = template_vault("batch-template");
    let cli = v.cli_as("claude");
    let apply_template = || {
        cli.run_write(&[
            "template",
            "apply",
            "Templates/Meeting.md",
            "--title",
            "Review",
            "--idempotency-key",
            "claude:conv-4:1",
        ])
    };
    let first = apply_template();
    first.expect("applied", None);
    let landed = v.snapshot();
    let journal_after_first = journal(&v);
    let second = apply_template();
    second.expect("applied", None);
    assert_eq!(
        second.get("/replayed"),
        &json!(true),
        "{}",
        second.describe()
    );
    assert_eq!(second.get("/id"), first.get("/id"));
    assert_eq!(v.snapshot(), landed, "the second call wrote nothing");
    assert_eq!(journal(&v), journal_after_first);

    let batch = json!([
        { "tool": "apply_template", "arguments": { "template": "Templates/Meeting.md", "title": "Standup" } },
    ]);
    let (code, reply) = apply(&v, &batch, None);
    assert_eq!(code, 0, "{reply}");
    assert_eq!(reply["outcome"], "applied", "{reply}");
    let standup = reply["results"][0]["path"]
        .as_str()
        .expect("the new page's path");
    assert!(v.read_text(standup).contains("Hello Standup."), "{standup}");
}

// ---- a keyed single write is a batch of one: the lookup is under the vault lock, the record is the commit point ----

fn keyed_vault(label: &str) -> TestVault {
    const DATABASE: &str = r#"{"properties":[{"id":"status","name":"Status","type":"select","options":[{"id":"applied","name":"Applied","color":"gray"},{"id":"done","name":"Done","color":"gray"}]},{"id":"notes","name":"Notes","type":"text"}],"views":[]}"#;
    let page = |id: &str| format!("---\nid: {id}\n---\nbody of {id}\n");
    let database = |id: &str| format!("---\nid: {id}\nkind: database\ndatabase: {DATABASE}\n---\n");
    let files: Vec<(String, Vec<u8>)> = [
        ("Parent.md", page("kparent")),
        ("Edit.md", page("kedit")),
        ("Append.md", page("kappend")),
        ("Trash.md", page("ktrash")),
        ("Tags.md", page("ktags")),
        ("Move.md", page("kmove")),
        ("Rename.md", page("krename")),
        ("Restore.md", page("krestore")),
        ("Revert.md", page("krevert")),
        ("Settings.md", page("ksettings")),
        (
            "Errand.md",
            "---\nid: kerrand\n---\n- [ ] Buy stamps\n".into(),
        ),
        (
            "Tasks.md",
            "---\nid: ktasks\n---\n- [ ] Visit the pier\n".into(),
        ),
        ("Untrash.md", page("kuntrash")),
        ("Opps.md", database("kopps")),
        ("Schema Add.md", database("kadd")),
        ("Schema Update.md", database("kupdate")),
        ("Schema View.md", database("kview")),
        (
            "Templates.md",
            "---\nid: templates\nkind: templates\n---\n".into(),
        ),
        (
            "Templates/Meeting.md",
            "---\nid: meeting\n---\nHello {{title}}.\n".into(),
        ),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_owned(), text.into_bytes()))
    .collect();
    let borrowed: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    TestVault::with_files(label, &borrowed)
}

/// Every tool that takes an `idempotency_key`: its name and the arguments of one call (without the key).
fn keyed_calls(v: &TestVault, row: &str, restore_to: &str) -> Vec<(&'static str, Value)> {
    let hash = |page: &str| v.hash(page);
    let before_change = hash("Revert.md");
    v.cli_as("claude")
        .edit_content("Revert.md", &before_change, "a change to undo")
        .expect("applied", None);
    vec![
        ("create_page", json!({ "title": "Keyed new page" })),
        (
            "edit_page",
            json!({ "page": "Edit.md", "base_revision": hash("Edit.md"), "content": "edited body" }),
        ),
        (
            "append_to_page",
            json!({ "page": "Append.md", "base_revision": hash("Append.md"), "content": "- [ ] appended" }),
        ),
        (
            "trash_page",
            json!({ "page": "Trash.md", "base_revision": hash("Trash.md") }),
        ),
        ("todays_note", json!({ "date": "2026-12-08" })),
        (
            "reschedule_task",
            json!({ "page": "Tasks.md", "base_revision": hash("Tasks.md"), "index": 0, "due": "2026-12-09" }),
        ),
        (
            "update_row",
            json!({ "row": row, "base_revision": hash(row), "properties": { "Status": "Done" } }),
        ),
        (
            "update_page_tags",
            json!({ "page": "Tags.md", "base_revision": hash("Tags.md"), "mode": "add", "tags": ["keyed"] }),
        ),
        (
            "restore_page",
            json!({ "page": "Restore.md", "revision": restore_to }),
        ),
        (
            "add_attachment",
            json!({ "name": "keyed.html", "content": "<p>keyed</p>" }),
        ),
        (
            "create_row",
            json!({ "database": "Opps.md", "properties": { "Status": "Applied" }, "title": "Keyed row" }),
        ),
        (
            "upsert_row",
            json!({ "database": "Opps.md", "match": { "property": "Notes", "value": "upserted" }, "properties": { "Status": "Done" } }),
        ),
        (
            "move_page",
            json!({ "page": "Move.md", "base_revision": hash("Move.md"), "parent": "Parent.md" }),
        ),
        (
            "rename_page",
            json!({ "page": "Rename.md", "base_revision": hash("Rename.md"), "title": "Renamed" }),
        ),
        ("untrash_page", json!({ "page": ".trash/Untrash.md" })),
        (
            "add_property",
            json!({ "database": "Schema Add.md", "base_revision": hash("Schema Add.md"), "name": "Priority", "type": "text" }),
        ),
        (
            "update_property",
            json!({ "database": "Schema Update.md", "base_revision": hash("Schema Update.md"), "property": "Notes", "name": "Remarks" }),
        ),
        (
            "save_view",
            json!({ "database": "Schema View.md", "base_revision": hash("Schema View.md"), "view": "Everything", "type": "table" }),
        ),
        (
            "create_database",
            json!({ "title": "Keyed base", "properties": [{ "name": "Item ID", "type": "id" }] }),
        ),
        (
            "apply_template",
            json!({ "template": "Templates/Meeting.md", "title": "Keyed meeting" }),
        ),
        ("duplicate_page", json!({ "page": "Parent.md" })),
        (
            "update_page_settings",
            json!({ "page": "Settings.md", "base_revision": hash("Settings.md"), "icon": "📌" }),
        ),
        ("save_template", json!({ "page": "Settings.md" })),
        (
            "create_template",
            json!({ "database": "Opps.md", "title": "Keyed template" }),
        ),
        (
            "complete_task",
            json!({ "page": "Errand.md", "base_revision": hash("Errand.md"), "index": 0 }),
        ),
        (
            "revert_change",
            json!({ "page": "Revert.md", "from": before_change, "to": hash("Revert.md") }),
        ),
        (
            "apply_batch",
            json!({ "calls": [
            { "tool": "create_page", "arguments": { "title": "Batch parent" } },
            { "tool": "create_page", "arguments": { "title": "Batch child", "parent": { "$ref": "0.id" } } },
        ] }),
        ),
    ]
}

#[test]
fn every_tool_that_takes_a_key_writes_nothing_the_second_time() {
    let v = keyed_vault("batch-every-key");
    let cli = v.cli_as("claude");
    let row = cli.run_write(&[
        "db",
        "create-row",
        "Opps.md",
        "--properties",
        r#"{"Status":"Applied"}"#,
        "--title",
        "Row one",
    ]);
    row.expect("applied", None);
    let row = row.json["path"]
        .as_str()
        .expect("the row's path")
        .to_owned();
    let restore_to = v.hash("Restore.md");
    cli.edit_content("Restore.md", &restore_to, "a second revision")
        .expect("applied", None);
    cli.run_write(&[
        "page",
        "trash",
        "Untrash.md",
        "--base-revision",
        &v.hash("Untrash.md"),
    ])
    .expect("applied", None);
    let mut mcp = v.mcp_granted("claude");
    let tools: std::collections::BTreeSet<String> = mcp
        .tools_list()
        .into_iter()
        .filter(|tool| {
            let listed = mcp.request("tools/list", json!({}));
            listed["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == tool.as_str())
                .is_some_and(|t| {
                    t["inputSchema"]["properties"]
                        .get("idempotency_key")
                        .is_some()
                })
        })
        .collect();

    let calls = keyed_calls(&v, &row, &restore_to);
    let covered: std::collections::BTreeSet<String> =
        calls.iter().map(|(tool, _)| tool.to_string()).collect();
    assert_eq!(
        covered, tools,
        "a replay test for each tool that takes a key, and no other"
    );
    for (tool, mut arguments) in calls {
        arguments["idempotency_key"] = json!(format!("claude:conv-5:{tool}"));
        let first = mcp.call(tool, arguments.clone());
        assert_eq!(first.is_error, Some(false), "{tool}: {}", first.describe());
        assert!(
            first.get("/replayed").is_null(),
            "{tool}: {}",
            first.describe()
        );
        let landed = v.snapshot();
        let journal_after_first = journal(&v);
        let second = mcp.call(tool, arguments);
        assert_eq!(
            second.is_error,
            Some(false),
            "{tool}: {}",
            second.describe()
        );
        assert_eq!(
            second.get("/replayed"),
            &json!(true),
            "{tool}: {}",
            second.describe()
        );
        let mut replayed = second.json.clone();
        replayed.as_object_mut().unwrap().remove("replayed");
        assert_eq!(replayed, first.json, "{tool}: the first reply, whole");
        assert_eq!(
            v.snapshot(),
            landed,
            "{tool}: the second call wrote nothing"
        );
        assert_eq!(
            journal(&v),
            journal_after_first,
            "{tool}: and journaled nothing"
        );
    }
}

#[test]
fn the_sync_hold_tools_take_no_key() {
    let v = vault("batch-hold-key");
    let mut mcp = v.mcp("claude");
    let listed = mcp.request("tools/list", json!({}));
    for tool in ["sync_hold", "sync_release"] {
        let schema = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap_or_else(|| panic!("{tool} is listed"))["inputSchema"]
            .clone();
        assert!(
            schema["properties"].get("idempotency_key").is_none(),
            "{tool}: {schema}"
        );
        assert_eq!(
            schema["additionalProperties"],
            json!(false),
            "{tool}: {schema}"
        );
    }
    let hold = mcp.call(
        "sync_hold",
        json!({ "reason": "keyed", "minutes": 5, "idempotency_key": "claude:conv-6:hold" }),
    );
    assert_eq!(hold.is_error, Some(true), "{}", hold.describe());
    assert_eq!(hold.code(), Some("invalid"), "{}", hold.describe());
    let release = mcp.call(
        "sync_release",
        json!({ "idempotency_key": "claude:conv-6:release" }),
    );
    assert_eq!(release.is_error, Some(true), "{}", release.describe());
    assert_eq!(release.code(), Some("invalid"), "{}", release.describe());
    let held = mcp.call("sync_hold", json!({ "reason": "plain", "minutes": 5 }));
    assert_eq!(
        held.is_error,
        Some(false),
        "the refusals took no hold: {}",
        held.describe()
    );
}

fn edit_command(v: &TestVault, base: &str, key: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_basa"));
    command
        .args([
            "page",
            "append",
            "A.md",
            "--base-revision",
            base,
            "--content",
            "- [ ] filed once",
        ])
        .args(["--idempotency-key", key, "--writer", "claude", "--vault"])
        .arg(&v.vault)
        .env("BASA_STATE_DIR", &v.state)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// The `commit` lines of the journal for `path`.
fn commits_of(v: &TestVault, path: &str) -> usize {
    let needle = format!("\"path\":\"{path}\"");
    journal(v)
        .lines()
        .filter(|line| line.contains("\"phase\":\"commit\"") && line.contains(&needle))
        .count()
}

#[test]
fn two_processes_with_one_key_write_once() {
    for round in 0..16 {
        let v = vault(&format!("batch-race-{round}"));
        let base = v.hash("A.md");
        let key = format!("claude:conv-8:{round}");
        let children: Vec<_> = (0..2)
            .map(|_| edit_command(&v, &base, &key).spawn().unwrap())
            .collect();
        let replies: Vec<Value> = children
            .into_iter()
            .map(|child| {
                let output = child.wait_with_output().unwrap();
                assert_eq!(
                    output.status.code(),
                    Some(0),
                    "round {round}: {}",
                    String::from_utf8_lossy(&output.stdout)
                );
                reply_of(&output)
            })
            .collect();
        for reply in &replies {
            assert_eq!(reply["outcome"], "applied", "round {round}: {reply}");
        }
        let replays = replies
            .iter()
            .filter(|reply| reply.get("replayed") == Some(&json!(true)))
            .count();
        assert_eq!(
            replays, 1,
            "round {round}: one writes, the other is answered from its receipt: {replies:?}"
        );
        assert_eq!(
            v.read_text("A.md").matches("filed once").count(),
            1,
            "round {round}"
        );
        assert_eq!(
            commits_of(&v, "A.md"),
            1,
            "round {round}: one effect in the journal"
        );
        assert!(v.conflict_copies("").is_empty(), "round {round}");
    }
}

#[test]
fn a_keyed_single_write_killed_at_any_point_is_written_once_when_repeated() {
    for point in [
        "intent_before_rename",
        "intent_before_dir_sync",
        "effects:0",
        "effects_done",
    ] {
        let v = vault("batch-single-kill");
        let base = v.hash("A.md");
        let key = "claude:conv-9:0";
        let killed = edit_command(&v, &base, key)
            .env("BASA_BATCH_FAULT", point)
            .output()
            .unwrap();
        assert!(
            killed.status.code().is_none(),
            "{point}: it was to abort, it exited {:?}",
            killed.status
        );
        let output = edit_command(&v, &base, key).output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(0),
            "{point}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let reply = reply_of(&output);
        assert_eq!(reply["outcome"], "applied", "{point}: {reply}");
        let landed_before_the_kill = point != "intent_before_rename";
        assert_eq!(
            reply.get("replayed") == Some(&json!(true)),
            landed_before_the_kill,
            "{point}: {reply}"
        );
        assert_eq!(
            v.read_text("A.md").matches("filed once").count(),
            1,
            "{point}: one effect, never two"
        );
        assert_eq!(commits_of(&v, "A.md"), 1, "{point}: one commit line");
        let landed = v.snapshot();
        let journal_after = journal(&v);
        let again = edit_command(&v, &v.hash("A.md"), key).output().unwrap();
        assert_eq!(reply_of(&again)["replayed"], true, "{point}");
        assert_eq!(v.snapshot(), landed, "{point}");
        assert_eq!(journal(&v), journal_after, "{point}");
    }
}

/// Through `basa mcp`: the key a client builds from the filing prompt's own instruction, sent twice with
/// one turn's writes, files the turn once.
#[test]
fn filing_a_turn_twice_with_the_keys_of_the_filing_prompt_writes_nothing_the_second_time() {
    let v = TestVault::empty("batch-filing");
    let mut mcp = v.mcp("claude");
    let prompt = mcp.request(
        "prompts/get",
        json!({ "name": "file_conversation", "arguments": {
            "conversation": "You: Which plan?\nclaude: The CLI first.", "app": "claude", "model": "test-model" } }),
    );
    let text = prompt["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{prompt}"));
    let template = "idempotency_key = <app>:<conversation id>:<turn index>";
    assert!(text.contains(template), "{text}");
    assert!(
        !text.contains("omit the unsupported"),
        "the prompt no longer lets a client leave the key out: {text}"
    );
    let key = "claude:conv-77:0";

    // step 3: look for a topic page, then file the turn's statements, all of them in one batch under the turn's key
    let found = mcp.call("search_pages", json!({ "query": "Topics" }));
    found.expect_read();
    let turn = json!({ "calls": [
        { "tool": "create_page", "arguments": { "title": "Topics" } },
        { "tool": "create_page", "arguments": {
            "title": "Plans", "parent": { "$ref": "0.id" },
            "content": "The CLI goes first. [[2026-12-08 Which plan?#^turn-0]]" } },
    ], "idempotency_key": key });
    let first = mcp.call("apply_batch", turn.clone());
    first.expect("applied", None);
    assert!(first.get("/replayed").is_null(), "{}", first.describe());
    let landed = v.snapshot();
    let journal_after_first = journal(&v);
    assert!(
        landed.keys().any(|path| path.ends_with("Plans.md")),
        "{landed:?}"
    );

    let second = mcp.call("apply_batch", turn);
    second.expect("applied", None);
    assert_eq!(
        second.get("/replayed"),
        &json!(true),
        "{}",
        second.describe()
    );
    assert_eq!(second.get("/results"), first.get("/results"));
    assert_eq!(
        v.snapshot(),
        landed,
        "the second filing left every file as it was"
    );
    assert_eq!(
        journal(&v),
        journal_after_first,
        "and wrote nothing to the journal"
    );
}

// ---- a keyed call that committed a conflict copy keeps its key ----

/// `A.md` after another writer's edit, and the revision a stale writer still holds: a keyed `edit_page` against that
/// revision overlaps the newer edit and is kept as a conflict copy.
fn conflicting_vault(label: &str) -> (TestVault, String) {
    let v = vault(label);
    let stale = v.hash("A.md");
    v.cli_as("chatgpt")
        .edit_content("A.md", &stale, "# A\n\nmine\n")
        .expect("applied", None);
    (v, stale)
}

fn conflicting_edit(v: &TestVault, stale: &str, key: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_basa"));
    command
        .args(["page", "edit", "A.md", "--base-revision", stale])
        .args(["--content", "# A\n\ntheirs\n", "--on-conflict", "copy"])
        .args(["--idempotency-key", key, "--writer", "claude", "--vault"])
        .arg(&v.vault)
        .env("BASA_STATE_DIR", &v.state)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// The `commit` lines of the journal that write a conflict copy.
fn copy_commits(v: &TestVault) -> usize {
    journal(v)
        .lines()
        .filter(|line| line.contains("\"phase\":\"commit\"") && line.contains(" (conflict "))
        .count()
}

#[test]
fn a_keyed_write_that_ended_in_a_conflict_copy_is_remembered() {
    let (v, stale) = conflicting_vault("batch-key-conflict");
    let first = conflicting_edit(&v, &stale, KEY).output().unwrap();
    let first_reply = reply_of(&first);
    assert_eq!(first.status.code(), Some(3), "{first_reply}");
    assert_eq!(first_reply["outcome"], "conflict", "{first_reply}");
    assert!(first_reply.get("replayed").is_none(), "{first_reply}");
    assert_eq!(v.conflict_copies("").len(), 1, "one copy was written");
    assert_eq!(copy_commits(&v), 1);
    let landed = v.snapshot();
    let journal_after_first = journal(&v);

    let second = conflicting_edit(&v, &stale, KEY).output().unwrap();
    let second_reply = reply_of(&second);
    assert_eq!(second.status.code(), Some(3), "{second_reply}");
    assert_eq!(second_reply["replayed"], true, "{second_reply}");
    let mut replayed = second_reply.clone();
    replayed.as_object_mut().unwrap().remove("replayed");
    assert_eq!(replayed, first_reply, "the first reply, whole");
    assert_eq!(v.conflict_copies("").len(), 1, "no second copy");
    assert_eq!(v.snapshot(), landed, "the second call wrote nothing");
    assert_eq!(journal(&v), journal_after_first, "and journaled nothing");
    assert_eq!(copy_commits(&v), 1, "one journal entry for the copy");
}

#[test]
fn a_keyed_call_that_committed_nothing_is_not_remembered() {
    let v = keyed_vault("batch-key-nothing");
    let cli = v.cli_as("claude");
    let row = cli.run_write(&[
        "db",
        "create-row",
        "Opps.md",
        "--properties",
        r#"{"Status":"Applied"}"#,
        "--title",
        "Row one",
    ]);
    row.expect("applied", None);
    let row = row.json["path"].as_str().unwrap().to_owned();
    let update = |properties: &str| {
        cli.run_write(&[
            "db",
            "update-row",
            &row,
            "--base-revision",
            &v.hash(&row),
            "--properties",
            properties,
            "--idempotency-key",
            "claude:conv-3:1",
        ])
    };
    let before = v.snapshot();
    let journal_before = journal(&v);
    let refused = update(r#"{"No such property":"x"}"#);
    refused.expect("rejected", Some("invalid"));
    assert_ne!(
        refused.reason(),
        Some("idempotency_mismatch"),
        "{}",
        refused.describe()
    );
    assert_eq!(v.snapshot(), before, "the refusal changed no file");
    assert_eq!(journal(&v), journal_before, "and wrote no journal line");

    // no receipt exists, so the same key with corrected arguments is a new call and runs
    let corrected = update(r#"{"Status":"Done"}"#);
    corrected.expect("applied", None);
    assert!(
        corrected.get("/replayed").is_null(),
        "{}",
        corrected.describe()
    );
    assert!(v.read_text(&row).contains("Done"), "the corrected call ran");

    // and now it is remembered
    let again = update(r#"{"Status":"Done"}"#);
    assert_eq!(again.get("/replayed"), &json!(true), "{}", again.describe());
}

#[test]
fn a_conflict_copy_write_killed_after_its_effects_is_written_once_when_repeated() {
    for point in ["effects_done", "effects:0", "intent_before_dir_sync"] {
        let (v, stale) = conflicting_vault("batch-key-conflict-kill");
        let killed = conflicting_edit(&v, &stale, KEY)
            .env("BASA_BATCH_FAULT", point)
            .output()
            .unwrap();
        assert!(
            killed.status.code().is_none(),
            "{point}: it was to abort, it exited {:?}",
            killed.status
        );
        let retry = conflicting_edit(&v, &stale, KEY).output().unwrap();
        let reply = reply_of(&retry);
        assert_eq!(retry.status.code(), Some(3), "{point}: {reply}");
        assert_eq!(reply["outcome"], "conflict", "{point}: {reply}");
        assert_eq!(
            reply["replayed"], true,
            "{point}: the batch record was durable, so the retry is answered from its receipt: {reply}"
        );
        assert_eq!(
            v.conflict_copies("").len(),
            1,
            "{point}: one copy, never two"
        );
        assert_eq!(copy_commits(&v), 1, "{point}: one journal entry");
        let landed = v.snapshot();
        let again = conflicting_edit(&v, &stale, KEY).output().unwrap();
        assert_eq!(reply_of(&again)["replayed"], true, "{point}");
        assert_eq!(v.snapshot(), landed, "{point}");
    }
}
