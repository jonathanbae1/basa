//! Wire types of the sync protocol, version 1.
//!
//! The hub and the device serialize these with `serde_json`; blob bodies are raw bytes and have no type here.
//!
//! Conventions fixed by this module:
//! * `seq_no` starts at 1 and is never reused, so `acked_through == 0` acknowledges nothing.
//! * Optional fields are written as `null`, never omitted.
//! * The Inbox's read state is a side route, not a part of the manifest or of a push: `GET /v1/inbox` answers the map and
//!   `POST /v1/inbox` merges the entries of the request into it (`crate::inbox` has the shapes and the merge rule). Both
//!   take a device token only, do not raise `seq` and do not touch the vault. A hub that predates them answers `404`.
//! * `PushReply.results` carries one [`OpResult`] per `put` and `delete`, and one per move of a `moves` op, in the
//!   order of the request (all with the op's `seq_no`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use basa_core::model::PageId;
pub use basa_core::ops::Revision;

/// One file in a manifest (hub) or a sync walk (device): `{path, rev, size, id}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub path: String,
    pub rev: Revision,
    pub size: u64,
    /// The page id of a Markdown page that is not a conflict copy and whose id is valid and unique on its side.
    pub id: Option<PageId>,
}

/// `GET /v1/manifest` reply: one coherent snapshot of the hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub epoch: String,
    pub seq: u64,
    pub entries: Vec<ManifestEntry>,
    /// Directories the hub could not read completely; nothing is inferred under them.
    pub incomplete: Vec<String>,
    /// Who wrote an entry's current revision, by entry path, for revisions an agent token wrote on the hub.
    /// A device adopts such an entry under that writer name, so its Inbox names the agent; every other entry is
    /// adopted as `sync`. A map beside the entries, not a field of them, because the planner compares entries.
    /// Absent in the manifest of a hub older than this field: no origin is known.
    #[serde(default)]
    pub by: BTreeMap<String, String>,
}

/// The `ETag` (and `If-None-Match`) value of a manifest: `"<epoch>:<seq>"`, quotes included.
pub fn manifest_etag(epoch: &str, seq: u64) -> String {
    format!("\"{epoch}:{seq}\"")
}

/// How an op names the item it is about: a page by id, otherwise a file by path.
///
/// For `ItemRef::Path` the path is the one the hub knows the item by (the sync base's spelling), or the device's
/// own path for an item new to the hub; the hub compares it by path key.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ItemRef {
    Id { id: PageId },
    Path { path: String },
}

impl ItemRef {
    pub fn id(id: impl Into<PageId>) -> Self {
        Self::Id { id: id.into() }
    }

    pub fn path(path: impl Into<String>) -> Self {
        Self::Path { path: path.into() }
    }
}

/// `put {seq_no, item, path, base, rev}` without its `seq_no`: the item's content is now `rev` at `path`.
/// `base` is the sync base's revision of the item, or `None` when the base does not have it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutBody {
    pub item: ItemRef,
    pub path: String,
    pub base: Option<Revision>,
    pub rev: Revision,
}

/// One move of a `moves` op: the item the base had at `from` is now at `to` with content `rev`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveBody {
    pub item: ItemRef,
    pub from: String,
    pub to: String,
    pub base: Revision,
    pub rev: Revision,
}

/// `delete {seq_no, item, base}` without its `seq_no`: the item is gone locally.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteBody {
    pub item: ItemRef,
    pub base: Revision,
}

/// An op of a push, keyed on the hub by `(device, seq_no)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Put {
        seq_no: u64,
        #[serde(flatten)]
        put: PutBody,
    },
    Moves {
        seq_no: u64,
        moves: Vec<MoveBody>,
    },
    Delete {
        seq_no: u64,
        #[serde(flatten)]
        delete: DeleteBody,
    },
}

impl Op {
    pub fn seq_no(&self) -> u64 {
        match self {
            Op::Put { seq_no, .. } | Op::Moves { seq_no, .. } | Op::Delete { seq_no, .. } => {
                *seq_no
            }
        }
    }
}

/// The four write outcomes, plus `skipped` (an earlier op on the same item failed in this push).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Applied,
    Merged,
    Conflict,
    Rejected,
    Skipped,
}

/// The result of an op, or of one move of a `moves` op.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpResult {
    pub seq_no: u64,
    pub outcome: Outcome,
    /// Where the item is on the hub after the op (a `put` may land at another name).
    pub path: Option<String>,
    pub rev: Option<Revision>,
    pub conflict_file: Option<String>,
    /// The hub recreated an item it had deleted (section 7).
    #[serde(default)]
    pub restored: bool,
    /// The `rejected` code, or `invalid`, `conflict`, ... as the hub reports it.
    pub code: Option<String>,
    pub message: Option<String>,
}

/// `POST /v1/push` request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushRequest {
    pub acked_through: u64,
    pub ops: Vec<Op>,
}

/// `POST /v1/push` reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushReply {
    pub results: Vec<OpResult>,
}
