//! The manifest snapshot the hub publishes: every file under the vault
//! root with `{path, rev, size, id}` and the directories that could not be read completely. The
//! listing is the sync walk of the vault crate, so the hub and the devices list files by one rule.

use super::platform::mtime_ns;
use basa_sync::protocol::{Manifest, ManifestEntry, manifest_etag};
use basa_vault::sync_walk::SyncWalk;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::Path;

/// Where a revision can be read from the work tree, and what the file looked like when the
/// manifest was built, so that a blob read can tell the file changed since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub path: String,
    pub size: u64,
    pub mtime_ns: i128,
}

/// A published, immutable snapshot (`Arc`): reading it never waits for a write.
#[derive(Debug)]
pub struct Snapshot {
    pub seq: u64,
    pub etag: String,
    /// The manifest as JSON, serialized once.
    pub body: Vec<u8>,
    pub entries: Vec<ManifestEntry>,
    pub incomplete: Vec<String>,
    /// Files by revision, for `GET /v1/blobs/<rev>`.
    pub files: HashMap<String, Vec<FileRef>>,
}

/// One walk of the vault, in the shape the manifest and the blob route need.
#[derive(Debug, Default)]
pub struct Listing {
    pub entries: Vec<ManifestEntry>,
    pub incomplete: Vec<String>,
    pub files: HashMap<String, Vec<FileRef>>,
}

pub(super) fn is_markdown(name: &str) -> bool {
    name.len() > 3 && name.as_bytes()[name.len() - 3..].eq_ignore_ascii_case(b".md")
}

impl Listing {
    /// The manifest of a sync walk of `root`. A file that cannot be looked at again is left out of
    /// `files` (its blob is then not served from the work tree) and stays in the manifest.
    pub fn of(root: &Path, walk: SyncWalk) -> Listing {
        let mut files: HashMap<String, Vec<FileRef>> = HashMap::new();
        let mut entries = Vec::with_capacity(walk.entries.len());
        for entry in walk.entries {
            // a page is read whole and checked against its revision when it is served, so only its
            // size is kept; any other file is looked at again, and its blob is streamed from the
            // work tree only while it still looks like this
            let seen = if is_markdown(&entry.path) {
                Some((entry.size, 0))
            } else {
                fs::symlink_metadata(root.join(&entry.path))
                    .ok()
                    .map(|meta| (meta.len(), mtime_ns(&meta)))
            };
            if let Some((size, mtime_ns)) = seen {
                files.entry(entry.rev.clone()).or_default().push(FileRef {
                    path: entry.path.clone(),
                    size,
                    mtime_ns,
                });
            }
            entries.push(ManifestEntry {
                path: entry.path,
                rev: entry.rev,
                size: entry.size,
                id: entry.id,
            });
        }
        Listing {
            entries,
            incomplete: walk.incomplete,
            files,
        }
    }
}

impl Snapshot {
    /// True when `other` lists the same files and the same unreadable directories.
    pub fn same_content(&self, other: &Listing) -> bool {
        self.entries == other.entries && self.incomplete == other.incomplete
    }

    pub fn build(
        epoch: &str,
        seq: u64,
        listing: Listing,
        by: BTreeMap<String, String>,
    ) -> io::Result<Snapshot> {
        let manifest = Manifest {
            epoch: epoch.to_string(),
            seq,
            entries: listing.entries,
            incomplete: listing.incomplete,
            by,
        };
        let body = serde_json::to_vec(&manifest).map_err(io::Error::other)?;
        Ok(Snapshot {
            seq,
            etag: manifest_etag(epoch, seq),
            body,
            entries: manifest.entries,
            incomplete: manifest.incomplete,
            files: listing.files,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serve::files::{random_hex, sha256_hex};
    use basa_vault::sync_walk::{HashCache, walk};
    use std::path::PathBuf;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Temp {
            let path =
                std::env::temp_dir().join(format!("basa-manifest-{}", random_hex(6).unwrap()));
            fs::create_dir_all(&path).unwrap();
            Temp(path)
        }

        fn write(&self, relative: &str, bytes: &[u8]) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }

        fn listing(&self) -> Listing {
            Listing::of(&self.0, walk(&self.0, &mut HashCache::default()))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_listing_has_every_entry_and_finds_each_revision_for_a_blob_read() {
        let vault = Temp::new();
        vault.write("A.md", b"---\nid: idA\n---\n# A\n");
        vault.write("img/cat.png", b"png");
        vault.write("img/dog.png", b"png"); // the same bytes twice: one revision, two files
        let listing = vault.listing();
        let paths: Vec<&str> = listing.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["A.md", "img/cat.png", "img/dog.png"]);
        assert_eq!(listing.entries[0].id.as_deref(), Some("idA"));
        let png = &listing.files[&sha256_hex(b"png")];
        assert_eq!(
            png.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            vec!["img/cat.png", "img/dog.png"]
        );
        assert!(png.iter().all(|f| f.size == 3 && f.mtime_ns > 0));
        assert!(
            listing.files.contains_key(&listing.entries[0].rev),
            "a page is found by revision too"
        );
    }

    #[test]
    fn a_path_that_ends_in_a_multibyte_name_is_not_markdown() {
        let vault = Temp::new();
        vault.write("메모😀", b"bytes");
        let listing = vault.listing();
        assert_eq!(listing.entries.len(), 1);
        assert!(!is_markdown("메모😀"));
        assert!(is_markdown("note.MD"));
    }

    #[test]
    fn a_snapshot_carries_the_etag_and_compares_content() {
        let vault = Temp::new();
        vault.write("A.md", b"a");
        let snapshot = Snapshot::build("ep", 3, vault.listing(), BTreeMap::new()).unwrap();
        assert_eq!(snapshot.etag, "\"ep:3\"");
        let parsed: Manifest = serde_json::from_slice(&snapshot.body).unwrap();
        assert_eq!(
            (parsed.epoch.as_str(), parsed.seq, parsed.entries.len()),
            ("ep", 3, 1)
        );
        assert!(snapshot.same_content(&vault.listing()));
        vault.write("B.md", b"b");
        assert!(!snapshot.same_content(&vault.listing()));
    }
}
