//! The planner is a pure function of the sync base B, the local walk L and the hub manifest H.
//! It reads no file, takes no lock and makes no request; the cycle runs it between taking the
//! snapshots and storing the ops.
//!
//! # Items
//!
//! An item is a page keyed by an id the base has (shared ancestry), or a file keyed by its path key. An id that is
//! in L or H but not in B is a new item keyed by its path. An id that is not unique on a side (or not unique in B)
//! is no id on that side: the entry falls back to its path, and joins the base's page at that path key when there
//! is one, so a duplicate never makes a page look deleted.
//!
//! # Per-item table (section 7)
//!
//! For one item, `L == B` means the same path (exact spelling) and revision, or both absent.
//!
//! | Case | Class |
//! |---|---|
//! | L = B, H = B | nothing |
//! | L = H ≠ B | advance: B becomes H (or leaves B when both are absent) |
//! | L ≠ B, H = B | push L |
//! | L = B, H ≠ B | adopt H |
//! | L ≠ B, H ≠ B, L ≠ H | push L with base B |
//!
//! Pushing L is `delete` when L is absent, `put` when the item is new or its content changed, and `moves` when its
//! path changed (with a `put` as well when the content changed too). A delete against an edited hub item, and an
//! edit against a deleted hub item, are pushed unchanged: the hub's rules (section 7) make the edit win.
//!
//! # Moves (section 8)
//!
//! All moves of a plan go into one op, sent before puts and deletes. A page moves by id. A file is a move when it
//! disappeared from one side and a new file with the same revision and size appeared in the same cycle, and the
//! other side can follow without a conflict: for a push the hub still holds the old file (H = B) and has nothing at
//! the new path; for an adoption the device still holds the old file (L = B) and has nothing at the new path.
//! Anything else stays a delete and a put. A rename that only changes the spelling of a key (case, NFC/NFD) is a
//! move of the same item.
//!
//! # Not inferred
//!
//! An item absent on a side while one of its known paths lies in a directory that side could not read completely is
//! excluded, as is an item with an entry in a key collision on a side (two entries with one key).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::paths::{KeyCollision, dir_key, key_collisions, key_is_under, path_key};
use crate::protocol::{
    DeleteBody, ItemRef, ManifestEntry, MoveBody, Op, PageId, PutBody, Revision,
};

/// A file of one side: the shape of a manifest entry and of a sync walk entry.
pub type Entry = ManifestEntry;

/// One entry of the sync base B: what the device and the hub last agreed an item was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaseEntry {
    pub path: String,
    pub rev: Revision,
    pub id: Option<PageId>,
}

/// The sync base B: `{path_key: {path, rev, id}}` (section 4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Base {
    pub entries: BTreeMap<String, BaseEntry>,
}

impl Base {
    /// Adds an entry under its path key, replacing any entry with that key.
    pub fn insert(&mut self, entry: BaseEntry) -> Option<BaseEntry> {
        self.entries.insert(path_key(&entry.path), entry)
    }
}

/// One side's snapshot: every file, and the directories that could not be read completely.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub entries: Vec<Entry>,
    pub incomplete: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SideName {
    Local,
    Hub,
}

/// Why an item was left out of the plan; the sync status shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Two entries of `side` have one path key; neither is synced.
    KeyCollision {
        side: SideName,
        key: String,
        paths: Vec<String>,
    },
    /// The item is absent on `side`, but a path of it lies in `dir`, which that side could not read completely.
    Incomplete { side: SideName, dir: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excluded {
    pub item: ItemRef,
    pub reason: Reason,
}

/// A change the device takes from the hub. `captured` is the revision the local file holds in the snapshot, the
/// base of the guarded write (section 6, "Adopt"); `None` when the file is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Adopt {
    /// The hub has the item at `path` with content `rev` (`size` bytes); locally it is at `path` with `captured`,
    /// or absent.
    Put {
        item: ItemRef,
        path: String,
        rev: Revision,
        size: u64,
        captured: Option<Revision>,
    },
    /// The hub moved the item from `from` (where the device has it, holding `captured`) to `to`, now with `rev`.
    /// The content is adopted as well when `rev` differs from `captured`.
    Move {
        item: ItemRef,
        from: String,
        to: String,
        rev: Revision,
        size: u64,
        captured: Revision,
    },
    /// The hub no longer has the item; locally it is at `path` and holds `captured`.
    Delete {
        item: ItemRef,
        path: String,
        captured: Revision,
    },
}

/// An item whose base simply advances (L = H ≠ B): nothing is sent or fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advance {
    pub item: ItemRef,
    /// The key B has the item under now, to be removed.
    pub old_key: Option<String>,
    /// What B holds afterwards, under the key of its path; `None` removes the item from B.
    pub to: Option<BaseEntry>,
}

/// The result of one planning run. Push ops have no `seq_no` yet; see [`Plan::ops`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// All moves of the cycle: one `moves` op, before puts and deletes.
    pub moves: Vec<MoveBody>,
    pub puts: Vec<PutBody>,
    pub deletes: Vec<DeleteBody>,
    pub adopt: Vec<Adopt>,
    pub advance: Vec<Advance>,
    pub excluded: Vec<Excluded>,
}

impl Plan {
    /// The ops to push, numbered `first_seq`, `first_seq + 1`, ...: one `moves` op if there are moves, then every
    /// `put`, then every `delete`.
    pub fn ops(&self, first_seq: u64) -> Vec<Op> {
        let mut seq_no = first_seq;
        let mut next = || {
            let n = seq_no;
            seq_no += 1;
            n
        };
        let mut ops = Vec::new();
        if !self.moves.is_empty() {
            ops.push(Op::Moves {
                seq_no: next(),
                moves: self.moves.clone(),
            });
        }
        for put in &self.puts {
            ops.push(Op::Put {
                seq_no: next(),
                put: put.clone(),
            });
        }
        for delete in &self.deletes {
            ops.push(Op::Delete {
                seq_no: next(),
                delete: delete.clone(),
            });
        }
        ops
    }

    /// Whether the plan asks the hub or the device to do anything.
    pub fn is_idle(&self) -> bool {
        self.moves.is_empty()
            && self.puts.is_empty()
            && self.deletes.is_empty()
            && self.adopt.is_empty()
            && self.advance.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Key {
    Id(PageId),
    Path(String),
}

#[derive(Default)]
struct Slot<'a> {
    b: Option<(&'a str, &'a BaseEntry)>,
    l: Option<&'a Entry>,
    h: Option<&'a Entry>,
    /// The entry's id where it is usable (unique on its side), for the base entry an advance writes.
    l_id: Option<&'a str>,
    h_id: Option<&'a str>,
    collisions: Vec<(SideName, KeyCollision)>,
}

#[derive(Clone, Copy)]
struct View<'a> {
    path: &'a str,
    rev: &'a str,
}

fn same(a: Option<View>, b: Option<View>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.path == b.path && a.rev == b.rev,
        _ => false,
    }
}

impl<'a> Slot<'a> {
    fn bv(&self) -> Option<View<'a>> {
        self.b.map(|(_, e)| View {
            path: &e.path,
            rev: &e.rev,
        })
    }

    fn lv(&self) -> Option<View<'a>> {
        self.l.map(|e| View {
            path: &e.path,
            rev: &e.rev,
        })
    }

    fn hv(&self) -> Option<View<'a>> {
        self.h.map(|e| View {
            path: &e.path,
            rev: &e.rev,
        })
    }

    fn known_paths(&self) -> impl Iterator<Item = &'a str> {
        [
            self.b.map(|(_, e)| e.path.as_str()),
            self.l.map(|e| e.path.as_str()),
            self.h.map(|e| e.path.as_str()),
        ]
        .into_iter()
        .flatten()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Excluded,
    Nothing,
    Advance,
    Push,
    Adopt,
}

fn classify(slot: &Slot) -> Class {
    let (b, l, h) = (slot.bv(), slot.lv(), slot.hv());
    if same(l, b) && same(h, b) {
        Class::Nothing
    } else if same(l, h) {
        Class::Advance
    } else if same(h, b) {
        Class::Push
    } else if same(l, b) {
        Class::Adopt
    } else {
        Class::Push
    }
}

/// Plans one cycle. See the module documentation for the rules.
pub fn plan(base: &Base, local: &Side, hub: &Side) -> Plan {
    let items = build_items(base, local, hub);
    let local_dirs = incomplete_dirs(local);
    let hub_dirs = incomplete_dirs(hub);

    let mut plan = Plan::default();
    let mut classes: Vec<(Key, Class)> = Vec::with_capacity(items.len());
    for (key, slot) in &items {
        let mut reasons = Vec::new();
        for (side, collision) in &slot.collisions {
            reasons.push(Reason::KeyCollision {
                side: *side,
                key: collision.key.clone(),
                paths: collision.paths.clone(),
            });
        }
        for (side, present, dirs) in [
            (SideName::Local, slot.l.is_some(), &local_dirs),
            (SideName::Hub, slot.h.is_some(), &hub_dirs),
        ] {
            if present {
                continue;
            }
            if let Some(dir) = incomplete_covering(slot, dirs) {
                reasons.push(Reason::Incomplete { side, dir });
            }
        }
        if reasons.is_empty() {
            classes.push((key.clone(), classify(slot)));
        } else {
            let item = item_ref(key, slot);
            for reason in reasons {
                plan.excluded.push(Excluded {
                    item: item.clone(),
                    reason,
                });
            }
            classes.push((key.clone(), Class::Excluded));
        }
    }

    let push_pairs = pair_files(&items, &classes, FileSide::Push);
    let adopt_pairs = pair_files(&items, &classes, FileSide::Adopt);
    let mut consumed: HashSet<&Key> = HashSet::new();
    for (gone, new) in push_pairs.iter().chain(&adopt_pairs) {
        consumed.insert(gone);
        consumed.insert(new);
    }

    for (key, class) in &classes {
        if consumed.contains(key) {
            continue;
        }
        let slot = &items[key];
        match class {
            Class::Excluded | Class::Nothing => {}
            Class::Advance => plan.advance.push(advance_of(key, slot)),
            Class::Push => push_ops(item_ref(key, slot), slot, &mut plan),
            Class::Adopt => plan.adopt.push(adopt_of(item_ref(key, slot), slot)),
        }
    }

    for (gone, new) in &push_pairs {
        let (b, l) = (
            items[gone].b.expect("pushed deletion has a base").1,
            items[new].l.expect("new file is local"),
        );
        plan.moves.push(MoveBody {
            item: ItemRef::Path {
                path: b.path.clone(),
            },
            from: b.path.clone(),
            to: l.path.clone(),
            base: b.rev.clone(),
            rev: l.rev.clone(),
        });
    }
    for (gone, new) in &adopt_pairs {
        let (l, h) = (
            items[gone].l.expect("adopted deletion is local"),
            items[new].h.expect("new file is on the hub"),
        );
        plan.adopt.push(Adopt::Move {
            item: ItemRef::Path {
                path: l.path.clone(),
            },
            from: l.path.clone(),
            to: h.path.clone(),
            rev: h.rev.clone(),
            size: h.size,
            captured: l.rev.clone(),
        });
    }

    plan.moves.sort_by_cached_key(|m| path_key(&m.from));
    plan.puts.sort_by_cached_key(|p| path_key(&p.path));
    plan
}

fn item_ref(key: &Key, slot: &Slot) -> ItemRef {
    match key {
        Key::Id(id) => ItemRef::Id { id: id.clone() },
        Key::Path(k) => ItemRef::Path {
            path: slot
                .known_paths()
                .next()
                .map_or_else(|| k.clone(), str::to_owned),
        },
    }
}

fn incomplete_dirs(side: &Side) -> Vec<(String, &str)> {
    side.incomplete
        .iter()
        .map(|d| (dir_key(d), d.as_str()))
        .collect()
}

fn incomplete_covering(slot: &Slot, dirs: &[(String, &str)]) -> Option<String> {
    for path in slot.known_paths() {
        let key = path_key(path);
        if let Some((_, dir)) = dirs.iter().find(|(dk, _)| key_is_under(&key, dk)) {
            return Some((*dir).to_owned());
        }
    }
    None
}

fn build_items<'a>(base: &'a Base, local: &'a Side, hub: &'a Side) -> BTreeMap<Key, Slot<'a>> {
    let mut items: BTreeMap<Key, Slot<'a>> = BTreeMap::new();

    let mut base_id_count: HashMap<&str, usize> = HashMap::new();
    for entry in base.entries.values() {
        if let Some(id) = &entry.id {
            *base_id_count.entry(id).or_default() += 1;
        }
    }
    let mut base_ids: HashSet<&str> = HashSet::new();
    let mut base_page_at: HashMap<&str, Key> = HashMap::new();
    for (path_key, entry) in &base.entries {
        let key = match &entry.id {
            Some(id) if base_id_count[id.as_str()] == 1 => {
                base_ids.insert(id);
                let key = Key::Id(id.clone());
                base_page_at.insert(path_key, key.clone());
                key
            }
            _ => Key::Path(path_key.clone()),
        };
        items.entry(key).or_default().b = Some((path_key, entry));
    }

    place(SideName::Local, local, &base_ids, &base_page_at, &mut items);
    place(SideName::Hub, hub, &base_ids, &base_page_at, &mut items);
    items
}

/// Assigns each entry of one side to an item.
fn place<'a>(
    side: SideName,
    snapshot: &'a Side,
    base_ids: &HashSet<&str>,
    base_page_at: &HashMap<&str, Key>,
    items: &mut BTreeMap<Key, Slot<'a>>,
) {
    let entries = &snapshot.entries;
    let keys: Vec<String> = entries.iter().map(|e| path_key(&e.path)).collect();
    let collisions: HashMap<String, KeyCollision> =
        key_collisions(entries.iter().map(|e| e.path.as_str()))
            .into_iter()
            .map(|c| (c.key.clone(), c))
            .collect();
    let mut id_count: HashMap<&str, usize> = HashMap::new();
    for entry in entries {
        if let Some(id) = &entry.id {
            *id_count.entry(id).or_default() += 1;
        }
    }
    fn unique<'e>(entry: &'e Entry, counts: &HashMap<&str, usize>) -> Option<&'e str> {
        entry.id.as_deref().filter(|id| counts[id] == 1)
    }

    let mut assigned: Vec<Option<Key>> = vec![None; entries.len()];
    let mut taken: HashSet<Key> = HashSet::new();
    // An id the base has, unique on this side: shared ancestry.
    for (i, entry) in entries.iter().enumerate() {
        if let Some(id) = unique(entry, &id_count).filter(|id| base_ids.contains(id)) {
            let key = Key::Id(id.to_owned());
            taken.insert(key.clone());
            assigned[i] = Some(key);
        }
    }
    for (i, entry) in entries.iter().enumerate() {
        if assigned[i].is_some() {
            continue;
        }
        // An id that is new to the base is a new item keyed by its path. Without a usable id the entry falls back to
        // its path, which is the base's page when the base has a page at that path.
        let key = match base_page_at.get(keys[i].as_str()) {
            Some(page) if unique(entry, &id_count).is_none() && taken.insert(page.clone()) => {
                page.clone()
            }
            _ => Key::Path(keys[i].clone()),
        };
        assigned[i] = Some(key);
    }

    for (i, entry) in entries.iter().enumerate() {
        let slot = items
            .entry(assigned[i].take().expect("every entry is assigned"))
            .or_default();
        let (target, usable) = match side {
            SideName::Local => (&mut slot.l, &mut slot.l_id),
            SideName::Hub => (&mut slot.h, &mut slot.h_id),
        };
        if target.is_none() {
            *target = Some(entry);
            *usable = unique(entry, &id_count);
        }
        if let Some(collision) = collisions.get(&keys[i])
            && !slot
                .collisions
                .iter()
                .any(|(s, c)| *s == side && c.key == collision.key)
        {
            slot.collisions.push((side, collision.clone()));
        }
    }
}

fn advance_of(key: &Key, slot: &Slot) -> Advance {
    let item = item_ref(key, slot);
    let old_key = slot.b.map(|(k, _)| k.to_owned());
    let to = slot.h.map(|h| BaseEntry {
        path: h.path.clone(),
        rev: h.rev.clone(),
        id: match key {
            Key::Id(id) => Some(id.clone()),
            Key::Path(_) => match (slot.l_id, slot.h_id) {
                (Some(l), Some(h)) if l == h => Some(h.to_owned()),
                _ => None,
            },
        },
    });
    Advance { item, old_key, to }
}

/// Pushes L: the ops that make the hub's item what L has (section 7).
fn push_ops(item: ItemRef, slot: &Slot, plan: &mut Plan) {
    match (slot.b.map(|(_, b)| b), slot.l) {
        (Some(b), None) => plan.deletes.push(DeleteBody {
            item,
            base: b.rev.clone(),
        }),
        (None, Some(l)) => {
            plan.puts.push(PutBody {
                item,
                path: l.path.clone(),
                base: None,
                rev: l.rev.clone(),
            });
        }
        (Some(b), Some(l)) => {
            if b.path != l.path {
                plan.moves.push(MoveBody {
                    item: item.clone(),
                    from: b.path.clone(),
                    to: l.path.clone(),
                    base: b.rev.clone(),
                    rev: l.rev.clone(),
                });
            }
            if b.rev != l.rev {
                plan.puts.push(PutBody {
                    item,
                    path: l.path.clone(),
                    base: Some(b.rev.clone()),
                    rev: l.rev.clone(),
                });
            }
        }
        (None, None) => {}
    }
}

/// Adopts H, for an item with L = B and H ≠ B.
fn adopt_of(item: ItemRef, slot: &Slot) -> Adopt {
    match (slot.l, slot.h) {
        (Some(l), None) => Adopt::Delete {
            item,
            path: l.path.clone(),
            captured: l.rev.clone(),
        },
        (None, Some(h)) => Adopt::Put {
            item,
            path: h.path.clone(),
            rev: h.rev.clone(),
            size: h.size,
            captured: None,
        },
        (Some(l), Some(h)) if l.path == h.path => Adopt::Put {
            item,
            path: h.path.clone(),
            rev: h.rev.clone(),
            size: h.size,
            captured: Some(l.rev.clone()),
        },
        (Some(l), Some(h)) => Adopt::Move {
            item,
            from: l.path.clone(),
            to: h.path.clone(),
            rev: h.rev.clone(),
            size: h.size,
            captured: l.rev.clone(),
        },
        (None, None) => unreachable!("an adopted item exists on the hub or locally"),
    }
}

#[derive(Clone, Copy)]
enum FileSide {
    Push,
    Adopt,
}

/// Matches a file that went away with a new file of the same revision and size (section 8). Returns
/// `(gone, new)` item keys, in item order.
fn pair_files<'a>(
    items: &'a BTreeMap<Key, Slot<'a>>,
    classes: &[(Key, Class)],
    side: FileSide,
) -> Vec<(&'a Key, &'a Key)> {
    type Group<'k> = (Vec<&'k Key>, Vec<&'k Key>);
    let mut groups: BTreeMap<(&str, u64), Group> = BTreeMap::new();
    for (key, class) in classes {
        let Key::Path(_) = key else { continue };
        let (key, slot) = items.get_key_value(key).expect("classified item exists");
        let (b, l, h) = (slot.b.map(|(_, b)| b), slot.l, slot.h);
        match (side, class, b, l, h) {
            // The device removed a file the hub still holds, as it was.
            (FileSide::Push, Class::Push, Some(b), None, Some(h))
                if h.path == b.path && h.rev == b.rev =>
            {
                groups.entry((&b.rev, h.size)).or_default().0.push(key);
            }
            // The device has a file the base and the hub do not.
            (FileSide::Push, Class::Push, None, Some(l), None) => {
                groups.entry((&l.rev, l.size)).or_default().1.push(key);
            }
            // The hub removed a file the device still holds, as it was.
            (FileSide::Adopt, Class::Adopt, Some(b), Some(l), None)
                if l.path == b.path && l.rev == b.rev =>
            {
                groups.entry((&b.rev, l.size)).or_default().0.push(key);
            }
            // The hub has a file the base and the device do not.
            (FileSide::Adopt, Class::Adopt, None, None, Some(h)) => {
                groups.entry((&h.rev, h.size)).or_default().1.push(key);
            }
            _ => {}
        }
    }
    groups
        .into_values()
        .flat_map(|(gone, new)| gone.into_iter().zip(new))
        .collect()
}
