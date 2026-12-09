//! A raw overwrite while an MCP server (a live watcher) runs is reported as `direct`, distinct from `coordinated`, and
//! never as merged (spec/AGENT-API.md 3.2 "class", 4.2, 4.5, 8). A one-shot CLI process cannot observe the overwrite and
//! answers `unknown`.

mod support;

use serde_json::json;
use std::time::{Duration, Instant};
use support::example::*;
use support::*;

const OBSERVE_DEADLINE: Duration = Duration::from_secs(20);

/// Reads `page` through the server until its `class` is `direct` and its revision is
/// `expected_revision`. Every answer on the way is checked: a read never claims `merged` or
/// `coordinated` for bytes the core did not write.
#[track_caller]
fn wait_for_direct(mcp: &mut McpClient, page: &str, expected_revision: &str) -> Reply {
    let started = Instant::now();
    loop {
        let read = mcp.door_read(page, "markdown");
        read.expect_read();
        assert!(
            read.outcome().is_none() && read.get("/merged").is_null(),
            "a read never reports a merge: {}",
            read.describe()
        );
        if read.revision() == Some(expected_revision) {
            match read.get("/class").as_str() {
                Some("direct") => return read,
                Some("unknown") => {} // the watcher has not gathered the change yet
                other => panic!(
                    "bytes written by a raw overwrite must be `direct`, never {other:?}: {}",
                    read.describe()
                ),
            }
        }
        assert!(
            started.elapsed() < OBSERVE_DEADLINE,
            "the server's watcher did not report the overwrite as direct within {OBSERVE_DEADLINE:?}: {}",
            read.describe()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn raw_overwrite_during_a_run_is_reported_direct_and_never_merged() {
    let v = plan_vault("direct-write");
    let mut mcp = v.mcp("agent");

    // The agent reads R1 and will write against it later.
    let first = mcp.door_read(PLAN_PATH, "markdown");
    first.expect_read();
    let r1 = first.rev();
    assert_eq!(r1, R1_HASH);
    assert_ne!(
        first.get("/class").as_str(),
        Some("direct"),
        "{}",
        first.describe()
    );

    // Another program overwrites the file with a raw write (the last paragraph changed).
    v.write(PLAN_PATH, r5().as_bytes());
    let observed = wait_for_direct(&mut mcp, PLAN_PATH, R5_HASH);
    assert_eq!(observed.get("/current").as_bool(), Some(true));

    // A stale write to a different block is merged with the direct version, and the reply says
    // that what it merged against was a direct write.
    let merged = mcp.door_edit_ops(
        PLAN_PATH,
        &r1,
        &json!([replace_op(
            target(&["Plan", "Week 1"], Some(0)),
            "- Draft the spec\n- Review the spec\n- Ship the draft"
        )]),
    );
    merged.expect("merged", None);
    assert_eq!(
        merged.get("/against").as_str(),
        Some(R5_HASH),
        "{}",
        merged.describe()
    );
    assert_eq!(
        merged.get("/against_class").as_str(),
        Some("direct"),
        "the file it merged with was a direct write: {}",
        merged.describe()
    );
    let expected = r5().replace(
        "- Review the spec\n",
        "- Review the spec\n- Ship the draft\n",
    );
    assert_eq!(v.read_text(PLAN_PATH), expected);

    // The merge result is the core's own write: coordinated, and distinct from `direct`.
    let after = mcp.door_read(PLAN_PATH, "markdown");
    assert_eq!(after.revision(), merged.revision(), "{}", after.describe());
    assert_eq!(
        after.get("/class").as_str(),
        Some("coordinated"),
        "{}",
        after.describe()
    );

    // A second raw overwrite, now touching the same block the stale write edits: the write is a
    // conflict whose `against_class` is `direct`, never `merged` and never `applied`.
    let overwritten = expected.replace("Ship the CLI first.", "Overwritten by another program.");
    v.write(PLAN_PATH, overwritten.as_bytes());
    let overwritten_hash = sha256_hex(overwritten.as_bytes());
    wait_for_direct(&mut mcp, PLAN_PATH, &overwritten_hash);
    let conflict = mcp.door_edit_ops(
        PLAN_PATH,
        &r1,
        &json!([replace_op(
            target(&["Plan", "Week 2"], Some(0)),
            "Ship the CLI and the MCP server."
        )]),
    );
    conflict.expect("conflict", None);
    assert_eq!(
        conflict.get("/against").as_str(),
        Some(overwritten_hash.as_str()),
        "{}",
        conflict.describe()
    );
    assert_eq!(
        conflict.get("/against_class").as_str(),
        Some("direct"),
        "{}",
        conflict.describe()
    );
    assert_eq!(
        v.hash(PLAN_PATH),
        overwritten_hash,
        "the overwritten file is left as it is"
    );

    // A one-shot CLI process was not running when the file was overwritten: `unknown`, which
    // is neither `direct` nor `coordinated`.
    let fresh = v.cli_as("probe").read(PLAN_PATH);
    fresh.expect_read();
    assert_eq!(fresh.revision(), Some(overwritten_hash.as_str()));
    assert_eq!(
        fresh.get("/class").as_str(),
        Some("unknown"),
        "{}",
        fresh.describe()
    );

    assert_eq!(
        mcp.shutdown(),
        Some(0),
        "the server exits 0 when standard input closes"
    );
}

/// Control: a write that went through the core is `coordinated`, so the two classes differ.
#[test]
fn coordinated_write_is_reported_coordinated() {
    let v = plan_vault("direct-control");
    let mut mcp = v.mcp("agent");
    let read = mcp.door_read(PLAN_PATH, "markdown");
    let r1 = read.rev();
    let applied = mcp.door_edit_ops(
        PLAN_PATH,
        &r1,
        &json!([replace_op(
            target(&["Plan", "Week 2"], Some(0)),
            "Ship the CLI and the MCP server."
        )]),
    );
    applied.expect("applied", None);
    let after = mcp.door_read(PLAN_PATH, "markdown");
    assert_eq!(after.revision(), Some(R2_HASH), "{}", after.describe());
    assert_eq!(
        after.get("/class").as_str(),
        Some("coordinated"),
        "{}",
        after.describe()
    );
    // A fresh process finds the committed journal record and says the same.
    let fresh = v.cli_as("probe").read(PLAN_PATH);
    assert_eq!(
        fresh.get("/class").as_str(),
        Some("coordinated"),
        "{}",
        fresh.describe()
    );
}
