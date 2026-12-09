//! `templates.runDue` through `execute`, against a vault on disk.

use crate::VaultHandle;
use basa_vault::session::OpenOptions;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// 2026-11-18 (a Wednesday) 03:00 UTC, 12:00 in Seoul.
const NOW: i64 = 1_794_970_800_000;
const TPLS: &str = "Tp3_x9Lm-0aBcD2e";
const REVIEW: &str = "Rv3_x9Lm-0aBcD2e";
const AGENDA: &str = "Ag3_x9Lm-0aBcD2e";
const WORK: &str = "Wk3_x9Lm-0aBcD2e";
const TRACKER: &str = "Tr3_x9Lm-0aBcD2e";
const STANDUP: &str = "Su3_x9Lm-0aBcD2e";

fn fixture(files: &[(&str, String)]) -> (Arc<VaultHandle>, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "basa-repeat-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(root.join("vault")).unwrap();
    for (path, text) in files {
        let file = root.join("vault").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    (open(&root), root)
}

fn open(root: &Path) -> Arc<VaultHandle> {
    VaultHandle::open_with(
        root.join("vault").to_str().unwrap(),
        OpenOptions {
            state_root: Some(root.join("state")),
        },
    )
    .unwrap()
}

/// Runs `templates.runDue` for the local day `today` and returns the whole `commandResult`.
fn run_due(handle: &VaultHandle, today: &str) -> Value {
    let command =
        json!({"type": "templates.runDue", "today": today, "now": NOW, "tzOffsetMinutes": 540});
    let request =
        json!({"type": "execute", "commandId": "test", "commands": [command], "bases": {}});
    serde_json::from_str(&crate::commands::execute(
        &handle.shared,
        request.to_string(),
    ))
    .unwrap()
}

fn made(result: &Value) -> Vec<String> {
    result["repeat"]["made"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["title"].as_str().unwrap().to_owned())
        .collect()
}

fn recorded(result: &Value) -> usize {
    result["repeat"]["recorded"].as_array().unwrap().len()
}

/// Templates page, a weekly template `Review` with one subpage `Agenda` that the template's body links to, and the page Work.
fn files() -> Vec<(&'static str, String)> {
    vec![
        (
            "Templates.md",
            format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
        ),
        (
            "Templates/Review.md",
            format!(
                "---\nid: \"{REVIEW}\"\ntitle: \"Review {{{{date}}}}\"\nrepeat: weekly\nrepeat-into: \"[[Work]]\"\nnote: kept\n---\nWeek of {{{{date}}}}\n\n[[Agenda]]\n"
            ),
        ),
        (
            "Templates/Review/Agenda.md",
            format!("---\nid: \"{AGENDA}\"\n---\nAgenda for {{{{title}}}}\n"),
        ),
        ("Work.md", format!("---\nid: \"{WORK}\"\n---\nwork\n")),
    ]
}

fn read(root: &Path, path: &str) -> String {
    fs::read_to_string(root.join("vault").join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn exists(root: &Path, path: &str) -> bool {
    root.join("vault").join(path).exists()
}

fn mirror(handle: &VaultHandle) -> Vec<Value> {
    serde_json::from_str(&handle.mirror_json()).unwrap()
}

/// The page files directly under `Work/`, sorted.
fn work_pages(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root.join("vault/Work"))
        .map(|dir| {
            dir.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".md"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn repeat_run_twice_on_one_day_makes_one_page_and_the_next_week_a_second() {
    let (handle, root) = fixture(&files());
    let first = run_due(&handle, "2026-11-18");
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(made(&first), ["Review 2026-11-18"]);
    assert_eq!(work_pages(&root), ["Review 2026-11-18.md"]);
    let page = read(&root, "Work/Review 2026-11-18.md");
    // the marker names the template and the period; the copy repeats nothing and is not a template
    assert!(page.contains(&format!("repeat-of: {REVIEW}")), "{page}");
    assert!(
        page.contains("repeat-period:") && page.contains("2026-11-16"),
        "{page}"
    );
    assert!(
        !page.contains("repeat:") && !page.contains("repeat-into") && !page.contains("repeat-last"),
        "{page}"
    );
    assert!(
        page.contains("note: kept") && page.contains("Week of 2026-11-18"),
        "{page}"
    );
    // the template records the period and is otherwise as it was
    let template = read(&root, "Templates/Review.md");
    assert!(
        template.contains("repeat-last:") && template.contains("2026-11-16"),
        "{template}"
    );
    // The link may be written as a path because the copy has a subpage with the same name.
    // Which equal name resolves first depends on the vault's ids.
    assert!(
        template.contains("repeat: weekly")
            && (template.contains("[[Agenda]]") || template.contains("Templates/Review/Agenda")),
        "{template}"
    );

    // the same day again: nothing
    let again = run_due(&handle, "2026-11-18");
    assert_eq!(
        (again["ok"].clone(), made(&again), recorded(&again)),
        (json!(true), vec![], 0),
        "{again}"
    );
    // the same week on another day: nothing
    assert!(made(&run_due(&handle, "2026-11-22")).is_empty());
    assert_eq!(work_pages(&root), ["Review 2026-11-18.md"]);

    // the next week: a second page, in its own period
    let next = run_due(&handle, "2026-11-23");
    assert_eq!(made(&next), ["Review 2026-11-18"], "{next}");
    assert_eq!(
        work_pages(&root),
        ["Review 2026-11-18 2.md", "Review 2026-11-18.md"]
    );
    assert!(read(&root, "Work/Review 2026-11-18 2.md").contains("2026-11-23"));
    assert!(
        read(&root, "Templates/Review.md").contains("repeat-last: \"2026-11-23\"")
            || read(&root, "Templates/Review.md").contains("repeat-last: 2026-11-23")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repeat_run_a_crash_after_the_root_and_before_repeat_last_is_recovered_by_the_marker() {
    let (handle, root) = fixture(&files());
    assert_eq!(made(&run_due(&handle, "2026-11-18")).len(), 1);
    drop(handle);
    // the crash: the page exists, `repeat-last` was never written
    let path = root.join("vault/Templates/Review.md");
    let text = fs::read_to_string(&path).unwrap();
    let without: String = text
        .lines()
        .filter(|line| !line.starts_with("repeat-last"))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_ne!(text, without);
    fs::write(&path, without).unwrap();

    let handle = open(&root);
    let result = run_due(&handle, "2026-11-18");
    assert_eq!(result["ok"], true, "{result}");
    assert!(made(&result).is_empty(), "no second page: {result}");
    assert_eq!(recorded(&result), 1, "{result}");
    assert_eq!(work_pages(&root), ["Review 2026-11-18.md"]);
    assert!(
        read(&root, "Templates/Review.md").contains("repeat-last"),
        "the period is recorded again"
    );
    // and it stays recorded
    let after = run_due(&handle, "2026-11-18");
    assert_eq!((made(&after).len(), recorded(&after)), (0, 0));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repeat_run_a_page_another_device_made_stops_a_new_one() {
    let mut files = files();
    // a page that synced in with the marker of this template and of the period `2026-11-16`
    files.push((
        "Work/Made elsewhere.md",
        format!("---\nid: \"Me3_x9Lm-0aBcD2e\"\nrepeat-of: {REVIEW}\nrepeat-period: \"2026-11-16\"\n---\nmade on another device\n"),
    ));
    let (handle, root) = fixture(&files);
    let result = run_due(&handle, "2026-11-18");
    assert_eq!(result["ok"], true, "{result}");
    assert!(made(&result).is_empty(), "{result}");
    assert_eq!(
        result["repeat"]["recorded"][0]["pageId"], "Me3_x9Lm-0aBcD2e",
        "{result}"
    );
    assert_eq!(work_pages(&root), ["Made elsewhere.md"]);
    assert!(read(&root, "Templates/Review.md").contains("repeat-last"));

    // a marker of another period does not stop the new week
    assert_eq!(made(&run_due(&handle, "2026-11-23")).len(), 1);
    assert_eq!(work_pages(&root).len(), 2);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repeat_run_makes_the_subpages_first_and_the_copy_links_to_its_own_subpage() {
    let (handle, root) = fixture(&files());
    let result = run_due(&handle, "2026-11-18");
    assert_eq!(result["ok"], true, "{result}");
    let copy = read(&root, "Work/Review 2026-11-18.md");
    let agenda = read(&root, "Work/Review 2026-11-18/Agenda.md");
    assert!(agenda.contains("Agenda for Review 2026-11-18"), "{agenda}");
    // the template and its subpage are untouched, and the copy of the subpage has an id of its own
    assert_eq!(
        read(&root, "Templates/Review/Agenda.md"),
        format!("---\nid: \"{AGENDA}\"\n---\nAgenda for {{{{title}}}}\n")
    );
    assert!(!agenda.contains(AGENDA), "{agenda}");
    // `[[Agenda]]` now names two pages: the copy's link names the copy's
    let pages = mirror(&handle);
    let made_id = result["repeat"]["made"][0]["pageId"].as_str().unwrap();
    let sub = pages
        .iter()
        .find(|p| p["path"] == "Work/Review 2026-11-18/Agenda.md")
        .expect("the subpage is in the index");
    assert_eq!(sub["parent"], made_id);
    assert!(
        copy.contains("Work/Review 2026-11-18/Agenda") && !copy.contains("Templates/"),
        "{copy}"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repeat_run_reports_a_skipped_template_and_the_orphans_of_a_crash_before_the_root() {
    let mut files = files();
    // a crash before the root left the subpage of an earlier week behind, with no page file next to its folder
    files.push((
        "Work/Review 2026-11-11/Agenda.md",
        "---\nid: \"Or3_x9Lm-0aBcD2e\"\n---\nleft behind\n".into(),
    ));
    // a template that repeats into a page that is not there
    files.push((
        "Templates/Lost.md",
        "---\nid: \"Lo3_x9Lm-0aBcD2e\"\nrepeat: daily\nrepeat-into: \"[[Nowhere]]\"\n---\nlost\n"
            .to_string(),
    ));
    let (handle, root) = fixture(&files);
    let result = run_due(&handle, "2026-11-18");
    assert_eq!(
        result["ok"], true,
        "a skipped template is reported, not a failure: {result}"
    );
    assert_eq!(made(&result), ["Review 2026-11-18"], "{result}");
    assert_eq!(
        result["repeat"]["skipped"],
        json!([{"templateId": "Lo3_x9Lm-0aBcD2e", "reason": "repeat_into_missing"}]),
        "{result}"
    );
    let orphans = result["repeat"]["repeatOrphans"].as_array().unwrap();
    assert_eq!(orphans.len(), 1, "{result}");
    assert_eq!(
        (orphans[0]["path"].clone(), orphans[0]["templateId"].clone()),
        (json!("Work/Review 2026-11-11"), json!(REVIEW))
    );
    // the orphan is neither reused nor removed
    assert!(exists(&root, "Work/Review 2026-11-11/Agenda.md"));
    assert!(
        !read(&root, "Templates/Lost.md").contains("repeat-last"),
        "a skipped template tries again next time"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repeat_run_a_template_of_a_database_makes_a_row_with_its_values() {
    let files = vec![
        (
            "Templates.md",
            format!("---\nid: \"{TPLS}\"\nkind: templates\n---\n"),
        ),
        (
            "Tracker.md",
            format!(
                "---\nid: \"{TRACKER}\"\nkind: database\ndatabase:\n  properties:\n    - {{id: p1, name: Status, type: text}}\n  views: []\n---\n"
            ),
        ),
        (
            "Templates/Standup.md",
            format!(
                "---\nid: \"{STANDUP}\"\ntemplateFor: \"{TRACKER}\"\nrepeat: daily\nStatus: \"Open on {{{{date}}}}\"\n---\nNotes\n"
            ),
        ),
    ];
    let (handle, root) = fixture(&files);
    let result = run_due(&handle, "2026-11-18");
    assert_eq!(result["ok"], true, "{result}");
    let row = read(&root, "Tracker/Standup.md");
    assert!(
        !row.contains("templateFor") && !row.contains("repeat:"),
        "{row}"
    );
    let pages = mirror(&handle);
    let id = result["repeat"]["made"][0]["pageId"].as_str().unwrap();
    let page = pages.iter().find(|p| p["id"] == id).unwrap();
    assert_eq!(
        (page["parent"].clone(), page["properties"].clone()),
        (json!(TRACKER), json!({"p1": "Open on 2026-11-18"}))
    );
    // a daily template makes one row per day
    assert!(made(&run_due(&handle, "2026-11-18")).is_empty());
    assert_eq!(made(&run_due(&handle, "2026-11-19")).len(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repeat_run_a_day_that_is_not_a_date_is_refused_and_nothing_is_made() {
    let (handle, root) = fixture(&files());
    let result = run_due(&handle, "2026-02-30");
    assert_eq!(result["ok"], false, "{result}");
    assert!(
        result["error"].as_str().unwrap().contains("YYYY-MM-DD"),
        "{result}"
    );
    assert!(work_pages(&root).is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn repeat_run_in_a_vault_with_nothing_that_repeats_is_an_empty_report() {
    let (handle, root) = fixture(&[(
        "Plain.md",
        "---\nid: \"Pl3_x9Lm-0aBcD2e\"\n---\nplain\n".into(),
    )]);
    let result = run_due(&handle, "2026-11-18");
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(
        result["repeat"],
        json!({"made": [], "recorded": [], "skipped": [], "failed": [], "repeatOrphans": []})
    );
    fs::remove_dir_all(root).unwrap();
}
