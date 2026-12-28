use std::collections::HashSet;
use std::io;

use basa_core::envelope::MAX_PAGE_BYTES;
use basa_core::model::PageId;
use basa_core::ops::{Outcome as WriteOutcomeKind, Revision};
use basa_core::vault_paths::{is_in_trash, is_page_file};
use basa_sync::paths::path_key;
use basa_sync::protocol::{ItemRef, MoveBody, Op, OpResult, Outcome, PutBody};
use basa_vault::session::Vault;
use serde::{Deserialize, Serialize};

use super::super::hub::Hub;
use super::lookup::{
    Blob, Found, base_available, blob_file, canonical_path, conflict_name, find_page, free_path,
    free_path_where, occupant, page_blob, revision_at,
};
use super::replies::{aborted, blank, each, rejected};
use super::validation::malformed;

/// What the `intent` receipt records: the op, who applies it, when the hub first received it and
/// what it will do, decided before the write.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Target {
    pub(super) op: Op,
    /// The token's name: the writer of the op's changes and the name in its conflict copy.
    pub(super) writer: String,
    pub(super) received_ms: u64,
    pub(super) plan: Plan,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Plan {
    /// Nothing to apply: the answer was known when the op was planned (refused, skipped, or a
    /// no-op).
    Answer {
        results: Vec<OpResult>,
    },
    /// A Markdown page: `Vault::write` `Replace` of the op's `rev` at `path`. `base` is `None` when
    /// the page is created (new, or recreated after a delete on the hub).
    Page {
        path: String,
        base: Option<Revision>,
        restored: bool,
        conflict_name: Option<String>,
    },
    /// Any other file, and a conflict copy: `Vault::sync_put_file_with`.
    File {
        path: String,
        base: Option<Revision>,
        restored: bool,
        conflict_name: String,
    },
    Moves {
        moves: Vec<MovePlan>,
    },
    /// `path` is `None` when the hub does not have the item at all.
    Delete {
        path: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum MoveKind {
    /// A rename, in the vault's all-or-nothing group.
    Move,
    /// The hub no longer has the page: it is created at `to` from the op's `rev`.
    Recreate,
    /// The page is gone and was only being moved into the trash: nothing to do.
    Gone,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct MovePlan {
    pub(super) id: Option<PageId>,
    pub(super) from: String,
    /// The destination after a taken name was numbered.
    pub(super) to: String,
    pub(super) base: Revision,
    pub(super) rev: Revision,
    pub(super) kind: MoveKind,
}

pub(super) fn answer(results: Vec<OpResult>) -> Plan {
    Plan::Answer { results }
}

pub(super) fn plan_op(
    hub: &Hub,
    vault: &mut Vault,
    op: &Op,
    writer: &str,
    received_ms: u64,
) -> io::Result<Plan> {
    if let Some(message) = malformed(op) {
        return Ok(answer(each(op, || {
            rejected(op.seq_no(), "invalid", message.clone())
        })));
    }
    match op {
        Op::Put { seq_no, put } => {
            if is_page_file(&put.path) {
                plan_page_put(hub, vault, *seq_no, put, writer, received_ms)
            } else {
                plan_file_put(hub, *seq_no, put, writer, received_ms)
            }
        }
        Op::Moves { seq_no, moves } => plan_moves(hub, vault, *seq_no, moves),
        Op::Delete { delete, .. } => {
            let path = match &delete.item {
                ItemRef::Id { id } => match find_page(&hub.root, vault, id) {
                    Found::Live(path) | Found::Trashed(path) => Some(path),
                    Found::Gone => None,
                },
                ItemRef::Path { path } => occupant(&hub.root, path)?,
            };
            Ok(Plan::Delete { path })
        }
    }
}

fn plan_page_put(
    hub: &Hub,
    vault: &mut Vault,
    seq_no: u64,
    put: &PutBody,
    writer: &str,
    received_ms: u64,
) -> io::Result<Plan> {
    match page_blob(hub, vault, &put.rev)? {
        Blob::Bytes(_) => {}
        Blob::TooLarge => {
            return Ok(answer(vec![rejected(
                seq_no,
                "over_limit",
                format!("the page is over {MAX_PAGE_BYTES} bytes"),
            )]));
        }
        Blob::Missing => {
            return Ok(answer(vec![rejected(
                seq_no,
                "blob_missing",
                format!("upload {} first", put.rev),
            )]));
        }
    }
    let root = &hub.root;
    enum At {
        Live(String),
        Trashed(String, PageId),
        Absent,
        /// A page that is not this item has the path (two creations of one name).
        Taken(String),
    }
    let at = match (&put.item, &put.base) {
        (ItemRef::Id { id }, Some(_)) => match find_page(root, vault, id) {
            Found::Live(path) => At::Live(path),
            Found::Trashed(path) => At::Trashed(path, id.clone()),
            Found::Gone => At::Absent,
        },
        (ItemRef::Path { path: item_path }, Some(_)) => match occupant(root, item_path)? {
            Some(found) => At::Live(found),
            None => occupant(root, &put.path)?.map_or(At::Absent, At::Live),
        },
        // a new page: whatever has its name is another item
        _ => occupant(root, &put.path)?.map_or(At::Absent, At::Taken),
    };
    let replace = |path: String, restored: bool| -> io::Result<Plan> {
        let name = conflict_name(root, &path, writer, received_ms, true)?;
        Ok(Plan::Page {
            path,
            base: put.base.clone(),
            restored,
            conflict_name: Some(name),
        })
    };
    let base_missing = || {
        answer(vec![rejected(
            seq_no,
            "base_missing",
            "the hub no longer holds the revision this edit was made from; upload it and send the op again",
        )])
    };
    let base = put.base.as_deref();
    match at {
        At::Live(path) => {
            if let Some(base) = base
                && !base_available(hub, vault, &path, base)?
            {
                return Ok(base_missing());
            }
            replace(path, false)
        }
        At::Trashed(trash_path, _) if is_in_trash(&put.path) => {
            // the device has the page in the trash too: the file is written where it is, nothing is restored
            if let Some(base) = base
                && !base_available(hub, vault, &trash_path, base)?
            {
                return Ok(base_missing());
            }
            replace(trash_path, false)
        }
        At::Trashed(trash_path, id) => {
            if let Some(base) = base
                && !base_available(hub, vault, &trash_path, base)?
            {
                return Ok(base_missing());
            }
            // edit wins over trash (section 7): the page comes back, then the edit is merged into it
            let restored = vault.restore_page(&id, writer);
            match (restored.outcome, restored.paths.first()) {
                (WriteOutcomeKind::Applied, Some(path)) => replace(path.clone(), true),
                _ => recreate(hub, put),
            }
        }
        At::Absent => recreate(hub, put),
        At::Taken(found) => {
            if revision_at(root, &found).is_some_and(|rev| rev == put.rev) {
                return Ok(answer(vec![OpResult {
                    path: Some(found),
                    rev: Some(put.rev.clone()),
                    ..blank(seq_no, Outcome::Applied)
                }]));
            }
            Ok(Plan::Page {
                path: free_path(root, &put.path)?,
                base: None,
                restored: false,
                conflict_name: None,
            })
        }
    }
}

/// The page is not on the hub: it is created from the op's `rev`, at the next free name when its
/// path is taken. `restored` when the device had a base for it (it was deleted on the hub).
fn recreate(hub: &Hub, put: &PutBody) -> io::Result<Plan> {
    Ok(Plan::Page {
        path: free_path(&hub.root, &put.path)?,
        base: None,
        restored: put.base.is_some(),
        conflict_name: None,
    })
}

fn plan_file_put(
    hub: &Hub,
    seq_no: u64,
    put: &PutBody,
    writer: &str,
    received_ms: u64,
) -> io::Result<Plan> {
    if matches!(put.item, ItemRef::Id { .. }) {
        return Ok(answer(vec![rejected(
            seq_no,
            "invalid",
            "a page id names a Markdown page, not this file",
        )]));
    }
    if blob_file(hub, &put.rev).is_none() {
        return Ok(answer(vec![rejected(
            seq_no,
            "blob_missing",
            format!("upload {} first", put.rev),
        )]));
    }
    let root = &hub.root;
    let found = match (&put.item, &put.base) {
        (ItemRef::Path { path: item_path }, Some(_)) => match occupant(root, item_path)? {
            Some(found) => Some(found),
            None => occupant(root, &put.path)?,
        },
        _ => occupant(root, &put.path)?,
    };
    let restored = put.base.is_some() && found.is_none();
    let path = found.unwrap_or_else(|| put.path.clone());
    Ok(Plan::File {
        conflict_name: conflict_name(root, &path, writer, received_ms, false)?,
        path,
        base: put.base.clone(),
        restored,
    })
}

fn plan_moves(hub: &Hub, vault: &mut Vault, seq_no: u64, moves: &[MoveBody]) -> io::Result<Plan> {
    let root = &hub.root;
    // every source of the group: a destination one of them occupies is free once the group has run
    let sources: HashSet<String> = moves.iter().map(|m| path_key(&m.from)).collect();
    let mut reserved: HashSet<String> = HashSet::new();
    let mut failures: Vec<Option<OpResult>> = vec![None; moves.len()];
    let mut plans = Vec::with_capacity(moves.len());
    for (index, mv) in moves.iter().enumerate() {
        let (id, own, kind, from) = match &mv.item {
            ItemRef::Id { id } => match find_page(root, vault, id) {
                // a move into the trash of a page edited since the base is refused by the vault's
                // group, like a delete (section 7)
                Found::Live(hub_path) => {
                    (Some(id.clone()), hub_path, MoveKind::Move, mv.from.clone())
                }
                // the page is in the trash and the device moves it out: move it out of the trash
                // rather than recreating it and leaving a copy behind
                Found::Trashed(trash_path) if !is_in_trash(&mv.to) => (
                    Some(id.clone()),
                    trash_path.clone(),
                    MoveKind::Move,
                    trash_path,
                ),
                Found::Trashed(_) | Found::Gone => {
                    let kind = if is_in_trash(&mv.to) {
                        MoveKind::Gone
                    } else {
                        match page_blob(hub, vault, &mv.rev)? {
                            Blob::Bytes(_) => MoveKind::Recreate,
                            Blob::TooLarge => {
                                failures[index] = Some(rejected(
                                    seq_no,
                                    "over_limit",
                                    format!("the page is over {MAX_PAGE_BYTES} bytes"),
                                ));
                                MoveKind::Recreate
                            }
                            Blob::Missing => {
                                failures[index] = Some(rejected(
                                    seq_no,
                                    "blob_missing",
                                    format!("upload {} first", mv.rev),
                                ));
                                MoveKind::Recreate
                            }
                        }
                    };
                    (Some(id.clone()), mv.from.clone(), kind, mv.from.clone())
                }
            },
            ItemRef::Path { .. } => (None, mv.from.clone(), MoveKind::Move, mv.from.clone()),
        };
        let own_key = path_key(&own);
        let want = canonical_path(root, &mv.to)?;
        let to = if kind == MoveKind::Gone || (kind == MoveKind::Move && path_key(&want) == own_key)
        {
            reserved.insert(path_key(&want));
            want
        } else {
            free_path_where(&want, |candidate| {
                let key = path_key(candidate);
                if reserved.contains(&key) {
                    return Ok(true);
                }
                Ok(match occupant(root, candidate)? {
                    Some(found) => {
                        let found_key = path_key(&found);
                        found_key != own_key && !sources.contains(&found_key)
                    }
                    None => false,
                })
            })
            .inspect(|chosen| {
                reserved.insert(path_key(chosen));
            })?
        };
        plans.push(MovePlan {
            id,
            from,
            to,
            base: mv.base.clone(),
            rev: mv.rev.clone(),
            kind,
        });
    }
    if failures.iter().any(Option::is_some) {
        let results = failures
            .into_iter()
            .map(|failure| failure.unwrap_or_else(|| aborted(seq_no)))
            .collect();
        return Ok(answer(results));
    }
    Ok(Plan::Moves { moves: plans })
}
