//! A version created by a direct file write is read through the CLI; the reader exits; a coordinated change lands; a new
//! process submits an edit to a disjoint block against the first revision and it is merged with both edits; a write
//! naming a revision that was never handed out is kept as a conflict (spec/AGENT-API.md 3.2, 4.5 "Merged" and "Base not
//! stored").

mod support;

use serde_json::json;
use support::example::*;
use support::*;

#[test]
fn edit_against_a_revision_read_by_an_exited_process_is_merged() {
    // The first version is created by a direct file write, not through any door.
    let v = TestVault::empty("base-restart");
    v.write(PLAN_PATH, R1.as_bytes());

    // Process 1 reads it and exits.
    let first = v.cli_as("reader").read_blocks(PLAN_PATH);
    first.expect_read();
    let r1 = first.rev();
    assert_eq!(r1, R1_HASH);

    // Process 2 lands a coordinated change to the Week 2 paragraph.
    let landed = v.cli_as("other").edit_ops(
        PLAN_PATH,
        &r1,
        &json!([replace_op(
            target(&["Plan", "Week 2"], Some(0)),
            "Ship the CLI and the MCP server."
        )]),
        &[],
    );
    landed.expect("applied", None);
    assert_eq!(landed.revision(), Some(R2_HASH), "{}", landed.describe());

    // Process 3 never read anything; it edits the disjoint Week 1 list against the first revision.
    let merged = v.cli_as("late").edit_ops(
        PLAN_PATH,
        &r1,
        &json!([replace_op(
            target(&["Plan", "Week 1"], Some(0)),
            "- Draft the spec\n- Review the spec\n- Ship the draft"
        )]),
        &[],
    );
    merged.expect("merged", None);
    assert_eq!(
        merged.get("/base").as_str(),
        Some(R1_HASH),
        "{}",
        merged.describe()
    );
    assert_eq!(
        merged.get("/against").as_str(),
        Some(R2_HASH),
        "{}",
        merged.describe()
    );
    assert_eq!(
        merged.get("/against_class").as_str(),
        Some("coordinated"),
        "the change of process 2 is in the journal: {}",
        merged.describe()
    );
    let expected = r2().replace(
        "- Review the spec\n",
        "- Review the spec\n- Ship the draft\n",
    );
    assert_eq!(v.read_text(PLAN_PATH), expected, "both edits are present");
    assert_eq!(merged.revision(), Some(v.hash(PLAN_PATH).as_str()));
    assert!(
        v.conflict_copies("Projects").is_empty(),
        "a clean merge writes no copy"
    );
}

/// A version nobody was ever handed (the file was overwritten twice before any read) and an
/// arbitrary hash are both "not stored": the write is a conflict with `base_missing`, never an
/// applied write and never a silent merge.
#[test]
fn write_naming_a_never_handed_out_revision_is_kept_as_a_conflict() {
    let v = TestVault::empty("base-missing");
    v.write(PLAN_PATH, R1.as_bytes());
    let cli = v.cli_as("writer");
    assert_eq!(cli.read(PLAN_PATH).revision(), Some(R1_HASH));

    // Two direct overwrites; only the second is ever read through a door.
    let unseen = r5();
    v.write(PLAN_PATH, unseen.as_bytes());
    v.write(PLAN_PATH, r3().as_bytes());
    let current = cli.read(PLAN_PATH).rev();
    assert_eq!(current, R3_HASH);
    let page_before = v.hash(PLAN_PATH);

    let never_read = sha256_hex(unseen.as_bytes());
    let zeros = "0".repeat(64);
    for (label, base) in [
        ("a real version nobody read", never_read),
        ("all zeros", zeros),
    ] {
        let request = "Ship it.";
        let reply = cli.edit_ops(
            PLAN_PATH,
            &base,
            &json!([replace_op(target(&["Plan", "Week 2"], Some(0)), request)]),
            &[],
        );
        reply.expect("conflict", None);
        assert_eq!(reply.exit, Some(3), "{label}: {}", reply.describe());
        assert_eq!(
            reply.get("/conflict/base_missing").as_bool(),
            Some(true),
            "{label}: {}",
            reply.describe()
        );
        assert_eq!(
            reply.get("/conflict/regions").as_array().map(Vec::len),
            Some(0),
            "{label}: no regions without a base: {}",
            reply.describe()
        );
        assert_eq!(reply.get("/base").as_str(), Some(base.as_str()));
        assert_eq!(
            reply.revision(),
            Some(page_before.as_str()),
            "{label}: the page is reported unchanged"
        );
        assert_eq!(
            v.hash(PLAN_PATH),
            page_before,
            "{label}: the page is untouched"
        );
        // The copy renders the request ("Base not stored").
        let file = reply
            .conflict_file()
            .unwrap_or_else(|| panic!("{label}: no conflict file: {}", reply.describe()));
        let copy = v.read_text(&format!("Projects/{file}"));
        assert!(
            copy.contains(request),
            "{label}: the copy holds the request: {copy}"
        );
        assert!(
            copy.contains("basa: replace"),
            "{label}: the copy names the operation: {copy}"
        );
    }
    assert_eq!(v.conflict_copies("Projects").len(), 2);
}
