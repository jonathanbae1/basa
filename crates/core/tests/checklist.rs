//! Checklists (`+ [ ]`) beside to-do lists, and the reminder time of a due marker (FORMAT TASK-1 to TASK-8).

use basa_core::{
    envelope::{LIMITS, parse_page},
    markdown::{Limits, NoNamer, NoResolver, parse, serialize, writeback::write_back},
    model::{DocNode, PageMeta, WorkspaceState},
    tasks::{collect_tasks, set_task_checked_in_bytes, split_due, tasks_in_doc},
};

fn doc(markdown: &str) -> DocNode {
    parse(
        markdown,
        &NoResolver,
        Limits {
            max_input_bytes: 100_000,
        },
    )
    .unwrap()
}

/// The Markdown of the tree, without the final line break.
fn written(tree: &DocNode) -> String {
    let text = serialize(tree, &NoNamer);
    text.strip_suffix('\n').unwrap_or(&text).to_owned()
}

fn is_checklist(list: &DocNode) -> bool {
    list.attr("checklist").and_then(serde_json::Value::as_bool) == Some(true)
}

/// `(kind, is a checklist)` of the top-level blocks.
fn blocks(doc: &DocNode) -> Vec<(&str, bool)> {
    doc.children()
        .iter()
        .map(|block| (block.kind.as_str(), is_checklist(block)))
        .collect()
}

#[test]
fn checklist_items_of_every_state_round_trip() {
    let markdown = "+ [ ] Socks\n+ [x] Passport\n+ [/] Charger";
    let tree = doc(markdown);
    assert_eq!(blocks(&tree), [("taskList", true)]);
    let items = tree.children()[0].children();
    assert_eq!(items.len(), 3);
    assert_eq!(items[2].attr("state").and_then(|v| v.as_str()), Some("/"));
    assert_eq!(written(&tree), markdown);
}

#[test]
fn dash_and_star_lists_stay_to_dos_and_serialize_as_before() {
    let tree = doc("- [ ] One\n- [x] Two\n\n* [ ] Three");
    assert_eq!(blocks(&tree), [("taskList", false), ("taskList", false)]);
    assert!(
        tree.children()[0].attrs.is_none(),
        "no checklist attribute on a to-do list"
    );
    assert_eq!(written(&tree), "- [ ] One\n- [x] Two\n\n- [ ] Three");
}

#[test]
fn a_checklist_nested_in_a_to_do_and_the_reverse_round_trip() {
    let checklist_in_todo = "- [ ] Trip\n  + [ ] Socks\n  + [ ] Passport";
    let tree = doc(checklist_in_todo);
    assert_eq!(blocks(&tree), [("taskList", false)]);
    let nested = &tree.children()[0].children()[0].children()[1];
    assert_eq!(
        (nested.kind.as_str(), is_checklist(nested)),
        ("taskList", true)
    );
    assert_eq!(written(&tree), checklist_in_todo);

    let todo_in_checklist = "+ [ ] Packing\n  - [ ] Call the airline";
    let tree = doc(todo_in_checklist);
    assert_eq!(blocks(&tree), [("taskList", true)]);
    let nested = &tree.children()[0].children()[0].children()[1];
    assert_eq!(
        (nested.kind.as_str(), is_checklist(nested)),
        ("taskList", false)
    );
    assert_eq!(written(&tree), todo_in_checklist);
    // each list decides for itself: the to-do under a checklist item is a task, indexed after its parent
    let listed: Vec<_> = tasks_in_doc("p", &tree)
        .into_iter()
        .map(|t| (t.index, t.text))
        .collect();
    assert_eq!(listed, [(1, "Call the airline".to_owned())]);
}

#[test]
fn a_to_do_list_directly_followed_by_a_checklist_is_two_lists() {
    let tree = doc("- [ ] Pay rent\n+ [ ] Socks");
    assert_eq!(blocks(&tree), [("taskList", false), ("taskList", true)]);
    let written = written(&tree);
    assert_eq!(written, "- [ ] Pay rent\n\n+ [ ] Socks");
    assert_eq!(blocks(&doc(&written)), blocks(&tree));
}

#[test]
fn ordinary_items_of_a_plus_list_split_off_as_dash_bullets() {
    let tree = doc("+ [ ] Socks\n+ plain\n+ [ ] Passport");
    assert_eq!(
        blocks(&tree),
        [
            ("taskList", true),
            ("bulletList", false),
            ("taskList", true)
        ]
    );
    let written = written(&tree);
    assert_eq!(written, "+ [ ] Socks\n\n- plain\n\n+ [ ] Passport");
    assert_eq!(blocks(&doc(&written)), blocks(&tree));
}

#[test]
fn a_checklist_in_a_table_cell_round_trips_as_html() {
    let markdown = "| A | B |\n| --- | --- |\n| <ul data-type=\"taskList\" data-checklist=\"true\"><li data-checked=\"true\">Socks</li></ul> | <ul data-type=\"taskList\"><li data-checked=\"false\">Call</li></ul> |";
    let tree = doc(markdown);
    let cells = &tree.children()[0].children()[1].children();
    let list_of = |cell: &DocNode| {
        cell.children()
            .iter()
            .find(|n| n.kind == "taskList")
            .map(is_checklist)
    };
    assert_eq!(list_of(&cells[0]), Some(true));
    assert_eq!(list_of(&cells[1]), Some(false));
    assert_eq!(written(&tree), markdown);
}

#[test]
fn making_a_to_do_list_a_checklist_writes_plus_and_keeps_the_rest_of_the_bytes() {
    let bytes = b"Intro\n\n- [ ] Socks\n\nOutro\n";
    let base = parse_page(bytes, &NoResolver, LIMITS);
    let mut new = base.doc.clone().unwrap();
    new.content.as_mut().unwrap()[1]
        .attrs
        .get_or_insert_with(Default::default)
        .insert("checklist".into(), true.into());
    assert_eq!(
        write_back(bytes, &base, &new, &NoNamer, &NoResolver).unwrap(),
        b"Intro\n\n+ [ ] Socks\n\nOutro\n"
    );
}

fn split(text: &str) -> (String, Option<String>, Option<String>) {
    let s = split_due(text);
    (s.text, s.due, s.remind_at)
}

fn due(rest: &str, date: &str, time: Option<&str>) -> (String, Option<String>, Option<String>) {
    (rest.into(), Some(date.into()), time.map(Into::into))
}

#[test]
fn a_time_after_the_date_is_cut_with_the_marker_and_the_date() {
    assert_eq!(
        split("Send invoice 📅 2026-12-15 09:00"),
        due("Send invoice", "2026-12-15", Some("09:00"))
    );
    assert_eq!(
        split("Pay rent 📅 2026-12-15 09:00 today"),
        due("Pay rent today", "2026-12-15", Some("09:00"))
    );
    assert_eq!(
        split("A 📅\u{fe0f}2026-12-15\t23:59 b"),
        due("A b", "2026-12-15", Some("23:59"))
    );
    assert_eq!(
        split("📅 2026-12-15 00:00"),
        due("", "2026-12-15", Some("00:00"))
    );
}

#[test]
fn a_malformed_time_leaves_the_date_alone_and_the_time_as_text() {
    for (text, rest) in [
        ("Call 📅 2026-12-15 9:00", "Call 9:00"),
        ("Call 📅 2026-12-15 25:00", "Call 25:00"),
        ("Call 📅 2026-12-15 09:60", "Call 09:60"),
        ("Call 📅 2026-12-15 09:00x", "Call 09:00x"),
        ("Call 📅 2026-12-15 09:000", "Call 09:000"),
        ("Call 📅 2026-12-15 09-00", "Call 09-00"),
    ] {
        assert_eq!(split(text), due(rest, "2026-12-15", None), "{text}");
    }
}

#[test]
fn the_last_valid_marker_supplies_the_date_and_only_its_own_time() {
    assert_eq!(
        split("A 📅 2026-12-10 08:00 B 📅 2026-12-15 17:30"),
        due("A 📅 2026-12-10 08:00 B", "2026-12-15", Some("17:30"))
    );
    assert_eq!(
        split("A 📅 2026-12-10 08:00 B 📅 2026-12-15 C"),
        due("A 📅 2026-12-10 08:00 B C", "2026-12-15", None)
    );
    // an invalid last date is text, so the earlier marker and its time are selected
    assert_eq!(
        split("A 📅 2026-12-10 08:00 B 📅 2026-02-31 09:00"),
        due("A B 📅 2026-02-31 09:00", "2026-12-10", Some("08:00"))
    );
}

fn page(id: &str) -> PageMeta {
    let mut page = PageMeta::new(id.into(), None, format!("{id}.md"));
    page.title = id.into();
    page
}

const MIXED: &str =
    "- [ ] First 📅 2026-12-15 09:00\n\n+ [ ] Socks 📅 2026-12-16\n+ [x] Passport\n\n- [ ] Last";

#[test]
fn checklist_items_are_not_tasks_and_later_indexes_do_not_move() {
    let tree = doc(MIXED);
    let listed: Vec<_> = tasks_in_doc("p", &tree)
        .into_iter()
        .map(|t| (t.index, t.text, t.due, t.remind_at))
        .collect();
    assert_eq!(
        listed,
        [
            (
                0,
                "First".to_owned(),
                Some("2026-12-15".to_owned()),
                Some("09:00".to_owned())
            ),
            (3, "Last".to_owned(), None, None),
        ]
    );

    let state = WorkspaceState {
        pages: [("p".to_owned(), page("p"))].into(),
        docs: [("p".to_owned(), tree)].into(),
    };
    let collected: Vec<_> = collect_tasks(&state)
        .into_iter()
        .map(|t| (t.index, t.text))
        .collect();
    assert_eq!(collected, [(0, "First".to_owned()), (3, "Last".to_owned())]);
}

#[test]
fn set_checked_by_the_listed_index_ticks_the_right_box() {
    let ticked = set_task_checked_in_bytes(MIXED.as_bytes(), 3, true)
        .unwrap()
        .unwrap();
    assert_eq!(
        String::from_utf8(ticked).unwrap(),
        MIXED.replace("- [ ] Last", "- [x] Last")
    );
}
