//! FFI surface of Basa core, exposed to Swift through `UniFFI` proc-macros.
//!
//! The surface is `spec/FFI.md` (FFI v1 and FFI v2): errors, records, the `VaultSubscriber` foreign
//! trait, the `VaultHandle` object and the `PageSession` object. Conversions from core types live
//! in `convert`, the subscriber registry and its delivery thread in `events`; editing methods
//! delegate to `edit`, `commands` and `files`.

mod assistant;
mod capture;
mod commands;
mod convert;
mod edit;
mod events;
mod files;
mod hub_sync;
mod inbox;
mod lists;
#[cfg(any(target_vendor = "apple", target_os = "linux", windows))]
mod notion_import;
mod personal;
mod repeat;
mod trash;
mod tree_ops;
mod versions;
mod when;
mod workspace;

pub use assistant::{
    AssistantCheckDetail, FfiAssistantAgent, FfiAssistantCheck, FfiAssistantCheckState,
    FfiAssistantCommand, FfiAssistantConfig, FfiAssistantEdit, FfiAssistantEditState,
    FfiAssistantError, FfiAssistantEvent, FfiAssistantHostCheck, FfiAssistantOperation,
    FfiAssistantOrigin, FfiAssistantProvider, FfiAssistantReply, FfiAssistantRequest,
    FfiAssistantRole, FfiAssistantScope, FfiAssistantTurn, FfiUpkeepReport, FfiUpkeepRule,
    FfiUpkeepScope, assistant_agents, assistant_orca_agents,
};
pub use capture::FfiCaptureFile;
pub use edit::PageSession;
pub use hub_sync::{
    FfiHubConfig, FfiSyncConflict, FfiSyncCounts, FfiSyncDeferred, FfiSyncExcluded, FfiSyncHold,
    FfiSyncRejected, FfiSyncReport,
};
pub use inbox::{FfiInboxEntry, FfiInboxState};
#[cfg(any(target_vendor = "apple", target_os = "linux", windows))]
pub use notion_import::import_notion_vault;
pub use personal::{FfiPersonalTasks, FfiQuickDue, FfiSubtask, FfiTodo};
pub use when::{
    FfiReminderChoice, FfiWhen, read_task_when, reset_task_clock, task_instant,
    task_reminder_choices, trailing_task_time,
};
pub use workspace::{FfiFolderConnection, FfiFolderLayout, FfiWorkspaceSettings};

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use basa_vault::session::{OpenOptions, PageRef, Vault};
use basa_vault::watch::{ChangeBatch, Watcher};

use events::Registry;

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------- free functions

/// The 12-line block that `fixture_page` repeats.
const FIXTURE_BLOCK: [&str; 12] = [
    "## Section heading",
    "",
    "A paragraph with **bold**, a [[Link]] and some `code` in it, long enough to be a real line of text.",
    "",
    "- item one",
    "- item two",
    "  - nested",
    "",
    "| a | b | c |",
    "| --- | --- | --- |",
    "| 1 | 2 | 3 |",
    "",
];

/// Returns the crate version.
#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Where Basa reads its file `name` in the vault at `root`, as an absolute path: in `.basa` when it is there, else in
/// an older vault's folder that was kept in place.
#[uniffi::export]
pub fn vault_own_file_to_read(root: String, name: String) -> String {
    basa_vault::own_folder::file_to_read(std::path::Path::new(&root), &name)
        .to_string_lossy()
        .into_owned()
}

/// Where Basa writes its file `name` in the vault at `root`, as an absolute path: always in `.basa`, never in an older
/// vault's folder. The caller creates the folder.
#[uniffi::export]
pub fn vault_own_file_to_write(root: String, name: String) -> String {
    basa_vault::own_folder::file_to_write(std::path::Path::new(&root), &name)
        .to_string_lossy()
        .into_owned()
}

/// The marker an older version left in the name of a file it was writing; such a file is never content.
#[uniffi::export]
pub fn legacy_temp_marker() -> String {
    basa_core::legacy_layout::TEMP_MARKER.to_owned()
}

/// The name of an older vault's own folder, which `vault_own_file_to_read` reads from while it is kept in place.
#[uniffi::export]
pub fn legacy_folder_name() -> String {
    basa_core::legacy_layout::FOLDER.to_owned()
}

/// Returns the measurement page used by an internal benchmark: the 12-line block repeated until
/// the text has at least `lines` lines, blocks joined by `"\n"`.
#[uniffi::export]
pub fn fixture_page(lines: u32) -> String {
    let repeats = (lines as usize).div_ceil(FIXTURE_BLOCK.len());
    let block = FIXTURE_BLOCK.join("\n");
    vec![block; repeats].join("\n")
}

// ---------------------------------------------------------------- errors

/// Every fallible method returns this. Variant fields cross to Swift (rich error, not `flat_error`).
/// `Debug` is derived and `Display` is written by hand below (`UniFFI` requires both on the error of an
/// exported `Result`); `Display` itself is not lowered.
#[derive(Debug, uniffi::Error)]
pub enum VaultError {
    /// `open` was given a path that is not a directory.
    NotADirectory { path: String },
    /// The vault or a page could not be read or written.
    Io { path: String, message: String },
    /// No page has this id in the current index.
    PageNotFound { page_id: String },
    /// An argument is malformed, for example a date that is not `YYYY-MM-DD`.
    InvalidArgument { name: String, message: String },
    /// A coordinated write was refused or failed (`today()` when the daily note cannot be created).
    WriteRefused { message: String },
    /// A defect in the core. The message is for logs, not for users.
    Internal { message: String },
}

// UniFFI 0.32.2 requires `Display` on the error type of an exported `Result` (`LowerReturn` for
// `Result<R, E>`); `spec/FFI.md` lists only `Debug`. The text is for logs, as `Internal` says.
impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::NotADirectory { path } => write!(f, "not a directory: {path}"),
            VaultError::Io { path, message } => write!(f, "{path}: {message}"),
            VaultError::PageNotFound { page_id } => write!(f, "no page with id {page_id}"),
            VaultError::InvalidArgument { name, message } => write!(f, "{name}: {message}"),
            VaultError::WriteRefused { message } => write!(f, "write refused: {message}"),
            VaultError::Internal { message } => write!(f, "internal error: {message}"),
        }
    }
}

impl std::error::Error for VaultError {}

// ---------------------------------------------------------------- records

/// FFI page kinds: page, journal, templates, database and canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiPageKind {
    Page,
    Journal,
    Templates,
    Database,
    Canvas,
}

/// A possible meeting, without copying any page body across the bridge.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiMeetingPage {
    pub id: String,
    pub title: String,
    pub revision: Option<String>,
    pub started_ms: Option<i64>,
    pub created_ms: i64,
}

/// One row of the sidebar tree. `page_tree` returns them in pre-order: a parent precedes its
/// children, siblings are in the core's sibling order (`order:` keys, then title).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiPageNode {
    /// The page id from the index. Never empty.
    pub id: String,
    /// The parent's id, or `None` for a top-level page.
    pub parent_id: Option<String>,
    /// Vault-relative path with `/` separators. For a page without a file (`has_file == false`) it is
    /// the path the file would have.
    pub path: String,
    /// The display title: the title, or "Untitled" when empty.
    pub title: String,
    pub icon: Option<String>,
    pub kind: FfiPageKind,
    /// 0 for a top-level page.
    pub depth: u32,
    /// False for a folder-only page that has no note yet.
    pub has_file: bool,
    /// A folder-only entry or a note explicitly opened as a workspace folder.
    pub is_folder: bool,
}

/// Why a page opens read-only. `code` is a stable `snake_case` string so a new reason does not change
/// the bindings. The codes are the closed set of `spec/FORMAT.md` LIM-6 (`core::report::ReadOnlyReason`):
/// `over_limit`, `invalid_utf8`, `frontmatter_error`, `depth_limit`, `node_limit`, `unknown_type`.
/// `message` is English text for display, passed on as the bridge's
/// `readOnlyReason` (`spec/BRIDGE.md`, bridge v1).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiReadOnly {
    pub code: String,
    pub message: String,
}

/// The result of `read_page`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiPageRead {
    pub page_id: String,
    pub path: String,
    pub title: String,
    /// SHA-256 of the file's bytes as 64 lowercase hex digits. It is the revision of the file,
    /// not of `doc_json`.
    pub revision: String,
    /// The core block tree serialized as JSON, with `type: "doc"`.
    pub doc_json: String,
    /// `Some` when this page cannot be edited; the field describes the reason.
    pub read_only: Option<FfiReadOnly>,
}

/// The identity of a kept-aside draft: its timestamp and the SHA-256 revision of the stored record.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiKeptAside {
    pub saved_at: i64,
    pub digest: String,
}

/// The result of `revert_change`: the revision the revert wrote, and the one it was built on.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiRevertOutcome {
    /// The file's revision after the revert.
    pub revision: String,
    /// The revision of the file the revert was built on, read under the vault's lock (and, when another process wrote
    /// before the revert landed, the file it found then). Undoing the revert is `revert_change(against, revision)`.
    pub against: String,
}

/// A search snippet split into `before`, `matched` and `after` so the view can emphasize the match.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiSnippet {
    pub before: String,
    pub matched: String,
    pub after: String,
}

/// One search result. Results are in the core's order; the shell never re-sorts them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiSearchHit {
    pub page_id: String,
    pub title: String,
    pub icon: Option<String>,
    /// Titles of the ancestors, the top-level page first, the page itself excluded.
    pub path: Vec<String>,
    pub score: f64,
    pub title_match: bool,
    /// The first snippet of the body, when a term matched the body.
    pub snippet: Option<FfiSnippet>,
}

/// One source page linking to the queried page, with a context per link (FFI backlinks).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiBacklink {
    pub source_id: String,
    pub title: String,
    pub icon: Option<String>,
    /// The text around each link, one entry per link.
    pub contexts: Vec<String>,
}

/// One page that mentions the queried page's title without linking to it, with where the first mention is (FFI
/// unlinked mentions). `block`, `from` and `to` are the locator the `page.linkMention` command takes back.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiMention {
    pub source_id: String,
    pub title: String,
    pub icon: Option<String>,
    /// The line around the mention, clipped with `…` when it is long.
    pub snippet: String,
    /// The index of the top-level block of the source page that holds the mention.
    pub block: u32,
    /// The mention's range in the plain text of that block, counted in characters.
    pub from: u32,
    pub to: u32,
    /// The mention as written, which can differ from the title in case.
    pub text: String,
}

/// Graph options: orphans, tags, hierarchy, optional focus page and depth. Baseline values
/// are true, false, false, no focus and 1. The shell owns the user’s orphans preference.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiGraphOptions {
    pub orphans: bool,
    pub tags: bool,
    pub hierarchy: bool,
    pub focus: Option<String>,
    pub depth: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiGraphNodeKind {
    Page,
    Tag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiGraphLinkKind {
    Link,
    Child,
    Tag,
}

/// A graph node with its position from the core's layout (`core::graph_layout`, GL).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiGraphNode {
    /// A page id, or `#tag` (lowercase) for a tag node.
    pub id: String,
    pub label: String,
    pub kind: FfiGraphNodeKind,
    pub page_id: Option<String>,
    /// Number of links at this node before orphans are filtered.
    pub degree: u32,
    /// The id of the top-level page this node sits under.
    pub group: String,
    /// Position in layout units; see section 4.5.
    pub x: f64,
    pub y: f64,
}

/// An edge between graph node IDs. One edge represents each unordered pair (FFI graph).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiGraphLink {
    pub source: String,
    pub target: String,
    pub kind: FfiGraphLinkKind,
}

/// The graph the view draws. The core's counts are `nodes.len()` and `links.len()`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiGraph {
    pub nodes: Vec<FfiGraphNode>,
    pub links: Vec<FfiGraphLink>,
}

/// The result of `today`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiDailyNote {
    pub page_id: String,
    pub path: String,
    /// True when this call created the file; false when it already existed. A second call creates no second file.
    pub created: bool,
}

/// A tag and the number of pages that carry exactly that tag (`FfiTag` of `tags`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiTag {
    /// The tag without its `#`, in the spelling the first page used; tags that differ only in case
    /// are one tag.
    pub name: String,
    pub count: u32,
}

/// A page in a list: the Tag view's rows and the favorites.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiPageRef {
    pub id: String,
    /// The display title ("Untitled" when empty).
    pub title: String,
    pub icon: Option<String>,
    /// Titles of the ancestors, the top-level page first, the page itself excluded (as
    /// `FfiSearchHit::path`).
    pub path: Vec<String>,
    /// Milliseconds since the Unix epoch.
    pub updated_at: f64,
}

/// One task as listed by the Tasks route, with its page title and icon (FFI Tasks, FORMAT TASK-1–8).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiTask {
    pub page_id: String,
    pub page_title: String,
    pub page_icon: Option<String>,
    /// The task's position in its page in document order: the `index` of `task.setChecked`.
    pub index: u32,
    /// The task's first paragraph as plain text, trimmed.
    pub text: String,
    /// The last valid due date in the task text, without its marker, as YYYY-MM-DD.
    pub due: Option<String>,
    /// The `HH:MM` local time written after the due date, when there is one (FORMAT TASK-1).
    pub remind_at: Option<String>,
    /// The `#tags` written in the task's text, then the page's `tags:` property, without
    /// duplicates (FORMAT TASK-5); the task's `text` still holds its own tags. This is the list
    /// agents read; a screen that counts or groups tasks by tag uses `own_tags` and `page_tags`.
    pub tags: Vec<String>,
    /// The `#tags` written in the task's text, in order of appearance.
    pub own_tags: Vec<String>,
    /// The page's `tags:` property without duplicates, the same for every task of the page.
    pub page_tags: Vec<String>,
    pub checked: bool,
}

/// A page in the trash, as the Trash view lists it. Only the pages that were trashed
/// themselves are listed: the subpages that went with one are restored and deleted with it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiTrashedPage {
    pub id: String,
    /// The display title ("Untitled" when empty).
    pub title: String,
    pub icon: Option<String>,
    /// The page's path in `.trash/`.
    pub path: String,
    /// Milliseconds since the Unix epoch: when the page was moved into the trash if the journal
    /// still has the move (it keeps seven days), else the file's modification time.
    pub trashed_at: f64,
    /// The title of the parent a restore puts the page under, or `None` for the top level: the
    /// page's old parent when a page outside the trash still has its folder.
    pub restore_to: Option<String>,
}

/// A file of the vault that is not a page, as the Files view lists it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiVaultFile {
    /// The vault-relative path, `/`-separated: the `fileId` the pages link the file by.
    pub path: String,
    pub size: u64,
    /// Milliseconds since the Unix epoch: the file's modification time.
    pub modified_at: f64,
    /// The pages that are not in the trash and hold the file as an image or attachment block, by title.
    pub linked_from: Vec<FfiPageRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiChangeOrigin {
    /// A write that went through the core's write path (this process or another one).
    Coordinated,
    /// A file changed by a program that bypassed the write path, reported as direct, never as merged.
    Direct,
    /// Pages a sync cycle adopted from the hub, written through the write path. The shell does not schedule another
    /// cycle for them.
    Sync,
}

/// One batch of index changes.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiChangeEvent {
    /// The index generation after the batch; strictly increasing for one handle. Equal to
    /// `VaultHandle::index_generation` once the batch is applied.
    pub generation: u64,
    /// Ids of pages created or changed (including a changed title, icon, parent or order).
    pub changed: Vec<String>,
    /// Ids of pages that no longer exist.
    pub removed: Vec<String>,
    /// Vault-relative paths of files other than pages that were created or changed: attachments, HTML files, media.
    /// Pages (`.md`, `.canvas`), hidden paths and the trash are not listed. A page that links a file can arrive before
    /// the file does (a sync cycle adopts in any order), so a view of such a link refreshes when the file is named here.
    pub files: Vec<String>,
    pub origin: FfiChangeOrigin,
}

// ---------------------------------------------------------------- version history and the inbox

/// Where a listed version came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiVersionSource {
    /// The file as it is now.
    Current,
    /// A revision the journal says a coordinated write produced.
    Change,
    /// A history snapshot: the bytes a write replaced.
    Snapshot,
}

/// One version of a page whose bytes can be read.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiVersion {
    /// SHA-256 of the version's bytes as 64 lowercase hex digits.
    pub revision: String,
    /// Milliseconds since the Unix epoch.
    pub t_ms: u64,
    /// The journal's writer (`app`, an agent's name); empty for a snapshot and for a file the
    /// journal does not know.
    pub writer: String,
    pub source: FfiVersionSource,
    /// The journal's kind (`applied`, `merged`, `created`), `snapshot`, or `direct`.
    pub kind: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiDiffKind {
    Context,
    Added,
    Removed,
}

/// A range of UTF-16 code units, `[start, end)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiDiffLine {
    pub kind: FfiDiffKind,
    /// The line without its terminator.
    pub text: String,
    /// The changed parts of a modified line, in UTF-16 offsets into `text`; empty for context
    /// and for a line with no counterpart.
    pub changed: Vec<FfiRange>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiHunk {
    /// The 1-based body line the hunk starts at in the old version.
    pub old_start: u32,
    /// The 1-based body line the hunk starts at in the new version.
    pub new_start: u32,
    pub lines: Vec<FfiDiffLine>,
}

/// A frontmatter key whose value differs; `old` is `None` for an added key, `new` for a removed
/// one. The text is the YAML value as written.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiKeyChange {
    pub key: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiPageDiff {
    pub frontmatter: Vec<FfiKeyChange>,
    pub hunks: Vec<FfiHunk>,
    /// Neither the frontmatter nor the body differs, line endings aside.
    pub identical: bool,
}

/// A change a writer other than the app made to a page, for the agent inbox.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAgentChange {
    pub page_id: String,
    /// The display title of the page now.
    pub title: String,
    /// The page's path when the change was made.
    pub path: String,
    pub t_ms: u64,
    pub writer: String,
    pub kind: String,
    /// The revision before; `None` when the change created the page.
    pub old_revision: Option<String>,
    pub new_revision: Option<String>,
}

// ---------------------------------------------------------------- callback

/// Implemented in Swift. Registered with `VaultHandle::subscribe`.
#[uniffi::export(foreign)]
pub trait VaultSubscriber: Send + Sync {
    fn on_event(&self, event: FfiChangeEvent);
}

// ---------------------------------------------------------------- the object

/// Locks `mutex`, continuing with the data when a panic poisoned it. A poisoned lock must not turn
/// every later call into a panic: the methods that return no `Result` would end the app (spec 6).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the watcher thread and the handle share. It does not own the watcher, the registry or the
/// delivery thread, so no reference cycle keeps the handle alive.
struct Shared {
    vault: Mutex<Vault>,
    /// Incremented under the `vault` lock by every applied change batch.
    generation: AtomicU64,
    /// Events go to the delivery thread of `events`, which owns the callbacks' thread.
    events: Sender<FfiChangeEvent>,
    /// The report of the last sync cycle, kept in memory only (`sync_status`).
    last_sync: Mutex<Option<FfiSyncReport>>,
    /// The Inbox's read state in this vault's state directory (`inbox.rs`).
    inbox: basa_sync::inbox::Store,
    /// The assistant's requests that are waiting for a model.
    assistant: assistant::Runs,
}

impl Shared {
    /// Applies one watcher batch to the index and queues an event when the index changed.
    fn apply_batch(&self, batch: ChangeBatch) {
        let mut vault = lock(&self.vault);
        // A killed process's half-applied batch is finished before its change batch is handled.
        if self.settle_batches(&mut vault).is_err() {
            return;
        }
        let (changed, removed) = vault.refresh(&batch.changed, &batch.removed);
        let files: Vec<String> = batch
            .changed
            .iter()
            .filter(|path| convert::is_reported_file(path))
            .cloned()
            .collect();
        if changed.is_empty()
            && removed.is_empty()
            && files.is_empty()
            && !batch.changed.iter().chain(&batch.removed).any(|path| {
                basa_core::vault_paths::is_conflict_copy(basa_core::vault_paths::basename(path))
            })
        {
            return;
        }
        // A batch is `Coordinated` only when every changed page's current bytes were written through the
        // write path; anything else, a removal included, is `Direct`, never "merged".
        let origin = convert::batch_origin(&vault, &changed);
        self.publish(&vault, changed, removed, files, origin);
    }

    /// Finishes batches that a killed process left committed before the caller reads the vault, syncs
    /// it or handles its watcher's change batch. A listing of the state directory's `batches/` unless one is
    /// unfinished. The pages the settling changed reach the subscribers as one event, as any change does; a batch that
    /// cannot be settled is an error, and the caller serves nothing of the vault.
    fn settle_batches(&self, vault: &mut MutexGuard<'_, Vault>) -> Result<(), VaultError> {
        let (changed, removed) = vault
            .settle_batches()
            .map_err(|error| convert::batch_pending(&error))?;
        if !changed.is_empty() || !removed.is_empty() {
            self.publish(
                vault,
                changed,
                removed,
                Vec::new(),
                FfiChangeOrigin::Coordinated,
            );
        }
        Ok(())
    }

    /// Bumps the generation and queues the event. The `vault` guard is required so that the
    /// generation order is the order in which batches were applied.
    fn publish(
        &self,
        _vault: &MutexGuard<'_, Vault>,
        changed: Vec<String>,
        removed: Vec<String>,
        files: Vec<String>,
        origin: FfiChangeOrigin,
    ) {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        // The receiver ends only after every sender, this one included, is gone.
        let _ = self.events.send(FfiChangeEvent {
            generation,
            changed,
            removed,
            files,
            origin,
        });
    }
}

/// One open vault: the index, the watcher and the subscribers. `Send + Sync`; every method may
/// block on disk or CPU.
#[derive(uniffi::Object)]
pub struct VaultHandle {
    // Declaration order is drop order after `Drop::drop`: the watcher goes before the last sender.
    watcher: Mutex<Option<Watcher>>,
    registry: Arc<Registry>,
    shared: Arc<Shared>,
}

impl VaultHandle {
    /// Native clients can send the page array without a JSON text round trip.
    pub fn mirror(&self) -> serde_json::Value {
        convert::mirror(&lock(&self.shared.vault))
    }

    /// Task indices are positions, not identities. Bind each native checkbox
    /// write to the same indexed snapshot used to match the visible rows or a
    /// reminder, including hidden pages.
    pub fn task_bases(&self, expected: &[FfiTask]) -> Option<serde_json::Value> {
        let vault = lock(&self.shared.vault);
        let state = &vault.index().state;
        let current = lists::tasks(state);
        let reminders = lists::reminders(state);
        let mut bases = serde_json::Map::new();
        for task in expected {
            if !current.contains(task) && !reminders.contains(task) {
                return None;
            }
            if !bases.contains_key(&task.page_id) {
                let page = state.pages.get(&task.page_id)?;
                let revision = vault.scanned_revision(&page.path)?;
                bases.insert(
                    task.page_id.clone(),
                    serde_json::Value::String(revision.clone()),
                );
            }
        }
        Some(serde_json::Value::Object(bases))
    }

    /// Read just the indexed cover, without constructing the full editor mirror.
    pub fn page_cover(&self, page_id: &str) -> Option<String> {
        lock(&self.shared.vault)
            .index()
            .state
            .pages
            .get(page_id)?
            .cover
            .clone()
    }

    /// Desktop folder search. The tree already has the set of visible descendants.
    pub fn search_in_pages(
        &self,
        query: &str,
        limit: u32,
        pages: &std::collections::HashSet<String>,
    ) -> Vec<FfiSearchHit> {
        let vault = lock(&self.shared.vault);
        convert::search_where(
            &vault.index().state,
            query,
            limit,
            convert::now_ms(),
            |id| pages.contains(id),
        )
    }

    /// Run only against the configuration for which the desktop obtained this credential.
    pub fn sync_now_for(&self, url: &str, token: &str) -> Result<FfiSyncReport, VaultError> {
        hub_sync::sync_now(&self.shared, token, Some(url))
    }

    /// `open` with explicit options. Tests point `state_root` at a temporary directory.
    pub fn open_with(path: &str, options: OpenOptions) -> Result<Arc<Self>, VaultError> {
        let vault = Vault::open(Path::new(path), options)
            .map_err(|error| convert::open_error(error, path))?;
        let inbox = basa_sync::inbox::Store::new(vault.state_dir());
        let registry = Arc::new(Registry::default());
        let events = events::spawn_dispatcher(Arc::clone(&registry)).map_err(|error| {
            VaultError::Internal {
                message: format!("cannot start the event thread: {error}"),
            }
        })?;
        Ok(Arc::new(VaultHandle {
            watcher: Mutex::new(None),
            registry,
            shared: Arc::new(Shared {
                vault: Mutex::new(vault),
                generation: AtomicU64::new(0),
                events,
                last_sync: Mutex::new(None),
                inbox,
                assistant: assistant::Runs::default(),
            }),
        }))
    }
}

#[uniffi::export]
impl VaultHandle {
    /// Opens the folder, scans it and builds the index before returning.
    #[uniffi::constructor]
    pub fn open(path: String) -> Result<Arc<Self>, VaultError> {
        Self::open_with(&path, OpenOptions::default())
    }

    /// Opens the folder with its index state under `state_root` instead of the default state directory. The template
    /// preview opens a temporary copy of a starter this way, so that nothing of it reaches the user's state.
    #[uniffi::constructor]
    pub fn open_in(path: String, state_root: String) -> Result<Arc<Self>, VaultError> {
        Self::open_with(
            &path,
            OpenOptions {
                state_root: Some(std::path::PathBuf::from(state_root)),
            },
        )
    }

    /// The index generation; it increases with every applied change batch.
    pub fn index_generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }

    /// The key of this vault's local state directory (ST-1): the last part of its path. It names the vault the same way
    /// on every launch, also on the iPhone, where the vault's absolute path changes when the app is updated.
    pub fn state_key(&self) -> String {
        lock(&self.shared.vault)
            .state_dir()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The sidebar tree, flat, in pre-order (see `FfiPageNode`).
    pub fn page_tree(&self) -> Vec<FfiPageNode> {
        convert::page_tree(lock(&self.shared.vault).index())
    }

    /// Select from the in-memory tree. No disk reads or fuzzy search ranking.
    pub fn meeting_pages(&self) -> Vec<FfiMeetingPage> {
        let vault = lock(&self.shared.vault);
        let state = &vault.index().state;
        basa_core::meetings::meetings(state)
            .map(|(page, _)| FfiMeetingPage {
                id: page.id.clone(),
                title: page.display_title().to_owned(),
                revision: vault.scanned_revision(&page.path).cloned(),
                started_ms: basa_core::meetings::started_ms(page),
                created_ms: page.created_at as i64,
            })
            .collect()
    }

    /// Reads one page. Stores the exact bytes in the base store before returning.
    pub fn read_page(&self, page_id: String) -> Result<FfiPageRead, VaultError> {
        let mut vault = lock(&self.shared.vault);
        self.shared.settle_batches(&mut vault)?;
        let index = vault.index();
        let meta = index
            .state
            .pages
            .get(&page_id)
            .ok_or_else(|| VaultError::PageNotFound {
                page_id: page_id.clone(),
            })?;
        if index.folder_only.contains(&page_id) {
            return Ok(convert::folder_only_read(meta));
        }
        let read = vault
            .read_page(&PageRef::Id(page_id.clone()))
            .map_err(|error| convert::page_error(error, &page_id))?;
        convert::page_read(&read)
    }

    /// Exports a live page to a new file or folder and returns its path.
    pub fn export_markdown(
        &self,
        page_id: String,
        destination_dir: String,
    ) -> Result<String, VaultError> {
        lock(&self.shared.vault)
            .export_markdown(&page_id, Path::new(&destination_dir))
            .map(|path| path.to_string_lossy().into_owned())
            .map_err(|error| convert::page_error(error, &page_id))
    }

    /// Returns the stored body without its frontmatter block.
    pub fn page_markdown(&self, page_id: String) -> Result<String, VaultError> {
        lock(&self.shared.vault)
            .page_markdown(&page_id)
            .map_err(|error| convert::page_error(error, &page_id))
    }

    /// The index mirror for the web view as a JSON array string; see section 4.2.
    pub fn mirror_json(&self) -> String {
        self.mirror().to_string()
    }

    /// Search titles and bodies. A zero limit or empty or all-whitespace query yields no results.
    /// All words and quoted phrases must match; `-word` excludes and `#tag` requires a tag (AGENT-API §4.3).
    /// A word can also match a title by
    /// Korean initial consonants (`ㅎㄷ` finds `현대`) or by word-boundary fuzzy matching (`jobapp` finds
    /// `Job Applications`); `spec/AGENT-API.md` 4.3 has the rules and the scores.
    pub fn search(&self, query: String, limit: u32) -> Vec<FfiSearchHit> {
        let vault = lock(&self.shared.vault);
        convert::search(&vault.index().state, &query, limit, convert::now_ms())
    }

    /// Pages that link to `page_id`, in the core's order, with the context of each link.
    pub fn backlinks(&self, page_id: String) -> Result<Vec<FfiBacklink>, VaultError> {
        convert::backlinks(&lock(&self.shared.vault).index().state, &page_id)
    }

    /// Pages whose text mentions the title of `page_id` without linking to it, at most `limit`, each with its first
    /// mention. An unknown `page_id` is `PageNotFound`.
    pub fn unlinked_mentions(
        &self,
        page_id: String,
        limit: u32,
    ) -> Result<Vec<FfiMention>, VaultError> {
        convert::unlinked_mentions(&lock(&self.shared.vault).index().state, &page_id, limit)
    }

    /// The graph for `options`, with positions.
    pub fn graph(&self, options: FfiGraphOptions) -> FfiGraph {
        convert::graph(&lock(&self.shared.vault).index().state, &options)
    }

    /// Finds or creates the daily note for `local_date` through the coordinated write path.
    /// `local_date` is the caller’s local calendar day as `YYYY-MM-DD`. The core has no clock
    /// or time zone (FORMAT DAY-1–8).
    pub fn today(&self, local_date: String) -> Result<FfiDailyNote, VaultError> {
        convert::validate_local_date(&local_date)?;
        let mut vault = lock(&self.shared.vault);
        let note = vault
            .today(&local_date, "app")
            .map_err(convert::write_error)?;
        if note.created {
            self.shared.publish(
                &vault,
                vec![note.id.clone()],
                Vec::new(),
                Vec::new(),
                FfiChangeOrigin::Coordinated,
            );
        }
        Ok(FfiDailyNote {
            page_id: note.id,
            path: note.path,
            created: note.created,
        })
    }

    /// Registers `subscriber` and returns a token for `unsubscribe`. There is no initial event.
    pub fn subscribe(&self, subscriber: Arc<dyn VaultSubscriber>) -> u64 {
        let token = self.registry.add(subscriber);
        let mut watcher = lock(&self.watcher);
        if watcher.is_none() {
            let root = lock(&self.shared.vault).root().to_path_buf();
            let shared = Arc::clone(&self.shared);
            match Watcher::start(&root, move |batch| shared.apply_batch(batch)) {
                Ok(started) => *watcher = Some(started),
                // `subscribe` has no error channel (spec 2). The subscriber still receives the
                // events of `today`, and the next `subscribe` tries to start the watcher again.
                Err(error) => eprintln!(
                    "basa-ffi: cannot watch {}: {error}; file changes will not be reported",
                    root.display()
                ),
            }
        }
        token
    }

    /// Removes the subscriber. An unknown or repeated token does nothing.
    pub fn unsubscribe(&self, token: u64) {
        self.registry.remove(token);
    }

    /// Opens a session for the editor's writes to one page (FFI v2). `PageNotFound` when the index
    /// has no page with this id.
    pub fn open_page(&self, page_id: String) -> Result<Arc<PageSession>, VaultError> {
        edit::open_page(&self.shared, page_id)
    }

    /// Runs the commands of a bridge `execute` request (JSON) in order, stopping at the first
    /// refusal, and returns the `commandResult` JSON. Failure is in the result, not thrown.
    pub fn execute(&self, request_json: String) -> String {
        commands::execute(&self.shared, request_json)
    }

    /// Stores an uploaded file as an attachment; returns the JSON `FileMeta`.
    pub fn store_file(&self, name: String, bytes: Vec<u8>) -> Result<String, VaultError> {
        files::store_file(&self.shared, name, bytes)
    }

    /// The HTML of a page, or of the part `anchor` names, for the page embed; `None` when there is
    /// none. Raw HTML in the page is escaped.
    pub fn embed_html(&self, page_id: String, anchor: Option<String>) -> Option<String> {
        files::embed_html(&self.shared, page_id, anchor)
    }

    /// Stores the hub address and this device's name for the vault (`sync/hub.json` in the state directory). The
    /// token is not stored here. `InvalidArgument` when the URL is not HTTPS (or `127.0.0.1`) or the name is empty;
    /// nothing is written then.
    pub fn sync_configure(&self, hub_url: String, device_name: String) -> Result<(), VaultError> {
        hub_sync::configure(&self.shared, &hub_url, &device_name)
    }

    /// The stored hub address and device name, or `None` before `sync_configure`.
    pub fn sync_config(&self) -> Result<Option<FfiHubConfig>, VaultError> {
        hub_sync::config(&self.shared)
    }

    /// Runs one sync cycle with `token` and returns what it did. Blocks for the length of the cycle, so call it
    /// off the main thread. The vault is locked only for the short steps of the cycle, never across a request to
    /// the hub. A failure of the cycle is in the report's `errors`; `InvalidArgument` means the call could not
    /// start (no hub stored, an empty token). Adopted changes reach the subscribers as one change event.
    pub fn sync_now(&self, token: String) -> Result<FfiSyncReport, VaultError> {
        hub_sync::sync_now(&self.shared, &token, None)
    }

    /// The report of the last `sync_now` of this handle, or `None` before the first.
    pub fn sync_status(&self) -> Option<FfiSyncReport> {
        hub_sync::status(&self.shared)
    }

    /// The sync hold of this device, or `None` when sync is not held. Reads one small file in the state
    /// directory: no cycle and no request to the hub.
    pub fn sync_hold(&self) -> Result<Option<FfiSyncHold>, VaultError> {
        hub_sync::sync_hold(&self.shared)
    }

    /// The person's release of the hold the app showed them, named by `holder` and `taken_ms`: removed
    /// only while it is still that hold, compared under the cycle lock, and returned; a hold another writer took
    /// since is `WriteRefused` and stays. `None` when nothing holds sync. Waits up to 10 s for a running cycle, so
    /// call it off the main thread.
    pub fn sync_release(
        &self,
        holder: String,
        taken_ms: u64,
    ) -> Result<Option<FfiSyncHold>, VaultError> {
        hub_sync::sync_release(&self.shared, &holder, taken_ms)
    }

    /// The vault's root folder as a path string.
    pub fn vault_root(&self) -> String {
        lock(&self.shared.vault)
            .root()
            .to_string_lossy()
            .into_owned()
    }

    /// True while the filesystem watcher runs: after a `subscribe` whose watcher started. When it
    /// is false, file changes made outside the process are not reported (v1 only logged that).
    pub fn watching(&self) -> bool {
        lock(&self.watcher).is_some()
    }

    /// Puts a page at `new_index` among its siblings (FORMAT KEY-10); returns
    /// `{"revisions":{[pageId]:string}}` for the pages written.
    pub fn reorder(&self, page_id: String, new_index: u32) -> Result<String, VaultError> {
        commands::reorder(&self.shared, page_id, new_index)
    }

    /// The pages at the top of the trash, newest first. `page.restore`, `page.deleteForever`
    /// and `trash.empty` act on them through `execute`.
    pub fn trash(&self) -> Vec<FfiTrashedPage> {
        trash::trash(&self.shared)
    }

    /// The files of the vault that are not pages (`attachments/` and anywhere else), sorted by path; hidden
    /// paths and the trash are left out. A listing the disk cannot give is empty. Each file names the pages that
    /// link it.
    pub fn list_files(&self) -> Vec<FfiVaultFile> {
        files::list_files(&self.shared)
    }

    /// Every tag of the pages that are not trashed or archived, with its page count, sorted by name
    /// ignoring case. The counts are those of the agent door's `list_tags`.
    pub fn tags(&self) -> Vec<FfiTag> {
        lists::tags(&lock(&self.shared.vault).index().state)
    }

    /// The pages carrying `tag` or a subtag of it (`project` finds `project/garden`, ignoring case),
    /// most recently updated first.
    pub fn pages_with_tag(&self, tag: String) -> Vec<FfiPageRef> {
        lists::pages_tagged(&lock(&self.shared.vault).index().state, &tag)
    }

    /// The tasks of every page that is not trashed, archived or hiding its tasks, page by page,
    /// in document order within a page.
    pub fn tasks(&self) -> Vec<FfiTask> {
        lists::tasks(&lock(&self.shared.vault).index().state)
    }

    /// The indexed revision for a checkbox still matching its visible task.
    /// Pair this with the task's page ID in the command's bases.
    pub fn task_revision(&self, task: FfiTask) -> Option<String> {
        self.task_bases(std::slice::from_ref(&task))?
            .get(&task.page_id)?
            .as_str()
            .map(str::to_owned)
    }

    /// Unchecked tasks with a reminder time, including those hidden from Tasks (FORMAT TASK-8).
    pub fn reminders(&self) -> Vec<FfiTask> {
        lists::reminders(&lock(&self.shared.vault).index().state)
    }

    /// Every checkbox of every active non-template page, including rows hidden from Tasks
    /// and completed rows. Reminder identity checks use this history.
    pub fn task_history(&self) -> Vec<FfiTask> {
        lists::task_history(&lock(&self.shared.vault).index().state)
    }

    /// The starred pages that are not in the trash, in favorite order (FORMAT FAV-2).
    pub fn favorites(&self) -> Vec<FfiPageRef> {
        lists::favorite_pages(&lock(&self.shared.vault).index().state)
    }

    /// The versions of a page whose bytes can be read, newest first, the file now first:
    /// the journal's changes of the last 7 days and the history snapshots.
    pub fn page_versions(&self, page_id: String) -> Result<Vec<FfiVersion>, VaultError> {
        versions::page_versions(&self.shared, page_id)
    }

    /// The difference from `from_revision` (`None`: an empty file, for a page an agent created)
    /// to `to_revision`, or to the file now when that is `None`.
    pub fn page_diff(
        &self,
        page_id: String,
        from_revision: Option<String>,
        to_revision: Option<String>,
    ) -> Result<FfiPageDiff, VaultError> {
        versions::page_diff(&self.shared, page_id, from_revision, to_revision)
    }

    /// Puts a version back as the app's write; returns the new revision. A version whose bytes
    /// are gone, or a read-only page, is `WriteRefused`.
    pub fn restore_version(&self, page_id: String, revision: String) -> Result<String, VaultError> {
        versions::restore_version(&self.shared, page_id, revision)
    }

    /// Puts a version back as the app's write only when the page is still at
    /// `expected_current`, the revision that was reviewed; a changed page is `WriteRefused`
    /// and nothing is overwritten.
    pub fn restore_version_if_current(
        &self,
        page_id: String,
        revision: String,
        expected_current: String,
    ) -> Result<String, VaultError> {
        versions::restore_version_if_current(&self.shared, page_id, revision, expected_current)
    }

    /// Undoes the change `old_revision` to `new_revision` on the file as it is now, keeping
    /// later edits; returns the new revision and the revision the revert was built on. A creation
    /// (`old_revision` is `None`) and an edit in the same place since are `WriteRefused`, and
    /// nothing changes.
    pub fn revert_change(
        &self,
        page_id: String,
        old_revision: Option<String>,
        new_revision: String,
    ) -> Result<FfiRevertOutcome, VaultError> {
        versions::revert_change(&self.shared, page_id, old_revision, new_revision)
    }

    /// Changes of pages written by someone other than the app at or after `since_ms`, newest
    /// first. The journal keeps 7 days, so nothing older is listed. A journal that cannot be read is an error, so a
    /// shell can say so instead of showing an empty Inbox.
    pub fn agent_changes(&self, since_ms: u64) -> Result<Vec<FfiAgentChange>, VaultError> {
        versions::agent_changes(&self.shared, since_ms)
    }

    /// What the person did with changes of the Inbox, as this device and the hub agree on it: one entry per change
    /// acted on (`<page id>@<new revision>`), without the ones older than 30 days. A change with no entry is unread;
    /// `Read` and `Cleared` count as read, and `Cleared` also hides the change from the list.
    pub fn inbox_state(&self) -> Result<Vec<FfiInboxEntry>, VaultError> {
        inbox::state(&self.shared)
    }

    /// The person's action on the changes named by `keys` (`<page id>@<new revision>`), merged into the stored state
    /// under the core's own lock; nothing is replaced. An action on keys another device acted on later is overridden
    /// by that device once they exchange. "Keep all" must name only the changes that are listed and not `Cleared`:
    /// marking a cleared key `Read` shows it again on every device. `InvalidArgument` for a key of another shape.
    pub fn inbox_mark(&self, keys: Vec<String>, state: FfiInboxState) -> Result<(), VaultError> {
        inbox::mark(&self.shared, keys, state)
    }

    /// Takes an older store's read state in, once: it does something only while this device has no stored state, and
    /// then returns `true`. The entries rank below every later action on any device. The caller deletes its own copy
    /// after this returns.
    pub fn inbox_import(&self, entries: Vec<FfiInboxEntry>) -> Result<bool, VaultError> {
        inbox::import(&self.shared, entries)
    }

    /// One exchange of the read state with the hub named in `hub.json`, using `token`: the device's newer entries go
    /// up, the hub's come down. Returns whether an entry of the device's state changed, so the shell reloads the Inbox
    /// and its badge. Blocking: call it off the main thread, after a sync cycle and shortly after an action. A hub
    /// that predates the route changes nothing (`false`). A failure is an error here and no sync cycle's.
    pub fn inbox_sync(&self, token: String) -> Result<bool, VaultError> {
        inbox::sync(&self.shared, &token, None)
    }

    /// `inbox_sync` for the hub address the credential was obtained for (as `sync_now_for`).
    pub fn inbox_sync_for(&self, url: String, token: String) -> Result<bool, VaultError> {
        inbox::sync(&self.shared, &token, Some(&url))
    }
}

impl Drop for VaultHandle {
    /// Stops the watcher (no batch is delivered after it returns) and drops the subscribers.
    fn drop(&mut self) {
        let watcher = lock(&self.watcher).take();
        drop(watcher);
        self.registry.clear();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod batch_tests;

#[cfg(test)]
mod fields_tests;

#[cfg(test)]
mod template_tests;

#[cfg(test)]
mod repeat_tests;
