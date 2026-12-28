//! A page whose content becomes what the hub holds (L = H ≠ B) advances the base without a transfer. When the file
//! changes between the walk and that advance, the advance waits for the next cycle, and the base must stay what it
//! was so the next cycle pushes the edit against it instead of treating the page as a new one.

mod cycle_common;

use cycle_common::{Rig, copies_in, page};

#[test]
fn a_page_edited_after_a_deferred_advance_is_pushed_against_its_base_not_created_again() {
    let r0 = page("pa", "One\n\nTwo\n\nThree");
    let r1 = page("pa", "One\n\nTwo hub\n\nThree");
    let r2 = page("pa", "One\n\nTwo hub\n\nThree local");
    let rig = Rig::new(&["mac"], &[("A.md", r0.as_slice())]);
    rig.settle(1);
    let mac = rig.dev("mac");
    // the hub and the device end at the same content without a transfer between them
    rig.hub.write("A.md", &r1);
    mac.write("A.md", &r1);
    // the user edits the page while the cycle runs, after its walk
    let typed = || mac.write("A.md", &r2);
    let report = mac.cycle_with(basa_sync::Hooks {
        after_walk: Some(&typed),
        ..Default::default()
    });
    assert!(
        report.deferred.iter().any(|d| d.path == "A.md"),
        "{report:?}"
    );

    let report = mac.cycle();
    assert_eq!(report.conflicts.len(), 1, "{report:?}");
    let files = rig.hub.files();
    assert!(
        !files.contains_key("A 2.md"),
        "the page keeps its identity: {:?}",
        files.keys().collect::<Vec<_>>()
    );
    let copies = copies_in(&files, "A.md");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(String::from_utf8_lossy(&files[&copies[0]]).contains("Three local"));
    assert!(String::from_utf8_lossy(&files["A.md"]).contains("Two hub"));
    rig.settle(2);
    rig.assert_converged();
}
