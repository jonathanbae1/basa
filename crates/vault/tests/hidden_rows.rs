//! What a caller with some of a database's rows is told must not depend on the rows it was not given.

use std::fs;

use basa_vault::retrieval::access::Scope;
use basa_vault::retrieval::database::{
    Calculation, Class, Direction, FindRequest, GroupsRequest, Name, RowsRequest, Selection, Sort,
    Target, find, groups, rows,
};
use basa_vault::retrieval::{PageRequest, Reader};
use basa_vault::session::{OpenOptions, PageRef, Vault};
use serde_json::{Value, json};

const DB: &str = r#"---
id: "visits"
kind: "database"
database: {"properties": [
  {"id": "state", "name": "State", "type": "select", "options": [{"id": "s1", "name": "Planned", "color": "green"}, {"id": "s2", "name": "Done", "color": "blue"}]},
  {"id": "topics", "name": "Topics", "type": "multiSelect", "options": []},
  {"id": "score", "name": "Score", "type": "number"}
  ], "views": [{"id": "v1", "name": "By state", "type": "table", "filters": [], "sorts": [{"prop": "state", "dir": "asc"}]}]}
---
"#;

/// Given to the caller. `Zeta`, `Alpha`, `VIP` and every tag are in no file of the database.
const GIVEN: [(&str, &str); 6] = [
    ("m1", "State: Zeta\nTopics: [Walk, Boat]\nScore: 1"),
    ("m2", "State: Done\nTopics: [Boat]\nScore: 2"),
    ("m3", "State: Alpha\nTopics: [Air]\nScore: 3"),
    ("m4", "State: Planned\nScore: 4"),
    ("m5", "State: VIP\nTopics: [Air, Walk]\nScore: 5"),
    ("m6", "Score: 6"),
];

/// Not given: read before the others (`a`) or after them (`z`).
const HIDDEN: [(&str, &[(&str, &str)]); 7] = [
    ("no hidden row", &[]),
    (
        "known values",
        &[("a1", "State: Done\nTopics: [Boat]"), ("z1", "State: Zeta")],
    ),
    (
        "another order",
        &[
            ("a1", "State: Alpha\nTopics: [Air]"),
            ("a2", "State: VIP\nTopics: [Walk]"),
        ],
    ),
    (
        "another case",
        &[
            ("a1", "State: vip\nTopics: [bOAT, WALK]"),
            ("a2", "State: ALPHA\nTopics: [aIR]"),
        ],
    ),
    (
        "new values",
        &[
            ("a1", "State: Secret\nTopics: [Hidden]"),
            ("z1", "State: Private"),
        ],
    ),
    (
        "other types",
        &[
            ("a1", "State: [Secret, Zeta]\nTopics: 7\nScore: Hidden"),
            ("a2", "State: 12\nScore: 1e400"),
        ],
    ),
    (
        "broken",
        &[("a1", "State: [open"), ("a2", "State: Zeta\nState: Alpha")],
    ),
];

/// A vault with the `hidden` rows in `folder`.
fn vault(folder: &str, hidden: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("vault");
    fs::create_dir_all(dir.join("Visits")).unwrap();
    fs::write(dir.join("Visits.md"), DB).unwrap();
    fs::create_dir_all(dir.join(folder)).unwrap();
    let given = GIVEN.iter().map(|row| ("Visits", row));
    for (folder, (id, fields)) in given.chain(hidden.iter().map(|row| (folder, row))) {
        let text = format!(
            "---
id: {id}
{fields}
---
"
        );
        fs::write(dir.join(format!("{folder}/{id}.md")), text).unwrap();
    }
    let options = OpenOptions {
        state_root: Some(root.path().join("state")),
    };
    let vault = Vault::open(&dir, options).unwrap();
    (root, vault)
}

fn selection(filter: Value, view: Option<&str>) -> Selection {
    let class = |name: &str, state: &str| Class {
        name: name.into(),
        filter: serde_json::from_value(json!({"property":"State","op":"is","value":state}))
            .unwrap(),
    };
    Selection {
        database: Target {
            name: Name::Page(PageRef::Id("visits".into())),
            within: None,
        },
        view: view.map(str::to_owned),
        filter: serde_json::from_value(filter).unwrap(),
        classes: vec![class("vip", "VIP"), class("done", "Done")],
        today: "2026-06-15".into(),
    }
}

/// Every answer, as the caller gets it.
fn answers(vault: &Vault, scope: &Scope) -> Vec<(String, String)> {
    let view = scope.view(vault);
    let reader = Reader::new(&view);
    let mut told = Vec::new();
    let mut tell =
        |what: String, answer: Result<Value, String>| told.push((what, format!("{answer:?}")));
    let sum = || {
        vec![Calculation {
            property: "Score".into(),
            function: "sum".into(),
        }]
    };
    let filters = [
        json!(null),
        json!({"property":"State","op":"is","value":"VIP"}),
        json!({"property":"State","op":"is","value":"vip"}),
        json!({"property":"State","op":"isNot","value":"Zeta"}),
        json!({"property":"State","op":"contains","value":"a"}),
        json!({"property":"State","op":"gt","value":"Done"}),
        json!({"property":"Topics","op":"contains","value":"Boat"}),
        json!({"property":"State","op":"is","value":"Secret"}),
        json!({"property":"Topics","op":"contains","value":"Hidden"}),
        json!({"property":"State","op":"unreadable"}),
        json!({"property":"None","op":"empty"}),
    ];
    for filter in filters {
        for (view, sort) in [
            (None, None),
            (Some("By state"), None),
            (None, Some(("State", Direction::Asc))),
            (None, Some(("State", Direction::Desc))),
            (None, Some(("Topics", Direction::Asc))),
            (None, Some(("Topics", Direction::Desc))),
        ] {
            for limit in [2, 50] {
                let request = RowsRequest {
                    selection: selection(filter.clone(), view),
                    select: vec!["State".into(), "Topics".into(), "Score".into()],
                    sort: sort
                        .iter()
                        .map(|(name, dir)| Sort {
                            property: (*name).into(),
                            dir: *dir,
                        })
                        .collect(),
                    aggregate: sum(),
                    page: PageRequest::new(limit, None).unwrap(),
                };
                let answer = rows(&reader, &request)
                    .map(|a| serde_json::to_value(a).unwrap())
                    .map_err(|e| format!("{e:?}"));
                tell(
                    format!("rows {filter} view {view:?} sort {sort:?} limit {limit}"),
                    answer,
                );
            }
        }
        for by in ["State", "Topics"] {
            for largest_first in [false, true] {
                let request = GroupsRequest {
                    selection: selection(filter.clone(), None),
                    by: by.into(),
                    date_unit: None,
                    largest_first,
                    aggregate: sum(),
                    page: PageRequest::new(50, None).unwrap(),
                };
                let answer = groups(&reader, &request)
                    .map(|a| serde_json::to_value(a).unwrap())
                    .map_err(|e| format!("{e:?}"));
                tell(
                    format!("groups {filter} by {by} largest_first {largest_first}"),
                    answer,
                );
            }
        }
    }
    let request = FindRequest {
        title: None,
        within: None,
        page: PageRequest::new(50, None).unwrap(),
    };
    tell(
        "find".into(),
        find(&reader, &request)
            .map(|a| serde_json::to_value(a).unwrap())
            .map_err(|e| format!("{e:?}")),
    );
    told
}

fn check(folder: &str, scope: &Scope) {
    let (_root, plain) = vault(folder, HIDDEN[0].1);
    let expected = answers(&plain, scope);
    // The questions work at all.
    assert!(
        expected
            .iter()
            .any(|(what, told)| what.starts_with("groups null by State") && told.contains("Alpha"))
    );
    let mut wrong = Vec::new();
    // The first is the same vault opened again: its option ids are new.
    for (name, hidden) in HIDDEN {
        let (_root, vault) = vault(folder, hidden);
        assert!(vault.index().state.pages.len() > GIVEN.len() + hidden.len());
        for ((what, before), (_, after)) in expected.iter().zip(answers(&vault, scope)) {
            if *before != after {
                wrong.push(format!(
                    "{name}: {what}\n  without: {before}\n  with:    {after}"
                ));
            }
        }
    }
    let shown = wrong.iter().take(6).cloned().collect::<Vec<_>>().join("\n");
    assert!(wrong.is_empty(), "{} answers differ\n{shown}", wrong.len());
}

#[test]
fn no_answer_depends_on_a_row_the_caller_was_not_given() {
    let mut scope = Scope::default();
    scope.open("visits");
    for (id, _) in &GIVEN {
        scope.connect(id);
    }
    check("Visits", &scope);
}

#[test]
fn no_answer_depends_on_a_row_in_the_trash() {
    check(".trash/Visits", &Scope::agent());
    check(".trash/Visits", &Scope::workspace());
}
