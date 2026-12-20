//! A queued capture owns a fresh page ID before its first delivery. Create the body
//! and metadata together: a replay must never replace subsequent edits to that ID.

use basa_core::commands::{self, Command, PageFiles, Planned};
use basa_core::markdown::{self, NoNamer};
use basa_core::model::{DocMark, DocNode};
use basa_core::ops::{Change, OnConflict, Outcome};
use basa_core::vault_paths::is_in_trash;

use crate::{FfiChangeOrigin, VaultError, VaultHandle, lock};

fn body(text: &str, task: bool) -> String {
    let mut content = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if index != 0 {
            content.push(DocNode::new("hardBreak"));
        }
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let mut node = DocNode::text(line);
        if (line.starts_with("https://") || line.starts_with("http://"))
            && !line.contains(char::is_whitespace)
        {
            node.marks = Some(vec![DocMark {
                kind: "link".into(),
                attrs: Some([("href".into(), line.into())].into_iter().collect()),
            }]);
        }
        content.push(node);
    }
    let mut block = DocNode::new("paragraph").with_content(content);
    if task {
        let item = DocNode::new("taskItem").with_content(vec![block]);
        block = DocNode::new("taskList").with_content(vec![item]);
    }
    markdown::serialize(&DocNode::new("doc").with_content(vec![block]), &NoNamer)
}

#[uniffi::export]
impl VaultHandle {
    /// Creates a note or task page from literal text: at the top level, or as a new child of
    /// `parent_id`. Returns false on redelivery. `id` is the immutable, randomly generated
    /// receipt ID and becomes the new page's ID. A parent that is missing or in the trash is
    /// `PageNotFound` and nothing is written: the capture never moves to another place.
    pub fn capture(
        &self,
        id: String,
        title: String,
        text: String,
        task: bool,
        now: f64,
        parent_id: Option<String>,
    ) -> Result<bool, VaultError> {
        if text.trim().is_empty() || text.contains('\0') {
            return Err(VaultError::InvalidArgument {
                name: "text".into(),
                message: "Enter text without null characters.".into(),
            });
        }
        let mut vault = lock(&self.shared.vault);
        let pages = &vault.index().state.pages;
        if pages.contains_key(&id) {
            return Ok(false);
        }
        if let Some(parent) = &parent_id {
            let live = pages
                .get(parent)
                .is_some_and(|page| !is_in_trash(&page.path));
            if !live {
                return Err(VaultError::PageNotFound {
                    page_id: parent.clone(),
                });
            }
        }
        let command = Command::PageCreate {
            id: id.clone(),
            parent_id,
            now,
            title: Some(title),
            kind: None,
            database: None,
            index: None,
            properties: None,
        };
        let mut plan = commands::plan(&vault.index().state, &PageFiles::default(), &command)
            .map_err(|error| VaultError::WriteRefused {
                message: error.message,
            })?;
        let Some(Planned::Write(mut write)) = plan.pop() else {
            return Err(VaultError::Internal {
                message: "Missing page creation write".into(),
            });
        };
        let Change::Replace { bytes } = &mut write.change else {
            return Err(VaultError::Internal {
                message: "Missing new page contents".into(),
            });
        };
        bytes.extend_from_slice(body(&text, task).as_bytes());
        write.on_conflict = OnConflict::Reject;
        let result = vault.write(write);
        if !matches!(result.outcome, Outcome::Applied) {
            return Err(VaultError::WriteRefused {
                message: result
                    .message
                    .unwrap_or_else(|| format!("Capture: {:?}", result.outcome)),
            });
        }
        self.shared.publish(
            &vault,
            vec![id],
            vec![],
            vec![],
            FfiChangeOrigin::Coordinated,
        );
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_vault::session::OpenOptions;

    const NOW: f64 = 1_787_328_000_000.0;

    fn open_in(root: &std::path::Path) -> std::sync::Arc<VaultHandle> {
        let vault = root.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        VaultHandle::open_with(
            vault.to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap()
    }

    #[test]
    fn a_capture_under_a_parent_becomes_its_child_once() {
        let root = tempfile::tempdir().unwrap();
        let handle = open_in(root.path());
        let parent = "AZ-9_NrQhv5w2fq4".to_string();
        let child = "BZ-9_NrQhv5w2fq4".to_string();
        assert!(
            handle
                .capture(
                    parent.clone(),
                    "Trip".into(),
                    "Plan".into(),
                    false,
                    NOW,
                    None
                )
                .unwrap()
        );
        let under = Some(parent.clone());
        assert!(
            handle
                .capture(
                    child.clone(),
                    "Pack".into(),
                    "Pack".into(),
                    true,
                    NOW,
                    under.clone()
                )
                .unwrap()
        );
        let tree = handle.page_tree();
        let node = tree.iter().find(|node| node.id == child).unwrap();
        assert_eq!(node.parent_id, under);
        assert_eq!(node.depth, 1);
        assert_eq!(handle.tasks().len(), 1);
        let revision = handle.read_page(child.clone()).unwrap().revision;
        assert!(
            !handle
                .capture(
                    child.clone(),
                    "Again".into(),
                    "Other".into(),
                    false,
                    NOW,
                    under
                )
                .unwrap()
        );
        assert_eq!(handle.read_page(child).unwrap().revision, revision);
        assert_eq!(handle.page_tree().len(), 2);
    }

    #[test]
    fn a_missing_or_trashed_parent_is_refused_without_writing() {
        let root = tempfile::tempdir().unwrap();
        let handle = open_in(root.path());
        let parent = "AZ-9_NrQhv5w2fq4".to_string();
        let note = "BZ-9_NrQhv5w2fq4".to_string();
        let capture = |under: &str| {
            handle.capture(
                note.clone(),
                "Pack".into(),
                "Pack".into(),
                false,
                NOW,
                Some(under.into()),
            )
        };
        assert!(matches!(
            capture("CZ-9_NrQhv5w2fq4"),
            Err(VaultError::PageNotFound { page_id }) if page_id == "CZ-9_NrQhv5w2fq4"
        ));
        assert!(handle.page_tree().is_empty());
        assert!(
            handle
                .capture(
                    parent.clone(),
                    "Trip".into(),
                    "Plan".into(),
                    false,
                    NOW,
                    None
                )
                .unwrap()
        );
        let trash = serde_json::json!({
            "type": "execute", "commandId": "trash", "bases": {},
            "commands": [{ "type": "page.trash", "id": parent, "now": NOW }],
        });
        let reply: serde_json::Value =
            serde_json::from_str(&handle.execute(trash.to_string())).unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(matches!(
            capture(&parent),
            Err(VaultError::PageNotFound { page_id }) if page_id == parent
        ));
        assert!(handle.read_page(note).is_err());
    }

    #[test]
    fn redelivery_after_reopening_preserves_the_original_capture() {
        let root = tempfile::tempdir().unwrap();
        let open = || open_in(root.path());
        let handle = open();
        let id = "AZ-9_NrQhv5w2fq4".to_string();
        let text = "Buy **tea** {{date}} 한글\nhttps://example.org/shop";
        assert!(
            handle
                .capture(id.clone(), "Errand".into(), text.into(), true, NOW, None)
                .unwrap()
        );
        let saved = handle.read_page(id.clone()).unwrap();
        assert!(saved.doc_json.contains("Buy **tea** {{date}} 한글"));
        assert!(saved.doc_json.contains("https://example.org/shop"));
        assert_eq!(handle.tasks().len(), 1);
        drop(handle);
        let reopened = open();
        assert!(
            !reopened
                .capture(
                    id.clone(),
                    "New".into(),
                    "Replacement".into(),
                    false,
                    NOW,
                    None
                )
                .unwrap()
        );
        assert_eq!(reopened.read_page(id).unwrap().revision, saved.revision);
        assert_eq!(reopened.page_tree().len(), 1);
        assert!(
            reopened
                .capture("other".into(), "No".into(), "   ".into(), false, NOW, None)
                .is_err()
        );
        assert_eq!(reopened.page_tree().len(), 1);
    }
}
