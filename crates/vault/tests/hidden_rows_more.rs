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
const GIVEN: [(&str, &str); 9] = [
    ("m1", "State: VIP\nTopics: \"Walk, Boat\"\nScore: 1"),
    (
        "m2",
        "State: vip\nTopics: [\"New York, NY\", walk]\nScore: 2",
    ),
    ("m3", "State: true\nTopics: [true, 12]\nScore: 3"),
    ("m4", "State: 12\nTopics: 12\nScore: 4"),
    ("m5", "State: Planned\nTopics: \"  Boat  \"\nScore: 5"),
    (
        "m6",
        "State: \"  Zeta \"\nTopics: [Straße, École]\nScore: 6",
    ),
    ("m7", "State: LONG_GIVEN\nTopics: [LONG_GIVEN]\nScore: 7"),
    ("m8", "State: \"지도\"\nTopics: [\"지도\"]\nScore: 8"),
    ("m9", "State: False\nTopics: \"\"\nScore: 9"),
];

/// Not given: read before the others (`a`) or after them (`z`).
const HIDDEN: [(&str, &[(&str, &str)]); 13] = [
    ("no hidden row", &[]),
    ("case", &[("a1", "State: Vip\nTopics: \"wALK, bOAT\"")]),
    (
        "case of a listed option",
        &[("a1", "State: pLANNED"), ("a2", "State: dONE")],
    ),
    (
        "text for a boolean",
        &[
            ("a1", "State: \"TRUE\"\nTopics: [\"TRUE\", \"True\"]"),
            ("a2", "State: \"FALSE\""),
        ],
    ),
    (
        "text for a number",
        &[
            ("a1", "State: \"12\"\nTopics: [\"12\"]"),
            ("a2", "State: 12.0\nTopics: [12.0, 012]"),
        ],
    ),
    (
        "spaces",
        &[(
            "a1",
            "State: \" zETA\"\nTopics: [\" bOAT \", \"new york, ny\"]",
        )],
    ),
    (
        "commas",
        &[
            ("a1", "Topics: [\"wALK, bOAT\"]"),
            ("a2", "Topics: \"nEW yORK, nY\""),
        ],
    ),
    (
        "folding",
        &[("a1", "State: ZETA\nTopics: [STRASSE, STRAẞE, éCOLE, Ecole]")],
    ),
    (
        "composed",
        &[(
            "a1",
            "State: \"\u{1112}\u{1161}\"\nTopics: [\"\u{110C}\u{1175}\u{1103}\u{1169}\", \"E\u{301}cole\"]",
        )],
    ),
    (
        "long, another case",
        &[("a1", "State: LONG_CASE\nTopics: [LONG_CASE]")],
    ),
    (
        "long, another end",
        &[("a1", "State: LONG_TAIL\nTopics: [LONG_TAIL]")],
    ),
    (
        "long and short",
        &[("a1", "State: LONG_CUT\nTopics: [LONG_CUT]")],
    ),
    ("many", &[("a1", "MANY"), ("z1", "MANY")]),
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
        let long = "x".repeat(400);
        let many: Vec<String> = (0..150).map(|i| format!("Aa{i}")).collect();
        let fields = fields
            .replace("LONG_GIVEN", &format!("Name{long}End"))
            .replace("LONG_CASE", &format!("nAME{long}eND"))
            .replace("LONG_TAIL", &format!("Name{long}Other"))
            .replace("LONG_CUT", &format!("nAME{}", &long[..196]))
            .replace("MANY", &format!("State: Mm\nTopics: [{}]", many.join(", ")));
        let text = format!("---\nid: {id}\n{fields}\n---\n");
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
        json!({"property":"State","op":"is","value":"true"}),
        json!({"property":"State","op":"is","value":"TRUE"}),
        json!({"property":"State","op":"is","value":"12"}),
        json!({"property":"State","op":"is","value":"planned"}),
        json!({"property":"State","op":"is","value":"Dd"}),
        json!({"property":"State","op":"is","value":"지도"}),
        json!({"property":"Topics","op":"contains","value":"Aa7"}),
        json!({"property":"Topics","op":"contains","value":"New York, NY"}),
        json!({"property":"Topics","op":"contains","value":"strasse"}),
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
            .any(|(what, told)| what.starts_with("groups null by State") && told.contains("VIP"))
    );
    for (what, told) in &expected {
        println!("ASKED {what}: {told}");
    }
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
    let shown = wrong
        .iter()
        .take(4000)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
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
