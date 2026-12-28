//! `PageSession`: the host half of the editor's write protocol for one open page.
//! See `spec/FFI.md` and the state table in `spec/EDIT-PROTOCOL.md`.
//!
//! The session keeps the acknowledged state of the page: the revision the editor's baseline stands
//! for, the tree and one id per top-level block (`core::edit_session::SessionState`), and the exact
//! bytes of that revision, so it never depends on `read_revision`. A `write` becomes a tree
//! (`apply_write`), then bytes (`write_back` over the base bytes), then `Vault::write` with
//! `Change::Replace`, writer `app`, against the session's revision. A merged result is acknowledged
//! at the retained incoming revision and followed by a patch to the file's revision.
//!
//! Threading: every method takes the session mutex first, so calls on one session are serialised
//! (`EP-RS-WR-01`). The vault mutex is taken inside a call and only around vault work: the page
//! reads, `write_back` (it needs the vault index for its resolver) and `Vault::write`, which may
//! wait up to 10 s for the vault lock. `diff_docs` and the JSON building run without it.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use basa_core::edit_session::{
    EditError, PatchOp, SessionState, WriteMessage, apply_write, diff_docs,
};
use basa_core::envelope::{self, LIMITS};
use basa_core::frontmatter_patch::patch_frontmatter;
use basa_core::load::{IndexResolver, Loaded};
use basa_core::markdown::writeback::{WriteBackError, write_back, write_back_with_readback};
use basa_core::markdown::{Namer, Resolver};
use basa_core::model::DocNode;
use basa_core::ops::{
    Change, Outcome, Revision, Snapshot, WriteOutcome, WriteRequest, revision_of,
};
use basa_core::vault_paths;
use basa_vault::read::read_file;
use basa_vault::session::{PageRead, PageRef, Vault, VaultError as CoreError};
use serde_json::{Map, Value, json};

use crate::{FfiChangeOrigin, FfiKeptAside, Shared, VaultError, convert, lock};

/// The writer name of every write the app makes (decision F).
const WRITER: &str = "app";

/// How the app's writes name what the editor holds by id. A page link is written as a text that the reader resolves, from
/// this page's folder, back to the same page (FORMAT LINK-3): the editor keeps only the id and a label, and the label is
/// the text it showed (an alias, a stale title, or what a command named the page), which need not resolve to the page.
struct PageNamer<'a> {
    dir: &'a str,
    index: &'a Loaded,
    resolver: &'a IndexResolver<'a>,
}

impl Namer for PageNamer<'_> {
    fn file_path(&self, id: &str) -> Option<String> {
        Some(vault_paths::relative_path(self.dir, id))
    }

    fn link_target(&self, id: &str) -> Option<String> {
        let meta = self.index.state.pages.get(id)?;
        let path = meta.path.strip_suffix(".md").unwrap_or(&meta.path);
        let stem = path.rsplit('/').next().unwrap_or(path);
        // the title when it reaches the page, then the file name, then the vault path, which is unique
        [meta.display_title(), stem, path]
            .into_iter()
            .filter(|text| !text.is_empty())
            .find(|text| self.resolver.resolve_page(text).as_deref() == Some(id))
            .map(str::to_owned)
    }
}

/// One counter for every load in the process, so that no load has a generation an earlier load had
/// (CP-1). The editor takes the number from `loadPage`; it no longer counts loads itself.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// The patch of an external change that was handed out and not answered yet (`EP-RS-22`): the
/// state the session takes when the editor reports that it applied the patch.
struct Pending {
    to: Revision,
    doc: DocNode,
    readback: Option<DocNode>,
    ids: Vec<String>,
    /// The bytes of `to`.
    bytes: Vec<u8>,
}

/// A conflict the vault reported for this page's write (`EP-RS-11`).
struct Conflict {
    /// The file name of the conflict copy.
    copy: String,
    #[allow(dead_code)]
    request_id: String,
    /// The file's revision when the vault refused the write.
    #[allow(dead_code)]
    current_revision: Option<Revision>,
    /// The copy holds the editor's whole current document (`refresh_conflict_copy` ran).
    #[allow(dead_code)]
    copy_current: bool,
}

/// What a loaded session knows. Present from `load` on.
struct Session {
    state: SessionState,
    /// The file's tree, when it differs from the editor's without changing block positions.
    readback: Option<DocNode>,
    /// The exact bytes of `state.revision`.
    base_bytes: Vec<u8>,
    /// The page's vault-relative path at the last time the index named it.
    path: String,
    /// Counter of the ids this session minted for patches (`h<generation>-<n>`).
    next_hid: u32,
    pending: Option<Pending>,
    conflict: Option<Conflict>,
    /// The code of the page's read-only reason (LIM-6); the session refuses writes.
    read_only: Option<String>,
    conflict_copies: Vec<String>,
    /// The state-folder path of the document this session kept aside, while it has one.
    kept_aside: Option<String>,
    /// The tree in that document.
    kept_doc: Option<DocNode>,
}

/// One open page. `Send + Sync`; every method may block on the vault lock, so the Swift adapter
/// calls them off the main actor.
#[derive(uniffi::Object)]
pub struct PageSession {
    shared: Arc<Shared>,
    page_id: String,
    /// `None` until `load`.
    state: Mutex<Option<Session>>,
}

/// `VaultHandle::open_page`: a session bound to `page_id`; `PageNotFound` when the index has no
/// such page.
pub(crate) fn open_page(
    shared: &Arc<Shared>,
    page_id: String,
) -> Result<Arc<PageSession>, VaultError> {
    if !lock(&shared.vault)
        .index()
        .state
        .pages
        .contains_key(&page_id)
    {
        return Err(VaultError::PageNotFound { page_id });
    }
    Ok(Arc::new(PageSession {
        shared: Arc::clone(shared),
        page_id,
        state: Mutex::new(None),
    }))
}

// ---------------------------------------------------------------- failure points (tests only)

/// Steps the tests make fail or interleave, as the vault's write path does for its own steps. In a
/// normal build every function is a no-op.
#[cfg(test)]
pub(crate) mod faults {
    use std::cell::{Cell, RefCell};
    use std::io;

    thread_local! {
        pub static RETAIN: Cell<bool> = const { Cell::new(false) };
        pub static READ_MERGED: Cell<bool> = const { Cell::new(false) };
        pub static BEFORE_KEEP_MINE_WRITE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    pub fn retain() -> io::Result<()> {
        if RETAIN.with(Cell::get) {
            return Err(io::Error::other("injected failure: retain"));
        }
        Ok(())
    }

    pub fn read_merged_fails() -> bool {
        READ_MERGED.with(Cell::get)
    }

    pub fn before_keep_mine_write() {
        if let Some(hook) = BEFORE_KEEP_MINE_WRITE.with(|hook| hook.borrow_mut().take()) {
            hook();
        }
    }
}

#[cfg(not(test))]
mod faults {
    use std::io;

    #[inline(always)]
    pub fn retain() -> io::Result<()> {
        Ok(())
    }

    #[inline(always)]
    pub fn read_merged_fails() -> bool {
        false
    }

    #[inline(always)]
    pub fn before_keep_mine_write() {}
}

// ---------------------------------------------------------------- JSON and small helpers

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The file a folder-only page gets when it is first written: the folder's path and `.md`.
pub(crate) fn folder_page_file(folder: &str) -> String {
    format!("{folder}.md")
}

fn block_ids(generation: u32, count: usize) -> Vec<String> {
    (0..count).map(|i| format!("b{generation}-{i}")).collect()
}

fn empty_doc() -> DocNode {
    DocNode::new("doc").with_content(vec![DocNode::new("paragraph")])
}

fn internal(message: impl Into<String>) -> VaultError {
    VaultError::Internal {
        message: message.into(),
    }
}

fn refused(message: impl Into<String>) -> VaultError {
    VaultError::WriteRefused {
        message: message.into(),
    }
}

/// An `ack` with `ok: false` and outcome `rejected`.
fn rejected(request_id: &str, code: &str, error: impl Into<String>) -> Value {
    json!({
        "type": "ack",
        "requestId": request_id,
        "ok": false,
        "outcome": "rejected",
        "code": code,
        "error": error.into(),
    })
}

/// A refusal by the session before the vault: code `invalid` with a `reason` (`EP-RS-13`), carried
/// in the error text as `reason: message`.
fn invalid(request_id: &str, reason: &str, message: impl std::fmt::Display) -> Value {
    rejected(request_id, "invalid", format!("{reason}: {message}"))
}

fn accepted(request_id: &str, outcome: &str, revision: &str) -> Value {
    json!({
        "type": "ack",
        "requestId": request_id,
        "ok": true,
        "outcome": outcome,
        "revision": revision,
    })
}

fn edit_error_ack(request_id: &str, error: EditError) -> Value {
    match error {
        EditError::BaseMismatch { .. } => invalid(request_id, "base_mismatch", error),
        EditError::UnknownBlock { .. } => invalid(request_id, "unknown_block", error),
        EditError::BadOrder { .. } => {
            rejected(request_id, "bad_order", format!("bad_order: {error}"))
        }
        EditError::DuplicateId { .. } => invalid(request_id, "duplicate_id", error),
        EditError::InvalidDoc { .. } => invalid(request_id, "invalid_doc", error),
        EditError::Internal { .. } => rejected(request_id, "internal", error.to_string()),
    }
}

fn reload(reason: &str) -> Value {
    json!({ "type": "reload", "reason": reason })
}

/// The complete new document attributes when they differ from the old ones (R2); an absent object
/// and an empty one are the same.
fn doc_attrs_change(old: &DocNode, new: &DocNode) -> Option<Value> {
    let old = old.attrs.clone().unwrap_or_default();
    let new = new.attrs.clone().unwrap_or_default();
    (old != new).then(|| Value::Object(new))
}

fn read_only_code(read: &PageRead) -> Option<String> {
    read.read_only.map(|reason| convert::read_only(reason).code)
}

fn io_message(error: &io::Error) -> String {
    error.to_string()
}

/// The conflict copy name of an argument: Swift may pass a vault-relative path.
fn copy_name(copy: &str) -> &str {
    vault_paths::basename(copy)
}

// ---------------------------------------------------------------- documents kept aside

/// The folder of the vault's state folder (outside the vault, never synced) that holds the
/// documents of refused writes, one folder per page and one file per session, named by the time
/// it was first written in milliseconds.
const KEPT_ASIDE: &str = "kept-aside";

/// The newest document kept aside for `page_id`: its state-folder path and when it was written.
fn newest_kept_aside(state_dir: &std::path::Path, page_id: &str) -> Option<(String, i64)> {
    std::fs::read_dir(state_dir.join(KEPT_ASIDE).join(page_id))
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let saved_at = name.strip_suffix(".json")?.parse::<i64>().ok()?;
            Some((format!("{KEPT_ASIDE}/{page_id}/{name}"), saved_at))
        })
        .max_by_key(|(_, saved_at)| *saved_at)
}

/// The newest kept-aside document with the bytes on disk and their content revision, all read together.
fn newest_kept_aside_with_digest(
    state_dir: &std::path::Path,
    page_id: &str,
) -> Option<(String, i64, Vec<u8>, String)> {
    let (name, saved_at) = newest_kept_aside(state_dir, page_id)?;
    let bytes = std::fs::read(state_dir.join(&name)).ok()?;
    let digest = revision_of(&bytes);
    Some((name, saved_at, bytes, digest))
}

// ---------------------------------------------------------------- the write path

/// What `submit` found out under the vault lock. A value that lives for one call.
#[allow(clippy::large_enum_variant)]
enum Submitted {
    /// The session refused the write before the vault was called.
    Refused(Value),
    Written {
        outcome: WriteOutcome,
        readback: DocNode,
        incoming: Vec<u8>,
        after: After,
    },
}

/// What the session needs read from the vault right after the outcome.
#[allow(clippy::large_enum_variant)]
enum After {
    Nothing,
    /// The stored bytes of the new revision (`None` when the base store lost them).
    Applied(Option<Vec<u8>>),
    /// The incoming version retained, and the merged file read, when the retain worked.
    Merged {
        retained: io::Result<Revision>,
        read: Option<PageRead>,
    },
}

impl PageSession {
    /// Reads the page: the core's tree unchanged, the bytes, the revision.
    fn read(&self) -> Result<PageRead, VaultError> {
        let mut vault = lock(&self.shared.vault);
        // a page is never loaded while a batch that a killed process left committed is half applied
        self.shared.settle_batches(&mut vault)?;
        if vault.index().folder_only.contains(&self.page_id) {
            return self.read_absent_file(&vault);
        }
        vault
            .read_page(&PageRef::Id(self.page_id.clone()))
            .map_err(|error| convert::page_error(error, &self.page_id))
    }

    /// A folder-only page opens as the empty page its file would be: the revision of zero
    /// bytes, the file's own path, no read-only reason. The first write creates that file.
    fn read_absent_file(&self, vault: &Vault) -> Result<PageRead, VaultError> {
        let index = vault.index();
        let meta =
            index
                .state
                .pages
                .get(&self.page_id)
                .ok_or_else(|| VaultError::PageNotFound {
                    page_id: self.page_id.clone(),
                })?;
        let path = folder_page_file(&meta.path);
        let resolver = IndexResolver::new(index, dir_of(&path));
        Ok(PageRead {
            id: self.page_id.clone(),
            title: meta.display_title().to_owned(),
            revision: revision_of(&[]),
            bytes: Vec::new(),
            page: envelope::parse_page(&[], &resolver, LIMITS),
            read_only: None,
            conflict_copies: Vec::new(),
            path,
        })
    }

    /// The session that stands for `read`, under a new generation, and its `loadPage` JSON.
    fn start(&self, read: PageRead) -> Result<(Session, Value), VaultError> {
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        // The over-limit shape (ENV-9) has no tree: the editor gets one empty paragraph and the
        // page is read-only.
        let doc = read.doc().cloned().unwrap_or_else(empty_doc);
        let read_only = read_only_code(&read);
        let doc_json = serde_json::to_value(&doc)
            .map_err(|error| internal(format!("cannot serialize the block tree: {error}")))?;
        let mut message = Map::new();
        message.insert("type".into(), json!("loadPage"));
        message.insert("pageId".into(), json!(self.page_id));
        message.insert("revision".into(), json!(read.revision));
        message.insert("doc".into(), doc_json);
        message.insert("readOnly".into(), json!(read_only.is_some()));
        if let Some(reason) = &read_only {
            message.insert("readOnlyReason".into(), json!(reason));
        }
        message.insert("conflictCopies".into(), json!(read.conflict_copies));
        message.insert("generation".into(), json!(generation));
        let ids = block_ids(generation, doc.children().len());
        let session = Session {
            state: SessionState {
                revision: read.revision,
                doc,
                ids,
                generation,
            },
            readback: None,
            base_bytes: read.bytes,
            path: read.path,
            next_hid: 0,
            pending: None,
            conflict: None,
            conflict_copies: read.conflict_copies,
            read_only,
            kept_aside: None,
            kept_doc: None,
        };
        Ok((session, Value::Object(message)))
    }

    /// Keeps `doc`, the whole tree of a write the page refused, in the state folder with the
    /// bytes and revision it was built on, and reads the file back. `Ok` only when the file on
    /// disk holds exactly that record: the reader may then leave the page without losing it.
    /// The vault lock guards the kept-aside folder against another session writing or replacing a
    /// draft while restore or discard selects it.
    fn keep_aside(&self, session: &mut Session, doc: &DocNode) -> io::Result<FfiKeptAside> {
        let vault = lock(&self.shared.vault);
        let state_dir = vault.state_dir().to_path_buf();
        let saved_at = convert::now_ms() as i64;
        let base = std::str::from_utf8(&session.base_bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let record = json!({
            "pageId": self.page_id,
            "path": session.path,
            "baseRevision": session.state.revision,
            "base": base,
            "doc": doc,
            "savedAt": saved_at,
        });
        let bytes = serde_json::to_vec(&record).map_err(io::Error::other)?;
        let path = session
            .kept_aside
            .get_or_insert_with(|| format!("{KEPT_ASIDE}/{}/{saved_at}.json", self.page_id))
            .clone();
        let kept_at = path
            .rsplit('/')
            .next()
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(|stem| stem.parse::<i64>().ok())
            .unwrap_or(saved_at);
        basa_vault::ops::write_atomic(&state_dir, &path, &bytes)?;
        let stored = std::fs::read(state_dir.join(&path))?;
        if stored != bytes {
            return Err(io::Error::other(
                "the kept-aside document did not read back",
            ));
        }
        Ok(FfiKeptAside {
            saved_at: kept_at,
            digest: revision_of(&stored),
        })
    }

    /// The write after a refused one saved the page: the document this session kept aside is in
    /// the file now.
    fn drop_own_kept_aside(&self, session: &mut Session) {
        session.kept_doc = None;
        if let Some(path) = session.kept_aside.take() {
            let state_dir = lock(&self.shared.vault).state_dir().to_path_buf();
            if let Err(error) = std::fs::remove_file(state_dir.join(&path)) {
                eprintln!("basa: cannot remove the kept-aside document {path}: {error}");
            }
        }
    }

    /// Marks a refusal ack with `keptAside: true` when the write's tree was kept aside, and with
    /// `keptAsideUpdated` whether that tree differs from what this session had kept before. A
    /// leave is complete only once a write of the editor's current state comes back not updated:
    /// a write already in flight when the leave began misses what was typed after it.
    fn refuse_kept_aside(&self, session: &mut Session, doc: &DocNode, ack: &mut Value) {
        match self.keep_aside(session, doc) {
            Ok(kept) => {
                let updated = session.kept_doc.as_ref() != Some(doc);
                session.kept_doc = Some(doc.clone());
                if let Some(object) = ack.as_object_mut() {
                    object.insert("keptAside".into(), json!(true));
                    object.insert("keptAsideUpdated".into(), json!(updated));
                    object.insert("keptAsideAt".into(), json!(kept.saved_at));
                    object.insert("keptAsideDigest".into(), json!(kept.digest));
                }
            }
            Err(error) => eprintln!("basa: cannot keep the refused document aside: {error}"),
        }
    }

    /// Builds the incoming bytes of `new_doc` over the session's base and submits them. The vault
    /// mutex is held for the whole call: `write_back` needs the vault's index for its resolver,
    /// and the vault call, the retain and the follow-up read must see one state.
    fn submit(&self, session: &Session, new_doc: &DocNode) -> Submitted {
        let mut vault = lock(&self.shared.vault);
        // A folder-only page has no file: this write creates it beside the folder, with the page's
        // id and its key, if it has one, so that the index finds the same page and the same place.
        let creates = vault.index().folder_only.contains(&self.page_id);
        let (path, order_key) = match vault.index().state.pages.get(&self.page_id) {
            Some(meta) if creates => (folder_page_file(&meta.path), meta.order_key.clone()),
            Some(meta) => (meta.path.clone(), None),
            None => (session.path.clone(), None),
        };
        let (mut incoming, readback) = {
            let resolver = IndexResolver::new(vault.index(), dir_of(&path));
            let base_page = envelope::parse_page(&session.base_bytes, &resolver, LIMITS);
            match write_back_with_readback(
                &session.base_bytes,
                &base_page,
                new_doc,
                &PageNamer {
                    dir: dir_of(&path),
                    index: vault.index(),
                    resolver: &resolver,
                },
                &resolver,
            ) {
                Ok(written) => written,
                Err(WriteBackError::BlockSequence) => {
                    return Submitted::Refused(invalid(
                        "",
                        "block_sequence",
                        "the page would not read back as the document",
                    ));
                }
                Err(WriteBackError::Unreadable) => {
                    return Submitted::Refused(rejected(
                        "",
                        "read_only",
                        "unreadable: the page has no tree to edit",
                    ));
                }
            }
        };
        if creates {
            let mut set = Map::new();
            set.insert("id".into(), json!(self.page_id));
            if let Some(key) = order_key {
                set.insert("order".into(), json!(key));
            }
            incoming = patch_frontmatter(&incoming, &set).bytes;
        }
        let outcome = vault.write(WriteRequest {
            path,
            // Creation is a write with no base; the vault refuses it when the file exists.
            base: (!creates).then(|| session.state.revision.clone()),
            change: Change::Replace {
                bytes: incoming.clone(),
            },
            writer: WRITER.into(),
            resolves: Vec::new(),
            snapshot: Snapshot::IfDue,
            on_conflict: basa_core::ops::OnConflict::default(),
            tag: None,
            conflict_name: None,
        });
        let after = match (outcome.outcome, &outcome.revision) {
            (Outcome::Applied, Some(revision)) => After::Applied(vault.read_revision(revision)),
            (Outcome::Merged, _) => {
                let retained = faults::retain().and_then(|()| vault.retain(&incoming));
                let read = (retained.is_ok() && !faults::read_merged_fails())
                    .then(|| vault.read_page(&PageRef::Id(self.page_id.clone())).ok())
                    .flatten();
                After::Merged { retained, read }
            }
            _ => After::Nothing,
        };
        if matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) && !outcome.noop {
            self.shared.publish(
                &vault,
                vec![self.page_id.clone()],
                Vec::new(),
                Vec::new(),
                FfiChangeOrigin::Coordinated,
            );
        }
        Submitted::Written {
            outcome,
            incoming,
            readback,
            after,
        }
    }

    /// The `patch` JSON that takes the session's state to `read`'s, which becomes pending; or the
    /// reason a patch cannot express the change (`EP-RS-22`, `EP-RS-25`).
    fn build_patch(&self, session: &mut Session, read: PageRead) -> Result<Value, &'static str> {
        if read_only_code(&read) != session.read_only {
            return Err("read_only_changed");
        }
        let Some(new_doc) = read.page.doc else {
            return Err("unreadable");
        };
        let file_doc = session.readback.as_ref().unwrap_or(&session.state.doc);
        let (ops, ids): (Vec<PatchOp>, Vec<String>) = if read.revision == session.state.revision {
            // The merged file is the incoming version: nothing differs, the patch only releases the
            // editor's gate (`EP-RS-08`).
            (Vec::new(), session.state.ids.clone())
        } else {
            let generation = session.state.generation;
            let mut next = session.next_hid;
            let mut mint = || {
                let id = format!("h{generation}-{next}");
                next += 1;
                id
            };
            let diffed = diff_docs(file_doc, &session.state.ids, &new_doc, &mut mint);
            session.next_hid = next;
            diffed.map_err(|_| "diff_failed")?
        };
        let mut patch = Map::new();
        patch.insert("type".into(), json!("patch"));
        patch.insert("pageId".into(), json!(self.page_id));
        patch.insert("fromRevision".into(), json!(session.state.revision));
        patch.insert("toRevision".into(), json!(read.revision));
        patch.insert(
            "ops".into(),
            serde_json::to_value(&ops).map_err(|_| "diff_failed")?,
        );
        let attrs = doc_attrs_change(file_doc, &new_doc);
        let live_doc = session.readback.as_ref().and_then(|old_file| {
            keep_editor_anchors(
                &session.state,
                old_file,
                &new_doc,
                &ops,
                &ids,
                attrs.is_some(),
            )
        });
        let (doc, readback) = match live_doc {
            Some(doc) => (doc, Some(new_doc)),
            None => (new_doc, None),
        };
        if let Some(attrs) = attrs {
            patch.insert("docAttrs".into(), attrs);
        }
        session.path = read.path;
        session.pending = Some(Pending {
            to: read.revision,
            doc,
            readback,
            ids,
            bytes: read.bytes,
        });
        Ok(Value::Object(patch))
    }

    /// The session takes the pending patch's state: the editor applied it.
    fn commit_pending(session: &mut Session) {
        if let Some(pending) = session.pending.take() {
            session.state.revision = pending.to;
            session.state.doc = pending.doc;
            session.readback = pending.readback;
            session.state.ids = pending.ids;
            session.base_bytes = pending.bytes;
        }
    }

    fn handle_write(&self, slot: &mut Option<Session>, write_json: &str) -> Vec<Value> {
        let value: Value = match serde_json::from_str(write_json) {
            Ok(value) => value,
            Err(error) => return vec![invalid("", "bad_message", error)],
        };
        let request_id = value
            .get("requestId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let write: WriteMessage = match serde_json::from_value(value) {
            Ok(write) => write,
            Err(error) => return vec![invalid(&request_id, "bad_message", error)],
        };
        let Some(session) = slot.as_mut() else {
            return vec![invalid(&request_id, "not_loaded", "the page is not loaded")];
        };
        if write.page_id != self.page_id {
            return vec![invalid(
                &request_id,
                "wrong_page",
                format!("this session is for page {}", self.page_id),
            )];
        }
        if session.conflict.is_some() {
            return vec![invalid(
                &request_id,
                "conflicted",
                "the page is in conflict; resolve it first",
            )];
        }
        if let Some(reason) = &session.read_only {
            return vec![rejected(
                &request_id,
                "read_only",
                format!("the page is read-only ({reason})"),
            )];
        }
        if write.base_revision != session.state.revision {
            let confirms_pending = session
                .pending
                .as_ref()
                .is_some_and(|pending| pending.to == write.base_revision);
            if !confirms_pending {
                return vec![invalid(
                    &request_id,
                    "base_mismatch",
                    format!(
                        "write is built on revision {}, the session is at {}",
                        write.base_revision, session.state.revision
                    ),
                )];
            }
            // The write overtook the reply of the patch: it confirms it (CP-7).
            Self::commit_pending(session);
        }
        let (new_doc, new_ids) = match apply_write(&session.state, &write) {
            Ok(built) => built,
            Err(error) => return vec![edit_error_ack(&request_id, error)],
        };
        let (outcome, incoming, readback, after) = match self.submit(session, &new_doc) {
            Submitted::Refused(mut ack) => {
                if let Some(object) = ack.as_object_mut() {
                    object.insert("requestId".into(), json!(request_id));
                }
                self.refuse_kept_aside(session, &new_doc, &mut ack);
                return vec![ack];
            }
            Submitted::Written {
                outcome,
                readback,
                incoming,
                after,
            } => (outcome, incoming, readback, after),
        };
        // The vault was called: a patch still pending is superseded.
        session.pending = None;
        // The guard ignores trailing blank blocks and the empty-page placeholder. In those cases
        // the parsed blocks may not correspond one-to-one with the editor's block IDs.
        let readback =
            (readback.children().len() == new_ids.len() && readback != new_doc).then_some(readback);
        match outcome.outcome {
            Outcome::Applied => {
                let Some(revision) = outcome.revision.clone() else {
                    return vec![rejected(
                        &request_id,
                        "internal",
                        "the workspace applied the write without a revision",
                    )];
                };
                let stored = match after {
                    After::Applied(stored) => stored,
                    _ => None,
                };
                // The vault may have added a page id to the bytes; fall back to the incoming ones
                // only when the base store no longer holds the revision.
                session.base_bytes = stored.unwrap_or(incoming);
                session.state.revision.clone_from(&revision);
                session.state.doc = new_doc;
                session.state.ids = new_ids;
                session.readback = readback;
                self.drop_own_kept_aside(session);
                vec![accepted(&request_id, "applied", &revision)]
            }
            Outcome::Merged => {
                let After::Merged { retained, read } = after else {
                    return vec![rejected(&request_id, "internal", "merged without a retain")];
                };
                let incoming_revision = match retained {
                    Ok(revision) => revision,
                    // The write committed but the incoming version cannot be named: no baseline
                    // may be claimed (`EP-RS-09`).
                    Err(error) => {
                        return vec![rejected(
                            &request_id,
                            "io",
                            format!(
                                "the merged write could not be retained: {}",
                                io_message(&error)
                            ),
                        )];
                    }
                };
                session.base_bytes = incoming;
                session.state.revision.clone_from(&incoming_revision);
                session.state.doc = new_doc;
                session.state.ids = new_ids;
                session.readback = readback;
                self.drop_own_kept_aside(session);
                let ack = accepted(&request_id, "merged", &incoming_revision);
                let second = match read {
                    Some(read) => self.build_patch(session, read).unwrap_or_else(reload),
                    None => reload("unreadable"),
                };
                vec![ack, second]
            }
            Outcome::Conflict => {
                let file = outcome.conflict.as_ref().and_then(|info| info.file.clone());
                session.conflict = Some(Conflict {
                    copy: file.clone().unwrap_or_default(),
                    request_id: request_id.clone(),
                    current_revision: outcome.revision.clone(),
                    copy_current: false,
                });
                vec![json!({
                    "type": "ack",
                    "requestId": request_id,
                    "ok": false,
                    "outcome": "conflict",
                    "conflict": { "file": file },
                })]
            }
            Outcome::Rejected => {
                let mut ack = rejected(
                    &request_id,
                    &reject_code(&outcome),
                    outcome
                        .message
                        .clone()
                        .unwrap_or_else(|| "the workspace refused the write".into()),
                );
                self.refuse_kept_aside(session, &new_doc, &mut ack);
                vec![ack]
            }
        }
    }
}

/// A patch is the change between the two file trees. Unchanged anchors keep the editor's
/// acknowledged nodes (which may contain text that had no Markdown representation).
fn keep_editor_anchors(
    state: &SessionState,
    old_file: &DocNode,
    new_file: &DocNode,
    ops: &[PatchOp],
    ids: &[String],
    updates_attrs: bool,
) -> Option<DocNode> {
    let mut local = HashMap::new();
    for ((id, node), file_node) in state
        .ids
        .iter()
        .zip(state.doc.children())
        .zip(old_file.children())
    {
        if node != file_node {
            local.insert(id.as_str(), node);
        }
    }
    for op in ops {
        if let PatchOp::Replace { id, .. } = op {
            local.remove(id.as_str());
        }
    }
    let mut doc = None;
    for (index, id) in ids.iter().enumerate() {
        if let Some(&local_node) = local.get(id.as_str()) {
            doc.get_or_insert_with(|| new_file.clone())
                .content
                .as_mut()
                .unwrap()[index] = local_node.clone();
        }
    }
    if !updates_attrs && state.doc.attrs != new_file.attrs {
        doc.get_or_insert_with(|| new_file.clone())
            .attrs
            .clone_from(&state.doc.attrs);
    }
    doc
}

/// The code of a rejected outcome, as the wire spells it.
fn reject_code(outcome: &WriteOutcome) -> String {
    outcome
        .code
        .and_then(|code| serde_json::to_value(code).ok())
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "internal".into())
}

#[uniffi::export]
impl PageSession {
    /// The bridge `loadPage` JSON of the page; starts the session's identity generation.
    pub fn load(&self) -> Result<String, VaultError> {
        let mut slot = lock(&self.state);
        let read = self.read()?;
        let (session, message) = self.start(read)?;
        *slot = Some(session);
        Ok(message.to_string())
    }

    /// Applies one bridge `write` (JSON). Returns the `ack` JSON, followed by a `patch` JSON (or a
    /// `reload` message) when the outcome is `merged`. Failure is a false ack, not an error.
    pub fn write(&self, write_json: String) -> Vec<String> {
        let mut slot = lock(&self.state);
        self.handle_write(&mut slot, &write_json)
            .into_iter()
            .map(|message| message.to_string())
            .collect()
    }

    /// The bridge `patch` JSON from the session's revision to the file's, a `reload` message when
    /// no patch can express the change, or `None`.
    pub fn external_change(&self) -> Option<String> {
        let mut slot = lock(&self.state);
        let session = slot.as_mut()?;
        // A patch is out, or the banner owns the page: nothing is computed (`EP-RS-23`, `-24`).
        if session.conflict.is_some() || session.pending.is_some() {
            return None;
        }
        let (root, path) = {
            let vault = lock(&self.shared.vault);
            let meta = vault.index().state.pages.get(&self.page_id)?;
            (vault.root().to_path_buf(), meta.path.clone())
        };
        // The file's revision first, without reading a tree (rule 8).
        let bytes = read_file(&root, &path).ok()?;
        if revision_of(&bytes) == session.state.revision {
            let read = lock(&self.shared.vault)
                .read_page(&PageRef::Id(self.page_id.clone()))
                .ok()?;
            if read.conflict_copies == session.conflict_copies {
                return None;
            }
            session.conflict_copies = read.conflict_copies;
            return Some(
                json!({"type": "conflictCopies", "copies": session.conflict_copies}).to_string(),
            );
        }
        let read = lock(&self.shared.vault)
            .read_page(&PageRef::Id(self.page_id.clone()))
            .ok()?;
        let message = self.build_patch(session, read).unwrap_or_else(reload);
        Some(message.to_string())
    }

    /// Records whether the editor applied the offered patch.
    pub fn patch_result(&self, to_revision: String, applied: bool) {
        let mut slot = lock(&self.state);
        let Some(session) = slot.as_mut() else {
            return;
        };
        match &session.pending {
            Some(pending) if pending.to == to_revision => {
                if applied {
                    Self::commit_pending(session);
                } else {
                    session.pending = None;
                }
            }
            _ => {}
        }
    }

    /// Rewrites the conflict copy `copy` from the editor's whole current document.
    pub fn refresh_conflict_copy(&self, copy: String, doc_json: String) -> Result<(), VaultError> {
        let mut slot = lock(&self.state);
        let session = slot
            .as_mut()
            .ok_or_else(|| refused("the page is not loaded"))?;
        let Some(conflict) = session.conflict.as_mut() else {
            return Err(refused(
                "not conflicted: there is no conflict copy to refresh",
            ));
        };
        let name = copy_name(&copy);
        if name != conflict.copy {
            return Err(VaultError::InvalidArgument {
                name: "copy".into(),
                message: format!("{name} is not the conflict copy of this session"),
            });
        }
        let doc: DocNode =
            serde_json::from_str(&doc_json).map_err(|error| VaultError::InvalidArgument {
                name: "doc_json".into(),
                message: error.to_string(),
            })?;
        if doc.kind != "doc" {
            return Err(VaultError::InvalidArgument {
                name: "doc_json".into(),
                message: format!("expected a doc node, got {}", doc.kind),
            });
        }
        let mut vault = lock(&self.shared.vault);
        let path = vault
            .index()
            .state
            .pages
            .get(&self.page_id)
            .map_or_else(|| session.path.clone(), |meta| meta.path.clone());
        let copy_path = vault_paths::join_path(&[dir_of(&path), name]);
        let read = vault
            .read_page(&PageRef::Path(copy_path))
            .map_err(|error| convert::page_error(error, &self.page_id))?;
        let bytes = {
            let resolver = IndexResolver::new(vault.index(), dir_of(&path));
            let namer = PageNamer {
                dir: dir_of(&path),
                index: vault.index(),
                resolver: &resolver,
            };
            write_back(&read.bytes, &read.page, &doc, &namer, &resolver).map_err(|error| {
                match error {
                    WriteBackError::BlockSequence => refused(
                        "block_sequence: the conflict copy would not read back as the document",
                    ),
                    WriteBackError::Unreadable => {
                        refused("read_only: the conflict copy has no tree to edit")
                    }
                }
            })?
        };
        vault
            .rewrite_conflict_copy(&path, name, &bytes, WRITER)
            .map_err(|error| convert::page_error(error, &self.page_id))?;
        drop(vault);
        conflict.copy_current = true;
        Ok(())
    }

    /// Writes the conflict copy `copy` as the page; returns the `loadPage` JSON of the page after
    /// the write (it carries the `revision`).
    pub fn keep_mine(&self, copy: String) -> Result<String, VaultError> {
        let mut slot = lock(&self.state);
        let session = slot
            .as_mut()
            .ok_or_else(|| refused("the page is not loaded"))?;
        let Some(conflict) = session.conflict.as_mut() else {
            return Err(refused("not conflicted: there is no conflict to resolve"));
        };
        let name = copy_name(&copy).to_owned();
        if name != conflict.copy {
            return Err(VaultError::InvalidArgument {
                name: "copy".into(),
                message: format!("{name} is not the conflict copy of this session"),
            });
        }
        let outcome = {
            let mut vault = lock(&self.shared.vault);
            let path = vault
                .index()
                .state
                .pages
                .get(&self.page_id)
                .map_or_else(|| session.path.clone(), |meta| meta.path.clone());
            let copy_path = vault_paths::join_path(&[dir_of(&path), &name]);
            let copy_read = vault
                .read_page(&PageRef::Path(copy_path))
                .map_err(|error| convert::page_error(error, &self.page_id))?;
            // The file as it is now; an absent file is written with no base, which creates it.
            let base = match vault.read_page(&PageRef::Id(self.page_id.clone())) {
                Ok(current) => Some(current.revision),
                Err(CoreError::NotFound(_)) => None,
                Err(error) => return Err(convert::page_error(error, &self.page_id)),
            };
            faults::before_keep_mine_write();
            let outcome = vault.write(WriteRequest {
                path,
                base,
                change: Change::Replace {
                    bytes: copy_read.bytes,
                },
                writer: WRITER.into(),
                resolves: vec![name.clone()],
                snapshot: Snapshot::Always,
                on_conflict: basa_core::ops::OnConflict::default(),
                tag: None,
                conflict_name: None,
            });
            if matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) && !outcome.noop {
                self.shared.publish(
                    &vault,
                    vec![self.page_id.clone()],
                    Vec::new(),
                    Vec::new(),
                    FfiChangeOrigin::Coordinated,
                );
            }
            outcome
        };
        match outcome.outcome {
            Outcome::Applied | Outcome::Merged => {
                let read = self.read()?;
                let (fresh, message) = self.start(read)?;
                *slot = Some(fresh);
                Ok(message.to_string())
            }
            Outcome::Conflict => {
                // The file moved again: the vault wrote a new copy of the same bytes and the old
                // one stays, as it resolves only on success (`EP-RS-37`).
                let file = outcome.conflict.as_ref().and_then(|info| info.file.clone());
                if let Some(file) = &file {
                    conflict.copy.clone_from(file);
                    conflict.copy_current = true;
                }
                conflict.current_revision.clone_from(&outcome.revision);
                Err(refused(format!(
                    "conflict: {}",
                    file.unwrap_or_else(|| "no conflict copy".into())
                )))
            }
            Outcome::Rejected => Err(refused(format!(
                "rejected {}: {}",
                reject_code(&outcome),
                outcome.message.unwrap_or_default()
            ))),
        }
    }
}

#[uniffi::export]
impl PageSession {
    /// When the newest document kept aside for this page was written (milliseconds since the
    /// epoch), or `None` when there is none.
    pub fn kept_aside(&self) -> Option<i64> {
        self.kept_aside_draft().map(|draft| draft.saved_at)
    }

    /// The newest kept-aside draft's timestamp and content digest.
    pub fn kept_aside_draft(&self) -> Option<FfiKeptAside> {
        let vault = lock(&self.shared.vault);
        let state_dir = vault.state_dir();
        let (_, saved_at, _, digest) = newest_kept_aside_with_digest(state_dir, &self.page_id)?;
        Some(FfiKeptAside { saved_at, digest })
    }

    /// Writes the newest kept-aside document as the page, on the revision it was built on, so the
    /// vault merges it with what the file got since, or keeps it as a conflict copy. The document
    /// is removed once it is in the vault. Returns the `loadPage` JSON of the page after the write.
    pub fn restore_kept_aside(&self) -> Result<String, VaultError> {
        let vault = lock(&self.shared.vault);
        let state_dir = vault.state_dir();
        let (_, saved_at, _, digest) = newest_kept_aside_with_digest(state_dir, &self.page_id)
            .ok_or_else(|| refused("nothing was kept aside for this page"))?;
        drop(vault);
        self.restore_kept_aside_at(saved_at, digest)
    }

    /// Writes the kept-aside document with this timestamp and digest as the page, refusing when
    /// the newest draft for this page is a different record.
    pub fn restore_kept_aside_at(
        &self,
        expected_ms: i64,
        expected_digest: String,
    ) -> Result<String, VaultError> {
        let mut slot = lock(&self.state);
        if slot
            .as_ref()
            .is_some_and(|session| session.conflict.is_some())
        {
            return Err(refused("conflicted: resolve the conflict first"));
        }
        let outcome = {
            let mut vault = lock(&self.shared.vault);
            let state_dir = vault.state_dir().to_path_buf();
            let (name, saved_at, bytes, digest) =
                newest_kept_aside_with_digest(&state_dir, &self.page_id)
                    .ok_or_else(|| refused("nothing was kept aside for this page"))?;
            if saved_at != expected_ms || digest != expected_digest {
                return Err(refused(format!(
                    "the kept-aside document changed: expected {expected_ms}:{expected_digest}, newest is {saved_at}:{digest}"
                )));
            }
            let record: Value = serde_json::from_slice(&bytes)
                .map_err(|error| internal(format!("cannot read {name}: {error}")))?;
            let (Some(base), Some(base_revision), Some(doc)) = (
                record["base"].as_str(),
                record["baseRevision"].as_str(),
                record.get("doc").cloned(),
            ) else {
                return Err(internal(format!("{name} is not a kept-aside document")));
            };
            let doc: DocNode = serde_json::from_value(doc)
                .map_err(|error| internal(format!("{name} holds no tree: {error}")))?;
            let path = vault
                .index()
                .state
                .pages
                .get(&self.page_id)
                .map(|meta| meta.path.clone())
                .ok_or_else(|| VaultError::PageNotFound {
                    page_id: self.page_id.clone(),
                })?;
            let bytes = {
                let resolver = IndexResolver::new(vault.index(), dir_of(&path));
                let base_page = envelope::parse_page(base.as_bytes(), &resolver, LIMITS);
                let namer = PageNamer {
                    dir: dir_of(&path),
                    index: vault.index(),
                    resolver: &resolver,
                };
                write_back(base.as_bytes(), &base_page, &doc, &namer, &resolver).map_err(
                    |error| match error {
                        WriteBackError::BlockSequence => refused(
                            "block_sequence: the kept-aside document would not read back as the page",
                        ),
                        WriteBackError::Unreadable => {
                            refused("read_only: the kept-aside base has no tree to edit")
                        }
                    },
                )?
            };
            let outcome = vault.write(WriteRequest {
                path,
                base: Some(base_revision.to_owned()),
                change: Change::Replace { bytes },
                writer: WRITER.into(),
                resolves: Vec::new(),
                snapshot: Snapshot::Always,
                on_conflict: basa_core::ops::OnConflict::default(),
                tag: None,
                conflict_name: None,
            });
            if matches!(outcome.outcome, Outcome::Applied | Outcome::Merged) && !outcome.noop {
                self.shared.publish(
                    &vault,
                    vec![self.page_id.clone()],
                    Vec::new(),
                    Vec::new(),
                    FfiChangeOrigin::Coordinated,
                );
            }
            // Applied, merged, or kept by the vault as a conflict copy of the page: it is in the vault.
            if !matches!(outcome.outcome, Outcome::Rejected) {
                if let Err(error) = std::fs::remove_file(state_dir.join(&name)) {
                    eprintln!("basa: cannot remove the restored document {name}: {error}");
                }
            }
            outcome
        };
        if matches!(outcome.outcome, Outcome::Rejected) {
            return Err(refused(format!(
                "rejected {}: {}",
                reject_code(&outcome),
                outcome.message.unwrap_or_default()
            )));
        }
        let read = self.read()?;
        let (fresh, message) = self.start(read)?;
        *slot = Some(fresh);
        Ok(message.to_string())
    }

    /// Deletes the newest document kept aside for this page.
    pub fn discard_kept_aside(&self) -> Result<(), VaultError> {
        let vault = lock(&self.shared.vault);
        let state_dir = vault.state_dir();
        let (_, saved_at, _, digest) = newest_kept_aside_with_digest(state_dir, &self.page_id)
            .ok_or_else(|| refused("nothing was kept aside for this page"))?;
        drop(vault);
        self.discard_kept_aside_at(saved_at, digest)
    }

    /// Deletes the kept-aside document with this timestamp and digest, refusing when the newest
    /// draft for this page is a different record.
    pub fn discard_kept_aside_at(
        &self,
        expected_ms: i64,
        expected_digest: String,
    ) -> Result<(), VaultError> {
        let mut slot = lock(&self.state);
        let vault = lock(&self.shared.vault);
        let state_dir = vault.state_dir().to_path_buf();
        let (name, saved_at, _, digest) =
            newest_kept_aside_with_digest(&state_dir, &self.page_id)
                .ok_or_else(|| refused("nothing was kept aside for this page"))?;
        if saved_at != expected_ms || digest != expected_digest {
            return Err(refused(format!(
                "the kept-aside document changed: expected {expected_ms}:{expected_digest}, newest is {saved_at}:{digest}"
            )));
        }
        std::fs::remove_file(state_dir.join(&name))
            .map_err(|error| internal(format!("cannot remove {name}: {error}")))?;
        if let Some(session) = slot.as_mut()
            && session.kept_aside.as_deref() == Some(name.as_str())
        {
            session.kept_aside = None;
            session.kept_doc = None;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod edit_tests;
