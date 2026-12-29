//! A page moved to the Trash by a reviewed action while a hub gives pages their ids, or another device edits the
//! trashed page: Undo puts back exactly that move or refuses.

mod cycle_common;

use std::sync::PoisonError;

use basa_vault::assistant::{Origin, Source};
use basa_vault::session::{PageRef, Vault};
use cycle_common::{Device, Rig};

fn vault_of(device: &Device) -> std::sync::MutexGuard<'_, Vault> {
    device.vault.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A device in step with the hub that moved `Meals/Soup.md` to the Trash and synced that; returns the action's id.
fn trashed() -> (Rig, String) {
    // No ids in the files: the device and the hub each give the pages their own until one is written.
    let rig = Rig::new(
        &["alice"],
        &[("Meals.md", b"meals\n"), ("Meals/Soup.md", b"soup\n")],
    );
    let alice = rig.dev("alice");
    alice.cycle();
    let edit = {
        let mut vault = vault_of(alice);
        let soup = vault
            .resolve(&PageRef::Path("Meals/Soup.md".into()))
            .unwrap();
        let source = Source {
            origin: Origin::Conversation,
            model: "test".into(),
            summary: "Trash".into(),
            turn: None,
        };
        let edit = vault
            .propose_trash(&soup, "soup\n", &|_| true, source)
            .unwrap();
        vault.apply_edit(&edit.id, true).unwrap();
        edit.id
    };
    alice.cycle();
    assert!(rig.hub.exists(".trash/Soup.md") && !rig.hub.exists("Meals/Soup.md"));
    (rig, edit)
}

#[test]
fn undo_after_the_hub_wrote_page_ids_restores_the_page_everywhere() {
    let (rig, edit) = trashed();
    let alice = rig.dev("alice");
    rig.hub
        .vault
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .write_lazy_ids("hub");
    alice.cycle();
    assert!(alice.read(".trash/Soup.md").contains("id:"));
    vault_of(alice).undo_edit(&edit).unwrap();
    assert!(alice.read("Meals/Soup.md").ends_with("soup\n"));
    assert!(!alice.exists(".trash/Soup.md"));
    alice.cycle();
    assert_eq!(rig.hub.read("Meals/Soup.md"), alice.read("Meals/Soup.md"));
    rig.assert_converged();
}

#[test]
fn undo_after_a_competing_edit_of_the_trashed_page_refuses_and_keeps_it() {
    let (rig, edit) = trashed();
    let alice = rig.dev("alice");
    rig.hub
        .write(".trash/Soup.md", b"soup, changed elsewhere\n");
    alice.cycle();
    assert!(vault_of(alice).undo_edit(&edit).is_err());
    assert!(!alice.exists("Meals/Soup.md"));
    assert_eq!(alice.read(".trash/Soup.md"), "soup, changed elsewhere\n");
    rig.assert_converged();
}
