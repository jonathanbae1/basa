//! The template commands through `execute`, against a vault on disk.

use crate::VaultHandle;
use basa_vault::session::OpenOptions;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// 2026-11-14 23:30 UTC, 2026-11-15 08:30 in Seoul.
const NOW: i64 = 1_794_699_000_000;
const DB: &str = "Dd3_x9Lm-0aBcD2e";
const TPLS: &str = "Tp3_x9Lm-0aBcD2e";
const TPL: &str = "Tt3_x9Lm-0aBcD2e";
const PLAIN: &str = "Pl3_x9Lm-0aBcD2e";
const NEW: &str = "Nw3_x9Lm-0aBcD2e";
const NEW2: &str = "Nw4_x9Lm-0aBcD2e";

fn fixture(files: &[(&str, String)]) -> (Arc<VaultHandle>, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "basa-tpl-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(root.join("vault")).unwrap();
    for (path, text) in files {
        let file = root.join("vault").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let handle = VaultHandle::open_with(
        root.join("vault").to_str().unwrap(),
        OpenOptions {
            state_root: Some(root.join("state")),
        },
    )
    .unwrap();
    (handle, root)
}

fn run(handle: &VaultHandle, commands: Value) -> Value {
    let request = json!({"type":"execute","commandId":"test","commands":commands,"bases":{}});
    serde_json::from_str(&crate::commands::execute(
        &handle.shared,
        request.to_string(),
    ))
    .unwrap()
}

fn files() -> Vec<(&'static str, String)> {
    vec![
        (
            "Tracker.md",
            format!(
                "---\nid: \"{DB}\"\nkind: database\ndatabase:\n  properties:\n    - {{id: p1, name: Status, type: text}}\n    - {{id: p2, name: Due, type: date}}\n  views: []\n---\n"
            ),
        ),
        (
            "Templates.md",
            format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
        ),
        (
            "Templates/Application.md",
            format!(
                "---\nid: \"{TPL}\"\ntemplateFor: \"{DB}\"\nStatus: \"Applied for {{{{title}}}}\"\nDue: \"{{{{date}}}}\"\n---\n# {{{{title}}}}\n\nOn {{{{date:D MMM}}}} at {{{{time}}}}.\n"
            ),
        ),
        (
            "Plain.md",
            format!("---\nid: \"{PLAIN}\"\n---\nplain {{{{title}}}}\n"),
        ),
    ]
}

fn mirror(handle: &VaultHandle) -> Vec<Value> {
    serde_json::from_str(&handle.mirror_json()).unwrap()
}

fn entry<'a>(mirror: &'a [Value], id: &str) -> &'a Value {
    mirror
        .iter()
        .find(|page| page["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not in the mirror"))
}

#[test]
fn a_row_is_made_from_a_template_with_its_values_and_the_local_day() {
    let (handle, root) = fixture(&files());
    let result = run(
        &handle,
        json!([{
            "type": "page.createFromTemplate", "id": NEW, "templateId": TPL, "parentId": DB, "now": NOW,
            "title": "Acme", "tzOffsetMinutes": 540
        }]),
    );
    assert_eq!(result["ok"], true, "{result}");
    assert!(result["revisions"][NEW].is_string(), "{result}");
    let row = fs::read_to_string(root.join("vault/Tracker/Acme.md")).unwrap();
    assert!(
        row.contains("# Acme") && row.contains("On 15 Nov at 08:30."),
        "{row}"
    );
    assert!(!row.contains("templateFor"), "{row}");
    let mirror = mirror(&handle);
    let page = entry(&mirror, NEW);
    assert_eq!(
        (page["title"].clone(), page["parent"].clone()),
        (json!("Acme"), json!(DB))
    );
    assert_eq!(
        page["properties"],
        json!({"p1": "Applied for Acme", "p2": "2026-11-15"})
    );
    // the template is still a template of the database
    assert_eq!(entry(&mirror, TPL)["extra"]["templateFor"], json!(DB));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_page_template_without_a_given_title_uses_its_own_and_a_refusal_stops_the_batch() {
    let (handle, root) = fixture(&files());
    let result = run(
        &handle,
        json!([
            {"type": "page.createFromTemplate", "id": NEW, "templateId": PLAIN, "parentId": null, "now": NOW, "tzOffsetMinutes": 540},
            {"type": "page.createFromTemplate", "id": NEW2, "templateId": "nope", "parentId": null, "now": NOW},
        ]),
    );
    assert_eq!(
        (result["ok"].clone(), result["failedIndex"].clone()),
        (json!(false), json!(1)),
        "{result}"
    );
    // the first command stands, the second changed nothing
    let copy = fs::read_to_string(root.join("vault/Plain 2.md")).unwrap();
    assert!(copy.ends_with("plain Plain\n"), "{copy}");
    assert!(!root.join("vault/Nope.md").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn saving_a_page_as_a_template_makes_the_templates_page_and_reports_both() {
    let (handle, root) = fixture(&[
        ("Tracker.md", files().remove(0).1),
        (
            "Plain.md",
            format!("---\nid: \"{PLAIN}\"\n---\nplain {{{{title}}}}\n"),
        ),
    ]);
    let result = run(
        &handle,
        json!([{"type": "page.saveAsTemplate", "pageId": PLAIN, "id": NEW, "now": NOW, "templateFor": DB}]),
    );
    assert_eq!(result["ok"], true, "{result}");
    let mirror = mirror(&handle);
    let templates = mirror
        .iter()
        .find(|page| page["kind"] == "templates")
        .expect("a Templates page in the mirror");
    assert_eq!(entry(&mirror, NEW)["parent"], templates["id"]);
    assert_eq!(entry(&mirror, NEW)["extra"]["templateFor"], json!(DB));
    assert!(
        result["revisions"][templates["id"].as_str().unwrap()].is_string(),
        "{result}"
    );
    assert!(
        result["writePaths"]
            .as_array()
            .unwrap()
            .contains(&json!("Templates.md")),
        "{result}"
    );
    // the page itself is as it was, and its placeholders are kept in the template
    assert!(
        fs::read_to_string(root.join("vault/Templates/Plain.md"))
            .unwrap()
            .ends_with("plain {{title}}\n")
    );
    assert!(
        fs::read_to_string(root.join("vault/Plain.md"))
            .unwrap()
            .ends_with("plain {{title}}\n")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_new_template_can_be_used_by_the_next_command_of_the_batch() {
    let (handle, root) = fixture(&[("Tracker.md", files().remove(0).1)]);
    let result = run(
        &handle,
        json!([
            {"type": "page.createTemplate", "id": NEW, "templateFor": DB, "now": NOW, "title": "Interview"},
            {"type": "page.createFromTemplate", "id": NEW2, "templateId": NEW, "parentId": DB, "now": NOW, "title": "Round 1"},
        ]),
    );
    assert_eq!(result["ok"], true, "{result}");
    assert!(root.join("vault/Templates/Interview.md").is_file());
    let row = fs::read_to_string(root.join("vault/Tracker/Round 1.md")).unwrap();
    assert!(
        row.contains(&format!("id: \"{NEW2}\"")) && !row.contains("templateFor"),
        "{row}"
    );
    let again = run(
        &handle,
        json!([{"type": "page.createTemplate", "id": "x1", "templateFor": PLAIN, "now": NOW}]),
    );
    assert_eq!(
        (again["ok"].clone(), again["failedIndex"].clone()),
        (json!(false), json!(0)),
        "{again}"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_single_page_starter_is_a_folder_of_one_page_and_the_old_single_file_command_is_gone() {
    // `reduce` is what the editor's overlay shows: the root alone, with its database
    let (handle, root) = fixture(&[]);
    let result = run(
        &handle,
        json!([{"type": "page.createFromFolder", "id": NEW, "parentId": null, "now": NOW, "files": [{"path": "Reading.md", "text": STARTER_ROOT}], "tzOffsetMinutes": 540}]),
    );
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(
        entry(&mirror(&handle), NEW)["database"]["views"][0]["name"],
        "Table"
    );
    // a single-file starter is a folder of one page; the old single-file command is not a command any more
    let old = run(
        &handle,
        json!([{"type": "page.createFromFile", "id": NEW2, "parentId": null, "now": NOW, "text": "x"}]),
    );
    assert_eq!(old["ok"], false, "{old}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_literal_folder_is_imported_as_written_with_a_numeric_suffix_for_a_taken_name() {
    const BODY: &str =
        "# Notes\n\nHi {{title}} on {{date}}\n\n[Itself](Templates.md)\n![Plot](images/plot.png)\n";
    let text = format!("---\ntags: [work]\nid: \"stale\"\n---\n{BODY}");
    let (handle, root) = fixture(&files());
    let import = |id: &str, parent: Value| {
        run(
            &handle,
            json!([{
                "type": "page.createFromFolder", "id": id, "parentId": parent, "now": NOW,
                "files": [{"path": "Templates.md", "text": text}], "literal": true
            }]),
        )
    };
    for (id, parent) in [
        (NEW, Value::Null),
        (NEW2, Value::Null),
        ("Nw5_x9Lm-0aBcD2e", json!(PLAIN)),
    ] {
        let result = import(id, parent);
        assert_eq!(result["ok"], true, "{result}");
    }
    let first = fs::read_to_string(root.join("vault/Templates 2.md")).unwrap();
    assert!(
        first.contains("tags: [work]")
            && first.contains(&format!("id: \"{NEW}\""))
            && first.ends_with(BODY)
            && !first.contains("stale"),
        "{first}"
    );
    // the second page keeps its title: the file name has a number, so `title:` carries the name the page was given
    let second = fs::read_to_string(root.join("vault/Templates 3.md")).unwrap();
    assert!(
        second.contains("title: Templates") && second.ends_with(BODY),
        "{second}"
    );
    assert!(root.join("vault/Plain/Templates.md").is_file());
    let mirror = mirror(&handle);
    assert_eq!(entry(&mirror, NEW2)["title"], "Templates");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_shells_new_database_is_a_database_page_with_one_table_view() {
    let (handle, root) = fixture(&[]);
    let result = run(
        &handle,
        json!([{
            "type": "page.create", "id": NEW, "parentId": null, "now": NOW, "title": "Untitled database", "kind": "database",
            "database": {"properties": [], "views": [{"id": NEW2, "name": "Table", "type": "table"}]}
        }]),
    );
    assert_eq!(result["ok"], true, "{result}");
    let mirror = mirror(&handle);
    let page = entry(&mirror, NEW);
    assert_eq!(
        (page["kind"].clone(), page["title"].clone()),
        (json!("database"), json!("Untitled database"))
    );
    assert_eq!(page["database"]["properties"], json!([]));
    assert_eq!(page["database"]["views"][0]["type"], "table");
    assert_eq!(page["database"]["views"][0]["name"], "Table");
    fs::remove_dir_all(root).unwrap();
}

/// The files of a starter folder of the app as `page.createFromFolder` takes them: every page with its path inside the starter.
fn starter_files(name: &str) -> Vec<Value> {
    fn collect(dir: &std::path::Path, base: &std::path::Path, files: &mut Vec<Value>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                collect(&path, base, files);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                let relative = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                files.push(json!({"path": relative, "text": fs::read_to_string(&path).unwrap()}));
            }
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../resources/Starters")
        .join(name);
    let mut files = Vec::new();
    collect(&dir, &dir, &mut files);
    files
}

fn starter_names() -> Vec<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/Starters");
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn children<'a>(mirror: &'a [Value], parent: &str) -> Vec<&'a Value> {
    mirror
        .iter()
        .filter(|page| page["parent"] == parent)
        .collect()
}

/// The ids the links of page `id` name (wiki links and Markdown links to pages, as the index resolved them).
fn linked(handle: &VaultHandle, id: &str) -> Vec<String> {
    let vault = crate::lock(&handle.shared.vault);
    vault
        .index()
        .state
        .docs
        .get(id)
        .map(|doc| {
            basa_core::links::links_in_doc(doc)
                .into_iter()
                .map(|link| link.target_id)
                .collect()
        })
        .unwrap_or_default()
}

/// A page and, below it, everything in its folder: the ids of one instance of a starter, root first.
fn instance(mirror: &[Value], root: &str) -> Vec<String> {
    let mut ids = vec![root.to_owned()];
    let mut next = 0;
    while next < ids.len() {
        let parent = ids[next].clone();
        ids.extend(
            children(mirror, &parent)
                .into_iter()
                .map(|page| page["id"].as_str().unwrap().to_owned()),
        );
        next += 1;
    }
    ids
}

fn page_tuples(mirror: &[Value]) -> Vec<(String, String, String, String, String)> {
    let mut pages: Vec<_> = mirror
        .iter()
        .map(|page| {
            (
                page["id"].to_string(),
                page["path"].to_string(),
                page["parent"].to_string(),
                page["kind"].to_string(),
                page["properties"].to_string(),
            )
        })
        .collect();
    pages.sort();
    pages
}

#[test]
fn every_shipped_starter_is_copied_whole_into_a_vault_and_reads_back_after_reopening() {
    let names = starter_names();
    assert_eq!(names.len(), 11, "{names:?}");
    let (handle, root) = fixture(&[]);
    let ids: Vec<String> = (0..names.len())
        .map(|n| format!("St{n:02}_x9Lm-0aBcD2e"))
        .collect();
    for (name, id) in names.iter().zip(&ids) {
        let result = run(
            &handle,
            json!([{
                "type": "page.createFromFolder", "id": id, "parentId": null, "now": NOW, "files": starter_files(name), "tzOffsetMinutes": 540
            }]),
        );
        assert_eq!(result["ok"], true, "{name}: {result}");
        assert!(result["revisions"][id].is_string(), "{name}: {result}");
    }
    let before = mirror(&handle);
    let templates_page = before
        .iter()
        .find(|page| page["kind"] == "templates")
        .expect("one Templates page");
    let templates_id = templates_page["id"].as_str().unwrap().to_owned();
    assert_eq!(
        before
            .iter()
            .filter(|page| page["kind"] == "templates")
            .count(),
        1,
        "the Templates page is made once"
    );
    for (name, id) in names.iter().zip(&ids) {
        let files = starter_files(name);
        let path_of = |file: &Value| file["path"].as_str().unwrap().to_owned();
        let page = entry(&before, id);
        let is_database = files
            .iter()
            .find(|file| path_of(file) == format!("{name}.md"))
            .unwrap()["text"]
            .as_str()
            .unwrap()
            .contains("\nkind: database\n");
        assert_eq!(
            page["kind"],
            if is_database { "database" } else { "page" },
            "{name}"
        );
        let rows: Vec<&Value> = files
            .iter()
            .filter(|file| path_of(file).starts_with(&format!("{name}/")))
            .collect();
        let templates: Vec<&Value> = files
            .iter()
            .filter(|file| path_of(file).starts_with("Templates/"))
            .collect();
        // the rows and subpages are below the root, as many as the starter has, none left with a placeholder
        let below: Vec<String> = instance(&before, id).into_iter().skip(1).collect();
        assert_eq!(below.len(), rows.len(), "{name}");
        let root_path = page["path"]
            .as_str()
            .unwrap()
            .trim_end_matches(".md")
            .to_owned();
        for file in &rows {
            let expected = format!(
                "{root_path}/{}",
                path_of(file).strip_prefix(&format!("{name}/")).unwrap()
            );
            let at = before
                .iter()
                .find(|p| p["path"] == expected)
                .unwrap_or_else(|| panic!("{name}: {expected} is not in the vault"));
            assert!(
                below.contains(&at["id"].as_str().unwrap().to_owned()),
                "{name}: {expected}"
            );
            let text = fs::read_to_string(root.join("vault").join(&expected)).unwrap();
            assert!(
                !text.contains("{{"),
                "{name}: {expected} keeps a placeholder"
            );
            // a row keeps the values its file gave it
            let keys = text
                .lines()
                .skip(1)
                .take_while(|line| *line != "---")
                .filter(|line| line.contains(": ") && !line.starts_with("id:"))
                .count();
            if is_database && keys > 0 {
                assert!(
                    !at["properties"].as_object().unwrap().is_empty(),
                    "{name}: {expected} lost its values"
                );
            }
        }
        // every template is under the Templates page, belongs to this copy of the database, and keeps its placeholders
        let copies: Vec<&Value> = children(&before, &templates_id)
            .into_iter()
            .filter(|t| t["extra"]["templateFor"] == json!(id))
            .collect();
        assert_eq!(copies.len(), templates.len(), "{name}");
        for template in &templates {
            let stem = std::path::Path::new(&path_of(template))
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let copy = copies
                .iter()
                .find(|t| t["title"] == json!(stem))
                .unwrap_or_else(|| panic!("{name}: no template {stem}"));
            let text = fs::read_to_string(root.join("vault").join(copy["path"].as_str().unwrap()))
                .unwrap();
            assert_eq!(
                text.contains("{{"),
                template["text"].as_str().unwrap().contains("{{"),
                "{name}/{stem}: placeholders of a template are kept"
            );
        }
        // links between the starter's own pages name this copy's pages
        let own: Vec<String> = instance(&before, id);
        let mut linking = 0;
        for page_id in &own {
            for target in linked(&handle, page_id) {
                assert!(
                    own.contains(&target),
                    "{name}: a link of {page_id} leaves the starter's copy for {target}"
                );
                linking += 1;
            }
        }
        // Unresolved links disappear from the index, so check the count as well as the targets.
        let expected = match name.as_str() {
            "Project brief" => 4,
            "Meeting notes" | "Recipe book" | "Travel planner" => 2,
            "CRM" => 1,
            _ => 0,
        };
        assert_eq!(linking, expected, "{name}: links inside the installed copy");
    }
    // reopened from the files, the vault holds the same pages with the same ids, paths and values
    drop(handle);
    let again = VaultHandle::open_with(
        root.join("vault").to_str().unwrap(),
        OpenOptions {
            state_root: Some(root.join("state")),
        },
    )
    .unwrap();
    assert_eq!(page_tuples(&mirror(&again)), page_tuples(&before));
    for (name, id) in names.iter().zip(&ids) {
        let reopened = mirror(&again);
        let page = entry(&reopened, id);
        if page["kind"] == "database" {
            assert!(
                page["database"]["views"].as_array().unwrap().len() >= 2,
                "{name}"
            );
            assert!(
                !children(&reopened, id).is_empty(),
                "{name} has sample rows"
            );
        }
    }
    fs::remove_dir_all(root).unwrap();
}

const STARTER_ROOT: &str = "---\ntitle: \"Reading {{date:YYYY}}\"\nicon: \"📚\"\nkind: database\ndatabase:\n  description: \"Books\"\n  properties:\n    - {id: s, name: Status, type: select, options: [{id: a, name: Reading, color: blue}]}\n    - {id: d, name: Due, type: date}\n  views:\n    - {id: v, name: Table, type: table}\n    - {id: w, name: Board, type: board, groupBy: s}\n---\nStarted {{date}}.\n";

fn small_starter() -> Value {
    json!([
        {"path": "Reading.md", "text": STARTER_ROOT},
        {"path": "Reading/Dune club.md", "text": "---\nStatus: Reading\nDue: \"{{date+3}}\"\n---\nOn {{date:D MMM}} for {{title}}.\n"},
        {"path": "Reading/Notes.md", "text": "See [[Dune club]].\n\nAnd [the club](Dune%20club.md).\n"},
        {"path": "Templates/Next.md", "text": "---\ntemplateFor: \"Reading.md\"\nStatus: Reading\nDue: \"{{date}}\"\n---\n{{title}} on {{date}}\n"},
    ])
}

#[test]
fn a_starter_folder_becomes_a_database_with_rows_a_template_and_links_that_name_its_own_copy() {
    const USER_PAGE: &str = "Us3_x9Lm-0aBcD2e";
    const CONTROL: &str = "Co3_x9Lm-0aBcD2e";
    // the vault already has a page named like a row of the starter, at the top level, which a bare `[[Dune club]]` prefers
    let (handle, root) = fixture(&[
        (
            "Dune club.md",
            format!("---\nid: \"{USER_PAGE}\"\n---\nmy own page\n"),
        ),
        (
            "Control.md",
            format!("---\nid: \"{CONTROL}\"\n---\nplain link [[Dune club]]\n"),
        ),
    ]);
    // control: the same bare link written into the vault by hand names the user's page
    assert_eq!(linked(&handle, CONTROL), [USER_PAGE]);
    let result = run(
        &handle,
        json!([{"type": "page.createFromFolder", "id": NEW, "parentId": null, "now": NOW, "files": small_starter(), "tzOffsetMinutes": 540}]),
    );
    assert_eq!(result["ok"], true, "{result}");
    let paths = result["writePaths"].as_array().unwrap();
    for expected in [
        "Reading 2026.md",
        "Reading 2026/Dune club.md",
        "Reading 2026/Notes.md",
        "Templates.md",
        "Templates/Next.md",
    ] {
        assert!(paths.contains(&json!(expected)), "{expected} in {result}");
    }
    let mirror = mirror(&handle);
    let page = entry(&mirror, NEW);
    assert_eq!(
        (
            page["kind"].clone(),
            page["title"].clone(),
            page["icon"].clone()
        ),
        (json!("database"), json!("Reading 2026"), json!("📚"))
    );
    assert_eq!(
        (
            page["database"]["properties"].as_array().unwrap().len(),
            page["database"]["views"].as_array().unwrap().len()
        ),
        (2, 2)
    );
    assert_eq!(page["database"]["views"][1]["groupBy"], "s");
    assert!(
        fs::read_to_string(root.join("vault/Reading 2026.md"))
            .unwrap()
            .ends_with("Started 2026-11-15.\n")
    );
    // the rows: values read against the database, tokens filled for the local day, offsets counted from it
    let dune = mirror
        .iter()
        .find(|p| p["path"] == "Reading 2026/Dune club.md")
        .unwrap();
    assert_eq!(
        (dune["parent"].clone(), dune["properties"].clone()),
        (json!(NEW), json!({"s": "a", "d": "2026-11-18"}))
    );
    assert_eq!(dune["title"], "Dune club");
    assert!(
        fs::read_to_string(root.join("vault/Reading 2026/Dune club.md"))
            .unwrap()
            .ends_with("On 15 Nov for Reading 2026.\n")
    );
    // the template: under the Templates page, of the new database, its placeholders kept
    let templates = mirror.iter().find(|p| p["kind"] == "templates").unwrap();
    let next = mirror
        .iter()
        .find(|p| p["path"] == "Templates/Next.md")
        .unwrap();
    assert_eq!(
        (next["parent"].clone(), next["extra"]["templateFor"].clone()),
        (templates["id"].clone(), json!(NEW))
    );
    assert_eq!(next["extra"]["Status"], "Reading");
    let template_text = fs::read_to_string(root.join("vault/Templates/Next.md")).unwrap();
    assert!(
        template_text.contains("{{title}} on {{date}}")
            && template_text.contains("\"{{date}}\"")
            && template_text.contains(&format!("templateFor: \"{NEW}\"")),
        "{template_text}"
    );
    // the links of Notes name the row of this copy, and not the user's page that shares the bare name
    let notes = mirror
        .iter()
        .find(|p| p["path"] == "Reading 2026/Notes.md")
        .unwrap();
    let own = dune["id"].as_str().unwrap().to_owned();
    assert_eq!(
        linked(&handle, notes["id"].as_str().unwrap()),
        [own.clone(), own.clone()]
    );
    // and it is a row of its database that a template makes
    let row = run(
        &handle,
        json!([{"type": "page.createFromTemplate", "id": NEW2, "templateId": next["id"], "parentId": NEW, "now": NOW, "title": "Another", "tzOffsetMinutes": 540}]),
    );
    assert_eq!(row["ok"], true, "{row}");
    assert_eq!(
        entry(&self::mirror(&handle), NEW2)["properties"],
        json!({"s": "a", "d": "2026-11-15"})
    );
    // a second use is a second copy with its own rows and its own template, and the first is untouched
    let again = run(
        &handle,
        json!([{"type": "page.createFromFolder", "id": "Nw5_x9Lm-0aBcD2e", "parentId": null, "now": NOW, "files": small_starter(), "tzOffsetMinutes": 540}]),
    );
    assert_eq!(again["ok"], true, "{again}");
    let paths = again["writePaths"].as_array().unwrap();
    for expected in [
        "Reading 2026 2.md",
        "Reading 2026 2/Dune club.md",
        "Templates/Next 2.md",
    ] {
        assert!(paths.contains(&json!(expected)), "{expected} in {again}");
    }
    let mirror = self::mirror(&handle);
    let second_next = mirror
        .iter()
        .find(|p| p["path"] == "Templates/Next 2.md")
        .unwrap();
    assert_eq!(second_next["extra"]["templateFor"], "Nw5_x9Lm-0aBcD2e");
    assert_eq!(
        second_next["title"], "Next",
        "the title survives the numbered file name"
    );
    assert_eq!(
        entry(&mirror, next["id"].as_str().unwrap())["extra"]["templateFor"],
        NEW
    );
    let second_notes = mirror
        .iter()
        .find(|p| p["path"] == "Reading 2026 2/Notes.md")
        .unwrap();
    let second_dune = mirror
        .iter()
        .find(|p| p["path"] == "Reading 2026 2/Dune club.md")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        linked(&handle, second_notes["id"].as_str().unwrap()),
        [second_dune.clone(), second_dune]
    );
    assert_eq!(
        linked(&handle, notes["id"].as_str().unwrap()),
        [own.clone(), own]
    );
    // the Templates page was made once
    assert_eq!(
        mirror.iter().filter(|p| p["kind"] == "templates").count(),
        1
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_starter_folder_that_the_core_refuses_changes_nothing() {
    let (handle, root) = fixture(&[]);
    let run_files = |files: Value| {
        run(
            &handle,
            json!([{"type": "page.createFromFolder", "id": NEW, "parentId": null, "now": NOW, "files": files}]),
        )
    };
    let bad = [
        (
            json!([{"path": "A.md", "text": "---\n: [\n---\nx"}]),
            "frontmatter",
        ),
        (
            json!([{"path": "A.md", "text": "x"}, {"path": "B.md", "text": "y"}]),
            "root",
        ),
        (
            json!([{"path": "A.md", "text": "x"}, {"path": "../Out.md", "text": "y"}]),
            "starter",
        ),
        (
            json!([{"path": "A.md", "text": "x"}, {"path": "Templates/T.md", "text": "---\ntemplateFor: \"Nope.md\"\n---\n"}]),
            "database",
        ),
        (json!([]), "no files"),
    ];
    for (files, why) in bad {
        let result = run_files(files);
        assert_eq!(
            (result["ok"].clone(), result["failedIndex"].clone()),
            (json!(false), json!(0)),
            "{why}: {result}"
        );
    }
    assert!(mirror(&handle).is_empty());
    assert!(!root.join("vault/Out.md").exists() && !root.join("Out.md").exists());
    // under a page that is not there, and with an id the vault has
    let missing = run(
        &handle,
        json!([{"type": "page.createFromFolder", "id": NEW, "parentId": "nope", "now": NOW, "files": [{"path": "A.md", "text": "x"}]}]),
    );
    assert_eq!(missing["ok"], false, "{missing}");
    assert_eq!(
        run_files(json!([{"path": "A.md", "text": "x"}]))["ok"],
        true
    );
    let taken = run_files(json!([{"path": "B.md", "text": "x"}]));
    assert_eq!(taken["ok"], false, "{taken}");
    assert_eq!(mirror(&handle).len(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_write_that_fails_part_way_removes_the_pages_already_made() {
    use std::os::unix::fs::PermissionsExt;
    // the Templates folder cannot be written, so the root and the rows are made and the first template is refused
    let (handle, root) = fixture(&[
        (
            "Templates.md",
            format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
        ),
        ("Templates/.keep", String::new()),
    ]);
    let locked = root.join("vault/Templates");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(locked.join("probe"), "x").is_ok() {
        // running as a user who can write anywhere (root): the refusal cannot be provoked here
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let before = page_tuples(&mirror(&handle));
    let result = run(
        &handle,
        json!([{"type": "page.createFromFolder", "id": NEW, "parentId": null, "now": NOW, "files": small_starter(), "tzOffsetMinutes": 540}]),
    );
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(result["ok"], false, "{result}");
    assert!(
        !root.join("vault/Reading 2026.md").exists(),
        "the root is removed"
    );
    assert!(
        !root.join("vault/Reading 2026").exists(),
        "its folder is removed"
    );
    assert_eq!(page_tuples(&mirror(&handle)), before);
    // once the folder can be written the same starter is made, so the refusal was the folder's and not the starter's
    let again = run(
        &handle,
        json!([{"type": "page.createFromFolder", "id": NEW, "parentId": null, "now": NOW, "files": small_starter(), "tzOffsetMinutes": 540}]),
    );
    assert_eq!(again["ok"], true, "{again}");
    fs::remove_dir_all(root).unwrap();
}

// ---- page.applyTemplate: a template fills an empty page in place

const HOME: &str = "Hm3_x9Lm-0aBcD2e";
const EMPTY: &str = "Em3_x9Lm-0aBcD2e";
const MEETING: &str = "Mt3_x9Lm-0aBcD2e";

const MEETING_TEXT: &str = "---\nid: \"Mt3_x9Lm-0aBcD2e\"\nicon: \"📝\"\ntags: [weekly]\nNote: kept\n---\n# {{title}}\n\nOn {{date:D MMM}} at {{time}}. See [[Agenda]].\n";

/// A Templates page with one page template that has a subpage linking back to it, a page `Home` and an empty page
/// `Home/Untitled.md`, which is what New page makes.
fn apply_files() -> Vec<(&'static str, String)> {
    vec![
        (
            "Templates.md",
            format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
        ),
        ("Templates/Meeting.md", MEETING_TEXT.to_owned()),
        (
            "Templates/Meeting/Agenda.md",
            "Back to [[Meeting]].\n".to_owned(),
        ),
        ("Home.md", format!("---\nid: \"{HOME}\"\n---\nhome\n")),
        ("Home/Untitled.md", format!("---\nid: \"{EMPTY}\"\n---\n")),
    ]
}

fn apply_template(handle: &VaultHandle, template: &str) -> Value {
    run(
        handle,
        json!([{"type": "page.applyTemplate", "id": EMPTY, "templateId": template, "now": NOW, "tzOffsetMinutes": 540}]),
    )
}

fn apply_starter(handle: &VaultHandle, id: &str, files: Value) -> Value {
    run(
        handle,
        json!([{"type": "page.applyTemplate", "id": id, "folderFiles": files, "now": NOW, "tzOffsetMinutes": 540}]),
    )
}

#[test]
fn a_vault_template_fills_an_empty_page_in_place_with_its_subpages_and_links() {
    let (handle, root) = fixture(&apply_files());
    let before = mirror(&handle);
    assert_eq!(entry(&before, EMPTY)["parent"], HOME);
    let result = apply_template(&handle, MEETING);
    assert_eq!(result["ok"], true, "{result}");
    assert!(result["revisions"][EMPTY].is_string(), "{result}");
    let paths = result["writePaths"].as_array().unwrap();
    for expected in ["Home/Untitled.md", "Home/Untitled/Agenda.md"] {
        assert!(paths.contains(&json!(expected)), "{expected} in {result}");
    }

    // the page keeps its id, its parent and its file, and has the template's body, filled, and its frontmatter
    let text = fs::read_to_string(root.join("vault/Home/Untitled.md")).unwrap();
    assert!(
        text.contains(&format!("id: \"{EMPTY}\"")) && text.contains("title: Meeting"),
        "{text}"
    );
    assert!(
        text.contains("# Meeting\n") && text.contains("On 15 Nov at 08:30. See [["),
        "{text}"
    );
    assert!(!text.contains("{{") && !text.contains("Mt3_x9Lm"), "{text}");
    let mirror = mirror(&handle);
    let page = entry(&mirror, EMPTY);
    assert_eq!(
        (
            page["parent"].clone(),
            page["path"].clone(),
            page["title"].clone()
        ),
        (json!(HOME), json!("Home/Untitled.md"), json!("Meeting"))
    );
    assert_eq!(
        (
            page["icon"].clone(),
            page["tags"].clone(),
            page["extra"]["Note"].clone()
        ),
        (json!("📝"), json!(["weekly"]), json!("kept"))
    );
    assert_eq!(page["kind"], "page");
    assert_eq!(mirror.len(), before.len() + 1, "one page more: the subpage");

    // the subpage is a child of the page, with a link back to it
    let kids = children(&mirror, EMPTY);
    assert_eq!(kids.len(), 1);
    assert_eq!(
        (kids[0]["path"].clone(), kids[0]["title"].clone()),
        (json!("Home/Untitled/Agenda.md"), json!("Agenda"))
    );
    let agenda = kids[0]["id"].as_str().unwrap().to_owned();
    assert_ne!(agenda, "");
    assert_eq!(
        linked(&handle, &agenda),
        [EMPTY],
        "the subpage's link names this page, not the template"
    );
    assert_eq!(
        linked(&handle, EMPTY),
        std::slice::from_ref(&agenda),
        "the page's link names its own subpage, not the template's"
    );

    // The template keeps its placeholders and its subpage, and the two still link to each other.
    // A shared bare name is written as a path, so the text is compared by what it names.
    let template_text = fs::read_to_string(root.join("vault/Templates/Meeting.md")).unwrap();
    assert!(
        template_text.contains("# {{title}}")
            && template_text.contains("{{date:D MMM}} at {{time}}"),
        "{template_text}"
    );
    let template_kids = children(&mirror, MEETING);
    assert_eq!(template_kids.len(), 1);
    let template_agenda = template_kids[0]["id"].as_str().unwrap().to_owned();
    assert_ne!(template_agenda, agenda);
    assert_eq!(
        linked(&handle, MEETING),
        std::slice::from_ref(&template_agenda),
        "the template's link names its own subpage"
    );
    assert_eq!(
        linked(&handle, &template_agenda),
        [MEETING],
        "and its subpage links back to the template"
    );
    // the filled page is in the vault's files, not only in the index
    drop(handle);
    let again = VaultHandle::open_with(
        root.join("vault").to_str().unwrap(),
        OpenOptions {
            state_root: Some(root.join("state")),
        },
    )
    .unwrap();
    let reopened = self::mirror(&again);
    assert_eq!(page_tuples(&reopened), page_tuples(&mirror));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_page_with_a_title_of_its_own_keeps_it_and_its_place_among_the_siblings() {
    // the empty page is named by the user and has a stored order and a star
    let (handle, root) = fixture(&[
        (
            "Templates.md",
            format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
        ),
        ("Templates/Meeting.md", MEETING_TEXT.to_owned()),
        (
            "Standup.md",
            format!("---\nid: \"{EMPTY}\"\norder: \"a1\"\nfavorite: \"a1\"\n---\n"),
        ),
        (
            "Other.md",
            format!("---\nid: \"{HOME}\"\norder: \"a2\"\n---\nother\n"),
        ),
    ]);
    let before = mirror(&handle);
    assert_eq!(
        (
            entry(&before, EMPTY)["favorite"].clone(),
            entry(&before, EMPTY)["title"].clone()
        ),
        (json!(true), json!("Standup"))
    );
    let result = apply_template(&handle, MEETING);
    assert_eq!(result["ok"], true, "{result}");
    let text = fs::read_to_string(root.join("vault/Standup.md")).unwrap();
    assert!(
        text.contains("# Standup\n") && !text.contains("title:"),
        "{text}"
    );
    assert!(
        text.contains("order: \"a1\"") && text.contains("favorite: \"a1\""),
        "{text}"
    );
    let after = mirror(&handle);
    assert_eq!(entry(&after, EMPTY)["title"], "Standup");
    assert_eq!(entry(&after, EMPTY)["favorite"], true);
    // the page is where it was among its siblings
    let order = |mirror: &[Value]| -> Vec<String> {
        let mut top: Vec<&Value> = mirror
            .iter()
            .filter(|p| p["parent"].is_null() && p["kind"] == "page")
            .collect();
        top.sort_by_key(|p| p["order"].to_string());
        top.iter()
            .map(|p| p["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(order(&after), order(&before));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_page_that_is_not_empty_is_refused_and_not_a_byte_of_it_changes() {
    let (handle, root) = fixture(&apply_files());
    // control: the empty page takes the template, so the refusals below are about the page and not about the command
    assert_eq!(apply_template(&handle, MEETING)["ok"], true);
    let snapshot = |root: &std::path::Path| -> Vec<(String, String)> {
        let mut files = Vec::new();
        fn walk(dir: &std::path::Path, base: &std::path::Path, files: &mut Vec<(String, String)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, base, files);
                } else {
                    files.push((
                        path.strip_prefix(base)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                        fs::read_to_string(&path).unwrap_or_default(),
                    ));
                }
            }
        }
        walk(&root.join("vault"), &root.join("vault"), &mut files);
        files.sort();
        files
    };
    let filled = snapshot(&root);
    // the same page again: it has a body and a subpage now
    let again = apply_template(&handle, MEETING);
    assert_eq!(
        (again["ok"].clone(), again["failedIndex"].clone()),
        (json!(false), json!(0)),
        "{again}"
    );
    assert!(
        again["error"].as_str().unwrap().contains("empty"),
        "{again}"
    );
    // a page with a body, with a property, with an icon, a database, and a page with a subpage only
    for (id, path, text) in [
        (
            "Bd3_x9Lm-0aBcD2e",
            "Body.md",
            "---\nid: \"Bd3_x9Lm-0aBcD2e\"\n---\nwritten\n",
        ),
        (
            "Pr3_x9Lm-0aBcD2e",
            "Prop.md",
            "---\nid: \"Pr3_x9Lm-0aBcD2e\"\nStatus: Applied\n---\n",
        ),
        (
            "Ic3_x9Lm-0aBcD2e",
            "Icon.md",
            "---\nid: \"Ic3_x9Lm-0aBcD2e\"\nicon: \"📝\"\n---\n",
        ),
        (
            "Db3_x9Lm-0aBcD2e",
            "Db.md",
            "---\nid: \"Db3_x9Lm-0aBcD2e\"\nkind: database\ndatabase:\n  properties: []\n  views: []\n---\n",
        ),
        (
            "Pa3_x9Lm-0aBcD2e",
            "Parent.md",
            "---\nid: \"Pa3_x9Lm-0aBcD2e\"\n---\n",
        ),
    ] {
        fs::write(root.join("vault").join(path), text).unwrap();
        if id.starts_with("Pa3") {
            fs::create_dir_all(root.join("vault/Parent")).unwrap();
            fs::write(root.join("vault/Parent/Child.md"), "child\n").unwrap();
        }
        // the vault notices the files it is given before the command, as it does for any other edit
        {
            let mut vault = crate::lock(&handle.shared.vault);
            vault.refresh(&[], &[]);
        }
        let before = snapshot(&root);
        let result = run(
            &handle,
            json!([{"type": "page.applyTemplate", "id": id, "templateId": MEETING, "now": NOW}]),
        );
        assert_eq!(
            (result["ok"].clone(), result["failedIndex"].clone()),
            (json!(false), json!(0)),
            "{path}: {result}"
        );
        assert!(
            result["error"].as_str().unwrap().contains("empty"),
            "{path}: {result}"
        );
        assert_eq!(snapshot(&root), before, "{path} is as it was");
    }
    assert_ne!(snapshot(&root), filled);
    // no source, two sources
    for command in [
        json!({"type": "page.applyTemplate", "id": EMPTY, "now": NOW}),
        json!({"type": "page.applyTemplate", "id": EMPTY, "templateId": MEETING, "folderFiles": [{"path": "A.md", "text": "x"}], "now": NOW}),
    ] {
        assert_eq!(run(&handle, json!([command]))["ok"], false);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_vault_checks_the_page_again_under_its_lock_so_a_write_in_between_is_not_overwritten() {
    // the plan checks the file the command read; a write that lands before the vault takes its lock (an agent, a sync)
    // wins. These calls are the steps a plan gives, made after the page was written to.
    let onto = || basa_vault::duplicate::CopyTarget::Onto {
        title: "Meeting".into(),
        fill: None,
        keys: serde_json::Map::default(),
    };
    let control = {
        // control: while the page is empty the same call fills it (in a vault of its own, so the test goes on)
        let (other, other_root) = fixture(&apply_files());
        let outcome = crate::lock(&other.shared.vault).copy_page(
            &MEETING.to_owned(),
            &EMPTY.to_owned(),
            &onto(),
            "app",
        );
        fs::remove_dir_all(other_root).unwrap();
        outcome
    };
    assert_eq!(
        control.outcome,
        basa_core::ops::Outcome::Applied,
        "{control:?}"
    );

    let (handle, root) = fixture(&apply_files());
    let typed = format!("---\nid: \"{EMPTY}\"\n---\ntyped in the meantime\n");
    fs::write(root.join("vault/Home/Untitled.md"), &typed).unwrap();
    let mut vault = crate::lock(&handle.shared.vault);
    let outcome = vault.copy_page(&MEETING.to_owned(), &EMPTY.to_owned(), &onto(), "app");
    assert_eq!(
        outcome.code,
        Some(basa_core::ops::RejectCode::Invalid),
        "{outcome:?}"
    );
    assert!(
        outcome
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("empty"),
        "{outcome:?}"
    );
    let starter = basa_core::starter::read_starter(&[basa_core::starter::StarterFile {
        path: "A.md".into(),
        text: "x".into(),
    }])
    .unwrap();
    let values = basa_core::templates::TemplateValues {
        title: "A".into(),
        date: basa_core::templates::local_date_time(NOW as f64, 540),
    };
    let outcome = vault.apply_from_folder(&EMPTY.to_owned(), "A", &values, &starter, "app");
    assert_eq!(
        outcome.code,
        Some(basa_core::ops::RejectCode::Invalid),
        "{outcome:?}"
    );
    drop(vault);
    assert_eq!(
        fs::read_to_string(root.join("vault/Home/Untitled.md")).unwrap(),
        typed
    );
    assert!(!root.join("vault/Home/Untitled").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_starter_page_fills_an_empty_page_and_a_database_starter_turns_it_into_that_database() {
    // the user's own page named like a row of the starter, which a bare `[[Dune club]]` prefers
    const USER_PAGE: &str = "Us3_x9Lm-0aBcD2e";
    let (handle, root) = fixture(&[
        (
            "Dune club.md",
            format!("---\nid: \"{USER_PAGE}\"\n---\nmy own page\n"),
        ),
        ("Untitled.md", format!("---\nid: \"{EMPTY}\"\n---\n")),
    ]);
    let result = apply_starter(&handle, EMPTY, small_starter());
    assert_eq!(result["ok"], true, "{result}");
    let paths = result["writePaths"].as_array().unwrap();
    for expected in [
        "Untitled.md",
        "Untitled/Dune club.md",
        "Untitled/Notes.md",
        "Templates.md",
        "Templates/Next.md",
    ] {
        assert!(paths.contains(&json!(expected)), "{expected} in {result}");
    }
    let mirror = mirror(&handle);
    let page = entry(&mirror, EMPTY);
    // the page is the database: its id, its place and its file are the page's, the rest is the starter's
    assert_eq!(
        (
            page["kind"].clone(),
            page["title"].clone(),
            page["icon"].clone()
        ),
        (json!("database"), json!("Reading 2026"), json!("📚"))
    );
    assert_eq!(
        (page["path"].clone(), page["parent"].clone()),
        (json!("Untitled.md"), Value::Null)
    );
    assert_eq!(
        (
            page["database"]["properties"].as_array().unwrap().len(),
            page["database"]["views"].as_array().unwrap().len()
        ),
        (2, 2)
    );
    assert_eq!(page["database"]["views"][1]["groupBy"], "s");
    assert!(
        fs::read_to_string(root.join("vault/Untitled.md"))
            .unwrap()
            .ends_with("Started 2026-11-15.\n")
    );
    // the sample rows are its children with their values, the row template is under the Templates page and is its
    let dune = mirror
        .iter()
        .find(|p| p["path"] == "Untitled/Dune club.md")
        .unwrap();
    assert_eq!(
        (dune["parent"].clone(), dune["properties"].clone()),
        (json!(EMPTY), json!({"s": "a", "d": "2026-11-18"}))
    );
    assert!(
        fs::read_to_string(root.join("vault/Untitled/Dune club.md"))
            .unwrap()
            .ends_with("On 15 Nov for Reading 2026.\n")
    );
    let templates = mirror.iter().find(|p| p["kind"] == "templates").unwrap();
    let next = mirror
        .iter()
        .find(|p| p["path"] == "Templates/Next.md")
        .unwrap();
    assert_eq!(
        (next["parent"].clone(), next["extra"]["templateFor"].clone()),
        (templates["id"].clone(), json!(EMPTY))
    );
    // the links of Notes name the starter's own row
    let notes = mirror
        .iter()
        .find(|p| p["path"] == "Untitled/Notes.md")
        .unwrap();
    let own = dune["id"].as_str().unwrap().to_owned();
    assert_eq!(
        linked(&handle, notes["id"].as_str().unwrap()),
        [own.clone(), own]
    );
    // a row of the new database is made from its template
    let row = run(
        &handle,
        json!([{"type": "page.createFromTemplate", "id": NEW2, "templateId": next["id"], "parentId": EMPTY, "now": NOW, "title": "Another", "tzOffsetMinutes": 540}]),
    );
    assert_eq!(row["ok"], true, "{row}");
    assert_eq!(
        entry(&self::mirror(&handle), NEW2)["properties"],
        json!({"s": "a", "d": "2026-11-15"})
    );
    // the page is a database now: it takes no second template
    let again = apply_starter(&handle, EMPTY, small_starter());
    assert_eq!(again["ok"], false, "{again}");
    assert!(!root.join("vault/Untitled 2").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn every_shipped_starter_fills_an_empty_page_the_way_it_makes_a_new_one() {
    let names = starter_names();
    let empty: Vec<String> = (0..names.len())
        .map(|n| format!("Ep{n:02}_x9Lm-0aBcD2e"))
        .collect();
    let files: Vec<(String, String)> = empty
        .iter()
        .enumerate()
        .map(|(n, id)| {
            (
                if n == 0 {
                    "Untitled.md".to_owned()
                } else {
                    format!("Untitled {}.md", n + 1)
                },
                format!("---\nid: \"{id}\"\n---\n"),
            )
        })
        .collect();
    let borrowed: Vec<(&str, String)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.clone()))
        .collect();
    let (handle, root) = fixture(&borrowed);
    // the same starters made as new pages, in a vault of their own, to compare with
    let (control, control_root) = fixture(&[]);
    for ((name, id), n) in names.iter().zip(&empty).zip(0..) {
        let applied = apply_starter(&handle, id, Value::Array(starter_files(name)));
        assert_eq!(applied["ok"], true, "{name}: {applied}");
        assert!(applied["revisions"][id].is_string(), "{name}: {applied}");
        let made_id = format!("Nm{n:02}_x9Lm-0aBcD2e");
        let made = run(
            &control,
            json!([{"type": "page.createFromFolder", "id": made_id, "parentId": null, "now": NOW, "files": starter_files(name), "tzOffsetMinutes": 540}]),
        );
        assert_eq!(made["ok"], true, "{name}: {made}");
    }
    let after = mirror(&handle);
    let control_mirror = mirror(&control);
    for ((name, id), n) in names.iter().zip(&empty).zip(0..) {
        let made_id = format!("Nm{n:02}_x9Lm-0aBcD2e");
        let (page, twin) = (entry(&after, id), entry(&control_mirror, &made_id));
        for key in [
            "kind",
            "icon",
            "cover",
            "tags",
            "title",
            "properties",
            "extra",
        ] {
            assert_eq!(page[key], twin[key], "{name}: {key}");
        }
        // a database with self relations names itself by its own page id
        let own = |database: &Value, page: &str| database.to_string().replace(page, "self");
        assert_eq!(
            own(&page["database"], id),
            own(&twin["database"], &made_id),
            "{name}"
        );
        assert!(page["parent"].is_null(), "{name}");
        // the same rows and subpages below, the same row templates under the Templates page
        let below = |mirror: &[Value], root: &str| -> Vec<(String, String, String)> {
            let mut found: Vec<(String, String, String)> = instance(mirror, root)
                .into_iter()
                .skip(1)
                .map(|child| {
                    let page = entry(mirror, &child);
                    let path = page["path"].as_str().unwrap();
                    let stem = path.split_once('/').map_or(path, |(_, rest)| rest);
                    (
                        stem.to_owned(),
                        page["title"].to_string(),
                        page["properties"].to_string(),
                    )
                })
                .collect();
            found.sort();
            found
        };
        assert_eq!(
            below(&after, id),
            below(&control_mirror, &made_id),
            "{name}"
        );
        let templates_of = |mirror: &[Value], database: &str| {
            let mut titles: Vec<String> = mirror
                .iter()
                .filter(|p| p["extra"]["templateFor"] == json!(database))
                .map(|p| p["title"].to_string())
                .collect();
            titles.sort();
            titles
        };
        assert_eq!(
            templates_of(&after, id),
            templates_of(&control_mirror, &made_id),
            "{name}"
        );
        // and its links name its own pages
        let own = instance(&after, id);
        for page_id in &own {
            for target in linked(&handle, page_id) {
                assert!(
                    own.contains(&target),
                    "{name}: a link of {page_id} leaves the page for {target}"
                );
            }
        }
    }
    assert_eq!(
        after
            .iter()
            .filter(|page| page["kind"] == "templates")
            .count(),
        1
    );
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(control_root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_write_that_fails_while_a_page_is_filled_leaves_the_page_empty_and_removes_what_was_made() {
    use std::os::unix::fs::PermissionsExt;
    // the Templates folder cannot be written: the rows are made and the template is refused, then the page is untouched
    let (handle, root) = fixture(&[
        (
            "Templates.md",
            format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
        ),
        ("Templates/.keep", String::new()),
        ("Untitled.md", format!("---\nid: \"{EMPTY}\"\n---\n")),
    ]);
    let locked = root.join("vault/Templates");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(locked.join("probe"), "x").is_ok() {
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let before = page_tuples(&mirror(&handle));
    let result = apply_starter(&handle, EMPTY, small_starter());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(result["ok"], false, "{result}");
    assert_eq!(
        fs::read_to_string(root.join("vault/Untitled.md")).unwrap(),
        format!("---\nid: \"{EMPTY}\"\n---\n")
    );
    assert!(
        !root.join("vault/Untitled").exists(),
        "the rows are removed with their folder"
    );
    assert_eq!(page_tuples(&mirror(&handle)), before);
    // once the folder can be written the same starter fills the page, so the refusal was the folder's
    let again = apply_starter(&handle, EMPTY, small_starter());
    assert_eq!(again["ok"], true, "{again}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_page_made_and_filled_in_one_batch_is_filled_in_place() {
    // the shell's New page and the strip's choice are two batches; the same two commands in one batch behave the same
    let (handle, root) = fixture(&apply_files()[..4]);
    let result = run(
        &handle,
        json!([
            {"type": "page.create", "id": EMPTY, "parentId": HOME, "now": NOW, "title": "Untitled"},
            {"type": "page.applyTemplate", "id": EMPTY, "templateId": MEETING, "now": NOW, "tzOffsetMinutes": 540},
        ]),
    );
    assert_eq!(result["ok"], true, "{result}");
    let mirror = mirror(&handle);
    let page = entry(&mirror, EMPTY);
    assert_eq!(
        (
            page["path"].clone(),
            page["parent"].clone(),
            page["title"].clone()
        ),
        (json!("Home/Untitled.md"), json!(HOME), json!("Meeting"))
    );
    assert_eq!(children(&mirror, EMPTY).len(), 1);
    fs::remove_dir_all(root).unwrap();
}
