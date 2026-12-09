//! `create_page` and `edit_page` over MCP and the CLI with content over the limit are rejected `over_limit` and the target
//! file's hash is unchanged (spec/AGENT-API.md 3.6, 4.4; FORMAT LIM-1, LIM-2).

mod support;

use serde_json::json;
use support::example::{PLAN_PATH, R1_HASH, plan_vault};
use support::*;

const LIMIT: usize = 4_000_000;

/// Markdown of exactly `len` ASCII bytes made of short lines, so it is real content, not one
/// pathological token.
fn markdown_of(len: usize) -> String {
    let mut text = String::with_capacity(len + 80);
    while text.len() < len {
        text.push_str("lorem ipsum dolor sit amet, consectetur adipiscing elit sed do eiusmod\n\n");
    }
    text.truncate(len);
    text
}

/// A rejection for oversize input: exit 4 / `isError`, `over_limit`, with the numbers of 3.6.
#[track_caller]
fn expect_input_too_large(reply: &Reply, actual: usize, argument: Option<&str>) {
    reply.expect("rejected", Some("over_limit"));
    if let Some(exit) = reply.exit {
        assert_eq!(exit, 4, "{}", reply.describe());
    }
    assert_eq!(
        reply.reason(),
        Some("input_too_large"),
        "{}",
        reply.describe()
    );
    assert_eq!(
        reply.get("/detail/limit_bytes").as_u64(),
        Some(LIMIT as u64),
        "{}",
        reply.describe()
    );
    assert_eq!(
        reply.get("/detail/actual_bytes").as_u64(),
        Some(actual as u64),
        "{}",
        reply.describe()
    );
    if let Some(argument) = argument {
        assert_eq!(
            reply.get("/detail/argument").as_str(),
            Some(argument),
            "{}",
            reply.describe()
        );
    }
}

/// `create_page` then `edit_page` (whole body and one block operation) with oversize content
/// through one door; the vault must be byte-identical afterwards.
fn run_oversize_through(door: &mut dyn Door, v: &TestVault) {
    let label = door.label();
    let base = {
        let read = door.door_read(PLAN_PATH, "markdown");
        read.expect_read();
        read.rev()
    };
    assert_eq!(base, R1_HASH, "{label}: the page is R1");
    let files_before = v.snapshot();
    let big = markdown_of(LIMIT + 1);

    // create_page: no file appears.
    let created = door.door_create("Big", &big);
    expect_input_too_large(&created, LIMIT + 1, Some("content"));
    assert_eq!(
        created.get("/base"),
        &serde_json::Value::Null,
        "{label}: {}",
        created.describe()
    );
    assert!(!v.exists("Big.md"), "{label}: create_page left a file");

    // edit_page with `content`: the page hash does not change.
    let edit_content = door.door_edit_content(PLAN_PATH, &base, &big);
    expect_input_too_large(&edit_content, LIMIT + 1, Some("content"));
    assert_eq!(
        v.hash(PLAN_PATH),
        R1_HASH,
        "{label}: edit_page(content) changed the file"
    );

    // edit_page with one block operation whose markdown is over the limit.
    let ops = json!([replace_op(target(&["Plan", "Week 2"], Some(0)), &big)]);
    let edit_ops = door.door_edit_ops(PLAN_PATH, &base, &ops);
    expect_input_too_large(&edit_ops, LIMIT + 1, None);
    assert_eq!(
        v.hash(PLAN_PATH),
        R1_HASH,
        "{label}: edit_page(ops) changed the file"
    );

    assert_eq!(
        v.snapshot(),
        files_before,
        "{label}: a rejection leaves no vault file changed, added or removed (no conflict copy)"
    );
    // A read after the rejection returns the revision the page had before (3.6).
    let after = door.door_read(PLAN_PATH, "markdown");
    assert_eq!(
        after.revision(),
        Some(R1_HASH),
        "{label}: {}",
        after.describe()
    );
}

#[test]
fn oversize_content_is_rejected_through_the_cli() {
    let v = plan_vault("limits-cli");
    let mut cli = v.cli_as("probe");
    run_oversize_through(&mut cli, &v);
}

#[test]
fn oversize_content_is_rejected_through_mcp() {
    let v = plan_vault("limits-mcp");
    let mut mcp = v.mcp("probe");
    run_oversize_through(&mut mcp, &v);
}

/// LIM-2 allows a body of exactly 4,000,000 bytes, but the page file (frontmatter plus body)
/// would then exceed LIM-1, so the write is refused with `file_too_large` (3.6, step 6).
#[test]
fn body_within_input_limit_but_file_over_page_limit_is_rejected() {
    let v = plan_vault("limits-file-limit");
    let files_before = v.snapshot();
    let body = markdown_of(LIMIT);

    let cli = v.cli_as("probe");
    let created = cli.create("Edge", &body);
    created.expect("rejected", Some("over_limit"));
    assert_eq!(created.exit, Some(4), "{}", created.describe());
    assert_eq!(
        created.reason(),
        Some("file_too_large"),
        "{}",
        created.describe()
    );
    assert_eq!(
        created.get("/detail/limit_bytes").as_u64(),
        Some(LIMIT as u64)
    );

    let mut mcp = v.mcp("probe");
    let via_mcp = mcp.door_create("Edge", &body);
    via_mcp.expect("rejected", Some("over_limit"));
    assert_eq!(
        via_mcp.reason(),
        Some("file_too_large"),
        "{}",
        via_mcp.describe()
    );

    let base = cli.read(PLAN_PATH).rev();
    let edit = cli.edit_content(PLAN_PATH, &base, &body);
    edit.expect("rejected", Some("over_limit"));
    assert_eq!(edit.reason(), Some("file_too_large"), "{}", edit.describe());

    assert_eq!(v.snapshot(), files_before, "nothing in the vault changed");
}
