//! What goes wrong during a cycle: typing between the snapshot and the adoption, a lost
//! reply, a blob that changed, a new epoch, a held cycle lock, a directory that cannot be read.

mod cycle_common;

use basa_sync::cycle::Hooks;
use basa_sync::state::State;
use basa_sync::transport::{Transport, TransportError};
use cycle_common::{Rig, copies_in, page, sha};

const A: &[u8] = b"---\nid: pa\n---\nOne\n\nTwo\n\nThree\n";

fn rig(names: &[&str]) -> Rig {
    let files: Vec<(&str, &[u8])> = vec![
        ("Alpha.md", A),
        ("Notes/Beta.md", b"---\nid: pb\n---\nBeta text\n"),
        ("img/logo.png", b"PNG-1"),
    ];
    let rig = Rig::new(names, &files);
    rig.settle(1);
    rig
}

fn state_of(device: &cycle_common::Device) -> State {
    State::load(&device.state_dir()).unwrap()
}

// ---- typing during a cycle -------------------------------------------------------------------------------------

#[test]
fn typing_in_another_block_during_a_cycle_merges_with_the_hub_page_and_is_pushed_next() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne by alice\n\nTwo\n\nThree\n",
    );
    alice.cycle();

    let typed = || {
        bob.write(
            "Alpha.md",
            b"---\nid: pa\n---\nOne\n\nTwo\n\nThree typed by bob\n",
        );
    };
    let report = bob.cycle_with(Hooks {
        before_adopt: Some(&typed),
        ..Hooks::default()
    });
    assert!(
        report.deferred.is_empty(),
        "a clean merge is adopted: {report:?}"
    );
    let merged = bob.read("Alpha.md");
    assert!(
        merged.contains("One by alice") && merged.contains("Three typed by bob"),
        "{merged}"
    );

    rig.settle(2);
    rig.assert_converged();
    assert!(copies_in(&rig.hub.files(), "Alpha.md").is_empty());
    assert!(rig.hub.read("Alpha.md").contains("Three typed by bob"));
}

#[test]
fn typing_in_the_same_block_during_a_cycle_defers_the_item_and_loses_nothing() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    let base_rev = sha(A);
    alice.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne\n\nTwo by alice\n\nThree\n",
    );
    alice.cycle();

    let typed = || {
        bob.write(
            "Alpha.md",
            b"---\nid: pa\n---\nOne\n\nTwo typed by bob\n\nThree\n",
        );
    };
    let report = bob.cycle_with(Hooks {
        before_adopt: Some(&typed),
        ..Hooks::default()
    });
    assert_eq!(report.deferred.len(), 1, "{report:?}");
    assert_eq!(report.deferred[0].path, "Alpha.md");
    assert!(
        !report.complete,
        "the hub's seq is not saved while an item waits"
    );
    // The typed text is still the local page; nothing was written next to it.
    assert!(bob.read("Alpha.md").contains("Two typed by bob"));
    assert!(copies_in(&bob.files(), "Alpha.md").is_empty());
    // The deferred item keeps its old base.
    assert_eq!(state_of(bob).base.entries["alpha.md"].rev, base_rev);

    // The next cycle pushes the typed page against the old base: the hub keeps one copy.
    let report = bob.cycle();
    assert_eq!(report.conflicts.len(), 1, "{report:?}");
    rig.settle(2);
    rig.assert_converged();
    for files in [rig.hub.files(), alice.files(), bob.files()] {
        let copies = copies_in(&files, "Alpha.md");
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert!(String::from_utf8_lossy(&files[&copies[0]]).contains("Two typed by bob"));
        assert!(String::from_utf8_lossy(&files["Alpha.md"]).contains("Two by alice"));
    }
}

#[test]
fn typing_in_a_page_the_hub_deleted_keeps_the_page_and_it_goes_back_to_the_hub() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.remove("Notes/Beta.md");
    alice.cycle();
    let typed = || {
        bob.write(
            "Notes/Beta.md",
            b"---\nid: pb\n---\nBeta text typed by bob\n",
        );
    };
    let report = bob.cycle_with(Hooks {
        before_adopt: Some(&typed),
        ..Hooks::default()
    });
    assert_eq!(report.deferred.len(), 1, "{report:?}");
    assert!(bob.read("Notes/Beta.md").contains("typed by bob"));
    rig.settle(2);
    rig.assert_converged();
    assert!(
        rig.hub.read("Notes/Beta.md").contains("typed by bob"),
        "the edit wins over the delete"
    );
}

#[test]
fn a_file_changed_between_the_walk_and_the_upload_is_left_for_the_next_cycle() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write("Alpha.md", b"---\nid: pa\n---\nOne\n\nTwo first\n\nThree\n");
    alice.write("img/logo.png", b"PNG-first");
    let retype = || {
        alice.write(
            "Alpha.md",
            b"---\nid: pa\n---\nOne\n\nTwo second\n\nThree\n",
        );
        alice.write("img/logo.png", b"PNG-second");
    };
    let report = alice.cycle_with(Hooks {
        after_walk: Some(&retype),
        ..Hooks::default()
    });
    assert_eq!(
        report.pushed.puts, 0,
        "neither file is sent as the revision the walk saw: {report:?}"
    );
    assert_eq!(report.deferred.len(), 2, "{report:?}");
    assert_eq!(rig.hub.files()["Alpha.md"], A, "nothing half-sent");
    rig.settle(2);
    rig.assert_converged();
    assert!(rig.hub.read("Alpha.md").contains("Two second"));
    assert_eq!(rig.hub.files()["img/logo.png"], b"PNG-second");
    assert!(bob.read("Alpha.md").contains("Two second"));
}

// ---- failures of the transport ----------------------------------------------------------------------------------

#[test]
fn a_reply_lost_after_the_hub_applied_the_op_resumes_without_a_second_conflict_copy() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne\n\nTwo by alice\n\nThree\n",
    );
    alice.cycle();
    bob.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne\n\nTwo by bob\n\nThree\n",
    );
    // The first push (the base goes up after `base_missing`) is answered, the second is lost after it was applied.
    rig.hub.drop_push_replies(1);
    let report = bob.try_cycle(Hooks::default());
    assert!(!report.errors.is_empty(), "{report:?}");
    let pending = state_of(bob).pending;
    assert!(!pending.is_empty(), "the op stays pending");
    let before = rig.hub.applied().len();

    let report = bob.cycle();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        rig.hub.applied().len(),
        before,
        "the hub replayed its receipt and applied nothing again"
    );
    assert!(state_of(bob).pending.is_empty());
    rig.settle(2);
    rig.assert_converged();
    assert_eq!(copies_in(&rig.hub.files(), "Alpha.md").len(), 1);
}

#[test]
fn a_blob_that_changed_on_the_hub_makes_the_cycle_plan_again() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    let edited = b"---\nid: pa\n---\nOne\n\nTwo hub\n\nThree\n";
    alice.write("Alpha.md", edited);
    alice.cycle();
    rig.hub.hide_blob_once(&sha(edited));
    let report = bob.cycle();
    assert_eq!(report.rounds, 2, "{report:?}");
    assert_eq!(bob.read("Alpha.md").as_bytes(), edited);
    assert!(report.complete, "{report:?}");
}

/// A transport whose pushes the hub refuses as out of order (409).
struct OutOfOrder<'a>(&'a cycle_common::Link);

impl Transport for OutOfOrder<'_> {
    fn manifest(
        &self,
        etag: Option<&str>,
    ) -> Result<Option<basa_sync::protocol::Manifest>, TransportError> {
        self.0.manifest(etag)
    }
    fn get_blob(
        &self,
        rev: &str,
        dest: &std::path::Path,
    ) -> Result<basa_sync::BlobFetch, TransportError> {
        self.0.get_blob(rev, dest)
    }
    fn put_blob(&self, rev: &str, src: &std::path::Path) -> Result<(), TransportError> {
        self.0.put_blob(rev, src)
    }
    fn push(
        &self,
        _: &basa_sync::protocol::PushRequest,
    ) -> Result<basa_sync::protocol::PushReply, TransportError> {
        Err(TransportError::PushOrder(
            "the hub has not seen op 0".into(),
        ))
    }
}

#[test]
fn a_push_the_hub_cannot_order_is_an_error_and_keeps_the_op_for_the_next_cycle() {
    let rig = rig(&["alice"]);
    let alice = rig.dev("alice");
    alice.write("img/logo.png", b"PNG-2");
    let opts = basa_sync::CycleOptions {
        device: "alice",
        ..Default::default()
    };
    let report = basa_sync::cycle(&alice.vault, &OutOfOrder(&alice.link), &opts);
    assert_eq!(report.errors.len(), 1, "{report:?}");
    assert!(report.errors[0].contains("409"), "{report:?}");
    let pending = state_of(alice).pending;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].phase, basa_sync::state::Phase::Uploaded);
    assert_eq!(
        rig.hub.files()["img/logo.png"],
        b"PNG-1",
        "nothing was applied"
    );
    // The next cycle sends the same op and the hub applies it.
    alice.cycle();
    assert_eq!(rig.hub.files()["img/logo.png"], b"PNG-2");
    assert!(state_of(alice).pending.is_empty());
}

#[test]
fn the_cycle_lock_keeps_two_cycles_off_one_vault() {
    let rig = rig(&["alice"]);
    let alice = rig.dev("alice");
    let lock = std::fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(alice.state_dir().join("sync").join("lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let report = alice.try_cycle(Hooks::default());
    assert_eq!(report.errors.len(), 1, "{report:?}");
    assert!(
        report.errors[0].contains("another sync cycle"),
        "{report:?}"
    );
    drop(lock);
    assert!(alice.try_cycle(Hooks::default()).errors.is_empty());
}

// ---- epochs and incomplete listings -----------------------------------------------------------------------------

#[test]
fn a_new_epoch_rebuilds_the_base_from_matching_revisions_and_deletes_nothing() {
    let rig = rig(&["alice"]);
    let alice = rig.dev("alice");
    // Alice moves on (Beta edited, Gamma new, the logo edited) while the hub is replaced by an older copy.
    alice.write("Notes/Beta.md", b"---\nid: pb\n---\nBeta text, newer\n");
    alice.write("Gamma.md", &page("pg", "only on the device"));
    rig.hub.remove("img/logo.png");
    rig.hub.set_epoch("epoch-2");

    let report = alice.cycle();
    assert!(report.epoch_changed, "{report:?}");
    assert_eq!(report.epoch.as_deref(), Some("epoch-2"));
    let files = rig.hub.files();
    assert!(
        files.contains_key("Gamma.md"),
        "a page the hub lacks is created, not deleted on the device"
    );
    assert!(
        files.contains_key("img/logo.png") && alice.exists("img/logo.png"),
        "the logo came back from the device"
    );
    // Beta differs on the two sides with no common base: the hub keeps its version, and the device's goes beside it.
    assert!(
        files.contains_key("Notes/Beta 2.md"),
        "{:?}",
        files.keys().collect::<Vec<_>>()
    );
    assert!(
        files
            .values()
            .any(|b| String::from_utf8_lossy(b).contains("Beta text, newer"))
    );
    rig.settle(2);
    rig.assert_converged();
}

#[cfg(unix)]
#[test]
fn a_directory_that_cannot_be_read_is_reported_and_its_files_are_not_deleted_on_the_hub() {
    use std::os::unix::fs::PermissionsExt;
    let rig = rig(&["alice"]);
    let alice = rig.dev("alice");
    let locked = alice.root.join("Notes");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let report = alice.try_cycle(Hooks::default());
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        report.incomplete.local,
        vec!["Notes".to_owned()],
        "{report:?}"
    );
    assert_eq!(report.pushed.deletes, 0, "{report:?}");
    assert!(rig.hub.exists("Notes/Beta.md"));
    assert!(alice.exists("Notes/Beta.md"));
}

// ---- what state.json promises ---------------------------------------------------------------------------------

#[test]
fn every_markdown_revision_the_base_names_is_stored_for_the_next_merge() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne by alice\n\nTwo\n\nThree\n",
    );
    alice.write("New.md", &page("pn", "new page"));
    rig.settle(2);
    for d in [alice, bob] {
        let state = state_of(d);
        assert!(state.pending.is_empty());
        let vault = d.vault.lock().unwrap();
        for entry in state
            .base
            .entries
            .values()
            .filter(|e| e.path.ends_with(".md"))
        {
            let bytes = vault
                .read_revision(&entry.rev)
                .unwrap_or_else(|| panic!("{} on {}", entry.path, d.name));
            assert_eq!(sha(&bytes), entry.rev);
        }
    }
}

#[test]
fn the_hub_url_and_device_are_kept_in_hub_json() {
    let rig = rig(&["alice"]);
    let alice = rig.dev("alice");
    let config = basa_sync::state::HubConfig {
        url: "https://hub.example:8443".into(),
        device: "alice".into(),
    };
    config.store(&alice.state_dir()).unwrap();
    assert_eq!(
        basa_sync::state::HubConfig::load(&alice.state_dir()).unwrap(),
        Some(config)
    );
    // A cycle leaves it alone.
    alice.cycle();
    assert!(
        basa_sync::state::HubConfig::load(&alice.state_dir())
            .unwrap()
            .is_some()
    );
    let _ = alice.link.manifest(None).unwrap();
}
