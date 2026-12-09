//! The hub's manifest and blobs: `GET /v1/manifest` (snapshot, `ETag`, `304`, `seq` that rises with every change) and
//! `GET`/`PUT /v1/blobs/<rev>` (streamed, hash-verified).

mod serve_common;
mod support;

use serde_json::json;
use serve_common::*;
use std::fs;
use support::example::{PLAN_PATH, R1, R1_HASH, plan_vault};

fn etag_of(manifest: &serde_json::Value) -> String {
    format!(
        "\"{}:{}\"",
        manifest["epoch"].as_str().unwrap(),
        manifest["seq"]
    )
}

#[test]
fn the_manifest_lists_every_synced_file_with_its_revision_and_304s_when_unchanged() {
    let v = plan_vault("serve-manifest");
    v.write("img/cat.png", b"\x89PNG not really");
    v.write(
        "Projects/Plan (conflict mac 2026-11-14 100000).md",
        b"# a copy\n",
    );
    v.write(".trash/Old.md", b"# Old\n");
    v.write(".hidden/secret.md", b"no");
    init(&v);
    let token = add_token(&v, "mac", false);
    let server = Server::start(&v);

    let response = server.get("/v1/manifest", Some(&token));
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/json"));
    let manifest = response.json();
    let etag = etag_of(&manifest);
    assert_eq!(
        response.header("etag"),
        Some(etag.as_str()),
        "the ETag is \"<epoch>:<seq>\""
    );
    assert_eq!(manifest["epoch"], server.epoch.as_str());

    let plan = entry(&manifest, PLAN_PATH).expect("the plan page is listed");
    assert_eq!(plan["rev"], R1_HASH);
    assert_eq!(plan["size"], R1.len());
    assert_eq!(plan["id"], "k3f9a2", "a page's id is its frontmatter id");
    let paths: Vec<&str> = manifest["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        vec![
            ".trash/Old.md",
            "Projects/Plan (conflict mac 2026-11-14 100000).md",
            "Projects/Plan.md",
            "img/cat.png"
        ],
        "conflict copies and the trash are listed, hidden folders are not"
    );
    let copy = entry(
        &manifest,
        "Projects/Plan (conflict mac 2026-11-14 100000).md",
    )
    .unwrap();
    assert_eq!(copy["id"], json!(null), "a conflict copy is an opaque file");
    let png = entry(&manifest, "img/cat.png").unwrap();
    assert_eq!(png["rev"], hash(b"\x89PNG not really"));
    assert_eq!(png["id"], json!(null));
    assert_eq!(manifest["incomplete"], json!([]));

    // an unchanged If-None-Match is a 304 with the same ETag and no body
    let again = http(
        &server.addr,
        "GET",
        "/v1/manifest",
        Some(&token),
        &[("If-None-Match", &etag)],
        &[],
        None,
    );
    assert_eq!(again.status, 304);
    assert_eq!(again.header("etag"), Some(etag.as_str()));
    assert!(again.body.is_empty());
    // a validator for another seq is a full reply
    let other = http(
        &server.addr,
        "GET",
        "/v1/manifest",
        Some(&token),
        &[("If-None-Match", "\"x:0\"")],
        &[],
        None,
    );
    assert_eq!(other.status, 200);
    // the auth check still comes first
    let anonymous = http(
        &server.addr,
        "GET",
        "/v1/manifest",
        None,
        &[("If-None-Match", &etag)],
        &[],
        None,
    );
    assert_eq!(anonymous.status, 401);
}

#[test]
fn seq_rises_on_a_direct_change_and_on_a_door_write_and_the_etag_follows() {
    let v = plan_vault("serve-seq");
    init(&v);
    let token = add_token(&v, "mac", false);
    let agent = add_token(&v, "agent", true);
    let server = Server::start(&v);
    let first = server.manifest(&token);
    let seq0 = first["seq"].as_u64().unwrap();
    assert!(seq0 >= 1, "the hub raises seq once at start");
    // nothing changed, nothing rises
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert_eq!(server.manifest(&token)["seq"].as_u64().unwrap(), seq0);

    // a direct change on the hub machine: the watcher reports it
    v.write("Direct.md", b"# Direct\n");
    let second = wait_for("seq to rise after a direct file", 20, || {
        let m = server.manifest(&token);
        (m["seq"].as_u64().unwrap() > seq0).then_some(m)
    });
    let seq1 = second["seq"].as_u64().unwrap();
    // the hub wrote its id into the page before it published it
    let direct = v.read_text("Direct.md");
    assert!(
        direct.starts_with("---\nid: \"") && direct.ends_with("# Direct\n"),
        "{direct}"
    );
    assert_eq!(
        entry(&second, "Direct.md").unwrap()["rev"],
        hash(direct.as_bytes())
    );
    assert!(entry(&second, "Direct.md").unwrap()["id"].is_string());
    // the new ETag no longer matches the old validator
    let stale = http(
        &server.addr,
        "GET",
        "/v1/manifest",
        Some(&token),
        &[("If-None-Match", &etag_of(&first))],
        &[],
        None,
    );
    assert_eq!(stale.status, 200);

    // a door write raises seq by the time the reply is back, and the manifest has the new bytes
    let reply = server
        .call(&agent, "edit_page", &json!({ "page": PLAN_PATH, "base_revision": R1_HASH, "content": "# Plan\n\nAdded by the door.\n" }))
        .json();
    assert_eq!(reply["outcome"], "applied", "{reply}");
    let after = server.manifest(&token);
    assert!(after["seq"].as_u64().unwrap() > seq1, "{after}");
    assert_eq!(
        entry(&after, PLAN_PATH).unwrap()["rev"],
        hash(&fs::read(v.path(PLAN_PATH)).unwrap())
    );
    assert_eq!(entry(&after, PLAN_PATH).unwrap()["rev"], reply["revision"]);
    // a read changes nothing
    let seq2 = after["seq"].as_u64().unwrap();
    let read = server.call(&agent, "read_page", &json!({ "page": PLAN_PATH }));
    assert_eq!(read.status, 200);
    assert_eq!(server.manifest(&token)["seq"].as_u64().unwrap(), seq2);
}

#[test]
fn seq_survives_a_restart_and_the_epoch_does_not_change() {
    let v = plan_vault("serve-restart");
    init(&v);
    let token = add_token(&v, "mac", false);
    let first = Server::start(&v);
    let before = first.manifest(&token);
    first.stop();
    let second = Server::start(&v);
    let after = second.manifest(&token);
    assert_eq!(after["epoch"], before["epoch"]);
    assert!(
        after["seq"].as_u64().unwrap() > before["seq"].as_u64().unwrap(),
        "seq never goes back"
    );
}

#[test]
fn a_blob_round_trips_and_a_hash_mismatch_is_rejected_and_leaves_nothing() {
    let v = plan_vault("serve-blobs");
    let state = init(&v)["state_dir"].as_str().unwrap().to_string();
    let token = add_token(&v, "mac", false);
    let server = Server::start(&v);
    let incoming = format!("{state}/sync/incoming");

    // 3 MiB of bytes that are not a pattern a hash could hide
    let bytes: Vec<u8> = (0..3 * 1024 * 1024u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let rev = hash(&bytes);
    let put = server.put(&format!("/v1/blobs/{rev}"), Some(&token), &bytes);
    assert_eq!(put.status, 204, "{}", put.text());
    assert_eq!(
        fs::read(format!("{incoming}/{rev}")).unwrap(),
        bytes,
        "renamed to <rev> after the hash matched"
    );
    assert!(!std::path::Path::new(&format!("{incoming}/{rev}.part")).exists());
    // uploading it again is a no-op
    assert_eq!(
        server
            .put(&format!("/v1/blobs/{rev}"), Some(&token), &bytes)
            .status,
        204
    );

    // bytes that do not hash to <rev>: 400, no .part, no <rev>
    let wrong_rev = hash(b"what the client claims");
    let bad = server.put(
        &format!("/v1/blobs/{wrong_rev}"),
        Some(&token),
        b"what the client sent",
    );
    assert_eq!(bad.status, 400);
    assert_eq!(bad.json()["code"], "hash_mismatch");
    assert!(!std::path::Path::new(&format!("{incoming}/{wrong_rev}")).exists());
    assert!(
        !std::path::Path::new(&format!("{incoming}/{wrong_rev}.part")).exists(),
        "the part was deleted"
    );
    // a body that stops short of its Content-Length is not stored either, and no part stays behind
    let short = hash(&[7u8; 4096]);
    let cut = http_cut_short(
        &server.addr,
        &format!("/v1/blobs/{short}"),
        &token,
        &[7u8; 1000],
        4096,
    );
    assert!(
        cut.status == 400 || cut.status == 0 || cut.status >= 400,
        "{}",
        cut.status
    );
    wait_for("the interrupted upload's part to be removed", 10, || {
        (!std::path::Path::new(&format!("{incoming}/{short}.part")).exists()).then_some(())
    });
    assert!(!std::path::Path::new(&format!("{incoming}/{short}")).exists());

    // a revision that is not 64 lowercase hex characters never names a path
    for name in [
        "abc",
        "../../etc/passwd",
        &"A".repeat(64),
        &format!("{rev}x"),
    ] {
        let put = server.put(&format!("/v1/blobs/{name}"), Some(&token), b"x");
        assert!(
            matches!(put.status, 400 | 404),
            "PUT {name}: {}",
            put.status
        );
        let get = server.get(&format!("/v1/blobs/{name}"), Some(&token));
        assert!(
            matches!(get.status, 400 | 404),
            "GET {name}: {}",
            get.status
        );
    }
    assert_eq!(
        fs::read_dir(&incoming).unwrap().count(),
        1,
        "only the verified blob is in incoming"
    );
}

#[test]
fn a_blob_is_read_from_the_current_file_and_from_the_base_store_and_404s_when_neither_has_it() {
    let v = plan_vault("serve-blob-get");
    v.write("img/cat.png", b"png bytes");
    init(&v);
    let token = add_token(&v, "mac", false);
    let agent = add_token(&v, "agent", true);
    let server = Server::start(&v);

    let png = server.get(&format!("/v1/blobs/{}", hash(b"png bytes")), Some(&token));
    assert_eq!(png.status, 200);
    assert_eq!(png.header("content-type"), Some("application/octet-stream"));
    assert_eq!(png.body, b"png bytes");
    assert_eq!(png.header("content-length"), Some("9"));
    let plan = server.get(&format!("/v1/blobs/{R1_HASH}"), Some(&token));
    assert_eq!((plan.status, plan.body.as_slice()), (200, R1.as_bytes()));

    // the page is edited through the door: R1 is no longer a file, but the base store has it
    let reply = server
        .call(
            &agent,
            "edit_page",
            &json!({ "page": PLAN_PATH, "base_revision": R1_HASH, "content": "# Plan\n\nMore.\n" }),
        )
        .json();
    assert_eq!(reply["outcome"], "applied", "{reply}");
    let edited = fs::read(v.path(PLAN_PATH)).unwrap();
    assert_ne!(edited, R1.as_bytes());
    assert_eq!(reply["revision"], hash(&edited).as_str());
    let old = server.get(&format!("/v1/blobs/{R1_HASH}"), Some(&token));
    assert_eq!(
        (old.status, old.body.as_slice()),
        (200, R1.as_bytes()),
        "the hub kept what it handed out"
    );
    let new = server.get(&format!("/v1/blobs/{}", hash(&edited)), Some(&token));
    assert_eq!((new.status, new.body.as_slice()), (200, edited.as_slice()));

    // a non-Markdown file that changed has no stored base: 404
    fs::write(v.path("img/cat.png"), b"other png").unwrap();
    wait_for("the manifest to list the new png", 20, || {
        entry(&server.manifest(&token), "img/cat.png")
            .filter(|e| e["rev"] == hash(b"other png").as_str())
            .map(|_| ())
    });
    let gone = server.get(&format!("/v1/blobs/{}", hash(b"png bytes")), Some(&token));
    assert_eq!(gone.status, 404);
    assert_eq!(gone.json()["code"], "not_found");
    assert_eq!(
        server
            .get(
                &format!("/v1/blobs/{}", hash(b"never existed")),
                Some(&token)
            )
            .status,
        404
    );
}

#[test]
fn a_large_blob_streams_both_ways() {
    let v = plan_vault("serve-blob-large");
    let state = init(&v)["state_dir"].as_str().unwrap().to_string();
    let token = add_token(&v, "mac", false);
    let server = Server::start(&v);
    let bytes: Vec<u8> = (0..24 * 1024 * 1024u32)
        .map(|i| (i ^ (i >> 7)) as u8)
        .collect();
    let rev = hash(&bytes);
    assert_eq!(
        server
            .put(&format!("/v1/blobs/{rev}"), Some(&token), &bytes)
            .status,
        204
    );
    assert_eq!(
        fs::metadata(format!("{state}/sync/incoming/{rev}"))
            .unwrap()
            .len(),
        bytes.len() as u64
    );
    // put the same bytes in the vault as a file, then read them back over HTTP
    fs::write(v.path("big.bin"), &bytes).unwrap();
    wait_for("the manifest to list big.bin", 30, || {
        entry(&server.manifest(&token), "big.bin").map(|_| ())
    });
    let got = server.get(&format!("/v1/blobs/{rev}"), Some(&token));
    assert_eq!(got.status, 200);
    assert_eq!(hash(&got.body), rev);
}

#[test]
fn a_page_the_hub_served_stays_readable_after_a_direct_change_because_a_merge_needs_it() {
    let v = plan_vault("serve-blob-retain");
    init(&v);
    let token = add_token(&v, "mac", false);
    let server = Server::start(&v);
    // R1 is handed out: a device that fetches it will push edits with R1 as their base
    let served = server.get(&format!("/v1/blobs/{R1_HASH}"), Some(&token));
    assert_eq!(
        (served.status, served.body.as_slice()),
        (200, R1.as_bytes())
    );
    // someone edits the file on the hub machine without going through Basa
    let replaced = R1.replace("Ship the CLI.", "Ship the CLI today.");
    fs::write(v.path(PLAN_PATH), &replaced).unwrap();
    wait_for("the manifest to list the direct edit", 20, || {
        entry(&server.manifest(&token), PLAN_PATH)
            .filter(|e| e["rev"] == hash(replaced.as_bytes()).as_str())
            .map(|_| ())
    });
    let old = server.get(&format!("/v1/blobs/{R1_HASH}"), Some(&token));
    assert_eq!(
        (old.status, old.body.as_slice()),
        (200, R1.as_bytes()),
        "the base of a later merge is still there"
    );
    // a revision that was never served and was replaced is gone
    let unserved = replaced.replace("today", "tomorrow");
    fs::write(v.path(PLAN_PATH), &unserved).unwrap();
    wait_for("the manifest to list the second direct edit", 20, || {
        entry(&server.manifest(&token), PLAN_PATH)
            .filter(|e| e["rev"] == hash(unserved.as_bytes()).as_str())
            .map(|_| ())
    });
    assert_eq!(
        server
            .get(
                &format!("/v1/blobs/{}", hash(replaced.as_bytes())),
                Some(&token)
            )
            .status,
        404
    );
}
