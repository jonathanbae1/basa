//! The host half of the editor's write protocol, pure: no I/O, no clock, no threads.
//! The FFI `PageSession` keeps one
//! `SessionState` per open page and calls `apply_write` for the editor's `write` message and
//! `diff_docs` for the patch that follows an external change.

mod apply;
mod diff;

pub use apply::apply_write;
pub use diff::diff_docs;

use crate::model::DocNode;
use crate::ops::Revision;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;

/// What the host knows about the acknowledged state of one open page: the file revision the
/// editor's baseline stands for, the tree the editor holds, and one id per top-level block of
/// that tree (`ids.len() == doc.children().len()`). Ids are `b<generation>-<n>` for blocks the
/// editor made and `h<generation>-<n>` for blocks a patch inserted.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionState {
    pub revision: Revision,
    pub doc: DocNode,
    pub ids: Vec<String>,
    /// The identity generation of the last `loadPage` (`spec/BRIDGE.md`, "Each `loadPage` starts
    /// a new identity generation").
    pub generation: u32,
}

/// One changed or new top-level block of a `write`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WriteBlock {
    pub id: String,
    pub node: DocNode,
}

/// The editor's `write` message (`spec/BRIDGE.md`): `blocks` holds the new or changed top-level
/// nodes by id, `order`, when the id sequence changed, the whole current order (omission from
/// it means deletion), `docAttrs` the document's own attributes when they changed. The `type`
/// key is ignored on input and not written on output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteMessage {
    pub request_id: String,
    pub page_id: String,
    pub base_revision: Revision,
    pub blocks: Vec<WriteBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_attrs: Option<Map<String, Value>>,
}

/// One operation of the `patch` message, on a top-level block addressed by its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum PatchOp {
    Replace {
        id: String,
        node: DocNode,
    },
    /// `after: None` inserts at the start; it is written as `null`, not omitted.
    Insert {
        id: String,
        after: Option<String>,
        node: DocNode,
    },
    Delete {
        id: String,
    },
}

/// Why a `write` could not be applied to the session's state. The write is then answered with a
/// false `ack` (outcome `rejected`) and the state does not change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// `baseRevision` is not the session's revision.
    BaseMismatch { expected: Revision, got: Revision },
    /// `order` or `blocks` names an id that is neither in the state nor in `blocks`.
    UnknownBlock { id: String },
    /// `order` omits a changed block or names a block without a node.
    BadOrder { id: String },
    /// An id appears twice in `order` or in `blocks`.
    DuplicateId { id: String },
    /// A block node or the resulting document is not a valid tree (`core::doc::validate_doc`).
    InvalidDoc { message: String },
    /// An internal error.
    Internal { message: String },
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::BaseMismatch { expected, got } => {
                write!(
                    f,
                    "write is built on revision {got}, the session is at {expected}"
                )
            }
            EditError::UnknownBlock { id } => write!(f, "unknown block id {id}"),
            EditError::BadOrder { id } => write!(f, "invalid order for block id {id}"),
            EditError::DuplicateId { id } => write!(f, "block id {id} appears twice"),
            EditError::InvalidDoc { message } => write!(f, "invalid document: {message}"),
            EditError::Internal { message } => write!(f, "internal error: {message}"),
        }
    }
}

impl std::error::Error for EditError {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_write_example_of_the_bridge_spec_parses_with_and_without_doc_attrs() {
        let message: WriteMessage = serde_json::from_value(json!({
            "type":"write","requestId":"w1","pageId":"p","baseRevision":"rev",
            "blocks":[{"id":"b1-0","node":{"type":"paragraph","content":[{"type":"text","text":"Hello"}]}}],
            "order":["b1-0"],"docAttrs":{"definitions":[]}
        }))
        .unwrap();
        assert_eq!(message.request_id, "w1");
        assert_eq!(message.blocks[0].id, "b1-0");
        assert_eq!(message.order.as_deref(), Some(&["b1-0".to_string()][..]));
        assert!(message.doc_attrs.is_some());

        let bare: WriteMessage = serde_json::from_value(json!({
            "type":"write","requestId":"w2","pageId":"p","baseRevision":"rev","blocks":[]
        }))
        .unwrap();
        assert!(bare.order.is_none() && bare.doc_attrs.is_none());
    }

    #[test]
    fn patch_ops_use_the_wire_names_and_write_a_null_after() {
        let insert = PatchOp::Insert {
            id: "h1-0".into(),
            after: None,
            node: DocNode::new("paragraph"),
        };
        assert_eq!(
            serde_json::to_value(&insert).unwrap(),
            json!({"op":"insert","id":"h1-0","after":null,"node":{"type":"paragraph"}})
        );
        let delete: PatchOp = serde_json::from_value(json!({"op":"delete","id":"b1-0"})).unwrap();
        assert_eq!(delete, PatchOp::Delete { id: "b1-0".into() });
        let replace: PatchOp =
            serde_json::from_value(json!({"op":"replace","id":"b1-0","node":{"type":"paragraph"}}))
                .unwrap();
        assert!(matches!(replace, PatchOp::Replace { .. }));
    }
}
