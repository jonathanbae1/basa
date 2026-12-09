//! `on_conflict: reject` for agents nobody watches: a stale write that overlaps a newer edit is `rejected` with code
//! `conflict` and changes nothing, no conflict copy included; the default still keeps a copy; a stale write that merges
//! cleanly is still `merged`. Spec: AGENT-API 3.3, 3.7, 4.5, 4.7.

mod serve_common;
mod support;

use serde_json::json;
use serve_common::{Server, add_token, init};
use support::*;

const PAGE: &str = "Plan.md";
const TEXT: &[u8] = b"---\nid: plan0001\n---\n# Plan\n\nFirst\n\nSecond\n";

/// A page, the revision two writers read, and a newer edit of its first paragraph by `person`.
fn stale(label: &str) -> (TestVault, String) {
    let v = TestVault::with_files(label, &[(PAGE, TEXT)]);
    let read = v.cli().read(PAGE).rev();
    v.cli_as("person")
        .edit_ops(
            PAGE,
            &read,
            &json!([replace_op(
                target(&["Plan"], Some(0)),
                "First, by the person"
            )]),
            &[],
        )
        .expect("applied", None);
    (v, read)
}

fn edit_first(cli: &Cli, base: &str, on_conflict: Option<&str>) -> Reply {
    let ops = json!([replace_op(target(&["Plan"], Some(0)), "First, by the bot")]).to_string();
    let mut args = vec!["page", "edit", PAGE, "--base-revision", base, "--ops", &ops];
    if let Some(choice) = on_conflict {
        args.extend(["--on-conflict", choice]);
    }
    cli.run_write(&args)
}

#[test]
fn a_rejected_stale_edit_writes_nothing_and_keeps_no_copy() {
    let (v, read) = stale("on-conflict-reject");
    let before = v.snapshot();
    let reply = edit_first(&v.cli_as("bot"), &read, Some("reject"));
    reply.expect("rejected", Some("conflict"));
    assert_eq!(
        reply.exit,
        Some(3),
        "the next step is a conflict's: read again: {}",
        reply.describe()
    );
    assert_eq!(reply.reason(), Some("conflict"), "{}", reply.describe());
    assert_eq!(
        reply.get("/detail/why").as_str(),
        Some("regions"),
        "{}",
        reply.describe()
    );
    assert!(
        reply
            .get("/hint")
            .as_str()
            .is_some_and(|h| h.contains("no conflict copy")),
        "{}",
        reply.describe()
    );
    assert_eq!(
        v.snapshot(),
        before,
        "no file changed and no copy was written"
    );
    assert!(v.conflict_copies("").is_empty());

    // the same request with the default keeps a copy (control)
    let copied = edit_first(&v.cli_as("bot"), &read, None);
    copied.expect("conflict", None);
    assert_eq!(v.conflict_copies("").len(), 1, "{}", copied.describe());
}

#[test]
fn a_stale_edit_that_does_not_overlap_is_still_merged_under_reject() {
    let (v, read) = stale("on-conflict-merge");
    let ops = json!([replace_op(target(&["Plan"], Some(1)), "Second, by the bot")]).to_string();
    let reply = v.cli_as("bot").run_write(&[
        "page",
        "edit",
        PAGE,
        "--base-revision",
        &read,
        "--ops",
        &ops,
        "--on-conflict",
        "reject",
    ]);
    reply.expect("merged", None);
    let text = v.read_text(PAGE);
    assert!(
        text.contains("First, by the person") && text.contains("Second, by the bot"),
        "{text}"
    );
}

#[test]
fn a_rejected_stale_trash_leaves_the_page() {
    let (v, read) = stale("on-conflict-trash");
    let reply = v.cli_as("bot").run_write(&[
        "page",
        "trash",
        PAGE,
        "--base-revision",
        &read,
        "--on-conflict",
        "reject",
    ]);
    reply.expect("rejected", Some("conflict"));
    assert_eq!(
        reply.get("/detail/why").as_str(),
        Some("stale_trash"),
        "{}",
        reply.describe()
    );
    assert!(v.exists(PAGE), "the page is not trashed");
}

/// The race inside a restore (a write between its read and its locked write) is driven in `basa-vault`
/// (`a_restore_overtaken_by_an_overlapping_write_honours_on_conflict`); here the door takes the argument, and a
/// restore nothing overtakes still applies under `reject`.
#[test]
fn restore_page_takes_on_conflict() {
    let (v, read) = stale("on-conflict-restore");
    let reply = v.cli_as("bot").run_write(&[
        "page",
        "restore",
        PAGE,
        "--revision",
        &read,
        "--on-conflict",
        "reject",
    ]);
    reply.expect("applied", None);
    assert_eq!(v.read_bytes(PAGE), TEXT, "the version is back");
}

#[test]
fn the_mcp_door_takes_on_conflict_and_flags_the_rejection_as_an_error() {
    let (v, read) = stale("on-conflict-mcp");
    let before = v.snapshot();
    let mut mcp = v.mcp("bot");
    let reply = mcp.call(
        "edit_page",
        json!({
            "page": PAGE,
            "base_revision": read,
            "ops": [replace_op(target(&["Plan"], Some(0)), "First, by the bot")],
            "on_conflict": "reject"
        }),
    );
    reply.expect("rejected", Some("conflict"));
    assert_eq!(reply.is_error, Some(true));
    assert_eq!(v.snapshot(), before);

    // a value other than copy or reject is refused before anything is read
    let bad = mcp.call(
        "edit_page",
        json!({ "page": PAGE, "base_revision": read, "ops": [], "on_conflict": "skip" }),
    );
    bad.expect_error("invalid");
    assert_eq!(mcp.shutdown(), Some(0));
}

/// An agent writes through the hub's HTTP door: the same argument, the same refusal, on the hub's vault.
#[test]
fn the_hub_s_http_door_takes_on_conflict() {
    let v = TestVault::with_files("on-conflict-hub", &[(PAGE, TEXT)]);
    init(&v);
    let agent = add_token(&v, "agent", true);
    let person = add_token(&v, "person", true);
    let server = Server::start(&v);
    let read = server
        .call(&agent, "read_page", &json!({ "page": PAGE }))
        .json()["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let edit = |token: &str, text: &str, on_conflict: Option<&str>| {
        let mut args = json!({ "page": PAGE, "base_revision": read, "ops": [replace_op(target(&["Plan"], Some(0)), text)] });
        if let Some(choice) = on_conflict {
            args["on_conflict"] = json!(choice);
        }
        server.call(token, "edit_page", &args).json()
    };
    assert_eq!(
        edit(&person, "First, by the person", None)["outcome"],
        "applied"
    );
    let page = v.read_text(PAGE);

    let refused = edit(&agent, "First, by agent", Some("reject"));
    assert_eq!(
        (refused["outcome"].as_str(), refused["code"].as_str()),
        (Some("rejected"), Some("conflict")),
        "{refused}"
    );
    assert_eq!(v.read_text(PAGE), page, "the hub's page is unchanged");
    assert!(v.conflict_copies("").is_empty(), "no copy on the hub");
}
