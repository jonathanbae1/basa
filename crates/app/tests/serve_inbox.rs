//! The hub's Inbox read state: `GET` and `POST /v1/inbox` (device tokens only), the merge rule, the limits and that the
//! state survives a restart and is no part of the manifest.

mod serve_common;
mod support;

use serde_json::{Value, json};
use serve_common::*;
use std::fs;
use support::example::plan_vault;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn key(digit: char) -> String {
    format!("page-1@{}", digit.to_string().repeat(64))
}

fn entry(s: &str, l: u64) -> Value {
    json!({ "s": s, "l": l, "ms": now_ms() })
}

fn post(server: &Server, token: &str, entries: Value) -> Resp {
    server.post(
        "/v1/inbox",
        Some(token),
        json!({ "entries": entries }).to_string().as_bytes(),
    )
}

#[test]
fn an_agent_token_may_not_use_the_inbox_routes() {
    let v = plan_vault("serve-inbox-agent");
    init(&v);
    let agent = add_token(&v, "agent", true);
    let server = Server::start(&v);
    for response in [
        server.get("/v1/inbox", Some(&agent)),
        post(&server, &agent, json!({})),
    ] {
        assert_eq!(response.status, 403, "{}", response.text());
        assert_eq!(response.json()["code"], "forbidden");
    }
    assert_eq!(server.get("/v1/inbox", None).status, 401);
    assert_eq!(post(&server, "basa_0000", json!({})).status, 401);
}

#[test]
fn entries_merge_per_key_and_an_entry_wins_only_with_a_greater_l() {
    let v = plan_vault("serve-inbox-merge");
    init(&v);
    let device = add_token(&v, "desk", false);
    let server = Server::start(&v);
    let (a, b) = (key('a'), key('b'));

    let empty = server.get("/v1/inbox", Some(&device));
    assert_eq!(empty.status, 200);
    assert_eq!(empty.json()["entries"], json!({}));

    let reply = post(
        &server,
        &device,
        json!({ a.clone(): entry("read", 5), b.clone(): entry("cleared", 2) }),
    );
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.json()["entries"][&a]["s"], "read");
    assert_eq!(reply.json()["lamport"], 5);

    // equal and lower l leave the stored entry; the other key is untouched by a request that does not name it
    let reply = post(&server, &device, json!({ a.clone(): entry("unread", 5) }));
    assert_eq!(reply.json()["entries"][&a]["s"], "read");
    let reply = post(&server, &device, json!({ a.clone(): entry("unread", 4) }));
    assert_eq!(reply.json()["entries"][&a]["s"], "read");
    assert_eq!(reply.json()["entries"][&b]["s"], "cleared");
    // a greater l replaces
    let reply = post(&server, &device, json!({ a.clone(): entry("unread", 6) }));
    assert_eq!(reply.json()["entries"][&a]["s"], "unread");
    assert_eq!(reply.json()["entries"][&a]["l"], 6);
    assert_eq!(server.get("/v1/inbox", Some(&device)).json(), reply.json());
}

#[test]
fn the_etag_names_the_content_and_the_state_is_not_the_manifest() {
    let v = plan_vault("serve-inbox-etag");
    init(&v);
    let device = add_token(&v, "desk", false);
    let server = Server::start(&v);
    let seq = server.manifest(&device)["seq"].clone();

    let first = post(&server, &device, json!({ key('a'): entry("read", 1) }));
    let etag = first.header("etag").expect("an etag").to_string();
    let same = server.get("/v1/inbox", Some(&device));
    assert_eq!(same.header("etag"), Some(etag.as_str()));
    let cached = http(
        &server.addr,
        "GET",
        "/v1/inbox",
        Some(&device),
        &[("If-None-Match", &etag)],
        &[],
        None,
    );
    assert_eq!(cached.status, 304);
    assert!(cached.body.is_empty());

    // a merge that changes nothing keeps the etag; one that changes something moves it
    let tie = post(&server, &device, json!({ key('a'): entry("unread", 1) }));
    assert_eq!(tie.header("etag"), Some(etag.as_str()));
    let moved = post(&server, &device, json!({ key('a'): entry("unread", 2) }));
    assert_ne!(moved.header("etag"), Some(etag.as_str()));

    assert_eq!(
        server.manifest(&device)["seq"],
        seq,
        "the Inbox does not raise seq"
    );
    let manifest = server.manifest(&device);
    assert!(
        manifest["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| !e["path"].as_str().unwrap().contains("inbox")),
        "{manifest}"
    );
}

#[test]
fn a_request_with_an_entry_that_is_not_valid_or_too_large_changes_nothing() {
    let v = plan_vault("serve-inbox-limits");
    init(&v);
    let device = add_token(&v, "desk", false);
    let server = Server::start(&v);
    let before = post(&server, &device, json!({ key('a'): entry("read", 1) })).json();

    for (label, entries) in [
        (
            "a key that is no change",
            json!({ key('c'): entry("read", 2), "removed-1": entry("read", 2) }),
        ),
        (
            "an uppercase revision",
            json!({ format!("page@{}", "A".repeat(64)): entry("read", 2) }),
        ),
        (
            "a state that does not exist",
            json!({ key('c'): entry("archived", 2) }),
        ),
        (
            "an l past 2^53",
            json!({ key('c'): entry("read", (1u64 << 53) + 1) }),
        ),
        (
            "a change dated two days ahead",
            json!({ key('c'): { "s": "read", "l": 2, "ms": now_ms() + 2 * 86_400_000 } }),
        ),
    ] {
        let reply = post(&server, &device, entries);
        assert_eq!(reply.status, 400, "{label}: {}", reply.text());
    }
    let too_many: serde_json::Map<String, Value> = (0..4001)
        .map(|n| (format!("p{n}@{}", "a".repeat(64)), entry("read", 2)))
        .collect();
    let reply = post(&server, &device, Value::Object(too_many));
    assert_eq!(reply.status, 413, "{}", reply.text());
    assert_eq!(reply.json()["code"], "over_limit");
    let huge = vec![b' '; 1024 * 1024 + 1024];
    assert_eq!(server.post("/v1/inbox", Some(&device), &huge).status, 413);
    assert_eq!(
        server.post("/v1/inbox", Some(&device), b"not json").status,
        400
    );

    assert_eq!(
        server.get("/v1/inbox", Some(&device)).json(),
        before,
        "nothing was kept"
    );

    // an entry whose change is older than 30 days is dropped, not stored
    let old = json!({ key('d'): { "s": "read", "l": 3, "ms": now_ms() - 31 * 86_400_000 } });
    let reply = post(&server, &device, old);
    assert_eq!(reply.status, 200);
    assert!(reply.json()["entries"].get(key('d')).is_none());
}

#[test]
fn the_state_is_in_the_hub_state_directory_and_survives_a_restart() {
    let v = plan_vault("serve-inbox-restart");
    let state = init(&v)["state_dir"].as_str().unwrap().to_string();
    let device = add_token(&v, "desk", false);
    let server = Server::start(&v);
    post(&server, &device, json!({ key('a'): entry("cleared", 4) }));
    let file: Value =
        serde_json::from_slice(&fs::read(format!("{state}/sync/inbox.json")).unwrap()).unwrap();
    assert_eq!(file["version"], 1);
    assert_eq!(file["entries"][key('a')]["s"], "cleared");
    server.stop();

    let server = Server::start(&v);
    let reply = server.get("/v1/inbox", Some(&device));
    assert_eq!(reply.json()["entries"][key('a')]["s"], "cleared");
    assert_eq!(reply.json()["lamport"], 4);
    server.stop();

    // a file the hub cannot read stops it, rather than starting over empty
    fs::write(format!("{state}/sync/inbox.json"), b"{not json").unwrap();
    let out = basa()
        .arg("serve")
        .args(["--listen", "127.0.0.1:0"])
        .arg("--vault")
        .arg(&v.vault)
        .env("BASA_STATE_DIR", &v.state)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("inbox.json"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
