//! Write requests and outcomes shared by clients, and functions that turn a request into new
//! page bytes. `basa_vault::write` applies the resulting changes to the vault.

use crate::address::{self, AddressError};
use crate::envelope::{LIMITS, MAX_INPUT_BYTES, MAX_PAGE_BYTES, Page, parse_page};
use crate::markdown::writeback::{
    BaseView, Edit, Fragment, Sig, UnitEdit, UnitIntent, assemble, insert_block_id, parse_fragment,
    real_sigs, serialize_blocks, trimmed_text,
};
use crate::markdown::{Namer, Resolver};
use crate::model::DocNode;
use crate::report::ReadOnlyReason;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// SHA-256 of a file's bytes as 64 lowercase hex characters.
pub type Revision = String;

/// How a block is found in the base revision (`spec/AGENT-API.md` "Block addressing").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Address {
    /// A persistent `^id` (BID).
    BlockId { block_id: String },
    /// Headings enclosing the target, outermost first, and the position among that section's
    /// own top-level blocks. `index: None` addresses the section (for `append`).
    HeadingPath {
        heading_path: Vec<String>,
        index: Option<usize>,
        /// Which of several sections with this path (`spec/AGENT-API.md`); required only when
        /// more than one matches.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        occurrence: Option<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BlockOp {
    Replace {
        target: Address,
        markdown: String,
    },
    InsertBefore {
        target: Address,
        markdown: String,
    },
    InsertAfter {
        target: Address,
        markdown: String,
    },
    Delete {
        target: Address,
    },
    Append {
        target: Option<Address>,
        markdown: String,
    },
    AssignId {
        target: Address,
    },
}

/// What a write changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// Block operations, all resolved against the base.
    BlockOps { ops: Vec<BlockOp> },
    /// Frontmatter keys to set (`Value::Null` removes a key), patched in place.
    FrontmatterPatch { set: Map<String, Value> },
    /// Whole-page replacement with these exact bytes.
    Replace { bytes: Vec<u8> },
    /// Restore a stored revision from history.
    Restore { revision: Revision },
    /// Move the page to `.trash/`: base must equal the current file.
    Trash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Snapshot {
    IfDue,
    Always,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WriteRequest {
    /// Vault-relative path of the page file.
    pub path: String,
    /// The revision the change was built on; `None` creates the page.
    pub base: Option<Revision>,
    pub change: Change,
    /// `[A-Za-z0-9_-]{1,32}`, set by the client.
    pub writer: String,
    /// Conflict copies this write resolves.
    pub resolves: Vec<String>,
    pub snapshot: Snapshot,
    /// What a would-be conflict does: `Copy` writes the conflict copy, `Reject`
    /// changes nothing and returns `rejected` with code `conflict`.
    #[serde(default)]
    pub on_conflict: OnConflict,
    /// Written as `"op"` on every journal line this write makes: the hub's
    /// `<device>:<seq_no>`.
    #[serde(default)]
    pub tag: Option<String>,
    /// The exact file name of the conflict copy, a bare name that satisfies the conflict-copy
    /// grammar for this page. `None` derives the name from the writer and the clock.
    #[serde(default)]
    pub conflict_name: Option<String>,
}

/// What `Vault::write` does with a conflict.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnConflict {
    /// Write the incoming version beside the page and report `conflict`.
    #[default]
    Copy,
    /// Write nothing and report `rejected` with code `conflict`.
    Reject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Applied,
    Merged,
    Conflict,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriterClass {
    Coordinated,
    Direct,
}

/// A merge unit that conflicted. Ranges are block-index ranges, or byte ranges for a
/// frontmatter key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    /// `blocks`, `bom`, `frontmatter` (the whole block, when it cannot be split into keys), or
    /// `frontmatter:<key>`.
    pub unit: String,
    pub base: (usize, usize),
    pub ours: (usize, usize),
    pub theirs: (usize, usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictInfo {
    /// File name of the conflict copy; `None` for a stale trash.
    pub file: Option<String>,
    pub base_missing: bool,
    pub regions: Vec<Region>,
}

/// `rejected` codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectCode {
    /// Only for `OnConflict::Reject`: the write would have conflicted.
    Conflict,
    LockTimeout,
    ReadOnly,
    OverLimit,
    Address,
    Exists,
    NotFound,
    Invalid,
    Io,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WriteOutcome {
    pub outcome: Outcome,
    pub path: String,
    /// The revision after the call, already stored in the base store.
    pub revision: Option<Revision>,
    pub base: Option<Revision>,
    pub against: Option<Revision>,
    pub against_class: Option<WriterClass>,
    pub noop: bool,
    pub cleared: Vec<String>,
    pub conflict: Option<ConflictInfo>,
    pub code: Option<RejectCode>,
    pub message: Option<String>,
    /// Per-operation results, e.g. the id an `assign_id` wrote (`spec/AGENT-API.md`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<Value>,
    /// Structured detail of a rejection (`spec/AGENT-API.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
    /// Failures after the commit point (the rename): `dir_sync`, `cleanup`, `journal`, `history`.
    /// The write did happen; these are never reported as `rejected`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl WriteOutcome {
    pub fn rejected(path: &str, code: RejectCode, message: impl Into<String>) -> Self {
        WriteOutcome {
            outcome: Outcome::Rejected,
            path: path.to_string(),
            revision: None,
            base: None,
            against: None,
            against_class: None,
            noop: false,
            cleared: Vec::new(),
            conflict: None,
            code: Some(code),
            message: Some(message.into()),
            results: Vec::new(),
            detail: None,
            warnings: Vec::new(),
        }
    }
}

/// The base store seen from core; the file implementation is `basa_vault::base_store`.
pub trait BaseStore {
    /// The stored bytes of `revision`; `Ok(None)` when not stored.
    fn get(&self, revision: &str) -> std::io::Result<Option<Vec<u8>>>;
    /// Store exact bytes and return their revision.
    fn put(&self, bytes: &[u8]) -> std::io::Result<Revision>;
}

/// SHA-256 hex of bytes: the revision.
pub fn revision_of(bytes: &[u8]) -> Revision {
    use sha2::{Digest, Sha256};
    hex(&Sha256::digest(bytes))
}

/// Lowercase hex of bytes, two digits each: how hashes are written everywhere (revisions, sha256 fields).
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// From a request to new page bytes: block operations against the base and input checks
// ---------------------------------------------------------------------------------------------

/// What `apply_change` needs besides the base page and the change.
pub struct ApplyContext<'a> {
    /// The resolver the page parser uses; spans and the block-sequence guard are valid for one
    /// pair of (file bytes, resolver state) (ENV-7).
    pub resolver: &'a dyn Resolver,
    pub namer: &'a dyn Namer,
    /// A candidate block id for `assign_id`: 8 characters of `[a-z0-9]` from the operating
    /// system's CSPRNG (BID-4). The core checks it against every `^id` of the page and calls
    /// again, at most `ID_ATTEMPTS` times, when it is taken.
    pub new_block_id: &'a dyn Fn() -> String,
}

/// Attempts at a free block id before `apply_change` gives up with `internal`.
pub const ID_ATTEMPTS: usize = 64;

/// The new file for a change, built on the base.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// The new bytes of the page file. For `Change::Trash` they are the base's bytes.
    pub bytes: Vec<u8>,
    /// One `{ "block_id": <id or null> }` per block operation, in order (AGENT-API 3.3); empty
    /// for every other change.
    pub results: Vec<Value>,
    /// The change is `Change::Trash`: the file moves to `.trash/` and no bytes are written.
    pub trash: bool,
}

/// A change refused before anything was written (`rejected`, AGENT-API 3.7).
#[derive(Debug, Clone, PartialEq)]
pub struct Rejection {
    pub code: RejectCode,
    pub message: String,
    /// An object with a `reason` and the fields of AGENT-API 3.6 and 3.7.
    pub detail: Value,
}

impl Rejection {
    pub fn new(code: RejectCode, reason: &str, message: impl Into<String>) -> Self {
        Rejection {
            code,
            message: message.into(),
            detail: serde_json::json!({ "reason": reason }),
        }
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        if let Value::Object(map) = &mut self.detail {
            map.insert(key.to_string(), value.into());
        }
        self
    }

    pub fn reason(&self) -> Option<&str> {
        self.detail.get("reason").and_then(Value::as_str)
    }

    pub fn into_outcome(self, path: &str) -> WriteOutcome {
        let mut out = WriteOutcome::rejected(path, self.code, self.message);
        out.detail = Some(self.detail);
        out
    }

    fn invalid(reason: &str, message: impl Into<String>) -> Self {
        Rejection::new(RejectCode::Invalid, reason, message)
    }

    fn read_only(reason: ReadOnlyReason) -> Self {
        let name = serde_json::to_value(reason)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        Rejection::new(
            RejectCode::ReadOnly,
            &name,
            format!("the page is read-only ({name}) and is never written"),
        )
    }

    fn input_too_large(argument: &str, actual: usize) -> Self {
        Rejection::new(
            RejectCode::OverLimit,
            "input_too_large",
            format!(
                "{argument} is {actual} bytes; the mapping reads at most {MAX_INPUT_BYTES} bytes"
            ),
        )
        .with("argument", argument)
        .with("limit_bytes", MAX_INPUT_BYTES)
        .with("actual_bytes", actual)
    }
}

/// A whole-result invariant that fails (R4, AGENT-API 3.6). For a merged result it is a
/// `conflict` with `detail.check` `check()`; for the incoming version built on the base it is
/// `rejected` (`into_rejection`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultViolation {
    FileTooLarge { limit: usize, actual: usize },
    DepthLimit,
    NodeLimit,
    DuplicateBlockId(String),
}

impl ResultViolation {
    pub fn check(&self) -> &'static str {
        match self {
            ResultViolation::FileTooLarge { .. } => "file_too_large",
            ResultViolation::DepthLimit => "depth_limit",
            ResultViolation::NodeLimit => "node_limit",
            ResultViolation::DuplicateBlockId(_) => "duplicate_block_id",
        }
    }

    pub fn into_rejection(self) -> Rejection {
        match self {
            ResultViolation::FileTooLarge { limit, actual } => Rejection::new(
                RejectCode::OverLimit,
                "file_too_large",
                format!(
                    "the page would be {actual} bytes; a page file is editable up to {limit} bytes"
                ),
            )
            .with("limit_bytes", limit)
            .with("actual_bytes", actual),
            ResultViolation::DepthLimit => Rejection::new(
                RejectCode::OverLimit,
                "depth_limit",
                "the result nests blocks deeper than the limit",
            ),
            ResultViolation::NodeLimit => Rejection::new(
                RejectCode::OverLimit,
                "node_limit",
                "the result has more nodes than the limit",
            ),
            ResultViolation::DuplicateBlockId(id) => Rejection::invalid(
                "duplicate_block_id",
                format!("the result would give two blocks the id ^{id}"),
            )
            .with("block_id", id),
        }
    }
}

fn block_id_counts(page: &Page) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for node in page.doc.iter().flat_map(super::model::DocNode::children) {
        if let Some(id) = crate::address::block_id_of(node) {
            *counts.entry(id).or_insert(0) += 1;
        }
    }
    counts
}

/// R4: parses a complete result with the page parser and checks LIM-1 size, LIM-4 depth and node
/// counts, and that no `^id` occurs more often than it did in `base_page` (an id the base
/// already carried twice, BID-7, may stay twice). It does not check the block sequence, which is
/// specific to the change that built the result. Returns the parsed result.
pub fn check_result(
    base_page: &Page,
    result: &[u8],
    resolver: &dyn Resolver,
) -> Result<Page, ResultViolation> {
    if result.len() > MAX_PAGE_BYTES {
        return Err(ResultViolation::FileTooLarge {
            limit: MAX_PAGE_BYTES,
            actual: result.len(),
        });
    }
    let page = parse_page(result, resolver, LIMITS);
    match page.read_only {
        Some(ReadOnlyReason::OverLimit) => {
            return Err(ResultViolation::FileTooLarge {
                limit: MAX_PAGE_BYTES,
                actual: result.len(),
            });
        }
        Some(ReadOnlyReason::DepthLimit) => return Err(ResultViolation::DepthLimit),
        Some(ReadOnlyReason::NodeLimit) => return Err(ResultViolation::NodeLimit),
        _ => {}
    }
    let before = block_id_counts(base_page);
    let mut after: Vec<(&str, usize)> = block_id_counts(&page).into_iter().collect();
    after.sort_unstable();
    for (id, count) in after {
        if count > 1 && count > before.get(id).copied().unwrap_or(0) {
            return Err(ResultViolation::DuplicateBlockId(id.to_string()));
        }
    }
    Ok(page)
}

/// The file of a daily note (DAY-5): `---`, the `id:` line and `---`. The title is the date in the
/// file name (DAY-4), which the editor shows above the body, so no heading repeats it.
pub fn daily_note_bytes(id: &str) -> Vec<u8> {
    format!("---\nid: \"{id}\"\n---\n").into_bytes()
}

/// The file of a journal page (DAY-7): `kind: journal` and the `id:`; `titled` is the variant for a
/// folder name that is taken (`Journal 2.md`, DAY-7 c), which also says `title: Journal`.
pub fn journal_bytes(id: &str, titled: bool) -> Vec<u8> {
    let title = if titled { "title: Journal\n" } else { "" };
    format!("---\n{title}kind: journal\nid: \"{id}\"\n---\n").into_bytes()
}

/// The page with its `id:` written (ID-5, ID-4): in place after the last frontmatter entry, or in
/// a new block. Unchanged when the frontmatter cannot be patched (a read-only page).
pub fn ensure_id(bytes: &[u8], id: &str) -> Vec<u8> {
    let mut set = Map::new();
    set.insert("id".to_string(), Value::String(id.to_string()));
    crate::frontmatter_patch::patch_frontmatter(bytes, &set).bytes
}

/// Turns a change into the page's new bytes, built on the base the caller read. The
/// page file is not touched; `Rejection` is the `rejected` outcome, and nothing of the request is
/// kept. `Change::Restore` is the vault's (it needs the base store) and is refused here.
///
/// Create a page by passing empty `base_bytes`, the page parsed from them and `Change::Replace`.
pub fn apply_change(
    base_bytes: &[u8],
    base_page: &Page,
    change: &Change,
    ctx: &ApplyContext,
) -> Result<Applied, Rejection> {
    if let Some(reason) = base_page.read_only {
        return Err(Rejection::read_only(reason));
    }
    match change {
        Change::BlockOps { ops } => apply_block_ops(base_bytes, base_page, ops, ctx),
        Change::FrontmatterPatch { set } => {
            let patched = crate::frontmatter_patch::patch_frontmatter(base_bytes, set);
            check_result(base_page, &patched.bytes, ctx.resolver)
                .map_err(ResultViolation::into_rejection)?;
            Ok(Applied {
                bytes: patched.bytes,
                results: Vec::new(),
                trash: false,
            })
        }
        Change::Replace { bytes } => apply_replace(base_page, bytes, ctx),
        Change::Trash => Ok(Applied {
            bytes: base_bytes.to_vec(),
            results: Vec::new(),
            trash: true,
        }),
        Change::Restore { .. } => Err(Rejection::invalid(
            "restore_not_applicable",
            "a restore reads its bytes from the history, not from a change",
        )),
    }
}

fn apply_replace(base_page: &Page, bytes: &[u8], ctx: &ApplyContext) -> Result<Applied, Rejection> {
    let body_start = crate::frontmatter::split_frontmatter_bytes(bytes).map_or(
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            3
        } else {
            0
        },
        |r| r.end,
    );
    let body = bytes.len().saturating_sub(body_start);
    if body > MAX_INPUT_BYTES {
        return Err(Rejection::input_too_large("content", body));
    }
    let page =
        check_result(base_page, bytes, ctx.resolver).map_err(ResultViolation::into_rejection)?;
    match page.read_only {
        Some(ReadOnlyReason::InvalidUtf8) => {
            return Err(Rejection::invalid(
                "bad_utf8",
                "the page is not valid UTF-8",
            ));
        }
        Some(ReadOnlyReason::FrontmatterError) => {
            return Err(Rejection::invalid(
                "frontmatter_error",
                "the frontmatter is not a readable YAML mapping",
            ));
        }
        _ => {}
    }
    Ok(Applied {
        bytes: bytes.to_vec(),
        results: Vec::new(),
        trash: false,
    })
}

fn op_name(op: &BlockOp) -> &'static str {
    match op {
        BlockOp::Replace { .. } => "replace",
        BlockOp::InsertBefore { .. } => "insert_before",
        BlockOp::InsertAfter { .. } => "insert_after",
        BlockOp::Delete { .. } => "delete",
        BlockOp::Append { .. } => "append",
        BlockOp::AssignId { .. } => "assign_id",
    }
}

fn op_markdown(op: &BlockOp) -> Option<&str> {
    match op {
        BlockOp::Replace { markdown, .. }
        | BlockOp::InsertBefore { markdown, .. }
        | BlockOp::InsertAfter { markdown, .. }
        | BlockOp::Append { markdown, .. } => Some(markdown),
        BlockOp::Delete { .. } | BlockOp::AssignId { .. } => None,
    }
}

fn address_rejection(
    index: usize,
    op: &BlockOp,
    address: Option<&Address>,
    error: AddressError,
) -> Rejection {
    let address = address
        .and_then(|a| serde_json::to_value(a).ok())
        .unwrap_or(Value::Null);
    let candidates = |list: Vec<crate::address::Candidate>| {
        list.into_iter()
            .map(|c| match c.occurrence {
                Some(o) => serde_json::json!({ "occurrence": o, "block_index": c.block_index }),
                None => serde_json::json!({ "block_index": c.block_index }),
            })
            .collect::<Vec<_>>()
    };
    let (name, op_index) = (op_name(op), index);
    match error {
        AddressError::NotFound => Rejection::new(
            RejectCode::Address,
            "block_not_found",
            format!("operation {op_index} ({name}): no block matches the address"),
        ),
        AddressError::Ambiguous(list) => Rejection::new(
            RejectCode::Address,
            "ambiguous",
            format!("operation {op_index} ({name}): more than one block matches the address"),
        )
        .with("candidates", candidates(list)),
        AddressError::NotASection => {
            return Rejection::invalid(
                "bad_argument",
                format!("operation {op_index} (append): the target must be a heading address without an index"),
            )
            .with("argument", "target")
            .with("op", name)
            .with("op_index", op_index);
        }
    }
    .with("op", name)
    .with("op_index", op_index)
    .with("address", address)
}

/// Where an operation's blocks go relative to a unit.
enum Side {
    Before,
    After,
}

/// One block of a group, with the blocks inserted around it and what it becomes.
#[derive(Default)]
struct Slot {
    before: Vec<DocNode>,
    own: Vec<DocNode>,
    after: Vec<DocNode>,
}

struct Builder<'a> {
    view: BaseView<'a>,
    page: &'a Page,
    blocks: &'a [DocNode],
    ctx: &'a ApplyContext<'a>,
    edits: Vec<UnitEdit>,
    intents: Vec<UnitIntent>,
    /// The operation that replaces, deletes or assigns an id to each block.
    claimed: Vec<Option<usize>>,
    /// The members of every group unit an operation touches (the span is the unit of
    /// merge, an edit of one member re-serializes the span from its new members).
    slots: BTreeMap<usize, Vec<Slot>>,
    used_ids: HashSet<String>,
    results: Vec<Value>,
}

impl<'a> Builder<'a> {
    fn claim(&mut self, block: usize, op: usize) -> Result<(), Rejection> {
        if let Some(other) = self.claimed[block] {
            return Err(Rejection::invalid(
                "overlapping_ops",
                format!("operations {other} and {op} both change the same block"),
            )
            .with("ops", serde_json::json!([other, op])));
        }
        self.claimed[block] = Some(op);
        Ok(())
    }

    /// The text of `markdown` in the file's line terminator, and what it parses to on its own.
    fn prepare(&self, markdown: &str, op: usize) -> Result<(String, Fragment), Rejection> {
        let text = String::from_utf8_lossy(&trimmed_text(markdown, self.view.eol)).into_owned();
        let fragment = parse_fragment(&text, self.ctx.resolver);
        if fragment.sigs().is_empty() {
            return Err(Rejection::invalid(
                "block_boundary",
                format!("operation {op}: the markdown yields no block"),
            ));
        }
        Ok((text, fragment))
    }

    fn unit_id(&self, unit: usize) -> Option<&'a str> {
        self.view.units[unit]
            .blocks
            .clone()
            .find_map(|b| self.blocks.get(b).and_then(address::block_id_of))
    }

    /// A free block id (BID-4).
    fn fresh_id(&mut self) -> Result<String, Rejection> {
        for _ in 0..ID_ATTEMPTS {
            let candidate = (self.ctx.new_block_id)();
            if address::is_block_id(&candidate) && self.used_ids.insert(candidate.clone()) {
                return Ok(candidate);
            }
        }
        Err(Rejection::new(
            RejectCode::Internal,
            "id_generation",
            format!("no free block id after {ID_ATTEMPTS} attempts"),
        ))
    }

    /// `text`, with `id` written on its first unit in the form of that unit's type; and the
    /// blocks it reads as.
    fn with_id(&self, text: String, fragment: &Fragment, id: &str) -> (String, Vec<DocNode>) {
        let eol = self.view.eol;
        let doc = fragment.page.doc.as_ref();
        let children = doc.map_or(&[][..], super::model::DocNode::children);
        let fv = BaseView::new(&fragment.bytes, &fragment.page);
        let (Some(fv), Some(unit)) = (fv.as_ref(), fv.as_ref().and_then(|v| v.units.first()))
        else {
            return (text, children.to_vec());
        };
        let target = unit.blocks.end - 1;
        let Some(kind) = children.get(target).map(|b| b.kind.as_str()) else {
            return (text, children.to_vec());
        };
        let span = fv.span(0);
        let Some(new_span) = insert_block_id(span, &unit.parts, kind, id, eol) else {
            return (text, children.to_vec());
        };
        let mut bytes = fragment.bytes[..unit.range.start].to_vec();
        bytes.extend_from_slice(&new_span);
        bytes.extend_from_slice(&fragment.bytes[unit.range.end..]);
        let text = String::from_utf8_lossy(&bytes[fragment.offset..]).into_owned();
        let mut nodes = children.to_vec();
        set_block_id(&mut nodes[target], id);
        (text, nodes)
    }

    fn is_group(&self, block: usize) -> bool {
        self.view.units[self.view.unit_of_block[block]].group
    }

    /// The slot of member `block` of its group unit.
    fn slot(&mut self, block: usize) -> &mut Slot {
        let unit = self.view.unit_of_block[block];
        let range = self.view.units[unit].blocks.clone();
        let blocks = self.blocks;
        let slots = self.slots.entry(unit).or_insert_with(|| {
            range
                .clone()
                .map(|b| Slot {
                    own: vec![blocks[b].clone()],
                    ..Slot::default()
                })
                .collect()
        });
        &mut slots[block - range.start]
    }

    /// Inserts next to a block: around its unit as supplied, or, between the members of a group,
    /// into the group (whose span is then written again from its members).
    fn insert_at(
        &mut self,
        op: usize,
        block: usize,
        side: Side,
        markdown: &str,
    ) -> Result<(), Rejection> {
        let unit = self.view.unit_of_block[block];
        let range = self.view.units[unit].blocks.clone();
        let inside = self.is_group(block)
            && match side {
                Side::Before => block != range.start,
                Side::After => block + 1 != range.end,
            };
        if !inside {
            return self.insert(op, unit, side, markdown);
        }
        let (_, fragment) = self.prepare(markdown, op)?;
        let nodes = Self::nodes_of(&fragment);
        self.results.push(serde_json::json!({
            "block_id": nodes.first().and_then(address::block_id_of)
        }));
        let slot = self.slot(block);
        match side {
            Side::Before => slot.before.extend(nodes),
            Side::After => slot.after.extend(nodes),
        }
        Ok(())
    }

    fn nodes_of(fragment: &Fragment) -> Vec<DocNode> {
        fragment
            .page
            .doc
            .as_ref()
            .map(|d| d.children().to_vec())
            .unwrap_or_default()
    }

    fn insert(
        &mut self,
        op: usize,
        unit: usize,
        side: Side,
        markdown: &str,
    ) -> Result<(), Rejection> {
        let (text, fragment) = self.prepare(markdown, op)?;
        let nodes = Self::nodes_of(&fragment);
        self.results.push(serde_json::json!({
            "block_id": nodes.first().and_then(address::block_id_of)
        }));
        match side {
            Side::Before => {
                self.edits[unit].before.push(text);
                self.intents[unit].before.extend(nodes);
            }
            Side::After => {
                self.edits[unit].after.push(text);
                self.intents[unit].after.extend(nodes);
            }
        }
        Ok(())
    }

    fn resolve(&self, index: usize, op: &BlockOp, target: &Address) -> Result<usize, Rejection> {
        address::resolve(self.page, target)
            .map_err(|e| address_rejection(index, op, Some(target), e))
    }
}

fn set_block_id(node: &mut DocNode, id: &str) {
    node.attrs
        .get_or_insert_with(Map::new)
        .insert("blockId".to_string(), Value::String(id.to_string()));
}

fn apply_block_ops(
    base_bytes: &[u8],
    page: &Page,
    ops: &[BlockOp],
    ctx: &ApplyContext,
) -> Result<Applied, Rejection> {
    // Input limits, before anything is read.
    for (i, op) in ops.iter().enumerate() {
        if let Some(markdown) = op_markdown(op) {
            let argument = format!("ops[{i}].markdown");
            if markdown.len() > MAX_INPUT_BYTES {
                return Err(Rejection::input_too_large(&argument, markdown.len()));
            }
            if markdown.trim().is_empty() {
                return Err(Rejection::invalid(
                    "empty_markdown",
                    format!("operation {i} ({}): markdown is empty", op_name(op)),
                )
                .with("argument", argument));
            }
        }
    }
    let Some(view) = BaseView::new(base_bytes, page) else {
        return Err(Rejection::read_only(ReadOnlyReason::OverLimit));
    };
    let blocks = page
        .doc
        .as_ref()
        .map_or(&[][..], super::model::DocNode::children);
    let units = view.units.len();
    let mut intents: Vec<UnitIntent> = view
        .units
        .iter()
        .map(|u| UnitIntent {
            own: if view.placeholder {
                Vec::new()
            } else {
                blocks[u.blocks.clone()].to_vec()
            },
            ..UnitIntent::default()
        })
        .collect();
    intents.shrink_to_fit();
    let mut b = Builder {
        used_ids: blocks
            .iter()
            .filter_map(address::block_id_of)
            .map(str::to_string)
            .collect(),
        edits: vec![UnitEdit::default(); units],
        intents,
        claimed: vec![None; blocks.len()],
        slots: BTreeMap::new(),
        results: Vec::with_capacity(ops.len()),
        view,
        blocks,
        page,
        ctx,
    };
    for (i, op) in ops.iter().enumerate() {
        b.run(i, op)?;
    }
    b.finish(base_bytes)
}

impl Builder<'_> {
    fn run(&mut self, i: usize, op: &BlockOp) -> Result<(), Rejection> {
        match op {
            BlockOp::Replace { target, markdown } => {
                let block = self.resolve(i, op, target)?;
                let unit = self.view.unit_of_block[block];
                self.claim(block, i)?;
                let (mut text, fragment) = self.prepare(markdown, i)?;
                let mut nodes = Self::nodes_of(&fragment);
                let group = self.is_group(block);
                // BID-6: the replaced block's id stays on the first block of the replacement
                let old = if group {
                    address::block_id_of(&self.blocks[block])
                } else {
                    self.unit_id(unit)
                };
                if let Some(old) = old.filter(|_| !self.view.placeholder) {
                    match nodes.first().and_then(address::block_id_of) {
                        Some(supplied) if supplied == old => {}
                        Some(supplied) => {
                            return Err(Rejection::invalid(
                                "block_id_mismatch",
                                format!(
                                    "operation {i}: the markdown carries ^{supplied} but the replaced block is ^{old}"
                                ),
                            )
                            .with("supplied", supplied)
                            .with("replaced", old));
                        }
                        None if group => set_block_id(&mut nodes[0], old),
                        None => {
                            (text, nodes) = self.with_id(text, &fragment, old);
                        }
                    }
                }
                self.results.push(serde_json::json!({
                    "block_id": nodes.first().and_then(address::block_id_of)
                }));
                if group {
                    self.slot(block).own = nodes;
                } else {
                    self.edits[unit].edit = Edit::Replace(text);
                    self.intents[unit].own = nodes;
                }
            }
            BlockOp::InsertBefore { target, markdown } => {
                let block = self.resolve(i, op, target)?;
                self.insert_at(i, block, Side::Before, markdown)?;
            }
            BlockOp::InsertAfter { target, markdown } => {
                let block = self.resolve(i, op, target)?;
                self.insert_at(i, block, Side::After, markdown)?;
            }
            BlockOp::Delete { target } => {
                let block = self.resolve(i, op, target)?;
                let unit = self.view.unit_of_block[block];
                self.claim(block, i)?;
                if self.is_group(block) {
                    self.slot(block).own.clear();
                } else if !self.view.placeholder {
                    self.edits[unit].edit = Edit::Delete;
                    self.intents[unit].own.clear();
                }
                self.results.push(serde_json::json!({ "block_id": null }));
            }
            BlockOp::Append { target, markdown } => {
                let gap = address::resolve_append(self.page, target.as_ref())
                    .map_err(|e| address_rejection(i, op, target.as_ref(), e))?;
                if gap == 0 {
                    self.insert(i, 0, Side::Before, markdown)?;
                } else {
                    let unit = self.view.unit_of_block[gap - 1];
                    self.insert(i, unit, Side::After, markdown)?;
                }
            }
            BlockOp::AssignId { target } => {
                let block = self.resolve(i, op, target)?;
                if self.view.placeholder {
                    return Err(address_rejection(
                        i,
                        op,
                        Some(target),
                        AddressError::NotFound,
                    ));
                }
                let unit = self.view.unit_of_block[block];
                self.claim(block, i)?;
                if let Some(existing) = address::block_id_of(&self.blocks[block]) {
                    self.results
                        .push(serde_json::json!({ "block_id": existing }));
                    return Ok(());
                }
                let id = self.fresh_id()?;
                if self.is_group(block) {
                    // the group's span is written again from its members, so the id is written
                    // in the form of the member's type
                    if let Some(node) = self.slot(block).own.first_mut() {
                        set_block_id(node, &id);
                    }
                    self.results.push(serde_json::json!({ "block_id": id }));
                    return Ok(());
                }
                let u = &self.view.units[unit];
                let kind = self.blocks[block].kind.as_str();
                let span = self.view.span(unit);
                let Some(bytes) = insert_block_id(span, &u.parts, kind, &id, self.view.eol) else {
                    return Err(Rejection::invalid(
                        "block_boundary",
                        format!("operation {i}: the block has no source to write an id on"),
                    ));
                };
                self.edits[unit].edit = Edit::Bytes(bytes);
                let own = &mut self.intents[unit].own;
                if let Some(node) = own.last_mut() {
                    set_block_id(node, &id);
                }
                self.results.push(serde_json::json!({ "block_id": id }));
            }
        }
        Ok(())
    }

    /// Assembles the result and checks it (R4, ENV-7).
    fn finish(mut self, base_bytes: &[u8]) -> Result<Applied, Rejection> {
        for (unit, slots) in std::mem::take(&mut self.slots) {
            let nodes: Vec<DocNode> = slots
                .into_iter()
                .flat_map(|s| s.before.into_iter().chain(s.own).chain(s.after))
                .collect();
            self.edits[unit].edit = if nodes.is_empty() {
                Edit::Delete
            } else {
                Edit::Replace(serialize_blocks(&nodes, self.ctx.namer))
            };
            self.intents[unit].own = nodes;
        }
        let intended = |intents: &[UnitIntent]| -> Vec<Sig> {
            let nodes: Vec<DocNode> = intents.iter().flat_map(|u| u.nodes().cloned()).collect();
            real_sigs(&nodes)
        };
        let want = intended(&self.intents);
        let verify = |bytes: &[u8]| -> Result<bool, Rejection> {
            let parsed = check_result(self.page, bytes, self.ctx.resolver)
                .map_err(ResultViolation::into_rejection)?;
            let found = parsed
                .doc
                .as_ref()
                .map(|d| real_sigs(d.children()))
                .unwrap_or_default();
            Ok(found == want)
        };
        let bytes = assemble(&self.view, &self.edits);
        // A result that does not read back as the intended blocks is refused;
        // untouched spans are never rewritten to make it fit.
        if bytes != base_bytes && !verify(&bytes)? {
            return Err(Rejection::invalid(
                "block_boundary",
                "the result does not read back as the intended blocks: the markdown fuses with a neighbouring block or splits into other blocks",
            )
            .with("expected_blocks", want.len()));
        }
        Ok(Applied {
            bytes,
            results: self.results,
            trash: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_is_lowercase_sha256_hex() {
        assert_eq!(
            revision_of(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn block_op_json_matches_agent_api() {
        let op: BlockOp = serde_json::from_str(
            r#"{"op":"replace","target":{"heading_path":["Plan","Week 2"],"index":0},"markdown":"x"}"#,
        )
        .unwrap();
        assert_eq!(
            op,
            BlockOp::Replace {
                target: Address::HeadingPath {
                    heading_path: vec!["Plan".into(), "Week 2".into()],
                    index: Some(0),
                    occurrence: None
                },
                markdown: "x".into()
            }
        );
        let id: Address = serde_json::from_str(r#"{"block_id":"ab12"}"#).unwrap();
        assert_eq!(
            id,
            Address::BlockId {
                block_id: "ab12".into()
            }
        );
    }

    // ----- apply_change -------------------------------------------------------------------

    use crate::envelope::parse_page;
    use crate::markdown::{NoNamer, NoResolver};

    fn page(bytes: &[u8]) -> Page {
        parse_page(bytes, &NoResolver, LIMITS)
    }

    fn run_with(
        bytes: &[u8],
        change: Change,
        ids: &dyn Fn() -> String,
    ) -> Result<Applied, Rejection> {
        let ctx = ApplyContext {
            resolver: &NoResolver,
            namer: &NoNamer,
            new_block_id: ids,
        };
        apply_change(bytes, &page(bytes), &change, &ctx)
    }

    fn run(bytes: &[u8], change: Change) -> Result<Applied, Rejection> {
        run_with(bytes, change, &|| "abcd1234".to_string())
    }

    fn ops(ops: Vec<BlockOp>) -> Change {
        Change::BlockOps { ops }
    }

    fn at(path: &[&str], index: Option<usize>) -> Address {
        Address::HeadingPath {
            heading_path: path.iter().map(std::string::ToString::to_string).collect(),
            index,
            occurrence: None,
        }
    }

    fn rejected(r: Result<Applied, Rejection>) -> Rejection {
        r.expect_err("the change should be rejected")
    }

    #[test]
    fn read_only_pages_refuse_every_change() {
        let broken = b"---\n: [\n---\nbody\n";
        for change in [
            ops(vec![BlockOp::Append {
                target: None,
                markdown: "x".into(),
            }]),
            Change::FrontmatterPatch {
                set: Map::from_iter([("a".to_string(), Value::from(1))]),
            },
            Change::Replace {
                bytes: b"new".to_vec(),
            },
            Change::Trash,
        ] {
            let r = rejected(run(broken, change));
            assert_eq!(r.code, RejectCode::ReadOnly);
            assert_eq!(r.reason(), Some("frontmatter_error"));
        }
        let huge = vec![b'x'; MAX_PAGE_BYTES + 1];
        let r = rejected(run(&huge, Change::Trash));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::ReadOnly, Some("over_limit"))
        );
    }

    #[test]
    fn over_long_markdown_is_over_limit_before_anything_else() {
        let big = "x".repeat(MAX_INPUT_BYTES + 1);
        let r = rejected(run(
            b"a\n",
            ops(vec![BlockOp::Append {
                target: Some(at(&["Nope"], None)),
                markdown: big,
            }]),
        ));
        assert_eq!(r.code, RejectCode::OverLimit);
        assert_eq!(r.reason(), Some("input_too_large"));
        assert_eq!(r.detail["argument"], "ops[0].markdown");
        assert_eq!(r.detail["limit_bytes"], MAX_INPUT_BYTES);
        assert_eq!(r.detail["actual_bytes"], MAX_INPUT_BYTES + 1);
    }

    #[test]
    fn a_result_over_the_page_limit_is_file_too_large() {
        // a body within LIM-2 can still make a file over LIM-1 (frontmatter counts)
        let base = format!(
            "---\nid: \"k\"\n---\n{}\n",
            "x".repeat(MAX_PAGE_BYTES - 100)
        );
        let r = rejected(run(
            base.as_bytes(),
            ops(vec![BlockOp::Append {
                target: None,
                markdown: "y".repeat(500),
            }]),
        ));
        assert_eq!(r.code, RejectCode::OverLimit);
        assert_eq!(r.reason(), Some("file_too_large"));
        assert_eq!(r.detail["limit_bytes"], MAX_PAGE_BYTES);
    }

    #[test]
    fn a_result_over_the_depth_or_node_limit_is_over_limit() {
        let deep = format!("{}x\n", "> ".repeat(70));
        let r = rejected(run(
            b"a\n",
            Change::Replace {
                bytes: deep.into_bytes(),
            },
        ));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::OverLimit, Some("depth_limit"))
        );
        let many = "a\n\n".repeat(100_001);
        let r = rejected(run(
            b"a\n",
            Change::Replace {
                bytes: many.into_bytes(),
            },
        ));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::OverLimit, Some("node_limit"))
        );
    }

    #[test]
    fn replace_writes_the_exact_bytes() {
        let bytes = b"\xEF\xBB\xBF---\r\nid: \"k\"\r\n---\r\n*  odd   style  \r\n".to_vec();
        let applied = run(
            b"old\n",
            Change::Replace {
                bytes: bytes.clone(),
            },
        )
        .unwrap();
        assert_eq!(applied.bytes, bytes);
        assert!(applied.results.is_empty() && !applied.trash);
        // create: empty base, same entry point
        let created = run(
            b"",
            Change::Replace {
                bytes: b"# T\n".to_vec(),
            },
        )
        .unwrap();
        assert_eq!(created.bytes, b"# T\n");
    }

    #[test]
    fn replace_that_would_not_open_is_invalid() {
        let r = rejected(run(
            b"a\n",
            Change::Replace {
                bytes: b"---\n: [\n---\n".to_vec(),
            },
        ));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::Invalid, Some("frontmatter_error"))
        );
        let r = rejected(run(
            b"a\n",
            Change::Replace {
                bytes: b"ok \xFF".to_vec(),
            },
        ));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::Invalid, Some("bad_utf8"))
        );
        let big = vec![b'x'; MAX_INPUT_BYTES + 1];
        let r = rejected(run(b"a\n", Change::Replace { bytes: big }));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::OverLimit, Some("input_too_large"))
        );
    }

    #[test]
    fn frontmatter_patch_edits_in_place() {
        let base = b"---\nid: \"k\"\nStatus: Applied # keep\n---\n# T\n";
        let set = Map::from_iter([("Status".to_string(), Value::from("Interview"))]);
        let applied = run(base, Change::FrontmatterPatch { set }).unwrap();
        assert_eq!(
            applied.bytes,
            b"---\nid: \"k\"\nStatus: Interview # keep\n---\n# T\n"
        );
        let remove = Map::from_iter([("Status".to_string(), Value::Null)]);
        let applied = run(base, Change::FrontmatterPatch { set: remove }).unwrap();
        assert_eq!(applied.bytes, b"---\nid: \"k\"\n---\n# T\n");
    }

    #[test]
    fn trash_carries_no_new_bytes() {
        let applied = run(b"a\n", Change::Trash).unwrap();
        assert!(applied.trash);
        assert_eq!(applied.bytes, b"a\n");
    }

    #[test]
    fn restore_is_not_applied_here() {
        let r = rejected(run(
            b"a\n",
            Change::Restore {
                revision: "x".into(),
            },
        ));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::Invalid, Some("restore_not_applicable"))
        );
    }

    #[test]
    fn an_address_that_names_no_block_is_block_not_found() {
        let r = rejected(run(
            b"# A\n\nbody\n",
            ops(vec![BlockOp::Delete {
                target: at(&["A"], Some(5)),
            }]),
        ));
        assert_eq!(r.code, RejectCode::Address);
        assert_eq!(r.reason(), Some("block_not_found"));
        assert_eq!(r.detail["op"], "delete");
        assert_eq!(r.detail["address"]["heading_path"][0], "A");
        let r = rejected(run(
            b"a ^x1\n",
            ops(vec![BlockOp::AssignId {
                target: Address::BlockId {
                    block_id: "zz".into(),
                },
            }]),
        ));
        assert_eq!(r.reason(), Some("block_not_found"));
    }

    #[test]
    fn an_ambiguous_address_lists_its_candidates() {
        let base = b"# Log\n\n## Day\n\nfirst\n\n## Day\n\nsecond\n";
        let r = rejected(run(
            base,
            ops(vec![BlockOp::Delete {
                target: at(&["Log", "Day"], Some(0)),
            }]),
        ));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::Address, Some("ambiguous"))
        );
        assert_eq!(
            r.detail["candidates"],
            serde_json::json!([
                {"occurrence": 0, "block_index": 2},
                {"occurrence": 1, "block_index": 4}
            ])
        );
        // with an occurrence it applies, against the base
        let ok = run(
            base,
            ops(vec![BlockOp::Replace {
                target: Address::HeadingPath {
                    heading_path: vec!["Log".into(), "Day".into()],
                    index: Some(0),
                    occurrence: Some(1),
                },
                markdown: "SECOND".into(),
            }]),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(ok.bytes).unwrap(),
            "# Log\n\n## Day\n\nfirst\n\n## Day\n\nSECOND\n"
        );
        // two blocks with one id: ambiguous by block_index
        let r = rejected(run(
            b"a ^d\n\nb ^d\n",
            ops(vec![BlockOp::Delete {
                target: Address::BlockId {
                    block_id: "d".into(),
                },
            }]),
        ));
        assert_eq!(r.reason(), Some("ambiguous"));
        assert_eq!(r.detail["candidates"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_replace_that_carries_its_edited_definition_does_not_restore_the_old_one() {
        let replace = |bytes: &[u8], markdown: &str| {
            let applied = run(
                bytes,
                ops(vec![BlockOp::Replace {
                    target: Address::HeadingPath {
                        heading_path: Vec::new(),
                        index: Some(0),
                        occurrence: None,
                    },
                    markdown: markdown.into(),
                }]),
            )
            .unwrap();
            String::from_utf8(applied.bytes).unwrap()
        };
        // WB-7: the old run occurs in the replacement, so it is not appended again.
        assert_eq!(
            replace(
                b"[^1]: a alpha\n\n- [ ] one\n- [ ] two\n",
                "[^1]: a alpha ~p\n\n- [ ] one\n- [ ] two"
            ),
            "[^1]: a alpha ~p\n\n- [ ] one\n- [ ] two\n"
        );
        // Same label with changed source is not the same run: both stay.
        let out = replace(
            b"[ref]: https://x.example\n\nPara\n",
            "[ref]: https://y.example\n\nPara",
        );
        assert!(
            out.contains("[ref]: https://x.example") && out.contains("[ref]: https://y.example"),
            "{out}"
        );
    }

    #[test]
    fn all_targets_resolve_against_the_base() {
        // the first operation's insertion does not shift the second one's index
        let applied = run(
            b"a\n\nb\n\nc\n",
            ops(vec![
                BlockOp::InsertBefore {
                    target: at(&[], Some(0)),
                    markdown: "new".into(),
                },
                BlockOp::Replace {
                    target: at(&[], Some(1)),
                    markdown: "B".into(),
                },
            ]),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(applied.bytes).unwrap(),
            "new\n\na\n\nB\n\nc\n"
        );
    }

    #[test]
    fn assign_id_draws_again_when_the_candidate_is_taken() {
        let n = std::cell::Cell::new(0);
        let ids = || {
            n.set(n.get() + 1);
            match n.get() {
                1 => "taken".to_string(),
                _ => "fresh123".to_string(),
            }
        };
        let applied = run_with(
            b"a ^taken\n\nb\n",
            ops(vec![BlockOp::AssignId {
                target: at(&[], Some(1)),
            }]),
            &ids,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(applied.bytes).unwrap(),
            "a ^taken\n\nb ^fresh123\n"
        );
        assert_eq!(applied.results[0]["block_id"], "fresh123");
    }

    #[test]
    fn a_generator_that_never_finds_a_free_id_is_internal() {
        let r = rejected(run_with(
            b"a\n",
            ops(vec![BlockOp::AssignId {
                target: at(&[], Some(0)),
            }]),
            &|| "not an id!".to_string(),
        ));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::Internal, Some("id_generation"))
        );
    }

    #[test]
    fn operations_that_name_one_block_twice_overlap_but_inserts_may_share() {
        let r = rejected(run(
            b"a\n",
            ops(vec![
                BlockOp::AssignId {
                    target: at(&[], Some(0)),
                },
                BlockOp::Delete {
                    target: at(&[], Some(0)),
                },
            ]),
        ));
        assert_eq!(
            (r.code, r.reason()),
            (RejectCode::Invalid, Some("overlapping_ops"))
        );
        let r = rejected(run(
            b"a\n",
            ops(vec![BlockOp::Append {
                target: None,
                markdown: "  \n".into(),
            }]),
        ));
        assert_eq!(r.reason(), Some("empty_markdown"));
    }

    #[test]
    fn check_result_counts_duplicate_ids_against_the_base() {
        let base = page(b"a ^d\n\nb ^d\n");
        assert!(check_result(&base, b"a ^d\n\nb ^d\n\nc\n", &NoResolver).is_ok());
        let clean = page(b"a ^x\n");
        assert_eq!(
            check_result(&clean, b"a ^x\n\nb ^x\n", &NoResolver).unwrap_err(),
            ResultViolation::DuplicateBlockId("x".into())
        );
        let v = check_result(&clean, &vec![b'x'; MAX_PAGE_BYTES + 1], &NoResolver).unwrap_err();
        assert_eq!(v.check(), "file_too_large");
        let rej = v.into_rejection();
        assert_eq!(
            (rej.code, rej.reason()),
            (RejectCode::OverLimit, Some("file_too_large"))
        );
    }

    #[test]
    fn rejections_become_outcomes_with_detail() {
        let out = Rejection::invalid("block_boundary", "msg")
            .with("k", 1)
            .into_outcome("P.md");
        assert_eq!(out.outcome, Outcome::Rejected);
        assert_eq!(out.code, Some(RejectCode::Invalid));
        assert_eq!(out.detail.unwrap()["reason"], "block_boundary");
    }

    #[test]
    fn daily_note_and_journal_files_follow_day_rules() {
        assert_eq!(
            daily_note_bytes("Zp1-8fKq_w3Lm0Rt"),
            b"---\nid: \"Zp1-8fKq_w3Lm0Rt\"\n---\n".to_vec()
        );
        assert_eq!(
            journal_bytes("Qk3_x9Lm-0aBcD2e", false),
            b"---\nkind: journal\nid: \"Qk3_x9Lm-0aBcD2e\"\n---\n".to_vec()
        );
        assert_eq!(
            journal_bytes("Qk3_x9Lm-0aBcD2e", true),
            b"---\ntitle: Journal\nkind: journal\nid: \"Qk3_x9Lm-0aBcD2e\"\n---\n".to_vec()
        );
        // both read back as pages with the id and no read-only reason
        let p = page(&daily_note_bytes("x1"));
        assert!(p.read_only.is_none());
        assert_eq!(p.frontmatter.unwrap()["id"], "x1");
    }

    #[test]
    fn ensure_id_follows_id_4() {
        assert_eq!(
            ensure_id(
                b"---\n# note\ntitle: A # keep\n---\nbody\n",
                "Qk3_x9Lm-0aBcD2e"
            ),
            b"---\n# note\ntitle: A # keep\nid: \"Qk3_x9Lm-0aBcD2e\"\n---\nbody\n".to_vec()
        );
        assert_eq!(
            ensure_id(b"\xEF\xBB\xBF# T\r\n", "x1"),
            b"\xEF\xBB\xBF---\r\nid: \"x1\"\r\n---\r\n# T\r\n".to_vec()
        );
        assert_eq!(ensure_id(b"", "x1"), b"---\nid: \"x1\"\n---\n".to_vec());
        // a page with unreadable frontmatter is left alone
        let broken = b"---\n: [\n---\nb\n";
        assert_eq!(ensure_id(broken, "x1"), broken.to_vec());
    }
}
