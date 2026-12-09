//! A Notion export with its capture (a date range on a row, two database templates) is planned,
//! written to disk and opened again, and the range and the templates are what the file holds, not only what the
//! plan said. The capture is `spec/fixtures/notion-meta/tasks-templates.json`.

mod support;

use basa_core::importer::notion_meta::NotionMeta;
use basa_core::importer::plan::plan_import_with_meta;
use basa_core::markdown::{self, NoNamer};
use basa_core::model::{PageKind, PageMeta, PropType, PropValue, WorkspaceState};
use basa_core::page_file::{
    compose_frontmatter, managed_frontmatter, read_page_text, render_page_text,
};
use basa_vault::import_apply::{apply_plan, entries_from_dir};
use basa_vault::session::{PageRef, Vault};
use std::path::Path;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../spec/fixtures/notion-meta"
);

/// Imports the fixture into a temp vault and opens it.
fn imported() -> (support::Temp, Vault) {
    let export = entries_from_dir(&Path::new(FIXTURES).join("export")).expect("the export folder");
    assert!(export.skipped.is_empty(), "{:?}", export.skipped);
    let bytes = std::fs::read(Path::new(FIXTURES).join("tasks-templates.json")).unwrap();
    let (meta, skipped) = NotionMeta::from_files(&[("tasks-templates.json".to_string(), bytes)]);
    assert!(skipped.is_empty(), "{skipped:?}");
    let mut n = 0;
    let plan = plan_import_with_meta(
        &WorkspaceState::default(),
        &export.entries,
        None,
        &mut || {
            n += 1;
            format!("page{n:04}")
        },
        1_760_000_000_000.0,
        Some(&meta),
    );
    let temp = support::Temp::new("");
    apply_plan(&temp.root, &plan).expect("writing the plan");
    let vault = temp.open();
    (temp, vault)
}

fn page<'a>(vault: &'a Vault, title: &str) -> &'a PageMeta {
    vault
        .index()
        .state
        .pages
        .values()
        .find(|p| p.title == title)
        .unwrap_or_else(|| panic!("no page {title}"))
}

#[test]
fn a_date_range_and_the_templates_survive_import_disk_and_reopen() {
    let (temp, vault) = imported();
    let pages = &vault.index().state.pages;

    // the database, and the range on its row: both ends, as the file text says
    let database = page(&vault, "Tasks");
    assert_eq!(database.kind, PageKind::Database);
    let def = database.database.as_ref().unwrap();
    let due = def.properties.iter().find(|p| p.name == "Due").unwrap();
    assert_eq!(due.kind, PropType::Date);
    let row = page(&vault, "Write spec");
    assert_eq!(
        row.properties[&due.id],
        PropValue::Text("2026-11-03/2026-11-05".into())
    );
    let file = std::fs::read_to_string(temp.root.join(&row.path)).unwrap();
    assert!(file.contains("Due: 2026-11-03/2026-11-05\n"), "{file}");
    // a time of day was dropped to the day
    assert_eq!(
        page(&vault, "Ship build").properties[&due.id],
        PropValue::Text("2026-12-24".into())
    );

    // written back from the values it was read to, the row's front matter is the same bytes
    let read = read_page_text(&file);
    let managed = managed_frontmatter(
        row,
        row.path.trim_end_matches(".md").rsplit('/').next().unwrap(),
        Some(def),
    );
    let rewritten = render_page_text(
        compose_frontmatter(managed, &row.extra, None),
        None,
        &read.body,
    );
    let head = |text: &str| text.split("\n---\n").next().unwrap().to_string();
    assert_eq!(head(&rewritten), head(&file));

    // the templates: under the vault's Templates page, one of the kind that page has
    let root = pages
        .values()
        .find(|p| p.kind == PageKind::Templates)
        .expect("a Templates page");
    assert_eq!(
        (root.parent_id.clone(), root.title.as_str()),
        (None, "Templates")
    );
    let bug = page(&vault, "Bug report");
    assert_eq!(bug.parent_id.as_ref(), Some(&root.id));
    assert_eq!(
        bug.extra.get("templateFor"),
        Some(&serde_json::json!(database.id))
    );
    assert_eq!(bug.extra.get("Status"), Some(&serde_json::json!("Todo")));
    assert_eq!(bug.extra.get("Points"), Some(&serde_json::json!(2)));
    assert_eq!(bug.extra.get("Due"), Some(&serde_json::json!("2026-12-01")));
    assert_eq!(bug.extra.get("Labels"), Some(&serde_json::json!(["bug"])));
    assert!(
        bug.properties.is_empty(),
        "a template is not a row of the database"
    );
    assert_eq!(
        def.default_template.as_deref(),
        Some(bug.id.as_str()),
        "the default template"
    );
    let untitled = pages
        .values()
        .find(|p| p.parent_id.as_ref() == Some(&root.id) && p.title != "Bug report")
        .unwrap();
    assert_eq!(
        untitled.extra.get("templateFor"),
        Some(&serde_json::json!(database.id))
    );

    // the body survives on disk
    let read = vault.read_page(&PageRef::Id(bug.id.clone())).unwrap();
    let body = markdown::serialize(read.doc().expect("a readable page"), &NoNamer);
    for expected in [
        "# Summary",
        "Plain **bold** *italic* `code` ~~gone~~ [a link](https://example.com/a?b=1)",
        "- [x] Done task",
        "<details>\n<summary>More</summary>\n\nHidden text\n\n</details>",
        "```javascript\nconst a = 1;\nconsole.log(a);\n```",
        // a column list keeps its layout (LAY-1) since 4c40c99, instead of being flattened
        "<div data-columns>\n<div data-column>\n\nLeft\n\n</div>\n<div data-column>\n\nRight\n\n</div>\n</div>",
    ] {
        assert!(body.contains(expected), "missing {expected:?} in\n{body}");
    }
    // the mention of a row of the export is a link to that row's page
    let text = String::from_utf8(read.bytes.clone()).unwrap();
    assert!(text.contains("[[Write spec]]"), "{text}");
    // the child page of the template is a subpage of it on disk, with its own body, and the template links it
    assert!(text.contains("[[Sub page]]"), "{text}");
    let sub = page(&vault, "Sub page");
    assert_eq!(sub.parent_id.as_ref(), Some(&bug.id));
    assert!(
        sub.path.starts_with("Templates/Bug report/"),
        "{}",
        sub.path
    );
    let sub_read = vault.read_page(&PageRef::Id(sub.id.clone())).unwrap();
    assert_eq!(
        markdown::serialize(sub_read.doc().unwrap(), &NoNamer).trim(),
        "inside the sub page"
    );
    // the other template has none
    assert_eq!(
        pages
            .values()
            .filter(|p| p.parent_id.as_ref() == Some(&untitled.id))
            .count(),
        0
    );
}

#[test]
fn negative_control_the_same_import_without_templates_has_no_templates_page_and_a_single_day() {
    let export = entries_from_dir(&Path::new(FIXTURES).join("export")).unwrap();
    let bytes = std::fs::read(Path::new(FIXTURES).join("tasks.json")).unwrap();
    let (meta, _) = NotionMeta::from_files(&[("tasks.json".to_string(), bytes)]);
    let mut n = 0;
    let plan = plan_import_with_meta(
        &WorkspaceState::default(),
        &export.entries,
        None,
        &mut || {
            n += 1;
            format!("page{n:04}")
        },
        1.0,
        Some(&meta),
    );
    let temp = support::Temp::new("");
    apply_plan(&temp.root, &plan).unwrap();
    let vault = temp.open();
    assert!(
        vault
            .index()
            .state
            .pages
            .values()
            .all(|p| p.kind != PageKind::Templates)
    );
    let due = page(&vault, "Tasks")
        .database
        .as_ref()
        .unwrap()
        .properties
        .iter()
        .find(|p| p.name == "Due")
        .unwrap()
        .id
        .clone();
    assert_eq!(
        page(&vault, "Write spec").properties[&due],
        PropValue::Text("2026-11-03".into())
    );
}
