//! The calls of an agent that reads and writes through the hub's HTTP door: `POST /v1/call/<tool>` on a local hub with an
//! agent token named `agent`. They update a database row with a base revision, append to and create pages, refuse an
//! unknown select option, store an attachment, edit a page with several operations against one revision, and replace a
//! closed `<details>` toggle that another writer opened in between.
//!
//! Each write is checked where it lands: in the file, in the journal and in the page's history, under the writer
//! `agent`.

use super::doors::{Caller, Hub, Obs, WRITER};
use super::script::{Rec, rev};
use crate::support::{TestVault, fixture, sha256_hex};
use serde_json::{Value, json};
use std::path::Path;

const TRACKER: &str = "Opportunities.md";
const ROW: &str = "Opportunities/Fictional Company 01.md";
const PAGE: &str = "Job Applications.md";
const OLD_DASHBOARD: &str = "attachments/application-dashboard-2026-12-01-1829.html";
const NEW_DASHBOARD_NAME: &str = "application-dashboard-2026-12-06-0900.html";

/// The Job Applications page as the import left it: the dashboard as a link,
/// then the snapshot and counts paragraphs, open.
const JOB_APPLICATIONS: &str = "---
id: job-applications
---
# Job Applications

## Dashboard

[application-dashboard-2026-12-01-1829.html](attachments/application-dashboard-2026-12-01-1829.html)

**Snapshot of 1 December 2026, 18:29 KST**: 141 applications.

**Counts behind this dashboard** (1 December 2026): 3 closed, 8 open.

## Method

Counts come from the tracker.
";

/// The vault of the replay: the tracker fixture and the Job Applications page.
pub fn vault(label: &str) -> TestVault {
    let v = TestVault::from_dir(label, &fixture("vaults/tracker/input"));
    v.write(PAGE, JOB_APPLICATIONS.as_bytes());
    v.write(OLD_DASHBOARD, b"<!doctype html><title>Old</title>");
    v
}

/// Every file of the vault by path with its SHA-256, without `.git` (the hub's own commits change
/// it while a call runs).
fn vault_files(root: &Path) -> std::collections::BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if entry.file_name() == ".git" {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else if let Ok(bytes) = std::fs::read(&path) {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, sha256_hex(&bytes));
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// Every committed journal line of the vault's state: `(path, new revision, writer)`.
pub fn journal_commits(state: &Path) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let Ok(vaults) = std::fs::read_dir(state.join("vaults")) else {
        return out;
    };
    for vault in vaults.flatten() {
        let Ok(files) = std::fs::read_dir(vault.path().join("journal")) else {
            continue;
        };
        for file in files.flatten() {
            for line in std::fs::read_to_string(file.path())
                .unwrap_or_default()
                .lines()
            {
                let Ok(l) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if l["phase"] == "commit" {
                    let text = |k: &str| l[k].as_str().unwrap_or("").to_string();
                    out.push((text("path"), text("new"), text("writer")));
                }
            }
        }
    }
    out
}

/// The writes the agent makes; with `keyed` each carries its own `idempotency_key`.
const WRITES: [&str; 5] = [
    "update_row",
    "append_to_page",
    "create_page",
    "add_attachment",
    "edit_page",
];

/// The hub's HTTP door as `agent` over a hub this replay owns.
struct HttpDoor<'a> {
    hub: &'a Hub,
    /// Add `idempotency_key` to every write, a new one for each call.
    keyed: bool,
    calls: u32,
}

impl Caller for HttpDoor<'_> {
    fn label(&self) -> &'static str {
        "http"
    }
    fn call(&mut self, tool: &str, args: &Value) -> Obs {
        let mut args = args.clone();
        if self.keyed && WRITES.contains(&tool) {
            self.calls += 1;
            args["idempotency_key"] = json!(format!("agent:replay:{}", self.calls));
        }
        let (status, reply) = self.hub.call_as(WRITER, tool, &args);
        Obs {
            signal: json!({ "status": status }),
            reply,
            problem: None,
        }
    }
    fn tools_list(&mut self) -> Option<Value> {
        None
    }
}

struct Replay<'a> {
    rec: Rec<'a>,
    hub: &'a Hub,
    v: &'a TestVault,
}

impl Replay<'_> {
    #[track_caller]
    fn call(&mut self, id: &str, tool: &str, args: Value) -> Value {
        self.rec.call(id, tool, args)
    }

    #[track_caller]
    fn applied(&self, reply: &Value, id: &str) {
        assert_eq!(reply["outcome"], "applied", "{id}: {reply}");
        let path = reply["path"].as_str().unwrap();
        let revision = rev(reply);
        assert_eq!(
            self.v.hash(path),
            revision,
            "{id}: the file {path} holds the revision of the reply"
        );
        let landed = journal_commits(&self.v.state);
        assert!(
            landed
                .iter()
                .any(|(p, new, w)| p == path && *new == revision && w == WRITER),
            "{id}: no committed journal record of {path} at {revision} by {WRITER}: {landed:?}"
        );
    }

    #[track_caller]
    fn by_writer(&mut self, id: &str, page: &str, writer: &str) {
        let history = self.call(id, "page_history", json!({ "page": page }));
        let writers: Vec<&str> = history["versions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|x| x["writer"].as_str())
            .collect();
        assert!(
            writers.contains(&writer),
            "{id}: {writer} is not in the history of {page}: {history}"
        );
    }
}

/// Runs the replay; returns the calls in the order made. Assertion failures are the test's.
pub fn replay(label: &str) -> super::script::Run {
    run_replay(label, false)
}

/// The same replay with an `idempotency_key` on every write: each lands as it does without one.
pub fn replay_keyed(label: &str) -> super::script::Run {
    run_replay(label, true)
}

fn run_replay(label: &str, keyed: bool) -> super::script::Run {
    let hub = Hub::start_with(vault(label), &["scribe"]);
    let mut door = HttpDoor {
        hub: &hub,
        keyed,
        calls: 0,
    };
    let mut r = Replay {
        rec: Rec::new(&mut door),
        hub: &hub,
        v: &hub.v,
    };
    steps(&mut r);
    r.rec.run
}

fn steps(r: &mut Replay) {
    let v = r.v;
    // ---- the database rows: find, read, update, append, create ----
    // find: the tracker's rows filtered by a property (the posting URL, then the role)
    let found = r.call("find.by_posting_url", "list_rows", json!({
        "database": TRACKER,
        "filter": [{ "property": "Posting URL", "op": "is", "value": "https://example.com/jobs/1" }] }));
    let rows = found["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{found}");
    assert_eq!(rows[0]["path"], ROW, "{found}");
    let by_role = r.call(
        "find.by_role",
        "list_rows",
        json!({
        "database": TRACKER,
        "filter": [{ "property": "Role", "op": "is", "value": "Example role 01" }] }),
    );
    assert_eq!(by_role["rows"].as_array().unwrap().len(), 1, "{by_role}");

    // get: the read before every write
    let read = r.call("get.row", "read_page", json!({ "page": ROW }));
    let r0 = rev(&read);
    assert_eq!(r0, v.hash(ROW));
    assert_eq!(read["properties"]["Status"], "Researching", "{read}");

    // apply: update_row with the base just read and on_conflict reject
    let applied = r.call("apply.update_row", "update_row", json!({
        "row": ROW, "base_revision": r0, "on_conflict": "reject",
        "properties": { "Status": "Applied", "Stage Detail": "Application sent", "Pipeline Temperature": "Hot",
            "Next Action": "Wait for a reply", "Next Action Date": "2026-12-13", "Applied Date": "2026-12-06",
            "Evidence Status": "Verified", "Evidence Link": "https://example.com/mail/1" } }));
    r.applied(&applied, "apply.update_row");
    let r1 = rev(&applied);
    let text = v.read_text(ROW);
    assert!(
        text.contains("\"Status\": \"Applied\"") && text.contains("2026-12-13"),
        "{text}"
    );

    // a stale base with on_conflict reject: rejected, code conflict, the file stays
    let stale = r.call("apply.update_row_stale", "update_row", json!({
        "row": ROW, "base_revision": r0, "on_conflict": "reject", "properties": { "Status": "Interview" } }));
    assert_eq!(
        (stale["outcome"].as_str(), stale["code"].as_str()),
        (Some("rejected"), Some("conflict")),
        "{stale}"
    );
    assert_eq!(v.hash(ROW), r1, "a refused stale write changed the row");

    // the dated evidence paragraph
    let appended = r.call(
        "apply.append_evidence",
        "append_to_page",
        json!({
        "page": ROW, "base_revision": r1, "on_conflict": "reject",
        "content": "Status update 2026-12-06: Applied, source Gmail message 19f3a1." }),
    );
    r.applied(&appended, "apply.append_evidence");
    assert!(
        v.read_text(ROW)
            .trim_end()
            .ends_with("source Gmail message 19f3a1.")
    );
    r.by_writer("apply.row_history", ROW, WRITER);

    // create: one compact Applied row under the tracker, with properties
    let created = r.call("create.row", "create_page", json!({
        "title": "Agent Example Co", "parent": TRACKER,
        "properties": { "Status": "Applied", "Priority": "High", "Role": "Platform engineer", "Source": "Gmail",
            "Role Family": "Engineering", "Company Tier": "Tier 1", "Posting URL": "https://example.com/jobs/agent",
            "Applied Date": "2026-12-06" },
        "content": "Status update 2026-12-06: row created from receipt." }));
    r.applied(&created, "create.row");
    let created_path = created["path"].as_str().unwrap().to_string();
    assert!(
        created_path.starts_with("Opportunities/") && v.exists(&created_path),
        "{created}"
    );
    let again = r.call(
        "create.row_read_back",
        "read_page",
        json!({ "page": created_path }),
    );
    assert_eq!(again["properties"]["Status"], "Applied", "{again}");
    assert_eq!(again["parent"]["path"], TRACKER, "{again}");
    // an option the schema lacks is refused, as unknown_option, and nothing is written
    let before = vault_files(&v.vault);
    let refused = r.call(
        "create.unknown_option",
        "create_page",
        json!({
        "title": "Agent Unknown Option", "parent": TRACKER, "properties": { "Status": "Phoned" } }),
    );
    assert_eq!(
        (refused["outcome"].as_str(), refused["code"].as_str()),
        (Some("rejected"), Some("invalid")),
        "{refused}"
    );
    assert_eq!(refused["detail"]["reason"], "unknown_option", "{refused}");
    assert!(
        refused["detail"]["options"]
            .as_array()
            .is_some_and(|o| !o.is_empty()),
        "{refused}"
    );
    assert_eq!(
        vault_files(&v.vault),
        before,
        "a refused create changed the vault"
    );

    // ---- the dashboard: a file, then one edit of the page against one revision ----
    let html = "<!doctype html><title>Dashboard</title><body><h1>141 applications</h1></body>";
    let attachment = r.call(
        "dashboard.add_attachment",
        "add_attachment",
        json!({ "name": NEW_DASHBOARD_NAME, "content": html }),
    );
    assert_eq!(
        attachment["path"],
        format!("attachments/{NEW_DASHBOARD_NAME}"),
        "{attachment}"
    );
    assert_eq!(v.read_text(attachment["path"].as_str().unwrap()), html);
    assert_eq!(attachment["revision"], sha256_hex(html.as_bytes()));

    let page = r.call(
        "dashboard.read_blocks",
        "read_page",
        json!({ "page": PAGE, "format": "blocks" }),
    );
    let p0 = rev(&page);
    let blocks = page["blocks"].as_array().unwrap();
    let md = |needle: &str| {
        blocks
            .iter()
            .find(|b| b["markdown"].as_str().is_some_and(|m| m.contains(needle)))
            .unwrap_or_else(|| panic!("no block with {needle}: {page}"))
    };
    let snapshot = md("Snapshot of 1 December");
    let counts = md("Counts behind this dashboard");
    let old_link = md("application-dashboard-2026-12-01-1829.html");
    let dash = json!({ "heading_path": ["Job Applications", "Dashboard"] });
    let toggle = "<details>\n<summary>Snapshot notes · 6 December 2026, 09:00 KST</summary>\n\n**Snapshot of 6 December 2026, 09:00 KST**: 142 applications.\n\n**Counts behind this dashboard** (6 December 2026): 3 closed, 9 open.\n\n</details>";
    let edited = r.call("dashboard.edit_page_one_revision", "edit_page", json!({
        "page": PAGE, "base_revision": p0, "on_conflict": "reject",
        "ops": [
            // the new embed right under the section heading
            { "op": "insert_after", "target": dash, "markdown": format!("[{NEW_DASHBOARD_NAME}](attachments/{NEW_DASHBOARD_NAME})") },
            // the old one stays, under a "Previous snapshot" label
            { "op": "replace", "target": old_link["address"], "markdown": "Previous snapshot · 1 December 2026, 18:29 KST: [application-dashboard-2026-12-01-1829.html](attachments/application-dashboard-2026-12-01-1829.html)" },
            // the two open paragraphs become one closed toggle; the counts block goes
            { "op": "replace", "target": snapshot["address"], "markdown": toggle },
            { "op": "delete", "target": counts["address"] }
        ] }));
    r.applied(&edited, "dashboard.edit_page_one_revision");
    assert_eq!(edited["results"].as_array().unwrap().len(), 4, "{edited}");
    let text = v.read_text(PAGE);
    let new_link = format!("[{NEW_DASHBOARD_NAME}](attachments/{NEW_DASHBOARD_NAME})");
    let at = |s: &str| {
        text.find(s)
            .unwrap_or_else(|| panic!("{s:?} is not in the page:\n{text}"))
    };
    assert!(
        at("## Dashboard") < at(&new_link)
            && at(&new_link) < at("Previous snapshot")
            && at("Previous snapshot") < at("<details>"),
        "{text}"
    );
    assert!(
        !text.contains("**Counts behind this dashboard** (1 December"),
        "the counts paragraph is deleted:\n{text}"
    );
    assert!(
        text.contains("Snapshot notes · 6 December 2026, 09:00 KST") && text.contains("## Method"),
        "{text}"
    );

    // the same stale-by-one-revision rule: the old base cannot be reused for another edit
    let stale_edit = r.call("dashboard.edit_page_stale_reject", "edit_page", json!({
        "page": PAGE, "base_revision": p0, "on_conflict": "reject",
        "ops": [{ "op": "replace", "target": snapshot["address"], "markdown": "Overlapping text." }] }));
    assert_eq!(
        (stale_edit["outcome"].as_str(), stale_edit["code"].as_str()),
        (Some("rejected"), Some("conflict")),
        "{stale_edit}"
    );

    // ---- the toggle replaced as one block; another writer opened it in between ----
    let page = r.call(
        "toggle.read_blocks",
        "read_page",
        json!({ "page": PAGE, "format": "blocks" }),
    );
    let blocks = page["blocks"].as_array().unwrap();
    let details = blocks
        .iter()
        .find(|b| {
            b["markdown"]
                .as_str()
                .is_some_and(|m| m.starts_with("<details"))
        })
        .unwrap_or_else(|| panic!("no toggle in {page}"));
    assert!(
        details["markdown"]
            .as_str()
            .unwrap()
            .contains("<summary>Snapshot notes"),
        "{details}"
    );
    let t0 = rev(&page);
    let reopened = "<details open>\n<summary>Snapshot notes · 6 December 2026, 09:00 KST</summary>\n\n**Snapshot of 6 December 2026, 09:00 KST**: 142 applications.\n\n**Counts behind this dashboard** (6 December 2026): 3 closed, 9 open.\n\n</details>";
    let (status, opened) = r.hub.call_as("scribe", "edit_page", &json!({
        "page": PAGE, "base_revision": t0, "ops": [{ "op": "replace", "target": details["address"], "markdown": reopened }] }));
    assert_eq!(status, 200);
    assert_eq!(opened["outcome"], "applied", "{opened}");
    assert!(v.read_text(PAGE).contains("<details open>"));

    let page = r.call(
        "toggle.read_blocks_after_open",
        "read_page",
        json!({ "page": PAGE, "format": "blocks" }),
    );
    let t1 = rev(&page);
    let details = page["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| {
            b["markdown"]
                .as_str()
                .is_some_and(|m| m.starts_with("<details"))
        })
        .unwrap();
    assert!(
        details["markdown"]
            .as_str()
            .unwrap()
            .starts_with("<details open>"),
        "{details}"
    );
    let republished = "<details open>\n<summary>Snapshot notes · 6 December 2026, 21:35 KST</summary>\n\n**Snapshot of 6 December 2026, 21:35 KST**: 143 applications.\n\n**Counts behind this dashboard** (6 December 2026): 3 closed, 10 open.\n\n</details>";
    let replaced = r.call(
        "toggle.replace",
        "edit_page",
        json!({
        "page": PAGE, "base_revision": t1, "on_conflict": "reject",
        "ops": [{ "op": "replace", "target": details["address"], "markdown": republished }] }),
    );
    r.applied(&replaced, "toggle.replace");
    let text = v.read_text(PAGE);
    assert!(
        text.contains("21:35 KST")
            && text.contains("143 applications")
            && !text.contains("09:00 KST"),
        "{text}"
    );
    assert!(
        text.contains("<details open>") && text.contains("## Method"),
        "{text}"
    );
    // writes by `agent`: the page's history names the writer on each of them
    r.by_writer("toggle.history", PAGE, WRITER);
    r.by_writer("toggle.history_scribe", PAGE, "scribe");

    // ---- requests the door answers before a tool runs ----
    let token = r.hub.token.clone();
    let unknown = r
        .hub
        .server
        .post("/v1/call/no_such_tool", Some(&token), b"{}");
    r.rec.push(
        "http.unknown_tool",
        "no_such_tool",
        json!({}),
        json!({ "status": unknown.status }),
        unknown.json(),
    );
    let broken = r
        .hub
        .server
        .post("/v1/call/read_page", Some(&token), b"{not json");
    r.rec.push(
        "http.bad_json",
        "read_page",
        json!("<not json>"),
        json!({ "status": broken.status }),
        broken.json(),
    );
    let empty = r.hub.server.post("/v1/call/list_tags", Some(&token), b"");
    r.rec.push(
        "http.empty_body_is_no_arguments",
        "list_tags",
        json!({}),
        json!({ "status": empty.status }),
        empty.json(),
    );
}
