//! How an `execute` batch folds the result of the vault's move and copy of a page into its own
//! totals.

use std::collections::BTreeMap;

use basa_core::ops::Outcome;
use basa_vault::session::{RenameOutcome, Vault};

/// Adds what `Vault::move_page` or `Vault::duplicate_page` did to the batch's totals: the files of
/// every page it wrote (a move writes the pages whose links changed, a copy every copy), their
/// revisions, and the ids whose path changed or that are new: `root` and everything below it.
/// `root` is the page that moved or the copy of the page. `Err` carries the refusal.
pub(crate) fn settle(
    vault: &Vault,
    root: &str,
    outcome: RenameOutcome,
    write_paths: &mut Vec<String>,
    revisions: &mut BTreeMap<String, String>,
    changed: &mut Vec<String>,
) -> Result<(), String> {
    if !matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) {
        return Err(outcome
            .message
            .unwrap_or_else(|| format!("{:?}", outcome.outcome)));
    }
    let pages = &vault.index().state.pages;
    let mut paths: Vec<String> = outcome
        .revisions
        .keys()
        .filter_map(|id| pages.get(id))
        .map(|page| page.path.clone())
        .collect();
    paths.sort();
    write_paths.extend(paths);
    if pages.contains_key(root) {
        changed.push(root.to_owned());
        changed.extend(
            basa_core::tree::descendants_of(pages, root)
                .into_iter()
                .map(|page| page.id.clone()),
        );
    }
    revisions.extend(outcome.revisions);
    Ok(())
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

    const ARCHIVE: &str = "Aa3_x9Lm-0aBcD2e";
    const PROJECTS: &str = "Pp3_x9Lm-0aBcD2e";
    const LINKER: &str = "Ll3_x9Lm-0aBcD2e";
    const COPY: &str = "Cp3_x9Lm-0aBcD2e";

    fn page(id: &str, body: &str) -> String {
        format!("---\nid: \"{id}\"\n---\n{body}")
    }

    fn fixture(files: &[(&str, String)]) -> (Arc<VaultHandle>, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "basa-tree-{}-{}",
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
        serde_json::from_str(&crate::commands::execute(
            &handle.shared,
            json!({"type":"execute","commandId":"test","commands":commands,"bases":bases})
                .to_string(),
        ))
        .unwrap()
    }

    fn files() -> Vec<(&'static str, String)> {
        vec![
            ("Archive.md", page(ARCHIVE, "the new parent\n")),
            (
                "Projects.md",
                page(PROJECTS, "see [s](Projects/Sub.md) and [[Linker]]\n"),
            ),
            ("Projects/Sub.md", "sub\n".into()),
            ("Linker.md", page(LINKER, "[p](Projects.md#top)\n")),
        ]
    }

    #[test]
    fn move_runs_through_execute_with_no_base_and_stops_at_the_first_refusal() {
        let (handle, root) = fixture(&files());
        // The host's own command carries no mirror revision (`bases` is empty).
        let result = run(
            &handle,
            json!([
                {"type":"page.move","id":PROJECTS,"parentId":ARCHIVE},
                {"type":"page.move","id":ARCHIVE,"parentId":PROJECTS},
                {"type":"page.move","id":LINKER,"parentId":null},
            ]),
            json!({}),
        );
        assert_eq!(result["ok"], false, "{result}");
        // The second command asks to move a page into its own subpages: refused with the reason.
        assert_eq!(result["failedIndex"], 1, "{result}");
        assert!(
            result["error"]
                .as_str()
                .unwrap()
                .contains("itself or its own subpages"),
            "{result}"
        );
        // The first stands: the page, its folder and the link of the page that named it.
        let vault = root.join("vault");
        assert!(
            vault.join("Archive/Projects.md").is_file()
                && vault.join("Archive/Projects/Sub.md").is_file()
        );
        assert!(!vault.join("Projects.md").exists() && !vault.join("Projects").exists());
        assert!(
            fs::read_to_string(vault.join("Linker.md"))
                .unwrap()
                .contains("[p](Archive/Projects.md#top)")
        );
        assert!(
            fs::read_to_string(vault.join("Archive/Projects.md"))
                .unwrap()
                .contains("[[Linker]]")
        );
        // The result names what was written: the moved page and the page whose link changed.
        assert_eq!(
            result["writePaths"],
            json!(["Archive/Projects.md", "Linker.md"]),
            "{result}"
        );
        assert!(
            result["revisions"][PROJECTS].is_string() && result["revisions"][LINKER].is_string(),
            "{result}"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn move_refuses_a_row_out_of_its_database_and_into_one_with_nothing_changed() {
        let db = "---\nid: \"Dd3_x9Lm-0aBcD2e\"\nkind: database\ndatabase:\n  properties:\n    - {id: p1, name: Status, type: text}\n  views: []\n---\n".to_owned();
        let (handle, root) = fixture(&[
            ("Db.md", db),
            ("Db/Row.md", "---\nStatus: Todo\n---\nrow\n".into()),
            ("Other.md", page(PROJECTS, "o\n")),
        ]);
        let row = crate::lock(&handle.shared.vault)
            .index()
            .state
            .pages
            .values()
            .find(|p| p.path == "Db/Row.md")
            .unwrap()
            .id
            .clone();
        let result = run(
            &handle,
            json!([{"type":"page.move","id":row,"parentId":null}]),
            json!({}),
        );
        assert_eq!(
            (result["ok"].clone(), result["failedIndex"].clone()),
            (json!(false), json!(0)),
            "{result}"
        );
        assert!(
            result["error"].as_str().unwrap().contains("database row"),
            "{result}"
        );
        let result = run(
            &handle,
            json!([{"type":"page.move","id":PROJECTS,"parentId":"Dd3_x9Lm-0aBcD2e"}]),
            json!({}),
        );
        assert_eq!(result["ok"], false, "{result}");
        assert!(
            result["error"]
                .as_str()
                .unwrap()
                .contains("into a database"),
            "{result}"
        );
        assert!(root.join("vault/Db/Row.md").is_file() && root.join("vault/Other.md").is_file());
        assert_eq!(result["writePaths"], json!([]));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn duplicate_runs_through_execute_and_a_later_command_of_the_batch_can_use_the_copy() {
        let (handle, root) = fixture(&files());
        let result = run(
            &handle,
            json!([
                {"type":"page.duplicate","id":PROJECTS,"newId":COPY,"now":1},
                {"type":"page.move","id":COPY,"parentId":ARCHIVE},
            ]),
            json!({}),
        );
        assert_eq!(result["ok"], true, "{result}");
        let vault = root.join("vault");
        // The copy of the page and of its subpage, now under Archive; the originals are there.
        assert!(
            vault.join("Archive/Projects (copy).md").is_file()
                && vault.join("Archive/Projects (copy)/Sub.md").is_file()
        );
        assert!(vault.join("Projects.md").is_file() && vault.join("Projects/Sub.md").is_file());
        let copy = fs::read_to_string(vault.join("Archive/Projects (copy).md")).unwrap();
        assert!(
            copy.contains(&format!("id: \"{COPY}\"")) && copy.contains("[[Linker]]"),
            "{copy}"
        );
        // The sub page of the copy has an id of its own, named in the revisions with the copy's.
        let sub = fs::read_to_string(vault.join("Archive/Projects (copy)/Sub.md")).unwrap();
        let sub_id = sub
            .lines()
            .find_map(|line| line.strip_prefix("id: \""))
            .unwrap()
            .trim_end_matches('"')
            .to_owned();
        assert_ne!(sub_id, COPY);
        assert!(
            result["revisions"][COPY].is_string() && result["revisions"][&sub_id].is_string(),
            "{result}"
        );
        let paths = result["writePaths"].as_array().unwrap();
        assert!(
            paths.contains(&json!("Projects (copy).md"))
                && paths.contains(&json!("Projects (copy)/Sub.md")),
            "{result}"
        );
        // The same id again is refused with the reason.
        let again = run(
            &handle,
            json!([{"type":"page.duplicate","id":PROJECTS,"newId":COPY,"now":2}]),
            json!({}),
        );
        assert_eq!(
            (again["ok"].clone(), again["failedIndex"].clone()),
            (json!(false), json!(0)),
            "{again}"
        );
        assert!(
            again["error"].as_str().unwrap().contains("already exists"),
            "{again}"
        );
        assert!(!vault.join("Projects (copy) 2.md").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
