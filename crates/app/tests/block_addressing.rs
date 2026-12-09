//! Writer A reads revision R, writer B inserts a block above the target, A edits by heading path and position
//! against R and the edit lands on the intended block. `assign_id` on a paragraph, a list, a table, a quote and a code
//! block writes the id once and it survives reopen; repeated identical paragraphs are ambiguous. Spec: AGENT-API 3.4,
//! 3.5, 4.5; FORMAT BID-1..BID-6.

mod support;

use serde_json::{Value, json};
use support::example::*;
use support::*;

#[test]
fn edit_by_heading_path_lands_after_another_writer_inserted_above() {
    let v = plan_vault("address-merge");
    let a = v.cli_as("wa");
    let b = v.cli_as("wb");

    // A reads R.
    let read_a = a.read_blocks(PLAN_PATH);
    read_a.expect_read();
    let r = read_a.rev();
    assert_eq!(r, R1_HASH);
    let blocks = blocks_of(&read_a);
    assert_eq!(
        block_at(&blocks, &["Plan", "Week 2"], Some(0)).markdown,
        "Ship the CLI.",
        "read_page hands out the address of each block"
    );

    // B inserts `Budget is approved.` after the Kickoff paragraph (above the target).
    let rb = b.read(PLAN_PATH).rev();
    let inserted = b.edit_ops(
        PLAN_PATH,
        &rb,
        &json!([{ "op": "insert_after", "target": target(&["Plan"], Some(0)), "markdown": "Budget is approved." }]),
        &[],
    );
    inserted.expect("applied", None);
    assert_eq!(
        inserted.revision(),
        Some(R3_HASH),
        "{}",
        inserted.describe()
    );
    assert_eq!(v.read_text(PLAN_PATH), r3());

    // A edits `Week 2`'s first block by heading path and position, against R.
    let edit = a.edit_ops(
        PLAN_PATH,
        &r,
        &json!([replace_op(
            target(&["Plan", "Week 2"], Some(0)),
            "Ship the CLI and the MCP server."
        )]),
        &[],
    );
    edit.expect("merged", None);
    assert_eq!(
        edit.get("/base").as_str(),
        Some(R1_HASH),
        "{}",
        edit.describe()
    );
    assert_eq!(
        edit.get("/against").as_str(),
        Some(R3_HASH),
        "{}",
        edit.describe()
    );
    assert_eq!(
        edit.get("/against_class").as_str(),
        Some("coordinated"),
        "B's write is in the journal of the same state root: {}",
        edit.describe()
    );
    assert_eq!(edit.revision(), Some(R4_HASH), "{}", edit.describe());
    assert_eq!(edit.get("/results/0/block_id"), &Value::Null);
    // Both edits are in the file, and the replaced text is in the intended block.
    assert_eq!(v.read_text(PLAN_PATH), r4());
    let after = blocks_of(&a.read_blocks(PLAN_PATH));
    assert_eq!(
        block_at(&after, &["Plan", "Week 2"], Some(0)).markdown,
        "Ship the CLI and the MCP server."
    );
    assert_eq!(
        block_at(&after, &["Plan"], Some(1)).markdown,
        "Budget is approved."
    );
    assert!(
        v.conflict_copies("Projects").is_empty(),
        "a clean merge writes no copy"
    );
}

const ID_PAGE: &str = "---\nid: \"addr000000000001\"\n---\n# Doc\n\nA plain paragraph.\n\n- item one\n- item two\n\n| h1 | h2 |\n| --- | --- |\n| c1 | c2 |\n\n> a quote\n\n```py\nx = 1\n```\n";

/// `(heading-path index, block type, last line of the block as written in ID_PAGE)`.
const KINDS: [(usize, &str, &str); 5] = [
    (0, "paragraph", "A plain paragraph."),
    (1, "bulletList", "- item two"),
    (2, "table", "| c1 | c2 |"),
    (3, "blockquote", "> a quote"),
    (4, "codeBlock", "```"),
];

fn is_new_id(id: &str) -> bool {
    id.len() == 8
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

#[test]
fn assign_id_writes_each_id_once_in_the_form_of_its_block_and_it_survives_reopen() {
    let v = TestVault::with_files("address-assign", &[("Doc.md", ID_PAGE.as_bytes())]);
    let cli = v.cli_as("probe");
    let read = cli.read_blocks("Doc.md");
    let blocks = blocks_of(&read);
    for (index, kind, _) in KINDS {
        let block = block_at(&blocks, &["Doc"], Some(index));
        assert_eq!(block.kind, kind, "block {index} of the page");
        assert_eq!(block.block_id, None);
    }
    let base = read.rev();

    let ops: Vec<Value> = KINDS
        .iter()
        .map(|(i, _, _)| json!({ "op": "assign_id", "target": target(&["Doc"], Some(*i)) }))
        .collect();
    let assigned = cli.edit_ops("Doc.md", &base, &Value::Array(ops), &[]);
    assigned.expect("applied", None);
    let ids: Vec<String> = (0..KINDS.len())
        .map(|i| {
            assigned
                .get(&format!("/results/{i}/block_id"))
                .as_str()
                .unwrap_or_else(|| {
                    panic!("results[{i}] carries no block_id: {}", assigned.describe())
                })
                .to_string()
        })
        .collect();
    for id in &ids {
        assert!(is_new_id(id), "BID-4: 8 characters of [a-z0-9], got {id:?}");
    }
    let unique: std::collections::BTreeSet<&String> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "ids are distinct within the page");

    // Exact bytes (BID-2, BID-5): a trailing id on the paragraph, a marker line after the others.
    let expected = ID_PAGE
        .replace(
            "A plain paragraph.\n",
            &format!("A plain paragraph. ^{}\n", ids[0]),
        )
        .replace("- item two\n", &format!("- item two\n\n^{}\n", ids[1]))
        .replace("| c1 | c2 |\n", &format!("| c1 | c2 |\n\n^{}\n", ids[2]))
        .replace("> a quote\n", &format!("> a quote\n\n^{}\n", ids[3]))
        .replace("```\n", &format!("```\n\n^{}\n", ids[4]));
    // The opening fence is "```py", so only the closing one matches "```\n".
    assert_eq!(v.read_text("Doc.md"), expected);
    for id in &ids {
        assert_eq!(
            v.read_text("Doc.md").matches(&format!("^{id}")).count(),
            1,
            "id {id} is written once"
        );
    }
    assert_eq!(assigned.revision(), Some(v.hash("Doc.md").as_str()));

    // Reopen from a fresh process: each block shows its id and the same bytes remain.
    let reopened = cli.read_blocks("Doc.md");
    let blocks = blocks_of(&reopened);
    for (n, (index, kind, _)) in KINDS.iter().enumerate() {
        let block = block_at(&blocks, &["Doc"], Some(*index));
        assert_eq!(
            &block.kind, kind,
            "the block types are unchanged by the ids"
        );
        assert_eq!(
            block.block_id.as_deref(),
            Some(ids[n].as_str()),
            "block {index}"
        );
    }
    assert_eq!(v.read_text("Doc.md"), expected);

    // Targeting by id: a second `assign_id` does nothing and returns the same id; a replace by
    // `block_id` keeps the id and writes no new one (BID-6).
    let rev = reopened.rev();
    let again = cli.edit_ops(
        "Doc.md",
        &rev,
        &json!([{ "op": "assign_id", "target": { "block_id": ids[1] } }]),
        &[],
    );
    again.expect("applied", None);
    assert_eq!(
        again.get("/noop").as_bool(),
        Some(true),
        "{}",
        again.describe()
    );
    assert_eq!(
        again.get("/results/0/block_id").as_str(),
        Some(ids[1].as_str())
    );
    assert_eq!(v.read_text("Doc.md"), expected, "nothing was written");

    let replaced = cli.edit_ops(
        "Doc.md",
        &rev,
        &json!([replace_op(
            json!({ "block_id": ids[0] }),
            "A replaced paragraph."
        )]),
        &[],
    );
    replaced.expect("applied", None);
    assert_eq!(
        replaced.get("/results/0/block_id").as_str(),
        Some(ids[0].as_str()),
        "{}",
        replaced.describe()
    );
    let want = expected.replace(
        &format!("A plain paragraph. ^{}", ids[0]),
        &format!("A replaced paragraph. ^{}", ids[0]),
    );
    assert_eq!(
        v.read_text("Doc.md"),
        want,
        "the id stays on the replacement and no second id is written"
    );
}

const REPEATED: &str =
    "---\nid: \"addr000000000002\"\n---\n# Log\n\nsame line\n\nsame line\n\nsame line\n";

#[test]
fn repeated_identical_paragraphs_are_a_conflict_not_a_guess() {
    let v = TestVault::with_files("address-ambiguous", &[("Log.md", REPEATED.as_bytes())]);
    let a = v.cli_as("wa");
    let b = v.cli_as("wb");
    let r = a.read("Log.md").rev();
    let rb = b.read("Log.md").rev();
    assert_eq!(r, rb);

    // B inserts one more identical paragraph at the end.
    let inserted = b.edit_ops(
        "Log.md",
        &rb,
        &json!([{ "op": "insert_after", "target": target(&["Log"], Some(2)), "markdown": "same line" }]),
        &[],
    );
    inserted.expect("applied", None);
    let ours = v.hash("Log.md");

    // A edits the second paragraph by heading path and position against R.
    let edit = a.edit_ops(
        "Log.md",
        &r,
        &json!([replace_op(target(&["Log"], Some(1)), "changed line")]),
        &[],
    );
    edit.expect("conflict", None);
    assert_eq!(edit.exit, Some(3), "{}", edit.describe());
    assert_eq!(
        edit.reason(),
        Some("ambiguous_alignment"),
        "{}",
        edit.describe()
    );
    assert_eq!(
        edit.revision(),
        Some(ours.as_str()),
        "the page is reported unchanged"
    );
    assert_eq!(v.hash("Log.md"), ours, "the page is untouched");
    let file = edit
        .conflict_file()
        .expect("the incoming version is kept in a copy");
    let copy = v.read_text(file);
    assert!(
        copy.contains("changed line"),
        "the copy holds the incoming version: {copy}"
    );
    assert_eq!(edit.get("/conflict/base_missing").as_bool(), Some(false));
    assert_eq!(
        edit.get("/conflict/regions").as_array().map(Vec::len),
        Some(0)
    );
}

#[test]
fn block_id_anchors_the_alignment_where_content_alone_is_ambiguous() {
    let v = TestVault::with_files("address-anchored", &[("Log.md", REPEATED.as_bytes())]);
    let a = v.cli_as("wa");
    let b = v.cli_as("wb");
    // A gives the second paragraph an id first, as the specification advises.
    let r0 = a.read("Log.md").rev();
    let assigned = a.edit_ops(
        "Log.md",
        &r0,
        &json!([{ "op": "assign_id", "target": target(&["Log"], Some(1)) }]),
        &[],
    );
    assigned.expect("applied", None);
    let id = assigned
        .get("/results/0/block_id")
        .as_str()
        .expect("an id")
        .to_string();
    let r = assigned.rev();
    // Both writers hold R; B inserts another identical paragraph at the end.
    let rb = b.read("Log.md").rev();
    assert_eq!(rb, r);
    b.edit_ops(
        "Log.md",
        &rb,
        &json!([{ "op": "insert_after", "target": target(&["Log"], Some(2)), "markdown": "same line" }]),
        &[],
    )
    .expect("applied", None);

    let edit = a.edit_ops(
        "Log.md",
        &r,
        &json!([replace_op(json!({ "block_id": id }), "changed line")]),
        &[],
    );
    edit.expect("merged", None);
    let text = v.read_text("Log.md");
    assert_eq!(
        text,
        format!(
            "---\nid: \"addr000000000002\"\n---\n# Log\n\nsame line\n\nchanged line ^{id}\n\nsame line\n\nsame line\n"
        ),
        "the edit landed on the block that carries the id"
    );
}
