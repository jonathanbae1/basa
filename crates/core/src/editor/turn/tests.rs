use serde_json::{Value, json};

use super::*;

#[test]
fn turn_targets_have_the_expected_order_and_payload() {
    let rows = [
        ("text", "Pilcrow", "paragraph", None),
        ("h1", "Heading1", "heading", Some(1)),
        ("h2", "Heading2", "heading", Some(2)),
        ("h3", "Heading3", "heading", Some(3)),
        ("h4", "Heading4", "heading", Some(4)),
        ("h5", "Heading5", "heading", Some(5)),
        ("h6", "Heading6", "heading", Some(6)),
        ("bullet", "List", "bulletList", None),
        ("ordered", "ListOrdered", "orderedList", None),
        ("task", "ListChecks", "taskList", None),
        ("checklist", "ListTodo", "checklist", None),
        ("toggle", "ChevronRight", "toggle", None),
        ("toggleH1", "ChevronRight", "toggle", Some(1)),
        ("toggleH2", "ChevronRight", "toggle", Some(2)),
        ("toggleH3", "ChevronRight", "toggle", Some(3)),
        ("toggleH4", "ChevronRight", "toggle", Some(4)),
        ("toggleH5", "ChevronRight", "toggle", Some(5)),
        ("toggleH6", "ChevronRight", "toggle", Some(6)),
        ("quote", "Quote", "blockquote", None),
        ("code", "CodeXml", "codeBlock", None),
    ];
    let expected: Vec<_> = rows.into_iter().map(|(id, icon, kind, level)| {
        let target = level.map_or_else(|| json!({"kind": kind}), |level| json!({"kind": kind, "level": level}));
        json!({"slashId": id, "icon": icon, "titleKey": format!("slash.items.{id}.title"), "target": target})
    }).collect();
    assert_eq!(json!(turn_targets()), json!(expected));
}

#[test]
fn touch_bar_accepts_only_valid_heading_levels_and_ignores_other_levels() {
    for level in 1..=6 {
        assert_eq!(
            json!(is_turn_target("heading", Some(level))),
            json!({"kind": "heading", "level": level})
        );
    }
    for level in [
        None,
        Some(-1),
        Some(0),
        Some(7),
        Some(i64::MIN),
        Some(i64::MAX),
    ] {
        assert_eq!(is_turn_target("heading", level), None);
    }
    for kind in [
        "paragraph",
        "toggle",
        "bulletList",
        "orderedList",
        "taskList",
        "checklist",
        "blockquote",
        "codeBlock",
    ] {
        for level in [None, Some(3), Some(-1)] {
            assert_eq!(json!(is_turn_target(kind, level)), json!({"kind": kind}));
        }
    }
    for unknown in ["callout", "Paragraph", "unknown", ""] {
        assert_eq!(is_turn_target(unknown, Some(2)), None);
    }
}

#[test]
fn block_kind_matches_the_observed_top_level_blocks_and_list_context() {
    let cases: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/cases/editor/current-kind.json"
    )))
    .unwrap();
    let facts: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/cases/editor/block-menu.json"
    )))
    .unwrap();
    for (name, row) in facts["blocks"].as_object().unwrap() {
        let kind = block_kind(
            row["facts"]["type"].as_str().unwrap(),
            None,
            row["facts"]["level"].as_i64(),
        );
        assert_eq!(json!(kind), cases[name]["kind"], "{name}");
    }
    for (node, list) in [
        ("listItem", "orderedList"),
        ("listItem", "bulletList"),
        ("taskItem", "taskList"),
        ("taskItem", "checklist"),
    ] {
        assert_eq!(
            json!(block_kind(node, Some(list), Some(4))),
            json!({"kind": list, "level": null})
        );
    }
    for node in [
        "tableRow",
        "tableHeader",
        "tableCell",
        "column",
        "detailsSummary",
        "detailsContent",
        "figcaption",
        "text",
    ] {
        assert_eq!(
            json!(block_kind(node, None, Some(5))),
            json!({"kind": node, "level": null})
        );
    }
    assert_eq!(
        json!(block_kind("details", None, Some(2))),
        json!({"kind": "toggle", "level": 2})
    );
    assert_eq!(
        json!(block_kind("details", None, None)),
        json!({"kind": "toggle", "level": null})
    );
}
