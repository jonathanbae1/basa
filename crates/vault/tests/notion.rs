mod support;

use basa_core::{
    envelope::MAX_INPUT_BYTES,
    importer::plan::{Entry, ImportPlan, plan_import},
    model::{PageKind, PropDef, PropType, PropValue, WorkspaceState},
    report::Report,
};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    process::Command,
};

fn entries(root: &std::path::Path) -> Vec<Entry> {
    support::files(root)
        .into_iter()
        .map(|(path, data)| Entry { path, data })
        .collect()
}

// Python's standard zip reader preserves unflagged raw filename bytes through CP437;
// reverse that decoding and prefer UTF-8 before falling back to CP437.
fn zip_entries() -> Vec<Entry> {
    let temp = support::Temp::new("");
    let script = r"
import pathlib, sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
    for info in z.infolist():
        if info.is_dir():
            continue
        name = info.filename
        if not info.flag_bits & 0x800:
            raw = name.encode('cp437')
            try:
                name = raw.decode('utf-8')
            except UnicodeDecodeError:
                name = raw.decode('cp437')
        dest = pathlib.Path(sys.argv[2], name)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(z.read(info))
";
    // python.org's Windows installer provides `python`, not `python3` (which is a Microsoft Store stub there)
    let python = if cfg!(windows) { "python" } else { "python3" };
    let status = Command::new(python)
        .arg("-c")
        .arg(script)
        .arg(support::fixture("notion-db").join("input.zip"))
        .arg(&temp.root)
        .status()
        .expect("run Python standard-library ZIP reader");
    assert!(status.success(), "could not decode Notion ZIP fixture");
    entries(&temp.root)
}

fn plan(input: &[Entry]) -> ImportPlan {
    let mut n = 0;
    plan_import(
        &WorkspaceState::default(),
        input,
        None,
        &mut || {
            n += 1;
            format!("test-{n}")
        },
        1.0,
    )
}

fn property_value(value: &PropValue, def: &PropDef) -> Value {
    let option = |id: &str| {
        def.options
            .iter()
            .find(|o| o.id == id)
            .unwrap_or_else(|| panic!("{}: unknown option {id}", def.name))
            .name
            .clone()
    };
    match (value, def.kind) {
        (PropValue::Text(id), PropType::Select) => json!(option(id)),
        (PropValue::List(ids), PropType::MultiSelect) => {
            json!(ids.iter().map(|id| option(id)).collect::<Vec<_>>())
        }
        (PropValue::Number(n), _)
            if n.is_finite()
                && n.fract() == 0.0
                && *n >= i64::MIN as f64
                && *n < i64::MAX as f64 =>
        {
            json!(*n as i64)
        }
        _ => serde_json::to_value(value).unwrap(),
    }
}

fn tree(plan: &ImportPlan) -> Value {
    let by_id: BTreeMap<_, _> = plan.pages.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut pages = Vec::new();
    for page in &plan.pages {
        let parent = page.parent_id.as_deref().map(|id| {
            by_id
                .get(id)
                .unwrap_or_else(|| panic!("missing parent {id} for {}", page.path))
        });
        let mut properties = Map::new();
        if !page.properties.is_empty() {
            let database = parent
                .and_then(|p| p.database.as_ref())
                .expect("properties require database parent");
            for (id, value) in &page.properties {
                let def = database
                    .properties
                    .iter()
                    .find(|p| &p.id == id)
                    .unwrap_or_else(|| panic!("unknown property {id} on {}", page.path));
                properties.insert(def.name.clone(), property_value(value, def));
            }
        }
        let mut row =
            json!({"path":page.path,"title":page.title,"kind":page.kind,"properties":properties});
        if let Some(database) = &page.database {
            let schema: BTreeMap<_, _> = database
                .properties
                .iter()
                .map(|p| (p.name.clone(), serde_json::to_value(p.kind).unwrap()))
                .collect();
            row["schema"] = json!(schema);
        }
        pages.push(row);
    }
    pages.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    json!(pages)
}

fn assert_fixture(input: &[Entry], source: &str) {
    let plan = plan(input);
    let mut expected = support::expected("notion-db", "tree.json");
    expected
        .as_array_mut()
        .unwrap()
        .sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    assert_eq!(
        tree(&plan),
        expected,
        "{source} planned tree differs from expected/tree.json"
    );
    let rows: Vec<_> = plan
        .pages
        .iter()
        .filter(|p| p.title.starts_with("Row "))
        .collect();
    let unique: BTreeSet<_> = rows.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(rows.len(), 5, "{source} row count differs");
    assert_eq!(
        unique.len(),
        rows.len(),
        "{source} imported a row title twice"
    );
}

#[test]
fn imp_notion_folder_tree_matches_expected_without_duplicate_rows() {
    let temp = support::Temp::new("notion-db");
    assert_fixture(&entries(&temp.root), "folder");
}

#[test]
fn imp_notion_zip_utf8_names_and_tree_match_expected() {
    let temp = support::Temp::new("notion-db");
    let zipped = zip_entries();
    assert_eq!(
        zipped,
        entries(&temp.root),
        "ZIP decoding changed fixture entry names or contents"
    );
    assert!(
        zipped.iter().any(|e| e.path.contains("하위 문서")),
        "UTF-8 ZIP entry name was lost"
    );
    assert_fixture(&zipped, "ZIP");
}

#[test]
fn imp_large_table_imports_all_1001_rows_and_reports_count() {
    let mut csv = String::from("Name,Number,Status\n");
    let mut input = Vec::new();
    for i in 1..=1001 {
        let status = if i % 2 == 1 { "Done" } else { "Open" };
        csv.push_str(&format!("Row {i},{i},{status}\n"));
        input.push(Entry {
            path: format!("Tracker/Row {i} {i:032x}.md"),
            data: format!("# Row {i}\n\nNumber: {i}\nStatus: {status}\n\nRow body {i}.\n")
                .into_bytes(),
        });
    }
    for suffix in ["", "_all"] {
        input.push(Entry {
            path: format!("Tracker {}{suffix}.csv", "a".repeat(32)),
            data: csv.as_bytes().to_vec(),
        });
    }
    input.sort_by(|a, b| a.path.cmp(&b.path));
    let plan = plan(&input);
    let actual: BTreeSet<_> = plan
        .pages
        .iter()
        .filter(|p| p.title.starts_with("Row "))
        .map(|p| p.title.clone())
        .collect();
    let expected: BTreeSet<_> = (1..=1001).map(|i| format!("Row {i}")).collect();
    assert_eq!(actual, expected, "large table row titles differ");
    assert_eq!(
        plan.pages
            .iter()
            .filter(|p| p.title.starts_with("Row "))
            .count(),
        1001,
        "large table duplicated rows"
    );
    assert!(
        plan.reports
            .iter()
            .any(|r| matches!(r, Report::LargeTable { rows: 1001, .. })),
        "missing 1001-row report: {:?}",
        plan.reports
    );
}

#[test]
fn imp_over_limit_page_is_reported_and_not_planned() {
    let path = "Oversize.md";
    let size = MAX_INPUT_BYTES + 1;
    let plan = plan(&[Entry {
        path: path.into(),
        data: vec![b'a'; size],
    }]);
    assert!(
        plan.pages
            .iter()
            .all(|p| p.path != path && p.title != "Oversize" && p.kind != PageKind::Database),
        "oversize page was imported: {:?}",
        plan.pages
    );
    assert!(plan.reports.iter().any(|r| matches!(r, Report::InputTooLarge { source, limit, actual } if source == path && *limit == MAX_INPUT_BYTES as u64 && *actual == size as u64)), "missing input-too-large report: {:?}", plan.reports);
}
