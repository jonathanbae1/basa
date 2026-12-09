mod support;
use basa_core::{report::Report, tree::children_of};
use serde_json::json;
use std::{
    fs,
    time::{Duration, UNIX_EPOCH},
};
#[test]
fn id_older_layout_ids_order_and_no_vault_writes_but_the_folder_rename() {
    let temp = support::Temp::new("older-layout");
    let before = support::files(&temp.root);
    assert_eq!(
        support::hashes(&temp.root),
        support::expected("older-layout", "hashes.json"),
        "fixture hashes differ"
    );
    let vault = temp.open();
    let state = &vault.index().state;
    for p in support::expected("older-layout", "pages.json")
        .as_array()
        .unwrap()
    {
        let found = state
            .pages
            .values()
            .find(|m| m.path == p["path"].as_str().unwrap())
            .unwrap();
        assert_eq!(
            found.id,
            p["id"].as_str().unwrap(),
            "id differs for {}",
            found.path
        );
    }
    for (parent, expected) in support::expected("older-layout", "order.json")
        .as_object()
        .unwrap()
    {
        let id = if parent.is_empty() {
            None
        } else {
            Some(
                state
                    .pages
                    .values()
                    .find(|p| p.path == *parent)
                    .unwrap()
                    .id
                    .as_str(),
            )
        };
        let actual: Vec<_> = children_of(&state.pages, id, false)
            .iter()
            .map(|p| p.path.clone())
            .collect();
        assert_eq!(
            json!(actual),
            *expected,
            "sibling order differs for {parent}"
        );
    }
    // The one write of an open: the older folder becomes `.basa`, its files unchanged.
    let older = format!("{}/", basa_core::legacy_layout::FOLDER);
    let renamed: std::collections::BTreeMap<_, _> = before
        .into_iter()
        .map(|(path, bytes)| match path.strip_prefix(&older) {
            Some(rest) => (format!(".basa/{rest}"), bytes),
            None => (path, bytes),
        })
        .collect();
    assert_eq!(
        support::files(&temp.root),
        renamed,
        "opening changed or added vault files"
    );
    let pages = state.pages.clone();
    drop(vault);
    assert_eq!(
        temp.open().index().state.pages,
        pages,
        "a second open read another tree"
    );
    assert_eq!(support::files(&temp.root), renamed, "a second open wrote");
}
#[test]
fn dup_duplicate_id_reports_new_copy_id_without_writes() {
    let temp = support::Temp::new("duplicate-id");
    let expected = support::expected("duplicate-id", "duplicates.json");
    for (path, timestamp) in expected["mtimes"].as_object().unwrap() {
        let seconds = match timestamp.as_str().unwrap() {
            "2026-01-01T00:00:00Z" => 1_767_225_600,
            "2026-02-01T00:00:00Z" => 1_769_904_000,
            other => panic!("unexpected fixture mtime {other}"),
        };
        let file = fs::OpenOptions::new()
            .write(true)
            .open(temp.root.join(path))
            .unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }
    let before = support::files(&temp.root);
    assert_eq!(
        support::hashes(&temp.root),
        support::expected("duplicate-id", "hashes.json")
    );
    let vault = temp.open();
    let state = &vault.index().state;
    let original = state
        .pages
        .values()
        .find(|p| p.path == expected["keeps_id"].as_str().unwrap())
        .unwrap();
    let copy = state
        .pages
        .values()
        .find(|p| p.path == expected["receives_new_id"].as_str().unwrap())
        .unwrap();
    assert_eq!(original.id, expected["id"].as_str().unwrap());
    assert_ne!(copy.id, original.id, "copy retained duplicate id");
    assert!(vault.reports().iter().any(|r| matches!(r,Report::DuplicateId{id,kept,reassigned,new_id} if id == &original.id && kept == &original.path && reassigned == &copy.path && new_id == &copy.id)),"missing DuplicateId report: {:?}",vault.reports());
    assert_eq!(
        support::files(&temp.root),
        before,
        "duplicate-id open changed or added files"
    );
    assert_eq!(
        support::hashes(&temp.root),
        support::expected("duplicate-id", "hashes.json")
    );
}
