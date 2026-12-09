//! `add_attachment` (AGENT-API 4.18): an agent stores a text file under `attachments/`, such as an HTML dashboard. It never
//! replaces a file, refuses a page's `.md` name, and on the hub the file is attributed to the agent's token in the
//! manifest and the git commit.

mod serve_common;
mod support;

use serde_json::json;
use serve_common::{Server, add_token, entry, git, hash, init, wait_for};
use std::fs;
use support::*;

const PAGE: (&str, &[u8]) = ("Plan.md", b"---\nid: plan0001\n---\n# Plan\n");

#[test]
fn a_file_is_stored_under_attachments_and_a_taken_name_gets_a_number() {
    let v = TestVault::with_files("attach-cli", &[PAGE]);
    let agent = v.cli_as("agent");

    let first = agent.run(&["file", "add", "dashboard.html", "--content", "<p>first</p>"]);
    assert_eq!(first.exit, Some(0), "{}", first.describe());
    assert_eq!(
        first.json["path"],
        "attachments/dashboard.html",
        "{}",
        first.describe()
    );
    assert_eq!(first.json["size"], 12);
    assert_eq!(first.json["revision"], hash(b"<p>first</p>"));
    assert_eq!(v.read_text("attachments/dashboard.html"), "<p>first</p>");

    let second = agent.run(&[
        "file",
        "add",
        "dashboard.html",
        "--content",
        "<p>second</p>",
    ]);
    assert_eq!(
        second.json["path"],
        "attachments/dashboard 2.html",
        "{}",
        second.describe()
    );
    assert_eq!(
        v.read_text("attachments/dashboard.html"),
        "<p>first</p>",
        "the first file is never replaced"
    );
    assert_eq!(v.read_text("attachments/dashboard 2.html"), "<p>second</p>");
}

#[test]
fn a_page_name_a_folder_or_empty_content_is_refused_and_nothing_is_stored() {
    let v = TestVault::with_files("attach-refused", &[PAGE]);
    let agent = v.cli_as("agent");
    for (name, content) in [
        ("Notes.md", "# Notes"),
        ("x.m-d", "cleaned to x.md, a page"),
        ("board.canvas", "{}"),
        ("../escape.html", "x"),
        (".hidden.html", "x"),
        ("empty.html", ""),
    ] {
        let reply = agent.run(&["file", "add", name, "--content", content]);
        assert_eq!(reply.exit, Some(2), "{name}: {}", reply.describe());
        assert_eq!(
            reply.reason(),
            Some("bad_argument"),
            "{name}: {}",
            reply.describe()
        );
    }
    assert!(!v.path("attachments").exists(), "nothing was stored");
    assert!(!v.path("Notes.md").exists() && !v.path("../escape.html").exists());
}

/// The hub's HTTP door, under an agent token. The manifest names it as the file's writer, so
/// a device adopts the file under `agent`, and the hub's commit is authored by it.
#[test]
fn on_the_hub_the_file_is_attributed_to_the_agent_s_token() {
    let hub = TestVault::with_files("attach-hub", &[PAGE]);
    init(&hub);
    let agent = add_token(&hub, "agent", true);
    let mac = add_token(&hub, "mac", false);
    let server = Server::start(&hub);
    let html = "<!doctype html><title>Dashboard</title>";

    let reply = server
        .call(
            &agent,
            "add_attachment",
            &json!({ "name": "dashboard.html", "content": html }),
        )
        .json();
    assert_eq!(reply["path"], "attachments/dashboard.html", "{reply}");
    assert_eq!(
        fs::read_to_string(hub.path("attachments/dashboard.html")).unwrap(),
        html
    );

    let manifest = server.manifest(&mac);
    assert_eq!(
        entry(&manifest, "attachments/dashboard.html").map(|e| e["rev"].clone()),
        Some(json!(hash(html.as_bytes())))
    );
    assert_eq!(
        manifest["by"]["attachments/dashboard.html"], "agent",
        "{manifest}"
    );

    let author = wait_for("the hub's commit of the file", 30, || {
        let log = git(
            &hub.vault,
            &[
                "log",
                "-1",
                "--format=%an",
                "--",
                "attachments/dashboard.html",
            ],
        );
        log.first().cloned()
    });
    assert_eq!(author, "agent");
}
