//! The retrieval tools as each caller has them: no answer tells of a page, a value or a count the caller may not have.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use basa_vault::retrieval::Reader;
use basa_vault::retrieval::access::Scope;
use basa_vault::retrieval::call::{Clock, call};
use basa_vault::session::{OpenOptions, Vault};
use serde_json::{Value, json};

fn database(id: &str) -> String {
    format!(
        r#"---
id: "{id}"
kind: "database"
database: {{"properties": [
  {{"id": "state", "name": "State", "type": "select", "options": [{{"id": "s1", "name": "Done", "color": "green"}}]}},
  {{"id": "when", "name": "When", "type": "date"}},
  {{"id": "score", "name": "Score", "type": "number"}},
  {{"id": "who", "name": "Owner", "type": "text"}},
  {{"id": "links", "name": "Related", "type": "relation", "relation": {{"database": "private-db"}}}},
  {{"id": "total", "name": "Total", "type": "rollup", "rollup": {{"relation": "links", "property": "score", "function": "sum"}}}},
  {{"id": "twice", "name": "Twice", "type": "formula", "formula": "prop(\"Score\") * 2"}}
  ], "views": [
  {{"id": "v1", "name": "Mine", "type": "table", "filters": [{{"id": "f", "prop": "who", "op": "is", "value": "Ownerword"}}], "sorts": []}},
  {{"id": "v2", "name": "By total", "type": "table", "filters": [], "sorts": [{{"prop": "total", "dir": "asc"}}]}}
  ]}}
---
Database text
"#
    )
}

/// The caller of `given` has `hub` and everything below it.
fn given() -> Vec<(&'static str, String)> {
    let row = |id: &str, rest: &str| format!("---\nid: {id}\n{rest}\n---\n");
    vec![
        ("Hub.md", "---\nid: hub\nowner: Ownerword\nacl: [Aclword]\ntags: [Shared]\n---\n# Start\n\nSee [[Log]], [[Visits]] and [x](#/page/one). #shared\n\n- [ ] Call back\n".into()),
        ("Hub/Visits.md", database("visits")),
        ("Hub/Visits/One.md", row("one", "State: Done\nWhen: 2025-03-01\nScore: 1\nOwner: Ownerword\nRelated: [\"[[Relword]]\"]") + "Body one\n"),
        ("Hub/Visits/Two.md", row("two", "State: VIP\nWhen: 2026-03-01\nScore: 2\nRelated: [\"[[Relword]]\"]")),
        ("Hub/Visits/Three.md", row("three", "State: Done\nWhen: soon\nScore: 3")),
        ("Hub/Log.md", "---\nid: log\n---\nBack to [Start](../Hub.md). Needle here.\n".into()),
        ("Hub/Bare/Inner.md", "---\nid: inner\n---\nNeedle inner\n".into()),
        ("Private.md", "---\nid: private\n---\n".into()),
    ]
}

/// Nothing of these may show: every one holds a word that ends in `word`.
fn hidden() -> Vec<Vec<(&'static str, String)>> {
    let row = |id: &str, rest: &str| {
        format!(
            "---\nid: {id}\n{rest}\n---\nNeedle Hiddenword [[Log]] [x](#/page/one)\n- [ ] Taskword\n"
        )
    };
    vec![
        vec![(
            "Private/Secret.md",
            row("secret", "tags: [sHARED, Tagword]"),
        )],
        vec![
            ("Visits.md", database("private-visits")),
            ("Visits/One.md", row("p1", "State: vip\nScore: 100")),
            ("Private/Visits.md", database("private-visits-2")),
        ],
        vec![
            (
                "Private/Pdb.md",
                database("private-db").replace("Database text", "Hiddenword"),
            ),
            (
                "Private/Pdb/Relword.md",
                row("rel", "State: dONE\nScore: 1000"),
            ),
            ("Log.md", row("other-log", "title: Log")),
        ],
        vec![
            (".trash/Visits.md", database("trashed")),
            (".trash/Old.md", row("old", "tags: [Shared]")),
            (".private/Dot.md", row("dot", "tags: [Shared]")),
        ],
    ]
}

struct Fixture {
    root: tempfile::TempDir,
    vault: Vault,
}

impl Fixture {
    fn new(files: &[(&str, String)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("vault");
        for (path, text) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, text).unwrap();
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
            fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(time)
                .unwrap();
        }
        let options = OpenOptions {
            state_root: Some(root.path().join("state")),
        };
        let vault = Vault::open(&dir, options).unwrap();
        Self { root, vault }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join("vault").join(rel)
    }

    fn ask(&self, scope: &Scope, tool: &str, arguments: Value) -> Result<Value, Value> {
        let view = scope.view(&self.vault);
        let clock = Clock {
            today: "2026-06-15".into(),
            now: 1.8e12,
        };
        call(
            &Reader::new(&view),
            tool,
            arguments.as_object().unwrap().clone(),
            &clock,
        )
        .map_err(|e| json!({"reason": e.reason, "message": e.message, "detail": e.detail}))
    }

    fn told(&self, scope: &Scope, tool: &str, arguments: Value) -> String {
        let told = match self.ask(scope, tool, arguments) {
            Ok(reply) => format!("ok {reply}"),
            Err(error) => format!("error {error}"),
        };
        // A folder without a page file has a new id in every new state folder.
        let folder = self.vault.index().folder_only.iter().find(|id| {
            self.vault.index().state.pages[*id]
                .path
                .starts_with("Hub/Bare")
        });
        told.replace(folder.unwrap().as_str(), "bare-folder")
    }
}

/// The map has its list in `entries`, the others have it in the reply itself.
fn listing(reply: &Value) -> &Value {
    reply.get("entries").unwrap_or(reply)
}

fn connected() -> Scope<'static> {
    let mut scope = Scope::default();
    scope.connect("hub");
    scope
}

/// Questions of every kind, honest and not.
fn questions() -> Vec<(&'static str, Value)> {
    let mut asked = Vec::new();
    for database in [
        "visits",
        "Visits",
        "Hub/Visits.md",
        "private-visits",
        "Private/Visits.md",
        "Visits.md",
        "hub",
        "nothing",
    ] {
        for rest in [
            json!({}),
            json!({"select": ["State", "When", "Score"], "sort": [{"property": "State", "dir": "asc"}], "limit": 2}),
            json!({"group_by": "State", "aggregate": [{"property": "Score", "fn": "sum"}]}),
            json!({"group_by": "When", "date_unit": "year"}),
            json!({"filter": {"property": "State", "op": "is", "value": "vip"}}),
            json!({"filter": {"property": "State", "op": "is", "value": "none"}}),
            json!({"classes": [{"name": "a", "filter": {"property": "State", "op": "is", "value": "Done"}}]}),
            json!({"select": ["Owner"]}),
            json!({"filter": {"property": "Owner", "op": "is", "value": "Ownerword"}}),
            json!({"select": ["Related"]}),
            json!({"select": ["Total"]}),
            json!({"select": ["Twice"]}),
            json!({"sort": [{"property": "Total", "dir": "asc"}]}),
            json!({"aggregate": [{"property": "Total", "fn": "sum"}]}),
            json!({"group_by": "Twice"}),
            json!({"view": "Mine"}),
            json!({"view": "By total"}),
            json!({"view": "none"}),
            json!({"within": "private"}),
            json!({"within": "hub"}),
        ] {
            let mut arguments = rest;
            arguments["database"] = database.into();
            asked.push(("query_database", arguments));
        }
    }
    for query in [
        "needle",
        "hiddenword",
        "ownerword",
        "aclword",
        "relword",
        "#shared",
        "#tagword",
        "taskword",
        "vip",
        "log",
    ] {
        asked.push(("find_passages", json!({"query": query})));
        asked.push(("find_passages", json!({"query": query, "within": ["hub"]})));
        asked.push((
            "find_passages",
            json!({"query": query, "within": ["private"]}),
        ));
        asked.push((
            "find_passages",
            json!({"query": query, "within": ["hub", "secret"], "per_page": 0}),
        ));
    }
    let pages = [
        "hub",
        "visits",
        "one",
        "two",
        "log",
        "Hub.md",
        "secret",
        "Private/Secret.md",
        "../vault/Private/Secret.md",
        "Hub/../Private/Secret.md",
        "p1",
        "private-db",
        "trashed",
        ".trash/Old.md",
        "old",
        ".private/Dot.md",
        "nothing",
    ];
    for page in pages {
        asked.push(("outline_page", json!({"page": page})));
        for part in [
            "children",
            "databases",
            "meetings",
            "tasks",
            "recent",
            "links",
            "backlinks",
        ] {
            asked.push((
                "workspace_map",
                json!({"page": page, "part": part, "totals": part == "children"}),
            ));
        }
        for extent in [
            None,
            Some("b0-10"),
            Some("b0-40"),
            Some("b4-60"),
            Some("b0-100000"),
            Some("t0:0-1"),
        ] {
            let mut part = json!({"page": page});
            if let Some(extent) = extent {
                part["extent"] = extent.into();
            }
            asked.push(("read_parts", json!({"parts": [part]})));
            part["revision"] = "0".repeat(64).into();
            asked.push(("read_parts", json!({"parts": [part]})));
        }
        for name in [
            "State", "Owner", "owner", "acl", "Related", "Total", "database", "id",
        ] {
            asked.push((
                "read_parts",
                json!({"parts": [{"page": page, "spot": {"kind": "property", "name": name}}]}),
            ));
        }
    }
    for block in [
        json!({"heading_path": []}),
        json!({"heading_path": ["Start"]}),
        json!({"index": 0}),
    ] {
        for page in ["hub", "one", "log", "secret"] {
            asked.push(("read_parts", json!({"parts": [{"page": page, "around": 3, "spot": {"kind": "block", "block": block}}]})));
            asked.push(("read_parts", json!({"parts": [{"page": page, "spot": {"kind": "transcript", "block": block, "line": 0}}]})));
        }
    }
    for part in ["children", "databases", "meetings", "tasks", "recent"] {
        asked.push((
            "workspace_map",
            json!({"part": part, "totals": part == "children"}),
        ));
    }
    asked.push(("read_parts", json!({"parts": [{"page": "hub"}, {"page": "secret"}, {"page": "one"}, {"page": "nothing"}]})));
    asked
}

#[test]
fn included_pages_answer_the_same_whatever_else_there_is() {
    let plain = Fixture::new(&given());
    let scope = connected();
    let expected: Vec<_> = questions()
        .into_iter()
        .map(|(tool, a)| (tool, a.clone(), plain.told(&scope, tool, a)))
        .collect();
    for (tool, a, told) in &expected {
        println!("ASKED {tool} {a} => {told}");
    }
    let mut wrong = 0;
    for more in hidden() {
        let f = Fixture::new(&[given(), more].concat());
        for (tool, a, before) in &expected {
            let after = f.told(&scope, tool, a.clone());
            if *before != after {
                wrong += 1;
                println!("DIFF {tool} {a}\n  without: {before}\n  with:    {after}");
            }
        }
    }
    assert_eq!(wrong, 0);
}

/// What the question itself says is no news: an error repeats it.
fn news(asked: &Value, told: &str, word: &str) -> bool {
    told.to_lowercase().contains(word) && !asked.to_string().to_lowercase().contains(word)
}

#[test]
fn the_assistant_is_never_told_restricted_metadata_and_no_caller_the_trash() {
    let f = Fixture::new(&[given(), hidden().concat()].concat());
    let mut wrong = 0;
    let mut check = |who: &str, scope: &Scope, words: &[&str]| {
        for (tool, asked) in questions() {
            let told = f.told(scope, tool, asked.clone());
            for word in words {
                if news(&asked, &told, word) {
                    wrong += 1;
                    println!("TOLD {who} {word}: {tool} {asked} => {told}");
                }
            }
        }
    };
    check(
        "provided",
        &connected(),
        &[
            "ownerword",
            "aclword",
            "hiddenword",
            "taskword",
            "tagword",
            "relword",
            "secret",
            "private",
            "trashed",
            "1000",
        ],
    );
    check(
        "workspace",
        &Scope::workspace(),
        &["ownerword", "aclword", "trashed", "\"old\"", "\"dot\""],
    );
    check("agent", &Scope::agent(), &["trashed", "\"old\"", "\"dot\""]);
    assert_eq!(wrong, 0);
    // The same questions do find these where they may.
    let all: String = questions()
        .into_iter()
        .map(|(tool, a)| f.told(&Scope::agent(), tool, a))
        .collect();
    for word in ["Ownerword", "Hiddenword", "Taskword", "Secret", "1000"] {
        assert!(all.contains(word), "{word}");
    }
}

#[test]
fn a_cursor_gives_nothing_after_the_scope_the_place_or_the_file_changed() {
    let asks = [
        ("query_database", json!({"database": "visits", "limit": 1})),
        (
            "query_database",
            json!({"database": "visits", "group_by": "State", "limit": 1}),
        ),
        ("find_passages", json!({"query": "needle", "limit": 1})),
        ("workspace_map", json!({"part": "recent", "limit": 1})),
    ];
    for (tool, asked) in asks {
        let next = |f: &Fixture, scope: &Scope, cursor: &str| {
            let mut asked = asked.clone();
            asked["cursor"] = cursor.into();
            f.ask(scope, tool, asked)
        };
        let start = |f: &Fixture, scope: &Scope| {
            let reply = f.ask(scope, tool, asked.clone()).unwrap();
            listing(&reply)["next_cursor"]
                .as_str()
                .unwrap_or_else(|| panic!("{tool} {reply}"))
                .to_owned()
        };
        let mut f = Fixture::new(&[given(), hidden().concat()].concat());
        let scope = connected();
        let cursor = start(&f, &scope);
        assert!(next(&f, &scope, &cursor).is_ok(), "{tool}");
        // Of a caller who may read more, and after everything was disconnected.
        let wide = start(&f, &Scope::agent());
        for (scope, cursor) in [(&Scope::default(), &cursor), (&scope, &wide)] {
            // One database answers alike for both callers where they see the same of it.
            if let Ok(reply) = next(&f, scope, cursor) {
                let own = start(&f, scope);
                assert_eq!(Ok(reply), next(&f, scope, &own), "{tool}");
            }
        }
        // The cursor's count is no way past the end.
        let forged = cursor.replacen(":1:", ":9999:", 1);
        assert_ne!(forged, cursor);
        if let Ok(reply) = next(&f, &scope, &forged) {
            assert!(
                listing(&reply)["items"].as_array().unwrap().is_empty(),
                "{tool} {reply}"
            );
        }
        for (from, to) in [
            ("Hub/Visits/Two.md", "Private/Two.md"),
            ("Hub/Log.md", ".trash/Log.md"),
            ("Hub/Bare/Inner.md", "Private/Inner.md"),
        ] {
            fs::create_dir_all(f.path(to).parent().unwrap()).unwrap();
            fs::rename(f.path(from), f.path(to)).unwrap();
        }
        let before = next(&f, &scope, &cursor);
        assert!(before.is_err(), "{tool} moved, not indexed: {before:?}");
        f.vault.refresh(&[], &[]);
        assert!(next(&f, &scope, &cursor).is_err(), "{tool} moved");
        for word in ["\"two\"", "\"log\"", "\"inner\""] {
            let told = f.told(&scope, tool, asked.clone());
            assert!(!told.contains(word), "{tool} {told}");
        }
    }
}

#[test]
fn a_changed_or_broken_row_makes_the_count_incomplete_for_every_caller() {
    for broken in [false, true] {
        let mut f = Fixture::new(&[given(), hidden().concat()].concat());
        fs::write(
            f.path("Hub/Visits/Two.md"),
            if broken {
                "---\nid: two\nState: [open\n---\n"
            } else {
                "---\nid: two\nState: Done\n---\n"
            },
        )
        .unwrap();
        if broken {
            f.vault.refresh(&[], &[]);
        }
        for scope in [&connected(), &Scope::workspace(), &Scope::agent()] {
            let reply = f
                .ask(scope, "query_database", json!({"database": "visits"}))
                .unwrap();
            assert_eq!(reply["total"], 2, "{reply}");
            assert_eq!(reply["counts_complete"], false, "{reply}");
        }
    }
    let f = Fixture::new(&given());
    for scope in [&connected(), &Scope::workspace(), &Scope::agent()] {
        let reply = f
            .ask(scope, "query_database", json!({"database": "visits"}))
            .unwrap();
        assert_eq!(
            (&reply["total"], &reply["counts_complete"]),
            (&json!(3), &json!(true)),
            "{reply}"
        );
    }
    // Only one row was included: the count says so.
    let mut one = Scope::default();
    one.open("visits");
    one.connect("one");
    let reply = f
        .ask(&one, "query_database", json!({"database": "visits"}))
        .unwrap();
    assert_eq!(
        (&reply["total"], &reply["counts_complete"]),
        (&json!(1), &json!(false)),
        "{reply}"
    );
}

#[test]
fn a_forged_extent_with_the_right_revision_never_reaches_the_frontmatter() {
    let f = Fixture::new(&given());
    for scope in [&connected(), &Scope::workspace(), &Scope::agent()] {
        for page in ["hub", "one"] {
            let whole = f
                .ask(scope, "read_parts", json!({"parts": [{"page": page}]}))
                .unwrap();
            let item = &whole["items"][0];
            let (revision, extent) = (
                &item["source"]["revision"],
                item["extent"].as_str().unwrap(),
            );
            let (start, end) = extent[1..].split_once('-').unwrap();
            let (start, end): (usize, usize) = (start.parse().unwrap(), end.parse().unwrap());
            let read = |extent: String, from: usize| {
                f.told(scope, "read_parts", json!({"parts": [{"page": page, "extent": extent, "revision": revision, "from": from}]}))
            };
            // The extent it gave is good, so a refusal below is about the extent.
            assert!(read(format!("b{start}-{end}"), 0).contains("\"text\""));
            for (from, to) in [
                (0, 10),
                (0, 40),
                (4, 60),
                (0, start),
                (0, end),
                (start - 1, end),
                (start, end + 1),
                (0, 100_000),
                (end, start),
            ] {
                let told = read(format!("b{from}-{to}"), 0);
                assert!(!told.contains("\"text\""), "{page} b{from}-{to} {told}");
            }
            for lines in ["t0:0-1", "t0:0-9999", "t99:0-1"] {
                let told = read(lines.into(), 0);
                assert!(!told.contains("\"text\""), "{page} {lines} {told}");
            }
            for from in [usize::MAX, end * 9] {
                let told = read(format!("b{start}-{end}"), from);
                assert!(!told.contains("Ownerword"), "{told}");
            }
        }
    }
}

#[test]
fn a_folder_without_a_page_has_no_time_and_a_page_has_its_own() {
    for more in [vec![], hidden().concat()] {
        let f = Fixture::new(&[given(), more].concat());
        for scope in [&connected(), &Scope::workspace(), &Scope::agent()] {
            let reply = f
                .ask(scope, "workspace_map", json!({"page": "hub"}))
                .unwrap();
            for item in listing(&reply)["items"].as_array().unwrap() {
                let time = item.get("updated_ms");
                if item["title"] == "Bare" {
                    assert_eq!(time, None, "{item}");
                } else {
                    assert_eq!(time, Some(&json!(1_700_000_000_000_i64)), "{item}");
                }
            }
        }
    }
}

/// `n` days after the time every other file of a fixture has.
fn set_day(f: &Fixture, path: &str, n: u64) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + n * 86_400);
    let file = fs::File::options().write(true).open(f.path(path)).unwrap();
    file.set_modified(time).unwrap();
}

#[test]
fn a_date_range_tells_nothing_of_hidden_pages_and_reports_a_changed_one() {
    // The files are of 2023-11-14; one is made four days younger.
    let ranges = [
        json!({"modified_after": "2023-11-16"}),
        json!({"modified_before": "2023-11-16"}),
        json!({"modified_after": "2023-11-13", "modified_before": "2023-11-15"}),
        json!({"modified_after": "2030-01-01"}),
        json!({"modified_after": "2023-11-16", "modified_before": "2023-11-10"}),
        json!({"modified_after": "2023-02-30"}),
        json!({"modified_before": "yesterday"}),
        json!({"modified_after": 5}),
    ];
    let asks = || {
        ranges.iter().flat_map(|range| {
            ["needle", "#shared", "hiddenword", "inner"].map(|query| {
                let mut asked = range.clone();
                asked["query"] = query.into();
                asked
            })
        })
    };
    let open = |more: Vec<(&'static str, String)>, stale: Option<&str>| {
        let mut f = Fixture::new(&[given(), more].concat());
        set_day(&f, "Hub/Log.md", 4);
        if f.path("Private/Secret.md").exists() {
            set_day(&f, "Private/Secret.md", 4);
        }
        f.vault.refresh(&[], &[]);
        if let Some(stale) = stale {
            fs::write(f.path(stale), "---\nid: secret\n---\nNeedle changed\n").unwrap();
        }
        f
    };
    let plain = open(vec![], None);
    let scope = connected();
    let expected: Vec<_> = asks()
        .map(|a| plain.told(&scope, "find_passages", a))
        .collect();
    for (asked, told) in asks().zip(&expected) {
        println!("DATED {asked} => {told}");
    }
    let found = |range: &Value| {
        let mut asked = range.clone();
        asked["query"] = "needle".into();
        let reply = plain.ask(&scope, "find_passages", asked).unwrap();
        let items = reply["items"].as_array().unwrap().clone();
        items
            .iter()
            .map(|item| item["source"]["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(found(&ranges[0]), ["log"]);
    assert_eq!(found(&ranges[1]), ["inner"]);
    assert_eq!(found(&ranges[2]), ["inner"]);
    assert!(found(&ranges[3]).is_empty() && found(&ranges[4]).is_empty());
    for (range, told) in asks().zip(&expected).skip(20) {
        assert!(
            told.starts_with("error") && told.contains("bad_argument"),
            "{range} {told}"
        );
    }
    for (more, stale) in hidden()
        .into_iter()
        .map(|more| (more, None))
        .chain([(hidden().remove(0), Some("Private/Secret.md"))])
    {
        let f = open(more, stale);
        for (asked, before) in asks().zip(&expected) {
            assert_eq!(
                *before,
                f.told(&scope, "find_passages", asked.clone()),
                "{asked}"
            );
        }
    }
    // A given page that changed since it was indexed: its new date is not known.
    let f = open(vec![], None);
    fs::write(f.path("Hub/Log.md"), "---\nid: log\n---\nNeedle changed\n").unwrap();
    for range in &ranges[..5] {
        let mut asked = range.clone();
        asked["query"] = "needle".into();
        let reply = f.ask(&scope, "find_passages", asked).unwrap();
        assert_eq!(reply["counts_complete"], false, "{reply}");
        assert!(reply["gaps"].to_string().contains("stale"), "{reply}");
    }
    // A cursor belongs to its range.
    let both = json!({"query": "needle", "limit": 1, "modified_after": "2023-11-01"});
    let cursor = plain.ask(&scope, "find_passages", both.clone()).unwrap()["next_cursor"].clone();
    assert!(cursor.is_string());
    for (from, ok) in [("2023-11-01", true), ("2023-11-02", false)] {
        let mut asked = both.clone();
        asked["cursor"] = cursor.clone();
        asked["modified_after"] = from.into();
        assert_eq!(
            plain.ask(&scope, "find_passages", asked).is_ok(),
            ok,
            "{from}"
        );
    }
}
