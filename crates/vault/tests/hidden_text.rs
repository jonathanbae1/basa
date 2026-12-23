//! Passages, outlines, the map and the Assistant's own row reader must not depend on pages the caller was not given.

use std::fs;
use std::time::{Duration, SystemTime};

use basa_vault::retrieval::access::Scope;
use basa_vault::retrieval::map::{self, Part, map};
use basa_vault::retrieval::passages::{OutlineRequest, SearchRequest, outline, search};
use basa_vault::retrieval::{PageRequest, Reader};
use basa_vault::session::{OpenOptions, PageRef, Vault};
use serde::Serialize;

const DB: &str = "---\nid: visits\nkind: database\ndatabase:\n  properties:\n    - {id: state, name: State, type: select, options: [{id: s1, name: Planned, color: green}]}\n    - {id: topics, name: Topics, type: multiSelect, options: []}\n  views: []\n---\n";

const GIVEN: [(&str, &str); 6] = [
    (
        "Visits/m1.md",
        "---\nid: m1\nState: VIP\nTopics: [Walk, Boat]\ntags: [Trip]\n---\n# Boat day\n\nSee [[m2]] and [[Elsewhere]]. #Shore\n\n- [ ] Pack the Boat\n",
    ),
    (
        "Visits/m2.md",
        "---\nid: m2\nState: Planned\nTopics: [Boat]\n---\nBack to [[m1]].\n",
    ),
    (
        "Visits/Resume note.md",
        "---\nid: m4\n---\n[[Visits/m2.md]] [[./m1.md]] [[m2.md]] [[Visits/m3]] [[Visits/Resume note.md]]\n",
    ),
    (
        "Visits/m5.md",
        "---\nid: m5\n---\n[a](Resume%20note.md) [b](m2.md) [c](/Visits/m3.md) [d](#/page/m1) [e](#/page/x9) ![[m3.md]] [[Visits/Resume note.md#Top|label]]\n",
    ),
    (
        "Visits/m6.md",
        "---\nid: m6\ntitle: Titled\naliases: [Nick]\n---\n[[Titled]] [[Nick]] [[visits/M2.md]] [[Visits/Résume note.md]] [[Gone.md]]\n",
    ),
    (
        "Visits/m3.md",
        "---\nid: m3\nState: Zeta\n---\nWalk home. #trip\n",
    ),
];

type Files = &'static [(&'static str, &'static str)];

const HIDDEN: [(&str, Files); 10] = [
    ("nothing", &[]),
    (
        "another case",
        &[(
            "Visits/a1.md",
            "---\nid: a1\nState: vip\nTopics: [bOAT, WALK]\ntags: [tRIP, sHORE]\n---\n# bOAT DAY\n\nSee [[m1]], [[m2]]. #sHORE\n\n- [ ] pACK\n",
        )],
    ),
    (
        "new values",
        &[(
            "Visits/a1.md",
            "---\nid: a1\nState: Secret\nTopics: [Secret]\n---\nSecret Boat [[m3]]\n",
        )],
    ),
    (
        "a page the link names",
        &[("Elsewhere.md", "---\nid: x1\ntitle: Elsewhere\n---\nBoat\n")],
    ),
    (
        "accents",
        &[
            ("Visits/Résumé note.md", "---\nid: a1\n---\nx\n"),
            ("Visits/Résume note.md", "---\nid: a2\n---\nx\n"),
        ],
    ),
    (
        "no extension",
        &[("Visits/m3.canvas", "{\"nodes\":[],\"edges\":[]}")],
    ),
    (
        "root and folder twins",
        &[
            ("m2.md", "---\nid: r2\n---\nx\n"),
            ("m3.md", "---\nid: r3\n---\nx\n"),
            ("Deep/Visits/m2.md", "---\nid: r4\n---\nx\n"),
            ("Visits/Visits/m3.md", "---\nid: r5\n---\nx\n"),
        ],
    ),
    (
        "title and alias",
        &[
            (
                "T.md",
                "---\nid: t1\ntitle: Titled\naliases: [Nick, m1]\n---\nx\n",
            ),
            ("Gone.md", "---\nid: x9\n---\n[[Titled]]\n"),
        ],
    ),
    (
        "hidden pages link here",
        &[(
            "L.md",
            "---\nid: l1\n---\n[[Visits/m2.md]] [x](#/page/m1) [[m3]]\n",
        )],
    ),
    (
        "a page of the same name",
        &[
            ("Other/m2.md", "---\nid: x2\n---\nBoat\n"),
            ("m1.md", "---\nid: x3\n---\nBoat\n"),
        ],
    ),
];

fn vault(hidden: Files) -> (tempfile::TempDir, Vault) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("vault");
    for (path, text) in [("Visits.md", DB)].iter().chain(&GIVEN).chain(hidden) {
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
    (root, vault)
}

fn answers(vault: &Vault) -> Vec<(String, String)> {
    let mut scope = Scope::default();
    scope.open("visits");
    for id in ["m1", "m2", "m3", "m4", "m5", "m6"] {
        scope.connect(id);
    }
    let view = scope.view(vault);
    let reader = Reader::new(&view);
    fn text<T: Serialize, E: std::fmt::Debug>(answer: Result<T, E>) -> String {
        answer.map_or_else(
            |e| format!("ERR {e:?}"),
            |a| serde_json::to_string(&a).unwrap(),
        )
    }
    let paging = || PageRequest::new(50, None).unwrap();
    let page = |id: &str| PageRef::Id(id.to_owned());
    let mut told = Vec::new();
    for id in ["visits", "m1", "m2", "m3", "m4", "m5", "m6"] {
        told.push((
            format!("outline {id}"),
            text(outline(
                &reader,
                &OutlineRequest {
                    page: page(id),
                    paging: paging(),
                },
            )),
        ));
        told.push((
            format!("assistant_fields {id}"),
            text(vault.assistant_fields(id)),
        ));
    }
    for query in [
        "boat",
        "BOAT",
        "walk",
        "vip",
        "secret",
        "#trip",
        "#shore",
        "elsewhere",
        "m1",
    ] {
        let request = SearchRequest {
            query: query.into(),
            within: Vec::new(),
            modified_from: None,
            modified_before: None,
            per_page: 5,
            now: 1.8e12,
            paging: paging(),
        };
        told.push((format!("search {query}"), text(search(&reader, &request))));
        told.push((
            format!("assistant_rows {query}"),
            text(vault.assistant_rows("visits", query, |id| view.permits(id))),
        ));
    }
    for target in [
        None,
        Some("visits"),
        Some("m1"),
        Some("m2"),
        Some("m3"),
        Some("m4"),
        Some("m5"),
        Some("m6"),
    ] {
        for part in [
            Part::Children,
            Part::Databases,
            Part::Meetings,
            Part::Tasks,
            Part::Recent,
            Part::Links,
            Part::Backlinks,
        ] {
            let request = map::Request {
                page: target.map(page),
                part,
                totals: part == Part::Children,
                paging: paging(),
            };
            told.push((
                format!("map {target:?} {part:?}"),
                text(map(&reader, &request)),
            ));
        }
    }
    told
}

#[test]
fn no_answer_depends_on_a_page_the_caller_was_not_given() {
    let (_root, plain) = vault(&[]);
    let expected = answers(&plain);
    for (what, told) in &expected {
        println!("ASKED {what}: {told}");
    }
    let mut wrong = 0;
    for (name, hidden) in HIDDEN {
        let (_root, vault) = vault(hidden);
        for ((what, before), (_, after)) in expected.iter().zip(answers(&vault)) {
            if *before != after {
                wrong += 1;
                println!("DIFF {name}: {what}\n  without: {before}\n  with:    {after}");
            }
        }
    }
    assert_eq!(wrong, 0);
}

/// Every link from one given page to another is a backlink of the other, and the other way around.
#[test]
fn links_and_backlinks_agree() {
    let (_root, vault) = vault(&[]);
    let told: std::collections::HashMap<_, _> = answers(&vault).into_iter().collect();
    let ids = ["visits", "m1", "m2", "m3", "m4", "m5", "m6"];
    let entries = |id: &str, part: &str| -> Vec<String> {
        let reply: serde_json::Value =
            serde_json::from_str(&told[&format!("map Some({id:?}) {part}")]).unwrap();
        let items = reply["entries"]["items"].as_array().unwrap();
        items
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect()
    };
    for from in ids {
        println!("LINKS {from}: {:?}", entries(from, "Links"));
        for to in ids {
            let link = entries(from, "Links").iter().any(|id| id == to);
            let back = entries(to, "Backlinks").iter().any(|id| id == from);
            assert_eq!(link, back, "{from} to {to}");
        }
    }
}
