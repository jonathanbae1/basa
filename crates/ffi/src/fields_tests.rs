//! `page.setIcon`, `page.setCover`, `page.setFavorite`, `task.setChecked` and `page.linkMention` through `execute` on
//! real vault folders, and the list reads `tags`, `pages_with_tag`, `tasks`, `favorites` and `unlinked_mentions`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use basa_vault::session::OpenOptions;
use serde_json::{Value, json};

use super::*;

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Folder {
    root: PathBuf,
}

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        let root = std::env::temp_dir().join(format!(
            "basa-fields-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for (name, text) in files {
            let path = root.join("vault").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::create_dir_all(root.join("vault")).unwrap();
        Folder { root }
    }

    fn vault(&self) -> PathBuf {
        self.root.join("vault")
    }

    /// A fresh scan of the folder, as the next launch sees it.
    fn open(&self) -> Arc<VaultHandle> {
        let state = self
            .root
            .join(format!("state-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        VaultHandle::open_with(
            self.vault().to_str().unwrap(),
            OpenOptions {
                state_root: Some(state),
            },
        )
        .unwrap()
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.vault().join(name)).unwrap()
    }

    fn copy_to(&self, other: &Path) {
        fn walk(from: &Path, to: &Path) {
            fs::create_dir_all(to).unwrap();
            for entry in fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let dest = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), &dest);
                } else {
                    fs::copy(entry.path(), dest).unwrap();
                }
            }
        }
        walk(&self.vault(), &other.join("vault"));
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn page(id: &str, extra: &str, body: &str) -> String {
    format!("---\nid: \"{id}\"\n{extra}---\n{body}")
}

fn run(handle: &VaultHandle, commands: Value) -> Value {
    run_with(handle, commands, json!({}))
}

fn run_with(handle: &VaultHandle, commands: Value, bases: Value) -> Value {
    let request =
        json!({"type": "execute", "commandId": "t", "commands": commands, "bases": bases});
    serde_json::from_str(&handle.execute(request.to_string())).unwrap()
}

fn star(id: &str, index: Option<usize>) -> Value {
    match index {
        Some(index) => {
            json!({"type": "page.setFavorite", "id": id, "favorite": true, "index": index})
        }
        None => json!({"type": "page.setFavorite", "id": id, "favorite": true}),
    }
}

#[test]
fn workspace_folder_survives_reopen_without_reclassifying_pages_with_children() {
    let folder = Folder::new(&[
        ("Notes.md", &page("notes", "author: Ada\n", "My notes\n")),
        ("Notes/Sub.md", &page("sub", "", "Content\n")),
    ]);
    let handle = folder.open();
    let set =
        |id: &str, folder: bool| json!({"type":"page.setFolder","id":id,"folder":folder,"now":1});
    assert!(!handle.page_tree()[0].is_folder);
    ok(&run(&handle, json!([set("notes", true)])));
    assert!(folder.open().page_tree()[0].is_folder);
    ok(&run(&handle, json!([set("notes", false)])));
    assert_eq!(
        folder.read("Notes.md"),
        page("notes", "author: Ada\n", "My notes\n")
    );
    ok(&run_with(
        &handle,
        json!([{"type":"page.create","id":"folder","title":"Plans","parentId":null,"now":1},set("folder",true)]),
        json!({"folder":null}),
    ));
    assert!(
        folder
            .open()
            .page_tree()
            .iter()
            .any(|p| p.id == "folder" && p.is_folder)
    );
}

fn node(handle: &VaultHandle, title: &str) -> FfiPageNode {
    handle
        .page_tree()
        .into_iter()
        .find(|p| p.title == title)
        .unwrap()
}

#[test]
fn folder_only_page_gets_its_marker_so_another_device_reads_the_same_page() {
    let folder = Folder::new(&[("Plans/Sub.md", &page("sub", "", "Content\n"))]);
    let first = folder.open();
    let second = folder.open();
    let (a, b) = (node(&first, "Plans"), node(&second, "Plans"));
    assert!(!a.has_file && a.is_folder);
    assert!(
        !folder.vault().join("Plans.md").exists(),
        "scanning writes nothing"
    );
    let set = json!({"type":"page.setFolder","id":a.id,"folder":true,"now":1});
    let result = run(&first, json!([set]));
    ok(&result);
    assert_eq!(result["writePaths"], json!(["Plans.md"]));
    let marker = folder.read("Plans.md");
    assert!(
        marker.starts_with("---\n") && marker.ends_with("---\n"),
        "{marker:?}"
    );
    assert!(
        marker.contains(&a.id) && marker.contains("basaFolder: true"),
        "{marker:?}"
    );
    // the page keeps its id and its child
    let after = node(&first, "Plans");
    assert_eq!((after.id.as_str(), after.has_file), (a.id.as_str(), true));
    assert_eq!(
        node(&first, "Sub").parent_id.as_deref(),
        Some(a.id.as_str())
    );
    // a device that scans afterwards reads the id from the file, not one of its own
    let third = folder.open();
    let c = node(&third, "Plans");
    assert_eq!(
        (c.id.as_str(), c.has_file, c.is_folder),
        (a.id.as_str(), true, true)
    );
    assert_eq!(
        node(&third, "Sub").parent_id.as_deref(),
        Some(a.id.as_str())
    );
    // the second open still believes the page has no file: its write must not replace the marker
    let lost = run(
        &second,
        json!([{"type":"page.setFolder","id":b.id,"folder":true,"now":2}]),
    );
    assert_eq!(lost["ok"], false, "{lost}");
    assert_eq!(folder.read("Plans.md"), marker);
    assert_eq!(fs::read_dir(folder.vault()).unwrap().count(), 2);
}

#[test]
fn folder_marker_creation_never_overwrites_a_file_that_appeared() {
    let folder = Folder::new(&[("Plans/Sub.md", &page("sub", "", "Content\n"))]);
    let handle = folder.open();
    let id = node(&handle, "Plans").id;
    let theirs = page("remote", "", "kept\n");
    fs::write(folder.vault().join("Plans.md"), &theirs).unwrap();
    let result = run(
        &handle,
        json!([{"type":"page.setFolder","id":id,"folder":true,"now":1}]),
    );
    assert_eq!(result["ok"], false, "{result}");
    assert_eq!(folder.read("Plans.md"), theirs);
}

#[test]
fn clearing_a_folder_only_page_still_has_no_file_to_patch() {
    let folder = Folder::new(&[("Plans/Sub.md", &page("sub", "", "Content\n"))]);
    let handle = folder.open();
    let id = node(&handle, "Plans").id;
    let result = run(
        &handle,
        json!([{"type":"page.setFolder","id":id,"folder":false,"now":1}]),
    );
    assert_eq!(result["ok"], false, "{result}");
    assert!(!folder.vault().join("Plans.md").exists());
}

fn favorite_ids(handle: &VaultHandle) -> Vec<String> {
    handle.favorites().into_iter().map(|p| p.id).collect()
}

fn ok(result: &Value) {
    assert_eq!(result["ok"], json!(true), "{result}");
}

// ---------------------------------------------------------------- icon and cover

#[test]
fn icon_and_cover_change_exactly_their_own_frontmatter_line() {
    let before = page("pa", "status: draft # keep\n", "# Heading\n\nbody  \n");
    let folder = Folder::new(&[("A.md", &before)]);
    let handle = folder.open();
    let set = |kind: &str, value: Value| {
        let mut command = json!({"type": kind, "id": "pa", "now": 1});
        command[if kind == "page.setIcon" {
            "icon"
        } else {
            "cover"
        }] = value;
        command
    };

    let result = run(&handle, json!([set("page.setIcon", json!("🌱"))]));
    ok(&result);
    assert_eq!(result["writePaths"], json!(["A.md"]));
    let with_icon = folder.read("A.md");
    assert_eq!(
        with_icon,
        page(
            "pa",
            "status: draft # keep\nicon: 🌱\n",
            "# Heading\n\nbody  \n"
        )
    );
    assert_eq!(handle.page_tree()[0].icon.as_deref(), Some("🌱"));

    ok(&run(
        &handle,
        json!([set("page.setCover", json!("gradient-4"))]),
    ));
    assert_eq!(handle.page_cover("pa").as_deref(), Some("gradient-4"));
    assert_eq!(
        folder.read("A.md"),
        page(
            "pa",
            "status: draft # keep\nicon: 🌱\ncover: gradient-4\n",
            "# Heading\n\nbody  \n"
        )
    );

    ok(&run(
        &handle,
        json!([
            set("page.setIcon", Value::Null),
            set("page.setCover", Value::Null)
        ]),
    ));
    assert_eq!(folder.read("A.md"), before);
    assert_eq!(handle.page_tree()[0].icon, None);
    assert_eq!(handle.page_cover("pa"), None);

    // a refusal stops the batch and says which command
    let result = run(
        &handle,
        json!([
            set("page.setIcon", json!("🌱")),
            set("page.setCover", json!("https://x.test/a.png")),
            set("page.setIcon", Value::Null)
        ]),
    );
    assert_eq!(result["ok"], json!(false));
    assert_eq!(result["failedIndex"], json!(1));
    assert_eq!(
        folder.read("A.md"),
        page(
            "pa",
            "status: draft # keep\nicon: 🌱\n",
            "# Heading\n\nbody  \n"
        )
    );
}

// ---------------------------------------------------------------- favorites

fn three_pages() -> Folder {
    Folder::new(&[
        ("A.md", &page("pa", "", "a\n")),
        ("B.md", &page("pb", "", "b\n")),
        ("C.md", &page("pc", "", "c\n")),
    ])
}

#[test]
fn starring_three_pages_and_moving_one_to_the_front_orders_the_favorites_after_a_rescan() {
    let folder = three_pages();
    let handle = folder.open();
    assert!(handle.favorites().is_empty());
    for id in ["pa", "pb", "pc"] {
        ok(&run(&handle, json!([star(id, None)])));
    }
    assert_eq!(favorite_ids(&handle), ["pa", "pb", "pc"]);
    assert_eq!(folder.read("A.md"), page("pa", "favorite: \"i\"\n", "a\n"));

    // pc to the front: between(None, "i") and no other file changes
    let before_b = folder.read("B.md");
    let result = run(&handle, json!([star("pc", Some(0))]));
    ok(&result);
    assert_eq!(result["writePaths"], json!(["C.md"]));
    assert_eq!(folder.read("B.md"), before_b);
    assert_eq!(favorite_ids(&handle), ["pc", "pa", "pb"]);
    assert_eq!(folder.read("C.md"), page("pc", "favorite: \"h\"\n", "c\n"));

    // a rescan reads the same order from the files
    let reopened = folder.open();
    assert_eq!(favorite_ids(&reopened), ["pc", "pa", "pb"]);
    let first = &reopened.favorites()[0];
    assert_eq!((first.title.as_str(), first.path.len()), ("C", 0));

    // between two favorites
    ok(&run(&reopened, json!([star("pa", Some(2))])));
    assert_eq!(favorite_ids(&folder.open()), ["pc", "pb", "pa"]);
}

#[test]
fn unstarring_removes_the_key_and_the_flag() {
    let folder = three_pages();
    let handle = folder.open();
    for id in ["pa", "pb"] {
        ok(&run(&handle, json!([star(id, None)])));
    }
    ok(&run(
        &handle,
        json!([{"type": "page.setFavorite", "id": "pa", "favorite": false}]),
    ));
    assert_eq!(folder.read("A.md"), page("pa", "", "a\n"));
    assert_eq!(favorite_ids(&handle), ["pb"]);
    assert_eq!(favorite_ids(&folder.open()), ["pb"]);
    let mirror: Value = serde_json::from_str(&handle.mirror_json()).unwrap();
    let flags: Vec<(&str, bool)> = mirror
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["favorite"].as_bool().unwrap()))
        .collect();
    assert_eq!(flags, [("pa", false), ("pb", true), ("pc", false)]);
    // unstarring a page that is not starred writes nothing
    let result = run(
        &handle,
        json!([{"type": "page.setFavorite", "id": "pc", "favorite": false}]),
    );
    ok(&result);
    assert_eq!(result["writePaths"], json!([]));
}

#[test]
fn two_devices_that_starred_different_pages_keep_both_and_a_tie_breaks_by_id() {
    let base = three_pages();
    let device_two = std::env::temp_dir().join(format!(
        "basa-fields-dev2-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    base.copy_to(&device_two);
    let two = Folder { root: device_two };

    // each device starred one page while nothing was starred: both keys are "i"
    ok(&run(&base.open(), json!([star("pa", None)])));
    ok(&run(&two.open(), json!([star("pb", None)])));
    // sync: each side's changed file reaches the other (the other side did not touch it)
    fs::copy(base.vault().join("A.md"), two.vault().join("A.md")).unwrap();
    fs::copy(two.vault().join("B.md"), base.vault().join("B.md")).unwrap();
    for folder in [&base, &two] {
        let handle = folder.open();
        assert_eq!(favorite_ids(&handle), ["pa", "pb"], "equal keys sort by id");
    }

    // the next placement that sits between the tie renumbers it
    let handle = two.open();
    let result = run(&handle, json!([star("pc", Some(1))]));
    ok(&result);
    assert_eq!(favorite_ids(&handle), ["pa", "pc", "pb"]);
    assert_eq!(favorite_ids(&two.open()), ["pa", "pc", "pb"]);
    // the tie renumbers all three: every favorite's key changes from the tied "i"
    let mut written: Vec<Value> = result["writePaths"].as_array().unwrap().clone();
    written.sort_by_key(|v| v.as_str().unwrap().to_owned());
    assert_eq!(written, [json!("A.md"), json!("B.md"), json!("C.md")]);
    let keys = basa_core::order_key::spread(3);
    assert_eq!(
        two.read("A.md"),
        page("pa", &format!("favorite: \"{}\"\n", keys[0]), "a\n")
    );
    assert_eq!(
        two.read("C.md"),
        page("pc", &format!("favorite: \"{}\"\n", keys[1]), "c\n")
    );
    assert_eq!(
        two.read("B.md"),
        page("pb", &format!("favorite: \"{}\"\n", keys[2]), "b\n")
    );
    let _ = fs::remove_dir_all(&base.root);
}

#[test]
fn a_star_built_on_an_older_revision_merges_with_a_body_edit_made_since() {
    let folder = Folder::new(&[("A.md", &page("pa", "", "a\n"))]);
    let handle = folder.open();
    let read = handle.read_page("pa".into()).unwrap();
    // another device's edit reaches the file after the editor read it
    fs::write(
        folder.vault().join("A.md"),
        page("pa", "", "a, edited elsewhere\n"),
    )
    .unwrap();
    let result = run_with(
        &handle,
        json!([star("pa", None)]),
        json!({"pa": read.revision}),
    );
    ok(&result);
    assert_eq!(
        folder.read("A.md"),
        page("pa", "favorite: \"i\"\n", "a, edited elsewhere\n")
    );
}

#[test]
fn a_star_merges_with_an_icon_set_on_the_same_page_since_the_editor_read_it() {
    let folder = Folder::new(&[("A.md", &page("pa", "", "a\n"))]);
    let handle = folder.open();
    let read = handle.read_page("pa".into()).unwrap();
    ok(&run(
        &handle,
        json!([{"type": "page.setIcon", "id": "pa", "icon": "🌱", "now": 1}]),
    ));
    let result = run_with(
        &handle,
        json!([star("pa", None)]),
        json!({"pa": read.revision}),
    );
    ok(&result);
    assert_eq!(
        folder.read("A.md"),
        page("pa", "icon: 🌱\nfavorite: \"i\"\n", "a\n")
    );
}

#[test]
fn a_star_that_would_renumber_an_unwritable_favorite_is_refused_and_writes_nothing() {
    let folder = Folder::new(&[
        ("A.md", &page("pa", "favorite: \"i\"\n", "a\n")),
        ("B.md", &page("pb", "favorite: \"i\"\n", "b\n")),
        ("C.md", &page("pc", "", "c\n")),
    ]);
    let handle = folder.open();
    // pb's frontmatter becomes unreadable after the scan
    fs::write(folder.vault().join("B.md"), "---\n: [\n---\nb\n").unwrap();
    let before = (folder.read("A.md"), folder.read("C.md"));
    let result = run(&handle, json!([star("pc", Some(1))]));
    assert_eq!(result["ok"], json!(false), "{result}");
    assert_eq!((folder.read("A.md"), folder.read("C.md")), before);
}

#[test]
fn an_invalid_favorite_value_is_not_a_favorite() {
    let folder = Folder::new(&[
        ("A.md", &page("pa", "favorite: true\n", "a\n")),
        ("B.md", &page("pb", "favorite: \"Bad0\"\n", "b\n")),
        ("C.md", &page("pc", "favorite: \"k\"\n", "c\n")),
    ]);
    assert_eq!(favorite_ids(&folder.open()), ["pc"]);
}

// ---------------------------------------------------------------- tasks

const TASKS: &str =
    "# List\n\n* [ ] one *em*   \n* [x] two\n  more\n\t* [ ] nested\n\ntext **b**   \n";

#[test]
fn rescheduling_requires_the_revision_that_identified_the_task() {
    let folder = Folder::new(&[("A.md", &page("pa", "", TASKS))]);
    let handle = folder.open();
    let read = handle.read_page("pa".into()).unwrap();
    let command =
        |date: &str| json!([{"type":"task.setDue","pageId":"pa","index":2,"due":date,"now":1}]);
    let bases = json!({"pa":read.revision});
    assert_eq!(run(&handle, command("2026-11-30"))["ok"], false);
    ok(&run_with(&handle, command("2026-11-30"), bases.clone()));
    let after = folder.read("A.md");
    assert!(after.contains("nested 📅 2026-11-30"));
    assert_eq!(run_with(&handle, command("2026-12-01"), bases)["ok"], false);
    assert_eq!(folder.read("A.md"), after);
}

#[test]
fn checking_a_task_flips_one_checkbox_byte_and_nothing_else() {
    let folder = Folder::new(&[("A.md", &page("pa", "", TASKS))]);
    let handle = folder.open();
    let before = folder.read("A.md");
    let check = |index: usize, checked: bool| json!({"type": "task.setChecked", "pageId": "pa", "index": index, "checked": checked, "now": 1});

    ok(&run(&handle, json!([check(0, true)])));
    let after = folder.read("A.md");
    let differing: Vec<usize> = (0..before.len())
        .filter(|i| before.as_bytes()[*i] != after.as_bytes()[*i])
        .collect();
    assert_eq!(after.len(), before.len());
    assert_eq!(differing, [before.find("[ ] one").unwrap() + 1]);
    assert_eq!(after.replace("[x] one", "[ ] one"), before);

    ok(&run(&handle, json!([check(1, false), check(2, true)])));
    assert_eq!(
        folder.read("A.md"),
        before
            .replace("[ ] one", "[x] one")
            .replace("[x] two", "[ ] two")
            .replace("[ ] nested", "[x] nested")
    );

    // already in the asked state: nothing is written
    let result = run(&handle, json!([check(2, true)]));
    ok(&result);
    assert_eq!(result["writePaths"], json!([]));

    // no such task: refused, nothing changes
    let kept = folder.read("A.md");
    let result = run(&handle, json!([check(3, true)]));
    assert_eq!(result["ok"], json!(false));
    assert_eq!(result["failedIndex"], json!(0));
    assert!(
        result["error"].as_str().unwrap().contains("no task 3"),
        "{result}"
    );
    assert_eq!(folder.read("A.md"), kept);

    // the list read follows the file
    let listed: Vec<(u32, bool)> = handle
        .tasks()
        .iter()
        .map(|t| (t.index, t.checked))
        .collect();
    assert_eq!(listed, [(0, true), (1, false), (2, true)]);
}

#[test]
fn a_reminder_time_is_separate_and_checklist_items_are_not_listed() {
    let folder = Folder::new(&[(
        "A.md",
        &page(
            "pa",
            "",
            "- [ ] Call 📅 2026-11-20 09:30\n\n+ [ ] Socks 📅 2026-11-21\n\n- [ ] Pay 📅 2026-11-22\n",
        ),
    )]);
    let handle = folder.open();
    let rows: Vec<_> = handle
        .tasks()
        .into_iter()
        .map(|t| (t.index, t.text, t.due, t.remind_at))
        .collect();
    assert_eq!(
        rows,
        [
            (
                0,
                "Call".to_string(),
                Some("2026-11-20".to_string()),
                Some("09:30".to_string())
            ),
            (2, "Pay".to_string(), Some("2026-11-22".to_string()), None),
        ]
    );
}

#[test]
fn hidden_tasks_keep_reminders_but_templates_and_completed_tasks_do_not() {
    let timed = "- [ ] Call \u{1f4c5} 2027-06-01 09:00\n- [x] Sent \u{1f4c5} 2027-06-01 10:00\n- [ ] Read \u{1f4c5} 2027-06-01\n";
    let folder = Folder::new(&[
        ("A.md", &page("pa", "hideTasks: true\n", "")),
        ("A/Child.md", &page("child", "", timed)),
        ("Templates.md", &page("templates", "kind: templates\n", "")),
        ("Templates/Copy.md", &page("copy", "", timed)),
    ]);
    let handle = folder.open();
    assert!(handle.tasks().is_empty());
    let reminders = handle.reminders();
    assert_eq!(reminders.len(), 1);
    assert_eq!(reminders[0].page_id, "child");
    assert_eq!(reminders[0].remind_at.as_deref(), Some("09:00"));
}

#[test]
fn hidden_reminder_revision_binds_only_the_current_indexed_row() {
    let timed = "- [ ] Call 📅 2027-06-01 09:00\n- [x] Done 📅 2027-06-01 10:00\n";
    let folder = Folder::new(&[("A.md", &page("pa", "hideTasks: true\n", timed))]);
    let handle = folder.open();
    assert!(handle.tasks().is_empty());
    let reminder = handle.reminders().remove(0);
    assert!(handle.task_revision(reminder.clone()).is_some());

    // Every row, including the completed one, is readable for identity checks.
    let history: Vec<(u32, bool)> = handle
        .task_history()
        .into_iter()
        .map(|task| (task.index, task.checked))
        .collect();
    assert_eq!(history, [(0, false), (1, true)]);

    // A row inserted above shifts the index; the old snapshot can no longer bind.
    let inserted = "- [ ] New 📅 2027-06-01 08:00\n- [ ] Call 📅 2027-06-01 09:00\n- [x] Done 📅 2027-06-01 10:00\n";
    fs::write(
        folder.vault().join("A.md"),
        page("pa", "hideTasks: true\n", inserted),
    )
    .unwrap();
    let reopened = folder.open();
    assert!(reopened.task_revision(reminder).is_none());
}

#[test]
fn task_history_keeps_checked_rows_and_skips_templates() {
    let timed = "- [ ] Open 📅 2027-06-01 09:00\n- [x] Closed 📅 2027-06-01 10:00\n- [ ] No date\n";
    let folder = Folder::new(&[
        ("A.md", &page("pa", "", timed)),
        ("Templates.md", &page("templates", "kind: templates\n", "")),
        ("Templates/Copy.md", &page("copy", "", timed)),
    ]);
    let handle = folder.open();
    let rows: Vec<(String, u32, bool, Option<String>)> = handle
        .task_history()
        .into_iter()
        .map(|task| (task.page_id, task.index, task.checked, task.remind_at))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("pa".to_string(), 0, false, Some("09:00".to_string())),
            ("pa".to_string(), 1, true, Some("10:00".to_string())),
            ("pa".to_string(), 2, false, None),
        ]
    );
}

#[test]
fn task_dates_are_separate_and_checking_preserves_the_marker() {
    let folder = Folder::new(&[(
        "A.md",
        &page("pa", "", "- [ ] Call Meta 📅 2026-11-20\n- [ ] Undated\n"),
    )]);
    let handle = folder.open();
    let rows: Vec<_> = handle
        .tasks()
        .into_iter()
        .map(|t| (t.text, t.due))
        .collect();
    assert_eq!(
        rows,
        [
            ("Call Meta".to_string(), Some("2026-11-20".to_string())),
            ("Undated".to_string(), None),
        ]
    );
    let before = folder.read("A.md");
    ok(&run(
        &handle,
        json!([{"type": "task.setChecked", "pageId": "pa", "index": 0, "checked": true, "now": 1}]),
    ));
    assert_eq!(
        folder.read("A.md"),
        before.replace("[ ] Call Meta", "[x] Call Meta")
    );
    assert!(folder.read("A.md").contains("📅 2026-11-20"));
}

#[test]
fn checkbox_undo_never_reopens_the_wrong_row_after_an_external_insert() {
    let folder = Folder::new(&[("A.md", &page("pa", "", "- [x] First\n"))]);
    let handle = folder.open();
    let checked = handle.tasks();
    let bases = handle.task_bases(&checked).unwrap();
    let edited = page("pa", "", "- [x] Inserted\n- [x] First\n");
    fs::write(folder.vault().join("A.md"), &edited).unwrap();
    let reply = run_with(
        &handle,
        json!([{"type":"task.setChecked","pageId":"pa","index":0,"checked":false,"now":1}]),
        bases,
    );
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(folder.read("A.md"), edited);
    assert!(folder.open().task_bases(&checked).is_none());
}

#[test]
fn tasks_come_page_by_page_in_document_order_with_the_page_title_and_icon() {
    let folder = Folder::new(&[
        (
            "B.md",
            &page("pb", "icon: \"📌\"\n", "- [ ] b one\n- [x] b two\n"),
        ),
        (
            "A.md",
            &page(
                "pa",
                "",
                "intro\n\n- [x] a one\n\n```\n- [ ] not a task\n```\n\n- [ ] a two\n",
            ),
        ),
        ("C.md", &page("pc", "", "no tasks here\n")),
    ]);
    let handle = folder.open();
    let rows: Vec<(String, Option<String>, u32, String, bool)> = handle
        .tasks()
        .into_iter()
        .map(|t| (t.page_title, t.page_icon, t.index, t.text, t.checked))
        .collect();
    assert_eq!(
        rows,
        [
            ("A".to_string(), None, 0, "a one".to_string(), true),
            ("A".to_string(), None, 1, "a two".to_string(), false),
            (
                "B".to_string(),
                Some("📌".to_string()),
                0,
                "b one".to_string(),
                false
            ),
            (
                "B".to_string(),
                Some("📌".to_string()),
                1,
                "b two".to_string(),
                true
            ),
        ]
    );
}

#[test]
fn a_task_lists_its_own_tags_then_its_pages() {
    let folder = Folder::new(&[(
        "A.md",
        &page(
            "pa",
            "tags: [client]\n",
            "- [ ] Ship #work #Client\n- [ ] plain\n",
        ),
    )]);
    let handle = folder.open();
    let rows: Vec<(String, Vec<String>)> = handle
        .tasks()
        .into_iter()
        .map(|t| (t.text, t.tags))
        .collect();
    // the `#tags` of a task never reach its sibling: only the `tags:` property is the page's part
    assert_eq!(
        rows,
        [
            (
                "Ship #work #Client".to_string(),
                vec!["work".to_string(), "Client".to_string()]
            ),
            ("plain".to_string(), vec!["client".to_string()]),
        ]
    );
}

#[test]
fn a_task_reports_its_own_tags_and_its_pages_apart() {
    let folder = Folder::new(&[(
        "A.md",
        &page(
            "pa",
            "tags: [basa, local-ai, Basa]\n",
            "- [ ] Ship #work #basa\n- [ ] plain\n",
        ),
    )]);
    let handle = folder.open();
    let rows: Vec<(Vec<String>, Vec<String>)> = handle
        .tasks()
        .into_iter()
        .map(|t| (t.own_tags, t.page_tags))
        .collect();
    let page_tags = vec!["basa".to_string(), "local-ai".to_string()];
    assert_eq!(
        rows,
        [
            (
                vec!["work".to_string(), "basa".to_string()],
                page_tags.clone()
            ),
            (Vec::new(), page_tags),
        ]
    );
}

#[test]
fn tags_that_differ_only_in_case_are_one_tag_keeping_the_first_spelling() {
    let folder = Folder::new(&[(
        "A.md",
        &page(
            "pa",
            "tags: [Client, client, WORK]\n",
            "- [ ] Ship #Work #work #client\n",
        ),
    )]);
    let handle = folder.open();
    let task = handle.tasks().into_iter().next().unwrap();
    assert_eq!(task.own_tags, ["Work", "client"]);
    assert_eq!(task.page_tags, ["Client", "WORK"]);
    // the merged list agents read: the task's spellings first, nothing repeated in another case
    assert_eq!(task.tags, ["Work", "client"]);
}

// ---------------------------------------------------------------- tags

#[test]
fn tags_count_pages_as_list_tags_does_and_a_tag_view_includes_subtags() {
    let folder = Folder::new(&[
        ("A.md", &page("pa", "tags: [Work, home]\n", "text\n")),
        ("B.md", &page("pb", "", "an inline #work tag\n")),
        ("C.md", &page("pc", "tags: [work/garden]\n", "text\n")),
        (".trash/Gone.md", &page("pg", "tags: [work]\n", "text\n")),
    ]);
    let handle = folder.open();
    let tags: Vec<(String, u32)> = handle
        .tags()
        .into_iter()
        .map(|t| (t.name, t.count))
        .collect();
    assert_eq!(
        tags,
        [
            ("home".to_string(), 1),
            ("Work".to_string(), 2),
            ("work/garden".to_string(), 1)
        ]
    );
    // the same count the agent door reports: core's collect_tags over the same index
    let core = basa_core::tags::collect_tags(&lock(&handle.shared.vault).index().state);
    assert_eq!(
        core.iter()
            .map(|t| (t.tag.clone(), t.pages.len() as u32))
            .collect::<Vec<_>>(),
        tags
    );

    let mut tagged: Vec<String> = handle
        .pages_with_tag("work".into())
        .into_iter()
        .map(|p| p.id)
        .collect();
    tagged.sort();
    assert_eq!(tagged, ["pa", "pb", "pc"]);
    assert!(handle.pages_with_tag("garden".into()).is_empty());
    let one = &handle.pages_with_tag("Work/Garden".into())[0];
    assert_eq!((one.id.as_str(), one.title.as_str()), ("pc", "C"));
}

// ---------------------------------------------------------------- unlinked mentions

fn link_mention(mention: &FfiMention, target: &str) -> Value {
    json!({"type": "page.linkMention", "pageId": mention.source_id, "targetId": target,
        "block": mention.block, "from": mention.from, "to": mention.to, "text": mention.text, "now": 1})
}

#[test]
fn a_listed_mention_becomes_a_link_and_nothing_else_changes() {
    let source = page(
        "ps",
        "status: draft # keep\n",
        "# Heading\n\nFirst  paragraph.\n\nWe discussed NOTE and a notebook here.\n\n* item\n",
    );
    let other = page("po", "", "Nothing here.\n");
    let folder = Folder::new(&[
        ("Note.md", &page("pn", "", "The page.\n")),
        ("Source.md", &source),
        ("Other.md", &other),
    ]);
    let handle = folder.open();
    let hits = handle.unlinked_mentions("pn".into(), 10).unwrap();
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(
        (
            hit.source_id.as_str(),
            hit.title.as_str(),
            hit.text.as_str()
        ),
        ("ps", "Source", "NOTE")
    );
    assert_eq!(hit.snippet, "We discussed NOTE and a notebook here.");
    assert_eq!((hit.block, hit.from, hit.to), (2, 13, 17));

    let result = run(&handle, json!([link_mention(hit, "pn")]));
    ok(&result);
    assert_eq!(result["writePaths"], json!(["Source.md"]));
    assert_eq!(
        folder.read("Source.md"),
        source.replace("discussed NOTE and", "discussed [[Note|NOTE]] and")
    );
    assert_eq!(folder.read("Other.md"), other);
    assert!(
        handle
            .unlinked_mentions("pn".into(), 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(handle.backlinks("pn".into()).unwrap()[0].source_id, "ps");
    assert!(matches!(
        handle.unlinked_mentions("missing".into(), 10),
        Err(VaultError::PageNotFound { .. })
    ));
}

#[test]
fn a_mention_whose_text_changed_since_the_lookup_is_refused_and_writes_nothing() {
    let source = page("ps", "", "We discussed Note here.\n");
    let folder = Folder::new(&[
        ("Note.md", &page("pn", "", "The page.\n")),
        ("Source.md", &source),
    ]);
    let handle = folder.open();
    let hit = handle.unlinked_mentions("pn".into(), 10).unwrap().remove(0);
    let edited = page("ps", "", "We discussed Other here.\n");
    fs::write(folder.vault().join("Source.md"), &edited).unwrap();
    let result = run(&handle, json!([link_mention(&hit, "pn")]));
    assert_eq!(result["ok"], json!(false), "{result}");
    assert_eq!(result["failedIndex"], json!(0));
    assert_eq!(folder.read("Source.md"), edited);
}

#[test]
fn a_title_that_does_not_reach_the_page_alone_is_refused_rather_than_linked_to_a_guess() {
    let source = page("ps", "", "We discussed Note here.\n");
    // two pages titled Note, and a page titled Zed that the file name Note.md reaches
    let folder = Folder::new(&[
        ("A.md", &page("pa", "title: Note\n", "One.\n")),
        ("B.md", &page("pb", "title: Note\n", "Two.\n")),
        ("Note.md", &page("pz", "title: Zed\n", "Three.\n")),
        ("Source.md", &source),
    ]);
    let handle = folder.open();
    for target in ["pa", "pb"] {
        let hit = handle
            .unlinked_mentions(target.into(), 10)
            .unwrap()
            .remove(0);
        let result = run(&handle, json!([link_mention(&hit, target)]));
        assert_eq!(result["ok"], json!(false), "{result}");
    }
    assert_eq!(folder.read("Source.md"), source);
}

#[test]
fn a_title_that_the_vault_reaches_by_another_pages_file_name_is_refused() {
    let source = page("ps", "", "We discussed Note here.\n");
    let folder = Folder::new(&[
        ("Elsewhere.md", &page("pe", "title: Note\n", "One.\n")),
        ("Note.md", &page("pz", "title: Zed\n", "Two.\n")),
        ("Source.md", &source),
    ]);
    let handle = folder.open();
    let hit = handle.unlinked_mentions("pe".into(), 10).unwrap().remove(0);
    let result = run(&handle, json!([link_mention(&hit, "pe")]));
    assert_eq!(result["ok"], json!(false), "{result}");
    assert_eq!(
        result["error"],
        json!("the title does not name the page alone")
    );
    assert_eq!(folder.read("Source.md"), source);
}
