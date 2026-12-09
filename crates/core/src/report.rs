//! One finding type for clients: input limits, scan limits, read-only reasons, import findings
//! and duplicate ids. Nothing is cut or skipped silently;
//! whatever is, is reported with one of these.

use serde::{Deserialize, Serialize};

/// Why a page opens read-only: the closed set of `spec/FORMAT.md` (LIM-6), in precedence order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadOnlyReason {
    /// The file is larger than the editable page limit.
    OverLimit,
    /// The file is not valid UTF-8; spans are in original byte offsets.
    InvalidUtf8,
    /// Frontmatter is malformed YAML or not a mapping.
    FrontmatterError,
    /// The block tree is deeper than `MAX_DOC_DEPTH`.
    DepthLimit,
    /// The block tree has more than `MAX_DOC_NODES` nodes.
    NodeLimit,
    /// A node or mark type the editor cannot edit safely.
    UnknownType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Report {
    /// A page opened read-only.
    ReadOnly {
        path: String,
        reason: ReadOnlyReason,
    },
    /// Input to the mapping over its limit was rejected, not cut. `limit` and `actual` are in bytes.
    InputTooLarge {
        source: String,
        limit: u64,
        actual: u64,
    },
    /// The scan left a file or folder out (size, count or depth limit, unreadable, hashing failed).
    ScanSkipped { path: String, cause: String },
    /// Two page files carry the same `id:`; `reassigned` received `new_id` in the index.
    DuplicateId {
        id: String,
        kept: String,
        reassigned: String,
        new_id: String,
    },
    /// A Notion table above 1,000 rows that was imported whole.
    LargeTable { page: String, rows: u64 },
    /// An imported value kept as text because it could not be read as its property type.
    ValueKeptAsText {
        page: String,
        property: String,
        value: String,
    },
    /// An import entry that was not imported, with the cause.
    NotImported { entry: String, cause: String },
    /// Anything else a door must surface; `code` is stable, `message` is for people.
    Other { code: String, message: String },
}
