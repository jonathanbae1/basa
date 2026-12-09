//! An agent adds, removes and sets an existing page's frontmatter `tags:` through the command
//! line and the MCP server (`spec/AGENT-API.md` section 4.10a).

mod support;

use serde_json::json;
use support::*;

const PAGE: &str = "Plan.md";
const BODY: &str = "# Plan\n\nText with #inline.\n";

fn vault(label: &str, front: &str) -> TestVault {
    let text = format!("---\n{front}id: \"k3f9a2\"\n---\n{BODY}");
    TestVault::with_files(label, &[(PAGE, text.as_bytes())])
}

#[test]
fn add_remove_and_set_change_only_the_tags_key() {
    let v = vault("tags-modes", "title: Plan\ntags:\n  - alpha\n  - beta\n");
    let cli = v.cli_as("agent");
    let base = v.hash(PAGE);

    let added = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &base,
        "--mode",
        "add",
        "--tag",
        "#Gamma",
        "--tag",
        "ALPHA",
    ]);
    added.expect("applied", None);
    assert_eq!(
        added.get("/tags"),
        &json!(["alpha", "beta", "Gamma"]),
        "{}",
        added.describe()
    );
    let after = v.read_text(PAGE);
    assert!(
        after.contains("tags:\n  - alpha\n  - beta\n  - Gamma\n"),
        "{after}"
    );
    assert!(after.ends_with(BODY), "the body is as it was: {after}");
    assert!(after.contains("title: Plan\n"), "{after}");

    let next = added.revision().unwrap().to_string();
    let removed = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &next,
        "--mode",
        "remove",
        "--tag",
        "beta",
        "--tag",
        "absent",
    ]);
    removed.expect("applied", None);
    assert_eq!(
        removed.get("/tags"),
        &json!(["alpha", "Gamma"]),
        "{}",
        removed.describe()
    );

    let next = removed.revision().unwrap().to_string();
    let set = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &next,
        "--mode",
        "set",
        "--tag",
        "x",
        "--tag",
        "project/y",
    ]);
    set.expect("applied", None);
    assert_eq!(set.get("/tags"), &json!(["x", "project/y"]));

    let next = set.revision().unwrap().to_string();
    let cleared = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &next,
        "--mode",
        "set",
    ]);
    cleared.expect("applied", None);
    assert_eq!(cleared.get("/tags"), &json!([]));
    let after = v.read_text(PAGE);
    assert!(
        !after.contains("tags:"),
        "an empty list removes the key: {after}"
    );
    assert!(
        after.contains("title: Plan\n") && after.ends_with(BODY),
        "{after}"
    );
    // the inline tag of the text is not the frontmatter's and stays
    assert!(
        cli.read(PAGE)
            .get("/tags")
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "inline")
    );
}

#[test]
fn a_page_without_tags_gets_the_key_and_a_repeated_add_writes_nothing() {
    let v = vault("tags-new", "");
    let cli = v.cli_as("agent");
    let base = v.hash(PAGE);
    let first = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &base,
        "--mode",
        "add",
        "--tag",
        "one",
    ]);
    first.expect("applied", None);
    assert!(v.read_text(PAGE).contains("tags:\n  - one\n"));
    let rev = first.revision().unwrap().to_string();
    let again = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &rev,
        "--mode",
        "add",
        "--tag",
        "one",
    ]);
    again.expect("applied", None);
    assert_eq!(again.get("/noop"), &json!(true), "{}", again.describe());
    assert_eq!(v.hash(PAGE), rev);
}

#[test]
fn the_singular_tag_key_does_not_bring_a_removed_tag_back() {
    let v = vault("tags-tag", "tag: solo\n");
    let cli = v.cli_as("agent");
    let base = v.hash(PAGE);
    let removed = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &base,
        "--mode",
        "remove",
        "--tag",
        "solo",
    ]);
    removed.expect("applied", None);
    assert_eq!(removed.get("/tags"), &json!([]), "{}", removed.describe());
    let after = v.read_text(PAGE);
    assert!(
        !after.contains("tag:") && !after.contains("solo"),
        "{after}"
    );
}

#[test]
fn a_stale_base_merges_other_keys_and_conflicts_on_tags() {
    let v = vault("tags-stale", "title: Plan\ntags: [alpha]\n");
    let cli = v.cli_as("agent");
    let base = v.hash(PAGE);
    // the page is read at `base` (this stores it), then somebody else sets the icon
    cli.read(PAGE).expect_read();
    let theirs = format!("---\ntitle: Plan\ntags: [alpha]\nicon: 🔥\nid: \"k3f9a2\"\n---\n{BODY}");
    v.write(PAGE, theirs.as_bytes());
    let merged = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &base,
        "--mode",
        "add",
        "--tag",
        "beta",
    ]);
    merged.expect("merged", None);
    let after = v.read_text(PAGE);
    assert!(
        after.contains("icon: 🔥") && after.contains("beta"),
        "{after}"
    );
    assert_eq!(
        merged.get("/tags"),
        &json!(["alpha", "beta"]),
        "{}",
        merged.describe()
    );

    // a second writer changed tags too: the same key on both sides is a conflict
    let current = v.hash(PAGE);
    cli.read(PAGE).expect_read();
    let theirs = after.replace("beta", "delta");
    v.write(PAGE, theirs.as_bytes());
    let conflict = cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &current,
        "--mode",
        "add",
        "--tag",
        "eta",
    ]);
    conflict.expect("conflict", None);
    assert!(
        conflict.get("/conflict/regions/0/key") == "tags",
        "{}",
        conflict.describe()
    );
}

#[test]
fn bad_arguments_are_refused_before_any_write() {
    let v = vault("tags-bad", "tags: [alpha]\n");
    let cli = v.cli_as("agent");
    let base = v.hash(PAGE);
    let before = v.snapshot();
    cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &base,
        "--mode",
        "add",
    ])
    .expect_error("invalid");
    cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &base,
        "--mode",
        "add",
        "--tag",
        "has space",
    ])
    .expect_error("invalid");
    cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &base,
        "--mode",
        "add",
        "--tag",
        "12",
    ])
    .expect_error("invalid");
    cli.run_write(&[
        "page",
        "tags",
        PAGE,
        "--base-revision",
        &base,
        "--mode",
        "toggle",
        "--tag",
        "a",
    ])
    .expect_error("invalid");
    assert_eq!(v.snapshot(), before);
}

#[test]
fn the_mcp_server_offers_the_tool_and_it_writes() {
    let v = vault("tags-mcp", "tags: [alpha]\n");
    let mut mcp = v.mcp("agent");
    assert!(mcp.tools_list().contains(&"update_page_tags".to_string()));
    let base = v.hash(PAGE);
    let reply = mcp.call(
        "update_page_tags",
        json!({ "page": PAGE, "base_revision": base, "mode": "set", "tags": ["b", "c"] }),
    );
    reply.expect("applied", None);
    assert_eq!(
        reply.get("/tags"),
        &json!(["b", "c"]),
        "{}",
        reply.describe()
    );
    assert!(v.read_text(PAGE).contains("tags:\n  - b\n  - c\n"));
}
