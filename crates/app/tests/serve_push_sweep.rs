//! The sweep of `<hub state>/sync/incoming/` (`serve/sweep.rs`). Uploaded blobs go when the op that consumed them is
//! acknowledged, or when they are a day old and no pending intent names them; `.part` files go after an hour. The sweep
//! runs at hub start and after each push request.

mod serve_common;
mod serve_push_common;
mod support;

use serve_push_common::*;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use support::example::{PLAN_PATH, R1, R1_HASH, r2};

const PLAN_ID: &str = "k3f9a2";
const HOUR: u64 = 3600;

fn incoming(fx: &Fx, name: &str) -> PathBuf {
    fx.state.join("sync/incoming").join(name)
}

/// Makes the file look `seconds` old.
fn age(path: &PathBuf, seconds: u64) {
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
    file.set_modified(SystemTime::now() - Duration::from_secs(seconds))
        .unwrap();
}

fn plan_fx(label: &str) -> Fx {
    Fx::new(label, &[(PLAN_PATH, R1.as_bytes())])
}

#[test]
fn a_blob_the_acknowledged_op_consumed_is_deleted_and_an_unconsumed_young_one_stays() {
    let fx = plan_fx("sweep-acked");
    fx.fetch(R1_HASH);
    let consumed = fx.upload(r2().as_bytes());
    let waiting = fx.upload(b"uploaded for a later push");
    let results = fx.push_ok(
        0,
        &[put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &consumed)],
    );
    assert_eq!(results[0]["outcome"], "applied");
    assert!(
        incoming(&fx, &consumed).exists(),
        "not acknowledged yet: a replay of an interrupted op may still need it"
    );

    // the device has the result: the receipt and the blob go
    fx.push_ok(1, &[]);
    assert!(
        !incoming(&fx, &consumed).exists(),
        "consumed and acknowledged"
    );
    assert!(
        incoming(&fx, &waiting).exists(),
        "an upload that no op has consumed is kept while it is young"
    );
}

#[test]
fn an_unconsumed_blob_is_kept_for_a_day_and_a_stale_part_file_goes_after_an_hour() {
    let fx = plan_fx("sweep-age");
    let blob = fx.upload(b"nobody pushes this");
    let part = incoming(&fx, &format!("{}.part", "c".repeat(64)));
    let fresh_part = incoming(&fx, &format!("{}.part", "d".repeat(64)));
    fs::write(&part, b"half an upload").unwrap();
    fs::write(&fresh_part, b"half an upload").unwrap();
    age(&part, 2 * HOUR);
    age(&fresh_part, HOUR / 6);

    age(&incoming(&fx, &blob), 23 * HOUR);
    fx.push_ok(0, &[]);
    assert!(incoming(&fx, &blob).exists(), "23 hours old: kept");
    assert!(!part.exists(), "a part file over an hour old is a leftover");
    assert!(
        fresh_part.exists(),
        "a recent part file may be an upload in progress"
    );

    age(&incoming(&fx, &blob), 25 * HOUR);
    fx.push_ok(0, &[]);
    assert!(
        !incoming(&fx, &blob).exists(),
        "25 hours old and named by no intent: deleted"
    );
}

#[test]
fn uploading_a_revision_again_makes_it_new_for_the_sweep() {
    let fx = plan_fx("sweep-reupload");
    let blob = fx.upload(b"uploaded twice");
    age(&incoming(&fx, &blob), 25 * HOUR);
    fx.upload(b"uploaded twice");
    fx.push_ok(0, &[]);
    assert!(
        incoming(&fx, &blob).exists(),
        "the second upload refreshed it"
    );
}

#[test]
fn hub_start_sweeps_and_a_pending_intent_keeps_its_old_blob_until_it_is_settled() {
    let mut fx = Fx::with(
        support::TestVault::with_files("sweep-start", &[(PLAN_PATH, R1.as_bytes())]),
        300,
        &[("BASA_SERVE_CRASH_AFTER", "intent:1")],
    );
    fx.fetch(R1_HASH);
    let new = r2();
    let wanted = fx.upload(new.as_bytes());
    let stray = fx.upload(b"stray upload");
    age(&incoming(&fx, &wanted), 48 * HOUR);
    age(&incoming(&fx, &stray), 48 * HOUR);
    let body = serde_json::json!({ "acked_through": 0, "ops": [put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &wanted)] });
    assert!(
        fx.hub.push_unanswered(&fx.token, &body),
        "the hub should abort after the intent"
    );
    fx.hub.wait_exit();
    assert_eq!(fx.receipt(1).unwrap()["phase"], "intent");

    fx.restart(300, &[]);
    // the op was settled from its blob, which the start-up sweep therefore did not take
    let receipt = fx.receipt(1).unwrap();
    assert_eq!(receipt["phase"], "done");
    assert_eq!(receipt["result"][0]["outcome"], "applied", "{receipt}");
    assert_eq!(fx.v.read_text(PLAN_PATH), new);
    assert!(
        !incoming(&fx, &stray).exists(),
        "hub start sweeps what is old and unreferenced"
    );
    assert!(
        !incoming(&fx, &wanted).exists(),
        "and the blob goes once its op is done and nothing names it"
    );
}
