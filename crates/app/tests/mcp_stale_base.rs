//! Two `basa mcp` processes read one revision; both write; the second write is merged or kept as a conflict, never applied
//! over the first. The same again with the second process killed and respawned between its read and its write: the base
//! store holds what the read handed out (spec/AGENT-API.md 6, 8).

mod support;

use serde_json::{Value, json};
use support::example::*;
use support::*;

const TOOLS: [&str; 19] = [
    "list_pages",
    "read_page",
    "search_pages",
    "create_page",
    "edit_page",
    "append_to_page",
    "trash_page",
    "todays_note",
    "list_tags",
    "get_graph",
    "list_rows",
    "update_row",
    "update_page_tags",
    "page_history",
    "page_diff",
    "restore_page",
    "sync_hold",
    "sync_release",
    "add_attachment",
];

#[test]
fn server_speaks_protocol_2025_11_25_and_lists_the_nineteen_tools() {
    let v = plan_vault("mcp-handshake");
    let mut mcp = v.mcp("agent");
    // `start` already asserted the protocol version in the initialize result.
    let listed = mcp.tools_list();
    assert_eq!(
        &listed[..TOOLS.len()],
        TOOLS,
        "tools/list starts with the tools of section 7, in order; later tools append"
    );
    // An unknown tool is a JSON-RPC error, not a tool result (section 6, Errors).
    let unknown = mcp.request(
        "tools/call",
        json!({ "name": "no_such_tool", "arguments": {} }),
    );
    assert_eq!(
        unknown.pointer("/error/code").and_then(Value::as_i64),
        Some(-32602),
        "{unknown}"
    );
    // A business error is a tool result with isError (not found, here).
    let missing = mcp.door_read("Missing.md", "markdown");
    missing.expect_error("not_found");
    assert_eq!(missing.is_error, Some(true));
    assert_eq!(
        mcp.shutdown(),
        Some(0),
        "the server exits when standard input closes"
    );
}

#[test]
fn selected_tools_keep_server_order_and_reject_unlisted_calls() {
    let v = plan_vault("mcp-selected");
    let mut mcp = McpClient::start_with(
        &v.vault,
        &v.state,
        "agent",
        &["--tools", "edit_page,read_page"],
    );
    assert_eq!(mcp.tools_list(), ["read_page", "edit_page"]);
    let refused = mcp.request("tools/call", json!({"name": "list_pages"}));
    assert_eq!(refused["error"]["code"], -32602);
    mcp.door_read(PLAN_PATH, "markdown").expect_read();
    assert_eq!(mcp.shutdown(), Some(0));
}

/// A partial read never authorizes a write, also when the page's revision is already in the base store; a full read
/// does (spec/AGENT-API.md 3.2).
#[test]
fn only_a_full_read_hands_out_a_base_for_a_write() {
    let v = plan_vault("partial-read-base");
    let cli = v.cli();
    let mut mcp = v.mcp("agent");
    let parts = json!([{ "page": PLAN_PATH }]);
    let ops = r#"[{"op":"append","markdown":"Added line."}]"#;
    let before = v.hash(PLAN_PATH);

    for stored in [false, true] {
        if stored {
            cli.run(&["page", "read", PLAN_PATH]).expect_read();
        }
        let by_cli = cli.run(&["page", "parts", "--parts", &parts.to_string()]);
        let by_mcp = mcp.call("read_parts", json!({ "parts": parts }));
        for reply in [&by_cli, &by_mcp] {
            let evidence = reply
                .get("/items/0/source/revision")
                .as_str()
                .unwrap_or_else(|| panic!("{}", reply.describe()));
            for refused in [
                cli.run(&["page", "append", PLAN_PATH, "--base-revision", evidence, "--content", "Added line."]),
                cli.run(&["page", "edit", PLAN_PATH, "--base-revision", evidence, "--ops", ops]),
                mcp.call(
                    "append_to_page",
                    json!({ "page": PLAN_PATH, "base_revision": evidence, "content": "Added line." }),
                ),
            ] {
                refused.expect_error("invalid");
                assert_eq!(refused.reason(), Some("bad_revision"), "{}", refused.describe());
            }
            // The same value still reads on.
            let again = json!([{ "page": PLAN_PATH, "revision": evidence }]);
            let again = mcp.call("read_parts", json!({ "parts": again }));
            assert_eq!(
                again.get("/items/0/text"),
                reply.get("/items/0/text"),
                "{}",
                again.describe()
            );
        }
        assert_eq!(
            v.hash(PLAN_PATH),
            before,
            "a refused write leaves the file as it was"
        );
    }

    let read = mcp.door_read(PLAN_PATH, "markdown");
    read.expect_read();
    mcp.call(
        "append_to_page",
        json!({ "page": PLAN_PATH, "base_revision": read.rev(), "content": "Added line." }),
    )
    .expect("applied", None);
    assert_ne!(v.hash(PLAN_PATH), before);
}

/// A and B read R1 through their own MCP servers; A writes; B writes against R1 either after
/// its server was killed and respawned (`restart`) or on the same process.
fn stale_second_writer(label: &str, restart: bool, same_block: bool) {
    let v = plan_vault(label);
    let mut a = v.mcp("agent-a");
    let mut b = v.mcp("agent-b");
    // With a restart only B's process reads: nothing but B's read can have stored R1, and B's
    // process is killed before it writes.
    let read_b = b.door_read(PLAN_PATH, "markdown");
    read_b.expect_read();
    let r1 = read_b.rev();
    assert_eq!(r1, R1_HASH);
    if !restart {
        let read_a = a.door_read(PLAN_PATH, "markdown");
        read_a.expect_read();
        assert_eq!(
            read_a.revision(),
            Some(R1_HASH),
            "both clients hold the same revision"
        );
    }

    if restart {
        b.kill();
    }

    // A writes first and is applied.
    let first = a.door_edit_ops(
        PLAN_PATH,
        &r1,
        &json!([replace_op(
            target(&["Plan", "Week 2"], Some(0)),
            "Ship the CLI and the MCP server."
        )]),
    );
    first.expect("applied", None);
    assert_eq!(first.revision(), Some(R2_HASH), "{}", first.describe());
    let after_a = v.hash(PLAN_PATH);

    // B (a new process after a kill) writes against the revision its read handed out.
    let mut b = if restart { v.mcp("agent-b") } else { b };
    let (b_ops, b_text) = if same_block {
        (
            json!([replace_op(
                target(&["Plan", "Week 2"], Some(0)),
                "Ship the CLI first."
            )]),
            "Ship the CLI first.",
        )
    } else {
        (
            json!([replace_op(
                target(&["Plan", "Week 1"], Some(0)),
                "- Draft the spec\n- Review the spec\n- Ship the draft"
            )]),
            "- Ship the draft",
        )
    };
    let second = b.door_edit_ops(PLAN_PATH, &r1, &b_ops);
    assert_ne!(
        second.outcome(),
        Some("applied"),
        "{label}: a write against a stale revision must never be applied over the first: {}",
        second.describe()
    );
    if same_block {
        second.expect("conflict", None);
        assert_eq!(
            second.is_error,
            Some(true),
            "a conflict is an error result: {}",
            second.describe()
        );
        assert_eq!(
            second.get("/conflict/base_missing").as_bool(),
            Some(false),
            "{label}: the base is stored, so the conflict is a region conflict: {}",
            second.describe()
        );
        let regions = second
            .get("/conflict/regions")
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(regions.len(), 1, "{label}: {}", second.describe());
        assert_eq!(
            regions[0].get("unit").and_then(Value::as_str),
            Some("blocks")
        );
        assert_eq!(
            v.hash(PLAN_PATH),
            after_a,
            "{label}: the page is untouched by the conflict"
        );
        let file = second.conflict_file().expect("conflict copy").to_string();
        let copy = v.read_text(&format!("Projects/{file}"));
        assert!(
            copy.contains(b_text),
            "{label}: the copy holds B's version: {copy}"
        );
        assert!(
            file.contains("(conflict agent-b "),
            "{label}: the copy is named for B's writer: {file}"
        );
        assert!(
            v.read_text(PLAN_PATH)
                .contains("Ship the CLI and the MCP server."),
            "A's version is in the page"
        );
    } else {
        second.expect("merged", None);
        assert_eq!(second.is_error, Some(false), "{}", second.describe());
        assert_eq!(
            second.get("/against").as_str(),
            Some(R2_HASH),
            "{label}: {}",
            second.describe()
        );
        let text = v.read_text(PLAN_PATH);
        assert!(
            text.contains("Ship the CLI and the MCP server."),
            "{label}: A's edit survives: {text}"
        );
        assert!(
            text.contains(b_text),
            "{label}: B's edit is present: {text}"
        );
        assert_eq!(second.revision(), Some(v.hash(PLAN_PATH).as_str()));
    }
}

#[test]
fn second_mcp_writer_on_a_stale_read_is_merged_when_blocks_differ() {
    stale_second_writer("mcp-stale-merge", false, false);
}

#[test]
fn second_mcp_writer_on_a_stale_read_conflicts_when_the_block_is_the_same() {
    stale_second_writer("mcp-stale-conflict", false, true);
}

#[test]
fn killed_and_respawned_second_server_still_merges_disjoint_blocks() {
    stale_second_writer("mcp-restart-merge", true, false);
}

#[test]
fn killed_and_respawned_second_server_still_reports_a_region_conflict() {
    stale_second_writer("mcp-restart-conflict", true, true);
}
