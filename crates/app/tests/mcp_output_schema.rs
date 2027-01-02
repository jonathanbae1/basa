//! Validate advertised output schemas against real tool results, including refusals.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::time::{Duration, UNIX_EPOCH};

use jsonschema::Validator;
use serde_json::{Value, json};
use support::example::{PLAN_PATH, R1, R1_HASH, R2_HASH};
use support::{McpClient, TestVault, fixture};

const DB: &str = "Opportunities.md";
const ROW: &str = "Opportunities/Fictional Company 01.md";
const OLD_PLAN: &str = "Projects/Old plan.md";
const SHIFT: &str = "Projects/Shift.md";
const DRAFT: &str = "Projects/Draft.md";
const ERRAND: &str = "Projects/Errand.md";
const SETTINGS: &str = "Projects/Settings.md";
const UNDO: &str = "Projects/Undo.md";
const WRITER: &str = "output-schema-test";

struct Case {
    tool: &'static str,
    overrides: Value,
    refusal: Value,
    code: &'static str,
    rejected: bool,
    populated: Vec<&'static str>,
}

impl Case {
    fn example(tool: &'static str, refusal: Value) -> Self {
        Self {
            tool,
            overrides: json!({}),
            refusal,
            code: "invalid",
            rejected: false,
            populated: Vec::new(),
        }
    }

    fn with_args(mut self, overrides: Value) -> Self {
        self.overrides = overrides;
        self
    }

    fn rejects(mut self, code: &'static str) -> Self {
        self.rejected = true;
        self.code = code;
        self
    }

    fn populated(mut self, pointer: &'static str) -> Self {
        self.populated.push(pointer);
        self
    }
}

const SCHEMA_ADD: &str = "Schema Add.md";
const SCHEMA_UPDATE: &str = "Schema Update.md";
const SCHEMA_VIEW: &str = "Schema View.md";
/// A small schema that the worked examples of the three schema tools fit: a select with an option `Applied`, a date
/// property `Due`, a text property `Notes`, and no property `Priority`.
const SCHEMA_DATABASE: &str = r#"{"properties":[{"id":"status","name":"Status","type":"select","options":[{"id":"applied","name":"Applied","color":"gray"},{"id":"done","name":"Done","color":"gray"}]},{"id":"due","name":"Due","type":"date"},{"id":"notes","name":"Notes","type":"text"}],"views":[]}"#;

fn fixture_vault() -> TestVault {
    let vault = TestVault::from_dir("mcp-output-schema", &fixture("vaults/tracker/input"));
    vault.write(PLAN_PATH, R1.as_bytes());
    let task = basa_vault::personal::Todo {
        id: "call".into(),
        title: "Call".into(),
        ..Default::default()
    };
    vault.write(
        "Basa Tasks/task-call.json",
        &serde_json::to_vec(&task).unwrap(),
    );
    let errand = basa_vault::personal::Todo {
        id: "errand".into(),
        title: "Errand".into(),
        ..Default::default()
    };
    vault.write(
        "Basa Tasks/task-errand.json",
        &serde_json::to_vec(&errand).unwrap(),
    );
    vault.write(ERRAND, b"- [ ] Buy stamps\n");
    vault.write(
        "Projects/Errand (conflict other 2026-11-12 093015).md",
        b"- [ ] Buy envelopes\n",
    );
    vault.write(SETTINGS, b"Settings body.\n");
    vault.write(UNDO, b"Before.\n");
    vault.write(OLD_PLAN, b"An old plan.\n");
    vault.write("Projects.md", b"Project pages.\n");
    vault.write("Projects/Old plan/Detail.md", b"Details of the old plan.\n");
    vault.write("Projects/Shift.md", b"Shift body.\n");
    vault.write("Projects/Draft.md", b"Draft body.\n");
    vault.write(
        "Links.md",
        b"See [shift file](Projects/Shift.md) and [[Draft]].\n",
    );
    vault.write(
        "Templates.md",
        b"---\nid: templates\nkind: templates\n---\n",
    );
    vault.write(
        "Templates/Meeting.md",
        b"---\nid: meeting\n---\nHello {{title}}.\n",
    );
    vault.write(
        "Projects/Plan/Follow-up.md",
        "See [[Plan]]. ^plan-link\n\n- [ ] Review the plan 📅 2026-12-01 #work/review\n".as_bytes(),
    );
    vault.write(
        "Projects/Reviews.md",
        b"---\nid: reviews\nkind: database\ndatabase:\n  properties: []\n  views: []\n---\n",
    );
    for (path, id) in [
        (SCHEMA_ADD, "schema-add"),
        (SCHEMA_UPDATE, "schema-update"),
        (SCHEMA_VIEW, "schema-view"),
    ] {
        let text = format!("---\nid: {id}\nkind: database\ndatabase: {SCHEMA_DATABASE}\n---\n");
        vault.write(path, text.as_bytes());
    }
    let review = "Projects/Reviews/Week 2.md";
    vault.write(
        review,
        b"Notes from the weekly review. #project ^review-note\n",
    );
    File::open(vault.path(review))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_hours(498_458)) // 2026-11-12 02:00 UTC
        .unwrap();
    vault
}

#[track_caller]
fn call(mcp: &mut McpClient, tool: &str, args: Value, is_error: bool) -> Value {
    let reply = mcp.call(tool, args);
    assert!(
        reply.problem.is_none(),
        "{tool}: {:?}: {}",
        reply.problem,
        reply.json
    );
    assert_eq!(reply.is_error, Some(is_error), "{tool}: {}", reply.json);
    reply.json
}

#[track_caller]
fn validate(validator: &Validator, tool: &str, reply: &Value) {
    validator
        .validate(reply)
        .unwrap_or_else(|error| panic!("{tool}: {error}\nreply: {reply}"));
}

#[test]
fn compact_page_results_match_the_advertised_schemas_and_keep_full_replay_receipts() {
    let vault = TestVault::with_files(
        "mcp-compact",
        &[("Plan.md", b"---\nid: plan\n---\nFirst.\n")],
    );
    let mut mcp = vault.mcp(WRITER);
    let list = mcp.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    let validator = |name: &str| {
        let tool = tools.iter().find(|t| t["name"] == name).unwrap();
        let input = &tool["inputSchema"]["properties"]["compact"];
        assert_eq!(input["type"], "boolean");
        jsonschema::draft202012::new(&tool["outputSchema"]).unwrap()
    };
    let read_schema = validator("read_page");
    let edit_schema = validator("edit_page");

    let full = call(&mut mcp, "read_page", json!({ "page": "plan" }), false);
    assert_eq!(full["path"], "Plan.md");
    let explicit = json!({ "page": "plan", "compact": false });
    assert_eq!(call(&mut mcp, "read_page", explicit, false), full);
    let read = call(
        &mut mcp,
        "read_page",
        json!({ "page": "plan", "compact": true }),
        false,
    );
    assert_eq!(
        read,
        json!({ "content": "First.\n", "revision": vault.hash("Plan.md") })
    );
    validate(&read_schema, "read_page", &read);

    let mut args = json!({
        "page": "plan", "base_revision": read["revision"], "content": "Second.\n",
        "idempotency_key": "plan:1", "compact": true
    });
    let applied = call(&mut mcp, "edit_page", args.clone(), false);
    assert_eq!(
        applied,
        json!({ "outcome": "applied", "revision": vault.hash("Plan.md"), "noop": false })
    );
    validate(&edit_schema, "edit_page", &applied);
    args["compact"] = json!(false);
    let replay = call(&mut mcp, "edit_page", args, false);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["base"], read["revision"]);
    assert_eq!(replay["revision"], applied["revision"]);
    validate(&edit_schema, "edit_page", &replay);
}

#[test]
fn compact_page_calls_keep_operation_results_merge_details_and_conflict_copies() {
    let vault = TestVault::with_files(
        "mcp-compact-conflict",
        &[("Plan.md", b"---\nid: plan\n---\nFirst.\n\nLast.\n")],
    );
    let mut mcp = vault.mcp(WRITER);
    let read = json!({ "page": "plan", "compact": true });
    let base = call(&mut mcp, "read_page", read.clone(), false);
    let op = call(
        &mut mcp,
        "edit_page",
        json!({
            "page": "plan", "base_revision": base["revision"], "compact": true,
            "ops": [{ "op": "append", "markdown": "Added." }]
        }),
        false,
    );
    assert_eq!(op["results"], json!([{ "block_id": null }]));
    let mut edit = json!({
        "page": "plan", "base_revision": base["revision"], "compact": true,
        "content": "Updated.\n\nLast.\n"
    });
    let merged = call(&mut mcp, "edit_page", edit.clone(), false);
    assert_eq!(merged["outcome"], "merged");
    assert_eq!(merged["against"], op["revision"]);
    assert!(merged["hint"].is_string());

    edit["content"] = json!("Alternative.\n\nLast.\n");
    let conflict = call(&mut mcp, "edit_page", edit.clone(), true);
    assert_eq!(conflict["outcome"], "conflict");
    assert_eq!(conflict["against"], merged["revision"]);
    let file = conflict["conflict"]["file"].as_str().unwrap();
    let pending = call(&mut mcp, "read_page", read, false);
    assert_eq!(pending["conflict_copies"], json!([file]));
    let copy = call(
        &mut mcp,
        "read_page",
        json!({ "page": file, "compact": true }),
        false,
    );
    assert_eq!(copy["conflict_of"], "Plan.md");
    assert_eq!(copy["content"], edit["content"]);

    edit["base_revision"] = pending["revision"].clone();
    edit["content"] = pending["content"].clone();
    let unchanged = call(&mut mcp, "edit_page", edit.clone(), false);
    assert_eq!(unchanged["noop"], true);
    assert_eq!(unchanged["path"], "Plan.md");
    assert!(vault.exists(file));

    edit["content"] = json!("Resolved.\n\nLast.\n\nAdded.\n");
    edit["resolves"] = json!([file]);
    let resolved = call(&mut mcp, "edit_page", edit, false);
    assert_eq!(resolved["outcome"], "applied");
    assert_eq!(resolved["cleared"], json!([file]));
    assert!(!vault.exists(file));
}

#[test]
fn every_advertised_tool_validates_success_and_refusal_over_stdio() {
    let vault = fixture_vault();
    let mut mcp = vault.mcp_granted(WRITER);
    let (add_revision, update_revision, view_revision) = (
        vault.hash(SCHEMA_ADD),
        vault.hash(SCHEMA_UPDATE),
        vault.hash(SCHEMA_VIEW),
    );
    let row = call(&mut mcp, "read_page", json!({ "page": ROW }), false);
    let old_plan = call(&mut mcp, "read_page", json!({ "page": OLD_PLAN }), false);
    let shift = call(&mut mcp, "read_page", json!({ "page": SHIFT }), false);
    let draft = call(&mut mcp, "read_page", json!({ "page": DRAFT }), false);
    let undo_from = vault.hash(UNDO);
    let undo_to = call(
        &mut mcp,
        "edit_page",
        json!({ "page": UNDO, "base_revision": undo_from, "content": "After.\n" }),
        false,
    );
    let response = mcp.request("tools/list", json!({}));
    let advertised = response["result"]["tools"]
        .as_array()
        .expect("tools/list result");
    let tools: BTreeMap<_, _> = advertised
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t))
        .collect();
    let unknown_arg = || json!({ "not_an_argument": true });

    // This is an independent list of promised tools, not a loop over tools/list alone.
    // Use the server's worked examples, changing only inputs that need to fit this vault/sequence.
    let cases = [
        Case::example("list_pages", json!({ "limit": 0 })).populated("/pages/0"),
        Case::example("read_page", json!({ "page": false })).populated("/blocks/0/address"),
        Case::example("search_pages", json!({ "query": "review", "limit": 0 })).populated("/results/0/best_block/address"),
        Case::example("create_page", json!({ "title": "Missing parent", "parent": "Missing.md" })).rejects("not_found"),
        Case::example("edit_page", json!({ "page": PLAN_PATH, "base_revision": false })),
        Case::example("append_to_page", json!({ "page": "Missing.md", "base_revision": R1_HASH, "content": "Not written." }))
            .with_args(json!({ "base_revision": R2_HASH })).rejects("not_found"),
        Case::example("trash_page", json!({ "page": "Missing.md", "base_revision": R1_HASH }))
            .with_args(json!({ "base_revision": old_plan["revision"] })).rejects("not_found"),
        Case::example("todays_note", json!({ "date": "2026-02-30" })),
        Case::example("list_tags", unknown_arg()).populated("/tags/0"),
        Case::example("get_graph", json!({ "depth": "deep" })).populated("/links/0"),
        Case::example("list_rows", json!({ "database": DB, "group_by": false })).populated("/groups/0/aggregates/0"),
        Case::example("update_row", json!({ "row": ROW, "base_revision": row["revision"], "properties": { "Status": "No such option" } }))
            .with_args(json!({ "row": ROW, "base_revision": row["revision"], "properties": { "Status": "Interview", "Follow-up Due": "2026-12-01" } }))
            .rejects("invalid"),
        Case::example("update_page_tags", json!({ "page": PLAN_PATH, "base_revision": R2_HASH, "mode": "wrong" }))
            .with_args(json!({ "base_revision": R2_HASH })),
        Case::example("page_history", json!({ "page": 123 })).populated("/versions/0"),
        Case::example("page_diff", json!({ "page": PLAN_PATH, "from": "bad-hash" })).populated("/hunks/0"),
        Case::example("restore_page", json!({ "page": "Missing.md", "revision": R2_HASH })).rejects("not_found"),
        Case::example("sync_hold", json!({ "reason": "Example", "minutes": 0 })),
        Case::example("sync_release", unknown_arg()).populated("/released/holder"),
        Case::example("add_attachment", json!({ "name": "report.html", "content": "" })),
        Case::example("describe_database", json!({ "database": false })).populated("/views/0"),
        Case::example("create_row", json!({ "database": DB, "properties": { "Status": "No such option" } }))
            .with_args(json!({ "database": DB, "properties": { "Company": "Acme", "Status": "Applied", "Applied Date": "2026-12-01" } }))
            .rejects("invalid"),
        Case::example("upsert_row", json!({ "database": DB, "match": { "property": "Company", "value": true }, "properties": {} }))
            .with_args(json!({ "database": DB })),
        Case::example("changes_since", json!({ "cursor": "v1:0:0" }))
            .with_args(json!({ "writer": WRITER, "folder": "Projects" })).rejects("invalid").populated("/changes/0"),
        Case::example("backlinks", json!({ "page": [] })).populated("/backlinks/0/address"),
        Case::example("list_tasks", json!({ "status": "completed" })).populated("/tasks/0/address"),
        Case::example("list_personal_tasks", unknown_arg()).populated("/tasks/0/revision"),
        Case::example("reschedule_personal_task", json!({ "id": "missing", "base_revision": R1_HASH, "due": "clear" }))
            .with_args(json!({ "base_revision": vault.hash("Basa Tasks/task-call.json") }))
            .rejects("not_found").populated("/revision"),
        Case::example("reschedule_task", json!({ "page": "Missing.md", "base_revision": R1_HASH, "index": 0, "due": "clear" }))
            .with_args(json!({ "page": "Projects/Plan/Follow-up.md", "base_revision": vault.hash("Projects/Plan/Follow-up.md") }))
            .rejects("not_found").populated("/revision"),
        Case::example("move_page", json!({ "page": "Missing.md", "base_revision": R1_HASH, "parent": null }))
            .with_args(json!({ "page": SHIFT, "base_revision": shift["revision"], "parent": null }))
            .rejects("not_found").populated("/moved_from").populated("/retargeted/0").populated("/reordered/0"),
        Case::example("rename_page", json!({ "page": "Missing.md", "base_revision": R1_HASH, "title": "Final" }))
            .with_args(json!({ "page": DRAFT, "base_revision": draft["revision"], "title": "Final" }))
            .rejects("not_found").populated("/renamed_from").populated("/retargeted/0"),
        Case::example("untrash_page", json!({ "page": ".trash/Missing.md" }))
            .with_args(json!({ "page": ".trash/Old plan.md" }))
            .rejects("not_found").populated("/restored_from").populated("/subpages/0"),
        Case::example("list_templates", unknown_arg()).populated("/templates/0"),
        Case::example("apply_template", json!({ "template": "Missing.md" }))
            .rejects("not_found").populated("/revisions"),
        Case::example("apply_batch", json!({ "calls": [] })).populated("/batch").populated("/results/1/revision"),
        // The schema tools run with the person's grant (the writer's entry in writers.json); each has its own database,
        // since a schema write changes the database page's revision
        Case::example("add_property", json!({ "database": SCHEMA_ADD, "base_revision": add_revision, "name": "Status", "type": "text" }))
            .with_args(json!({ "database": SCHEMA_ADD, "base_revision": add_revision }))
            .rejects("invalid").populated("/property/option_details/0/color"),
        Case::example("update_property", json!({ "database": SCHEMA_UPDATE, "base_revision": update_revision, "property": "No such" }))
            .with_args(json!({ "database": SCHEMA_UPDATE, "base_revision": update_revision }))
            .rejects("invalid").populated("/property/id").populated("/rows_rewritten"),
        Case::example("save_view", json!({ "database": SCHEMA_VIEW, "base_revision": view_revision, "view": "X", "group_by": "Notes" }))
            .with_args(json!({ "database": SCHEMA_VIEW, "base_revision": view_revision }))
            .rejects("invalid").populated("/view/id").populated("/created"),
        Case::example("create_database", json!({ "properties": [{ "name": "ID", "type": "id" }] }))
            .rejects("invalid").populated("/properties/0/prefix").populated("/views/0/id"),
        Case::example("duplicate_page", json!({ "page": "Missing.md" }))
            .rejects("not_found").populated("/revisions"),
        Case::example("update_page_settings", json!({ "page": "Missing.md", "base_revision": R1_HASH, "favorite": true }))
            .with_args(json!({ "page": SETTINGS, "base_revision": vault.hash(SETTINGS) })).rejects("not_found"),
        Case::example("save_template", json!({ "page": "Missing.md" }))
            .rejects("not_found").populated("/revisions"),
        Case::example("create_template", json!({ "database": SETTINGS }))
            .with_args(json!({ "database": DB })).rejects("invalid").populated("/revisions"),
        Case::example("complete_task", json!({ "page": "Missing.md", "base_revision": R1_HASH, "index": 0 }))
            .with_args(json!({ "page": ERRAND, "base_revision": vault.hash(ERRAND) })).rejects("not_found"),
        Case::example("create_personal_task", json!({ "title": " " })).rejects("invalid").populated("/due"),
        Case::example("update_personal_task", json!({ "id": "missing", "base_revision": R1_HASH, "done": true }))
            .with_args(json!({ "id": "errand", "base_revision": vault.hash("Basa Tasks/task-errand.json") }))
            .rejects("not_found").populated("/base"),
        Case::example("list_files", json!({ "limit": 0 })).populated("/files/0"),
        Case::example("read_file", json!({ "path": "Basa Tasks/task-call.json" })).populated("/content"),
        Case::example("list_agent_changes", unknown_arg()).with_args(json!({ "writer": WRITER })).populated("/changes/0/to"),
        Case::example("revert_change", json!({ "page": "Missing.md", "from": R1_HASH, "to": R2_HASH }))
            .with_args(json!({ "page": UNDO, "from": undo_from, "to": undo_to["revision"] })).rejects("not_found"),
        Case::example("list_conflicts", unknown_arg()).populated("/conflicts/0/page_id"),
        Case::example("sync_status", unknown_arg()).populated("/configured"),
        Case::example("query_database", json!({ "limit": 0 })).populated("/total"),
        Case::example("find_passages", json!({ "limit": 0 })).populated("/items/0/source"),
        Case::example("outline_page", json!({ "limit": 0 })).populated("/page/source"),
        Case::example("read_parts", json!({ "max_bytes": 1 })).populated("/items/0/text"),
        Case::example("workspace_map", json!({ "part": "rooms" })).populated("/entries/items/0"),
    ];
    let promised: BTreeSet<_> = cases.iter().map(|case| case.tool).collect();
    assert_eq!(cases.len(), promised.len(), "duplicate test case");
    assert_eq!(advertised.len(), tools.len(), "duplicate advertised tool");
    assert_eq!(
        promised,
        tools.keys().copied().collect(),
        "promised and advertised tools differ"
    );

    let mut validators = BTreeMap::new();
    for case in cases {
        let tool = case.tool;
        let definition = tools[tool];
        let schema = &definition["outputSchema"];
        assert_eq!(schema["type"], "object", "{tool}");
        assert_eq!(schema["additionalProperties"], true, "{tool}");
        let validator = jsonschema::draft202012::new(schema)
            .unwrap_or_else(|error| panic!("{tool}: invalid outputSchema: {error}"));
        let (_, example) = definition["description"]
            .as_str()
            .unwrap()
            .rsplit_once("\n\nExample arguments: ")
            .expect("worked example");
        let mut args: Value = serde_json::from_str(example).expect("parse worked example");
        let Value::Object(overrides) = case.overrides else {
            unreachable!()
        };
        args.as_object_mut().unwrap().extend(overrides);

        let success = call(&mut mcp, tool, args, false);
        validate(&validator, tool, &success);
        for pointer in &case.populated {
            assert!(
                success.pointer(pointer).is_some_and(|v| !v.is_null()),
                "{tool} did not exercise {pointer}: {success}"
            );
        }
        let refusal = call(&mut mcp, tool, case.refusal, true);
        assert_eq!(refusal["code"], case.code, "{tool}: {refusal}");
        assert_eq!(
            refusal.get("outcome").and_then(Value::as_str),
            case.rejected.then_some("rejected"),
            "{tool}: {refusal}"
        );
        validate(&validator, tool, &refusal);

        if tool == "list_pages" {
            let mut reply = success;
            reply["new_field"] = json!(true);
            validate(&validator, tool, &reply);
            reply["total"] = json!("not a number");
            assert!(
                !validator.is_valid(&reply),
                "{tool}: accepted a wrong field type"
            );
        }
        if tool == "trash_page" {
            let mut malformed = refusal;
            malformed["cleared"] = json!(false);
            assert!(
                !validator.is_valid(&malformed),
                "{tool}: malformed write refusal matched the plain-error branch"
            );
        }
        validators.insert(tool, validator);
    }

    // A current page changed the addressed block after R1, so this edit makes a conflict copy.
    let conflict = call(
        &mut mcp,
        "edit_page",
        json!({
            "page": PLAN_PATH, "base_revision": R1_HASH,
            "ops": [{ "op": "replace", "target": { "heading_path": ["Plan", "Week 2"], "index": 0 }, "markdown": "Ship the CLI first." }]
        }),
        true,
    );
    assert_eq!(conflict["outcome"], "conflict", "{conflict}");
    assert!(conflict["conflict"]["regions"][0].is_object(), "{conflict}");
    validate(&validators["edit_page"], "edit_page", &conflict);
    validate(&validators["read_page"], "read_page", &row); // Also exercise the Markdown form.
    assert_eq!(mcp.shutdown(), Some(0));
}
