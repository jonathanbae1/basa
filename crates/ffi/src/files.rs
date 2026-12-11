//! Attachment storage, the vault's file listing and page HTML for the FFI.

use std::sync::Arc;

use basa_core::load::Loaded;
use basa_core::markdown::Namer;
use basa_core::page_html::{RenderContext, doc_to_html};
use basa_vault::session::PageRef;

use crate::{FfiVaultFile, Shared, VaultError, convert, lists, lock};

/// The JSON `FileMeta` of the stored file.
pub(crate) fn store_file(
    shared: &Arc<Shared>,
    name: String,
    bytes: Vec<u8>,
) -> Result<String, VaultError> {
    let meta = lock(&shared.vault)
        .store_attachment(&name, &bytes, "app")
        .map_err(convert::write_error)?;
    serde_json::to_string(&meta).map_err(|error| VaultError::Internal {
        message: error.to_string(),
    })
}

/// The files that are not pages, each with the pages that link it. The disk is walked without the vault lock.
pub(crate) fn list_files(shared: &Arc<Shared>) -> Vec<FfiVaultFile> {
    let (root, mut links) = {
        let vault = lock(&shared.vault);
        (vault.root().to_path_buf(), vault.file_links())
    };
    let Ok(found) = basa_vault::files::list_files(&root) else {
        return Vec::new();
    };
    let vault = lock(&shared.vault);
    let state = &vault.index().state;
    found
        .into_iter()
        .map(|file| {
            let mut linked_from: Vec<_> = links
                .remove(&file.path)
                .unwrap_or_default()
                .iter()
                .filter_map(|id| state.pages.get(id))
                .map(|page| lists::page_ref(state, page))
                .collect();
            linked_from.sort_by_key(|page| (page.title.to_lowercase(), page.id.clone()));
            FfiVaultFile {
                path: file.path,
                size: file.size,
                modified_at: file.modified_ms as f64,
                linked_from,
            }
        })
        .collect()
}

struct IndexNamer<'a>(&'a Loaded);

impl Namer for IndexNamer<'_> {
    fn title_of(&self, id: &str) -> Option<String> {
        self.0.state.pages.get(id).map(|page| page.title.clone())
    }
}

/// The HTML of a page or of the part `anchor` names; `None` when unavailable.
pub(crate) fn embed_html(
    shared: &Arc<Shared>,
    page_id: String,
    anchor: Option<String>,
) -> Option<String> {
    let vault = lock(&shared.vault);
    let read = vault.read_page(&PageRef::Id(page_id)).ok()?;
    let doc = read.page.doc.as_ref()?;
    let page_dir = read.path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let namer = IndexNamer(vault.index());
    doc_to_html(
        doc,
        &RenderContext {
            namer: &namer,
            page_dir,
            files_base: "basa://files/",
            anchor: anchor.as_deref(),
        },
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use crate::VaultHandle;
    use basa_vault::session::OpenOptions;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct TempVault(std::path::PathBuf);
    impl TempVault {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "basa-ffi-files-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(path.join("vault")).unwrap();
            Self(path)
        }
        fn open(&self) -> std::sync::Arc<VaultHandle> {
            VaultHandle::open_with(
                self.0.join("vault").to_str().unwrap(),
                OpenOptions {
                    state_root: Some(self.0.join("state")),
                },
            )
            .unwrap()
        }
    }
    impl Drop for TempVault {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn store_file_returns_metadata_and_writes_bytes() {
        let temp = TempVault::new();
        let handle = temp.open();
        let value: serde_json::Value = serde_json::from_str(
            &handle
                .store_file("photo.png".into(), vec![1, 2, 3])
                .unwrap(),
        )
        .unwrap();
        assert_eq!(value["name"], "photo.png");
        assert_eq!(value["type"], "image/png");
        assert_eq!(value["size"], 3);
        assert!(value["createdAt"].as_i64().unwrap() > 0);
        assert_eq!(
            fs::read(temp.0.join("vault").join(value["id"].as_str().unwrap())).unwrap(),
            [1, 2, 3]
        );
    }

    #[test]
    fn list_files_names_every_file_that_is_not_a_page_and_the_pages_that_link_it() {
        let temp = TempVault::new();
        let vault = temp.0.join("vault");
        fs::create_dir_all(vault.join("attachments")).unwrap();
        fs::create_dir_all(vault.join(".trash")).unwrap();
        fs::write(vault.join("attachments/report.pdf"), b"PDF").unwrap();
        fs::write(vault.join("attachments/unused.zip"), b"ZIPZIP").unwrap();
        fs::write(vault.join("loose.txt"), b"t").unwrap();
        fs::write(vault.join(".trash/old.png"), b"x").unwrap();
        fs::write(
            vault.join("Plan.md"),
            "---\nid: \"plan\"\n---\n[report.pdf](attachments/report.pdf)\n",
        )
        .unwrap();
        let handle = temp.open();
        let listed = handle.list_files();
        let paths: Vec<_> = listed.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "attachments/report.pdf",
                "attachments/unused.zip",
                "loose.txt"
            ]
        );
        assert_eq!(listed[0].size, 3);
        assert!(listed[0].modified_at > 0.0);
        let linked: Vec<_> = listed[0]
            .linked_from
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(linked, ["plan"]);
        assert!(listed[1].linked_from.is_empty());

        let stored: serde_json::Value =
            serde_json::from_str(&handle.store_file("new.png".into(), vec![9]).unwrap()).unwrap();
        assert!(
            handle
                .list_files()
                .iter()
                .any(|f| f.path == stored["id"].as_str().unwrap())
        );
    }

    #[test]
    fn embeds_escape_raw_html_and_select_sections() {
        let temp = TempVault::new();
        fs::write(
            temp.0.join("vault/Page.md"),
            "# First\n\n<img onerror=\"alert(1)\">\n\n# Second\n\nSelected text\n",
        )
        .unwrap();
        let handle = temp.open();
        let id = handle
            .page_tree()
            .into_iter()
            .find(|page| page.path == "Page.md")
            .unwrap()
            .id;
        let html = handle.embed_html(id.clone(), None).unwrap();
        assert!(
            html.contains("&lt;img onerror=&quot;alert(1)&quot;&gt;"),
            "{html}"
        );
        assert!(!html.contains("<img onerror"));
        let selected = handle
            .embed_html(id.clone(), Some("Second".into()))
            .unwrap();
        assert!(selected.contains("Selected text"));
        assert!(!selected.contains("onerror"));
        assert!(handle.embed_html(id, Some("missing".into())).is_none());
        assert!(handle.embed_html("unknown".into(), None).is_none());
    }
}
