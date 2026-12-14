//! Invalid display blocks are advisory, including on unchanged writes and batch receipts.
mod support;

use serde_json::json;
use support::TestVault;

const STATS: &str = "~~~stats\nitems: []\n~~~\n";
const STATUS: &str = "> [!status|state:unknown]\n> Needs you: Review\n";

#[test]
fn cli_warns_about_the_landed_body_without_rewriting_it() {
    let v = TestVault::with_files("rich-cli", &[]);
    let cli = v.cli_as("claude");
    let created = cli.create("Report", STATS);
    created.expect("applied", None);
    let path = created.str("path").unwrap();
    let warning = created.get("/warnings/0").as_str().unwrap();
    assert!(warning.contains("stats"));
    assert!(v.read_text(path).ends_with(STATS));

    let appended = cli.append(path, &created.rev(), STATUS);
    appended.expect("applied", None);
    assert_eq!(appended.get("/warnings").as_array().unwrap().len(), 2);
    assert!(v.read_text(path).ends_with(STATUS));

    let replaced = cli.edit_content(path, &appended.rev(), STATS);
    replaced.expect("applied", None);
    assert_eq!(replaced.get("/warnings"), created.get("/warnings"));
    let before = v.read_bytes(path);
    let unchanged = cli.edit_content(path, &replaced.rev(), STATS);
    unchanged.expect("applied", None);
    assert_eq!(unchanged.get("/noop"), true);
    assert_eq!(unchanged.get("/warnings"), replaced.get("/warnings"));
    assert_eq!(v.read_bytes(path), before);

    let clean = cli.edit_content(path, &unchanged.rev(), "```example\nitems: []\n```\n");
    clean.expect("applied", None);
    assert!(clean.json.get("warnings").is_none());
}

#[test]
fn mcp_batch_keeps_each_writes_warnings_on_replay() {
    let v = TestVault::with_files("rich-mcp", &[("A.md", b"---\nid: aaaa\n---\n# A\n")]);
    let base = v.cli_as("claude").read("A.md").rev();
    let mut mcp = v.mcp("claude");
    let args = json!({
        "idempotency_key": "claude:rich:1",
        "calls": [{"tool": "append_to_page", "arguments": {
            "page": "A.md", "base_revision": base, "content": STATUS
        }}]
    });
    let first = mcp.call("apply_batch", args.clone());
    first.expect("applied", None);
    let warning = first.get("/results/0/warnings/0").as_str().unwrap();
    assert!(warning.contains("status"));
    let replay = mcp.call("apply_batch", args);
    replay.expect("applied", None);
    assert_eq!(replay.get("/replayed"), true);
    assert_eq!(replay.get("/results"), first.get("/results"));
    assert_eq!(v.read_text("A.md").matches(STATUS).count(), 1);
}
