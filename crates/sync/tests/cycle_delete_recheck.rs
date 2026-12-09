//! A delete is checked again before it is pushed: an item the walk did not list but that is on
//! the device again by the time the ops are staged (moved or put back while the walk ran) is deferred, so the hub never
//! deletes it and recreates it on the next cycle.

mod cycle_common;

use cycle_common::{Rig, page};

fn rig() -> Rig {
    let a = page("pa", "One");
    let rig = Rig::new(
        &["mac"],
        &[("A.md", a.as_slice()), ("img/logo.png", b"PNG-1")],
    );
    rig.settle(1);
    rig
}

#[test]
fn a_page_moved_while_the_walk_ran_is_moved_on_the_hub_not_deleted_and_recreated() {
    let rig = rig();
    let mac = rig.dev("mac");
    // The walk misses the page: it is gone from A.md, and only reaches its new place after the walk.
    mac.remove("A.md");
    let moved = || mac.write("Moved/A.md", &page("pa", "One"));
    let report = mac.cycle_with(basa_sync::Hooks {
        after_walk: Some(&moved),
        ..Default::default()
    });
    assert_eq!(
        report.pushed.deletes, 0,
        "the page is still here: {report:?}"
    );
    assert!(
        report.deferred.iter().any(|d| d.path == "Moved/A.md"),
        "{report:?}"
    );
    assert!(
        rig.hub.files().contains_key("A.md"),
        "the hub keeps the page for now"
    );

    let report = mac.cycle();
    assert_eq!(
        (
            report.pushed.moves,
            report.pushed.deletes,
            report.pushed.puts
        ),
        (1, 0, 0),
        "{report:?}"
    );
    assert!(report.deferred.is_empty(), "{report:?}");
    rig.assert_converged();
    assert!(rig.hub.files().contains_key("Moved/A.md") && !rig.hub.files().contains_key("A.md"));
}

#[test]
fn a_file_put_back_while_the_walk_ran_is_not_deleted() {
    let rig = rig();
    let mac = rig.dev("mac");
    mac.remove("img/logo.png");
    let put_back = || mac.write("img/logo.png", b"PNG-1");
    let report = mac.cycle_with(basa_sync::Hooks {
        after_walk: Some(&put_back),
        ..Default::default()
    });
    assert_eq!(report.pushed.deletes, 0, "{report:?}");
    assert!(
        report.deferred.iter().any(|d| d.path == "img/logo.png"),
        "{report:?}"
    );

    let report = mac.cycle();
    assert_eq!(
        (report.pushed.deletes, report.pushed.puts),
        (0, 0),
        "nothing changed in the end: {report:?}"
    );
    rig.assert_converged();
}

// Creating a symbolic link takes a privilege on Windows that a test run does not have.
#[cfg(unix)]
#[test]
fn a_dangling_link_put_at_the_path_after_the_walk_is_not_deleted() {
    use std::os::unix::fs::symlink;
    let rig = rig();
    let mac = rig.dev("mac");
    mac.remove("img/logo.png");
    // the link points nowhere: following it would say "absent"
    let link = || {
        symlink(
            mac.root.join("img/nowhere.png"),
            mac.root.join("img/logo.png"),
        )
        .unwrap();
    };
    let report = mac.cycle_with(basa_sync::Hooks {
        after_walk: Some(&link),
        ..Default::default()
    });
    assert_eq!(report.pushed.deletes, 0, "{report:?}");
    assert!(
        report.deferred.iter().any(|d| d.path == "img/logo.png"),
        "{report:?}"
    );

    // the next walk lists the link as an incomplete folder, so nothing is inferred as deleted there either
    let report = mac.cycle();
    assert_eq!(report.pushed.deletes, 0, "{report:?}");
    assert!(
        report.incomplete.local.iter().any(|dir| dir == "img"),
        "the walk reports the link's folder: {report:?}"
    );
    assert!(
        rig.hub.files().contains_key("img/logo.png"),
        "the hub keeps the file"
    );
}

// A folder with mode 000 is how the lookup is made to fail; Windows has no mode bits.
#[cfg(unix)]
#[test]
fn a_lookup_that_fails_after_the_walk_defers_the_delete() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        return; // root reads a folder without permissions; the failure cannot be made
    }
    let rig = rig();
    let mac = rig.dev("mac");
    mac.remove("img/logo.png");
    let img = mac.root.join("img");
    let lock_out = || fs::set_permissions(&img, fs::Permissions::from_mode(0o000)).unwrap();
    let report = mac.cycle_with(basa_sync::Hooks {
        after_walk: Some(&lock_out),
        ..Default::default()
    });
    fs::set_permissions(&img, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        report.pushed.deletes, 0,
        "a path that cannot be looked up is not known to be gone: {report:?}"
    );
    assert!(
        report.deferred.iter().any(|d| d.path == "img/logo.png"),
        "{report:?}"
    );

    // readable again and still gone: the delete goes
    let report = mac.cycle();
    assert_eq!(report.pushed.deletes, 1, "{report:?}");
    rig.assert_converged();
}

#[test]
fn a_real_delete_is_still_pushed() {
    // control: with nothing put back, both kinds of item are deleted on the hub in one cycle
    let rig = rig();
    let mac = rig.dev("mac");
    mac.remove("A.md");
    mac.remove("img/logo.png");
    let report = mac.cycle();
    assert_eq!(report.pushed.deletes, 2, "{report:?}");
    assert!(report.deferred.is_empty(), "{report:?}");
    rig.assert_converged();
    assert!(
        rig.hub.files().is_empty(),
        "{:?}",
        rig.hub.files().keys().collect::<Vec<_>>()
    );
}
