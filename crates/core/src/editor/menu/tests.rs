use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

macro_rules! fixture {
    ($file:literal) => {
        parse(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../spec/cases/editor/",
            $file,
            ".json"
        )))
    };
}

fn read(path: PathBuf) -> Value {
    parse(&std::fs::read_to_string(path).unwrap())
}

struct Labels {
    dictionary: Value,
    labels: Value,
}

impl Labels {
    fn new() -> Self {
        Labels {
            dictionary: parse(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../editor/src/app/i18n/golden.json"
            ))),
            labels: fixture!("menu-label-keys")["labels"].take(),
        }
    }

    fn text(&self, label: &Label) -> String {
        let text = self.dictionary[label.key]
            .as_str()
            .unwrap_or_else(|| panic!("missing {}", label.key));
        let text = match label.params.and_then(|params| params.colour) {
            Some(colour) => text.replace("{colour}", self.dictionary[colour].as_str().unwrap()),
            None => text.to_owned(),
        };
        assert_eq!(self.labels[&text]["key"], label.key);
        assert_eq!(
            self.labels[&text]["params"]["colour"],
            json!(label.params.and_then(|params| params.colour))
        );
        text
    }
}

fn shortcut(spec: &str) -> String {
    let mut keys = Vec::new();
    for key in spec.split('+') {
        let key = match key {
            "Mod" => "Ctrl",
            "Delete" => "Del",
            _ => key,
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys.join("+")
}

fn observed_entries(nodes: &[MenuNode], labels: &Labels, date: &Value) -> Vec<Value> {
    nodes.iter().map(|node| match node {
        MenuNode::Action { label, icon, shortcut: spec, checked, danger, disabled, .. } => {
            let mut rendered = json!({"label": labels.text(label), "icon": icon});
            if let Some(spec) = spec { rendered["shortcut"] = json!(shortcut(spec)); }
            if let Some(checked) = checked { rendered["checked"] = json!(checked); }
            if let Some(disabled) = disabled { rendered["disabled"] = json!(disabled); }
            if *danger { rendered["danger"] = json!(true); }
            rendered
        }
        MenuNode::Submenu { label, icon, submenu, .. } => json!({"label": labels.text(label), "icon": icon, "submenu": observed_entries(submenu, labels, date)}),
        MenuNode::Heading { label } => json!({"heading": labels.text(label)}),
        MenuNode::Separator => json!({"separator": true}),
        MenuNode::Footer { edited, counts } => {
            let words = if counts.words == 1 { "word" } else { "words" };
            let characters = if counts.characters == 1 { "character" } else { "characters" };
            let line = format!("{} {words}, {} {characters}", counts.words, counts.characters);
            if *edited { json!({"footer": ["Last edited", date, line]}) }
            else { json!({"footer": [line]}) }
        }
    }).collect()
}

fn check_block(labels: &Labels, case: &Value, tag: &str) -> Vec<MenuNode> {
    let mut facts = case["facts"].clone();
    facts["nodeType"] = facts.as_object_mut().unwrap().remove("type").unwrap();
    let footer = case["entries"].as_array().unwrap().last().unwrap()["footer"]
        .as_array()
        .unwrap();
    let edited = footer.len() > 1;
    // A container's textContent can concatenate its child blocks (e.g. "onetwo").
    // The count is a separate input to block_menu, so use the observed footer's counts.
    let line = footer.last().unwrap().as_str().unwrap();
    let (words, characters) = line.split_once(", ").unwrap();
    let number = |field: &str| field.split_once(' ').unwrap().0.parse::<u32>().unwrap();
    let counts = json!({"words": number(words), "characters": number(characters)});
    if let Some(expected) = case.get("counts") {
        assert_eq!(counts, *expected, "counts in {tag}");
    }
    facts["editedKnown"] = json!(edited);
    facts["counts"] = counts;
    let (surface, entries) = block_menu(&serde_json::from_value(facts).unwrap());
    if let Some(wanted) = case.get("label") {
        assert_eq!(labels.text(&surface.label), *wanted, "label in {tag}");
        assert_eq!(
            labels.text(&surface.search.unwrap()),
            case["search"],
            "search in {tag}"
        );
        assert_eq!(surface.placement, case["placement"], "placement in {tag}");
        assert_eq!(
            labels.text(&surface.no_results.unwrap()),
            "No results",
            "no results in {tag}"
        );
    }
    assert_eq!(
        json!(observed_entries(
            &entries,
            labels,
            footer.get(1).unwrap_or(&Value::Null)
        )),
        case["entries"],
        "{tag}"
    );
    entries
}

#[test]
fn menu_model() {
    let labels = Labels::new();
    let mut count = 0;
    let observed = std::env::var_os("A6_OBSERVED").map(PathBuf::from);
    if let Some(dir) = &observed {
        for (name, layouts) in read(dir.join("blockmenu_entries.json"))
            .as_object()
            .unwrap()
        {
            for (layout, case) in layouts.as_object().unwrap() {
                check_block(&labels, case, &format!("{name}/{layout}"));
                count += 1;
            }
        }
        for (name, expected) in read(dir.join("image_entries.json")).as_object().unwrap() {
            if name == "paragraph" || name == "table" {
                continue;
            }
            let node_type = if name.starts_with("figure") {
                "figure"
            } else {
                "image"
            };
            let align = match name.as_str() {
                "figureLeft" => Some("left"),
                "figureCenter" => Some("center"),
                "figureRight" => Some("right"),
                "figureBogus" => Some("bogus"),
                _ => None,
            };
            let facts: BlockFacts = serde_json::from_value(json!({
                "nodeType": node_type, "text": "", "align": align,
                "counts": {"words": 0, "characters": 0}, "editedKnown": false,
            }))
            .unwrap();
            let mut entries = Vec::new();
            // These observations are for the alignment/caption helper, not the copy/save actions.
            image_entries(&mut entries, &facts);
            assert_eq!(
                json!(observed_entries(&entries, &labels, &Value::Null)),
                *expected,
                "{name}"
            );
            count += 1;
        }
    } else {
        for (name, case) in fixture!("block-menu")["blocks"].as_object().unwrap() {
            check_block(&labels, case, name);
            count += 1;
        }
    }
    for (name, case) in fixture!("block-menu-facts").as_object().unwrap() {
        let entries = check_block(&labels, case, name);
        let linkable = entries
            .iter()
            .any(|node| matches!(node, MenuNode::Action { id, .. } if id == "copyLink"));
        assert_eq!(json!(linkable), case["linkable"], "link in {name}");
        count += 2;
    }
    for (name, case) in fixture!("table-grip")["entries"].as_object().unwrap() {
        let names: Vec<_> = name.split('/').collect();
        let (rows, columns) = match names[0] {
            "t3x3" => (3, 3),
            "t1x1" => (1, 1),
            "t2x1" => (2, 1),
            "t1x2" => (1, 2),
            "noHeader" => (2, 2),
            _ => unreachable!(),
        };
        let axis = if names[1] == "row" {
            Axis::Row
        } else {
            Axis::Column
        };
        let (surface, entries) =
            table_grip_menu(axis, names[2].parse().unwrap(), rows, columns, false);
        assert_eq!(labels.text(&surface.label), case["label"], "{name}");
        assert_eq!(surface.placement, case["placement"], "{name}");
        assert_eq!((surface.search, surface.no_results), (None, None));
        assert_eq!(
            json!(observed_entries(&entries, &labels, &Value::Null)),
            case["entries"],
            "{name}"
        );
        count += 1;
    }
    assert_eq!(count, if observed.is_some() { 261 } else { 152 });
    println!("menus: checked {count}, mismatches 0");
}

#[test]
fn empty_grips_and_header_toggle_have_explicit_states() {
    let (_, row) = table_grip_menu(Axis::Row, 0, 0, 0, false);
    let row = json!(row);
    assert_eq!(row[3]["disabled"], true);
    assert_eq!(row[4]["disabled"], true);
    assert_eq!(row[5]["disabled"], false);
    assert_eq!(row[7]["disabled"], true);
    let (_, column) = table_grip_menu(Axis::Column, 0, 2, 2, true);
    assert_eq!(json!(column)[7]["checked"], true);
}

#[test]
fn count_words_and_code_points_across_texts() {
    for (texts, words, characters) in [
        (&["한국어 문장 😀"][..], 3, 8),
        (&["한국어 문장 😀", "two words"], 5, 17),
        (&[""], 0, 0),
        (&["Hello brave new world"], 4, 21),
        (&[" "], 0, 1),
        (&["a\r\n\tb\u{3000}😀", "last", "one"], 5, 14),
        (&["a\u{0085}b", " \u{FEFF}"], 1, 5),
    ] {
        assert_eq!(
            block_counts(texts),
            Counts { words, characters },
            "{texts:?}"
        );
    }
}

#[test]
fn inline_tables_compare_labels_icons_shortcuts_and_selection_predicates() {
    let labels = Labels::new();
    let fixture = fixture!("inline-toolbar");
    for (name, mark, level) in [
        ("boldWord", "bold", 0),
        ("linkWord", "link", 0),
        ("codeMarkWord", "code", 0),
        ("colouredWord", "highlight", 0),
        ("heading2", "", 2),
        ("toggleSummaryH2", "", 2),
    ] {
        let expected = fixture["toolbars"][name]["items"].as_array().unwrap();
        assert_eq!(inline_toolbar().len(), expected.len());
        for (item, row) in inline_toolbar().iter().zip(expected) {
            match item {
                ToolbarItem::Divider { divider } => {
                    assert!(*divider);
                    assert_eq!(row["class"], "toolbar-divider");
                }
                ToolbarItem::Button {
                    id,
                    label,
                    icon,
                    shortcut: spec,
                    pressed,
                } => {
                    let text = labels.text(label);
                    assert_eq!(row["aria-label"], text, "{name}/{id}");
                    assert_eq!(row["icon"], format!("lucide-{icon}"));
                    assert_eq!(
                        row["title"],
                        spec.map_or_else(
                            || text.clone(),
                            |spec| format!("{text} ({})", shortcut(spec))
                        )
                    );
                    let state = match pressed {
                        Some(PressedWhen::Mark { mark: candidate }) => Some(*candidate == mark),
                        Some(PressedWhen::Heading { heading }) => Some(*heading == level),
                        None => None,
                    };
                    assert_eq!(
                        row["aria-pressed"],
                        json!(state.map(|state| if state { "true" } else { "false" })),
                        "{name}/{id}"
                    );
                }
            }
        }
    }
    let expected = fixture["linkMenu"]["linkCaret"]["children"]
        .as_array()
        .unwrap();
    assert_eq!(link_menu().len(), expected.len());
    for (item, row) in link_menu().iter().zip(expected) {
        match item {
            LinkMenuItem::Preview { id } => {
                assert_eq!(*id, "preview");
                assert_eq!(row["class"], "link-preview");
            }
            LinkMenuItem::Button { id, label, icon } => {
                assert_eq!(labels.text(label), row["aria-label"], "{id}");
                assert_eq!(row["icon"], format!("lucide-{icon}"));
            }
        }
    }
}

#[test]
fn a_task_list_menu_is_headed_by_its_kind() {
    let heading = |checklist: bool| {
        let facts: BlockFacts = serde_json::from_value(json!({
            "nodeType": "taskList", "text": "", "checklist": checklist,
            "counts": {"words": 0, "characters": 0}, "editedKnown": false,
        }))
        .unwrap();
        json!(block_menu(&facts).1)[0]["label"]["key"].clone()
    };
    assert_eq!(heading(false), "slash.items.task.title");
    assert_eq!(heading(true), "slash.items.checklist.title");
}
