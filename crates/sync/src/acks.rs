//! What an acknowledged op leaves in the base, and what survives adoption.
//!
//! After the hub has answered an op, the hub holds the device's content for that item (`applied`, `merged`), or holds
//! its own and has kept the device's content as a conflict copy (`conflict`). Either way the device has nothing
//! more to push for the item, so [`apply_acks`] moves the base to what the device pushed and lets the planner
//! compare that with the hub's new manifest: a difference is then an adoption, never a second push of the same
//! content (which would write a second conflict copy).
//!
//! [`finalize_base`] then keeps those moved base entries only where the hub still agrees with them. Where it does
//! not (the hub merged, or someone changed the item since), the entries go back to what the persisted base had, and
//! only a successful adoption or an advance moves them on. A deferred adoption therefore leaves the base as it was.

use std::collections::BTreeSet;

use crate::paths::path_key;
use crate::planner::{Base, BaseEntry};
use crate::protocol::{ItemRef, ManifestEntry, Op, OpResult, Outcome};
use crate::state::{Pending, Phase};

/// The base with every acknowledged op applied, and the path keys each op touched (ops on one item are one group).
pub struct Acked {
    pub base: Base,
    pub groups: Vec<BTreeSet<String>>,
}

/// Whether the hub took the device's version of the item into its state: the item needs no second push.
fn took(result: &OpResult) -> bool {
    matches!(
        result.outcome,
        Outcome::Applied | Outcome::Merged | Outcome::Conflict
    )
}

/// Removes the base entries of `item` and returns their path keys. A file item always reports its key.
pub fn remove_item(base: &mut Base, item: &ItemRef) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    match item {
        ItemRef::Id { id } => {
            let found: Vec<String> = base
                .entries
                .iter()
                .filter(|(_, entry)| entry.id.as_deref() == Some(id.as_str()))
                .map(|(key, _)| key.clone())
                .collect();
            for key in found {
                base.entries.remove(&key);
                keys.insert(key);
            }
        }
        ItemRef::Path { path } => {
            let key = path_key(path);
            base.entries.remove(&key);
            keys.insert(key);
        }
    }
    keys
}

/// Sets `entry` as the base of `item`, replacing the item's entries and whatever sits at the entry's key. Returns
/// every key it touched.
pub fn replace_item(base: &mut Base, item: &ItemRef, entry: BaseEntry) -> BTreeSet<String> {
    let mut keys = remove_item(base, item);
    let key = path_key(&entry.path);
    base.entries.remove(&key);
    keys.insert(key);
    base.insert(entry);
    keys
}

fn id_of(item: &ItemRef, captured: Option<&BaseEntry>) -> Option<String> {
    match item {
        ItemRef::Id { id } => Some(id.clone()),
        ItemRef::Path { .. } => captured.and_then(|c| c.id.clone()),
    }
}

/// Whether a `put` for `item` follows in `pending`, so that a move's own content is not yet what the hub holds.
fn put_follows(pending: &[Pending], item: &ItemRef) -> bool {
    pending
        .iter()
        .any(|p| matches!(&p.request, Op::Put { put, .. } if &put.item == item))
}

pub fn apply_acks(base: &Base, pending: &[Pending]) -> Acked {
    let mut result = base.clone();
    let mut groups: Vec<BTreeSet<String>> = Vec::new();
    for p in pending.iter().filter(|p| p.phase == Phase::Acked) {
        let Some(results) = &p.results else { continue };
        match &p.request {
            Op::Put { put, .. } => {
                if results.first().is_some_and(took) {
                    let captured = p.captured.first().and_then(Option::as_ref);
                    let entry = BaseEntry {
                        path: put.path.clone(),
                        rev: put.rev.clone(),
                        id: id_of(&put.item, captured),
                    };
                    groups.push(replace_item(&mut result, &put.item, entry));
                }
            }
            Op::Moves { moves, .. } => {
                for (i, m) in moves.iter().enumerate() {
                    if !results.get(i).is_some_and(took) {
                        continue;
                    }
                    let captured = p.captured.get(i).and_then(Option::as_ref);
                    let rev = if put_follows(pending, &m.item) {
                        &m.base
                    } else {
                        &m.rev
                    };
                    let entry = BaseEntry {
                        path: m.to.clone(),
                        rev: rev.clone(),
                        id: id_of(&m.item, captured),
                    };
                    groups.push(replace_item(&mut result, &m.item, entry));
                }
            }
            Op::Delete { delete, .. } => {
                if results.first().is_some_and(took) {
                    groups.push(remove_item(&mut result, &delete.item));
                }
            }
        }
    }
    Acked {
        base: result,
        groups: merge_groups(groups),
    }
}

/// Groups that share a key are one group.
fn merge_groups(groups: Vec<BTreeSet<String>>) -> Vec<BTreeSet<String>> {
    let mut merged: Vec<BTreeSet<String>> = Vec::new();
    for group in groups {
        let mut group = group;
        let mut i = 0;
        while i < merged.len() {
            if merged[i].intersection(&group).next().is_some() {
                group.extend(merged.swap_remove(i));
            } else {
                i += 1;
            }
        }
        merged.push(group);
    }
    merged.sort();
    merged
}

/// The base after the adoption has looked at the hub `hub`: for each group of keys an acknowledged op moved, the
/// moved entries stay when the hub holds exactly them (an entry at its path with its revision; for a removal,
/// nothing at that key), and otherwise the persisted base's entries return.
pub fn finalize_base(old: &Base, acked: &Acked, hub: &[ManifestEntry]) -> Base {
    let mut out = acked.base.clone();
    for group in &acked.groups {
        let agrees = group.iter().all(|key| match acked.base.entries.get(key) {
            Some(entry) => hub
                .iter()
                .any(|h| h.path == entry.path && h.rev == entry.rev),
            None => !hub.iter().any(|h| &path_key(&h.path) == key),
        });
        if agrees {
            continue;
        }
        for key in group {
            match old.entries.get(key) {
                Some(entry) => {
                    out.entries.insert(key.clone(), entry.clone());
                }
                None => {
                    out.entries.remove(key);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{DeleteBody, MoveBody, PutBody};

    fn rev(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn entry(path: &str, c: char, id: Option<&str>) -> BaseEntry {
        BaseEntry {
            path: path.into(),
            rev: rev(c),
            id: id.map(Into::into),
        }
    }

    fn base_of(entries: Vec<BaseEntry>) -> Base {
        let mut base = Base::default();
        for e in entries {
            base.insert(e);
        }
        base
    }

    fn result(seq_no: u64, outcome: Outcome) -> OpResult {
        OpResult {
            seq_no,
            outcome,
            path: None,
            rev: None,
            conflict_file: None,
            restored: false,
            code: None,
            message: None,
        }
    }

    fn acked(request: Op, captured: Vec<Option<BaseEntry>>, results: Vec<OpResult>) -> Pending {
        Pending {
            request,
            phase: Phase::Acked,
            captured,
            revs: vec![],
            results: Some(results),
        }
    }

    fn hub(path: &str, c: char) -> ManifestEntry {
        ManifestEntry {
            path: path.into(),
            rev: rev(c),
            size: 1,
            id: None,
        }
    }

    fn put(item: ItemRef, path: &str, base: Option<char>, new: char) -> Op {
        Op::Put {
            seq_no: 1,
            put: PutBody {
                item,
                path: path.into(),
                base: base.map(rev),
                rev: rev(new),
            },
        }
    }

    #[test]
    fn an_applied_put_makes_the_pushed_content_the_base_and_a_conflict_does_too() {
        let base = base_of(vec![entry("A.md", 'a', Some("pa"))]);
        for outcome in [Outcome::Applied, Outcome::Merged, Outcome::Conflict] {
            let p = acked(
                put(ItemRef::id("pa"), "A.md", Some('a'), 'b'),
                vec![Some(entry("A.md", 'b', Some("pa")))],
                vec![result(1, outcome)],
            );
            let acked = apply_acks(&base, &[p]);
            assert_eq!(
                acked.base.entries["a.md"],
                entry("A.md", 'b', Some("pa")),
                "{outcome:?}"
            );
        }
    }

    #[test]
    fn a_rejected_or_skipped_op_leaves_the_base_alone() {
        let base = base_of(vec![entry("A.md", 'a', Some("pa"))]);
        for outcome in [Outcome::Rejected, Outcome::Skipped] {
            let p = acked(
                put(ItemRef::id("pa"), "A.md", Some('a'), 'b'),
                vec![Some(entry("A.md", 'b', Some("pa")))],
                vec![result(1, outcome)],
            );
            let acked = apply_acks(&base, &[p]);
            assert_eq!(acked.base, base);
            assert!(acked.groups.is_empty());
        }
    }

    #[test]
    fn a_new_item_takes_its_id_from_the_captured_local_entry() {
        let p = acked(
            put(ItemRef::path("N.md"), "N.md", None, 'n'),
            vec![Some(entry("N.md", 'n', Some("pn")))],
            vec![result(1, Outcome::Applied)],
        );
        let acked = apply_acks(&Base::default(), &[p]);
        assert_eq!(acked.base.entries["n.md"].id.as_deref(), Some("pn"));
    }

    #[test]
    fn a_move_with_a_put_for_the_same_item_keeps_the_old_content_as_base_until_the_put() {
        let base = base_of(vec![entry("A.md", 'a', Some("pa"))]);
        let item = ItemRef::id("pa");
        let moves = Op::Moves {
            seq_no: 1,
            moves: vec![MoveBody {
                item: item.clone(),
                from: "A.md".into(),
                to: "B.md".into(),
                base: rev('a'),
                rev: rev('b'),
            }],
        };
        let mv = acked(
            moves,
            vec![Some(entry("B.md", 'b', Some("pa")))],
            vec![result(1, Outcome::Applied)],
        );
        let put_op = acked(
            put(item.clone(), "B.md", Some('a'), 'b'),
            vec![Some(entry("B.md", 'b', Some("pa")))],
            vec![result(2, Outcome::Rejected)],
        );
        // The put was refused: the page moved but its content is still the old one.
        let result = apply_acks(&base, &[mv.clone(), put_op.clone()]);
        assert_eq!(result.base.entries["b.md"].rev, rev('a'));
        assert!(!result.base.entries.contains_key("a.md"));
        // Without a put the move carries its own content.
        let only_move = apply_acks(&base, &[mv]);
        assert_eq!(only_move.base.entries["b.md"].rev, rev('b'));
    }

    #[test]
    fn a_delete_removes_the_item_even_when_the_hub_refused_it_so_the_edit_comes_back_as_an_adoption()
     {
        let base = base_of(vec![entry("A.md", 'a', Some("pa"))]);
        let p = acked(
            Op::Delete {
                seq_no: 1,
                delete: DeleteBody {
                    item: ItemRef::id("pa"),
                    base: rev('a'),
                },
            },
            vec![],
            vec![result(1, Outcome::Conflict)],
        );
        let acked = apply_acks(&base, &[p]);
        assert!(acked.base.entries.is_empty());
    }

    #[test]
    fn the_moved_entry_stays_where_the_hub_holds_it_and_goes_back_where_it_does_not() {
        let old = base_of(vec![entry("A.md", 'a', Some("pa"))]);
        let p = acked(
            put(ItemRef::id("pa"), "A.md", Some('a'), 'b'),
            vec![Some(entry("A.md", 'b', Some("pa")))],
            vec![result(1, Outcome::Merged)],
        );
        let acked = apply_acks(&old, &[p]);
        // The hub holds exactly what the device pushed.
        let kept = finalize_base(&old, &acked, &[hub("A.md", 'b')]);
        assert_eq!(kept.entries["a.md"].rev, rev('b'));
        // The hub merged to something else: the base is what it was.
        let reverted = finalize_base(&old, &acked, &[hub("A.md", 'm')]);
        assert_eq!(reverted, old);
    }

    #[test]
    fn a_whole_group_goes_back_together() {
        let old = base_of(vec![entry("A.md", 'a', Some("pa"))]);
        let item = ItemRef::id("pa");
        let moves = Op::Moves {
            seq_no: 1,
            moves: vec![MoveBody {
                item: item.clone(),
                from: "A.md".into(),
                to: "B.md".into(),
                base: rev('a'),
                rev: rev('a'),
            }],
        };
        let p = acked(
            moves,
            vec![Some(entry("B.md", 'a', Some("pa")))],
            vec![result(1, Outcome::Conflict)],
        );
        let acked = apply_acks(&old, &[p]);
        assert_eq!(acked.groups.len(), 1);
        // The hub kept the page at its own path C.md: `B.md` is not there, so both keys go back.
        let reverted = finalize_base(&old, &acked, &[hub("C.md", 'a')]);
        assert_eq!(reverted, old);
        // The hub moved it to B.md as well: the moved entry stays.
        let kept = finalize_base(&old, &acked, &[hub("B.md", 'a')]);
        assert_eq!(kept.entries.len(), 1);
        assert!(kept.entries.contains_key("b.md"));
    }

    #[test]
    fn a_removal_stays_while_the_hub_has_nothing_there() {
        let old = base_of(vec![entry("A.md", 'a', None)]);
        let p = acked(
            Op::Delete {
                seq_no: 1,
                delete: DeleteBody {
                    item: ItemRef::path("A.md"),
                    base: rev('a'),
                },
            },
            vec![],
            vec![result(1, Outcome::Applied)],
        );
        let acked = apply_acks(&old, &[p]);
        assert!(finalize_base(&old, &acked, &[]).entries.is_empty());
        assert_eq!(finalize_base(&old, &acked, &[hub("a.md", 'a')]), old);
    }
}
