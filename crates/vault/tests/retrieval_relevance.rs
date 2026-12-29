//! `find_passages` with `ranking: "relevance"`: what it finds in other scripts, how it orders, and that neither the
//! ranking nor the local index behind it shows a caller anything it may not read.

use std::fs;
use std::time::{Duration, SystemTime};

use basa_vault::retrieval::Reader;
use basa_vault::retrieval::access::Scope;
use basa_vault::retrieval::call::{Clock, call};
use basa_vault::session::{OpenOptions, Vault};
use serde_json::{Value, json};

struct Fixture {
    root: tempfile::TempDir,
    vault: Vault,
}

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Self {
        let root = tempfile::tempdir().unwrap();
        for (path, text) in files {
            write(&root, path, text);
        }
        let vault = open(&root);
        Self { root, vault }
    }

    fn write(&mut self, path: &str, text: &str) {
        write(&self.root, path, text);
        self.vault.refresh(&[], &[]);
    }

    fn reopen(&mut self) {
        self.vault = open(&self.root);
    }

    fn ask(&self, scope: &Scope, arguments: Value) -> Result<Value, Value> {
        let view = scope.view(&self.vault);
        let clock = Clock {
            today: "2023-11-20".into(),
            now: 1_700_438_400_000.0,
        };
        let Value::Object(mut arguments) = arguments else {
            panic!("arguments are an object");
        };
        arguments
            .entry("ranking")
            .or_insert_with(|| "relevance".into());
        call(&Reader::new(&view), "find_passages", arguments, &clock)
            .map_err(|error| json!({"reason": error.reason}))
    }

    /// The ids of the pages found, best first.
    fn found(&self, scope: &Scope, arguments: Value) -> Vec<String> {
        let reply = self.ask(scope, arguments).unwrap();
        reply["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| hit["source"]["id"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn write(root: &tempfile::TempDir, path: &str, text: &str) {
    let file = root.path().join("vault").join(path);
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

fn open(root: &tempfile::TempDir) -> Vault {
    let options = OpenOptions {
        state_root: Some(root.path().join("state")),
    };
    Vault::open(&root.path().join("vault"), options).unwrap()
}

fn page(id: &str, body: &str) -> String {
    format!("---\nid: {id}\n---\n{body}\n")
}

/// Decomposed Hangul and a decomposed accent, as a file written on a Mac has them.
const DECOMPOSED: &str =
    "\u{110b}\u{1168}\u{1109}\u{1161}\u{11ab}\u{110b}\u{1173}\u{11ab} Cafe\u{301}";

#[test]
fn other_scripts_and_mixed_identifiers_find_the_original_block() {
    let minutes = page(
        "minutes",
        &format!("First block.\n\n{DECOMPOSED} build v0.3.2-rc1"),
    );
    let other = page("other", "회의 기록만 있다.");
    let f = Fixture::new(&[("Minutes.md", &minutes), ("Other.md", &other)]);
    let scope = Scope::agent();
    for query in [
        "예산",
        "예산은",
        "cafe",
        "CAFÉ",
        "v0.3.2",
        "0.3.2-RC1",
        "산",
    ] {
        let reply = f.ask(&scope, json!({"query": query})).unwrap();
        let hit = &reply["items"][0];
        assert_eq!(hit["source"]["id"], "minutes", "{query} {reply}");
        let text = hit["passages"][0]["text"].as_str().unwrap();
        assert!(text.starts_with(DECOMPOSED), "{query} {text}");
    }
    // pairs of a long term find a compound written apart, after the term itself
    assert_eq!(f.found(&scope, json!({"query": "회의기록"})), ["other"]);
    assert!(f.found(&scope, json!({"query": "예산 -cafe"})).is_empty());
    assert!(
        f.found(&scope, json!({"query": "\"build cafe\""}))
            .is_empty()
    );
    assert_eq!(
        f.ask(&scope, json!({"query": "x", "ranking": "other"})),
        Err(json!({"reason": "bad_argument"}))
    );
}

#[test]
fn a_rare_block_beats_repetition_and_equal_pages_keep_one_order() {
    let boiler = page(
        "boiler",
        "meeting meeting meeting\n\nmeeting meeting\n\nzebra",
    );
    let target = page("target", "Nothing here.\n\nThe zebra and the meeting.");
    let twin = |id| page(id, "plain words");
    let f = Fixture::new(&[
        ("Boiler.md", &boiler),
        ("Target.md", &target),
        ("B.md", &twin("twin-b")),
        ("A.md", &twin("twin-a")),
    ]);
    let scope = Scope::agent();
    let reply = f
        .ask(&scope, json!({"query": "zebra meeting", "per_page": 1}))
        .unwrap();
    // one block with both words beats a page that repeats one of them
    assert_eq!(reply["items"][0]["source"]["id"], "target", "{reply}");
    // and on that page the rare word's block is quoted before the repeated one
    assert_eq!(reply["items"][1]["passages"][0]["text"], "zebra", "{reply}");
    assert_eq!(
        f.found(&scope, json!({"query": "plain"})),
        ["twin-a", "twin-b"]
    );
}

#[test]
fn a_visible_link_breaks_a_tie_and_nothing_hidden_changes_a_reply() {
    let visible = [
        ("Area.md", page("area", "See [[Two]].")),
        ("Area/One.md", page("one", "needle")),
        ("Area/Two.md", page("two", "needle")),
    ];
    let hidden = [
        ("Secret.md", page("secret", "[[One]] needle needle needle")),
        ("Secret/One.md", page("copy", "[[One]] needle")),
    ];
    let files = |extra: &[(&'static str, String)]| {
        let all: Vec<_> = visible
            .iter()
            .chain(extra)
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        Fixture::new(&all)
    };
    let mut scope = Scope::default();
    scope.connect("area");
    let query = json!({"query": "needle", "within": ["area"], "limit": 1});

    let alone = files(&[]).ask(&scope, query.clone()).unwrap();
    assert_eq!(alone["items"][0]["source"]["id"], "two", "{alone}");
    let beside = files(&hidden);
    // hidden pages' words are in the index of this vault too
    assert_eq!(
        beside
            .found(&Scope::agent(), json!({"query": "needle"}))
            .len(),
        4
    );
    assert_eq!(beside.ask(&scope, query).unwrap(), alone);
}

#[test]
fn only_current_content_and_place_answer_from_a_warm_or_persisted_index() {
    let mut f = Fixture::new(&[
        ("Area.md", &page("area", "Area")),
        ("Area/Note.md", &page("note", "old zebra")),
        ("Else.md", &page("else", "Else")),
        ("Else/Keep.md", &page("keep", "old zebra")),
    ]);
    let scope = Scope::agent();
    let query = json!({"query": "zebra", "within": ["area"]});
    assert_eq!(f.found(&scope, query.clone()), ["note"]);
    let cursor = f
        .ask(&scope, json!({"query": "zebra", "limit": 1}))
        .unwrap()["next_cursor"]
        .clone();

    // edited elsewhere, not yet refreshed: left out and said so
    write(&f.root, "Area/Note.md", &page("note", "new zebra"));
    let stale = f.ask(&scope, query.clone()).unwrap();
    assert_eq!(stale["items"], json!([]));
    assert_eq!(stale["gaps"][0]["reason"], "stale", "{stale}");

    f.vault.refresh(&[], &[]);
    let reply = f.ask(&scope, query.clone()).unwrap();
    assert_eq!(reply["items"][0]["passages"][0]["text"], "new zebra");
    assert_eq!(
        f.ask(
            &scope,
            json!({"query": "zebra", "limit": 1, "cursor": cursor})
        ),
        Err(json!({"reason": "cursor_stale"}))
    );

    fs::rename(
        f.root.path().join("vault/Area/Note.md"),
        f.root.path().join("vault/Else/Note.md"),
    )
    .unwrap();
    f.write("Else/Keep.md", &page("keep", "[[Note]] zebra"));
    assert!(f.found(&scope, query).is_empty());

    let warm = f.ask(&scope, json!({"query": "zebra"})).unwrap();
    f.reopen();
    assert_eq!(f.ask(&scope, json!({"query": "zebra"})).unwrap(), warm);
    f.vault.clear_search_index().unwrap();
    assert_eq!(f.ask(&scope, json!({"query": "zebra"})).unwrap(), warm);

    // a vault that cannot be scanned may have changes the index misses
    let (vault, away) = (f.root.path().join("vault"), f.root.path().join("away"));
    fs::rename(&vault, &away).unwrap();
    f.vault.refresh(&[], &[]);
    assert_eq!(
        f.ask(&scope, json!({"query": "zebra"})),
        Err(json!({"reason": "workspace_not_scanned"}))
    );
    fs::rename(&away, &vault).unwrap();
    f.vault.refresh(&[], &[]);
    assert_eq!(f.ask(&scope, json!({"query": "zebra"})).unwrap(), warm);
}
