//! Pages under `.trash/` sync like any page: a device that joins a hub with trashed
//! pages gets them, a page made or edited in the trash reaches the other side, and neither side defers it.

mod cycle_common;

use cycle_common::{Rig, page};

#[test]
fn a_fresh_devices_first_cycle_gets_the_hubs_trashed_pages() {
    let rig = Rig::new(&["alice"], &[]);
    let alice = rig.dev("alice");
    rig.hub.write(".trash/Old.md", &page("t1", "an old page"));
    rig.hub
        .write(".trash/Folder/Older.md", &page("t2", "an older page"));
    let report = alice.cycle();
    assert_eq!(report.adopted.puts, 2, "{report:?}");
    assert!(
        report.deferred.is_empty() && report.conflicts.is_empty() && report.rejected.is_empty(),
        "{report:?}"
    );
    assert!(report.complete, "{report:?}");
    assert_eq!(
        alice.read(".trash/Old.md"),
        String::from_utf8(page("t1", "an old page")).unwrap()
    );
    assert_eq!(
        alice.read(".trash/Folder/Older.md"),
        String::from_utf8(page("t2", "an older page")).unwrap()
    );
    rig.assert_converged();
}

#[test]
fn a_page_created_in_the_trash_on_the_device_reaches_the_hub() {
    let rig = Rig::new(&["alice", "bob"], &[]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    alice.write(".trash/Made.md", &page("t3", "made in the trash"));
    let report = alice.cycle();
    assert_eq!(report.pushed.puts, 1, "{report:?}");
    assert!(
        report.deferred.is_empty() && report.conflicts.is_empty() && report.rejected.is_empty(),
        "{report:?}"
    );
    assert_eq!(rig.hub.read(".trash/Made.md"), alice.read(".trash/Made.md"));
    let report = bob.cycle();
    assert_eq!(report.adopted.puts, 1, "{report:?}");
    assert_eq!(bob.read(".trash/Made.md"), alice.read(".trash/Made.md"));
    rig.assert_converged();
}

#[test]
fn an_edit_of_a_trashed_page_on_the_hub_reaches_a_device_with_the_old_version() {
    let old = page("t4", "the old text");
    let rig = Rig::new(&["alice"], &[(".trash/Old.md", old.as_slice())]);
    let alice = rig.dev("alice");
    let report = alice.cycle();
    assert_eq!(report.pushed.puts + report.adopted.puts, 0, "{report:?}");
    rig.hub
        .write(".trash/Old.md", &page("t4", "the text edited on the hub"));
    let report = alice.cycle();
    assert_eq!(report.adopted.puts, 1, "{report:?}");
    assert!(
        report.deferred.is_empty() && report.conflicts.is_empty(),
        "{report:?}"
    );
    assert_eq!(
        alice.read(".trash/Old.md"),
        String::from_utf8(page("t4", "the text edited on the hub")).unwrap()
    );
    rig.assert_converged();
}

#[test]
fn an_edit_of_a_trashed_page_on_the_device_reaches_the_hub_where_it_is() {
    let old = page("t5", "the old text");
    let rig = Rig::new(&["alice", "bob"], &[(".trash/Old.md", old.as_slice())]);
    let (alice, bob) = (rig.dev("alice"), rig.dev("bob"));
    rig.settle(1);
    alice.write(
        ".trash/Old.md",
        &page("t5", "the text edited on the device"),
    );
    let report = alice.cycle();
    assert_eq!(report.pushed.puts, 1, "{report:?}");
    assert!(
        report.deferred.is_empty() && report.conflicts.is_empty(),
        "{report:?}"
    );
    assert_eq!(rig.hub.read(".trash/Old.md"), alice.read(".trash/Old.md"));
    assert!(!rig.hub.exists("Old.md"), "the page stays in the trash");
    bob.cycle();
    assert_eq!(bob.read(".trash/Old.md"), alice.read(".trash/Old.md"));
    rig.assert_converged();
}
