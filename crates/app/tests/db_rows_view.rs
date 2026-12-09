//! `basa db rows` runs a view as the editor does: `filterMode`, a relative date and a formula
//! use the machine's local day, which the test reads from the system's own clock tool (`date(1)`, PowerShell's `Get-Date`).

mod support;

use basa_core::daily::{Date, date_key, parse_date_key};
use serde_json::json;
use support::TestVault;

fn local_day(offset: i64) -> String {
    #[cfg(unix)]
    let output = std::process::Command::new("date")
        .arg("+%Y-%m-%d")
        .output()
        .unwrap();
    #[cfg(windows)]
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-Date -Format yyyy-MM-dd"])
        .output()
        .unwrap();
    let today = String::from_utf8(output.stdout).unwrap();
    let days = parse_date_key(today.trim()).unwrap().days();
    date_key(Date::from_days(days + offset))
}

const DATABASE: &str = r#"---
kind: database
database:
  description: Follow-ups
  properties:
    - {id: due, name: Due, type: date, dateFormat: "MMM d"}
    - id: status
      name: Status
      type: select
      options:
        - {id: o1, name: Applied, color: blue}
        - {id: o2, name: Rejected, color: red}
    - id: follow
      name: Follow-up Due
      type: formula
      result: checkbox
      formula: 'and(not(empty(prop("Due"))), dateStart(prop("Due")) <= today(), prop("Status") != "Rejected")'
    - {id: made, name: Made, type: created}
  views:
    - id: v1
      name: Due now
      type: table
      filters:
        - {id: f1, prop: due, op: lte, relative: today}
        - {id: f2, prop: status, op: isNot, value: o2}
      sorts:
        - {prop: due, dir: asc}
    - id: v2
      name: Either
      type: table
      filterMode: or
      filters:
        - {id: f1, prop: due, op: lte, relative: yesterday}
        - {id: f2, prop: status, op: is, value: o2}
      sorts:
        - {prop: due, dir: asc}
---
"#;

fn row(due: Option<String>, status: &str) -> String {
    let due = due.map(|d| format!("Due: {d}\n")).unwrap_or_default();
    format!("---\n{due}Status: {status}\n---\n")
}

#[test]
fn a_view_with_a_relative_date_or_mode_and_a_formula_runs_on_the_local_day() {
    let files = [
        ("Db.md", DATABASE.to_string()),
        ("Db/Late.md", row(Some(local_day(-1)), "Applied")),
        ("Db/Today.md", row(Some(local_day(0)), "Applied")),
        ("Db/Later.md", row(Some(local_day(1)), "Applied")),
        ("Db/Rejected.md", row(Some(local_day(-1)), "Rejected")),
        ("Db/Undated.md", row(None, "Applied")),
    ];
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    let v = TestVault::with_files("db-rows-view", &files);
    let titles = |reply: &support::Reply| -> Vec<String> {
        reply.json["rows"]
            .as_array()
            .unwrap_or_else(|| panic!("{}", reply.raw))
            .iter()
            .map(|r| {
                r["path"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches("Db/")
                    .trim_end_matches(".md")
                    .to_owned()
            })
            .collect()
    };

    // `and`: due on or before today, not rejected, soonest first
    let due_now = v.cli().run(&["db", "rows", "Db.md", "--view", "Due now"]);
    assert_eq!(titles(&due_now), ["Late", "Today"], "{}", due_now.raw);
    // `or`: due on or before yesterday, or rejected
    let either = v.cli().run(&["db", "rows", "Db.md", "--view", "Either"]);
    assert_eq!(titles(&either), ["Late", "Rejected"], "{}", either.raw);

    // the formula column is computed for the same day, and created is shown
    let all = v.cli().run(&["db", "rows", "Db.md"]);
    let follow = |name: &str| {
        all.json["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["path"] == format!("Db/{name}.md"))
            .unwrap_or_else(|| panic!("{}", all.raw))["values"]["Follow-up Due"]
            .clone()
    };
    assert_eq!(
        ["Late", "Today", "Later", "Rejected", "Undated"].map(follow),
        [
            json!(true),
            json!(true),
            json!(false),
            json!(false),
            json!(false)
        ],
        "{}",
        all.raw
    );
    let made = &all.json["rows"][0]["values"]["Made"];
    assert!(
        made.as_str()
            .is_some_and(|m| m.len() == 16 && m.as_bytes()[10] == b' '),
        "{made}"
    );
    // the property list names the new types
    let kinds: Vec<_> = all.json["properties"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["type"].clone())
        .collect();
    assert_eq!(
        kinds,
        [
            json!("date"),
            json!("select"),
            json!("formula"),
            json!("created")
        ]
    );
}
