//! Table tests for the planner.

use basa_sync::planner::{
    Adopt, Advance, Base, BaseEntry, Entry, Excluded, Plan, Reason, Side, SideName, plan,
};
use basa_sync::protocol::{DeleteBody, ItemRef, MoveBody, Op, PutBody};

// ---- builders --------------------------------------------------------------------------------------------------

const SIZE: u64 = 10;

fn page(path: &str, rev: &str, id: &str) -> Entry {
    Entry {
        path: path.into(),
        rev: rev.into(),
        size: SIZE,
        id: Some(id.into()),
    }
}

fn file(path: &str, rev: &str) -> Entry {
    Entry {
        path: path.into(),
        rev: rev.into(),
        size: SIZE,
        id: None,
    }
}

fn sized(path: &str, rev: &str, size: u64) -> Entry {
    Entry {
        path: path.into(),
        rev: rev.into(),
        size,
        id: None,
    }
}

fn side(entries: Vec<Entry>) -> Side {
    Side {
        entries,
        incomplete: vec![],
    }
}

fn base_of(entries: &[&Entry]) -> Base {
    let mut base = Base::default();
    for e in entries {
        base.insert(BaseEntry {
            path: e.path.clone(),
            rev: e.rev.clone(),
            id: e.id.clone(),
        });
    }
    base
}

fn put(item: ItemRef, path: &str, base: Option<&str>, rev: &str) -> PutBody {
    PutBody {
        item,
        path: path.into(),
        base: base.map(Into::into),
        rev: rev.into(),
    }
}

fn mv(item: ItemRef, from: &str, to: &str, base: &str, rev: &str) -> MoveBody {
    MoveBody {
        item,
        from: from.into(),
        to: to.into(),
        base: base.into(),
        rev: rev.into(),
    }
}

fn del(item: ItemRef, base: &str) -> DeleteBody {
    DeleteBody {
        item,
        base: base.into(),
    }
}

fn id(id: &str) -> ItemRef {
    ItemRef::id(id)
}

fn pth(path: &str) -> ItemRef {
    ItemRef::path(path)
}

/// A plan with only the given push ops (everything else empty).
fn pushes(moves: Vec<MoveBody>, puts: Vec<PutBody>, deletes: Vec<DeleteBody>) -> Plan {
    Plan {
        moves,
        puts,
        deletes,
        ..Plan::default()
    }
}

fn run(b: &[&Entry], l: Vec<Entry>, h: Vec<Entry>) -> Plan {
    plan(&base_of(b), &side(l), &side(h))
}

// ---- section 7: the per-item table ------------------------------------------------------------------------------

#[test]
fn row1_unchanged_everywhere_is_nothing() {
    let a = page("a.md", "r1", "A");
    let img = file("img.png", "r9");
    let p = run(
        &[&a, &img],
        vec![a.clone(), img.clone()],
        vec![a.clone(), img.clone()],
    );
    assert!(p.is_idle(), "{p:?}");
    assert!(p.excluded.is_empty());
}

#[test]
fn row2_local_equals_hub_advances_the_base() {
    let a1 = page("a.md", "r1", "A");
    // Edited identically on both sides.
    let a2 = page("a.md", "r2", "A");
    let p = run(&[&a1], vec![a2.clone()], vec![a2]);
    assert_eq!(
        p,
        Plan {
            advance: vec![Advance {
                item: id("A"),
                old_key: Some("a.md".into()),
                to: Some(BaseEntry {
                    path: "a.md".into(),
                    rev: "r2".into(),
                    id: Some("A".into())
                }),
            }],
            ..Plan::default()
        }
    );
}

#[test]
fn row2_deleted_on_both_sides_leaves_the_base() {
    let a = page("a.md", "r1", "A");
    let img = file("img.png", "r9");
    let p = run(&[&a, &img], vec![], vec![]);
    assert!(p.puts.is_empty() && p.deletes.is_empty() && p.moves.is_empty() && p.adopt.is_empty());
    assert_eq!(
        p.advance,
        vec![
            Advance {
                item: id("A"),
                old_key: Some("a.md".into()),
                to: None
            },
            Advance {
                item: pth("img.png"),
                old_key: Some("img.png".into()),
                to: None
            },
        ]
    );
}

#[test]
fn row2_same_rename_on_both_sides_advances_to_the_new_path() {
    let a = page("a.md", "r1", "A");
    let q = page("q.md", "r1", "A");
    let p = run(&[&a], vec![q.clone()], vec![q]);
    assert_eq!(
        p.advance,
        vec![Advance {
            item: id("A"),
            old_key: Some("a.md".into()),
            to: Some(BaseEntry {
                path: "q.md".into(),
                rev: "r1".into(),
                id: Some("A".into())
            }),
        }]
    );
    assert!(p.moves.is_empty() && p.puts.is_empty() && p.adopt.is_empty());
}

#[test]
fn row2_new_on_both_sides_keeps_the_id_only_when_both_agree() {
    let both = page("n.md", "r1", "Y");
    let p = run(&[], vec![both.clone()], vec![both]);
    assert_eq!(
        p.advance,
        vec![Advance {
            item: pth("n.md"),
            old_key: None,
            to: Some(BaseEntry {
                path: "n.md".into(),
                rev: "r1".into(),
                id: Some("Y".into())
            }),
        }]
    );
    // The local copy of the id is unusable (duplicate on that side): the base records no id.
    let dup_l1 = page("n.md", "r1", "Y");
    let dup_l2 = page("m.md", "r2", "Y");
    let hub = page("n.md", "r1", "Y");
    let p = run(&[], vec![dup_l1, dup_l2], vec![hub]);
    assert_eq!(p.advance.len(), 1);
    assert_eq!(p.advance[0].to.as_ref().map(|b| b.id.clone()), Some(None));
}

#[test]
fn row3_push_edit() {
    let a1 = page("a.md", "r1", "A");
    let a2 = page("a.md", "r2", "A");
    let img1 = file("img.png", "r8");
    let img2 = file("img.png", "r9");
    let p = run(
        &[&a1, &img1],
        vec![a2, img2],
        vec![a1.clone(), img1.clone()],
    );
    assert_eq!(
        p,
        pushes(
            vec![],
            vec![
                put(id("A"), "a.md", Some("r1"), "r2"),
                put(pth("img.png"), "img.png", Some("r8"), "r9"),
            ],
            vec![],
        )
    );
}

#[test]
fn row3_push_new_item_has_a_null_base() {
    let n = page("n.md", "r1", "N");
    let f = file("pic.png", "r5");
    let p = run(&[], vec![n, f], vec![]);
    assert_eq!(
        p,
        pushes(
            vec![],
            vec![
                put(pth("n.md"), "n.md", None, "r1"),
                put(pth("pic.png"), "pic.png", None, "r5")
            ],
            vec![],
        )
    );
}

#[test]
fn row3_push_delete() {
    let a = page("a.md", "r1", "A");
    let doc = file("doc.pdf", "r7");
    let p = run(&[&a, &doc], vec![], vec![a.clone(), doc.clone()]);
    assert_eq!(
        p,
        pushes(
            vec![],
            vec![],
            vec![del(id("A"), "r1"), del(pth("doc.pdf"), "r7")]
        )
    );
}

#[test]
fn row3_push_move_keeps_the_id_and_sends_no_put() {
    let a = page("a.md", "r1", "A");
    let moved = page("sub/a.md", "r1", "A");
    let p = run(&[&a], vec![moved], vec![a.clone()]);
    assert_eq!(
        p,
        pushes(
            vec![mv(id("A"), "a.md", "sub/a.md", "r1", "r1")],
            vec![],
            vec![]
        )
    );
}

#[test]
fn row3_push_move_with_an_edit_sends_the_move_and_a_put() {
    let a = page("a.md", "r1", "A");
    let moved = page("sub/a.md", "r2", "A");
    let p = run(&[&a], vec![moved], vec![a.clone()]);
    assert_eq!(
        p,
        pushes(
            vec![mv(id("A"), "a.md", "sub/a.md", "r1", "r2")],
            vec![put(id("A"), "sub/a.md", Some("r1"), "r2")],
            vec![],
        )
    );
}

#[test]
fn row4_adopt_edit_new_and_delete() {
    let a1 = page("a.md", "r1", "A");
    let a2 = page("a.md", "r2", "A");
    let gone = page("gone.md", "r3", "G");
    let hub_new = page("new.md", "r4", "N");
    let p = run(
        &[&a1, &gone],
        vec![a1.clone(), gone.clone()],
        vec![a2, hub_new],
    );
    assert!(
        p.puts.is_empty() && p.deletes.is_empty() && p.moves.is_empty() && p.advance.is_empty()
    );
    assert_eq!(
        p.adopt,
        vec![
            Adopt::Put {
                item: id("A"),
                path: "a.md".into(),
                rev: "r2".into(),
                size: SIZE,
                captured: Some("r1".into())
            },
            Adopt::Delete {
                item: id("G"),
                path: "gone.md".into(),
                captured: "r3".into()
            },
            Adopt::Put {
                item: pth("new.md"),
                path: "new.md".into(),
                rev: "r4".into(),
                size: SIZE,
                captured: None
            },
        ]
    );
}

#[test]
fn row4_adopt_move_and_move_with_edit() {
    let a = page("a.md", "r1", "A");
    let b = page("b.md", "r2", "B");
    let p = run(
        &[&a, &b],
        vec![a.clone(), b.clone()],
        vec![page("sub/a.md", "r1", "A"), page("sub/b.md", "r3", "B")],
    );
    assert_eq!(
        p.adopt,
        vec![
            Adopt::Move {
                item: id("A"),
                from: "a.md".into(),
                to: "sub/a.md".into(),
                rev: "r1".into(),
                size: SIZE,
                captured: "r1".into(),
            },
            Adopt::Move {
                item: id("B"),
                from: "b.md".into(),
                to: "sub/b.md".into(),
                rev: "r3".into(),
                size: SIZE,
                captured: "r2".into(),
            },
        ]
    );
    assert!(p.puts.is_empty() && p.moves.is_empty() && p.deletes.is_empty());
}

#[test]
fn row5_both_changed_pushes_with_the_base_revision() {
    let a1 = page("a.md", "r1", "A");
    let p = run(
        &[&a1],
        vec![page("a.md", "r2", "A")],
        vec![page("a.md", "r3", "A")],
    );
    assert_eq!(
        p,
        pushes(vec![], vec![put(id("A"), "a.md", Some("r1"), "r2")], vec![])
    );
}

#[test]
fn row5_created_on_both_sides_with_different_content_pushes_a_null_base() {
    let p = run(&[], vec![file("n.md", "r2")], vec![file("n.md", "r3")]);
    assert_eq!(
        p,
        pushes(vec![], vec![put(pth("n.md"), "n.md", None, "r2")], vec![])
    );
}

// ---- section 7: delete versus edit -------------------------------------------------------------------------------

#[test]
fn deleted_on_the_device_edited_on_the_hub_still_pushes_the_delete() {
    // The hub refuses it (edit wins) and the device adopts H after the push.
    let a = page("a.md", "r1", "A");
    let p = run(&[&a], vec![], vec![page("a.md", "r2", "A")]);
    assert_eq!(p, pushes(vec![], vec![], vec![del(id("A"), "r1")]));
}

#[test]
fn edited_on_the_device_deleted_on_the_hub_pushes_the_put_with_the_old_base() {
    let a = page("a.md", "r1", "A");
    let p = run(&[&a], vec![page("a.md", "r2", "A")], vec![]);
    assert_eq!(
        p,
        pushes(vec![], vec![put(id("A"), "a.md", Some("r1"), "r2")], vec![])
    );
}

#[test]
fn trashed_on_the_hub_edited_on_the_device_pushes_the_put_by_id() {
    let a = page("notes/a.md", "r1", "A");
    let p = run(
        &[&a],
        vec![page("notes/a.md", "r2", "A")],
        vec![page(".trash/a.md", "r1", "A")],
    );
    assert_eq!(
        p,
        pushes(
            vec![],
            vec![put(id("A"), "notes/a.md", Some("r1"), "r2")],
            vec![]
        )
    );
}

#[test]
fn trashed_on_the_device_edited_on_the_hub_pushes_the_move_into_the_trash() {
    // A move into .trash/ with a stale base is refused by the hub like a delete (section 7).
    let a = page("a.md", "r1", "A");
    let p = run(
        &[&a],
        vec![page(".trash/a.md", "r1", "A")],
        vec![page("a.md", "r2", "A")],
    );
    assert_eq!(
        p,
        pushes(
            vec![mv(id("A"), "a.md", ".trash/a.md", "r1", "r1")],
            vec![],
            vec![]
        )
    );
}

#[test]
fn trashed_on_the_hub_and_untouched_on_the_device_is_adopted_as_a_move() {
    let a = page("a.md", "r1", "A");
    let p = run(&[&a], vec![a.clone()], vec![page(".trash/a.md", "r1", "A")]);
    assert_eq!(
        p.adopt,
        vec![Adopt::Move {
            item: id("A"),
            from: "a.md".into(),
            to: ".trash/a.md".into(),
            rev: "r1".into(),
            size: SIZE,
            captured: "r1".into(),
        }]
    );
}

#[test]
fn moved_on_the_device_deleted_on_the_hub_pushes_the_move() {
    // "A `move` of an id the hub no longer has recreates the page from `rev`."
    let a = page("a.md", "r1", "A");
    let p = run(&[&a], vec![page("b.md", "r1", "A")], vec![]);
    assert_eq!(
        p,
        pushes(
            vec![mv(id("A"), "a.md", "b.md", "r1", "r1")],
            vec![],
            vec![]
        )
    );
}

#[test]
fn deleted_on_the_device_moved_on_the_hub_pushes_the_delete_by_id() {
    let a = page("a.md", "r1", "A");
    let p = run(&[&a], vec![], vec![page("elsewhere/a.md", "r1", "A")]);
    assert_eq!(p, pushes(vec![], vec![], vec![del(id("A"), "r1")]));
}

// ---- section 8: moves --------------------------------------------------------------------------------------------

#[test]
fn a_swap_is_two_moves_in_one_group() {
    let a = page("a.md", "r1", "A");
    let b = page("b.md", "r2", "B");
    let p = run(
        &[&a, &b],
        vec![page("b.md", "r1", "A"), page("a.md", "r2", "B")],
        vec![a.clone(), b.clone()],
    );
    assert_eq!(
        p,
        pushes(
            vec![
                mv(id("A"), "a.md", "b.md", "r1", "r1"),
                mv(id("B"), "b.md", "a.md", "r2", "r2")
            ],
            vec![],
            vec![],
        )
    );
    let ops = p.ops(1);
    assert_eq!(ops.len(), 1, "one moves op carries the whole group");
}

#[test]
fn a_renamed_folder_with_subpages_is_one_move_per_page() {
    let parent = page("Trip.md", "r1", "P");
    let child1 = page("Trip/Day 1.md", "r2", "C1");
    let child2 = page("Trip/Day 2.md", "r3", "C2");
    let p = run(
        &[&parent, &child1, &child2],
        vec![
            page("Voyage.md", "r1", "P"),
            page("Voyage/Day 1.md", "r2", "C1"),
            page("Voyage/Day 2.md", "r3", "C2"),
        ],
        vec![parent.clone(), child1.clone(), child2.clone()],
    );
    assert_eq!(p.moves.len(), 3);
    assert!(p.puts.is_empty() && p.deletes.is_empty());
    let from: Vec<&str> = p.moves.iter().map(|m| m.from.as_str()).collect();
    assert_eq!(from, ["Trip.md", "Trip/Day 1.md", "Trip/Day 2.md"]);
}

#[test]
fn rename_on_the_device_edit_on_the_hub_sends_only_the_move() {
    let a = page("a.md", "r1", "A");
    let p = run(
        &[&a],
        vec![page("b.md", "r1", "A")],
        vec![page("a.md", "r2", "A")],
    );
    assert_eq!(
        p,
        pushes(
            vec![mv(id("A"), "a.md", "b.md", "r1", "r1")],
            vec![],
            vec![]
        )
    );
}

#[test]
fn edit_on_the_device_rename_on_the_hub_puts_at_the_local_path() {
    // The hub resolves the id to its current path; result.path says where the edit landed.
    let a = page("a.md", "r1", "A");
    let p = run(
        &[&a],
        vec![page("a.md", "r2", "A")],
        vec![page("b.md", "r1", "A")],
    );
    assert_eq!(
        p,
        pushes(vec![], vec![put(id("A"), "a.md", Some("r1"), "r2")], vec![])
    );
}

#[test]
fn renamed_differently_on_both_sides_pushes_the_local_move() {
    let a = page("a.md", "r1", "A");
    let p = run(
        &[&a],
        vec![page("x.md", "r1", "A")],
        vec![page("y.md", "r1", "A")],
    );
    assert_eq!(
        p,
        pushes(
            vec![mv(id("A"), "a.md", "x.md", "r1", "r1")],
            vec![],
            vec![]
        )
    );
}

#[test]
fn chained_moves_on_the_hub_are_adopted_from_the_final_path() {
    // The hub moved P -> Q -> R; the manifest shows only R and the device's base still says P.
    let a = page("p.md", "r1", "A");
    let p = run(&[&a], vec![a.clone()], vec![page("r.md", "r1", "A")]);
    assert_eq!(
        p.adopt,
        vec![Adopt::Move {
            item: id("A"),
            from: "p.md".into(),
            to: "r.md".into(),
            rev: "r1".into(),
            size: SIZE,
            captured: "r1".into(),
        }]
    );
    assert!(
        p.puts.is_empty() && p.moves.is_empty() && p.deletes.is_empty() && p.advance.is_empty()
    );
}

#[test]
fn an_edit_with_an_older_base_than_the_hubs_path_pushes_the_put_at_the_old_path() {
    // Hub: P -> Q (another device). Device: base still P, edited the page at P.
    let a = page("p.md", "r1", "A");
    let p = run(
        &[&a],
        vec![page("p.md", "r2", "A")],
        vec![page("q.md", "r1", "A")],
    );
    assert_eq!(
        p,
        pushes(vec![], vec![put(id("A"), "p.md", Some("r1"), "r2")], vec![])
    );
    // And a device rename of the same page to a third path is a move from the base path.
    let p = run(
        &[&a],
        vec![page("z.md", "r1", "A")],
        vec![page("q.md", "r1", "A")],
    );
    assert_eq!(
        p,
        pushes(
            vec![mv(id("A"), "p.md", "z.md", "r1", "r1")],
            vec![],
            vec![]
        )
    );
}

#[test]
fn a_case_only_rename_of_a_page_is_a_move() {
    let a = page("Notes.md", "r1", "A");
    let p = run(&[&a], vec![page("notes.md", "r1", "A")], vec![a.clone()]);
    assert_eq!(
        p,
        pushes(
            vec![mv(id("A"), "Notes.md", "notes.md", "r1", "r1")],
            vec![],
            vec![]
        )
    );
}

#[test]
fn a_case_only_rename_of_a_file_is_a_move_of_the_same_item() {
    let f = file("Photo.PNG", "r4");
    let p = run(&[&f], vec![file("photo.png", "r4")], vec![f.clone()]);
    assert_eq!(
        p,
        pushes(
            vec![mv(pth("Photo.PNG"), "Photo.PNG", "photo.png", "r4", "r4")],
            vec![],
            vec![]
        )
    );
}

#[test]
fn an_nfc_nfd_pair_is_one_item_and_a_move() {
    let nfc = "caf\u{e9}.md";
    let nfd = "cafe\u{301}.md";
    assert_ne!(nfc, nfd);
    let f = file(nfc, "r4");
    let p = run(&[&f], vec![file(nfd, "r4")], vec![f.clone()]);
    assert_eq!(
        p,
        pushes(vec![mv(pth(nfc), nfc, nfd, "r4", "r4")], vec![], vec![]),
        "no delete, no second put"
    );
    // The hub spelled it the other way: the same item, adopted as a move.
    let p = run(
        &[&file(nfd, "r4")],
        vec![file(nfd, "r4")],
        vec![file(nfc, "r4")],
    );
    assert_eq!(
        p.adopt,
        vec![Adopt::Move {
            item: pth(nfd),
            from: nfd.into(),
            to: nfc.into(),
            rev: "r4".into(),
            size: SIZE,
            captured: "r4".into(),
        }]
    );
    assert!(p.deletes.is_empty() && p.puts.is_empty());
}

#[test]
fn an_nfc_nfd_pair_on_one_side_is_a_key_collision() {
    let nfc = "caf\u{e9}.md";
    let nfd = "cafe\u{301}.md";
    let p = run(&[], vec![], vec![file(nfc, "r1"), file(nfd, "r2")]);
    assert!(p.is_idle());
    assert_eq!(p.excluded.len(), 1);
    let Reason::KeyCollision { side, key, paths } = &p.excluded[0].reason else {
        panic!("{:?}", p.excluded)
    };
    assert_eq!(*side, SideName::Hub);
    assert_eq!(key, nfc);
    let mut expected = vec![nfc.to_owned(), nfd.to_owned()];
    expected.sort();
    assert_eq!(*paths, expected);
}

// ---- files move by revision and size ----------------------------------------------------------------------------

#[test]
fn a_file_that_vanished_and_a_new_one_with_its_revision_and_size_are_a_move() {
    let old = sized("a/img1.png", "r9", 5);
    let p = run(
        &[&old],
        vec![sized("b/img2.png", "r9", 5)],
        vec![old.clone()],
    );
    assert_eq!(
        p,
        pushes(
            vec![mv(
                pth("a/img1.png"),
                "a/img1.png",
                "b/img2.png",
                "r9",
                "r9"
            )],
            vec![],
            vec![]
        )
    );
    assert!(matches!(p.ops(1).as_slice(), [Op::Moves { .. }]));
}

#[test]
fn different_size_or_revision_is_a_delete_and_a_put() {
    let old = sized("img1.png", "r9", 5);
    let p = run(&[&old], vec![sized("img2.png", "r9", 6)], vec![old.clone()]);
    assert_eq!(
        p,
        pushes(
            vec![],
            vec![put(pth("img2.png"), "img2.png", None, "r9")],
            vec![del(pth("img1.png"), "r9")]
        )
    );
    let p = run(&[&old], vec![sized("img2.png", "r8", 5)], vec![old.clone()]);
    assert!(p.moves.is_empty());
    assert_eq!((p.puts.len(), p.deletes.len()), (1, 1));
}

#[test]
fn a_vanished_file_the_hub_edited_is_not_moved() {
    let old = sized("img1.png", "r9", 5);
    let p = run(
        &[&old],
        vec![sized("img2.png", "r9", 5)],
        vec![sized("img1.png", "r8", 5)],
    );
    assert!(p.moves.is_empty());
    assert_eq!(p.deletes, vec![del(pth("img1.png"), "r9")]);
    assert_eq!(p.puts, vec![put(pth("img2.png"), "img2.png", None, "r9")]);
}

#[test]
fn a_file_is_not_moved_onto_a_path_the_hub_holds() {
    let old = sized("img1.png", "r9", 5);
    let p = run(
        &[&old],
        vec![sized("img2.png", "r9", 5)],
        vec![old.clone(), sized("img2.png", "r1", 3)],
    );
    assert!(p.moves.is_empty());
    assert_eq!(p.deletes, vec![del(pth("img1.png"), "r9")]);
    assert_eq!(p.puts, vec![put(pth("img2.png"), "img2.png", None, "r9")]);
}

#[test]
fn identical_files_pair_up_in_path_order_and_the_rest_stay_a_delete() {
    let a = sized("a.png", "r9", 5);
    let b = sized("b.png", "r9", 5);
    let p = run(
        &[&a, &b],
        vec![sized("c.png", "r9", 5)],
        vec![a.clone(), b.clone()],
    );
    assert_eq!(
        p,
        pushes(
            vec![mv(pth("a.png"), "a.png", "c.png", "r9", "r9")],
            vec![],
            vec![del(pth("b.png"), "r9")]
        )
    );
}

#[test]
fn a_file_moved_on_the_hub_is_adopted_as_a_move() {
    let old = sized("a/img1.png", "r9", 5);
    let p = run(
        &[&old],
        vec![old.clone()],
        vec![sized("b/img2.png", "r9", 5)],
    );
    assert_eq!(
        p.adopt,
        vec![Adopt::Move {
            item: pth("a/img1.png"),
            from: "a/img1.png".into(),
            to: "b/img2.png".into(),
            rev: "r9".into(),
            size: 5,
            captured: "r9".into(),
        }]
    );
    assert!(p.puts.is_empty() && p.deletes.is_empty() && p.moves.is_empty());
}

#[test]
fn a_hub_file_with_another_size_is_a_delete_and_a_put_on_the_device() {
    let old = sized("img1.png", "r9", 5);
    let p = run(&[&old], vec![old.clone()], vec![sized("img2.png", "r9", 6)]);
    assert_eq!(
        p.adopt,
        vec![
            Adopt::Delete {
                item: pth("img1.png"),
                path: "img1.png".into(),
                captured: "r9".into()
            },
            Adopt::Put {
                item: pth("img2.png"),
                path: "img2.png".into(),
                rev: "r9".into(),
                size: 6,
                captured: None
            },
        ]
    );
}

#[test]
fn the_moves_op_comes_before_puts_and_deletes() {
    let moved = page("a.md", "r1", "A");
    let edited = page("e.md", "r2", "E");
    let removed = page("d.md", "r3", "D");
    let p = run(
        &[&moved, &edited, &removed],
        vec![
            page("sub/a.md", "r1", "A"),
            page("e.md", "r5", "E"),
            page("n.md", "r6", "N"),
        ],
        vec![moved.clone(), edited.clone(), removed.clone()],
    );
    let ops = p.ops(7);
    let shape: Vec<(u64, &str)> = ops
        .iter()
        .map(|op| {
            (
                op.seq_no(),
                match op {
                    Op::Moves { .. } => "moves",
                    Op::Put { .. } => "put",
                    Op::Delete { .. } => "delete",
                },
            )
        })
        .collect();
    assert_eq!(
        shape,
        [(7, "moves"), (8, "put"), (9, "put"), (10, "delete")]
    );
    // Without moves there is no moves op.
    let p = run(&[&removed], vec![], vec![removed.clone()]);
    assert!(matches!(
        p.ops(1).as_slice(),
        [Op::Delete { seq_no: 1, .. }]
    ));
}

// ---- section 3: item identity ------------------------------------------------------------------------------------

#[test]
fn independent_creations_with_one_id_are_two_items() {
    // Neither side's id is in the base: never taken for one moved page.
    let p = run(
        &[],
        vec![page("mine.md", "r1", "X")],
        vec![page("theirs.md", "r2", "X")],
    );
    assert_eq!(p.puts, vec![put(pth("mine.md"), "mine.md", None, "r1")]);
    assert_eq!(
        p.adopt,
        vec![Adopt::Put {
            item: pth("theirs.md"),
            path: "theirs.md".into(),
            rev: "r2".into(),
            size: SIZE,
            captured: None
        }]
    );
    assert!(p.moves.is_empty() && p.deletes.is_empty() && p.advance.is_empty());
}

#[test]
fn a_new_id_at_the_path_of_a_known_page_is_a_new_item() {
    // The page at a.md was replaced locally by another page (id B): A is deleted, B is new.
    let a = page("a.md", "r1", "A");
    let p = run(&[&a], vec![page("a.md", "r5", "B")], vec![a.clone()]);
    assert_eq!(p.deletes, vec![del(id("A"), "r1")]);
    assert_eq!(p.puts, vec![put(pth("a.md"), "a.md", None, "r5")]);
}

#[test]
fn a_duplicate_id_on_the_hub_never_makes_the_page_look_deleted() {
    let a = page("a.md", "r1", "A");
    let copy = page("c.md", "r1", "A");
    let p = run(&[&a], vec![a.clone()], vec![a.clone(), copy]);
    assert!(p.deletes.is_empty() && p.puts.is_empty() && p.moves.is_empty());
    assert_eq!(
        p.adopt,
        vec![Adopt::Put {
            item: pth("c.md"),
            path: "c.md".into(),
            rev: "r1".into(),
            size: SIZE,
            captured: None
        }]
    );
}

#[test]
fn a_duplicate_id_on_the_device_pushes_the_copy_as_a_new_item() {
    let a = page("a.md", "r1", "A");
    let copy = page("b.md", "r1", "A");
    let p = run(&[&a], vec![a.clone(), copy], vec![a.clone()]);
    assert!(
        p.deletes.is_empty() && p.moves.is_empty() && p.adopt.is_empty() && p.advance.is_empty()
    );
    assert_eq!(p.puts, vec![put(pth("b.md"), "b.md", None, "r1")]);
}

#[test]
fn a_duplicate_id_in_the_base_makes_both_entries_file_items() {
    let a = page("a.md", "r1", "A");
    let b = page("b.md", "r1", "A");
    let p = run(
        &[&a, &b],
        vec![a.clone(), b.clone()],
        vec![a.clone(), b.clone()],
    );
    assert!(p.is_idle(), "{p:?}");
    // An edit of one of them is a put by path.
    let p = run(
        &[&a, &b],
        vec![a.clone(), page("b.md", "r2", "A")],
        vec![a.clone(), b.clone()],
    );
    assert_eq!(p.puts, vec![put(pth("b.md"), "b.md", Some("r1"), "r2")]);
}

#[test]
fn a_page_without_a_usable_id_follows_the_page_at_its_path() {
    // The id vanished from the local copy (null in the walk): same page, same path, edited.
    let a = page("a.md", "r1", "A");
    let local = Entry {
        path: "a.md".into(),
        rev: "r2".into(),
        size: SIZE,
        id: None,
    };
    let p = run(&[&a], vec![local], vec![a.clone()]);
    assert_eq!(p.puts, vec![put(id("A"), "a.md", Some("r1"), "r2")]);
    assert!(p.deletes.is_empty());
}

#[test]
fn conflict_copies_are_files_identified_by_path() {
    let copy = "Plan (conflict phone 2026-11-14 10-00).md";
    let copy_of_copy = "Plan (conflict phone 2026-11-14 10-00) (conflict mac 2026-11-14 11-00).md";
    // New on the hub: adopted as a file.
    let p = run(
        &[],
        vec![],
        vec![file(copy, "r1"), file(copy_of_copy, "r2")],
    );
    assert_eq!(p.adopt.len(), 2);
    assert!(p.adopt.iter().all(|a| matches!(
        a,
        Adopt::Put {
            item: ItemRef::Path { .. },
            captured: None,
            ..
        }
    )));
    // Resolved on the device (the file is gone): a delete by path.
    let c = file(copy, "r1");
    let p = run(&[&c], vec![], vec![c.clone()]);
    assert_eq!(p.deletes, vec![del(pth(copy), "r1")]);
    // Edited on the device: a put by path, never a merge of ids.
    let p = run(&[&c], vec![file(copy, "r3")], vec![c.clone()]);
    assert_eq!(p.puts, vec![put(pth(copy), copy, Some("r1"), "r3")]);
}

// ---- incomplete directories and collisions -----------------------------------------------------------------------

fn with_incomplete(mut s: Side, dirs: &[&str]) -> Side {
    s.incomplete = dirs.iter().map(|d| (*d).to_owned()).collect();
    s
}

#[test]
fn nothing_is_inferred_under_an_incomplete_local_directory() {
    let x = file("a/x.md", "r1");
    let y = file("y.md", "r2");
    let p = plan(
        &base_of(&[&x, &y]),
        &with_incomplete(side(vec![]), &["a"]),
        &side(vec![x.clone(), y.clone()]),
    );
    // y.md is deleted locally and is pushed; a/x.md is unknown.
    assert_eq!(p.deletes, vec![del(pth("y.md"), "r2")]);
    assert_eq!(
        p.excluded,
        vec![Excluded {
            item: pth("a/x.md"),
            reason: Reason::Incomplete {
                side: SideName::Local,
                dir: "a".into()
            }
        }]
    );
}

#[test]
fn nothing_is_inferred_under_an_incomplete_hub_directory() {
    let x = file("a/x.md", "r1");
    // Deleted on the hub according to a manifest that could not read a/.
    let p = plan(
        &base_of(&[&x]),
        &side(vec![x.clone()]),
        &with_incomplete(side(vec![]), &["a"]),
    );
    assert!(p.is_idle());
    assert_eq!(
        p.excluded,
        vec![Excluded {
            item: pth("a/x.md"),
            reason: Reason::Incomplete {
                side: SideName::Hub,
                dir: "a".into()
            }
        }]
    );
    // A new local file under that directory is not pushed either: the hub may hold it.
    let p = plan(
        &Base::default(),
        &side(vec![file("a/new.md", "r2")]),
        &with_incomplete(side(vec![]), &["a"]),
    );
    assert!(p.is_idle());
    assert_eq!(p.excluded.len(), 1);
}

#[test]
fn entries_that_are_listed_are_planned_even_under_an_incomplete_directory() {
    let x1 = file("a/x.md", "r1");
    let p = plan(
        &base_of(&[&x1]),
        &with_incomplete(side(vec![file("a/x.md", "r2")]), &["a"]),
        &side(vec![x1.clone()]),
    );
    assert_eq!(p.puts, vec![put(pth("a/x.md"), "a/x.md", Some("r1"), "r2")]);
    assert!(p.excluded.is_empty());
}

#[test]
fn an_incomplete_directory_covers_only_its_own_subtree_and_matches_by_key() {
    let inside = file("Notes/deep/x.md", "r1");
    let sibling = file("Notes2/x.md", "r2");
    let p = plan(
        &base_of(&[&inside, &sibling]),
        &with_incomplete(side(vec![]), &["notes"]),
        &side(vec![inside.clone(), sibling.clone()]),
    );
    assert_eq!(p.deletes, vec![del(pth("Notes2/x.md"), "r2")]);
    assert_eq!(p.excluded.len(), 1);
    assert_eq!(p.excluded[0].item, pth("Notes/deep/x.md"));
}

#[test]
fn an_incomplete_root_excludes_every_inference() {
    let x = file("x.md", "r1");
    let p = plan(
        &base_of(&[&x]),
        &with_incomplete(side(vec![]), &[""]),
        &side(vec![x.clone()]),
    );
    assert!(p.is_idle());
    assert_eq!(p.excluded.len(), 1);
}

#[test]
fn a_file_move_is_not_inferred_when_the_vanished_file_is_under_an_incomplete_directory() {
    let old = sized("d/img1.png", "r9", 5);
    let p = plan(
        &base_of(&[&old]),
        &with_incomplete(side(vec![sized("img2.png", "r9", 5)]), &["d"]),
        &side(vec![old.clone()]),
    );
    assert!(p.moves.is_empty() && p.deletes.is_empty());
    assert_eq!(p.puts, vec![put(pth("img2.png"), "img2.png", None, "r9")]);
    assert_eq!(p.excluded.len(), 1);
}

#[test]
fn colliding_keys_on_the_hub_are_not_synced_and_both_paths_are_named() {
    let p = run(
        &[],
        vec![file("other.md", "r3")],
        vec![
            file("Readme.md", "r1"),
            file("README.md", "r2"),
            file("fine.md", "r4"),
        ],
    );
    assert_eq!(
        p.excluded,
        vec![Excluded {
            item: pth("Readme.md"),
            reason: Reason::KeyCollision {
                side: SideName::Hub,
                key: "readme.md".into(),
                paths: vec!["README.md".into(), "Readme.md".into()],
            },
        }]
    );
    assert_eq!(p.puts, vec![put(pth("other.md"), "other.md", None, "r3")]);
    assert_eq!(p.adopt.len(), 1, "fine.md is adopted");
}

#[test]
fn colliding_keys_on_the_device_exclude_the_pages_they_belong_to() {
    let a = page("A.md", "r1", "P");
    let b = page("a.md", "r2", "Q");
    // The base cannot hold two keys alike; the device now has both spellings.
    let p = plan(
        &base_of(&[&a]),
        &side(vec![a.clone(), b.clone()]),
        &side(vec![a.clone()]),
    );
    // P joins its base entry on both sides, Q is new: both are excluded by the local collision.
    assert!(p.puts.is_empty() && p.deletes.is_empty() && p.adopt.is_empty() && p.moves.is_empty());
    assert!(p.excluded.iter().any(|e| e.item == id("P")));
    assert!(p.excluded.iter().any(|e| e.item == pth("a.md")));
    assert!(
        p.excluded
            .iter()
            .all(|e| matches!(e.reason, Reason::KeyCollision { .. }))
    );
}

// ---- properties of the function ----------------------------------------------------------------------------------

#[test]
fn the_plan_does_not_depend_on_the_order_of_entries() {
    let a = page("a.md", "r1", "A");
    let b = page("b.md", "r2", "B");
    let f = file("f.png", "r3");
    let g = file("g.png", "r4");
    let l = vec![
        page("a2.md", "r1", "A"),
        file("f2.png", "r3"),
        file("h.png", "r7"),
        b.clone(),
    ];
    let h = vec![a.clone(), page("b.md", "r9", "B"), f.clone(), g.clone()];
    let forward = run(&[&a, &b, &f, &g], l.clone(), h.clone());
    let mut l_rev = l;
    l_rev.reverse();
    let mut h_rev = h;
    h_rev.reverse();
    let backward = run(&[&a, &b, &f, &g], l_rev, h_rev);
    assert_eq!(forward, backward);
    assert!(!forward.is_idle());
}

#[test]
fn the_base_round_trips_as_state_json() {
    let mut base = Base::default();
    base.insert(BaseEntry {
        path: "Notes/A.md".into(),
        rev: "r1".into(),
        id: Some("A".into()),
    });
    base.insert(BaseEntry {
        path: "img.png".into(),
        rev: "r2".into(),
        id: None,
    });
    let json = serde_json::to_value(&base).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "notes/a.md": {"path": "Notes/A.md", "rev": "r1", "id": "A"},
            "img.png": {"path": "img.png", "rev": "r2", "id": null},
        })
    );
    assert_eq!(serde_json::from_value::<Base>(json).unwrap(), base);
}
