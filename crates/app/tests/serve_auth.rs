//! The hub's tokens and bearer check: `basa serve init`, the token commands, and the bearer check (`401` before the body
//! is read; a revoked token stops while another still works).

mod serve_common;
mod support;

use serde_json::json;
use serve_common::*;
use std::fs;
use support::TestVault;
use support::example::plan_vault;

const ROUTES: &[(&str, &str)] = &[
    ("GET", "/v1/manifest"),
    ("GET", "/v1/whoami"),
    (
        "GET",
        "/v1/blobs/0000000000000000000000000000000000000000000000000000000000000000",
    ),
    (
        "PUT",
        "/v1/blobs/0000000000000000000000000000000000000000000000000000000000000000",
    ),
    ("POST", "/v1/push"),
    ("GET", "/v1/inbox"),
    ("POST", "/v1/inbox"),
    ("POST", "/v1/call/read_page"),
    ("POST", "/mcp"),
];

/// Ends a hub that a failing test left running.
struct KillOnDrop(std::process::Child);

impl std::ops::Deref for KillOnDrop {
    type Target = std::process::Child;
    fn deref(&self) -> &std::process::Child {
        &self.0
    }
}

impl std::ops::DerefMut for KillOnDrop {
    fn deref_mut(&mut self) -> &mut std::process::Child {
        &mut self.0
    }
}

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn init_makes_a_hub_and_refuses_a_second_epoch() {
    let v = plan_vault("serve-init");
    let reply = init(&v);
    let epoch = reply["epoch"].as_str().unwrap();
    assert_eq!(epoch.len(), 32);
    assert_eq!(reply["git"], "initialized");
    assert!(v.path(".git").is_dir(), "git init ran in the vault");
    let state = reply["state_dir"].as_str().unwrap();
    assert_eq!(
        fs::read_to_string(format!("{state}/sync/epoch")).unwrap(),
        epoch
    );
    assert_eq!(
        fs::read_to_string(format!("{state}/sync/seq")).unwrap(),
        "0"
    );
    assert_eq!(
        fs::read_to_string(format!("{state}/tokens.json"))
            .unwrap()
            .trim(),
        "{\"tokens\":[]}"
    );
    let (code, again) = serve_cmd(&v, &["init"]);
    assert_eq!(code, 4, "{again}");
    assert_eq!(again["code"], "exists");
    assert_eq!(
        fs::read_to_string(format!("{state}/sync/epoch")).unwrap(),
        epoch,
        "the epoch did not change"
    );
}

#[test]
fn a_vault_that_was_not_initialized_cannot_be_served_or_given_tokens() {
    let v = plan_vault("serve-uninit");
    let (code, reply) = serve_cmd(&v, &["token", "add", "mac"]);
    assert_eq!(code, 4, "{reply}");
    assert_eq!(reply["code"], "not_found");
    let out = basa()
        .args(["serve", "--listen", "127.0.0.1:0", "--vault"])
        .arg(&v.vault)
        .env("BASA_STATE_DIR", &v.state)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("serve init"),
        "{out:?}"
    );
}

#[test]
fn desktop_hub_stops_when_its_parent_pipe_closes() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let v = plan_vault("serve-desktop");
    init(&v);
    let mut child = KillOnDrop(
        basa()
            .args(["serve", "--listen", "127.0.0.1:0", "--vault"])
            .arg(&v.vault)
            .env("BASA_STATE_DIR", &v.state)
            .env("BASA_SERVE_STDIN", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let startup: serde_json::Value = serde_json::from_str(&line).unwrap();
    let address = startup["listening"].as_str().unwrap();
    assert!(address.starts_with("127.0.0.1:"));
    assert!(std::net::TcpStream::connect(address).is_ok());
    drop(child.stdin.take());
    let status = wait_for("sidecar to release the vault", 10, || {
        child.try_wait().unwrap()
    });
    assert!(status.success());
    assert!(std::net::TcpStream::connect(address).is_err());
}

#[test]
fn the_hub_binds_loopback_only() {
    let v = plan_vault("serve-loopback");
    init(&v);
    for listen in ["0.0.0.0:0", "192.0.2.1:7420", "[::]:0"] {
        let mut child = KillOnDrop(
            basa()
                .args(["serve", "--listen", listen, "--vault"])
                .arg(&v.vault)
                .env("BASA_STATE_DIR", &v.state)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        );
        // a hub that accepted the address would run forever: give it a moment, then fail the test
        let status = wait_for(&format!("{listen} to be refused"), 10, || {
            child.try_wait().unwrap()
        });
        let mut stdout = String::new();
        std::io::Read::read_to_string(child.stdout.as_mut().unwrap(), &mut stdout).unwrap();
        assert_eq!(status.code(), Some(2), "{listen}: {stdout}");
        assert!(stdout.contains("loopback"), "{listen}: {stdout}");
    }
}

#[test]
fn tokens_are_kept_as_hashes_with_immutable_device_ids() {
    let v = plan_vault("serve-tokens");
    let state = init(&v)["state_dir"].as_str().unwrap().to_string();
    let mac = add_token(&v, "mac", false);
    let agent = add_token(&v, "agent", true);
    let file = fs::read_to_string(format!("{state}/tokens.json")).unwrap();
    assert!(
        !file.contains(&mac) && !file.contains(&agent),
        "a token is never stored"
    );
    assert!(file.contains(&hash(mac.as_bytes())), "its SHA-256 is");
    let (code, duplicate) = serve_cmd(&v, &["token", "add", "mac"]);
    assert_eq!(code, 2, "{duplicate}");
    let (_, bad) = serve_cmd(&v, &["token", "add", "has space"]);
    assert_eq!(bad["code"], "invalid");
    let (_, listed) = serve_cmd(&v, &["token", "list"]);
    let tokens = listed["tokens"].as_array().unwrap();
    assert_eq!(tokens.len(), 2);
    assert!(
        tokens
            .iter()
            .all(|t| t.get("hash").is_none() && t["device"].as_str().unwrap().len() == 32)
    );
    let device_of_mac = tokens.iter().find(|t| t["name"] == "mac").unwrap()["device"].clone();
    // revoking and adding the name again gives a new device id
    serve_cmd(&v, &["token", "revoke", "mac"]);
    add_token(&v, "mac", false);
    let (_, listed) = serve_cmd(&v, &["token", "list"]);
    let live: Vec<_> = listed["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["name"] == "mac" && t["revoked"] == false)
        .collect();
    assert_eq!(live.len(), 1);
    assert_ne!(live[0]["device"], device_of_mac);
}

#[test]
fn a_missing_unknown_or_malformed_token_is_401_before_the_body_is_read() {
    let v = plan_vault("serve-401");
    init(&v);
    let token = add_token(&v, "mac", false);
    let server = Server::start(&v);
    let mut altered = token.clone();
    altered.pop();
    altered.push(if token.ends_with('0') { '1' } else { '0' });
    for (method, path) in ROUTES {
        for (label, auth) in [
            ("no token", None),
            ("unknown token", Some("basa_0000")),
            (
                "the token with its last character changed",
                Some(altered.as_str()),
            ),
        ] {
            // the request promises a 50 MB body and sends none: only a server that answers before
            // reading the body can reply at all
            let response = http(&server.addr, method, path, auth, &[], &[], Some(50_000_000));
            assert_eq!(
                response.status,
                401,
                "{method} {path} with {label}: {}",
                response.text()
            );
            assert_eq!(response.header("www-authenticate"), Some("Bearer"));
            assert_eq!(response.json()["code"], "unauthorized");
        }
    }
    // a scheme other than Bearer is not a token
    let response = http(
        &server.addr,
        "GET",
        "/v1/manifest",
        None,
        &[("Authorization", &format!("Basic {token}"))],
        &[],
        None,
    );
    assert_eq!(response.status, 401);
    // the real token passes
    assert_eq!(server.get("/v1/manifest", Some(&token)).status, 200);
}

#[test]
fn a_revoked_token_stops_while_the_server_runs_and_another_still_works() {
    let v = plan_vault("serve-revoke");
    init(&v);
    let mac = add_token(&v, "mac", false);
    let phone = add_token(&v, "phone", false);
    let server = Server::start(&v);
    assert_eq!(server.get("/v1/manifest", Some(&mac)).status, 200);
    assert_eq!(server.get("/v1/manifest", Some(&phone)).status, 200);

    let (code, revoked) = serve_cmd(&v, &["token", "revoke", "mac"]);
    assert_eq!(code, 0, "{revoked}");
    assert_eq!(revoked["revoked"][0]["name"], "mac");
    assert_eq!(
        server.get("/v1/manifest", Some(&mac)).status,
        401,
        "the next request after the revocation"
    );
    assert_eq!(server.call(&mac, "list_pages", &json!({})).status, 401);
    assert_eq!(
        server.get("/v1/manifest", Some(&phone)).status,
        200,
        "another token is not affected"
    );

    let (code, missing) = serve_cmd(&v, &["token", "revoke", "nobody"]);
    assert_eq!(code, 4, "{missing}");
    // a token added while the server runs is accepted on its next request
    let late = add_token(&v, "late", false);
    assert_eq!(server.get("/v1/manifest", Some(&late)).status, 200);
}

#[test]
fn device_remove_revokes_the_token_and_deletes_the_receipts() {
    let v = plan_vault("serve-device");
    let state = init(&v)["state_dir"].as_str().unwrap().to_string();
    let token = add_token(&v, "old-phone", false);
    let (_, listed) = serve_cmd(&v, &["token", "list"]);
    let device = listed["tokens"][0]["device"].as_str().unwrap().to_string();
    let receipts = format!("{state}/sync/receipts/{device}");
    fs::create_dir_all(&receipts).unwrap();
    fs::write(format!("{receipts}/00000000000000000001.json"), "{}").unwrap();
    let server = Server::start(&v);
    assert_eq!(server.get("/v1/manifest", Some(&token)).status, 200);
    let (code, removed) = serve_cmd(&v, &["device", "remove", "old-phone"]);
    assert_eq!(code, 0, "{removed}");
    assert_eq!(removed["removed"][0]["device"], device.as_str());
    assert!(
        !std::path::Path::new(&receipts).exists(),
        "the receipts went with the device"
    );
    assert_eq!(server.get("/v1/manifest", Some(&token)).status, 401);
}

#[test]
fn an_agent_token_uses_the_door_and_not_the_sync_routes() {
    let v = plan_vault("serve-agent");
    init(&v);
    let agent = add_token(&v, "agent", true);
    let server = Server::start(&v);
    assert_eq!(server.get("/v1/manifest", Some(&agent)).status, 403);
    assert_eq!(
        server
            .put(&format!("/v1/blobs/{}", "0".repeat(64)), Some(&agent), b"x")
            .status,
        403
    );
    assert_eq!(server.call(&agent, "list_pages", &json!({})).status, 200);
}

#[test]
fn whoami_reports_the_authenticated_writer_and_kind() {
    let v = plan_vault("serve-whoami");
    init(&v);
    let device = add_token(&v, "laptop", false);
    let agent = add_token(&v, "planner", true);
    let server = Server::start(&v);
    let url = format!("http://{}", server.addr);
    assert!(basa_sync::HttpTransport::check_device(&url, &device).is_ok());
    assert!(matches!(
        basa_sync::HttpTransport::check_device(&url, &agent),
        Err(basa_sync::TransportError::Unauthorized(_))
    ));
    assert_eq!(server.get("/v1/whoami", None).status, 401);
    for (token, writer, kind) in [(&device, "laptop", "device"), (&agent, "planner", "agent")] {
        let response = server.get("/v1/whoami", Some(token));
        assert_eq!(response.status, 200);
        assert_eq!(response.header("cache-control"), Some("no-store"));
        assert_eq!(response.json(), json!({"writer": writer, "kind": kind}));
    }
    assert_eq!(serve_cmd(&v, &["token", "revoke", "laptop"]).0, 0);
    assert_eq!(server.get("/v1/whoami", Some(&device)).status, 401);
    assert!(matches!(
        basa_sync::HttpTransport::check_device(&url, &device),
        Err(basa_sync::TransportError::Unauthorized(_))
    ));
}

#[test]
fn doctor_uses_sync_config_and_requires_a_device_token() {
    let hub = plan_vault("doctor-hub");
    init(&hub);
    let device = add_token(&hub, "laptop", false);
    let agent = add_token(&hub, "planner", true);
    let server = Server::start(&hub);
    let client = TestVault::empty("doctor-device");
    let state = basa_vault::base_store::state_dir_for(&client.vault, Some(&client.state)).unwrap();
    let url = format!("http://{}", server.addr);
    let config = basa_sync::state::HubConfig {
        url,
        device: "laptop".into(),
    };
    config.store(&state).unwrap();

    let run = |token: &str| {
        let output = basa()
            .args(["doctor", "--token", token, "--vault"])
            .arg(&client.vault)
            .env("BASA_STATE_DIR", &client.state)
            .output()
            .unwrap();
        let body = serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
        (output.status.code(), body)
    };
    let (code, report) = run(&device);
    assert_eq!(code, Some(0), "{report}");
    assert!(
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check["check"] == "hub_token"
                && check["message"].as_str().unwrap().contains("laptop"))
    );
    for (token, failed) in [
        (&agent, "hub_token_kind"),
        (&"incorrect".to_owned(), "hub_token"),
    ] {
        let (code, report) = run(token);
        assert_eq!(code, Some(1), "{report}");
        let check = report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["check"] == failed)
            .unwrap();
        assert_eq!(check["status"], "fail", "{report}");
        assert!(
            check["fix"]
                .as_str()
                .unwrap()
                .contains("device bearer token"),
            "{report}"
        );
    }
}

#[test]
fn an_empty_vault_serves_an_empty_manifest() {
    let v = TestVault::empty("serve-empty");
    init(&v);
    let token = add_token(&v, "mac", false);
    let server = Server::start(&v);
    let manifest = server.manifest(&token);
    assert_eq!(manifest["entries"], json!([]));
    assert_eq!(manifest["incomplete"], json!([]));
    assert_eq!(manifest["epoch"], server.epoch.as_str());
}
