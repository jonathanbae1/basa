//! The cycle between two devices and a hub: an edit
//! propagates, offline edits merge or conflict exactly once, delete versus edit, a renamed folder arrives renamed.

mod cycle_common;

use cycle_common::{Rig, copies_in, page};

const A: &[u8] = b"---\nid: pa\n---\nOne\n\nTwo\n\nThree\n";

fn fixture() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Alpha.md", A.to_vec()),
        ("Notes/Beta.md", page("pb", "Beta text")),
        ("img/logo.png", b"PNG-1".to_vec()),
    ]
}

fn rig(names: &[&str]) -> Rig {
    let files = fixture();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let rig = Rig::new(names, &refs);
    // The first cycle of a device rebuilds its base from what both sides hold: nothing is pushed or adopted.
    for d in &rig.devices {
        let report = d.cycle();
        assert_eq!(
            report.pushed.puts + report.pushed.deletes + report.pushed.moves,
            0,
            "{report:?}"
        );
        assert_eq!(report.adopted.puts, 0, "{report:?}");
        assert!(report.complete, "{report:?}");
    }
    rig
}

#[test]
fn an_edit_on_one_device_reaches_the_other() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne\n\nTwo changed\n\nThree\n",
    );
    let report = alice.cycle();
    assert_eq!(report.pushed.puts, 1, "{report:?}");
    assert!(
        report.conflicts.is_empty() && report.deferred.is_empty(),
        "{report:?}"
    );
    assert_eq!(rig.hub.read("Alpha.md"), alice.read("Alpha.md"));

    let report = bob.cycle();
    assert_eq!(report.adopted.puts, 1, "{report:?}");
    assert_eq!(bob.read("Alpha.md"), alice.read("Alpha.md"));
    rig.assert_converged();

    // Everything is settled: another cycle on either side does nothing.
    // The first push of a page the hub never read is answered `base_missing` once; the base goes up and the op is
    // sent again under a new number.
    let ops_before = rig.hub.applied().len();
    assert_eq!(ops_before, 2, "{:?}", rig.hub.applied());
    for d in [alice, bob] {
        let report = d.cycle();
        assert_eq!(
            report.pushed.puts + report.adopted.puts + report.advanced,
            0,
            "{} {report:?}",
            d.name
        );
        assert!(report.complete);
    }
    assert_eq!(
        rig.hub.applied().len(),
        ops_before,
        "settled devices push nothing"
    );
}

#[test]
fn a_hub_side_change_reaches_a_device_and_a_new_file_and_an_image_come_with_it() {
    let rig = rig(&["alice"]);
    let alice = rig.dev("alice");
    rig.hub
        .write("Notes/Beta.md", &page("pb", "Edited by an agent"));
    rig.hub.write("Notes/New.md", &page("pn", "new page"));
    rig.hub.write("img/logo2.png", b"PNG-2");
    let report = alice.cycle();
    assert_eq!(report.adopted.puts, 3, "{report:?}");
    rig.assert_converged();
    assert_eq!(
        alice.read("Notes/Beta.md"),
        String::from_utf8(page("pb", "Edited by an agent")).unwrap()
    );
}

#[test]
fn offline_edits_to_different_blocks_merge_and_both_devices_end_equal() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne by alice\n\nTwo\n\nThree\n",
    );
    bob.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne\n\nTwo\n\nThree by bob\n",
    );
    alice.cycle();
    let report = bob.cycle();
    assert!(report.conflicts.is_empty(), "{report:?}");
    alice.cycle();
    bob.cycle();
    rig.assert_converged();
    let merged = rig.hub.read("Alpha.md");
    assert!(
        merged.contains("One by alice") && merged.contains("Three by bob"),
        "{merged}"
    );
    assert!(
        copies_in(&rig.hub.files(), "Alpha.md").is_empty(),
        "a clean merge writes no copy"
    );
}

#[test]
fn offline_edits_to_the_same_block_leave_exactly_one_conflict_copy_everywhere() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne\n\nTwo by alice\n\nThree\n",
    );
    bob.write(
        "Alpha.md",
        b"---\nid: pa\n---\nOne\n\nTwo by bob\n\nThree\n",
    );
    alice.cycle();
    let report = bob.cycle();
    assert_eq!(report.conflicts.len(), 1, "{report:?}");
    // The hub kept alice's page and the copy; bob took both.
    assert!(rig.hub.read("Alpha.md").contains("Two by alice"));
    alice.cycle();
    rig.settle(2);
    rig.assert_converged();
    for files in [rig.hub.files(), alice.files(), bob.files()] {
        let copies = copies_in(&files, "Alpha.md");
        assert_eq!(copies.len(), 1, "{copies:?}");
        let copy = String::from_utf8_lossy(&files[&copies[0]]).into_owned();
        assert!(copy.contains("Two by bob"), "{copy}");
        assert!(String::from_utf8_lossy(&files["Alpha.md"]).contains("Two by alice"));
    }
}

#[test]
fn an_image_changed_on_both_sides_keeps_both_copies() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write("img/logo.png", b"PNG-by-alice");
    bob.write("img/logo.png", b"PNG-by-bob");
    alice.cycle();
    bob.cycle();
    rig.settle(2);
    rig.assert_converged();
    let files = rig.hub.files();
    assert_eq!(files["img/logo.png"], b"PNG-by-alice");
    let copies: Vec<&String> = files
        .keys()
        .filter(|p| p.starts_with("img/logo (conflict"))
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(files[copies[0]], b"PNG-by-bob");
}

#[test]
fn a_page_deleted_on_one_device_and_edited_on_another_comes_back_with_the_edit() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.remove("Notes/Beta.md");
    bob.write("Notes/Beta.md", &page("pb", "Beta text, edited"));
    alice.cycle();
    assert!(!rig.hub.exists("Notes/Beta.md"));
    let report = bob.cycle();
    assert_eq!(report.pushed.puts, 1, "{report:?}");
    assert!(
        rig.hub.read("Notes/Beta.md").contains("edited"),
        "the hub recreated the page from the put"
    );
    alice.cycle();
    rig.settle(1);
    rig.assert_converged();
    assert!(alice.read("Notes/Beta.md").contains("Beta text, edited"));
}

#[test]
fn a_page_edited_on_the_hub_survives_a_delete_from_a_device() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    bob.write("Notes/Beta.md", &page("pb", "Beta text, edited"));
    bob.cycle();
    alice.remove("Notes/Beta.md");
    let report = alice.cycle();
    assert_eq!(report.pushed.deletes, 1, "{report:?}");
    // The hub refused the delete: its page stays, and alice takes it back.
    assert!(rig.hub.read("Notes/Beta.md").contains("edited"));
    assert!(alice.read("Notes/Beta.md").contains("edited"));
    rig.settle(1);
    rig.assert_converged();
}

#[test]
fn a_delete_reaches_the_hub_and_the_other_device() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.remove("Notes/Beta.md");
    alice.remove("img/logo.png");
    alice.cycle();
    assert!(!rig.hub.exists("Notes/Beta.md") && !rig.hub.exists("img/logo.png"));
    let report = bob.cycle();
    assert_eq!(report.adopted.deletes, 2, "{report:?}");
    assert!(!bob.exists("Notes/Beta.md") && !bob.exists("img/logo.png"));
    assert!(!bob.exists("Notes"), "the emptied folder is gone");
    rig.assert_converged();
}

#[test]
fn a_renamed_folder_with_subpages_arrives_renamed() {
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("Projects/Alpha.md", page("pa", "Alpha")),
        ("Projects/Alpha/Sub one.md", page("ps1", "Sub one")),
        ("Projects/Alpha/Deep/Sub two.md", page("ps2", "Sub two")),
        ("Other.md", page("po", "Other")),
    ];
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
    let rig = Rig::new(&["alice", "bob"], &refs);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.cycle();
    bob.cycle();
    alice.rename("Projects/Alpha.md", "Plans/Alpha.md");
    alice.rename("Projects/Alpha/Sub one.md", "Plans/Alpha/Sub one.md");
    alice.rename(
        "Projects/Alpha/Deep/Sub two.md",
        "Plans/Alpha/Deep/Sub two.md",
    );
    let report = alice.cycle();
    assert_eq!(report.pushed.moves, 3, "{report:?}");
    assert_eq!(report.pushed.puts, 0, "{report:?}");
    assert!(rig.hub.exists("Plans/Alpha/Deep/Sub two.md") && !rig.hub.exists("Projects/Alpha.md"));
    let report = bob.cycle();
    assert_eq!(report.adopted.moves, 3, "{report:?}");
    assert!(bob.exists("Plans/Alpha.md") && bob.exists("Plans/Alpha/Sub one.md"));
    assert!(!bob.exists("Projects/Alpha/Sub one.md"));
    assert_eq!(
        bob.read("Plans/Alpha/Deep/Sub two.md"),
        alice.read("Plans/Alpha/Deep/Sub two.md")
    );
    rig.settle(1);
    rig.assert_converged();
}

#[test]
fn a_file_renamed_on_one_side_moves_instead_of_being_deleted_and_copied() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.rename("img/logo.png", "img/brand.png");
    let report = alice.cycle();
    assert_eq!(report.pushed.moves, 1, "{report:?}");
    assert_eq!(report.pushed.puts + report.pushed.deletes, 0, "{report:?}");
    let report = bob.cycle();
    assert_eq!(report.adopted.moves, 1, "{report:?}");
    assert!(bob.exists("img/brand.png") && !bob.exists("img/logo.png"));
    rig.assert_converged();
}

#[test]
fn a_page_renamed_on_one_device_and_edited_on_another_keeps_both() {
    let rig = rig(&["alice", "bob"]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.rename("Notes/Beta.md", "Notes/Gamma.md");
    bob.write("Notes/Beta.md", &page("pb", "Beta text, edited by bob"));
    alice.cycle();
    bob.cycle();
    rig.settle(2);
    rig.assert_converged();
    assert!(!rig.hub.exists("Notes/Beta.md"));
    assert!(
        rig.hub.read("Notes/Gamma.md").contains("edited by bob"),
        "the edit follows the id"
    );
}

#[test]
fn a_page_moved_and_edited_on_the_hub_arrives_moved_and_edited() {
    let rig = rig(&["alice"]);
    let alice = rig.dev("alice");
    // A person on the hub renames the page and edits it in one go.
    rig.hub.remove("Notes/Beta.md");
    rig.hub.write(
        "Archive/Beta.md",
        &page("pb", "Beta text, moved and edited"),
    );
    let report = alice.cycle();
    assert_eq!(report.adopted.moves, 1, "{report:?}");
    assert!(report.deferred.is_empty() && report.complete, "{report:?}");
    assert!(!alice.exists("Notes/Beta.md"), "the old place is gone");
    assert!(alice.read("Archive/Beta.md").contains("moved and edited"));
    rig.settle(1);
    rig.assert_converged();
}

#[test]
fn a_page_deleted_between_its_push_and_its_adoption_stays_deleted() {
    let rig = rig(&["alice"]);
    let alice = rig.dev("alice");
    // A page without an `id:`: the hub gives it one when it takes the page, so the hub's page differs from the
    // pushed bytes and the device adopts the hub's page in the same cycle. The page is deleted just before that.
    alice.write("Draft.md", b"# Draft\n\nbody\n");
    let delete_it = || {
        if alice.exists("Draft.md") {
            alice.remove("Draft.md");
        }
    };
    let report = alice.cycle_with(basa_sync::Hooks {
        before_adopt: Some(&delete_it),
        ..Default::default()
    });
    assert_eq!(report.pushed.puts, 1, "{report:?}");

    rig.settle(2);
    assert!(!alice.exists("Draft.md"), "the deleted page came back");
    assert!(
        !rig.hub.exists("Draft.md"),
        "the deletion never reached the hub"
    );
    rig.assert_converged();
}
