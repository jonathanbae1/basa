//! `create_page` keeps the title it was asked for (AGENT-API 4.4, FORMAT: a `title:` key, else the file base). When the
//! file name cannot carry it, because the name is taken and gets a number or because the title holds characters a
//! file name drops, the new file carries a `title:` key. Without it a second row for one company was titled `AMD 2`, so
//! an agent that matches rows by company name no longer found it and would create a third.

mod support;

use serde_json::{Value, json};
use support::TestVault;

const TRACKER: &str = "---\nid: trackdb\nkind: database\ndatabase:\n  properties:\n    - {id: role, name: Role, type: text}\n  views: []\n---\n";

fn titles(v: &TestVault) -> Vec<(String, String)> {
    let rows = v.cli().run(&["db", "rows", "Tracker.md"]);
    let mut out: Vec<(String, String)> = rows.json["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", rows.describe()))
        .iter()
        .map(|r| {
            (
                r["path"].as_str().unwrap().to_owned(),
                r["title"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    out.sort();
    out
}

fn create(v: &TestVault, title: &str, role: &str) -> Value {
    let reply = v.cli_as("agent").run(&[
        "page",
        "create",
        "--title",
        title,
        "--parent",
        "Tracker.md",
        "--properties",
        &json!({ "Role": role }).to_string(),
    ]);
    assert_eq!(reply.exit, Some(0), "{}", reply.describe());
    reply.json
}

#[test]
fn a_numbered_or_cleaned_file_name_keeps_the_requested_title() {
    let v = TestVault::with_files("create-title", &[("Tracker.md", TRACKER.as_bytes())]);
    let first = create(&v, "AMD", "Product Marketing");
    let second = create(&v, "AMD", "Field Marketing");
    let slashed = create(
        &v,
        "AIM Intelligence / 주식회사 에임인텔리전스",
        "Global Marketing",
    );
    assert_eq!(
        (first["path"].as_str(), second["path"].as_str()),
        (Some("Tracker/AMD.md"), Some("Tracker/AMD 2.md"))
    );
    assert_eq!(second["title"], "AMD", "the reply");
    assert_eq!(
        titles(&v),
        [
            (
                "Tracker/AIM Intelligence 주식회사 에임인텔리전스.md".to_owned(),
                "AIM Intelligence / 주식회사 에임인텔리전스".to_owned()
            ),
            ("Tracker/AMD 2.md".to_owned(), "AMD".to_owned()),
            ("Tracker/AMD.md".to_owned(), "AMD".to_owned()),
        ],
        "what a later read says the titles are"
    );
    assert_eq!(
        slashed["path"],
        "Tracker/AIM Intelligence 주식회사 에임인텔리전스.md"
    );
    assert!(
        !v.read_text("Tracker/AMD.md").contains("title:"),
        "a file name that is the title needs no key"
    );
    assert!(
        v.read_text("Tracker/AMD 2.md")
            .starts_with("---\ntitle: AMD\n"),
        "{}",
        v.read_text("Tracker/AMD 2.md")
    );
}
