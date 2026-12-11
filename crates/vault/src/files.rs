//! The files of a vault that are not pages: the Files screen's listing, and which pages link each one.
//!
//! - a file is listed unless it is a page (`.md`, `.canvas`), hidden (a name starting with a dot, at any depth), in
//!   the trash, or a temp file; the rules are `is_listed_file`, which is also what the change events name.
//! - a symbolic link is never followed or listed, and a name that is not UTF-8 is skipped.
//! - the walk is metadata only: it opens no file, and stops after the same number of entries and the same depth as
//!   the page scan.
//! - the links come from the index, not from the disk: `Vault::file_links` reads the documents the index holds.

use crate::paths;
use crate::scan::{MAX_SCAN_DEPTH, MAX_SCAN_ENTRIES, is_temp_file_name, stamps};
use crate::session::Vault;
use basa_core::doc::file_ids_in_doc;
use basa_core::model::PageId;
use basa_core::vault_paths::{basename, is_hidden_path, is_in_trash, join_path};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// One file of the vault that is not a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultFile {
    /// Vault-relative, `/`-separated, in the spelling on disk; the `FileId` pages link it by.
    pub path: String,
    pub size: u64,
    /// Milliseconds since the Unix epoch.
    pub modified_ms: i64,
}

/// Whether a file at `path` is one the Files screen lists and a change event names: not a page (`.md`, `.canvas`),
/// not hidden, not in the trash, not a temp file.
#[must_use]
pub fn is_listed_file(path: &str) -> bool {
    let lower = path.to_lowercase();
    !is_hidden_path(path)
        && !is_in_trash(path)
        && !is_temp_file_name(basename(path))
        && !lower.ends_with(".md")
        && !lower.ends_with(".canvas")
}

/// The files under `root` that `is_listed_file` accepts, sorted by path. A folder or file that cannot be read is
/// left out.
pub fn list_files(root: &Path) -> paths::Result<Vec<VaultFile>> {
    let mut found = Vec::new();
    let mut listed = 0;
    visit(root, "", 0, &mut listed, &mut found).map_err(|e| paths::Error::io(root, e))?;
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn visit(
    root: &Path,
    folder: &str,
    depth: usize,
    listed: &mut usize,
    found: &mut Vec<VaultFile>,
) -> std::io::Result<()> {
    let dir = root.join(folder);
    for entry in fs::read_dir(&dir)? {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // Hidden names cover the own folder, `.git` and the trash, which only the page scan reads.
        if name.starts_with('.') || is_temp_file_name(&name) {
            continue;
        }
        let rel = join_path(&[folder, &name]);
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if *listed >= MAX_SCAN_ENTRIES {
            return Ok(());
        }
        *listed += 1;
        if meta.is_dir() {
            if depth < MAX_SCAN_DEPTH {
                // A folder that cannot be read is skipped; only the root's failure is the caller's.
                let _ = visit(root, &rel, depth + 1, listed, found);
            }
        } else if meta.is_file() && is_listed_file(&rel) {
            found.push(VaultFile {
                path: rel,
                size: meta.len(),
                modified_ms: stamps(&meta).0,
            });
        }
    }
    Ok(())
}

impl Vault {
    /// The pages outside the trash that link each file, by the file's path: the `fileId` of an image or attachment
    /// block of the page, resolved when the index was loaded. A file no page links is not a key.
    #[must_use]
    pub fn file_links(&self) -> BTreeMap<String, Vec<PageId>> {
        let index = self.index();
        let mut links: BTreeMap<String, Vec<PageId>> = BTreeMap::new();
        for (id, page) in &index.pages {
            let live = index
                .state
                .pages
                .get(id)
                .is_some_and(|meta| !is_in_trash(&meta.path));
            let Some(doc) = page.doc.as_ref().filter(|_| live) else {
                continue;
            };
            for file in file_ids_in_doc(doc) {
                links.entry(file).or_default().push(id.clone());
            }
        }
        links
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use crate::session::OpenOptions;

    fn open(dir: &TempDir) -> Vault {
        let options = OpenOptions {
            state_root: Some(dir.path().join("state")),
        };
        Vault::open(&dir.path().join("v"), options).unwrap()
    }

    #[test]
    fn only_files_that_are_not_pages_hidden_or_trashed_are_listed() {
        let dir = TempDir::new("files-listed");
        dir.write("v/Page.md", b"# Page\n");
        dir.write("v/Board.canvas", b"{}");
        dir.write("v/attachments/a.pdf", b"PDF");
        dir.write("v/attachments/Deep/b.zip", b"ZIPZIP");
        dir.write("v/loose.txt", b"t");
        dir.write("v/.trash/old.png", b"x");
        dir.write("v/.basa/state.json", b"{}");
        dir.write("v/.git/config", b"x");
        dir.write("v/attachments/.DS_Store", b"x");
        dir.write("v/Notes/.hidden/c.png", b"x");
        dir.write("v/.basa-tmp-0123456789ab", b"x");
        let listed: Vec<(String, u64)> = list_files(&dir.path().join("v"))
            .unwrap()
            .into_iter()
            .map(|f| (f.path, f.size))
            .collect();
        assert_eq!(
            listed,
            [
                ("attachments/Deep/b.zip".to_owned(), 6),
                ("attachments/a.pdf".to_owned(), 3),
                ("loose.txt".to_owned(), 1),
            ]
        );
    }

    #[test]
    fn a_symbolic_link_is_not_listed_and_a_missing_root_is_an_error() {
        let dir = TempDir::new("files-links");
        dir.write("v/real.bin", b"r");
        #[cfg(unix)]
        std::os::unix::fs::symlink("real.bin", dir.path().join("v/link.bin")).unwrap();
        let listed = list_files(&dir.path().join("v")).unwrap();
        assert_eq!(
            listed.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["real.bin"]
        );
        assert!(list_files(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn the_modified_time_is_the_files_own() {
        let dir = TempDir::new("files-mtime");
        dir.write("v/a.bin", b"a");
        let file = list_files(&dir.path().join("v")).unwrap().remove(0);
        let now = crate::journal::unix_ms() as i64;
        assert!((now - file.modified_ms).abs() < 60_000, "{file:?}");
    }

    #[test]
    fn a_page_is_linked_to_the_files_its_blocks_name() {
        let dir = TempDir::new("files-links-pages");
        dir.write("v/attachments/a.pdf", b"PDF");
        dir.write("v/attachments/pic.png", b"PNG");
        dir.write("v/attachments/unused.zip", b"Z");
        dir.write(
            "v/One.md",
            b"---\nid: \"one\"\n---\n[a.pdf](attachments/a.pdf)\n\n![pic](attachments/pic.png)\n",
        );
        dir.write(
            "v/Sub/Two.md",
            b"---\nid: \"two\"\n---\n[a.pdf](../attachments/a.pdf)\n",
        );
        dir.write(
            "v/.trash/Gone.md",
            b"---\nid: \"gone\"\n---\n[unused](../attachments/unused.zip)\n",
        );
        let vault = open(&dir);
        let links = vault.file_links();
        assert_eq!(
            links.get("attachments/a.pdf"),
            Some(&vec!["one".to_owned(), "two".to_owned()])
        );
        assert_eq!(
            links.get("attachments/pic.png"),
            Some(&vec!["one".to_owned()])
        );
        assert_eq!(links.get("attachments/unused.zip"), None);
    }
}
