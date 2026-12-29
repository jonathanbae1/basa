//! The hub's HTTP door, `POST /v1/call/<tool>` and `POST /mcp`, runs the same tools as the command line and the MCP
//! server, with the token's name as the writer and the same limits.

mod serve_common;
mod support;

use serde_json::{Value, json};
use serve_common::*;
use support::Reply;
use support::example::{PLAN_PATH, R1, R1_HASH, plan_vault};

const LIMIT: usize = 4_000_000;

/// A door reply as the shared `Reply` of the test harness, so `expect` and friends apply.
fn as_reply(response: &Resp) -> Reply {
    let json = response.json();
    Reply {
        exit: None,
        is_error: None,
        raw: json.to_string(),
        json,
        stderr: String::new(),
        problem: None,
    }
}

fn markdown_of(len: usize) -> String {
    let mut text = String::with_capacity(len + 80);
    while text.len() < len {
        text.push_str("lorem ipsum dolor sit amet, consectetur adipiscing elit sed do eiusmod\n\n");
    }
    text.truncate(len);
    text
}

fn hub() -> (support::TestVault, Server, String) {
    let v = plan_vault("serve-door");
    init(&v);
    let agent = add_token(&v, "agent", true);
    let server = Server::start(&v);
    (v, server, agent)
}

#[test]
fn read_page_over_http_equals_the_command_line_reply() {
    let (v, server, agent) = hub();
    let response = server.call(
        &agent,
        "read_page",
        &json!({ "page": PLAN_PATH, "format": "markdown" }),
    );
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/json"));
    let over_http = response.json();
    assert_eq!(over_http["revision"], R1_HASH, "{over_http}");
    assert_eq!(over_http["path"], PLAN_PATH);
    let cli = v
        .cli()
        .run(&["page", "read", PLAN_PATH, "--format", "markdown"]);
    assert_eq!(
        over_http, cli.json,
        "the HTTP door and the CLI answer with the same JSON"
    );
    // the body may be empty for a tool without required arguments
    let listed = server.post("/v1/call/list_pages", Some(&agent), b"");
    assert_eq!(listed.status, 200);
    assert_eq!(listed.json()["total"], 1);
}

#[test]
fn relevance_passages_over_http_and_streamable_mcp() {
    let (_v, server, agent) = hub();
    let args = json!({"query": "kickoff", "ranking": "relevance"});
    let found = as_reply(&server.call(&agent, "find_passages", &args));
    found.expect_read();
    let hit = &found.json["items"][0];
    assert_eq!(hit["source"]["path"], PLAN_PATH);
    assert!(
        hit["passages"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Kickoff is on Monday.")
    );
    assert!(hit["passages"][0]["spot"].is_object());

    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": "find_passages", "arguments": args
    }});
    let reply = server
        .post("/mcp", Some(&agent), message.to_string().as_bytes())
        .json();
    assert_eq!(reply["result"]["structuredContent"], found.json);
}

#[test]
fn a_bad_request_is_answered_in_the_door_s_json() {
    let (_v, server, agent) = hub();
    let unknown = server.call(&agent, "no_such_tool", &json!({}));
    assert_eq!(unknown.status, 404);
    assert_eq!(unknown.json()["code"], "invalid");
    let broken = server.post("/v1/call/read_page", Some(&agent), b"{not json");
    assert_eq!(broken.status, 400);
    assert_eq!(
        broken.json()["detail"]["reason"],
        "bad_json",
        "{}",
        broken.text()
    );
    // a missing page is the door's not_found, not an HTTP failure
    let missing = server.call(&agent, "read_page", &json!({ "page": "Nope.md" }));
    assert_eq!(missing.status, 200);
    assert_eq!(missing.json()["code"], "not_found");
    // GET is not a way to call a tool
    assert_eq!(server.get("/v1/call/read_page", Some(&agent)).status, 405);
}

#[test]
fn an_over_limit_write_is_rejected_and_the_file_is_unchanged() {
    let (v, server, agent) = hub();
    let before = files(&v);
    let seq_before = server.manifest(&add_token(&v, "mac", false))["seq"].clone();
    let big = markdown_of(LIMIT + 1);

    // edit_page with the whole content
    let edit = as_reply(&server.call(
        &agent,
        "edit_page",
        &json!({ "page": PLAN_PATH, "base_revision": R1_HASH, "content": big }),
    ));
    edit.expect("rejected", Some("over_limit"));
    assert_eq!(
        edit.reason(),
        Some("input_too_large"),
        "{}",
        edit.describe()
    );
    assert_eq!(edit.get("/detail/limit_bytes").as_u64(), Some(LIMIT as u64));
    assert_eq!(
        edit.get("/detail/actual_bytes").as_u64(),
        Some((LIMIT + 1) as u64)
    );
    // create_page
    let create = as_reply(&server.call(
        &agent,
        "create_page",
        &json!({ "title": "Big", "content": big }),
    ));
    create.expect("rejected", Some("over_limit"));
    // append_to_page
    let append = as_reply(&server.call(
        &agent,
        "append_to_page",
        &json!({ "page": PLAN_PATH, "base_revision": R1_HASH, "content": big }),
    ));
    append.expect("rejected", Some("over_limit"));

    assert_eq!(files(&v), before, "no file changed and none appeared");
    assert_eq!(v.hash(PLAN_PATH), R1_HASH);
    assert!(!v.exists("Big.md"));
    // a write that fits goes through the same door
    let small = as_reply(&server.call(
        &agent,
        "edit_page",
        &json!({ "page": PLAN_PATH, "base_revision": R1_HASH, "content": "# Plan\n\nFits.\n" }),
    ));
    small.expect("applied", None);
    assert_ne!(v.hash(PLAN_PATH), R1_HASH);
    // seq rose only for the write that landed
    let after = server.manifest(&add_token(&v, "phone", false))["seq"]
        .as_u64()
        .unwrap();
    assert_eq!(after, seq_before.as_u64().unwrap() + 1);
}

#[test]
fn the_writer_of_a_write_is_the_name_of_the_token() {
    let (v, server, agent) = hub();
    let other = add_token(&v, "scribe", true);
    let first = server.call(
        &agent,
        "edit_page",
        &json!({ "page": PLAN_PATH, "base_revision": R1_HASH, "content": "# Plan\n\nBy agent.\n" }),
    );
    let first_rev = first.json()["revision"].as_str().unwrap().to_string();
    let second = server.call(
        &other,
        "edit_page",
        &json!({ "page": PLAN_PATH, "base_revision": first_rev, "content": "# Plan\n\nBy scribe.\n" }),
    );
    assert_eq!(second.json()["outcome"], "applied", "{}", second.text());
    let history = server
        .call(&agent, "page_history", &json!({ "page": PLAN_PATH }))
        .json();
    let writers: Vec<&str> = history["versions"]
        .as_array()
        .or_else(|| history["changes"].as_array())
        .unwrap_or_else(|| panic!("no list of versions in {history}"))
        .iter()
        .filter_map(|v| v["writer"].as_str())
        .collect();
    assert!(
        writers.contains(&"agent") && writers.contains(&"scribe"),
        "{history}"
    );
    // the same call through MCP carries the writer too
    let message = json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": { "name": "edit_page", "arguments": {
        "page": PLAN_PATH, "base_revision": v.hash(PLAN_PATH), "content": "# Plan\n\nBy mcp.\n" } } });
    let reply = server
        .post("/mcp", Some(&other), message.to_string().as_bytes())
        .json();
    assert_eq!(
        reply["result"]["structuredContent"]["outcome"], "applied",
        "{reply}"
    );
    let history = server
        .call(&agent, "page_history", &json!({ "page": PLAN_PATH }))
        .json();
    assert!(
        history.to_string().matches("\"scribe\"").count() >= 2,
        "{history}"
    );
}

#[test]
fn mcp_over_http_speaks_json_rpc_one_message_per_request() {
    let (_v, server, agent) = hub();
    let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } } });
    let response = server.post("/mcp", Some(&agent), init.to_string().as_bytes());
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["result"]["protocolVersion"], "2025-11-25");
    // a notification gets no body
    let note = server.post(
        "/mcp",
        Some(&agent),
        br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    );
    assert_eq!(note.status, 202);
    assert!(note.body.is_empty());
    let list = server
        .post(
            "/mcp",
            Some(&agent),
            br#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        )
        .json();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"read_page") && names.contains(&"edit_page"),
        "{names:?}"
    );
    let call = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
        "name": "read_page", "arguments": { "page": PLAN_PATH } } });
    let read = server
        .post("/mcp", Some(&agent), call.to_string().as_bytes())
        .json();
    assert_eq!(read["result"]["isError"], false, "{read}");
    assert_eq!(read["result"]["structuredContent"]["revision"], R1_HASH);
    // an unparseable message is a JSON-RPC error, not a crash
    let broken = server.post("/mcp", Some(&agent), b"{oops").json();
    assert_eq!(broken["error"]["code"], -32700);
    // the over-limit rule is the same code here
    let big = json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
        "name": "create_page", "arguments": { "title": "Big", "content": markdown_of(LIMIT + 1) } } });
    let rejected = server
        .post("/mcp", Some(&agent), big.to_string().as_bytes())
        .json();
    assert_eq!(rejected["result"]["isError"], true);
    assert_eq!(
        rejected["result"]["structuredContent"]["code"],
        "over_limit"
    );
    assert_eq!(server.get("/mcp", Some(&agent)).status, 405);
}

#[test]
fn a_tracker_row_is_updated_through_the_door_and_an_over_limit_write_to_it_changes_nothing() {
    let v =
        support::TestVault::from_dir("serve-tracker", &support::fixture("vaults/tracker/input"));
    init(&v);
    let agent = add_token(&v, "agent", true);
    let server = Server::start(&v);
    let row = "Opportunities/Fictional Company 01.md";

    let read = server
        .call(&agent, "read_page", &json!({ "page": row }))
        .json();
    let base = read["revision"].as_str().unwrap().to_string();
    assert_eq!(base, v.hash(row));
    let before = files(&v);

    // too much content: rejected, every file as it was
    let big = as_reply(&server.call(
        &agent,
        "edit_page",
        &json!({ "page": row, "base_revision": base, "content": markdown_of(LIMIT + 1) }),
    ));
    big.expect("rejected", Some("over_limit"));
    assert_eq!(files(&v), before);

    // a row's value changed through update_row
    let updated = as_reply(&server.call(
        &agent,
        "update_row",
        &json!({ "row": row, "base_revision": base, "properties": { "Fit Score": 77 } }),
    ));
    updated.expect("applied", None);
    assert_eq!(
        updated.get("/properties/Fit Score"),
        &json!(77),
        "{}",
        updated.describe()
    );
    let after = v.read_text(row);
    assert!(after.contains("\"Fit Score\": 77"), "{after}");
    assert!(
        after.contains("\"Company\": \"Fictional Company 01\""),
        "the other properties are as they were"
    );
    let rows = server
        .call(
            &agent,
            "list_rows",
            &json!({ "database": "Opportunities.md", "limit": 50 }),
        )
        .json();
    let listed = rows["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == row)
        .unwrap_or_else(|| panic!("{rows}"));
    assert_eq!(listed["values"]["Fit Score"], json!(77));
    let _ = (R1, Value::Null);
}
