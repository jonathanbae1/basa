use serde::Deserialize;
use serde_json::{Value, json};

use super::*;

#[derive(Deserialize)]
struct Texts {
    titles: Vec<String>,
    keywords: Vec<String>,
}

fn texts() -> Texts {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/cases/editor/slash-texts.json"
    )))
    .unwrap()
}

fn catalog() -> Value {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/cases/editor/slash-items.json"
    )))
    .unwrap()
}

fn blank_hits() -> Vec<Value> {
    let catalog = catalog();
    let mut items = catalog["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item.get("blankOrder").is_some_and(|order| !order.is_null()))
        .collect::<Vec<_>>();
    items.sort_by_key(|item| item["blankOrder"].as_u64().unwrap());
    items
        .iter()
        .map(|item| json!({"id": item["id"], "section": item["section"]}))
        .collect()
}

#[test]
fn table_matches_the_contract() {
    let mut catalog = catalog();
    let expected = catalog["items"].as_array_mut().unwrap();
    for item in expected.iter_mut() {
        item.as_object_mut().unwrap().remove("blankOrder");
    }
    assert_eq!(json!(slash_items()), json!(expected));
    for section in [
        SlashSection::Basic,
        SlashSection::Media,
        SlashSection::Layout,
        SlashSection::PagesAndData,
        SlashSection::MathsAndDiagrams,
        SlashSection::Visual,
    ] {
        let observed = catalog["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == json!(section))
            .unwrap();
        assert_eq!(observed["titleKey"], section.key());
    }
}

fn ids(hits: &[SlashHit]) -> Vec<&'static str> {
    hits.iter().map(|hit| hit.id).collect()
}

#[test]
fn slash_model() {
    let model: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/cases/editor/slash-filter-cases.json"
    )))
    .unwrap();
    let texts = texts();
    let titles: Vec<_> = texts.titles.iter().map(String::as_str).collect();
    let keywords: Vec<_> = texts.keywords.iter().map(String::as_str).collect();
    let search = |query| slash_search(query, &titles, &keywords).unwrap();
    let cases = model["cases"].as_array().unwrap();
    let mut count = 0;
    for row in cases {
        let query = row[0].as_str().unwrap();
        assert_eq!(json!(ids(&search(query))), row[1], "query {query:?}");
        count += 1;
    }
    let blank = blank_hits();
    assert_eq!(
        json!(ids(&search(""))),
        json!(blank.iter().map(|item| &item["id"]).collect::<Vec<_>>())
    );
    count += 1;
    for query in ["", " ", "\u{00A0}", "\u{FEFF}"] {
        assert_eq!(json!(search(query)), json!(blank));
        count += 1;
    }
    let mut longer_titles = titles.clone();
    longer_titles.push("x");
    let mut longer_keywords = keywords.clone();
    longer_keywords.push("x");
    for (t, k) in [
        (&titles[..40], &keywords[..]),
        (&titles, &longer_keywords),
        (&[][..], &[][..]),
        (&longer_titles, &longer_keywords),
    ] {
        for query in ["", "heading"] {
            assert_eq!(
                slash_search(query, t, k).unwrap_err().to_string(),
                format!(
                    "slashSearch: titles has {} entries and keywords has {}; expected 59",
                    t.len(),
                    k.len()
                )
            );
            count += 1;
        }
    }
    let mut accented = titles.clone();
    accented[0] = "Téxt";
    assert_eq!(
        ids(&slash_search("text", &accented, &keywords).unwrap()),
        ["button", "text"]
    );
    let mut shorter = keywords.clone();
    shorter[slash_items()
        .iter()
        .position(|item| item.id == "h4")
        .unwrap()] = "h4";
    assert_eq!(
        ids(&slash_search("subheading", &titles, &shorter).unwrap()),
        ["h5", "h6"]
    );
    assert_eq!(ids(&search("subtitle")), ["h2"]);
    count += 3;
    assert_eq!(count, 2742);
    println!("slash: checked {count}, mismatches 0");

    assert!(slash_search("", &longer_titles, &keywords).is_err());
    assert!(slash_search("", &titles, &keywords[..39]).is_err());
    assert_eq!(
        ids(&search("embed  a")),
        ["htmlEmbed", "inlineDatabase", "linkedView", "embed"]
    );
    assert_eq!(search("embed a")[0].id, "embed");
    assert!(search("h2").iter().all(|hit| hit.section.is_none()));
}

#[test]
fn whitespace_and_fold() {
    let texts = texts();
    let titles: Vec<_> = texts.titles.iter().map(String::as_str).collect();
    let keywords: Vec<_> = texts.keywords.iter().map(String::as_str).collect();
    let hit_ids = |q: &str| ids(&slash_search(q, &titles, &keywords).unwrap());
    let whitespace = "\t\n\x0b\x0c\r \u{A0}\u{1680}\u{2000}\u{2001}\u{2002}\u{2003}\u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";
    for c in whitespace.chars() {
        assert_eq!(
            hit_ids(&format!("toggle{c}heading")),
            [
                "toggleH1", "toggleH2", "toggleH3", "toggleH4", "toggleH5", "toggleH6"
            ],
            "{c:?}"
        );
        assert_eq!(hit_ids(&c.to_string()).len(), 47, "{c:?}");
    }
    for c in ['\u{85}', '\u{180E}', '\u{200B}'] {
        assert!(hit_ids(&format!("toggle{c}heading")).is_empty());
        assert!(hit_ids(&c.to_string()).is_empty());
    }
    for query in [
        "héading",
        "he\u{301}ading",
        "he\u{300}\u{301}ading",
        "hea\u{307}ding",
    ] {
        assert_eq!(hit_ids(query), hit_ids("heading"));
    }
    for query in [
        "ｈead",
        "he\u{20D0}ading",
        "he\u{0483}ading",
        "he\u{1AB0}ading",
        "ınline",
        "ß",
        "ẞ",
        "straße",
    ] {
        assert!(hit_ids(query).is_empty(), "{query:?}");
    }
    assert_eq!(hit_ids("İnline"), ["inlineMath", "inlineDatabase"]);
    assert_eq!(hit_ids("K"), hit_ids("k"));
}

#[test]
fn visual_samples_are_valid_canonical_rich_blocks() {
    for (id, expected_kind) in [
        ("chart", Some("bar")),
        ("stats", None),
        ("timeline", None),
        ("compare", None),
        ("chartColumn", Some("column")),
        ("chartLine", Some("line")),
        ("chartArea", Some("area")),
        ("chartPie", Some("pie")),
        ("chartDonut", Some("donut")),
        ("chartRadar", Some("radar")),
        ("chartPolar", Some("polar")),
        ("chartScatter", Some("scatter")),
        ("chartBubble", Some("bubble")),
        ("chartHeatmap", Some("heatmap")),
        ("chartCalendar", Some("calendar")),
        ("chartCloud", Some("cloud")),
    ] {
        let item = slash_items().iter().find(|item| item.id == id).unwrap();
        let SlashAction::InsertBlock {
            node: InsertNode::CodeBlock { attrs, text },
            select: InsertSelect::After,
        } = item.action
        else {
            panic!("{id} does not insert a code block");
        };
        let kind = if expected_kind.is_some() {
            "chart"
        } else {
            attrs.language
        };
        assert_eq!(attrs.language, kind, "{id}");
        let block = crate::rich_blocks::parse(kind, text, "", "")
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(block["kind"], kind, "{id}");
        if let Some(chart_type) = expected_kind {
            assert_eq!(block["type"], chart_type, "{id}");
        }
        assert_eq!(
            crate::rich_blocks::canonical(&block).unwrap(),
            text,
            "{id} sample is not canonical"
        );
    }
    let item = slash_items()
        .iter()
        .find(|item| item.id == "status")
        .unwrap();
    let SlashAction::InsertBlock {
        node: InsertNode::Callout { attrs, text },
        select: InsertSelect::After,
    } = item.action
    else {
        panic!("status does not insert a callout");
    };
    assert_eq!(attrs.kind, "status");
    assert_eq!(
        crate::rich_blocks::parse("status", text, attrs.meta, attrs.title).unwrap(),
        json!({
            "kind": "status",
            "state": "on track",
            "owner": "Me",
            "due": "2026-12-31",
            "title": "Project",
            "fields": [{"label": "Next step", "value": "Write the brief"}],
        })
    );
}

#[test]
fn todo_and_checklist_are_found_by_their_own_names() {
    let texts = texts();
    let titles: Vec<_> = texts.titles.iter().map(String::as_str).collect();
    let keywords: Vec<_> = texts.keywords.iter().map(String::as_str).collect();
    let hit_ids = |q: &str| ids(&slash_search(q, &titles, &keywords).unwrap());
    assert_eq!(hit_ids("checklist"), ["checklist"]);
    assert_eq!(hit_ids("todo"), ["task"]);
    assert_eq!(hit_ids("to-do"), ["task"]);
    assert_eq!(hit_ids("check"), ["checklist", "task"]);
    let turns = |id: &str| {
        slash_items()
            .iter()
            .find(|item| item.id == id)
            .map(|item| json!(item.action))
    };
    assert_eq!(
        turns("task"),
        Some(json!({"kind": "turn", "target": {"kind": "taskList"}}))
    );
    assert_eq!(
        turns("checklist"),
        Some(json!({"kind": "turn", "target": {"kind": "checklist"}}))
    );
}
