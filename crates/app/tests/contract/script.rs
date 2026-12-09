//! The scripted call set: every tool at least once on success, and every refusal class the docs
//! list (spec/AGENT-API.md section 3.7) that a vault can reach, run through each door over its
//! own copy of one fixture-built vault.

use super::doors::Caller;
use crate::support::{copy_dir, fixture};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// One call as a door answered it.
pub struct Entry {
    pub tool: String,
    /// The arguments as sent, with revisions and long text replaced (`record_args`).
    pub args: Value,
    pub signal: Value,
    pub reply: Value,
    pub problem: Option<String>,
}

/// The calls of one door, by id, in the order they were made.
pub struct Run {
    pub door: &'static str,
    pub entries: BTreeMap<String, Entry>,
    pub order: Vec<String>,
}

pub struct Rec<'a> {
    pub door: &'a mut (dyn Caller + Send),
    pub run: Run,
}

impl<'a> Rec<'a> {
    pub fn new(door: &'a mut (dyn Caller + Send)) -> Rec<'a> {
        let label = door.label();
        Rec {
            door,
            run: Run {
                door: label,
                entries: BTreeMap::new(),
                order: Vec::new(),
            },
        }
    }

    /// Keeps an answer that did not come through `Caller::call` (a request the door cannot express).
    #[track_caller]
    pub fn push(&mut self, id: &str, tool: &str, args: Value, signal: Value, reply: Value) {
        assert!(
            !self.run.entries.contains_key(id),
            "call id {id} used twice"
        );
        self.run.order.push(id.to_string());
        self.run.entries.insert(
            id.to_string(),
            Entry {
                tool: tool.into(),
                args: record_args(&args),
                signal,
                reply,
                problem: None,
            },
        );
    }

    /// Makes the call, keeps what the door answered under `id` and returns the reply.
    #[track_caller]
    pub fn call(&mut self, id: &str, tool: &str, args: Value) -> Value {
        assert!(
            !self.run.entries.contains_key(id),
            "call id {id} used twice"
        );
        let obs = self.door.call(tool, &args);
        let reply = obs.reply.clone();
        self.run.order.push(id.to_string());
        self.run.entries.insert(
            id.to_string(),
            Entry {
                tool: tool.into(),
                args: record_args(&args),
                signal: obs.signal,
                reply: obs.reply,
                problem: obs.problem,
            },
        );
        reply
    }
}

// ---- what is stored of a call, and what may differ between doors ----

fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `2026-12-06 093015` (the stamp of a conflict copy's name) with the digits of each field masked.
fn mask_stamps(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let stamp = i + 17 <= b.len()
            && b[i..i + 4].iter().all(u8::is_ascii_digit)
            && b[i + 4] == b'-'
            && b[i + 5..i + 7].iter().all(u8::is_ascii_digit)
            && b[i + 7] == b'-'
            && b[i + 8..i + 10].iter().all(u8::is_ascii_digit)
            && b[i + 10] == b' '
            && b[i + 11..i + 17].iter().all(u8::is_ascii_digit);
        if stamp {
            out.push_str("<stamp>");
            i += 17;
            // a copy made in the same second gets a number: `... 093015 2).md`
            let digits = b[i..]
                .iter()
                .skip(1)
                .take_while(|c| c.is_ascii_digit())
                .count();
            if b.get(i) == Some(&b' ') && digits > 0 && b.get(i + 1 + digits) == Some(&b')') {
                i += 1 + digits;
            }
        } else {
            // copy one char (the bytes after a stamp check are ASCII digits or the string's own text)
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// A page id or block id that Basa generated: not stable between runs.
fn generated_id(key: &str, s: &str) -> Option<&'static str> {
    let block = s.len() == 8
        && s.bytes()
            .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase());
    let page = s.len() == 16
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    match key {
        "block_id" if block => Some("<block id>"),
        "parent" | "page" | "row" | "database" | "focus" if page && !s.contains('.') => {
            Some("<page id>")
        }
        _ => None,
    }
}

/// The arguments as they are stored in the baseline: no revisions, no conflict-copy stamps, no
/// generated ids, long text as its size.
pub fn record_args(args: &Value) -> Value {
    match args {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| match v {
                    Value::String(s) if generated_id(k, s).is_some() => {
                        (k.clone(), json!(generated_id(k, s)))
                    }
                    Value::Array(items) if k == "resolves" => {
                        let mut names: Vec<Value> = items.iter().map(record_args).collect();
                        names.sort_by_key(std::string::ToString::to_string);
                        (k.clone(), Value::Array(names))
                    }
                    _ => (k.clone(), record_args(v)),
                })
                .collect(),
        ),
        Value::String(s) if is_hex64(s) => json!("<revision>"),
        Value::String(s) if s.len() > 200 => json!(format!("<{} bytes of text>", s.len())),
        Value::String(s) => json!(mask_stamps(s)),
        Value::Array(items) => Value::Array(items.iter().map(record_args).collect()),
        other => other.clone(),
    }
}

/// Keys whose values differ between two runs of the same call: scores (the index's float noise),
/// times, and the ids a process generates for pages that have none in their file.
const VOLATILE: &[&str] = &[
    "score",
    "t_ms",
    "time",
    "modified_at",
    "taken_ms",
    "expires_ms",
    "id",
    "page_id",
    "group",
    "source",
    "target",
];

/// `^` followed by the 8 characters of a generated block id, at the end of a line or text.
fn mask_block_ids(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let id = b[i] == b'^'
            && i + 9 <= b.len()
            && b[i + 1..i + 9]
                .iter()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
            && b.get(i + 9).is_none_or(|c| !c.is_ascii_alphanumeric());
        if id {
            out.push_str("^<block id>");
            i += 9;
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// A reply with what differs between two runs of one call masked: revisions, conflict-copy
/// stamps, generated ids and block ids, times, scores, and the observation class (a fresh
/// command-line process knows less than a long-running server).
pub fn comparable(value: &Value) -> Value {
    match value {
        Value::String(s) if is_hex64(s) => json!("<revision>"),
        Value::String(s) => json!(mask_block_ids(&mask_stamps(s))),
        Value::Array(items) => Value::Array(items.iter().map(comparable).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "class" | "against_class"))
                .map(|(k, v)| match v {
                    Value::String(_) | Value::Number(_) if VOLATILE.contains(&k.as_str()) => {
                        (k.clone(), json!("<volatile>"))
                    }
                    // a block id Basa generated (BID-4: 8 characters of [a-z0-9])
                    Value::String(id)
                        if (k == "block_id" || k == "replaced")
                            && id.len() == 8
                            && id
                                .bytes()
                                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()) =>
                    {
                        (k.clone(), json!("<block id>"))
                    }
                    _ => (k.clone(), comparable(v)),
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

// ---- the vault ----

const PROJECTS: &str = "---\nid: projdb\nkind: database\ndatabase:\n  properties:\n    - {id: hours, name: Total hours, type: rollup, decimals: 1, rollup: {relation: tasks, property: hrs, function: sum}}\n    - {id: tasks, name: Tasks, type: relation, relation: {database: taskdb, reverseOf: proj}}\n    - {id: budget, name: Budget, type: number}\n    - {id: twice, name: Twice, type: formula, result: number, formula: 'prop(\"Budget\") * 2'}\n  views: []\n---\n";
const TASKS: &str = "---\nid: taskdb\nkind: database\ndatabase:\n  properties:\n    - {id: proj, name: Project, type: relation, relation: {database: projdb}}\n    - {id: hrs, name: Hours, type: number}\n  views: []\n---\n";
const REPEAT: &str = "# Repeat\n\n## Notes\n\nFirst notes.\n\n## Notes\n\nSecond notes.\n";

/// A directory holding the fixture vaults `index-known`, `tracker` and `m4-edit` (Shared and
/// Links) side by side, plus a small database with computed properties, a page that two headings
/// share, and a page the core opens read-only (invalid UTF-8).
pub fn kitchen_vault(into: &Path) {
    copy_dir(&fixture("vaults/index-known/input"), into);
    copy_dir(&fixture("vaults/tracker/input"), into);
    for name in ["Shared.md", "Links.md"] {
        std::fs::copy(fixture("vaults/m4-edit").join(name), into.join(name)).unwrap();
    }
    let put = |rel: &str, bytes: &[u8]| {
        let p = into.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    };
    put("Projects.md", PROJECTS.as_bytes());
    put("Projects/Alpha.md", b"---\nBudget: 1000\n---\n");
    put("Tasks.md", TASKS.as_bytes());
    put(
        "Tasks/T1.md",
        b"---\nProject: [\"[[Alpha]]\"]\nHours: 3\n---\n",
    );
    put("Repeat.md", REPEAT.as_bytes());
    put("Broken.md", b"# Broken\n\nbyte \xff here\n");
}

// ---- the calls ----

pub fn rev(reply: &Value) -> String {
    reply["revision"]
        .as_str()
        .unwrap_or_else(|| panic!("no revision in {reply}"))
        .to_string()
}

fn text_of(bytes: usize) -> String {
    let line = "lorem ipsum dolor sit amet, consectetur adipiscing elit sed do eiusmod\n\n";
    let mut text = String::with_capacity(bytes + line.len());
    while text.len() < bytes {
        text.push_str(line);
    }
    text.truncate(bytes);
    text
}

const ROW: &str = "Opportunities/Fictional Company 01.md";
const ROW2: &str = "Opportunities/Fictional Company 02.md";

pub fn run_script(r: &mut Rec) {
    reads(r);
    shared_page_edits(r);
    more_writes(r);
    rows_and_creates(r);
    history_and_files(r);
}

fn reads(r: &mut Rec) {
    let all = r.call("list_pages.all", "list_pages", json!({}));
    let atlas = all["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["path"] == "Atlas.md")
        .unwrap()["id"]
        .clone();
    r.call(
        "list_pages.parent_and_paging",
        "list_pages",
        json!({ "parent": "Atlas.md", "limit": 5, "offset": 0 }),
    );
    r.call(
        "list_pages.parent_by_id",
        "list_pages",
        json!({ "parent": atlas, "limit": 1 }),
    );
    r.call("list_pages.bad_limit", "list_pages", json!({ "limit": 0 }));
    r.call(
        "list_pages.unknown_parent",
        "list_pages",
        json!({ "parent": "Nowhere.md" }),
    );

    r.call(
        "read_page.markdown",
        "read_page",
        json!({ "page": "Shared.md" }),
    );
    r.call(
        "read_page.blocks",
        "read_page",
        json!({ "page": "Shared.md", "format": "blocks" }),
    );
    r.call(
        "read_page.by_id",
        "read_page",
        json!({ "page": "m4e-Shared" }),
    );
    r.call(
        "read_page.row_properties",
        "read_page",
        json!({ "page": ROW }),
    );
    r.call(
        "read_page.database",
        "read_page",
        json!({ "page": "Opportunities.md" }),
    );
    r.call(
        "read_page.not_found",
        "read_page",
        json!({ "page": "Nope.md" }),
    );
    r.call(
        "read_page.title_is_not_a_page",
        "read_page",
        json!({ "page": "Shared page" }),
    );
    r.call(
        "read_page.bad_revision",
        "read_page",
        json!({ "page": "Shared.md", "revision": "abc" }),
    );
    r.call(
        "read_page.revision_not_stored",
        "read_page",
        json!({ "page": "Shared.md", "revision": "0".repeat(64) }),
    );
    r.call(
        "read_page.read_only_page",
        "read_page",
        json!({ "page": "Broken.md" }),
    );

    r.call(
        "search_pages.hit",
        "search_pages",
        json!({ "query": "quasar" }),
    );
    r.call(
        "search_pages.limited",
        "search_pages",
        json!({ "query": "chronometer", "limit": 1 }),
    );
    r.call(
        "search_pages.no_hit",
        "search_pages",
        json!({ "query": "zzzqqqxx" }),
    );
    r.call(
        "search_pages.bad_limit",
        "search_pages",
        json!({ "query": "the", "limit": 51 }),
    );

    r.call("list_tags.all", "list_tags", json!({}));
    r.call("get_graph.default", "get_graph", json!({}));
    r.call(
        "get_graph.flags",
        "get_graph",
        json!({ "tags": true, "hierarchy": true, "orphans": false }),
    );
    r.call(
        "get_graph.focus",
        "get_graph",
        json!({ "focus": "Atlas.md", "depth": 2 }),
    );
    r.call(
        "get_graph.unknown_focus",
        "get_graph",
        json!({ "focus": "Nowhere.md" }),
    );
    r.call("get_graph.bad_depth", "get_graph", json!({ "depth": 6 }));

    r.call(
        "list_rows.all",
        "list_rows",
        json!({ "database": "Opportunities.md" }),
    );
    r.call(
        "list_rows.filter_sort_view",
        "list_rows",
        json!({
        "database": "Opportunities.md", "view": "By status",
        "filter": [{ "property": "Status", "op": "is", "value": "Researching" }],
        "sort": [{ "property": "Company", "dir": "desc" }], "limit": 3, "offset": 1 }),
    );
    r.call(
        "list_rows.computed_cells",
        "list_rows",
        json!({ "database": "Projects.md" }),
    );
    r.call("list_rows.unknown_property", "list_rows", json!({
        "database": "Opportunities.md", "filter": [{ "property": "Nope", "op": "is", "value": "x" }] }));
    r.call(
        "list_rows.unknown_view",
        "list_rows",
        json!({ "database": "Opportunities.md", "view": "Nope" }),
    );
    r.call(
        "list_rows.not_a_database",
        "list_rows",
        json!({ "database": "Shared.md" }),
    );
    r.call(
        "list_rows.bad_limit",
        "list_rows",
        json!({ "database": "Opportunities.md", "limit": 201 }),
    );
}

/// Edits of Shared.md: success, merge, conflict, reject, address and validation refusals.
fn shared_page_edits(r: &mut Rec) {
    let page = "Shared.md";
    let r0 = rev(&r.call(
        "read_page.shared_r0",
        "read_page",
        json!({ "page": page, "format": "blocks" }),
    ));
    let first = json!({ "heading_path": ["Shared page"], "index": 0 });
    let fifth = json!({ "heading_path": ["Shared page"], "index": 3 });
    let list = json!({ "heading_path": ["Shared page"], "index": 2 });
    let heading = json!({ "heading_path": ["Shared page"] });

    let e1 = r.call("edit_page.replace", "edit_page", json!({ "page": page, "base_revision": r0,
        "ops": [{ "op": "replace", "target": first, "markdown": "The first paragraph, edited by the agent." }] }));
    let r1 = rev(&e1);
    let e2 = r.call("edit_page.assign_id", "edit_page", json!({ "page": page, "base_revision": r1,
        "ops": [{ "op": "assign_id", "target": { "heading_path": ["Shared page"], "index": 1 } }] }));
    let r2 = rev(&e2);
    let assigned = e2["results"][0]["block_id"]
        .as_str()
        .expect("assign_id returns the id")
        .to_string();
    // refusals of the supplied Markdown, against the same base (nothing lands)
    r.call(
        "edit_page.block_boundary",
        "edit_page",
        json!({ "page": page, "base_revision": r2,
        "ops": [{ "op": "insert_after", "target": list, "markdown": "- A third item" }] }),
    );
    r.call(
        "edit_page.duplicate_block_id",
        "edit_page",
        json!({ "page": page, "base_revision": r2,
        "ops": [{ "op": "insert_after", "target": heading, "markdown": "One. ^dupe1" },
                { "op": "insert_after", "target": heading, "markdown": "Two. ^dupe1" }] }),
    );
    r.call("edit_page.block_id_mismatch", "edit_page", json!({ "page": page, "base_revision": r2,
        "ops": [{ "op": "replace", "target": { "block_id": assigned }, "markdown": "Changed. ^other001" }] }));
    let e3 = r.call(
        "edit_page.insert_after_and_delete",
        "edit_page",
        json!({ "page": page, "base_revision": r2,
        "ops": [{ "op": "insert_after", "target": heading, "markdown": "An inserted paragraph." },
                { "op": "delete", "target": list }] }),
    );
    let r3 = rev(&e3);
    r.call(
        "edit_page.noop",
        "edit_page",
        json!({ "page": page, "base_revision": r3,
        "ops": [{ "op": "replace", "target": first, "markdown": "An inserted paragraph." }] }),
    );

    // the page moved on since r0: an edit of another block merges, an edit of the same one conflicts
    r.call(
        "edit_page.stale_merged",
        "edit_page",
        json!({ "page": page, "base_revision": r0,
        "ops": [{ "op": "replace", "target": fifth, "markdown": "The fifth block, merged in." }] }),
    );
    r.call("edit_page.stale_conflict_copy", "edit_page", json!({ "page": page, "base_revision": r0,
        "ops": [{ "op": "replace", "target": first, "markdown": "A competing first paragraph." }] }));
    r.call(
        "edit_page.stale_conflict_reject",
        "edit_page",
        json!({ "page": page, "base_revision": r0,
        "ops": [{ "op": "replace", "target": first, "markdown": "A competing first paragraph." }],
        "on_conflict": "reject" }),
    );
    r.call(
        "edit_page.base_missing_copy",
        "edit_page",
        json!({ "page": page, "base_revision": "f".repeat(64),
        "ops": [{ "op": "append", "markdown": "Never lands." }] }),
    );
    r.call(
        "edit_page.base_missing_reject",
        "edit_page",
        json!({ "page": page, "base_revision": "f".repeat(64),
        "ops": [{ "op": "append", "markdown": "Never lands." }], "on_conflict": "reject" }),
    );

    // the copy the conflict above left is named in the read and cleared by the redo
    let again = r.call(
        "read_page.conflict_copies",
        "read_page",
        json!({ "page": page }),
    );
    let copies = again["conflict_copies"].clone();
    let copy_names: Vec<Value> = copies
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| c.get("file").cloned().unwrap_or(c.clone()))
                .collect()
        })
        .unwrap_or_default();
    r.call(
        "edit_page.resolves_the_copy",
        "edit_page",
        json!({ "page": page, "base_revision": rev(&again),
        "ops": [{ "op": "replace", "target": first, "markdown": "The first paragraph, settled." }],
        "resolves": copy_names }),
    );
    let latest_now = rev(&r.call(
        "read_page.shared_latest",
        "read_page",
        json!({ "page": page }),
    ));

    r.call("edit_page.block_not_found", "edit_page", json!({ "page": page, "base_revision": latest_now,
        "ops": [{ "op": "replace", "target": { "heading_path": ["Shared page"], "index": 99 }, "markdown": "x" }] }));
    r.call(
        "edit_page.block_id_not_found",
        "edit_page",
        json!({ "page": page, "base_revision": latest_now,
        "ops": [{ "op": "delete", "target": { "block_id": "nope0" } }] }),
    );
    r.call("edit_page.overlapping_ops", "edit_page", json!({ "page": page, "base_revision": latest_now,
        "ops": [{ "op": "replace", "target": first, "markdown": "a" }, { "op": "delete", "target": first }] }));
    r.call(
        "edit_page.content_and_ops",
        "edit_page",
        json!({ "page": page, "base_revision": latest_now,
        "ops": [{ "op": "append", "markdown": "a" }], "content": "b" }),
    );
    r.call(
        "edit_page.bad_op",
        "edit_page",
        json!({ "page": page, "base_revision": latest_now,
        "ops": [{ "op": "explode", "target": first }] }),
    );
    r.call(
        "edit_page.bad_revision",
        "edit_page",
        json!({ "page": page, "base_revision": "abc", "content": "x" }),
    );
    r.call(
        "edit_page.null_base_on_a_file",
        "edit_page",
        json!({ "page": page, "base_revision": null, "content": "x" }),
    );
    r.call(
        "edit_page.not_found",
        "edit_page",
        json!({ "page": "Ghost.md", "base_revision": "a".repeat(64), "content": "x" }),
    );
    r.call(
        "edit_page.title_is_not_a_page",
        "edit_page",
        json!({ "page": "Shared page", "base_revision": latest_now, "content": "x" }),
    );
    r.call(
        "edit_page.over_limit",
        "edit_page",
        json!({ "page": page, "base_revision": latest_now, "content": text_of(4_000_001) }),
    );

    let broken = r.call(
        "read_page.broken",
        "read_page",
        json!({ "page": "Broken.md" }),
    );
    if let Some(base) = broken["revision"].as_str() {
        r.call(
            "edit_page.read_only",
            "edit_page",
            json!({ "page": "Broken.md", "base_revision": base, "content": "x" }),
        );
    }

    // two matches for one heading path: the call names no occurrence
    let repeat = rev(&r.call(
        "read_page.repeat",
        "read_page",
        json!({ "page": "Repeat.md" }),
    ));
    r.call("edit_page.ambiguous", "edit_page", json!({ "page": "Repeat.md", "base_revision": repeat,
        "ops": [{ "op": "replace", "target": { "heading_path": ["Repeat", "Notes"], "index": 0 }, "markdown": "x" }] }));
    r.call("edit_page.occurrence", "edit_page", json!({ "page": "Repeat.md", "base_revision": repeat,
        "ops": [{ "op": "replace", "target": { "heading_path": ["Repeat", "Notes"], "index": 0, "occurrence": 1 },
                  "markdown": "Second notes, replaced." }] }));
}

/// Whole-body edits, appends, tags, trash, restore.
fn more_writes(r: &mut Rec) {
    let links = "Links.md";
    let l0 = rev(&r.call("read_page.links_r0", "read_page", json!({ "page": links })));
    let whole = r.call(
        "edit_page.content",
        "edit_page",
        json!({ "page": links, "base_revision": l0,
        "content": "This page links to [[Shared]] only now.\n" }),
    );
    let l1 = rev(&whole);
    let appended = r.call(
        "append_to_page.applied",
        "append_to_page",
        json!({ "page": links, "base_revision": l1,
        "content": "Status update: appended evidence." }),
    );
    let l2 = rev(&appended);
    r.call(
        "append_to_page.stale_merged",
        "append_to_page",
        json!({ "page": links, "base_revision": l1,
        "content": "A second appended paragraph." }),
    );
    r.call(
        "append_to_page.stale_reject_whole_body",
        "append_to_page",
        json!({ "page": links, "base_revision": l0,
        "content": "Appended against the old body.", "on_conflict": "reject" }),
    );
    r.call(
        "append_to_page.stale_copy_whole_body",
        "append_to_page",
        json!({ "page": links, "base_revision": l0,
        "content": "Appended against the old body." }),
    );
    r.call(
        "append_to_page.empty_markdown",
        "append_to_page",
        json!({ "page": links, "base_revision": l2, "content": "" }),
    );
    r.call(
        "append_to_page.not_found",
        "append_to_page",
        json!({ "page": "Ghost.md", "base_revision": l2, "content": "x" }),
    );
    r.call(
        "append_to_page.over_limit",
        "append_to_page",
        json!({ "page": links, "base_revision": l2, "content": text_of(4_000_001) }),
    );

    // tags
    let c0 = rev(&r.call(
        "read_page.cedar",
        "read_page",
        json!({ "page": "Cedar.md" }),
    ));
    let t1 = r.call(
        "update_page_tags.add",
        "update_page_tags",
        json!({ "page": "Cedar.md", "base_revision": c0,
        "mode": "add", "tags": ["alpha", "beta"] }),
    );
    let t2 = r.call(
        "update_page_tags.remove",
        "update_page_tags",
        json!({ "page": "Cedar.md", "base_revision": rev(&t1),
        "mode": "remove", "tags": ["alpha"] }),
    );
    let t3 = r.call(
        "update_page_tags.set",
        "update_page_tags",
        json!({ "page": "Cedar.md", "base_revision": rev(&t2),
        "mode": "set", "tags": ["gamma"] }),
    );
    r.call(
        "update_page_tags.noop",
        "update_page_tags",
        json!({ "page": "Cedar.md", "base_revision": rev(&t3),
        "mode": "set", "tags": ["gamma"] }),
    );
    r.call(
        "update_page_tags.stale_reject",
        "update_page_tags",
        json!({ "page": "Cedar.md", "base_revision": c0,
        "mode": "set", "tags": ["delta"], "on_conflict": "reject" }),
    );
    r.call(
        "update_page_tags.bad_mode",
        "update_page_tags",
        json!({ "page": "Cedar.md", "base_revision": rev(&t3),
        "mode": "swap", "tags": ["x"] }),
    );
    r.call(
        "update_page_tags.not_found",
        "update_page_tags",
        json!({ "page": "Ghost.md", "base_revision": rev(&t3),
        "mode": "add", "tags": ["x"] }),
    );

    // trash: a stale one is a conflict without a copy
    let d0 = rev(&r.call(
        "read_page.delta",
        "read_page",
        json!({ "page": "Delta.md" }),
    ));
    r.call(
        "edit_page.delta_moves_on",
        "edit_page",
        json!({ "page": "Delta.md", "base_revision": d0,
        "ops": [{ "op": "append", "markdown": "Delta moved on." }] }),
    );
    r.call(
        "trash_page.stale_copy",
        "trash_page",
        json!({ "page": "Delta.md", "base_revision": d0 }),
    );
    r.call(
        "trash_page.stale_reject",
        "trash_page",
        json!({ "page": "Delta.md", "base_revision": d0, "on_conflict": "reject" }),
    );
    let b0 = rev(&r.call(
        "read_page.beacon",
        "read_page",
        json!({ "page": "Beacon.md" }),
    ));
    r.call(
        "trash_page.applied",
        "trash_page",
        json!({ "page": "Beacon.md", "base_revision": b0 }),
    );
    r.call(
        "read_page.trashed",
        "read_page",
        json!({ "page": "Beacon.md" }),
    );
    r.call(
        "trash_page.not_found",
        "trash_page",
        json!({ "page": "Beacon.md", "base_revision": b0 }),
    );
}

fn rows_and_creates(r: &mut Rec) {
    let row0 = rev(&r.call("read_page.row_r0", "read_page", json!({ "page": ROW })));
    let u1 = r.call(
        "update_row.applied",
        "update_row",
        json!({ "row": ROW, "base_revision": row0,
        "properties": { "Status": "Applied", "Next Action": "Wait for a reply", "Fit Score": 7.5,
                        "Applied Date": "2026-12-01" }, "on_conflict": "reject" }),
    );
    let row1 = rev(&u1);
    r.call(
        "update_row.noop",
        "update_row",
        json!({ "row": ROW, "base_revision": row1,
        "properties": { "Status": "Applied" }, "on_conflict": "reject" }),
    );
    r.call(
        "update_row.stale_merged",
        "update_row",
        json!({ "row": ROW, "base_revision": row0,
        "properties": { "Priority": "Low" } }),
    );
    r.call(
        "update_row.stale_reject",
        "update_row",
        json!({ "row": ROW, "base_revision": row0,
        "properties": { "Status": "Interview" }, "on_conflict": "reject" }),
    );
    r.call(
        "update_row.stale_copy",
        "update_row",
        json!({ "row": ROW, "base_revision": row0,
        "properties": { "Status": "Offer" } }),
    );
    let live = rev(&r.call("read_page.row_live", "read_page", json!({ "page": ROW })));
    r.call(
        "update_row.unknown_property",
        "update_row",
        json!({ "row": ROW, "base_revision": live,
        "properties": { "No Such Property": "x" } }),
    );
    r.call(
        "update_row.unknown_option",
        "update_row",
        json!({ "row": ROW, "base_revision": live,
        "properties": { "Status": "Phoned" } }),
    );
    r.call(
        "update_row.bad_value",
        "update_row",
        json!({ "row": ROW, "base_revision": live,
        "properties": { "Fit Score": "high" } }),
    );
    r.call(
        "update_row.managed_key",
        "update_row",
        json!({ "row": ROW, "base_revision": live,
        "properties": { "id": "x" } }),
    );
    r.call(
        "update_row.not_a_row",
        "update_row",
        json!({ "row": "Shared.md", "base_revision": live,
        "properties": { "Status": "Applied" } }),
    );
    r.call(
        "update_row.not_found",
        "update_row",
        json!({ "row": "Ghost.md", "base_revision": live,
        "properties": { "Status": "Applied" } }),
    );
    let alpha = rev(&r.call(
        "read_page.alpha",
        "read_page",
        json!({ "page": "Projects/Alpha.md" }),
    ));
    r.call(
        "update_row.computed_property",
        "update_row",
        json!({ "row": "Projects/Alpha.md", "base_revision": alpha,
        "properties": { "Twice": 5 } }),
    );
    r.call(
        "update_row.bad_revision",
        "update_row",
        json!({ "row": ROW, "base_revision": "abc", "properties": {} }),
    );
    let row2 = rev(&r.call("read_page.row2", "read_page", json!({ "page": ROW2 })));
    r.call(
        "update_row.resolves_nothing",
        "update_row",
        json!({ "row": ROW2, "base_revision": row2,
        "properties": { "Notes": "Edited by the contract" }, "resolves": [] }),
    );

    // create_page
    r.call(
        "create_page.basic",
        "create_page",
        json!({ "title": "Contract Note",
        "content": "# Contract Note\n\nBody text.\n", "tags": ["contract", "note"] }),
    );
    r.call(
        "create_page.exists",
        "create_page",
        json!({ "title": "Contract Note", "content": "again" }),
    );
    r.call(
        "create_page.without_content",
        "create_page",
        json!({ "title": "Contract Empty" }),
    );
    r.call(
        "create_page.bad_title",
        "create_page",
        json!({ "title": "a/b" }),
    );
    r.call(
        "create_page.blank_title",
        "create_page",
        json!({ "title": "   " }),
    );
    r.call(
        "create_page.under_a_page",
        "create_page",
        json!({ "title": "Contract Child", "parent": "Shared.md",
        "content": "A child page." }),
    );
    r.call(
        "create_page.under_a_tracker",
        "create_page",
        json!({ "title": "Contract Company", "parent": "Opportunities.md",
        "properties": { "Status": "Applied", "Priority": "High", "Role": "Engineer", "Fit Score": 6,
                        "Posting URL": "https://example.com/jobs/contract" },
        "content": "Row created by the contract." }),
    );
    r.call(
        "create_page.unknown_option",
        "create_page",
        json!({ "title": "Contract Unknown Option", "parent": "Opportunities.md",
        "properties": { "Status": "Phoned" } }),
    );
    r.call(
        "create_page.unknown_property",
        "create_page",
        json!({ "title": "Contract Unknown Property", "parent": "Opportunities.md",
        "properties": { "No Such Property": "x" } }),
    );
    r.call(
        "create_page.computed_property",
        "create_page",
        json!({ "title": "Contract Computed", "parent": "Projects.md",
        "properties": { "Twice": 3 } }),
    );
    r.call(
        "create_page.bad_value",
        "create_page",
        json!({ "title": "Contract Bad Value", "parent": "Opportunities.md",
        "properties": { "Fit Score": "high" } }),
    );
    r.call(
        "create_page.properties_without_a_database",
        "create_page",
        json!({ "title": "Contract Loose",
        "properties": { "Status": "Applied" } }),
    );
    r.call(
        "create_page.parent_not_found",
        "create_page",
        json!({ "title": "Contract Orphan", "parent": "Nowhere.md" }),
    );
    r.call(
        "create_page.over_limit",
        "create_page",
        json!({ "title": "Contract Big", "content": text_of(4_000_001) }),
    );
    r.call(
        "create_page.empty_markdown_ops_free",
        "create_page",
        json!({ "title": "Contract Spaces", "content": "  \n" }),
    );
}

fn history_and_files(r: &mut Rec) {
    let hist = r.call(
        "page_history.shared",
        "page_history",
        json!({ "page": "Shared.md" }),
    );
    r.call(
        "page_history.not_found",
        "page_history",
        json!({ "page": "Ghost.md" }),
    );
    r.call(
        "page_history.no_history",
        "page_history",
        json!({ "page": "Island.md" }),
    );
    let versions = hist["versions"]
        .as_array()
        .or_else(|| hist["changes"].as_array())
        .cloned()
        .unwrap_or_default();
    let revs: Vec<String> = versions
        .iter()
        .filter_map(|v| {
            v["revision"]
                .as_str()
                .or_else(|| v["rev"].as_str())
                .map(str::to_string)
        })
        .collect();
    if let [.., older, _newer] = revs.as_slice() {
        let older = older.clone();
        r.call(
            "page_diff.two_versions",
            "page_diff",
            json!({ "page": "Shared.md", "from": older, "to": revs[revs.len() - 1] }),
        );
        r.call(
            "page_diff.to_current",
            "page_diff",
            json!({ "page": "Shared.md", "from": older }),
        );
        r.call(
            "restore_page.applied",
            "restore_page",
            json!({ "page": "Shared.md", "revision": older }),
        );
    }
    r.call(
        "page_diff.unknown_revision",
        "page_diff",
        json!({ "page": "Shared.md", "from": "0".repeat(64) }),
    );
    r.call(
        "page_diff.bad_revision",
        "page_diff",
        json!({ "page": "Shared.md", "from": "abc" }),
    );
    r.call(
        "restore_page.unknown_revision",
        "restore_page",
        json!({ "page": "Shared.md", "revision": "0".repeat(64) }),
    );
    r.call(
        "restore_page.not_found",
        "restore_page",
        json!({ "page": "Ghost.md", "revision": "0".repeat(64) }),
    );

    r.call(
        "todays_note.created",
        "todays_note",
        json!({ "date": "2026-03-04" }),
    );
    r.call(
        "todays_note.again",
        "todays_note",
        json!({ "date": "2026-03-04" }),
    );
    r.call(
        "todays_note.bad_date",
        "todays_note",
        json!({ "date": "2026-02-30" }),
    );

    let html = "<!doctype html><title>Dashboard</title><p>Contract</p>";
    r.call(
        "add_attachment.html",
        "add_attachment",
        json!({ "name": "contract-dashboard.html", "content": html }),
    );
    r.call(
        "add_attachment.name_taken",
        "add_attachment",
        json!({ "name": "contract-dashboard.html", "content": html }),
    );
    r.call(
        "add_attachment.page_name",
        "add_attachment",
        json!({ "name": "contract.md", "content": "x" }),
    );
    r.call(
        "add_attachment.folder_in_name",
        "add_attachment",
        json!({ "name": "sub/contract.html", "content": "x" }),
    );

    r.call(
        "sync_hold.hold",
        "sync_hold",
        json!({ "reason": "contract hold", "minutes": 5 }),
    );
    r.call(
        "sync_hold.bad_minutes",
        "sync_hold",
        json!({ "reason": "contract hold", "minutes": 0 }),
    );
    r.call("sync_release.release", "sync_release", json!({}));
    r.call("sync_release.nothing_held", "sync_release", json!({}));
}
