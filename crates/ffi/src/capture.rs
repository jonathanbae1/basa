//! A queued capture owns a fresh page ID before its first delivery. Create the body
//! and metadata together: a replay must never replace subsequent edits to that ID.

use basa_core::commands::{self, Command, PageFiles, Planned};
use basa_core::markdown::{self, Namer};
use basa_core::model::{DocMark, DocNode};
use basa_core::ops::{Change, OnConflict, Outcome};
use basa_core::vault_paths::{dirname, is_image_path, is_in_trash, relative_path};
use basa_vault::attach::CaptureFile;
use serde_json::{Map, Value};

use crate::{FfiChangeOrigin, VaultError, VaultHandle, convert, lock};

fn text_node(text: &str, task: bool) -> DocNode {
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
    block
}

fn file_node(file_id: &str, name: &str) -> DocNode {
    let mut attrs = Map::new();
    attrs.insert("fileId".into(), Value::String(file_id.into()));
    if is_image_path(name) {
        attrs.insert("alt".into(), Value::String(name.into()));
        DocNode::new("image").with_attrs(attrs)
    } else {
        attrs.insert("name".into(), Value::String(name.into()));
        DocNode::new("fileAttachment").with_attrs(attrs)
    }
}

fn capture_doc(text: &str, task: bool, files: &[(String, String)]) -> DocNode {
    let mut blocks = Vec::new();
    if !text.trim().is_empty() {
        blocks.push(text_node(text, task));
    }
    for (file_id, name) in files {
        blocks.push(file_node(file_id, name));
    }
    DocNode::new("doc").with_content(blocks)
}

/// Names stored files relative to the planned page's folder, as the page's own links do.
struct CaptureNamer<'a> {
    dir: &'a str,
}

impl Namer for CaptureNamer<'_> {
    fn file_path(&self, file_id: &str) -> Option<String> {
        Some(relative_path(self.dir, file_id))
    }
}

/// A staged file attached to a capture: its path on disk and its display name.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiCaptureFile {
    pub path: String,
    pub name: String,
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
        self.capture_page(id, title, text, task, now, parent_id, Vec::new())
    }

    /// Creates a note or task page with `files` stored under `attachments/` and shown in its body.
    /// Returns false on redelivery. `id` is the immutable receipt ID and becomes the page's ID and
    /// prefixes its attachments; every file is stored before the page is written, and a replay
    /// reuses an attachment whose bytes match. A parent that is missing or in the trash is
    /// `PageNotFound` and nothing is written.
    #[allow(clippy::too_many_arguments)]
    pub fn capture_with_files(
        &self,
        id: String,
        title: String,
        text: String,
        task: bool,
        now: f64,
        parent_id: Option<String>,
        files: Vec<FfiCaptureFile>,
    ) -> Result<bool, VaultError> {
        self.capture_page(id, title, text, task, now, parent_id, files)
    }
}

impl VaultHandle {
    #[allow(clippy::too_many_arguments)]
    fn capture_page(
        &self,
        id: String,
        title: String,
        text: String,
        task: bool,
        now: f64,
        parent_id: Option<String>,
        files: Vec<FfiCaptureFile>,
    ) -> Result<bool, VaultError> {
        if text.contains('\0') || (text.trim().is_empty() && files.is_empty()) {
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
        let page_dir = dirname(&write.path).to_owned();
        let mut references = Vec::with_capacity(files.len());
        if !files.is_empty() {
            let inputs: Vec<CaptureFile> = files
                .iter()
                .map(|file| CaptureFile {
                    path: std::path::PathBuf::from(&file.path),
                    name: file.name.clone(),
                })
                .collect();
            let metas = vault
                .store_capture_files(&id, &inputs, "app")
                .map_err(|error| convert::page_error(error, &id))?;
            references.extend(
                metas
                    .into_iter()
                    .zip(files.iter())
                    .map(|(meta, file)| (meta.id, file.name.clone())),
            );
        }
        let doc = capture_doc(&text, task, &references);
        let body = markdown::serialize(&doc, &CaptureNamer { dir: &page_dir });
        let Change::Replace { bytes } = &mut write.change else {
            return Err(VaultError::Internal {
                message: "Missing new page contents".into(),
            });
        };
        bytes.extend_from_slice(body.as_bytes());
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
    fn an_interrupted_capture_with_files_replays_once_and_keeps_later_edits() {
        let root = tempfile::tempdir().unwrap();
        let handle = open_in(root.path());
        let staged = root.path().join("staged");
        std::fs::create_dir_all(&staged).unwrap();
        let photo = staged.join("photo.png");
        let report = staged.join("report.pdf");
        std::fs::write(&photo, b"\x89PNG photo bytes").unwrap();
        std::fs::write(&report, b"%PDF report bytes").unwrap();
        let id = "AZ-9_NrQhv5w2fq4".to_string();
        let files = vec![
            FfiCaptureFile {
                path: photo.to_str().unwrap().into(),
                name: "photo.png".into(),
            },
            FfiCaptureFile {
                path: report.to_str().unwrap().into(),
                name: "report.pdf".into(),
            },
        ];
        // The process stopped after storing the first file and before writing the page.
        lock(&handle.shared.vault)
            .store_capture_files(
                &id,
                &[CaptureFile {
                    path: photo.clone(),
                    name: "photo.png".into(),
                }],
                "app",
            )
            .unwrap();

        assert!(
            handle
                .capture_with_files(
                    id.clone(),
                    "Trip".into(),
                    "Shots".into(),
                    false,
                    NOW,
                    None,
                    files.clone(),
                )
                .unwrap()
        );
        let attachments = root.path().join("vault/attachments");
        let mut names: Vec<String> = std::fs::read_dir(&attachments)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(
            names[0].contains("photo") || names[1].contains("photo"),
            "{names:?}"
        );
        assert!(
            names[0].contains("report") || names[1].contains("report"),
            "{names:?}"
        );
        let saved = handle.read_page(id.clone()).unwrap();
        let doc: DocNode = serde_json::from_str(&saved.doc_json).unwrap();
        let mut referenced = basa_core::doc::file_ids_in_doc(&doc);
        referenced.sort();
        let expected: Vec<String> = names
            .iter()
            .map(|name| format!("attachments/{name}"))
            .collect();
        assert_eq!(referenced, expected);
        for name in &names {
            let stored = std::fs::read(attachments.join(name)).unwrap();
            let source = if name.contains("photo") {
                std::fs::read(&photo).unwrap()
            } else {
                std::fs::read(&report).unwrap()
            };
            assert_eq!(stored, source, "{name}");
        }
        assert_eq!(handle.page_tree().len(), 1);

        assert!(
            !handle
                .capture_with_files(
                    id.clone(),
                    "Trip".into(),
                    "Shots".into(),
                    false,
                    NOW,
                    None,
                    files.clone(),
                )
                .unwrap()
        );
        assert_eq!(
            handle.read_page(id.clone()).unwrap().revision,
            saved.revision
        );
        assert_eq!(std::fs::read_dir(&attachments).unwrap().count(), 2);

        let page_file = root.path().join("vault").join(&saved.path);
        let mut edited_text = std::fs::read_to_string(&page_file).unwrap();
        edited_text.push_str("\nAn edit after the capture.\n");
        std::fs::write(&page_file, &edited_text).unwrap();
        assert!(
            !handle
                .capture_with_files(
                    id.clone(),
                    "Trip".into(),
                    "Shots".into(),
                    false,
                    NOW,
                    None,
                    files,
                )
                .unwrap()
        );
        assert_eq!(std::fs::read_to_string(&page_file).unwrap(), edited_text);
        assert_eq!(std::fs::read_dir(&attachments).unwrap().count(), 2);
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
