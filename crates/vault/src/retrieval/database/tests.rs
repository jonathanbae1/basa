use std::fs;
use std::path::PathBuf;

use super::*;
use crate::base_store::test_dir::TempDir;
use crate::retrieval::Gap;
use crate::retrieval::access::Scope;
use crate::retrieval::source::evidence_revision;
use crate::session::{OpenOptions, Vault};

const VISITS: &str = r#"---
id: "visits"
kind: "database"
database: {"properties": [
  {"id": "when", "name": "When", "type": "date"},
  {"id": "state", "name": "State", "type": "select", "options": [{"id": "s1", "name": "Confirmed", "color": "green"}, {"id": "s2", "name": "Planned", "color": "blue"}]},
  {"id": "went", "name": "Went", "type": "checkbox"},
  {"id": "score", "name": "Score", "type": "number"},
  {"id": "area", "name": "Area", "type": "multiSelect", "options": [{"id": "t1", "name": "East", "color": "red"}, {"id": "t2", "name": "West", "color": "blue"}]},
  {"id": "owner", "name": "Owner", "type": "text"}
  ], "views": [
  {"id": "v1", "name": "Scored", "type": "table", "filters": [{"id": "f", "prop": "score", "op": "notEmpty", "value": null}], "sorts": [{"prop": "score", "dir": "desc"}]},
  {"id": "v3", "name": "By state", "type": "table", "filters": [], "sorts": [{"prop": "state", "dir": "desc"}]},
  {"id": "v2", "name": "Owned", "type": "table", "filters": [{"id": "f", "prop": "owner", "op": "notEmpty", "value": null}], "sorts": []}
  ]}
---
"#;

/// Rows a to g: the frontmatter after the id.
const ROWS: [(&str, &str); 7] = [
    (
        "a",
        "When: \"2026-02-01\"\nState: \"Confirmed\"\nWent: true\nScore: 80\nArea: [\"East\", \"West\"]",
    ),
    (
        "b",
        "When: \"2026-03-01\"\nState: \"Confirmed\"\nWent: true\nScore: 60\nArea: [\"East\"]",
    ),
    (
        "c",
        "When: \"2026-03-09\"\nState: \"Planned\"\nWent: false\nOwner: \"Ann\"",
    ),
    (
        "d",
        "When: \"next Tuesday\"\nState: \"Confirmed\"\nWent: true\nScore: 40",
    ),
    (
        "e",
        "When: \"2025-12-31\"\nState: \"Confirmed\"\nWent: true\nScore: 90",
    ),
    (
        "f",
        "When: \"2026-04-01\"\nState: \"Tentative\"\nWent: \"maybe\"\nScore: \"high\"",
    ),
    ("g", "State: \"Planned\""),
];

struct Fixture {
    dir: TempDir,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let fixture = Self {
            dir: TempDir::new(name),
        };
        fixture.write("Visits.md", VISITS);
        for (id, fields) in ROWS {
            fixture.row(id, fields);
        }
        fixture
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join("vault").join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn row(&self, id: &str, fields: &str) {
        self.write(
            &format!("Visits/{id}.md"),
            &format!("---\nid: \"{id}\"\n{fields}\n---\n"),
        );
    }

    fn open(&self) -> Vault {
        let options = OpenOptions {
            state_root: Some(self.dir.path().join("state")),
        };
        Vault::open(&self.path(""), options).unwrap()
    }
}

fn id(id: &str) -> PageRef {
    PageRef::Id(id.to_owned())
}

fn filter(value: Value) -> Filter {
    serde_json::from_value(value).unwrap()
}

fn visits() -> Selection {
    Selection {
        database: Target {
            name: Name::Page(id("visits")),
            within: None,
        },
        view: None,
        filter: None,
        classes: Vec::new(),
        today: "2026-06-15".to_owned(),
    }
}

fn this_year() -> Filter {
    filter(json!({"all": [
        {"property": "When", "op": "gte", "value": "2026-01-01"},
        {"property": "When", "op": "lt", "value": "2027-01-01"},
    ]}))
}

fn classes() -> Vec<Class> {
    serde_json::from_value(json!([
        {"name": "attended", "filter": {"property": "Went", "op": "checked"}},
        {"name": "scheduled", "filter": {"property": "State", "op": "is", "value": "Planned"}},
    ]))
    .unwrap()
}

fn sum_of(property: &str) -> Vec<Calculation> {
    vec![Calculation {
        property: property.to_owned(),
        function: "sum".to_owned(),
    }]
}

fn all_rows(selection: Selection) -> RowsRequest {
    RowsRequest {
        selection,
        select: Vec::new(),
        sort: Vec::new(),
        aggregate: Vec::new(),
        page: PageRequest::new(50, None).unwrap(),
    }
}

fn by(property: &str) -> GroupsRequest {
    GroupsRequest {
        selection: visits(),
        by: property.to_owned(),
        date_unit: None,
        largest_first: false,
        aggregate: Vec::new(),
        page: PageRequest::new(50, None).unwrap(),
    }
}

fn agent<T>(vault: &Vault, ask: impl FnOnce(&Reader) -> T) -> T {
    let scope = Scope::agent();
    let view = scope.view(vault);
    ask(&Reader::new(&view))
}

fn matching(vault: &Vault, asked: Value) -> (String, Vec<Gap>) {
    let selection = Selection {
        filter: Some(filter(asked)),
        ..visits()
    };
    let reply = agent(vault, |reader| rows(reader, &all_rows(selection)).unwrap());
    (ids(&reply), reply.records.gaps().to_vec())
}

fn ids(rows: &Rows) -> String {
    rows.records
        .items()
        .iter()
        .map(|row| row.source.id.as_str())
        .collect()
}

fn keys(groups: &Groups) -> Vec<(Option<&str>, usize)> {
    groups
        .groups
        .items()
        .iter()
        .map(|group| (group.key.as_deref(), group.count))
        .collect()
}

#[test]
fn an_uncertain_record_is_in_no_sure_count() {
    let fixture = Fixture::new("database-classes");
    let vault = fixture.open();
    let request = RowsRequest {
        aggregate: sum_of("Score"),
        ..all_rows(Selection {
            filter: Some(this_year()),
            classes: classes(),
            ..visits()
        })
    };
    let reply = agent(&vault, |reader| rows(reader, &request).unwrap());

    // d has no readable day; f went "maybe" and scored "high"
    assert_eq!(ids(&reply), "abcf");
    let classes = reply.classes.as_ref().unwrap();
    let counts: Vec<_> = classes.counts.iter().map(|class| class.count).collect();
    assert_eq!(counts, [2, 1]);
    assert_eq!(
        (classes.several, classes.none, classes.undetermined),
        (0, 0, 1)
    );
    assert_eq!(classes.counts[0].aggregates[0].value, json!(140));
    assert_eq!(reply.aggregates[0].value, json!(140));
    assert_eq!(
        (reply.aggregates[0].values, reply.aggregates[0].unreadable),
        (2, 1)
    );
    assert!(!reply.records.counts_complete());
    assert_eq!(reply.records.gaps(), [Gap::Undetermined { records: 2 }]);

    let uncertain = &reply.records.items()[3];
    assert_eq!(uncertain.undetermined, ["attended"]);
    assert_eq!(
        Value::Object(uncertain.unreadable.clone()),
        json!({"Went": "maybe", "Score": "high"})
    );
    let revision = vault.scanned_revision("Visits/f.md");
    assert_eq!(uncertain.source.revision, revision.map(evidence_revision));

    // without the undecided records the same count is complete
    let sure = json!({"all": [{"property": "When", "op": "notEmpty"},
        {"any": [{"property": "Went", "op": "checked"}, {"property": "State", "op": "is", "value": "Tentative"}]}]});
    assert_eq!(matching(&vault, sure), ("abdef".to_owned(), vec![]));
}

#[test]
fn a_value_that_does_not_fit_is_neither_empty_nor_a_match() {
    let fixture = Fixture::new("database-misfit");
    let vault = fixture.open();
    let open = |records| vec![Gap::Undetermined { records }];
    let when = |op: &str| json!({"property": "When", "op": op});
    assert_eq!(matching(&vault, when("empty")), ("g".to_owned(), vec![]));
    assert_eq!(
        matching(&vault, when("unreadable")),
        ("d".to_owned(), vec![])
    );
    let day = json!({"property": "When", "op": "is", "value": "2026-02-01"});
    assert_eq!(matching(&vault, day.clone()), ("a".to_owned(), open(1)));
    // the other half of the question decides
    let went = json!({"property": "Went", "op": "checked"});
    let not_went = json!({"property": "State", "op": "is", "value": "Planned"});
    assert_eq!(matching(&vault, json!({"any": [day, went]})).0, "abde");
    assert_eq!(
        matching(&vault, json!({"all": [day, not_went]})),
        (String::new(), vec![])
    );
    let relative = json!({"property": "When", "op": "gte", "relative": "monthAgo"});
    assert_eq!(matching(&vault, relative), (String::new(), open(1)));
}

#[test]
fn a_question_that_means_nothing_is_refused_not_answered_with_zero() {
    let fixture = Fixture::new("database-arguments");
    let vault = fixture.open();
    let reason = |asked: Value| {
        let selection = Selection {
            filter: Some(filter(asked)),
            ..visits()
        };
        agent(&vault, |reader| {
            rows(reader, &all_rows(selection)).unwrap_err()
        })
    };
    let typo = reason(json!({"property": "State", "op": "is", "value": "Confrmed"}));
    assert_eq!(typo.reason, "unknown_option");
    // Tentative is only in a row
    assert_eq!(typo.detail["options"], json!(["Confirmed", "Planned"]));
    for asked in [
        json!({"property": "Score", "op": "gt", "value": "many"}),
        json!({"property": "When", "op": "gt", "value": "2026-02-31"}),
        json!({"property": "When", "op": "gt", "value": "2026-01-01", "relative": "today"}),
        json!({"property": "State", "op": "gt", "value": "Planned"}),
        json!({"property": "Owner", "op": "checked"}),
        json!({"property": "Owner", "op": "equals", "value": "Ann"}),
        json!({"property": "Owner", "op": "is"}),
        json!({"any": []}),
    ] {
        assert_eq!(reason(asked.clone()).reason, "bad_argument", "{asked}");
    }
    let average = RowsRequest {
        aggregate: vec![Calculation {
            property: "Owner".to_owned(),
            function: "avg".to_owned(),
        }],
        ..all_rows(visits())
    };
    let refused = agent(&vault, |reader| rows(reader, &average).unwrap_err());
    assert_eq!(refused.detail["allowed"], json!(["count", "count_values"]));
}

#[test]
fn rows_are_projected_sorted_and_paged_until_the_result_changes() {
    let fixture = Fixture::new("database-pages");
    let vault = fixture.open();
    let page = |cursor: Option<&str>| RowsRequest {
        select: vec!["score".to_owned(), "State".to_owned(), "title".to_owned()],
        page: PageRequest::new(2, cursor).unwrap(),
        ..all_rows(Selection {
            view: Some("scored".to_owned()),
            ..visits()
        })
    };
    let first = agent(&vault, |reader| rows(reader, &page(None)).unwrap());
    assert_eq!(ids(&first), "ea");
    assert_eq!(first.records.total(), 5);
    assert_eq!(
        Value::Object(first.records.items()[0].values.clone()),
        json!({"Score": 90, "State": "Confirmed", "title": "e"})
    );
    let cursor = first.records.next_cursor().unwrap();
    let second = agent(&vault, |reader| rows(reader, &page(Some(&cursor))).unwrap());
    assert_eq!(ids(&second), "bd");

    // option ids are new at every scan, so the same result must not depend on them
    drop(vault);
    let vault = fixture.open();
    agent(&vault, |reader| rows(reader, &page(Some(&cursor))).unwrap());
    let other = RowsRequest {
        select: Vec::new(),
        ..page(Some(&cursor))
    };
    let refused = agent(&vault, |reader| rows(reader, &other).unwrap_err());
    assert_eq!(refused.reason, "cursor_stale");

    drop(vault);
    fixture.row("b", "Score: 61");
    let vault = fixture.open();
    let refused = agent(&vault, |reader| {
        rows(reader, &page(Some(&cursor))).unwrap_err()
    });
    assert_eq!(refused.reason, "cursor_stale");
}

#[test]
fn groups_count_every_record_and_page_like_records() {
    let fixture = Fixture::new("database-groups");
    let vault = fixture.open();
    let months = agent(&vault, |reader| {
        groups(
            reader,
            &GroupsRequest {
                aggregate: sum_of("Score"),
                ..by("When")
            },
        )
        .unwrap()
    });
    assert_eq!(
        keys(&months),
        [
            (None, 1),
            (Some("2025-12"), 1),
            (Some("2026-02"), 1),
            (Some("2026-03"), 2),
            (Some("2026-04"), 1),
        ]
    );
    // d, by its day, and f, by its score
    assert_eq!(months.records, 7);
    assert_eq!(months.groups.gaps(), [Gap::Undetermined { records: 2 }]);
    assert_eq!(months.groups.items()[3].aggregates[0].value, json!(60));

    let tags = agent(&vault, |reader| groups(reader, &by("Area")).unwrap());
    assert_eq!(
        keys(&tags),
        [(None, 5), (Some("East"), 2), (Some("West"), 1)]
    );
    assert!(tags.overlapping);
    let went = agent(&vault, |reader| groups(reader, &by("Went")).unwrap());
    assert_eq!(keys(&went), [(Some("false"), 2), (Some("true"), 4)]);

    let states = |cursor: Option<&str>| GroupsRequest {
        largest_first: true,
        page: PageRequest::new(2, cursor).unwrap(),
        ..by("State")
    };
    let first = agent(&vault, |reader| groups(reader, &states(None)).unwrap());
    assert_eq!(keys(&first), [(Some("Confirmed"), 4), (Some("Planned"), 2)]);
    let cursor = first.groups.next_cursor().unwrap();
    let rest = agent(&vault, |reader| {
        groups(reader, &states(Some(&cursor))).unwrap()
    });
    assert_eq!(keys(&rest), [(Some("Tentative"), 1)]);
    let wrong = GroupsRequest {
        date_unit: Some(DateUnit::Year),
        ..by("State")
    };
    assert_eq!(
        agent(&vault, |reader| groups(reader, &wrong).unwrap_err()).reason,
        "bad_argument"
    );
}

#[test]
fn nothing_tells_of_a_record_or_column_out_of_scope() {
    let fixture = Fixture::new("database-scope");
    let vault = fixture.open();
    let mut scope = Scope::default();
    scope.open("visits");
    scope.connect("a");
    scope.connect("c");
    let ask = |request: &RowsRequest| {
        let view = scope.view(&vault);
        rows(&Reader::new(&view), request)
    };
    let reply = ask(&RowsRequest {
        aggregate: sum_of("Score"),
        ..all_rows(visits())
    })
    .unwrap();
    assert_eq!(ids(&reply), "ac");
    assert_eq!(reply.records.total(), 2);
    assert_eq!(reply.aggregates[0].value, json!(80));
    assert_eq!(reply.records.gaps(), [Gap::Scope]);
    assert_eq!(reply.records.items()[0].source.path, None);

    // f is the only one that says Tentative
    let state = |value: &str| {
        all_rows(Selection {
            filter: Some(filter(
                json!({"property": "State", "op": "is", "value": value}),
            )),
            ..visits()
        })
    };
    let mut hidden = ask(&state("Tentative")).unwrap_err();
    let absent = ask(&state("Nonsense")).unwrap_err();
    assert!(hidden.message.contains("Tentative"));
    hidden.message = absent.message.clone();
    hidden.detail["value"] = json!("Nonsense");
    assert_eq!(hidden, absent);
    let view = scope.view(&vault);
    let grouped = groups(&Reader::new(&view), &by("State")).unwrap();
    assert_eq!(
        keys(&grouped),
        [(Some("Confirmed"), 1), (Some("Planned"), 1)]
    );

    // the Assistant is not told of an Owner column
    let column = |name: &str| {
        ask(&RowsRequest {
            select: vec![name.to_owned()],
            ..all_rows(visits())
        })
        .unwrap_err()
    };
    let refused = column("Owner");
    assert_eq!(refused.reason, column("Absent").reason);
    assert_eq!(
        refused.detail["properties"],
        column("Absent").detail["properties"]
    );
    assert!(!refused.detail["properties"].to_string().contains("Owner"));
    let owned = all_rows(Selection {
        view: Some("Owned".to_owned()),
        ..visits()
    });
    let refused = ask(&owned).unwrap_err();
    assert_eq!(refused.reason, "view_unavailable");
    assert!(!refused.message.contains("Owner"));

    let mut other = Scope::default();
    other.connect("a");
    let view = other.view(&vault);
    let refused = rows(&Reader::new(&view), &all_rows(visits())).unwrap_err();
    assert_eq!(refused, RetrievalError::no_page("visits"));
}

#[test]
fn a_changed_or_broken_record_makes_the_count_incomplete() {
    let fixture = Fixture::new("database-stale");
    fixture.write("Visits/broken.md", "---\nid: \"broken\"\nWhen: [\n---\n");
    let vault = fixture.open();
    fixture.row("g", "When: \"2026-05-05\"\nState: \"Confirmed\"");
    let planned = json!({"property": "State", "op": "is", "value": "Confirmed"});
    let (found, gaps) = matching(&vault, planned);
    assert_eq!(found, "abde");
    assert_eq!(
        gaps,
        [Gap::Stale { records: 1 }, Gap::Unreadable { records: 1 }]
    );

    fixture.write("Visits.md", &VISITS.replace("Planned", "Booked"));
    let refused = agent(&vault, |reader| {
        rows(reader, &all_rows(visits())).unwrap_err()
    });
    assert_eq!(refused.reason, "page_changed");
    let titled = Selection {
        database: Target {
            name: Name::Title("Visits".to_owned()),
            within: None,
        },
        ..visits()
    };
    let refused = agent(&vault, |reader| {
        rows(reader, &all_rows(titled)).unwrap_err()
    });
    assert_eq!(refused, RetrievalError::page_changed("Visits"));
}

#[test]
fn a_broken_record_is_a_gap_inside_the_grant_and_unknown_outside_it() {
    let fixture = Fixture::new("database-broken");
    fixture.write("Visits/broken.md", "---\nid: \"broken\"\nWhen: [\n---\n");
    let vault = fixture.open();
    let ask = |scope: &Scope| {
        let view = scope.view(&vault);
        let reply = rows(&Reader::new(&view), &all_rows(visits())).unwrap();
        (reply.records.total(), reply.records.gaps().to_vec())
    };
    let mut whole = Scope::default();
    whole.connect("visits");
    assert_eq!(ask(&whole), (7, vec![Gap::Unreadable { records: 1 }]));
    let mut part = Scope::default();
    part.open("visits");
    part.connect("a");
    assert_eq!(ask(&part), (1, vec![Gap::Scope]));
}

#[test]
fn a_hidden_record_does_not_change_the_order_of_the_others() {
    let answer = |name: &str, hidden: &str| {
        let fixture = Fixture::new(name);
        for (id, _) in ROWS {
            fs::remove_file(fixture.path(&format!("Visits/{id}.md"))).unwrap();
        }
        // read first, so the index meets its options before the others
        fixture.row("a", hidden);
        fixture.row("p", "State: \"Beta\"\nArea: [\"South\"]");
        fixture.row("q", "State: \"Alpha\"\nArea: [\"North\"]");
        fixture.row("r", "State: \"Planned\"\nArea: [\"West\"]");
        let vault = fixture.open();
        let mut scope = Scope::default();
        scope.open("visits");
        for id in ["p", "q", "r"] {
            scope.connect(id);
        }
        let view = scope.view(&vault);
        let reader = Reader::new(&view);
        let mut replies = Vec::new();
        for property in ["State", "Area"] {
            let sorted = RowsRequest {
                sort: vec![Sort {
                    property: property.to_owned(),
                    dir: Direction::Asc,
                }],
                ..all_rows(visits())
            };
            let sorted = rows(&reader, &sorted).unwrap();
            let grouped = groups(&reader, &by(property)).unwrap();
            let order: Vec<_> = keys(&grouped)
                .into_iter()
                .filter_map(|(key, _)| key.map(str::to_owned))
                .collect();
            replies.push((ids(&sorted), order, json!([sorted, grouped])));
        }
        // one record a page, so that there is a cursor
        let viewed = RowsRequest {
            select: vec!["State".to_owned(), "Area".to_owned()],
            page: PageRequest::new(1, None).unwrap(),
            ..all_rows(Selection {
                view: Some("By state".to_owned()),
                filter: Some(filter(
                    json!({"property": "State", "op": "is", "value": "ALPHA"}),
                )),
                classes: classes(),
                ..visits()
            })
        };
        let named = rows(&reader, &viewed).unwrap();
        let every = RowsRequest {
            selection: Selection {
                filter: None,
                ..viewed.selection.clone()
            },
            ..viewed
        };
        let every = rows(&reader, &every).unwrap();
        assert!(every.records.next_cursor().is_some());
        let state = named.records.items()[0].values["State"].to_string();
        replies.push((ids(&named), vec![state], json!([named, every])));
        replies
    };
    let without = answer("database-order-1", "Score: 1");
    let with = answer(
        "database-order-2",
        "State: \"alpha\"\nArea: [\"Secret\", \"NORTH\"]",
    );
    assert_eq!(with, without);
    // the file's own options first, then the others by name
    assert_eq!(
        (&*with[0].0, &with[0].1[..]),
        ("rqp", &["Planned", "Alpha", "Beta"].map(str::to_owned)[..])
    );
    assert_eq!(with[1].1, ["West", "North", "South"]);
    assert_eq!((&*with[2].0, &*with[2].1[0]), ("q", "\"Alpha\""));
}

#[test]
fn a_value_that_the_app_reads_only_in_part_does_not_fit() {
    let fixture = Fixture::new("database-part");
    fixture.row("h", "State: [\"Planned\", \"Confirmed\"]");
    fixture.row("i", "State: [\"Planned\"]");
    fixture.row("j", "When: \"2026-07-01 or 2026-07-08\"");
    fixture.row("k", "When: \"2026-02-31\"");
    fixture.row("l", "When: \"2026-07-02T09:30\"");
    fixture.row("m", "When: \"2026-07-03/2026-07-05\"");
    let vault = fixture.open();
    let state = |op: &str| json!({"property": "State", "op": op, "value": "Planned"});
    let open = |records| vec![Gap::Undetermined { records }];
    assert_eq!(matching(&vault, state("is")), ("cgi".to_owned(), open(1)));
    assert_eq!(matching(&vault, state("isNot")).1, open(1));
    let odd = json!({"property": "State", "op": "unreadable"});
    assert_eq!(matching(&vault, odd), ("h".to_owned(), vec![]));
    let july = json!({"property": "When", "op": "gte", "value": "2026-07-01"});
    assert_eq!(matching(&vault, july), ("lm".to_owned(), open(3)));

    let grouped = agent(&vault, |reader| groups(reader, &by("State")).unwrap());
    assert_eq!(keys(&grouped)[2], (Some("Planned"), 3));
    assert_eq!(grouped.groups.gaps(), open(1));
    let shown = RowsRequest {
        select: vec!["State".to_owned()],
        ..all_rows(visits())
    };
    let shown = agent(&vault, |reader| rows(reader, &shown).unwrap());
    let row = shown
        .records
        .items()
        .iter()
        .find(|row| row.source.id == "h")
        .unwrap();
    assert!(row.values.is_empty());
    assert_eq!(row.unreadable["State"], json!(["Planned", "Confirmed"]));
}

const TEAMS: &str = r#"---
id: "teams"
kind: "database"
database: {"properties": [
  {"id": "visits", "name": "Visits", "type": "relation", "relation": {"database": "visits"}},
  {"id": "loose", "name": "Loose", "type": "relation", "relation": {}},
  {"id": "total", "name": "Total", "type": "rollup", "rollup": {"relation": "visits", "property": "score", "function": "sum"}},
  {"id": "any", "name": "Any", "type": "rollup", "rollup": {"relation": "loose", "property": "score", "function": "sum"}},
  {"id": "twice", "name": "Twice", "type": "formula", "formula": "prop(\"Total\") * 2", "result": "number"}
  ], "views": []}
---
"#;

#[test]
fn a_computed_value_answers_for_the_records_it_is_computed_from() {
    let fixture = Fixture::new("database-computed");
    fixture.write("Teams.md", TEAMS);
    let team = |id: &str, visits: &str| {
        fixture.write(
            &format!("Teams/{id}.md"),
            &format!("---\nid: \"{id}\"\nVisits: [{visits}]\n---\n"),
        );
    };
    team("x", "\"[[Visits/a]]\", \"[[Visits/b]]\"");
    team("y", "\"[[Visits/e]]\"");
    let vault = fixture.open();
    let teams = |select: &str, filter: Option<Filter>, cursor: Option<&str>| RowsRequest {
        select: vec![select.to_owned()],
        page: PageRequest::new(1, cursor).unwrap(),
        ..all_rows(Selection {
            database: Target {
                name: Name::Title("Teams".to_owned()),
                within: None,
            },
            filter,
            ..visits()
        })
    };
    let large = filter(json!({"property": "Twice", "op": "gt", "value": 200}));
    let reply = agent(&vault, |reader| {
        rows(reader, &teams("Total", Some(large), None)).unwrap()
    });
    assert_eq!(ids(&reply), "x");
    assert_eq!(reply.records.items()[0].values["Total"], json!(140));
    assert!(reply.records.complete());
    let refused = agent(&vault, |reader| {
        rows(reader, &teams("Any", None, None)).unwrap_err()
    });
    assert_eq!(refused.reason, "unbounded_property");

    // the team's own file stays as it was
    let first = agent(&vault, |reader| {
        rows(reader, &teams("Twice", None, None)).unwrap()
    });
    let cursor = first.records.next_cursor().unwrap();
    fixture.row("e", "Score: 91");
    let stale = agent(&vault, |reader| {
        rows(reader, &teams("Twice", None, None)).unwrap()
    });
    assert_eq!(stale.records.gaps(), [Gap::Stale { records: 1 }]);
    drop(vault);
    let vault = fixture.open();
    let refused = agent(&vault, |reader| {
        rows(reader, &teams("Twice", None, Some(&cursor))).unwrap_err()
    });
    assert_eq!(refused.reason, "cursor_stale");

    let scope = Scope::workspace();
    let view = scope.view(&vault);
    let refused = rows(&Reader::new(&view), &teams("Total", None, None)).unwrap_err();
    assert_eq!(refused.reason, "unknown_property");
}

#[test]
fn nested_databases_are_found_and_named_by_where_they_are() {
    let fixture = Fixture::new("database-nested");
    let nested = VISITS.replace("\"visits\"", "\"nested\"");
    fixture.write("Projects.md", "---\nid: \"projects\"\n---\n");
    fixture.write("Projects/North.md", "---\nid: \"north\"\n---\n");
    fixture.write("Projects/North/Visits.md", &nested);
    fixture.write(
        "Projects/North/Visits/n.md",
        "---\nid: \"n\"\nScore: 7\n---\n",
    );
    let vault = fixture.open();
    let request = FindRequest {
        title: Some("visit".to_owned()),
        within: Some(id("projects")),
        page: PageRequest::new(10, None).unwrap(),
    };
    let found = agent(&vault, |reader| find(reader, &request).unwrap());
    assert_eq!(found.total(), 1);
    assert_eq!(found.items()[0].source.id, "nested");
    assert_eq!(found.items()[0].trail, ["North"]);

    let ask = |name: Name, within: Option<&str>| {
        let request = all_rows(Selection {
            database: Target {
                name,
                within: within.map(id),
            },
            ..visits()
        });
        agent(&vault, |reader| rows(reader, &request))
    };
    let title = || Name::Title("Visits".to_owned());
    assert_eq!(ids(&ask(title(), Some("projects")).unwrap()), "n");
    let ambiguous = ask(title(), None).unwrap_err();
    assert_eq!(ambiguous.reason, "ambiguous_database");
    assert_eq!(ambiguous.detail["databases"].as_array().unwrap().len(), 2);
    let page = ask(Name::Page(id("projects")), None).unwrap_err();
    assert_eq!(page.reason, "not_a_database");
    assert_eq!(page.detail["databases"][0]["id"], "nested");
    let outside = ask(Name::Page(id("visits")), Some("projects")).unwrap_err();
    assert_eq!(outside, RetrievalError::no_page("visits"));

    // with one of the two granted, the title is not ambiguous and nothing says that it could be
    let mut scope = Scope::default();
    scope.connect("north");
    let view = scope.view(&vault);
    let named = all_rows(Selection {
        database: Target {
            name: title(),
            within: None,
        },
        ..visits()
    });
    assert_eq!(ids(&rows(&Reader::new(&view), &named).unwrap()), "n");
}
