//! Version history and the agent inbox for the Mac app: the page's versions, the diff
//! between two of them, restore and revert as the app's own writes, and the changes agents made.

use std::collections::BTreeMap;
use std::sync::Arc;

use basa_core::diff::{self, DiffKind, PageDiff};
use basa_core::model::{PageId, PageMeta};
use basa_core::ops::{OnConflict, Outcome, WriteOutcome};
use basa_vault::session::PageRef;
use basa_vault::versions::{AgentChange, Version, VersionSource};

use crate::{
    FfiAgentChange, FfiChangeOrigin, FfiDiffKind, FfiDiffLine, FfiHunk, FfiKeyChange, FfiPageDiff,
    FfiRange, FfiRevertOutcome, FfiVersion, FfiVersionSource, Shared, VaultError, convert, lock,
};

/// The writer the app's own writes carry; the agent inbox leaves it out.
const WRITER: &str = "app";

fn version(version: Version) -> FfiVersion {
    FfiVersion {
        revision: version.revision,
        t_ms: version.t_ms,
        writer: version.writer,
        source: match version.source {
            VersionSource::Current => FfiVersionSource::Current,
            VersionSource::Change => FfiVersionSource::Change,
            VersionSource::Snapshot => FfiVersionSource::Snapshot,
        },
        kind: version.kind,
    }
}

pub(crate) fn page_diff_record(diff: PageDiff) -> FfiPageDiff {
    FfiPageDiff {
        frontmatter: diff
            .frontmatter
            .into_iter()
            .map(|change| FfiKeyChange {
                key: change.key,
                old: change.old,
                new: change.new,
            })
            .collect(),
        hunks: diff
            .hunks
            .into_iter()
            .map(|hunk| FfiHunk {
                old_start: hunk.old_start,
                new_start: hunk.new_start,
                lines: hunk
                    .lines
                    .into_iter()
                    .map(|line| FfiDiffLine {
                        kind: match line.kind {
                            DiffKind::Context => FfiDiffKind::Context,
                            DiffKind::Added => FfiDiffKind::Added,
                            DiffKind::Removed => FfiDiffKind::Removed,
                        },
                        text: line.text,
                        changed: line
                            .changed
                            .into_iter()
                            .map(|(start, end)| FfiRange { start, end })
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
        identical: diff.identical,
    }
}

pub(crate) fn page_versions(
    shared: &Arc<Shared>,
    page_id: String,
) -> Result<Vec<FfiVersion>, VaultError> {
    let vault = lock(&shared.vault);
    vault
        .versions(&page_id)
        .map(|versions| versions.into_iter().map(version).collect())
        .map_err(|error| convert::page_error(error, &page_id))
}

pub(crate) fn page_diff(
    shared: &Arc<Shared>,
    page_id: String,
    from_revision: Option<String>,
    to_revision: Option<String>,
) -> Result<FfiPageDiff, VaultError> {
    let vault = lock(&shared.vault);
    let fail = |error| convert::page_error(error, &page_id);
    let from = match &from_revision {
        Some(revision) => vault.version_bytes(&page_id, revision).map_err(fail)?,
        None => Vec::new(),
    };
    let to = match &to_revision {
        Some(revision) => vault.version_bytes(&page_id, revision),
        None => vault
            .read_page(&PageRef::Id(page_id.clone()))
            .map(|read| read.bytes),
    }
    .map_err(fail)?;
    Ok(page_diff_record(diff::diff_pages(&from, &to)))
}

/// The revision a coordinated write left, or why it was refused.
fn written(outcome: WriteOutcome, what: &str) -> Result<String, VaultError> {
    match (outcome.outcome, outcome.revision) {
        (Outcome::Applied | Outcome::Merged, Some(revision)) => Ok(revision),
        (Outcome::Applied | Outcome::Merged, None) => Err(VaultError::Internal {
            message: format!("{what} succeeded but returned no revision"),
        }),
        (other, _) => Err(VaultError::WriteRefused {
            message: outcome
                .message
                .unwrap_or_else(|| format!("{what} was not applied ({other:?})")),
        }),
    }
}

pub(crate) fn restore_version(
    shared: &Arc<Shared>,
    page_id: String,
    revision: String,
) -> Result<String, VaultError> {
    restore_version_checked(shared, page_id, revision, None)
}

pub(crate) fn restore_version_if_current(
    shared: &Arc<Shared>,
    page_id: String,
    revision: String,
    expected_current: String,
) -> Result<String, VaultError> {
    restore_version_checked(shared, page_id, revision, Some(expected_current))
}

fn restore_version_checked(
    shared: &Arc<Shared>,
    page_id: String,
    revision: String,
    expected_current: Option<String>,
) -> Result<String, VaultError> {
    let mut vault = lock(&shared.vault);
    require_page(&vault, &page_id)?;
    // the app's restore: a person is there to see a conflict copy
    let outcome = match expected_current {
        Some(expected) => vault.restore_version_if_current(
            &page_id,
            &revision,
            &expected,
            WRITER,
            OnConflict::Copy,
        ),
        None => vault.restore_version(&page_id, &revision, WRITER, OnConflict::Copy),
    };
    let revision = written(outcome, "the restore")?;
    shared.publish(
        &vault,
        vec![page_id],
        Vec::new(),
        Vec::new(),
        FfiChangeOrigin::Coordinated,
    );
    Ok(revision)
}

pub(crate) fn revert_change(
    shared: &Arc<Shared>,
    page_id: String,
    old_revision: Option<String>,
    new_revision: String,
) -> Result<FfiRevertOutcome, VaultError> {
    let mut vault = lock(&shared.vault);
    require_page(&vault, &page_id)?;
    let outcome = vault.revert_change(&page_id, old_revision.as_deref(), &new_revision, WRITER);
    let against = reverted_against(&outcome);
    let revision = written(outcome, "the revert")?;
    let Some(against) = against else {
        return Err(VaultError::Internal {
            message: "the revert succeeded but names no revision it was built on".to_owned(),
        });
    };
    shared.publish(
        &vault,
        vec![page_id],
        Vec::new(),
        Vec::new(),
        FfiChangeOrigin::Coordinated,
    );
    Ok(FfiRevertOutcome { revision, against })
}

/// The revision of the file the revert's result was built on. The revert is planned on the file read under the vault lock and
/// written with that revision as `base`: an `Applied` write has `base` only, and it is the file as it was. A `Merged` write
/// means another process wrote between the plan and the write; `against` then names the file the write found, which the
/// result also contains, so it is what a later undo of the revert must go back to.
fn reverted_against(outcome: &WriteOutcome) -> Option<String> {
    outcome.against.clone().or_else(|| outcome.base.clone())
}

fn require_page(vault: &basa_vault::session::Vault, page_id: &str) -> Result<(), VaultError> {
    if vault.index().state.pages.contains_key(page_id) {
        Ok(())
    } else {
        Err(VaultError::PageNotFound {
            page_id: page_id.to_owned(),
        })
    }
}

pub(crate) fn agent_changes(
    shared: &Arc<Shared>,
    since_ms: u64,
) -> Result<Vec<FfiAgentChange>, VaultError> {
    let vault = lock(&shared.vault);
    let pages = &vault.index().state.pages;
    let changes = vault
        .agent_changes(since_ms)
        .map_err(|error| convert::page_error(error, ""))?;
    Ok(changes
        .into_iter()
        .map(|change| agent_change_record(pages, change))
        .collect())
}

pub(crate) fn agent_change_record(
    pages: &BTreeMap<PageId, PageMeta>,
    change: AgentChange,
) -> FfiAgentChange {
    FfiAgentChange {
        title: pages
            .get(&change.page_id)
            .map_or_else(String::new, |meta| meta.display_title().to_owned()),
        page_id: change.page_id,
        path: change.path,
        t_ms: change.t_ms,
        writer: change.writer,
        kind: change.kind,
        old_revision: change.old,
        new_revision: change.new,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use basa_core::ops::{Change, Outcome, Snapshot, WriteRequest};
    use basa_vault::session::OpenOptions;

    use crate::{
        FfiChangeEvent, FfiChangeOrigin, FfiDiffKind, FfiVersionSource, VaultError, VaultHandle,
        VaultSubscriber, lock,
    };

    static NEXT: AtomicUsize = AtomicUsize::new(0);
    const ID: &str = "page-a";

    fn page(body: &str) -> String {
        format!("---\nid: \"{ID}\"\ntitle: Notes\n---\n{body}")
    }

    fn fixture(body: &str) -> (Arc<VaultHandle>, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "basa-versions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("vault")).unwrap();
        fs::write(root.join("vault/Notes.md"), page(body)).unwrap();
        let handle = VaultHandle::open_with(
            root.join("vault").to_str().unwrap(),
            OpenOptions {
                state_root: Some(root.join("state")),
            },
        )
        .unwrap();
        (handle, root)
    }

    /// A write by an arbitrary writer, which the handle itself does not offer (only the app's).
    fn write_as(handle: &VaultHandle, writer: &str, body: &str) -> String {
        let mut vault = lock(&handle.shared.vault);
        let base = vault
            .read_page(&basa_vault::session::PageRef::Id(ID.into()))
            .unwrap()
            .revision;
        let out = vault.write(WriteRequest {
            path: "Notes.md".into(),
            base: Some(base),
            change: Change::Replace {
                bytes: page(body).into_bytes(),
            },
            writer: writer.into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        });
        assert!(
            matches!(out.outcome, Outcome::Applied | Outcome::Merged),
            "{out:?}"
        );
        out.revision.unwrap()
    }

    struct Recorder(std::sync::Mutex<std::sync::mpsc::Sender<FfiChangeEvent>>);

    impl VaultSubscriber for Recorder {
        fn on_event(&self, event: FfiChangeEvent) {
            let _ = self.0.lock().unwrap().send(event);
        }
    }

    #[test]
    fn versions_name_the_writers_and_the_diff_shows_what_changed() {
        let (handle, root) = fixture("one\ntwo\n");
        let first = handle.read_page(ID.into()).unwrap().revision;
        let by_agent = write_as(&handle, "agent-x", "one\ntwo changed\n");

        let versions = handle.page_versions(ID.into()).unwrap();
        assert_eq!(versions[0].source, FfiVersionSource::Current);
        assert_eq!(
            (versions[0].revision.as_str(), versions[0].writer.as_str()),
            (by_agent.as_str(), "agent-x")
        );
        assert_eq!(versions[1].revision, first);

        let diff = handle
            .page_diff(ID.into(), Some(first.clone()), None)
            .unwrap();
        assert!(!diff.identical);
        let lines = &diff.hunks[0].lines;
        let removed = lines
            .iter()
            .find(|l| l.kind == FfiDiffKind::Removed)
            .unwrap();
        let added = lines.iter().find(|l| l.kind == FfiDiffKind::Added).unwrap();
        assert_eq!(
            (removed.text.as_str(), added.text.as_str()),
            ("two", "two changed")
        );
        assert_eq!(
            added
                .changed
                .iter()
                .map(|r| (r.start, r.end))
                .collect::<Vec<_>>(),
            [(3, 11)]
        );
        assert!(
            handle
                .page_diff(ID.into(), Some(first.clone()), Some(first))
                .unwrap()
                .identical
        );
        assert!(matches!(
            handle.page_versions("nope".into()),
            Err(VaultError::PageNotFound { .. })
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_page_an_agent_created_shows_in_the_inbox_and_diffs_from_nothing_as_added_lines() {
        let (handle, root) = fixture("one\n");
        let created = {
            let mut vault = lock(&handle.shared.vault);
            let out = vault.write(WriteRequest {
                path: "Made.md".into(),
                base: None,
                change: Change::Replace {
                    bytes: b"---\nid: \"page-b\"\n---\nfirst\nsecond\n".to_vec(),
                },
                writer: "agent-x".into(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: basa_core::ops::OnConflict::default(),
                tag: None,
                conflict_name: None,
            });
            assert!(
                matches!(out.outcome, Outcome::Applied | Outcome::Merged),
                "{out:?}"
            );
            out.revision.unwrap()
        };

        let inbox = handle.agent_changes(0).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(
            (inbox[0].page_id.as_str(), inbox[0].kind.as_str()),
            ("page-b", "created")
        );
        assert_eq!(inbox[0].old_revision, None);
        assert_eq!(inbox[0].new_revision.as_deref(), Some(created.as_str()));

        let diff = handle
            .page_diff("page-b".into(), None, Some(created))
            .unwrap();
        assert!(!diff.identical);
        let lines: Vec<_> = diff.hunks.iter().flat_map(|h| &h.lines).collect();
        assert_eq!(
            lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert!(lines.iter().all(|l| l.kind == FfiDiffKind::Added));
        assert_eq!(diff.frontmatter.len(), 1, "the id key is added too");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_inbox_lists_agent_changes_with_the_page_title_and_the_app_can_undo_one() {
        let (handle, root) = fixture("alpha\n\nbeta\n");
        let first = handle.read_page(ID.into()).unwrap().revision;
        let by_agent = write_as(&handle, "agent-x", "alpha\n\nBETA\n");

        let inbox = handle.agent_changes(0).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(
            (inbox[0].title.as_str(), inbox[0].writer.as_str()),
            ("Notes", "agent-x")
        );
        assert_eq!(inbox[0].old_revision.as_deref(), Some(first.as_str()));
        assert_eq!(inbox[0].new_revision.as_deref(), Some(by_agent.as_str()));

        let (send, receive) = std::sync::mpsc::channel();
        handle.subscribe(Arc::new(Recorder(std::sync::Mutex::new(send))));
        let reverted = handle
            .revert_change(ID.into(), Some(first.clone()), by_agent.clone())
            .unwrap();
        assert_eq!(reverted.revision, first);
        assert_eq!(
            reverted.against, by_agent,
            "the revert was built on the file as the agent left it"
        );
        assert_eq!(
            fs::read_to_string(root.join("vault/Notes.md")).unwrap(),
            page("alpha\n\nbeta\n")
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut published = false;
        while !published && Instant::now() < deadline {
            if let Ok(event) = receive.recv_timeout(Duration::from_millis(200)) {
                published = event.origin == FfiChangeOrigin::Coordinated && event.changed == [ID];
            }
        }
        assert!(published, "no coordinated event named the reverted page");
        assert_eq!(
            handle.agent_changes(0).unwrap().len(),
            1,
            "the app's own revert is not an agent change"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_revert_names_the_revision_of_the_file_it_was_built_on_even_after_a_later_write() {
        let (handle, root) = fixture("alpha\n\nbeta\n\ngamma\n");
        let first = handle.read_page(ID.into()).unwrap().revision;
        let by_agent = write_as(&handle, "agent-x", "alpha\n\nBETA\n\ngamma\n");
        // the caller last read the page before the agent wrote; the app (or another process) wrote after
        let later = write_as(&handle, "app", "alpha\n\nBETA\n\nGAMMA\n");
        assert_ne!(later, by_agent);

        let reverted = handle
            .revert_change(ID.into(), Some(first), by_agent.clone())
            .unwrap();
        assert_eq!(
            reverted.against, later,
            "not the agent's revision and not a revision the caller read earlier"
        );
        assert_ne!(reverted.revision, later);
        assert_eq!(
            fs::read_to_string(root.join("vault/Notes.md")).unwrap(),
            page("alpha\n\nbeta\n\nGAMMA\n")
        );

        // undoing the revert from what it returned puts the agent's change back and keeps the later edit
        let undone = handle
            .revert_change(ID.into(), Some(reverted.against), reverted.revision.clone())
            .unwrap();
        assert_eq!(
            fs::read_to_string(root.join("vault/Notes.md")).unwrap(),
            page("alpha\n\nBETA\n\nGAMMA\n")
        );
        assert_eq!(
            undone.against, reverted.revision,
            "the undo was built on the file the revert wrote"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_refused_revert_and_a_restore_of_a_lost_revision_are_write_refusals() {
        let (handle, root) = fixture("alpha\n\nbeta\n");
        let first = handle.read_page(ID.into()).unwrap().revision;
        let by_agent = write_as(&handle, "agent-x", "alpha\n\nBETA\n");
        write_as(&handle, "app", "alpha\n\nbeta two\n");
        let before = fs::read(root.join("vault/Notes.md")).unwrap();

        let Err(VaultError::WriteRefused { message }) =
            handle.revert_change(ID.into(), Some(first.clone()), by_agent.clone())
        else {
            panic!("a conflicting revert must be refused");
        };
        assert!(message.contains("beta two"), "{message}");
        assert!(matches!(
            handle.revert_change(ID.into(), None, by_agent),
            Err(VaultError::WriteRefused { .. })
        ));
        assert!(matches!(
            handle.restore_version(ID.into(), "2".repeat(64)),
            Err(VaultError::WriteRefused { .. })
        ));
        assert!(matches!(
            handle.restore_version("nope".into(), first),
            Err(VaultError::PageNotFound { .. })
        ));
        assert_eq!(fs::read(root.join("vault/Notes.md")).unwrap(), before);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_restore_refuses_when_the_page_moved_after_review() {
        let (handle, root) = fixture("one\n");
        let first = handle.read_page(ID.into()).unwrap().revision;
        let reviewed = write_as(&handle, "agent-x", "two\n");
        let unseen = write_as(&handle, "agent-y", "three\n");
        let before = fs::read(root.join("vault/Notes.md")).unwrap();
        let Err(VaultError::WriteRefused { message }) =
            handle.restore_version_if_current(ID.into(), first.clone(), reviewed)
        else {
            panic!("a restore of a page that changed after review must be refused");
        };
        assert!(message.contains("changed"), "{message}");
        assert_eq!(fs::read(root.join("vault/Notes.md")).unwrap(), before);
        let restored = handle
            .restore_version_if_current(ID.into(), first.clone(), unseen)
            .unwrap();
        assert_eq!(restored, first);
        assert_eq!(
            fs::read_to_string(root.join("vault/Notes.md")).unwrap(),
            page("one\n")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restoring_puts_the_old_bytes_back_as_the_apps_write() {
        let (handle, root) = fixture("one\n");
        let first = handle.read_page(ID.into()).unwrap().revision;
        write_as(&handle, "agent-x", "two\n");
        assert_eq!(
            handle.restore_version(ID.into(), first.clone()).unwrap(),
            first
        );
        assert_eq!(
            fs::read_to_string(root.join("vault/Notes.md")).unwrap(),
            page("one\n")
        );
        let versions = handle.page_versions(ID.into()).unwrap();
        assert_eq!(
            (versions[0].revision.as_str(), versions[0].writer.as_str()),
            (first.as_str(), "app")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
