//! Apply manual sibling ordering under the vault lock (FORMAT KEY-10).

use crate::journal::{Change, Kind};
use crate::lock::{LockError, LockGuard};
use crate::session::{PageRef, ReorderOutcome, Vault};
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::model::PageId;
use basa_core::ops::{BaseStore, Outcome, RejectCode, Revision, revision_of};
use basa_core::page_file::read_page_text;
use basa_core::reorder::{ReorderError, SiblingKey, plan_reorder};
use basa_core::tree::children_of;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[cfg(test)]
thread_local! {
    static FAIL_WRITE_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static FAIL_ROLLBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn write_page(
    root: &std::path::Path,
    path: &str,
    bytes: &[u8],
    index: usize,
) -> std::io::Result<()> {
    #[cfg(test)]
    if FAIL_WRITE_AT.with(|fault| fault.get() == Some(index)) {
        return Err(std::io::Error::other("injected reorder write failure"));
    }
    #[cfg(not(test))]
    let _ = index;
    crate::ops::write_atomic(root, path, bytes)
}

fn check_writable(root: &std::path::Path, path: &str, exists: bool) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let target = crate::paths::resolve_entry(root, path).map_err(std::io::Error::other)?;
    if exists {
        std::fs::OpenOptions::new().write(true).open(&target)?;
    } else if target.try_exists()? {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "folder page already exists",
        ));
    }
    let parent = target
        .parent()
        .ok_or_else(|| std::io::Error::other("page has no parent"))?;
    let probe = parent.join(format!(
        ".basa-tmp-reorder-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    std::fs::remove_file(probe)
}

/// Each key write is atomic. All targets are checked before the first write. If a later
/// write fails, the pages already written are put back as they were (a created folder page is
/// removed) and the outcome is `rejected` with `io`: the order is the one before the call.
/// Only when a page cannot be put back does the message name the pages that kept the new key;
/// the refreshed index then reflects the order on disk, and a retry plans again from it.
pub(crate) fn reorder(
    vault: &mut Vault,
    id: &PageId,
    new_index: usize,
    writer: &str,
) -> ReorderOutcome {
    reorder_expecting(vault, id, new_index, writer, None)
}

/// `reorder`, and when `expected` is given the page's file must still be at that revision, read under the lock
/// before anything is planned: otherwise the outcome is `rejected` with `conflict`, the revision the file has in
/// `revisions` for the page, and nothing is written (`move_page_expecting`).
pub(crate) fn reorder_expecting(
    vault: &mut Vault,
    id: &PageId,
    new_index: usize,
    writer: &str,
    expected: Option<&Revision>,
) -> ReorderOutcome {
    if writer.is_empty()
        || writer.len() > 32
        || !writer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return ReorderOutcome::rejected(RejectCode::Invalid, "invalid writer");
    }
    let guard = match LockGuard::acquire(&vault.root) {
        Ok(guard) => guard,
        Err(error) => {
            return ReorderOutcome::rejected(
                match error {
                    LockError::Timeout { .. } => RejectCode::LockTimeout,
                    LockError::Io { .. } => RejectCode::Io,
                    LockError::AlreadyHeld => RejectCode::Internal,
                },
                error.to_string(),
            );
        }
    };
    vault.refresh(&[], &[]);
    let Some(page) = vault.index.state.pages.get(id) else {
        return ReorderOutcome::rejected(RejectCode::NotFound, format!("page {id} not found"));
    };
    if let Some(expected) = expected {
        if vault.index.folder_only.contains(id) {
            return ReorderOutcome::rejected(
                RejectCode::Invalid,
                crate::move_page::FOLDER_HAS_NO_REVISION,
            );
        }
        if let Err(stale) = crate::move_page::check_expected(&vault.root, &page.path, expected) {
            let mut out = ReorderOutcome::rejected(stale.code, stale.message);
            out.revisions
                .extend(stale.current.map(|current| (id.clone(), current)));
            return out;
        }
    }
    let mut siblings = Vec::new();
    for meta in children_of(&vault.index.state.pages, page.parent_id.as_deref(), false) {
        let folder_only = vault.index.folder_only.contains(&meta.id);
        let parsed = vault.index.pages.get(&meta.id);
        let writable = folder_only || parsed.is_some_and(|p| p.read_only.is_none());
        let stored = if folder_only || !writable {
            false
        } else {
            match vault.read_page(&PageRef::Id(meta.id.clone())) {
                Ok(read) => read_page_text(&String::from_utf8_lossy(&read.bytes))
                    .order_key
                    .is_some(),
                Err(error) => return ReorderOutcome::rejected(RejectCode::Io, error.to_string()),
            }
        };
        siblings.push(SiblingKey {
            id: meta.id.clone(),
            key: meta.order_key.clone(),
            stored,
            writable,
            folder_only,
        });
    }
    let writes = match plan_reorder(&siblings, id, new_index) {
        Ok(writes) => writes,
        Err(error) => {
            let code = match error {
                ReorderError::ReadOnlyMoved { .. } | ReorderError::ReadOnlySibling { .. } => {
                    RejectCode::ReadOnly
                }
                ReorderError::UnknownPage { .. } => RejectCode::NotFound,
                ReorderError::IndexOutOfRange { .. } => RejectCode::Invalid,
                ReorderError::Internal { .. } => RejectCode::Internal,
            };
            let mut out = ReorderOutcome::rejected(code, error.to_string());
            if let ReorderError::ReadOnlySibling { id } = error {
                out.detail = Some(json!({"reason":"read_only_sibling", "page": id}));
            }
            return out;
        }
    };
    // Prepare all files, history, base revisions and intents before changing any page.
    let mut prepared = Vec::new();
    for write in writes {
        let meta = &vault.index.state.pages[&write.id];
        let old = if write.create_folder_page {
            None
        } else {
            match vault.read_page(&PageRef::Id(write.id.clone())) {
                Ok(read) => Some(read.bytes),
                Err(error) => return ReorderOutcome::rejected(RejectCode::Io, error.to_string()),
            }
        };
        let path = if write.create_folder_page {
            format!("{}.md", meta.path)
        } else {
            meta.path.clone()
        };
        if let Err(error) = check_writable(&vault.root, &path, old.is_some()) {
            return ReorderOutcome::rejected(RejectCode::Io, format!("{path}: {error}"));
        }
        let mut set = Map::new();
        set.insert("order".into(), Value::String(write.key));
        if write.create_folder_page {
            set.insert("id".into(), Value::String(write.id.clone()));
        }
        let bytes = patch_frontmatter(old.as_deref().unwrap_or_default(), &set).bytes;
        if let Some(old) = &old
            && let Err(error) = vault.history.save_if_due(&guard, &write.id, old)
        {
            return ReorderOutcome::rejected(RejectCode::Io, error.to_string());
        }
        let revision = match vault.base.put(&bytes) {
            Ok(r) => r,
            Err(error) => return ReorderOutcome::rejected(RejectCode::Io, error.to_string()),
        };
        let change = Change {
            path,
            old: old.as_ref().map(|b| revision_of(b)),
            new: Some(revision.clone()),
            kind: if old.is_some() {
                Kind::Applied
            } else {
                Kind::Created
            },
            writer: writer.to_owned(),
            op: None,
        };
        if let Err(error) = vault.journal.intent(&guard, &change) {
            return ReorderOutcome::rejected(RejectCode::Io, error.to_string());
        }
        prepared.push((write.id, bytes, revision, change, old));
    }
    let mut out = ReorderOutcome {
        outcome: Outcome::Applied,
        revisions: BTreeMap::new(),
        code: None,
        message: None,
        detail: None,
        warnings: Vec::new(),
    };
    let mut changed = Vec::new();
    // What each written page was, to put it back if a later write fails.
    let mut undo: Vec<(PageId, Change, Option<Vec<u8>>, String)> = Vec::new();
    for (index, (id, bytes, revision, change, old)) in prepared.into_iter().enumerate() {
        if let Err(error) = write_page(&vault.root, &change.path, &bytes, index) {
            let landed = std::fs::read(vault.root.join(&change.path))
                .is_ok_and(|b| revision_of(&b) == revision);
            if !landed {
                if undo.is_empty() {
                    drop(guard);
                    return ReorderOutcome::rejected(RejectCode::Io, error.to_string());
                }
                let stuck = roll_back(vault, &guard, undo, writer);
                drop(guard);
                vault.refresh(&changed, &[]);
                if stuck.is_empty() {
                    // every written page is back as it was: nothing changed, so the outcome is a rejection
                    return ReorderOutcome::rejected(
                        RejectCode::Io,
                        format!("{error}: the reorder was rolled back"),
                    );
                }
                // some pages could not be put back: the reorder changed files, so it is not a rejection; it
                // reports the pages that keep their new order key and the revisions they have now
                let paths: Vec<&str> = stuck.iter().map(|(_, path, _)| path.as_str()).collect();
                let mut partial = ReorderOutcome {
                    outcome: Outcome::Applied,
                    revisions: BTreeMap::new(),
                    code: None,
                    message: Some(format!(
                        "{error}: the reorder could not be rolled back for {}",
                        paths.join(", ")
                    )),
                    detail: None,
                    warnings: vec!["partial_reorder".into()],
                };
                for (id, _, revision) in stuck {
                    if let Some(revision) = revision {
                        partial.revisions.insert(id, revision);
                    }
                }
                return partial;
            }
            out.warnings.push("dir_sync".into());
        }
        changed.push(change.path.clone());
        out.revisions.insert(id.clone(), revision.clone());
        undo.push((id.clone(), change.clone(), old, revision));
        if vault.journal.commit(&guard, &change).is_err() {
            out.warnings.push("journal".into());
        }
        if vault.history.prune(&guard, &id).is_err() {
            out.warnings.push("history".into());
        }
    }
    drop(guard);
    vault.refresh(&changed, &[]);
    out
}

/// Puts the pages written by a reorder that failed back as they were, newest first. Returns the
/// pages that could not be put back, each with its path and the revision its file has now (`None`
/// if it cannot be read). A page whose file is no longer what the reorder wrote (another writer
/// changed it meanwhile) is left alone and counts as not put back.
fn roll_back(
    vault: &mut Vault,
    guard: &LockGuard,
    written: Vec<(PageId, Change, Option<Vec<u8>>, String)>,
    writer: &str,
) -> Vec<(PageId, String, Option<String>)> {
    let mut stuck = Vec::new();
    let now_on_disk = |vault: &Vault, path: &str| {
        std::fs::read(vault.root.join(path))
            .ok()
            .map(|b| revision_of(&b))
    };
    for (id, change, old, revision) in written.into_iter().rev() {
        let current = std::fs::read(vault.root.join(&change.path));
        if !current.is_ok_and(|bytes| revision_of(&bytes) == revision) {
            let now = now_on_disk(vault, &change.path);
            stuck.push((id, change.path, now));
            continue;
        }
        #[cfg(test)]
        let injected = FAIL_ROLLBACK.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let injected = false;
        let restored = if injected {
            Err(std::io::Error::other("injected rollback failure"))
        } else {
            match &old {
                Some(old) => crate::ops::write_atomic(&vault.root, &change.path, old),
                None => std::fs::remove_file(vault.root.join(&change.path)),
            }
        };
        if restored.is_err() {
            stuck.push((id, change.path, Some(revision)));
            continue;
        }
        // the journal learns of the undo like of any write; a line that fails is not the page's
        let undone = Change {
            path: change.path.clone(),
            old: Some(revision),
            new: old.as_deref().map(revision_of),
            kind: if old.is_some() {
                Kind::Applied
            } else {
                Kind::Deleted
            },
            writer: writer.to_owned(),
            op: None,
        };
        if vault.journal.intent(guard, &undone).is_ok() {
            let _ = vault.journal.commit(guard, &undone);
        }
    }
    stuck
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_support::TempDir;
    use crate::session::OpenOptions;

    fn fixture(files: &[(&str, &[u8])]) -> (TempDir, Vault) {
        let dir = TempDir::new("reorder");
        std::fs::create_dir_all(dir.path().join("vault")).unwrap();
        for (name, bytes) in files {
            dir.write(&format!("vault/{name}"), bytes);
        }
        let vault = open(&dir);
        (dir, vault)
    }
    fn open(dir: &TempDir) -> Vault {
        Vault::open(
            &dir.path().join("vault"),
            OpenOptions {
                state_root: Some(dir.path().join("state")),
            },
        )
        .unwrap()
    }
    fn id(vault: &Vault, path: &str) -> PageId {
        vault.resolve(&PageRef::Path(path.into())).unwrap()
    }
    fn order(vault: &Vault) -> Vec<String> {
        children_of(&vault.index.state.pages, None, false)
            .iter()
            .map(|p| p.path.clone())
            .collect()
    }
    #[test]
    fn first_reorder_persists_and_journals_all_pages() {
        let (dir, mut vault) = fixture(&[
            ("A.md", b"hello\n"),
            ("B.md", b"---\ntitle: Bee # keep\n---\nbody\n"),
            ("C.md", b"world\n"),
        ]);
        let moved = id(&vault, "C.md");
        let out = vault.reorder(&moved, 0, "test");
        assert_eq!(out.outcome, Outcome::Applied);
        assert_eq!(out.revisions.len(), 3);
        assert_eq!(order(&open(&dir)), ["C.md", "A.md", "B.md"]);
        let text = std::fs::read_to_string(dir.path().join("vault/B.md")).unwrap();
        assert!(text.contains("title: Bee # keep\n"));
        assert!(text.ends_with("---\nbody\n"));
        for (id, revision) in &out.revisions {
            let meta = &vault.index.state.pages[id];
            assert_eq!(
                vault.class_of(&meta.path, revision),
                Some(basa_core::ops::WriterClass::Coordinated)
            );
            assert_eq!(vault.history.snapshots(id).unwrap().len(), 1);
        }
    }
    #[test]
    fn keyed_move_writes_only_moved() {
        let (dir, mut vault) = fixture(&[
            ("A.md", b"---\norder: \"a\"\n---\na\n"),
            ("B.md", b"---\norder: \"m\"\n---\nb\n"),
            ("C.md", b"---\norder: \"z\"\n---\nc\n"),
        ]);
        let out = vault.reorder(&id(&vault, "C.md"), 1, "test");
        assert_eq!(out.revisions.len(), 1);
        assert_eq!(order(&open(&dir)), ["A.md", "C.md", "B.md"]);
    }
    #[test]
    fn folder_only_becomes_page_with_same_id() {
        let (dir, mut vault) = fixture(&[("A.md", b"a\n"), ("Folder/Child.md", b"child\n")]);
        let folder = id(&vault, "Folder");
        let out = vault.reorder(&folder, 0, "test");
        assert_eq!(out.outcome, Outcome::Applied);
        let reopened = open(&dir);
        assert_eq!(id(&reopened, "Folder.md"), folder);
        assert_eq!(order(&reopened), ["Folder.md", "A.md"]);
    }
    #[test]
    fn rebalance_spreads_equal_keys() {
        let (dir, mut vault) = fixture(&[
            ("A.md", b"---\nid: \"a\"\norder: \"i\"\n---\na\n"),
            ("B.md", b"---\nid: \"b\"\norder: \"i\"\n---\nb\n"),
            ("P.md", b"p\n"),
        ]);
        let out = vault.reorder(&id(&vault, "P.md"), 1, "test");
        assert_eq!(out.outcome, Outcome::Applied);
        assert_eq!(out.revisions.len(), 3);
        assert_eq!(order(&open(&dir)), ["A.md", "P.md", "B.md"]);
    }
    #[test]
    fn read_only_keyed_sibling_rejects_rebalance_without_changes() {
        let a = b"---\nid: \"a\"\norder: \"i\"\n---\n\xff\n";
        let b = b"---\nid: \"b\"\norder: \"i\"\n---\nb\n";
        let (dir, mut vault) = fixture(&[("A.md", a), ("B.md", b), ("P.md", b"p\n")]);
        let out = vault.reorder(&id(&vault, "P.md"), 1, "test");
        assert_eq!(out.outcome, Outcome::Rejected);
        assert_eq!(
            out.detail,
            Some(json!({"reason":"read_only_sibling", "page":"a"}))
        );
        assert_eq!(std::fs::read(dir.path().join("vault/A.md")).unwrap(), a);
        assert_eq!(std::fs::read(dir.path().join("vault/B.md")).unwrap(), b);
        assert_eq!(
            std::fs::read(dir.path().join("vault/P.md")).unwrap(),
            b"p\n"
        );
    }
    #[test]
    fn a_failed_write_puts_back_the_pages_already_written() {
        let (dir, mut vault) = fixture(&[("A.md", b"a\n"), ("B.md", b"b\n"), ("C.md", b"c\n")]);
        let moved = id(&vault, "C.md");
        let before = order(&vault);
        FAIL_WRITE_AT.with(|fault| fault.set(Some(1)));
        let out = vault.reorder(&moved, 0, "test");
        FAIL_WRITE_AT.with(|fault| fault.set(None));
        assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
        assert_eq!(out.code, Some(RejectCode::Io));
        assert!(out.revisions.is_empty());
        assert!(
            out.message
                .as_deref()
                .is_some_and(|m| m.contains("rolled back")),
            "{out:?}"
        );
        for (name, text) in [("A.md", "a\n"), ("B.md", "b\n"), ("C.md", "c\n")] {
            assert_eq!(
                std::fs::read(dir.path().join("vault").join(name)).unwrap(),
                text.as_bytes(),
                "{name}"
            );
        }
        assert_eq!(order(&vault), before);
        assert_eq!(order(&vault), order(&open(&dir)));
        // a retry plans again and applies
        let retry = vault.reorder(&moved, 0, "test");
        assert_eq!(retry.outcome, Outcome::Applied);
        assert!(retry.warnings.is_empty());
        assert_eq!(order(&open(&dir)), ["C.md", "A.md", "B.md"]);
    }

    #[test]
    fn a_folder_page_created_by_a_failed_reorder_is_removed_again() {
        // whichever write fails, the folder page's new file is not left behind
        for failing in 1..3 {
            let (dir, mut vault) = fixture(&[
                ("A.md", b"a\n"),
                ("Folder/Child.md", b"child\n"),
                ("Z.md", b"z\n"),
            ]);
            let z = id(&vault, "Z.md");
            let before = order(&vault);
            FAIL_WRITE_AT.with(|fault| fault.set(Some(failing)));
            let out = vault.reorder(&z, 0, "test");
            FAIL_WRITE_AT.with(|fault| fault.set(None));
            assert_eq!(out.outcome, Outcome::Rejected, "write {failing}: {out:?}");
            assert!(
                !dir.path().join("vault/Folder.md").exists(),
                "write {failing}: the created page file is gone"
            );
            assert_eq!(
                std::fs::read(dir.path().join("vault/A.md")).unwrap(),
                b"a\n"
            );
            assert_eq!(
                std::fs::read(dir.path().join("vault/Z.md")).unwrap(),
                b"z\n"
            );
            assert_eq!(order(&vault), before, "write {failing}");
        }
    }

    #[test]
    fn a_rollback_that_fails_reports_the_pages_it_changed_and_is_no_rejection() {
        // `rejected` means nothing changed. A page the rollback could not put back keeps its new order
        // key, so the reorder is `applied` with `partial_reorder` and names that page's revision.
        let (dir, mut vault) = fixture(&[("A.md", b"a\n"), ("B.md", b"b\n"), ("C.md", b"c\n")]);
        let c = id(&vault, "C.md");
        FAIL_WRITE_AT.with(|fault| fault.set(Some(1)));
        FAIL_ROLLBACK.with(|fault| fault.set(true));
        let out = vault.reorder(&c, 0, "test");
        FAIL_WRITE_AT.with(|fault| fault.set(None));
        FAIL_ROLLBACK.with(|fault| fault.set(false));
        assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        assert!(
            out.warnings.iter().any(|w| w == "partial_reorder"),
            "{out:?}"
        );
        assert_eq!(out.revisions.len(), 1, "{out:?}");
        let (page, revision) = out.revisions.iter().next().unwrap();
        let on_disk: Vec<String> = ["A.md", "B.md", "C.md"]
            .iter()
            .map(|p| revision_of(&std::fs::read(dir.path().join("vault").join(p)).unwrap()))
            .collect();
        assert!(
            on_disk.contains(revision),
            "the reported revision {revision} of {page} is a file's"
        );
        assert!(
            out.message
                .as_deref()
                .unwrap_or_default()
                .contains("could not be rolled back")
        );
    }
}
