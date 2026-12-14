//! MCP 2025-11-25 resources and prompts, exercised over the real binary's stdio transport.

mod support;

use std::time::Duration;

use serde_json::{Value, json};
use support::{McpClient, TestVault, fixture};

const DATABASE: &str = "Opportunities.md";
const PAGE: &str = "basa://page/review";
const GUIDE: &str = "basa://guide";
const BLOCKS: &str = "basa://blocks/schema";

#[track_caller]
fn call(mcp: &mut McpClient, method: &str, params: Value) -> Value {
    let mut reply = mcp.request(method, params);
    assert!(reply.get("error").is_none(), "{method}: {reply}");
    reply["result"].take()
}

#[track_caller]
fn read(mcp: &mut McpClient, uri: &str, mime: &str) -> String {
    let response = call(mcp, "resources/read", json!({"uri": uri}));
    let contents = response["contents"].as_array().unwrap();
    assert_eq!(contents.len(), 1);
    assert_eq!(contents[0]["uri"], uri);
    assert_eq!(contents[0]["mimeType"], mime);
    contents[0]["text"].as_str().unwrap().to_owned()
}

fn tracker(label: &str) -> TestVault {
    let v = TestVault::from_dir(label, &fixture("vaults/tracker/input"));
    v.write(
        "Review.md",
        b"---\nid: \"review\"\n---\n## Review\n\nSome **Markdown**.\n",
    );
    v
}

#[test]
fn blocks_schema_needs_no_vault_and_matches_core() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_basa"))
        .args(["blocks", "--schema"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        basa_core::rich_blocks::schema()
    );
}

#[test]
fn resource_discovery_reads_the_guide_markdown_and_database_reply() {
    let v = tracker("mcp-read");
    let cli = v.cli_as("writer");
    let trashed = cli.create("Old", "Must not be readable as a resource");
    trashed.expect("applied", None);
    let trashed_id = trashed.json["id"].as_str().unwrap();
    cli.run(&[
        "page",
        "trash",
        trashed_id,
        "--base-revision",
        &trashed.rev(),
    ])
    .expect("applied", None);

    let mut mcp = v.mcp("reader");
    assert_eq!(
        mcp.capabilities["resources"],
        json!({"subscribe": true, "listChanged": false})
    );
    assert_eq!(mcp.capabilities["prompts"], json!({"listChanged": false}));

    let listed = call(&mut mcp, "resources/list", json!({}));
    let resources = listed["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 2, "the vault's pages are not enumerated");
    assert_eq!(resources[0]["uri"], GUIDE);
    assert_eq!(resources[0]["mimeType"], "text/markdown");
    assert_eq!(resources[1]["uri"], BLOCKS);
    assert_eq!(resources[1]["mimeType"], "application/json");
    assert_eq!(
        read(&mut mcp, BLOCKS, "application/json"),
        basa_core::rich_blocks::schema().to_string()
    );
    let listed = call(&mut mcp, "resources/templates/list", json!({}));
    let templates = listed["resourceTemplates"].as_array().unwrap();
    assert_eq!(templates.len(), 2);
    for (uri, mime) in [
        ("basa://page/{id}", "text/markdown"),
        ("basa://db/{id}/schema", "application/json"),
    ] {
        assert!(
            templates
                .iter()
                .any(|item| item["uriTemplate"] == uri && item["mimeType"] == mime),
            "{listed}"
        );
    }
    assert_eq!(
        read(&mut mcp, GUIDE, "text/markdown"),
        include_str!("../../../docs/agent-guide.md")
    );

    let page = mcp.call("read_page", json!({"page":"review", "format":"markdown"}));
    page.expect_read();
    assert_eq!(read(&mut mcp, PAGE, "text/markdown"), page.json["content"]);

    let schema = mcp.call("describe_database", json!({"database": DATABASE}));
    schema.expect_read();
    let uri = format!(
        "basa://db/{}/schema",
        schema.json["database"]["id"].as_str().unwrap()
    );
    let text = read(&mut mcp, &uri, "application/json");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), schema.json);

    for uri in [
        "basa://page/no-such-page",
        "basa://page/Review.md",
        "basa://db/Opportunities/schema", // A valid describe_database title, but not an id.
        "basa://db/review/schema",        // A page, not a database.
        &format!("basa://page/{trashed_id}"),
    ] {
        for method in ["resources/read", "resources/subscribe"] {
            let reply = mcp.request(method, json!({"uri": uri}));
            assert_eq!(reply["error"]["code"], -32002, "{reply}");
            assert_eq!(reply["error"]["data"]["uri"], uri);
        }
    }
    let malformed = mcp.request("resources/read", json!({"uri": 10}));
    assert_eq!(malformed["error"]["code"], -32602, "{malformed}");
}

#[track_caller]
fn expect_update(mcp: &mut McpClient, uri: &str) {
    let expected =
        json!({"jsonrpc":"2.0", "method":"notifications/resources/updated", "params":{"uri":uri}});
    let actual = mcp.next_notification(Duration::from_secs(8));
    assert_eq!(
        actual,
        Some(expected),
        "server stderr: {}",
        mcp.stderr_text()
    );
}

#[test]
fn subscriptions_follow_watcher_batches_for_pages_and_schemas() {
    let v = tracker("mcp-watch");
    v.write("Other.md", b"---\nid: \"other\"\n---\nOther notes.\n");
    let cli = v.cli_as("external-writer");
    let db = cli.read(DATABASE);
    db.expect_read();
    let schema_uri = format!("basa://db/{}/schema", db.json["id"].as_str().unwrap());
    let mut mcp = v.mcp("subscriber");
    for uri in [PAGE, PAGE, &schema_uri] {
        assert_eq!(
            call(&mut mcp, "resources/subscribe", json!({"uri": uri})),
            json!({})
        );
    }

    let changed = cli.append("review", &cli.read("review").rev(), "Appended externally.");
    changed.expect("applied", None);
    expect_update(&mut mcp, PAGE);
    assert!(read(&mut mcp, PAGE, "text/markdown").contains("Appended externally."));

    let renamed = cli.run(&[
        "page",
        "rename",
        "review",
        "--base-revision",
        &changed.rev(),
        "--title",
        "Renamed Review",
    ]);
    renamed.expect("applied", None);
    expect_update(&mut mcp, PAGE);
    let changed = cli.append("review", &renamed.rev(), "Changed after rename.");
    changed.expect("applied", None);
    expect_update(&mut mcp, PAGE);

    assert_eq!(
        call(&mut mcp, "resources/unsubscribe", json!({"uri": PAGE})),
        json!({})
    );
    cli.append("review", &changed.rev(), "No longer subscribed")
        .expect("applied", None);
    cli.append("other", &cli.read("other").rev(), "Never subscribed")
        .expect("applied", None);
    // A later positive control proves the watcher is still delivering file changes.
    cli.append(DATABASE, &db.rev(), "The database page itself changed.")
        .expect("applied", None);
    expect_update(&mut mcp, &schema_uri);
    assert_eq!(
        mcp.next_notification(Duration::from_millis(1250)),
        None,
        "unexpected duplicate or unsubscribed update"
    );
}

#[track_caller]
fn prompt_text(result: &Value, index: usize) -> &str {
    let message = &result["messages"][index];
    assert_eq!(message["role"], "user", "{message}");
    assert_eq!(message["content"]["type"], "text", "{message}");
    message["content"]["text"].as_str().unwrap()
}

#[test]
fn prompts_discover_argument_requirements_and_return_workflows() {
    let v = TestVault::empty("mcp-prompts");
    let mut mcp = v.mcp("reviewer");
    let listed = call(&mut mcp, "prompts/list", json!({}));
    let prompts = listed["prompts"].as_array().unwrap();
    assert_eq!(prompts.len(), 3);
    for (name, expected) in [
        ("weekly_review", vec![("since", false)]),
        ("triage_inbox", vec![]),
        (
            "file_conversation",
            vec![
                ("conversation", true),
                ("app", true),
                ("url", false),
                ("model", true),
            ],
        ),
    ] {
        let prompt = prompts.iter().find(|p| p["name"] == name).unwrap();
        let args: Vec<_> = prompt["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| {
                (
                    arg["name"].as_str().unwrap(),
                    arg["required"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(args, expected);
    }

    let weekly = call(&mut mcp, "prompts/get", json!({"name":"weekly_review"}));
    let body = prompt_text(&weekly, 0);
    for step in [
        r#"changes_since with {"limit":100}"#,
        "next_cursor",
        r#"list_tasks with {"status":"open","limit":100,"offset":0}"#,
        "Summarize",
    ] {
        assert!(body.contains(step), "missing {step:?}: {body}");
    }
    let since = call(
        &mut mcp,
        "prompts/get",
        json!({"name":"weekly_review", "arguments":{"since":"2024-02-29"}}),
    );
    assert_eq!(prompt_text(&since, 0), body);
    assert_eq!(
        serde_json::from_str::<Value>(prompt_text(&since, 1)).unwrap(),
        json!({"since":"2024-02-29"})
    );

    let triage = call(&mut mcp, "prompts/get", json!({"name":"triage_inbox"}));
    assert_eq!(
        triage,
        call(
            &mut mcp,
            "prompts/get",
            json!({"name":"triage_inbox", "arguments":{}})
        )
    );
    let body = prompt_text(&triage, 0);
    for step in [
        "Inbox page of captured notes",
        "search_pages",
        "read_page",
        "edit_page",
        "create_page",
        "Only after a destination write lands",
    ] {
        assert!(body.contains(step), "missing {step:?}: {body}");
    }

    let mut args = json!({"conversation":"You: A question\nClaude: An answer", "app":"claude", "model":"test-model"});
    for url in [None, Some("https://example.com/chat/123")] {
        if let Some(url) = url {
            args["url"] = json!(url);
        }
        let filed = call(
            &mut mcp,
            "prompts/get",
            json!({"name":"file_conversation", "arguments":args}),
        );
        let body = prompt_text(&filed, 0);
        for step in [
            "Sources",
            "Topics",
            "assign_id",
            "source_app",
            "source_url",
            "source_model",
            "captured",
            "[[<source title>#^<turn id>]]",
            "idempotency_key = <app>:<conversation id>:<turn index>",
            "Every write call",
            "replayed true",
            "apply_batch",
        ] {
            assert!(body.contains(step), "missing {step:?}: {body}");
        }
        assert!(
            !body.contains("omit the unsupported"),
            "the prompt lets a client leave the key out again: {body}"
        );
        assert_eq!(
            serde_json::from_str::<Value>(prompt_text(&filed, 1)).unwrap(),
            args
        );
    }
}

#[test]
fn invalid_prompt_arguments_get_json_rpc_invalid_params() {
    let v = TestVault::empty("mcp-prompt-errors");
    let mut mcp = v.mcp("reviewer");
    for (params, expected) in [
        (
            json!({"name":"file_conversation", "arguments":{"app":"claude", "model":"test"}}),
            "conversation",
        ),
        (
            json!({"name":"weekly_review", "arguments":{"since":"2026-02-29"}}),
            "since",
        ),
        (
            json!({"name":"weekly_review", "arguments":{"since":7}}),
            "since",
        ),
        (
            json!({"name":"triage_inbox", "arguments":{"extra":"value"}}),
            "extra",
        ),
        (json!({"name":"unknown"}), "Unknown prompt"),
    ] {
        let reply = mcp.request("prompts/get", params);
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
        assert!(
            reply["error"]["message"]
                .as_str()
                .unwrap()
                .contains(expected),
            "{reply}"
        );
    }
}
