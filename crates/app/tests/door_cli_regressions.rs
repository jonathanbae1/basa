//! Command-line replies and exit codes that the door shares with the tools.

mod support;

use support::TestVault;

#[test]
fn link_keeps_the_read_error_and_exit_code_of_a_missing_page() {
    let v = TestVault::with_files(
        "door-link-missing",
        &[("Plan.md", b"---\nid: plan\n---\n# Plan\n")],
    );
    let ok = v.cli().run(&["link", "Plan.md"]);
    assert_eq!(ok.exit, Some(0), "{}", ok.describe());
    assert_eq!(ok.raw, "basa://page/plan\n");

    let missing = v.cli().run(&["link", "Ghost.md"]);
    assert_eq!(missing.problem, None, "{}", missing.describe());
    assert_eq!(missing.exit, Some(4), "{}", missing.describe());
    assert_eq!(missing.json["code"], "not_found", "{}", missing.describe());
    assert_eq!(
        missing.json["detail"]["reason"],
        "page",
        "{}",
        missing.describe()
    );
}
