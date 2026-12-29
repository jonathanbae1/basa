//! Metadata filters and editable search targets on a copy of `index-known`.

mod support;

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::UNIX_EPOCH;
use support::*;

trait SearchDoor: Door {
    fn search(&mut self, query: &str, args: Value) -> Reply;
    fn passages(&mut self, query: &str, args: Value) -> Reply;
    fn pages(&mut self, parent: Option<&str>) -> Reply;
}

fn run(cli: &mut Cli, command: &[&str], args: &Value) -> Reply {
    let mut command: Vec<_> = command.iter().map(ToString::to_string).collect();
    for (name, value) in args.as_object().unwrap() {
        command.push(format!("--{}", name.replace('_', "-")));
        command.push(
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned),
        );
    }
    cli.run(&command.iter().map(String::as_str).collect::<Vec<_>>())
}

impl SearchDoor for Cli {
    fn search(&mut self, query: &str, args: Value) -> Reply {
        run(self, &["search", query], &args)
    }

    fn passages(&mut self, query: &str, args: Value) -> Reply {
        run(self, &["page", "search-passages", query], &args)
    }

    fn pages(&mut self, parent: Option<&str>) -> Reply {
        match parent {
            Some(parent) => self.run(&["page", "list", "--parent", parent]),
            None => self.run(&["page", "list"]),
        }
    }
}

impl SearchDoor for McpClient {
    fn search(&mut self, query: &str, mut args: Value) -> Reply {
        args["query"] = json!(query);
        self.call("search_pages", args)
    }

    fn passages(&mut self, query: &str, mut args: Value) -> Reply {
        args["query"] = json!(query);
        self.call("find_passages", args)
    }

    fn pages(&mut self, parent: Option<&str>) -> Reply {
        self.call(
            "list_pages",
            parent.map_or_else(|| json!({}), |p| json!({ "parent": p })),
        )
    }
}

const DB: &str = "Atlas/Registry.md";
const START: &str = "2026-11-12T00:00:00Z";
const END: &str = "2026-11-13T00:00:00Z";
const READBACK: &str = "Readback.md";
const BLOCKS: &str = "---
id: readback
---
# Expedition

Before the second section.

# Expedition

Café latté with a view. ^coffee

- Start at home
- Keep the ridgetoken safe

^trail

| Object | Value |
| --- | --- |
| marker | gridtoken |

## Northbound ^headinghit

Leave this paragraph alone.
";

fn vault() -> TestVault {
    let vault = TestVault::from_dir("search-search", &fixture("vaults/index-known/input"));
    for (path, extra) in [
        ("Atlas.md", "\n\nA waypoint.\n"),
        ("Atlas/Field.md", "\n\nA waypoint. #maps/field\n"),
    ] {
        let existing = vault.read_text(path);
        vault.write(path, format!("{existing}{extra}").as_bytes());
    }
    vault.write(DB, b"---\nid: registry\nkind: database\ndatabase:\n  properties:\n    - {id: info, name: Info, type: text}\n  views: []\n---\nA waypoint registry.\n");
    for path in [
        "Atlas/Registry/A.md",
        "Atlas/Registry/B.md",
        "Atlas/Registry/C.md",
        "Atlas/Registry/A/Deep.md",
    ] {
        vault.write(path, b"---\ntags: [maps/route]\n---\nA waypoint.\n");
    }
    // This exact-title hit ranks above the filtered body-only hits. No matching body text.
    vault.write("Waypoint.md", b"A title-only search result.\n");
    vault.write(READBACK, BLOCKS.as_bytes());
    for (path, stamp) in [
        ("Atlas.md", "2026-11-11T23:59:59Z"),
        ("Atlas/Field.md", "2026-11-11T12:00:00Z"),
        (DB, "2026-11-12T01:00:00Z"),
        ("Atlas/Registry/A.md", START),
        ("Atlas/Registry/B.md", "2026-11-12T12:00:00Z"),
        ("Atlas/Registry/C.md", END),
        ("Atlas/Registry/A/Deep.md", "2026-11-12T13:00:00Z"),
        ("Waypoint.md", "2026-11-13T01:00:00Z"),
    ] {
        set_mtime(&vault.path(path), stamp);
    }
    vault
}

fn collect_pages(
    door: &mut dyn SearchDoor,
    parent: Option<&str>,
    out: &mut BTreeMap<String, (Value, Option<String>)>,
) {
    let reply = door.pages(parent);
    reply.expect_read();
    for page in reply.json["pages"].as_array().unwrap() {
        let id = page["id"].as_str().unwrap();
        out.insert(id.to_owned(), (page.clone(), parent.map(str::to_owned)));
        if page["subpage_count"].as_u64().unwrap() > 0 {
            collect_pages(door, Some(id), out);
        }
    }
}

fn paths(hits: &[Value]) -> BTreeSet<&str> {
    hits.iter().map(|h| h["path"].as_str().unwrap()).collect()
}

fn millis(stamp: &str) -> f64 {
    parse_utc(stamp)
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as f64
}

fn filters(door: &mut dyn SearchDoor) {
    let baseline = door.search("waypoint", json!({ "limit": 50 }));
    baseline.expect_read();
    let baseline = baseline.json["results"].as_array().unwrap();
    assert_eq!(baseline.len(), 8, "{baseline:?}");
    assert_eq!(baseline[0]["path"], "Waypoint.md");
    assert!(baseline[0]["title_match"].as_bool().unwrap());
    assert_eq!(baseline[0].get("best_block"), Some(&Value::Null));
    let mut listed = BTreeMap::new();
    collect_pages(door, None, &mut listed);
    let atlas = listed
        .iter()
        .find(|(_, (p, _))| p["path"] == "Atlas.md")
        .unwrap()
        .0;
    let tag = |p: &Value| {
        p["tags"].as_array().unwrap().iter().any(|s| {
            let tag = s.as_str().unwrap().to_ascii_lowercase();
            tag == "maps" || tag.starts_with("maps/")
        })
    };
    let subtree = |id: &str| {
        let mut entry = &listed[id];
        loop {
            if entry.0["id"] == atlas.as_str() {
                break true;
            }
            match entry.1.as_deref() {
                Some(parent) => entry = &listed[parent],
                None => break false,
            }
        }
    };
    let row = |id: &str| listed[id].1.as_deref() == Some("registry");
    let mtime = |p: &Value| p["modified_at"].as_f64().unwrap();
    let start = millis(START);
    let end = millis(END);
    for hit in baseline {
        let p = &listed[hit["id"].as_str().unwrap()].0;
        assert_eq!(hit["modified_at"], p["modified_at"], "{hit}");
    }
    for filters in [
        json!({"tag": "#MAPS"}),
        json!({"parent": atlas}),
        json!({"database": DB}),
        json!({"modified_after": "2026-11-11"}),
        json!({"modified_before": "2026-11-13"}),
        json!({"tag": "maps", "parent": "Atlas.md", "database": "registry", "modified_after": "2026-11-11", "modified_before": "2026-11-13"}),
    ] {
        let expected: Vec<_> = baseline
            .iter()
            .filter(|hit| {
                let id = hit["id"].as_str().unwrap();
                let page = &listed[id].0;
                (filters.get("tag").is_none() || tag(page))
                    && (filters.get("parent").is_none() || subtree(id))
                    && (filters.get("database").is_none() || row(id))
                    && (filters.get("modified_after").is_none() || mtime(page) >= start)
                    && (filters.get("modified_before").is_none() || mtime(page) < end)
            })
            .cloned()
            .collect();
        assert!(
            !expected.is_empty() && expected.len() < baseline.len(),
            "{filters}"
        );
        let reply = door.search("waypoint", filters.clone());
        reply.expect_read();
        let actual = reply.json["results"].as_array().unwrap();
        assert_eq!(
            paths(actual),
            paths(&expected),
            "{} {filters}",
            door.label()
        );
        if filters.get("modified_after").is_some() && filters.get("modified_before").is_some() {
            assert_eq!(
                paths(actual),
                BTreeSet::from(["Atlas/Registry/A.md", "Atlas/Registry/B.md"])
            );
            assert_eq!(
                actual
                    .iter()
                    .find(|hit| hit["path"] == "Atlas/Registry/A.md")
                    .unwrap()["modified_at"]
                    .as_f64(),
                Some(start)
            );
            let next_day = baseline
                .iter()
                .find(|hit| hit["path"] == "Atlas/Registry/C.md")
                .unwrap();
            assert_eq!(next_day["modified_at"].as_f64(), Some(end));
        }
    }
    let uncut = door.search("waypoint", json!({ "database": DB }));
    uncut.expect_read();
    let uncut = uncut.json["results"].as_array().unwrap();
    assert_eq!(uncut.len(), 3);
    let cut = door.search("waypoint", json!({ "database": DB, "limit": 2 }));
    cut.expect_read();
    assert_eq!(
        paths(cut.json["results"].as_array().unwrap()),
        paths(&uncut[..2])
    );

    door.search("waypoint", json!({ "parent": "Missing.md" }))
        .expect_error("not_found");
    door.search("waypoint", json!({ "database": "Atlas.md" }))
        .expect_error("invalid");
    for args in [
        json!({"modified_after": "2026-02-29"}),
        json!({"modified_before": "2026-11-13T00:00:00Z"}),
    ] {
        door.search("waypoint", args.clone())
            .expect_error("invalid");
        let refused = door.passages("waypoint", args);
        refused.expect_error("invalid");
        assert_eq!(refused.json["detail"]["reason"], "bad_argument");
    }

    // The pages that lie on a bound are in this workspace: both searches take the same ones.
    let (after, before) = ("2026-11-11", "2026-11-13");
    for days in [
        json!({ "modified_after": after }),
        json!({ "modified_before": before }),
        json!({ "modified_after": after, "modified_before": before }),
    ] {
        let mut asked = days.clone();
        asked["limit"] = json!(50);
        let pages = door.search("waypoint", asked.clone());
        let passages = door.passages("waypoint", asked);
        passages.expect_read();
        assert_eq!(passages.json["complete"], true);
        let found: BTreeSet<_> = passages.json["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["source"]["path"].as_str().unwrap())
            .collect();
        assert_eq!(
            found,
            paths(pages.json["results"].as_array().unwrap()),
            "{days}"
        );
    }
}

fn passage_ranking(door: &mut dyn SearchDoor) {
    let first = door.passages("waypoint", json!({"ranking": "relevance", "limit": 1}));
    first.expect_read();
    assert_eq!(first.json["items"][0]["source"]["path"], "Waypoint.md");
    let cursor = first.json["next_cursor"].as_str().unwrap();

    // Only the ranking changes. Silently dropping the option would accept this cursor.
    let switched = door.passages("waypoint", json!({"limit": 1, "cursor": cursor}));
    switched.expect_error("invalid");
    assert_eq!(switched.reason(), Some("cursor_stale"));

    let rest = door.passages(
        "waypoint",
        json!({"ranking": "relevance", "cursor": cursor, "limit": 50}),
    );
    rest.expect_read();
    let items = rest.json["items"].as_array().unwrap();
    assert_eq!(items.len(), 7);
    assert!(
        items
            .iter()
            .all(|item| item["source"]["path"] != "Waypoint.md")
    );
    door.passages("waypoint", json!({"ranking": "popular"}))
        .expect_error("invalid");
}

fn block_hits(door: &mut dyn SearchDoor, vault: &TestVault) {
    let read = door.door_read(READBACK, "blocks");
    read.expect_read();
    let blocks = read.json["blocks"].as_array().unwrap();
    let mut replace_target = Value::Null;
    for (query, text, kind, id) in [
        ("cafe latte", "Café latté", "paragraph", Some("coffee")),
        ("ridgetoken", "ridgetoken", "bulletList", Some("trail")),
        ("gridtoken", "gridtoken", "table", None),
        ("northbound", "Northbound", "heading", Some("headinghit")),
    ] {
        let reply = door.search(query, json!({}));
        reply.expect_read();
        let hits = reply.json["results"].as_array().unwrap();
        assert_eq!(paths(hits), BTreeSet::from([READBACK]), "{query}: {hits:?}");
        let best = &hits[0]["best_block"];
        let block = blocks
            .iter()
            .find(|b| b["address"] == best["address"])
            .unwrap();
        assert_eq!(block["type"], kind, "{query}: {best}");
        assert!(
            block["markdown"].as_str().unwrap().contains(text),
            "{block}"
        );
        assert!(best["snippet"].as_str().unwrap().contains(text), "{best}");
        assert_eq!(best.get("block_id").and_then(Value::as_str), id, "{best}");
        if kind == "paragraph" {
            assert_eq!(best["address"]["occurrence"], 1);
            replace_target = best["address"].clone();
        }
    }
    let revision = read.json["revision"].as_str().unwrap();
    let edited = door.door_edit_ops(
        READBACK,
        revision,
        &json!([replace_op(replace_target, "Hot chocolate with a view.")]),
    );
    edited.expect("applied", None);
    assert_eq!(
        vault.read_text(READBACK),
        BLOCKS.replace("Café latté with a view.", "Hot chocolate with a view.")
    );
}

#[test]
fn search_over_cli() {
    let vault = vault();
    let mut cli = vault.cli();
    filters(&mut cli);
    passage_ranking(&mut cli);
    block_hits(&mut cli, &vault);
}

#[test]
fn search_over_mcp() {
    let vault = vault();
    let mut mcp = vault.mcp("search-search");
    filters(&mut mcp);
    passage_ranking(&mut mcp);
    block_hits(&mut mcp, &vault);
}
