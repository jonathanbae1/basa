//! The trash of the vault for the Mac app: the Trash view's read, and how an `execute` batch folds
//! the result of the vault's trash operations into its own.

use std::collections::BTreeMap;
use std::sync::Arc;

use basa_core::ops::Outcome;
use basa_vault::trash::TrashOutcome;

use crate::{FfiTrashedPage, Shared, lock};

/// The pages at the top of the trash, newest first; `restore_to` is the title of the parent.
pub(crate) fn trash(shared: &Arc<Shared>) -> Vec<FfiTrashedPage> {
    let vault = lock(&shared.vault);
    let pages = &vault.index().state.pages;
    vault
        .trash_entries()
        .into_iter()
        .map(|entry| FfiTrashedPage {
            restore_to: entry
                .restore_to
                .as_ref()
                .and_then(|id| pages.get(id))
                .map(|parent| parent.display_title().to_owned()),
            id: entry.id,
            title: entry.title,
            icon: entry.icon,
            path: entry.path,
            trashed_at: entry.trashed_at,
        })
        .collect()
}

/// Adds what one trash operation did to the batch's totals: the paths that landed (a refusal
/// keeps the ones before it, as `trash.empty` reports what it had deleted), the revisions of
/// the pages it wrote, the ids that changed and the ids that are gone. `Err` carries the refusal.
pub(crate) fn settle(
    outcome: TrashOutcome,
    write_paths: &mut Vec<String>,
    revisions: &mut BTreeMap<String, String>,
    changed: &mut Vec<String>,
    removed: &mut Vec<String>,
) -> Result<(), String> {
    write_paths.extend(outcome.paths);
    for id in &outcome.removed {
        revisions.remove(id);
    }
    revisions.extend(
        outcome
            .revisions
            .into_iter()
            .filter(|(id, _)| !outcome.removed.contains(id)),
    );
    changed.extend(outcome.changed);
    removed.extend(outcome.removed);
    match outcome.outcome {
        Outcome::Applied | Outcome::Merged => Ok(()),
        _ => Err(outcome
            .message
            .unwrap_or_else(|| format!("trash {:?}", outcome.outcome))),
    }
}

#[cfg(test)]
mod tests {
    use crate::VaultHandle;
    use basa_vault::session::OpenOptions;
    use serde_json::{Value, json};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn page(id: &str, body: &str) -> String {
        format!("---\nid: \"{id}\"\n---\n{body}")
    }

    fn fixture(files: &[(&str, String)]) -> (Arc<VaultHandle>, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "basa-trash-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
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

    fn run(handle: &VaultHandle, commands: Value, bases: Value) -> Value {
        serde_json::from_str(&handle.execute(
            json!({"type":"execute","commandId":"t","commands":commands,"bases":bases}).to_string(),
        ))
        .unwrap()
    }

    fn standard() -> Vec<(&'static str, String)> {
        vec![
            ("Projects.md", page("projects-id", "# Projects\n")),
            ("Projects/Plan.md", page("plan-id", "plan\n")),
            ("Projects/Plan/Step.md", page("step-id", "step\n")),
            (
                "Projects/Plan (conflict app 2026-11-14 101112).md",
                "theirs\n".to_owned(),
            ),
            ("Notes.md", page("notes-id", "notes\n")),
        ]
    }

    #[test]
    fn a_batch_of_trash_and_restore_returns_the_page_to_its_parent_with_the_same_bytes() {
        let (handle, root) = fixture(&standard());
        let before = fs::read(root.join("vault/Projects/Plan.md")).unwrap();
        // No base for the page: the host's own commands carry no mirror revision.
        let result = run(
            &handle,
            json!([
                {"type":"page.trash","id":"plan-id","now":1},
                {"type":"page.restore","id":"plan-id"}
            ]),
            json!({}),
        );
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(
            result["writePaths"],
            json!([".trash/Plan.md", "Projects/Plan.md"])
        );
        assert_eq!(
            fs::read(root.join("vault/Projects/Plan.md")).unwrap(),
            before
        );
        assert_eq!(
            fs::read_to_string(root.join("vault/Projects/Plan/Step.md")).unwrap(),
            page("step-id", "step\n")
        );
        assert!(
            root.join("vault/Projects/Plan (conflict app 2026-11-14 101112).md")
                .is_file()
        );
        assert!(
            fs::read_dir(root.join("vault/.trash"))
                .unwrap()
                .next()
                .is_none()
        );
        assert_eq!(
            result["revisions"]["plan-id"],
            json!(basa_core::ops::revision_of(&before))
        );
        let tree = handle.page_tree();
        let plan = tree.iter().find(|node| node.id == "plan-id").unwrap();
        assert_eq!(
            (plan.parent_id.as_deref(), plan.path.as_str()),
            (Some("projects-id"), "Projects/Plan.md")
        );
        assert!(handle.trash().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn trash_lists_the_page_with_where_a_restore_goes_and_delete_forever_and_empty_remove_it() {
        let (handle, root) = fixture(&standard());
        let result = run(
            &handle,
            json!([
                {"type":"page.trash","id":"plan-id","now":1},
                {"type":"page.trash","id":"notes-id","now":2}
            ]),
            json!({}),
        );
        assert_eq!(result["ok"], true, "{result}");
        let trashed = handle.trash();
        let ids: Vec<&str> = trashed.iter().map(|page| page.id.as_str()).collect();
        assert_eq!(ids, ["notes-id", "plan-id"], "newest first: {trashed:?}");
        let plan = trashed.iter().find(|page| page.id == "plan-id").unwrap();
        assert_eq!(
            (
                plan.title.as_str(),
                plan.restore_to.as_deref(),
                plan.path.as_str()
            ),
            ("Plan", Some("Projects"), ".trash/Plan.md")
        );
        assert_eq!(trashed[0].restore_to, None);

        // Only a page in the trash is deleted for good.
        let refused = run(
            &handle,
            json!([{"type":"page.deleteForever","id":"projects-id"}]),
            json!({}),
        );
        assert_eq!(refused["ok"], false);
        assert!(
            refused["error"]
                .as_str()
                .unwrap()
                .contains("not in the trash"),
            "{refused}"
        );
        assert!(root.join("vault/Projects.md").is_file());

        let deleted = run(
            &handle,
            json!([{"type":"page.deleteForever","id":"plan-id"}]),
            json!({}),
        );
        assert_eq!(deleted["ok"], true, "{deleted}");
        assert!(
            !root.join("vault/.trash/Plan.md").exists() && !root.join("vault/.trash/Plan").exists()
        );
        assert_eq!(handle.trash().len(), 1);
        assert!(
            handle
                .page_tree()
                .iter()
                .all(|node| node.id != "step-id" && node.id != "plan-id")
        );

        let emptied = run(&handle, json!([{"type":"trash.empty"}]), json!({}));
        assert_eq!(emptied["ok"], true, "{emptied}");
        assert_eq!(emptied["writePaths"], json!([".trash/Notes.md"]));
        assert!(handle.trash().is_empty());
        assert!(
            fs::read_dir(root.join("vault/.trash"))
                .unwrap()
                .next()
                .is_none()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_page_is_trashed_through_execute_and_a_stale_base_conflicts() {
        let mut files = standard();
        files.push(("Area/One.md", page("one-id", "one\n")));
        let (handle, root) = fixture(&files);
        let area = handle
            .page_tree()
            .into_iter()
            .find(|node| node.path == "Area")
            .unwrap();
        assert!(!area.has_file);
        let result = run(
            &handle,
            json!([{"type":"page.trash","id":area.id,"now":1}]),
            json!({}),
        );
        assert_eq!(result["ok"], true, "{result}");
        assert!(
            root.join("vault/.trash/Area/One.md").is_file() && !root.join("vault/Area").exists()
        );
        assert_eq!(handle.trash()[0].id, area.id);

        // A file page trashed on a revision that is no longer the file's is refused and stays.
        let stale = run(
            &handle,
            json!([{"type":"page.trash","id":"notes-id","now":1}]),
            json!({"notes-id": "0".repeat(64)}),
        );
        assert_eq!(stale["ok"], false, "{stale}");
        assert!(root.join("vault/Notes.md").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    struct Recorder(std::sync::Mutex<std::sync::mpsc::Sender<crate::FfiChangeEvent>>);

    impl crate::VaultSubscriber for Recorder {
        fn on_event(&self, event: crate::FfiChangeEvent) {
            let _ = self.0.lock().unwrap().send(event);
        }
    }

    #[test]
    fn deleting_forever_publishes_the_pages_that_are_gone() {
        let (handle, root) = fixture(&standard());
        let (send, receive) = std::sync::mpsc::channel();
        handle.subscribe(Arc::new(Recorder(std::sync::Mutex::new(send))));
        let trashed = run(
            &handle,
            json!([{"type":"page.trash","id":"plan-id","now":1}]),
            json!({}),
        );
        assert_eq!(trashed["ok"], true, "{trashed}");
        let deleted = run(
            &handle,
            json!([{"type":"page.deleteForever","id":"plan-id"}]),
            json!({}),
        );
        assert_eq!(deleted["ok"], true, "{deleted}");
        let mut trashed_event = false;
        let mut removed_event = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !(trashed_event && removed_event) && std::time::Instant::now() < deadline {
            let Ok(event) = receive.recv_timeout(std::time::Duration::from_millis(200)) else {
                continue;
            };
            // The trash changes the page and the subpage that went with it (their paths move).
            trashed_event |= event.origin == crate::FfiChangeOrigin::Coordinated
                && event.changed.contains(&"plan-id".to_owned())
                && event.changed.contains(&"step-id".to_owned());
            removed_event |= event.origin == crate::FfiChangeOrigin::Coordinated
                && event.removed.contains(&"plan-id".to_owned())
                && event.removed.contains(&"step-id".to_owned())
                && !event.changed.contains(&"plan-id".to_owned());
        }
        assert!(
            trashed_event,
            "no coordinated event named the trashed page and its subpage"
        );
        assert!(
            removed_event,
            "no coordinated event named the deleted pages as removed"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
