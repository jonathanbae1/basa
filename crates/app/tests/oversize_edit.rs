//! An edit of a page over `MAX_PAGE_BYTES` is refused through the CLI and the file is unchanged (spec/AGENT-API.md 3.6,
//! 4.5; FORMAT LIM-1: 4,000,000 bytes is editable, 4,000,001 is read-only with `over_limit`).

mod support;

use serde_json::json;
use support::*;

const MAX_PAGE_BYTES: usize = 4_000_000;
const HEAD: &str = "---\nid: \"huge0000000000001\"\n---\n# Huge\n\n";

/// First paragraph of the generated page, and the same text with `q` for `p`.
fn first_paragraph(letter: char) -> String {
    format!("{letter}00000 {}", "x".repeat(180))
}

/// An ASCII page of exactly `total` bytes: a heading, then paragraphs of about 190 bytes.
fn page_of(total: usize) -> String {
    let mut text = String::from(HEAD);
    text.push_str(&first_paragraph('p'));
    text.push_str("\n\n");
    let mut n = 1;
    while text.len() < total {
        text.push_str(&format!("p{n:05} {}\n\n", "x".repeat(180)));
        n += 1;
    }
    text.truncate(total - 1);
    text.push('\n');
    assert_eq!(text.len(), total);
    text
}

fn target() -> serde_json::Value {
    support::target(&["Huge"], Some(0))
}

#[test]
fn edit_of_a_page_over_max_page_bytes_is_rejected_read_only() {
    let v = TestVault::with_files(
        "oversize-edit",
        &[("Huge.md", page_of(MAX_PAGE_BYTES + 1).as_bytes())],
    );
    let cli = v.cli_as("probe");
    let before = v.hash("Huge.md");
    let files_before = v.snapshot();

    let read = cli.read("Huge.md");
    read.expect_read();
    assert_eq!(
        read.str("revision"),
        Some(before.as_str()),
        "a page between LIM-1 and LIM-3 is read once and keeps its revision: {}",
        read.describe()
    );
    assert_eq!(
        read.get("/read_only").as_str(),
        Some("over_limit"),
        "the page opens read-only with reason over_limit: {}",
        read.describe()
    );

    let ops = json!([replace_op(target(), "changed")]);
    let edit = cli.edit_ops("Huge.md", &before, &ops, &[]);
    edit.expect("rejected", Some("read_only"));
    assert_eq!(edit.exit, Some(4), "{}", edit.describe());
    assert_eq!(edit.reason(), Some("over_limit"), "{}", edit.describe());
    assert_eq!(v.hash("Huge.md"), before, "the file must be unchanged");

    let body = cli.edit_content("Huge.md", &before, "# Huge\n\nrewritten\n");
    body.expect("rejected", Some("read_only"));
    assert_eq!(body.exit, Some(4), "{}", body.describe());

    let append = cli.append("Huge.md", &before, "appended");
    append.expect("rejected", Some("read_only"));
    assert_eq!(append.exit, Some(4), "{}", append.describe());

    assert_eq!(v.hash("Huge.md"), before, "the file must be unchanged");
    assert_eq!(
        v.snapshot(),
        files_before,
        "a rejected edit leaves no vault file changed, added or removed (no conflict copy either)"
    );
}

#[test]
fn page_of_exactly_max_page_bytes_is_editable_but_cannot_grow() {
    let v = TestVault::with_files(
        "at-limit",
        &[("Huge.md", page_of(MAX_PAGE_BYTES).as_bytes())],
    );
    let cli = v.cli_as("probe");
    let before = v.hash("Huge.md");

    let read = cli.read("Huge.md");
    read.expect_read();
    assert!(
        read.get("/read_only").is_null(),
        "4,000,000 bytes is not over the limit: {}",
        read.describe()
    );

    // Same length: stays at the limit and is applied.
    let same = cli.edit_ops(
        "Huge.md",
        &before,
        &json!([replace_op(target(), &first_paragraph('q'))]),
        &[],
    );
    same.expect("applied", None);
    let after = v.read_bytes("Huge.md");
    assert_eq!(after.len(), MAX_PAGE_BYTES);
    assert_eq!(same.revision(), Some(sha256_hex(&after).as_str()));
    assert_ne!(sha256_hex(&after), before);

    // One byte longer: the result would be over LIM-1, so the write is refused.
    let current = sha256_hex(&after);
    let grown = cli.edit_ops(
        "Huge.md",
        &current,
        &json!([replace_op(target(), &format!("{}y", first_paragraph('q')))]),
        &[],
    );
    grown.expect("rejected", Some("over_limit"));
    assert_eq!(grown.exit, Some(4), "{}", grown.describe());
    assert_eq!(
        grown.reason(),
        Some("file_too_large"),
        "{}",
        grown.describe()
    );
    assert_eq!(v.hash("Huge.md"), current, "the file must be unchanged");
}
