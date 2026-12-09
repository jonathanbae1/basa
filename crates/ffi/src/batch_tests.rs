//! The app never shows part of a batch that a killed process left. A process that
//! has the vault open settles the batch before a page read, before a sync walk and before its watcher's change batch,
//! and a batch that cannot be settled fences the vault. The batch is left half applied the way a kill leaves it: its
//! record is committed and only some of its files are written (`basa_vault::batch::stop_settling_after`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use basa_core::ops::{Change, OnConflict, Outcome, Snapshot, WriteRequest, revision_of};
use basa_vault::batch::{BatchMeta, stop_settling_after};
use basa_vault::session::{OpenOptions, PageRef, Vault};
use basa_vault::watch::ChangeBatch;
use serde_json::json;

use super::*;

static NEXT: AtomicU32 = AtomicU32::new(0);

struct Recorder(Mutex<Sender<FfiChangeEvent>>);

impl VaultSubscriber for Recorder {
    fn on_event(&self, event: FfiChangeEvent) {
        let _ = self.0.lock().unwrap().send(event);
    }
}

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let root = std::env::temp_dir().join(format!(
            "basa-ffi-batch-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("vault")).unwrap();
        for (name, id) in [("A.md", "aaaa"), ("B.md", "bbbb"), ("C.md", "cccc")] {
            fs::write(
                root.join("vault").join(name),
                format!("---\nid: {id}\n---\nbody of {name}\n"),
            )
            .unwrap();
        }
        Fixture { root }
    }

    fn vault_dir(&self) -> String {
        self.root.join("vault").to_str().unwrap().to_owned()
    }

    fn options(&self) -> OpenOptions {
        OpenOptions {
            state_root: Some(self.root.join("state")),
        }
    }

    fn handle(&self) -> (Arc<VaultHandle>, Receiver<FfiChangeEvent>) {
        let handle = VaultHandle::open_with(&self.vault_dir(), self.options()).unwrap();
        let (send, receive) = mpsc::channel();
        handle.subscribe(Arc::new(Recorder(Mutex::new(send))));
        (handle, receive)
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.root.join("vault").join(name)).unwrap()
    }

    fn state_dir(&self) -> PathBuf {
        fs::read_dir(self.root.join("state/vaults"))
            .unwrap()
            .flatten()
            .next()
            .unwrap()
            .path()
    }

    /// What a process killed after `landed` of the batch's three files leaves: the record committed, `landed` files written.
    fn leave_half_applied(&self, landed: usize) {
        let mut vault =
            Vault::open(std::path::Path::new(&self.vault_dir()), self.options()).unwrap();
        let (plan, mut scratch) = vault.begin_batch().unwrap();
        for (name, id) in [("A.md", "aaaa"), ("B.md", "bbbb"), ("C.md", "cccc")] {
            let base = scratch
                .read_page(&PageRef::Path(name.into()))
                .unwrap()
                .revision;
            let out = scratch.write(WriteRequest {
                path: name.into(),
                base: Some(base),
                change: Change::Replace {
                    bytes: format!("---\nid: {id}\n---\nbatched {name}\n").into_bytes(),
                },
                writer: "claude".into(),
                resolves: Vec::new(),
                snapshot: Snapshot::IfDue,
                on_conflict: OnConflict::Reject,
                tag: None,
                conflict_name: None,
            });
            assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
        }
        stop_settling_after(Some(landed));
        let meta = BatchMeta {
            writer: "claude".into(),
            idempotency_key: None,
            keep_without_effects: false,
            args_hash: None,
            reply: json!({ "outcome": "applied" }),
        };
        let result = plan.commit(&mut vault, scratch, meta);
        stop_settling_after(None);
        assert!(result.is_err(), "the batch stopped after {landed} files");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_handle_that_stays_open_reads_the_whole_batch_of_a_killed_process() {
    let fixture = Fixture::new();
    let (handle, _events) = fixture.handle();
    fixture.leave_half_applied(1);
    assert!(
        fixture.text("A.md").contains("batched") && fixture.text("C.md").contains("body of"),
        "one file of three"
    );

    // a file the batch had not reached
    let read = handle.read_page("cccc".into()).unwrap();
    assert_eq!(read.revision, revision_of(fixture.text("C.md").as_bytes()));
    assert!(fixture.text("C.md").contains("batched C.md"));
    assert!(fixture.text("B.md").contains("batched B.md"));
    assert!(
        fs::read_dir(fixture.state_dir().join("batches"))
            .unwrap()
            .flatten()
            .all(|entry| !entry
                .file_name()
                .to_string_lossy()
                .ends_with(".pending.json"))
    );
}

#[test]
fn a_change_batch_from_the_watcher_is_published_only_after_the_settling() {
    let fixture = Fixture::new();
    let (handle, events) = fixture.handle();
    fixture.leave_half_applied(1);
    // the watcher saw the first file change and reports it alone
    handle.shared.apply_batch(ChangeBatch {
        changed: vec!["A.md".into()],
        removed: Vec::new(),
        reports: Vec::new(),
    });
    let event = events
        .recv_timeout(Duration::from_secs(5))
        .expect("one event");
    let mut changed = event.changed.clone();
    changed.sort();
    assert_eq!(
        changed,
        ["aaaa", "bbbb", "cccc"],
        "the event names all three pages: {event:?}"
    );
    assert_eq!(
        event.origin,
        FfiChangeOrigin::Coordinated,
        "the batch is a coordinated change, not a direct write"
    );
    assert!(
        events.recv_timeout(Duration::from_millis(300)).is_err(),
        "and there is no second event"
    );
}

#[test]
fn a_sync_walk_starts_from_the_whole_batch() {
    let fixture = Fixture::new();
    let (handle, _events) = fixture.handle();
    handle
        .sync_configure("http://127.0.0.1:9".into(), "laptop".into())
        .unwrap();
    fixture.leave_half_applied(2);
    // the hub is not there: the cycle fails, but the vault was settled before it walked
    let report = handle.sync_now("token".into()).unwrap();
    assert!(!report.errors.is_empty(), "{report:?}");
    assert!(fixture.text("C.md").contains("batched C.md"));
}

#[cfg(unix)]
#[test]
fn a_batch_that_cannot_be_settled_fences_the_handle_and_the_next_open() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let (handle, _events) = fixture.handle();
    fixture.leave_half_applied(1);
    let batches = fixture.state_dir().join("batches");
    fs::set_permissions(&batches, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::File::create(batches.join("probe")).is_ok() {
        // a process that ignores permissions cannot show the fence
        let _ = fs::remove_file(batches.join("probe"));
        fs::set_permissions(&batches, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    match handle.read_page("cccc".into()) {
        Err(VaultError::Io { message, .. }) => {
            assert!(message.starts_with("batch_pending"), "{message}");
        }
        other => panic!("the read is refused: {other:?}"),
    }
    match VaultHandle::open_with(&fixture.vault_dir(), fixture.options()) {
        Err(VaultError::Io { message, .. }) => {
            assert!(message.starts_with("batch_pending"), "{message}");
        }
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("the vault opened with a batch that cannot be settled"),
    }
    fs::set_permissions(&batches, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        handle.read_page("cccc".into()).is_ok(),
        "a retry settles it"
    );
    assert!(fixture.text("C.md").contains("batched C.md"));
}
