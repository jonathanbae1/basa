//! A queued capture owns a fresh page ID before its first delivery. Create the body
//! and metadata together: a replay must never replace subsequent edits to that ID.

use basa_core::commands::{self, Command, PageFiles, Planned};
use basa_core::markdown::{self, NoNamer};
use basa_core::model::{DocMark, DocNode};
use basa_core::ops::{Change, OnConflict, Outcome};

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
    /// Creates a top-level note or task from literal text. Returns false on redelivery.
    /// `id` is the immutable, randomly generated receipt ID, not a destination page.
    pub fn capture(
        &self,
        id: String,
        title: String,
        text: String,
        task: bool,
        now: f64,
    ) -> Result<bool, VaultError> {
        if text.trim().is_empty() || text.contains('\0') {
            return Err(VaultError::InvalidArgument {
                name: "text".into(),
                message: "Enter text without null characters.".into(),
            });
        }
        let mut vault = lock(&self.shared.vault);
        if vault.index().state.pages.contains_key(&id) {
            return Ok(false);
        }
        let command = Command::PageCreate {
            id: id.clone(),
            parent_id: None,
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

    #[test]
    fn redelivery_after_reopening_preserves_the_original_capture() {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        std::fs::create_dir(&vault).unwrap();
        let open = || {
            VaultHandle::open_with(
                vault.to_str().unwrap(),
                OpenOptions {
                    state_root: Some(root.path().join("state")),
                },
            )
            .unwrap()
        };
        let handle = open();
        let id = "AZ-9_NrQhv5w2fq4".to_string();
        let text = "Buy **tea** {{date}} 한글\nhttps://example.org/shop";
        let now = 1_787_328_000_000.0;
        assert!(
            handle
                .capture(id.clone(), "Errand".into(), text.into(), true, now)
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
                .capture(id.clone(), "New".into(), "Replacement".into(), false, now)
                .unwrap()
        );
        assert_eq!(reopened.read_page(id).unwrap().revision, saved.revision);
        assert_eq!(reopened.page_tree().len(), 1);
        assert!(
            reopened
                .capture("other".into(), "No".into(), "   ".into(), false, now)
                .is_err()
        );
        assert_eq!(reopened.page_tree().len(), 1);
    }
}
