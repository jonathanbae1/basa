//! A hub stopped between an op's commit and its `done` receipt settles it at start, before it serves anything, and
//! leaves exactly one copy and the recorded result. The stop is real: `BASA_SERVE_CRASH_AFTER=commit:<n>` (after the
//! n-th op was applied, before its receipt becomes `done`) or `intent:<n>` (after its `intent` receipt, before the write)
//! aborts the hub process.

mod serve_common;
mod serve_push_common;
mod support;

use serde_json::Value;
use serve_common::hash;
use serve_push_common::*;
use std::fs;
use support::TestVault;
use support::example::{PLAN_PATH, R1, R1_HASH, R4_HASH, R5_HASH, r2, r3, r5};

const PLAN_ID: &str = "k3f9a2";

/// A hub of `files` that aborts at `crash`.
fn crashing(label: &str, files: &[(&str, &[u8])], crash: &str) -> Fx {
    Fx::with(
        TestVault::with_files(label, files),
        300,
        &[("BASA_SERVE_CRASH_AFTER", crash)],
    )
}

/// Whether `status` is what `std::process::abort` leaves: SIGABRT on Unix, the fast-fail code on Windows.
fn aborted(status: std::process::ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal() == Some(6)
    }
    #[cfg(windows)]
    {
        status.code() == Some(0xC000_0409_u32 as i32) // STATUS_STACK_BUFFER_OVERRUN
    }
}

/// Sends `ops` to the hub that must abort while applying them.
#[track_caller]
fn push_until_it_aborts(fx: &mut Fx, ops: &[Value]) {
    let body = serde_json::json!({ "acked_through": 0, "ops": ops });
    assert!(
        fx.hub.push_unanswered(&fx.token, &body),
        "the hub answered; it should have aborted"
    );
    let status = fx.hub.wait_exit();
    assert!(
        aborted(status),
        "the hub should abort ({status:?}); stderr: {}",
        fx.hub.stderr()
    );
}

/// The receipt of `seq_no` must be an `intent` without a result: the stop left it between.
#[track_caller]
fn assert_left_at_intent(fx: &Fx, seq_no: u64) {
    let receipt = fx
        .receipt(seq_no)
        .expect("the intent was written before the stop");
    assert_eq!(receipt["phase"], "intent", "{receipt}");
    assert!(receipt.get("result").is_none());
}

/// After the restart the receipt is `done` already, with no push having asked for it: the hub
/// settled it before it served.
#[track_caller]
fn assert_settled_at_start(fx: &Fx, seq_no: u64) -> Value {
    let receipt = fx.receipt(seq_no).expect("a receipt");
    assert_eq!(
        receipt["phase"],
        "done",
        "hub start settles every intent; stderr: {}",
        fx.hub.stderr()
    );
    receipt["result"].clone()
}

#[test]
fn a_merged_put_stopped_after_its_commit_is_settled_at_start_with_its_merged_result() {
    let mut fx = crashing("rec-merged", &[(PLAN_PATH, R1.as_bytes())], "commit:1");
    fx.fetch(R1_HASH);
    fx.v.write(PLAN_PATH, r3().as_bytes()); // the hub edited another block
    let rev = fx.upload(r2().as_bytes());
    let op = put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev);
    push_until_it_aborts(&mut fx, std::slice::from_ref(&op));
    assert_left_at_intent(&fx, 1);
    assert_eq!(fx.v.hash(PLAN_PATH), R4_HASH, "the write had committed");

    fx.restart(300, &[]);
    let recorded = assert_settled_at_start(&fx, 1);
    assert_eq!(recorded[0]["outcome"], "merged", "{recorded}");
    assert_eq!(recorded[0]["rev"], R4_HASH);
    let replayed = fx.push_ok(0, &[op]);
    assert_eq!(
        Value::Array(replayed),
        recorded,
        "the device is told what was done"
    );
    assert_eq!(fx.v.hash(PLAN_PATH), R4_HASH, "and it was not merged again");
    assert!(fx.v.conflict_copies("Projects").is_empty());
}

#[test]
fn a_conflicting_put_stopped_after_its_commit_leaves_exactly_one_copy() {
    let mut fx = crashing("rec-conflict", &[(PLAN_PATH, R1.as_bytes())], "commit:1");
    fx.fetch(R1_HASH);
    fx.v.write(PLAN_PATH, r5().as_bytes());
    let new = r2();
    let rev = fx.upload(new.as_bytes());
    let op = put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev);
    push_until_it_aborts(&mut fx, std::slice::from_ref(&op));
    assert_left_at_intent(&fx, 1);
    let before = fx.v.conflict_copies("Projects");
    assert_eq!(before.len(), 1, "the copy was written: {before:?}");

    fx.restart(300, &[]);
    let recorded = assert_settled_at_start(&fx, 1);
    assert_eq!(recorded[0]["outcome"], "conflict", "{recorded}");
    assert_eq!(
        recorded[0]["conflict_file"],
        before[0].as_str(),
        "the copy the stop left is the one reported"
    );
    assert_eq!(recorded[0]["rev"], R5_HASH);
    let replayed = fx.push_ok(0, &[op]);
    assert_eq!(Value::Array(replayed), recorded);
    assert_eq!(
        fx.v.conflict_copies("Projects"),
        before,
        "exactly one copy, the same one"
    );
    assert_eq!(fx.v.read_text(&format!("Projects/{}", before[0])), new);
    assert_eq!(fx.v.read_text(PLAN_PATH), r5());
}

#[test]
fn a_create_stopped_after_its_commit_is_settled_without_a_second_page() {
    let mut fx = crashing(
        "rec-create",
        &[("Notes.md", page("pga", "# A\n").as_bytes())],
        "commit:1",
    );
    let new = page("pgnew", "# New\n");
    let rev = fx.upload(new.as_bytes());
    let op = put(1, at("Sub/New.md"), "Sub/New.md", None, &rev);
    push_until_it_aborts(&mut fx, std::slice::from_ref(&op));
    assert_left_at_intent(&fx, 1);
    assert_eq!(fx.v.read_text("Sub/New.md"), new);

    fx.restart(300, &[]);
    let recorded = assert_settled_at_start(&fx, 1);
    assert_eq!(
        (
            recorded[0]["outcome"].as_str(),
            recorded[0]["path"].as_str()
        ),
        (Some("applied"), Some("Sub/New.md")),
        "{recorded}"
    );
    assert_eq!(recorded[0]["rev"], hash(new.as_bytes()));
    assert_eq!(Value::Array(fx.push_ok(0, &[op])), recorded);
    let names: Vec<String> = fs::read_dir(fx.v.path("Sub"))
        .unwrap()
        .filter_map(std::result::Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec!["New.md"],
        "no `New 2.md`: the replay did not create it again"
    );
}

#[test]
fn a_moves_group_stopped_after_its_commit_is_settled_to_one_result_per_move() {
    let a = page("pga", "# A\n");
    let b = page("pgb", "# B\n");
    let mut fx = crashing(
        "rec-moves",
        &[("A.md", a.as_bytes()), ("B.md", b.as_bytes())],
        "commit:1",
    );
    let (ra, rb) = (hash(a.as_bytes()), hash(b.as_bytes()));
    let op = moves(
        1,
        &[
            (id("pga"), "A.md", "B.md", &ra, &ra),
            (id("pgb"), "B.md", "A.md", &rb, &rb),
        ],
    );
    push_until_it_aborts(&mut fx, std::slice::from_ref(&op));
    assert_left_at_intent(&fx, 1);
    assert_eq!(fx.v.read_text("B.md"), a, "the swap had been made");

    fx.restart(300, &[]);
    let recorded = assert_settled_at_start(&fx, 1);
    assert_eq!(recorded.as_array().unwrap().len(), 2);
    assert!(
        recorded
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["outcome"] == "applied"),
        "{recorded}"
    );
    assert_eq!(recorded[0]["path"], "B.md");
    assert_eq!(recorded[1]["path"], "A.md");
    assert_eq!(Value::Array(fx.push_ok(0, &[op])), recorded);
    assert_eq!(fx.v.read_text("B.md"), a, "not swapped back");
    assert_eq!(fx.v.read_text("A.md"), b);
}

#[test]
fn a_delete_stopped_after_its_commit_is_settled_as_applied() {
    let mut fx = crashing("rec-delete", &[(PLAN_PATH, R1.as_bytes())], "commit:1");
    let op = delete(1, id(PLAN_ID), R1_HASH);
    push_until_it_aborts(&mut fx, std::slice::from_ref(&op));
    assert_left_at_intent(&fx, 1);
    assert!(!fx.v.exists(PLAN_PATH));

    fx.restart(300, &[]);
    let recorded = assert_settled_at_start(&fx, 1);
    assert_eq!(recorded[0]["outcome"], "applied", "{recorded}");
    assert_eq!(Value::Array(fx.push_ok(0, &[op])), recorded);
}

#[test]
fn a_put_stopped_after_its_intent_and_before_the_write_is_applied_once_at_start() {
    let mut fx = crashing("rec-intent", &[(PLAN_PATH, R1.as_bytes())], "intent:1");
    fx.fetch(R1_HASH);
    fx.v.write(PLAN_PATH, r5().as_bytes());
    let new = r2();
    let rev = fx.upload(new.as_bytes());
    let op = put(1, id(PLAN_ID), PLAN_PATH, Some(R1_HASH), &rev);
    push_until_it_aborts(&mut fx, std::slice::from_ref(&op));
    assert_left_at_intent(&fx, 1);
    assert!(
        fx.v.conflict_copies("Projects").is_empty(),
        "nothing was written yet"
    );
    let fixed_name = fx.receipt(1).unwrap()["target"]["plan"]["conflict_name"]
        .as_str()
        .unwrap()
        .to_string();

    fx.restart(300, &[]);
    let recorded = assert_settled_at_start(&fx, 1);
    assert_eq!(recorded[0]["outcome"], "conflict", "{recorded}");
    assert_eq!(
        fx.v.conflict_copies("Projects"),
        vec![fixed_name.clone()],
        "the copy has the name the intent fixed"
    );
    assert_eq!(recorded[0]["conflict_file"], fixed_name.as_str());
    assert_eq!(Value::Array(fx.push_ok(0, &[op])), recorded);
    assert_eq!(fx.v.conflict_copies("Projects").len(), 1);
}

#[test]
fn a_push_stopped_in_the_middle_resumes_with_the_ops_after_the_one_it_settled() {
    let a = page("pga", "# A\n");
    let mut fx = crashing(
        "rec-middle",
        &[("img/a.png", b"one"), ("Notes.md", a.as_bytes())],
        "commit:2",
    );
    let new = page("pgnew", "# New\n");
    let rev = fx.upload(new.as_bytes());
    let png = fx.upload(b"two");
    let ops = [
        delete(1, at("img/a.png"), &hash(b"one")),
        put(2, at("Sub/New.md"), "Sub/New.md", None, &rev),
        put(3, at("img/b.png"), "img/b.png", None, &png),
    ];
    push_until_it_aborts(&mut fx, &ops);
    assert_eq!(
        fx.receipt(1).unwrap()["phase"],
        "done",
        "the first op finished"
    );
    assert_left_at_intent(&fx, 2);
    assert!(
        fx.receipt(3).is_none() && !fx.v.exists("img/b.png"),
        "the third never started"
    );

    fx.restart(300, &[]);
    assert_settled_at_start(&fx, 2);
    assert!(
        fx.receipt(3).is_none(),
        "settling does not run ops that were not begun"
    );
    // the device sends all it has not had acknowledged, as after any dropped reply
    let results = fx.push_ok(0, &ops);
    assert_eq!(
        results
            .iter()
            .map(|r| r["outcome"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["applied"; 3],
        "{results:?}"
    );
    assert_eq!(
        results
            .iter()
            .map(|r| r["seq_no"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(!fx.v.exists("img/a.png"));
    assert_eq!(fx.v.read_text("Sub/New.md"), new);
    assert_eq!(fx.v.read_bytes("img/b.png"), b"two");
}
