# FFI reference

This document describes the Rust surface exposed to Swift by `crates/ffi`. The generated Swift bindings
are used by the SwiftUI iPhone app in `apple/iOS/`. The desktop apps use the Rust library directly.
Run `scripts/build-ios.sh prepare` to rebuild the editor and XCFramework, generate the bindings and
create `apple/Basa.xcodeproj`. Generated files are outputs, not sources to edit.

## 1. Rules of the surface

1. **Proc-macros only.** UniFFI uses `uniffi::setup_scaffolding!()`; there is no UDL file.
   The build is `scripts/build-xcframework.sh`, which writes `apple/Generated/basa_ffi.swift`.
2. **One object, plain records.** Access to an open workspace goes through one `uniffi::Object`, `VaultHandle`.
   Results are flat `uniffi::Record`s (no recursive types, no maps). The two payloads that follow the
   core's own churn cross as **JSON strings**: the block tree (`doc_json`) and the index mirror
   (`mirror_json`). Their JSON is defined by the core and the bridge, not by this file.
3. **Names.** Every record and enum the FFI defines is prefixed `Ffi`.
   `VaultHandle`, `VaultError` and `VaultSubscriber` are the only unprefixed names.
4. **No Markdown, no paths for the shell to parse.** The shell receives block trees, titles, icons
   and ids. Page ids are present in the index even before an `id:` is written; the index holds the id
   until the page is first written.
5. **Synchronous methods.** Methods may block on disk or CPU; the shell calls them off the main thread.
6. **Change policy.** A JSON payload may gain keys without regenerating bindings; consumers ignore
   keys they do not know. A removed or renamed key is a surface change.
7. **Free functions.** `core_version()` returns the crate version string. `fixture_page(lines)` returns
   a measurement page used by an internal benchmark, with at least the requested number of lines.
   `vault_own_file_to_read(root, name)` returns the absolute path Basa reads its file `name` from: in `.basa/`
   when it is there, else in the older folder when that was kept in place and holds it.
   `vault_own_file_to_write(root, name)` returns the path Basa writes it to, always in `.basa/`. `legacy_temp_marker()` returns the older layout's temporary-file
   marker. `legacy_folder_name()` returns the older layout's folder name.
   On Apple targets, `import_notion_vault(source, target, active_vault)` converts a Notion Markdown & CSV
   ZIP or unpacked folder into a strictly new workspace using the same importer as the CLI. It refuses
   destinations inside the active workspace if provided, even through a symbolic link. Unreadable or
   skipped content and destination filename collisions abort the import. The finished workspace is
   published by an exclusive rename; an occupied name is not replaced. The returned strings describe
   non-fatal conversion findings. This function does not open the workspace.

## 2. Rust signatures
The following signatures describe the read surface. Editing and other methods are described below.

```rust
use std::sync::Arc;

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------- errors

/// Every fallible method returns this. Variant fields cross to Swift (rich error, not `flat_error`).
/// The Rust type derives `Debug` and implements `Display` by hand (UniFFI requires both on the error of an exported
/// `Result`); `Display` is not lowered to Swift.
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
    /// A coordinated write was refused or failed (`today` when the daily note cannot be created).
    WriteRefused { message: String },
    /// A defect in the core. The message is for logs, not for users.
    Internal { message: String },
}

// ---------------------------------------------------------------- records

/// Page kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiPageKind {
    Page,
    Journal,
    Templates,
    Database,
    Canvas,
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
    /// True for a directory-only entry or a note marked as a workspace folder.
    pub is_folder: bool,
}

/// Why a page opens read-only. `code` is a stable snake_case string so a new reason does not change
/// the bindings. The codes are the closed set of `spec/FORMAT.md` LIM-6 (`core::report::ReadOnlyReason`):
/// `over_limit`, `invalid_utf8`, `frontmatter_error`, `depth_limit`, `node_limit`, `unknown_type`.
/// `message` is English text for display, passed on as the bridge's `readOnlyReason` (`spec/BRIDGE.md`, `loadPage`).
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
    /// The core block tree as JSON, with `type: "doc"`.
    pub doc_json: String,
    /// `Some` when this page cannot be edited; the field describes the reason.
    pub read_only: Option<FfiReadOnly>,
}

/// A line of a search result, split so the view can emphasize `matched`.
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

/// One page that links to the queried page.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiBacklink {
    pub source_id: String,
    pub title: String,
    pub icon: Option<String>,
    /// The text around each link, one entry per link.
    pub contexts: Vec<String>,
}

/// One page that mentions the queried page's title without linking to it.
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

/// Graph options. Defaults: `orphans` true, `tags` false, `hierarchy` false, `focus` none, `depth` 1.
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

/// A graph node with its position from the core's layout (`core::graph_layout`).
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

/// A link between two node ids. `source` and `target` are `FfiGraphNode::id` values; there is one
/// link per unordered pair.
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
    /// True when this call created the file; false when it already existed.
    pub created: bool,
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
    /// Pages (`.md`, `.canvas`), hidden paths and the trash are not listed. A page that links a file can arrive
    /// before the file does (a sync cycle adopts in any order), so a view of such a link refreshes when the file is
    /// named here.
    pub files: Vec<String>,
    pub origin: FfiChangeOrigin,
}

// ---------------------------------------------------------------- callback

/// Implemented in Swift. Registered with `VaultHandle::subscribe`.
#[uniffi::export(foreign)]
pub trait VaultSubscriber: Send + Sync {
    fn on_event(&self, event: FfiChangeEvent);
}

// ---------------------------------------------------------------- the object

#[derive(uniffi::Object)]
pub struct VaultHandle { /* private: Vault, subscriber registry */ }

#[uniffi::export]
impl VaultHandle {
    /// Opens the folder, scans it and builds the index before returning.
    #[uniffi::constructor]
    pub fn open(path: String) -> Result<Arc<Self>, VaultError>;

    /// Opens the folder with its index state under `state_root` instead of the default state directory.
    #[uniffi::constructor]
    pub fn open_in(path: String, state_root: String) -> Result<Arc<Self>, VaultError>;

    /// The index generation; it increases with every applied change batch.
    pub fn index_generation(&self) -> u64;

    /// The key of the vault's local state directory (FORMAT ST-1), stable across launches on every platform.
    pub fn state_key(&self) -> String;

    /// The sidebar tree, flat, in pre-order (see `FfiPageNode`).
    pub fn page_tree(&self) -> Vec<FfiPageNode>;

    /// Indexed notes with a Transcript toggle. The optional meetingStartedMs
    /// frontmatter field records the recording time independent of the title.
    pub fn meeting_pages(&self) -> Vec<FfiMeetingPage>;

    /// Reads one page. Stores the exact bytes in the base store before returning.
    pub fn read_page(&self, page_id: String) -> Result<FfiPageRead, VaultError>;

    /// The index mirror for the web view as a JSON array string; see section 4.2.
    pub fn mirror_json(&self) -> String;

    /// Searches titles and bodies. `limit` is the maximum number of results; 0 returns none. An empty
    /// or all-whitespace query returns none. Query syntax: words and
    /// "phrases" must all match, `-word` excludes, `#tag` requires the tag. A word also matches a title by
    /// Korean initial consonants (`ㅎㄷ` finds `현대`) or by word-boundary fuzzy matching (`jobapp` finds
    /// `Job Applications`); `spec/AGENT-API.md` 4.3 has the rules and the scores.
    pub fn search(&self, query: String, limit: u32) -> Vec<FfiSearchHit>;

    /// Pages that link to `page_id`, in the core's order, with the context of each link.
    pub fn backlinks(&self, page_id: String) -> Result<Vec<FfiBacklink>, VaultError>;

    /// Pages whose text mentions the title of `page_id` without linking to it, at most `limit`, each with its first
    /// mention. An unknown `page_id` is `PageNotFound`.
    pub fn unlinked_mentions(&self, page_id: String, limit: u32) -> Result<Vec<FfiMention>, VaultError>;

    /// The graph for `options`, with positions.
    pub fn graph(&self, options: FfiGraphOptions) -> FfiGraph;

    /// Finds or creates the daily note for `local_date` through the coordinated write path.
    /// `local_date` is the caller's local calendar date as `YYYY-MM-DD`; the core has no clock or time zone.
    pub fn today(&self, local_date: String) -> Result<FfiDailyNote, VaultError>;

    /// Registers `subscriber` and returns a token for `unsubscribe`. There is no initial event.
    pub fn subscribe(&self, subscriber: Arc<dyn VaultSubscriber>) -> u64;

    /// Removes the subscriber. An unknown or repeated token does nothing.
    pub fn unsubscribe(&self, token: u64);
}
```

## 3. Generated Swift names

The generator's Swift output follows these rules: methods and arguments are lowerCamelCase with the argument name as
its label; record fields are `var`s in lowerCamelCase; enum cases are lowerCamelCase; **error cases are
UpperCamelCase**; an object gets a `…Protocol: AnyObject, Sendable` and an `open class` conforming to it; a
constructor that is not named `new` becomes a `static func` and the class has no `init`; a foreign trait becomes a
`protocol …: AnyObject, Sendable`; a throwing method is `throws`.

| Rust | Swift in `apple/Generated/basa_ffi.swift` |
|---|---|
| `VaultHandle::open(path)` | ``public static func `open`(path: String) throws -> VaultHandle`` (the generator backticks `open`; callers write `VaultHandle.open(path:)`) |
| `index_generation()` | `func indexGeneration() -> UInt64` |
| `state_key()` | `func stateKey() -> String` |
| `page_tree()` | `func pageTree() -> [FfiPageNode]` |
| `meeting_pages()` | `func meetingPages() -> [FfiMeetingPage]` (id, title, revision?, startedMs?, createdMs). Times are Unix milliseconds. |
| `read_page(page_id)` | `func readPage(pageId: String) throws -> FfiPageRead` |
| `mirror_json()` | `func mirrorJson() -> String` |
| `search(query, limit)` | `func search(query: String, limit: UInt32) -> [FfiSearchHit]` |
| `backlinks(page_id)` | `func backlinks(pageId: String) throws -> [FfiBacklink]` |
| `unlinked_mentions(page_id, limit)` | `func unlinkedMentions(pageId: String, limit: UInt32) throws -> [FfiMention]` |
| `graph(options)` | `func graph(options: FfiGraphOptions) -> FfiGraph` |
| `today(local_date)` | `func today(localDate: String) throws -> FfiDailyNote` |
| `subscribe(subscriber)` | `func subscribe(subscriber: VaultSubscriber) -> UInt64` |
| `unsubscribe(token)` | `func unsubscribe(token: UInt64)` |
| `VaultSubscriber::on_event(event)` | `protocol VaultSubscriber: AnyObject, Sendable { func onEvent(event: FfiChangeEvent) }` |
| `FfiPageNode` | `struct FfiPageNode { id, parentId: String?, path, title, icon: String?, kind: FfiPageKind, depth: UInt32, hasFile: Bool, isFolder: Bool }` |
| `FfiPageRead` | `struct FfiPageRead { pageId, path, title, revision, docJson: String, readOnly: FfiReadOnly? }` |
| `FfiReadOnly` | `struct FfiReadOnly { code, message: String }` |
| `FfiSnippet` | `struct FfiSnippet { before, matched, after: String }` |
| `FfiSearchHit` | `struct FfiSearchHit { pageId, title: String, icon: String?, path: [String], score: Double, titleMatch: Bool, snippet: FfiSnippet? }` |
| `FfiBacklink` | `struct FfiBacklink { sourceId, title: String, icon: String?, contexts: [String] }` |
| `FfiMention` | `struct FfiMention { sourceId, title: String, icon: String?, snippet: String, block, from, to: UInt32, text: String }` |
| `FfiGraphOptions` | `struct FfiGraphOptions { orphans, tags, hierarchy: Bool, focus: String?, depth: UInt32 }` |
| `FfiGraphNode` | `struct FfiGraphNode { id, label: String, kind: FfiGraphNodeKind, pageId: String?, degree: UInt32, group: String, x, y: Double }` |
| `FfiGraphLink` | `struct FfiGraphLink { source, target: String, kind: FfiGraphLinkKind }` |
| `FfiGraph` | `struct FfiGraph { nodes: [FfiGraphNode], links: [FfiGraphLink] }` |
| `FfiDailyNote` | `struct FfiDailyNote { pageId, path: String, created: Bool }` |
| `FfiChangeEvent` | `struct FfiChangeEvent { generation: UInt64, changed: [String], removed: [String], files: [String], origin: FfiChangeOrigin }` |
| `FfiPageKind` | `enum FfiPageKind { case page, journal, templates, database, canvas }` |
| `FfiGraphNodeKind` | `enum { case page, tag }` |
| `FfiGraphLinkKind` | `enum { case link, child, tag }` |
| `FfiChangeOrigin` | `enum { case coordinated, direct, sync }` |
| `VaultError` | `enum VaultError: Swift.Error { case NotADirectory(path:), Io(path:message:), PageNotFound(pageId:), InvalidArgument(name:message:), WriteRefused(message:), Internal(message:) }` |
| `VaultHandle::open_in(path, state_root)` | ``public static func `openIn`(path: String, stateRoot: String) throws -> VaultHandle`` |
| `core_version()` | `func coreVersion() -> String` |
| `import_notion_vault(source, target, active_vault)` | `func importNotionVault(source: String, target: String, activeVault: String?) throws -> [String]` (Apple targets) |
| `fixture_page(lines)` | `func fixturePage(lines: UInt32) -> String` |
| `vault_own_file_to_read(root, name)` | `func vaultOwnFileToRead(root: String, name: String) -> String` |
| `vault_own_file_to_write(root, name)` | `func vaultOwnFileToWrite(root: String, name: String) -> String` |
| `legacy_temp_marker()` | `func legacyTempMarker() -> String` |
| `legacy_folder_name()` | `func legacyFolderName() -> String` |

Counts and the event generation are unsigned in Rust (`UInt32`, `UInt64` in Swift); the adapter converts
them to `Int` where the views want it.

## 4. Behaviour of each method

### 4.1 `open`

Scans the workspace, builds the index (ids, order and duplicate detection) and returns. A path that is a
file returns `NotADirectory`; an unreadable directory returns `Io`. The object lives until Swift releases
the last reference; its `deinit` stops the watcher and drops the subscribers.

### 4.2 `mirror_json`

A JSON array that is the `pages` value of the bridge's `mirror` message (`spec/BRIDGE.md`). The example shows the five
base keys of an entry:

```json
[{"id":"page-1","path":"Hello.md","title":"Hello","icon":null,"parent":null}]
```

- The base keys are `id`, `path`, `title`, `icon`, `parent`; `icon` and `parent` are `null`, never omitted.
- Each entry also carries `kind`, `tags`, `properties`, `extra`, `database`, `cover`, `dailyDate`, `createdAt`,
  `updatedAt`, `trashedAt`, `archivedAt`, `favorite`, `hideTasks` and `revision`, with the types listed in
  [BRIDGE.md](BRIDGE.md) under "Mirror entries". `revision` is the file's revision, and `null` for a folder-only page
  and for a file that cannot be read, including a file over the size limit.
- Order is pre-order with siblings in sibling order: the editor derives each page's order from its position among its
  siblings and replaces the whole index on every message.
- It holds the same pages as `page_tree`, folder-only pages included, with the same `id`, `path`, `title`
  and `icon`; `parent` is `FfiPageNode.parent_id`.

The shell wraps the string as `{"type":"mirror","pages": <mirror_json>}`; it does not decode it.

### 4.3 `read_page`

- `page_id` not in the index returns `PageNotFound`.
- `doc_json` is the block tree the bridge sends as `doc` (`spec/BRIDGE.md`: the bridge payload carries
  the decoded object, so the shell embeds this string as a JSON value and does not escape it again).
- A page opened read-only still returns its block tree where the mapping can produce one.
- A page with `has_file == false` (a folder-only page) returns the empty document
  (`{"type":"doc","content":[{"type":"paragraph"}]}`), `read_only: None` and the revision of zero bytes.
- The call stores the bytes it read in the base store, a write inside Basa's own hidden folder.

### 4.4 `search`, `backlinks`

Both return the core's lists unchanged. `search` order is the core's score order.

`search` calls `search_workspace`, the function behind the `search_pages` tool, so the app and an agent get one
ranking. A title that matches a word only by Korean initial consonants or word-boundary fuzzy matching adds a
fixed 7.5 to the score; `spec/AGENT-API.md` 4.3 lists the rules.

`unlinked_mentions` calls `core::links::unlinked_mentions`: the live pages other than `page_id` whose text holds the
title of `page_id` as a whole word (a Hangul title may be followed by a particle), ignoring case, outside code and outside
a link to the page; a title under three characters (two for Hangul) finds nothing. Each page appears once, with its
first mention in document order. `block`, `from` and `to` are the locator the `page.linkMention` command takes back
(BRIDGE.md): `block` indexes the top-level blocks of the page's document and `from`, `to` count Unicode scalar values in
the plain text of that block: the inline text of each paragraph, heading, toggle title and code block in it, the alt text
of an image, the name of a file, the source of a formula or raw block, one line each, joined by `\n`.

### 4.5 `graph`

- With `orphans` false, nodes of degree 0 are removed and **links are kept** if both ends survive.
  Node `degree` is the degree before filtering.
- Positions come from the core's deterministic force layout: the same index and options return the same
  positions. Coordinates are in layout units with the centroid of the nodes at the origin; the shell scales
  them to its viewport.
- The view counts what it draws and compares with `nodes.len()` and `links.len()`.

### 4.6 `today`

- Idempotent: the first call for a date creates the daily note and returns `created: true`; later calls
  return `created: false` and the same `page_id` and `path`.
- The shell passes the local calendar date, the same string the editor sends in `openToday`
  (`spec/BRIDGE.md`: "local calendar date in `YYYY-MM-DD` form"). The core never reads the clock or the
  time zone, so the result does not depend on the machine it runs on.
- A string that is not a calendar date returns `InvalidArgument { name: "local_date", … }`.
- The creation goes through the workspace's coordinated write path. A refusal returns `WriteRefused`.

### 4.7 `subscribe`

- `on_event` is called from a thread the core owns, never from inside another `VaultHandle` call on the
  caller's thread, and with no core lock held.
- Events are batches. `generation` strictly increases; a consumer that sees a gap needs no special
  handling because every event means "re-read what you show".
- The callback must return quickly. The Swift adapter hops to its own queue and does not call the
  handle inside the callback.
- A subscriber is held strongly by the handle until `unsubscribe` or until the handle is released. A
  subscriber that owns the handle makes a cycle; the adapter holds the handle weakly or unsubscribes
  explicitly.
- A change the shell made itself through `today` also produces an event (origin `Coordinated`).

## 6. Threading and lifetime

- `VaultHandle` is `Send + Sync`. Every method may be called from any thread and may block (`open`,
  `read_page`, `search`, `graph`, `today`). The shell calls them from a background executor, never from
  the main actor; the `VaultStore` methods are `async` for that reason.
- A Rust panic inside a method that returns no `Result` ends the app (the generated Swift calls it
  without a `catch`). Panics are defects, not errors; `VaultError::Internal` is for failures the core
  detected and returned.


## Editing and write methods

These signatures are implemented in `crates/ffi/src/lib.rs` and `crates/ffi/src/edit.rs`.
`PageSession` is a second UniFFI object. JSON strings contain one JSON value; bridge messages
are decoded objects at the web-view boundary, not strings inside objects. Message names and
fields are defined by [BRIDGE.md](BRIDGE.md).

```rust
impl VaultHandle {
    pub fn open_page(&self, page_id: String) -> Result<Arc<PageSession>, VaultError>;
    pub fn execute(&self, request_json: String) -> String;
    pub fn store_file(&self, name: String, bytes: Vec<u8>) -> Result<String, VaultError>;
    pub fn embed_html(&self, page_id: String, anchor: Option<String>) -> Option<String>;
    pub fn vault_root(&self) -> String;
    pub fn watching(&self) -> bool;
    pub fn reorder(&self, page_id: String, new_index: u32) -> Result<String, VaultError>;
}
impl PageSession {
    pub fn load(&self) -> Result<String, VaultError>;
    pub fn write(&self, write_json: String) -> Vec<String>;
    pub fn external_change(&self) -> Option<String>;
    pub fn patch_result(&self, to_revision: String, applied: bool);
    pub fn refresh_conflict_copy(&self, copy: String, doc_json: String) -> Result<(), VaultError>;
    pub fn keep_mine(&self, copy: String) -> Result<String, VaultError>;
    pub fn kept_aside(&self) -> Option<i64>;
    pub fn kept_aside_draft(&self) -> Option<FfiKeptAside>;
    pub fn restore_kept_aside(&self) -> Result<String, VaultError>;
    pub fn restore_kept_aside_at(&self, expected_ms: i64, expected_digest: String) -> Result<String, VaultError>;
    pub fn discard_kept_aside(&self) -> Result<(), VaultError>;
    pub fn discard_kept_aside_at(&self, expected_ms: i64, expected_digest: String) -> Result<(), VaultError>;
}
```

### Arguments, results and errors

All methods may be called from any thread; the Swift adapter calls blocking operations off the
main actor, including every write. `String` arguments below are ordinary strings unless described
as JSON. `Result` errors are the existing `VaultError` variants in §2: `NotADirectory { path }`,
`Io { path, message }`, `PageNotFound { page_id }`, `InvalidArgument { name, message }`,
`WriteRefused { message }`, and `Internal { message }`. Invalid input uses `InvalidArgument`,
unknown page ids use `PageNotFound`, I/O failures use `Io`, and refused coordinated writes use
`WriteRefused`; detected internal failures use `Internal`. Methods without a `Result` report
failure in their specified return channel, not as a thrown `VaultError`.

| Method | Arguments and return |
|---|---|
| `open_page` | `page_id` is the indexed page id. Returns a session bound to that page or `VaultError`; subsequent session methods operate on that page. |
| `execute` | `request_json` is the bridge `execute` object: `{"type":"execute","commandId":string,"commands":Command[],"bases":{[pageId]:string|null}}`. Returns a JSON `commandResult` object `{"type":"commandResult","commandId":string,"ok":boolean,"failedIndex"?:number,"error"?:string,"revisions":{[pageId]:string},"writePaths":string[]}`. `writePaths` contains landed workspace-relative paths, including writes before a refusal. Commands run in order and stop at the first refusal; prior commands remain applied. Failure is in `commandResult`, not a thrown error. |
| `store_file` | `name` is the attachment name and `bytes` are raw bytes, not base64 or JSON. Returns a JSON `FileMeta` object `{"id":string,"name":string,"type":string,"size":number,"createdAt":number}` (the `FileMeta` type of [core.ts](../crates/wasm/js/core.ts)), or `VaultError`. |
| `embed_html` | `page_id` and nullable `anchor` select a page and optional anchor. Returns the raw HTML string, not JSON; `None` means no HTML is available. The bridge wraps it as the `pageHtml` reply `{"html":string|null}`. Raw HTML in the document is escaped by the core renderer. |
| `vault_root` | No arguments. Returns the workspace-root path as a raw string, not JSON. |
| `watching` | No arguments. Returns a boolean, not JSON: true when the filesystem watcher is running. `subscribe` still returns its token if watcher startup fails; `watching()` reports false so the shell can show that live refresh is off. Before subscription it is false. Coordinated local events may still be delivered. The watcher failure is logged, not returned. |
| `reorder` | `page_id` identifies the moved page; `new_index` is the zero-based index among its siblings. Returns a JSON object `{"revisions":{[pageId]:string}}` for pages changed by the reorder, or `VaultError`. The operation follows FORMAT KEY-10 under the workspace lock. |
| `load` | No arguments. Returns bridge `loadPage` JSON: `{"type":"loadPage","pageId":string,"revision":string,"doc":DocNode,"readOnly":boolean,"readOnlyReason"?:string,"conflictCopies"?:string[],"generation":number}`, or `VaultError`. The revision identifies file bytes, not the serialized tree. |
| `write` | `write_json` is bridge `write` JSON: `{"type":"write","requestId":string,"pageId":string,"baseRevision":string,"blocks":[{"id":string,"node":DocNode}],"order"?:string[],"docAttrs"?:object}`. Returns an array of JSON strings: first an `ack` with `requestId`, `ok`, `outcome` (`applied`, `merged`, `conflict`, or `rejected`), and applicable `revision`, `error`, `code`, `conflict: {"file":string|null}`, and on a kept-aside refusal `keptAside: true`, `keptAsideUpdated`, and `keptAsideAt` (the kept draft's identity); a merged result is followed by a `patch` or a `reload` instruction (below) if no patch can be built. Errors and refusals are reported by the false ack. Only one write is in flight per page. |
| `external_change` | No arguments. Returns a bridge `patch` JSON string `{"type":"patch","pageId":string,"fromRevision":string,"toRevision":string,"ops":PatchOp[],"docAttrs"?:object}`, a `reload` instruction if a patch cannot express the change, a `conflictCopies` update `{"type":"conflictCopies","copies":string[]}` when only the copies changed, or `None` when there is no message. `PatchOp` is `{"op":"replace","id":string,"node":DocNode}`, `{"op":"insert","id":string,"after":string|null,"node":DocNode}`, or `{"op":"delete","id":string}`. |
| `patch_result` | `to_revision` is the revision of the offered patch and `applied` is the editor's boolean `patch` reply. Returns unit, not JSON. Advance the session baseline only when the editor applied the matching patch. |
| `refresh_conflict_copy` | `copy` is the conflict-copy path from the conflict ack; `doc_json` is the whole current `DocNode` JSON from bridge `conflictState.doc`, including edits made after submission. Returns unit or `VaultError`; the host replies to `conflictState` with `{"ok":boolean,"file":string|null}`. |
| `kept_aside` | When the newest document kept aside for this page was written, in milliseconds since the epoch, or `None` when there is none (EDIT-PROTOCOL 3.2, `keptAside`). |
| `kept_aside_draft` | The newest kept-aside draft's timestamp and content digest (`FfiKeptAside`), read under the vault lock. |
| `restore_kept_aside` | Writes the newest kept-aside document as the page on the revision it was built on, so the workspace merges it with what the file got since or keeps it as a conflict copy; removes the document once the workspace holds it, and returns a fresh bridge `loadPage` JSON. A `write_back` refusal or a workspace rejection is a `VaultError`, and the document stays. |
| `restore_kept_aside_at` | Same as `restore_kept_aside`, but only when `expected_ms` and `expected_digest` are still the newest draft's exact identity; a replaced draft is refused and kept. Selection, comparison, write and removal run under one vault guard. |
| `discard_kept_aside` | Deletes the newest kept-aside document of this page. |
| `discard_kept_aside_at` | Deletes the kept-aside document only when `expected_ms` and `expected_digest` are still the newest draft's exact identity; a changed draft is refused and left in place. |
| `keep_mine` | `copy` is the conflict-copy path. Writes that copy as the page through the coordinated write path and returns a fresh bridge `loadPage` JSON for the resulting page, or `VaultError`; the host delivers that load. |

`external_change` has no error return: its `None` is not a diagnostic error channel. The `reload` instruction is
`{"type":"reload","reason":string}`; it is internal to the shell and is not a bridge message. The shell answers it by
sending a fresh `loadPage` from `load`.

A session on a folder-only page (`has_file == false`) loads the empty document, editable, at the
revision of zero bytes. Its first `write` creates `<folder>.md` beside the folder (the folder's path and
`.md`) through the coordinated write path with no base revision: the file holds the typed content, the
page's `id:` and the `order:` key the page already had (FORMAT ID-4, ID-5). The index then lists one file
page with the same id, `has_file == true`, and the subpages stay its children; later writes are ordinary.
If the file cannot be created, the write is refused with the workspace's own outcome (`exists` when `<folder>.md`
appeared meanwhile, `io` when the folder is read-only) and the session stays as it was.

### Session state, mirror and threading

The session keeps the exact base bytes it read in memory and does not read them back from the base store by revision.
For a merged write it retains the incoming version, acknowledges that revision, and then emits the patch to the
file's revision. A false ack never advances the editor baseline. A conflict makes the editor read-only until a new
`loadPage`; the shell refreshes the conflict copy from `conflictState` before reload.

`read_page` returns the core block tree unchanged. The mirror returned by `mirror_json` carries the metadata keys
listed in section 4.2; the whole mirror is replaced on every message and sibling order follows entry order.

`Shared.vault` is one `Mutex<Vault>`. It is held across a write that may wait up to 10 seconds for the workspace lock;
reads that need the mutex queue behind that write. Swift calls writes off the main actor, and also calls potentially
blocking reads off the main actor. Subscriber callbacks remain on the delivery thread and run with no core lock held.

### Personal tasks and workspace settings

`personal_tasks() -> FfiPersonalTasks` reads `Basa Tasks/` (FORMAT.md): the tasks in their order and the list names.
`personal_save(before, after)` writes what differs between the two. Both may hold only the tasks concerned; a task
in `before` alone is deleted. A task or the lists that no longer match `before` on disk refuse the whole save
(`WriteRefused`). The free functions `personal_new(title)`, `personal_toggled(task)` and
`personal_rescheduled(task, due, minutes)` return the changed task and write nothing. `quick_due(text, today)` reads a
date at either end of a quick entry, in English or Korean, or returns `None`.

`workspace_settings() -> FfiWorkspaceSettings` reads the shared name, icon, color and Home sections of
`Basa Workspace/`; `None` is a setting nobody chose. `save_workspace_settings(before, after)` writes each setting that
differs and refuses one another device changed since `before` was read. Keep the Home section ids you do not know.

Neither set of files produces an `FfiChangeEvent` for a page: read them again after a save and after a sync cycle.

### Quick capture

`capture(id, title, text, task, now, parent_id) -> bool` writes a new page with literal text as a note or
an unchecked task. A `None` parent creates a top-level page. A specified parent must still exist and not be
in Trash; a missing destination never redirects the capture to the top level.
`now` is milliseconds since the Unix epoch. Each queued capture owns a fresh page ID.
The method returns `true` after writing the page and body together and publishing the change, or `false` when
that ID already exists. Redelivery must not overwrite a later edit. Empty or NUL-containing text is refused.

### Markdown export and copy

`export_markdown(page_id: String, destination_dir: String) -> Result<String, VaultError>`
returns the path of a newly created Markdown file, or a folder containing the Markdown and an
`attachments/` directory when the page references attachments. Existing destination names are
never overwritten; numeric suffixes distinguish exports. The destination must be outside the workspace.
The page file is copied unchanged when it has no attachments. For attachment exports, only attachment
destinations in the copied Markdown are rewritten.

`page_markdown(page_id: String) -> Result<String, VaultError>` returns the stored Markdown body
without its frontmatter block. Both methods refuse unknown, trashed and folder-only pages with
`PageNotFound`; filesystem errors return `Io`. They do not write to the workspace.

### Tags, tasks and favorites

Four reads on `VaultHandle`, pure over the index, no `Result`. The commands that change what they list are
`page.setFavorite`, `page.setHideTasks` and `task.setChecked` of `execute` ([BRIDGE.md](BRIDGE.md), the command table).

```rust
impl VaultHandle {
    pub fn tags(&self) -> Vec<FfiTag>;
    pub fn pages_with_tag(&self, tag: String) -> Vec<FfiPageRef>;
    pub fn tasks(&self) -> Vec<FfiTask>;

    /// Returns no revision if the checkbox has moved or changed.
    pub fn task_revision(&self, task: FfiTask) -> Option<String>;
    pub fn favorites(&self) -> Vec<FfiPageRef>;
}
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiTag { pub name: String, pub count: u32 }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiPageRef {
    pub id: String, pub title: String, pub icon: Option<String>, pub path: Vec<String>, pub updated_at: f64,
}
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiTask {
    pub page_id: String, pub page_title: String, pub page_icon: Option<String>, pub index: u32,
    pub text: String, pub due: Option<String>, pub remind_at: Option<String>, pub tags: Vec<String>,
    pub checked: bool,
}
```

| Method (Swift) | Behaviour |
|---|---|
| `tags()` / `tags() -> [FfiTag]` | `core::tags::collect_tags` over the pages that are not trashed, not inside a trashed page, not archived and not inside an archived page. A page's tags are its `tags:` property and the `#tags` in its text, without duplicates. `count` is the number of such pages that carry exactly that tag, the count of the agent door's `list_tags`; a page tagged `project/garden` does not count for `project`. Tags that differ only in case are one tag, named by the first spelling met in path order. Sorted by name ignoring case. |
| `pages_with_tag(tag)` / `pagesWithTag(tag:) -> [FfiPageRef]` | The pages carrying `tag` or a subtag of it (`tag_matches`: `project` finds `project/garden`, case ignored, `projects` does not match), most recently updated first, then by path. An unknown tag gives an empty list. |
| `tasks()` / `tasks() -> [FfiTask]` | `core::tasks::collect_tasks`: the tasks of every page that is not trashed, archived or hiding its tasks (`hide_tasks` on it or an ancestor), page by page in the core's path order and in document order inside a page. `index` is the task's position in its page, the `index` of `task.setChecked`; `text` is the task's first paragraph as plain text, trimmed, without the selected due marker and date when present; `due` is that date as `YYYY-MM-DD` or `None`, and `remind_at` is the `HH:MM` local time written after it or `None`, cut from `text` as well (FORMAT TASK-1–4). `index` counts every checkbox item of the page, but the items of a checklist (a `+` list, FORMAT TASK-7) are not listed, so the indexes of the listed tasks can skip numbers. `tags` is the task's own `#tags` followed by the page's `tags:` property, without duplicates, `[]` when there are none (FORMAT TASK-5); the `#tags` of other tasks on the page are not included, and `text` keeps the task's own tags. `page_title` is the display title. A task inside a table cell is listed and counted in the index, and `task.setChecked` refuses it with `unsupported_task`. Pages the core holds no block tree for (over a limit) have no tasks here. |
| `reminders()` / `reminders() -> [FfiTask]` | Unchecked tasks with a reminder time, including tasks hidden from the Tasks list. Trashed, archived and template pages are excluded (FORMAT TASK-8). |
| `favorites()` / `favorites() -> [FfiPageRef]` | The starred pages (`favorite:` holds a valid key, FORMAT FAV-1) that are not in the trash nor inside a trashed page, in favorite order: key in byte order, equal keys by `id` (FAV-2). |

`FfiPageRef.path` is the titles of the ancestors, the top-level page first, the page itself excluded, as
`FfiSearchHit.path` (and not the workspace-relative file path of `FfiPageNode.path`). `updated_at` is milliseconds since
the epoch, the unit of `PageMeta::updated_at`. Swift names: `FfiTag { name: String, count: UInt32 }`,
`FfiPageRef { id, title: String, icon: String?, path: [String], updatedAt: Double }`,
`FfiTask { pageId, pageTitle: String, pageIcon: String?, index: UInt32, text: String, due: String?,
remindAt: String?, tags: [String], checked: Bool }`.

`VaultHandle.execute` and `bases`: a command's page absent from `bases` is written against the file's current
revision; see [BRIDGE.md](BRIDGE.md) under `Command`.

### Trash

One read on `VaultHandle`, pure over the index and the journal, no `Result`. What acts on the trash is `execute`:
`page.trash`, `page.restore`, `page.deleteForever` and `trash.empty` ([BRIDGE.md](BRIDGE.md), the command table).

```rust
impl VaultHandle {
    pub fn trash(&self) -> Vec<FfiTrashedPage>;
}
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiTrashedPage {
    pub id: String, pub title: String, pub icon: Option<String>, pub path: String,
    pub trashed_at: f64, pub restore_to: Option<String>,
}
```

`trash()` / `trash() -> [FfiTrashedPage]` lists the pages directly in `.trash/` (the pages that were trashed
themselves; what went with one is restored and deleted with it), newest first, equal times by path. `title` is the
display title, `path` the path in `.trash/`, `trashed_at` milliseconds since the epoch: the commit time of the journaled
move into the trash while the journal has it (seven days), else the file's modification time. `restore_to` is the
display title of the parent a restore would put the page under, `nil` for the top level, which is also what a page with
no journal record gets. Swift: `FfiTrashedPage { id, title: String, icon: String?, path: String, trashedAt: Double,
restoreTo: String? }`. The change events of these commands name the pages whose paths changed in `changed` and the
pages that are gone (`page.deleteForever`, `trash.empty`) in `removed`.

### Files

One read on `VaultHandle`, no `Result`: the files of the workspace that are not pages, for the Files screen.

```rust
impl VaultHandle {
    pub fn list_files(&self) -> Vec<FfiVaultFile>;
}
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiVaultFile {
    pub path: String, pub size: u64, pub modified_at: f64, pub linked_from: Vec<FfiPageRef>,
}
```

`list_files()` / `listFiles() -> [FfiVaultFile]` walks the workspace folder, reading metadata only (it opens no file and
holds the workspace lock only to read the index), and lists every file that is not a page (`.md`, `.canvas`), not hidden
(a name starting with a dot, at any depth), not in `.trash/` and not a temp file; a symbolic link is not followed.
These are the paths the change events name in `files`. The list is sorted by path; a root that cannot be read gives an
empty list. `path` is workspace-relative and `/`-separated, the `fileId` of an image or attachment block, `modifiedAt` is
milliseconds since the epoch. `linkedFrom` holds the pages outside the trash whose image or attachment blocks name the
file, by title ignoring case, then by id. The store of a new file is `store_file`, not this read.

### Move and copy

No new method: `page.move` and `page.duplicate` run through `VaultHandle.execute` ([BRIDGE.md](BRIDGE.md), the command
table), one `Vault` call under the workspace lock each, in order with the other commands of the batch. The sidebar's
Move To… sends `{"type":"page.move","id":…,"parentId":…|null}` (an optional `index`) and Duplicate sends
`{"type":"page.duplicate","id":…,"newId":…,"now":…}` with an id the host generated as for `page.create`, both with
`"bases": {}`. A later command of the same batch may name the copy (`newId`) or the moved page.

`commandResult.writePaths` has the workspace-relative path of every page the command wrote: the moved page's new path and
the pages whose links were rewritten, or the path of every copy (the pages of a copy are created, and the pages that
now resolve to a copy are rewritten). `revisions` has the revision of each of those pages; for a copy it is where the
ids the workspace drew for the subpages appear. A refusal is `ok: false` with `failedIndex` and the message in `error`;
nothing of that command has happened. The change event's `changed` names the page, everything below it (their paths
changed, or they are new) and the pages written. Both calls scan the workspace again under the lock, as `rename` and
`reorder` do.

### Repeating templates

No new method: `templates.runDue` runs through `VaultHandle.execute` ([BRIDGE.md](BRIDGE.md), the command table) with
`"bases": {}`. The shell sends `{"type":"execute","commandId":…,"commands":[{"type":"templates.runDue",
"today":"YYYY-MM-DD","now":…,"tzOffsetMinutes":…}],"bases":{}}` with the local day of the device. The command names no
page, so no entry of `bases` is read for it. The workspace draws the ids of the pages it makes (`Vault::next_page_id`,
public for this) and takes the lock for each copy, as `page.createFromTemplate` does; a copy writes its subpages before
the page that carries the marker (`CopyTarget::Into`).

`commandResult` has one more member for a batch that holds the command: `repeat`, absent for every other batch, else
`{"made":[…],"recorded":[…],"skipped":[…],"failed":[…],"repeatOrphans":[…]}` as BRIDGE.md describes it. It is present
when a step fails too (`ok: false`, `error` the first failed step), so a caller sees what was made before the failure;
a refusal of the command itself (`invalid_date`) has no `repeat`. `writePaths` and `revisions` have the made pages and
the template, which `repeat-last` was written on; the change event's `changed` names them and everything below the
made pages.

### Version history and the agent inbox

Five methods on `VaultHandle`. The reads take the workspace lock and write nothing; the two writes are coordinated writes
with writer `app`, and each publishes a `Coordinated` change event whose `changed` is the page.

```rust
impl VaultHandle {
    pub fn page_versions(&self, page_id: String) -> Result<Vec<FfiVersion>, VaultError>;
    pub fn page_diff(&self, page_id: String, from_revision: Option<String>, to_revision: Option<String>)
        -> Result<FfiPageDiff, VaultError>;
    pub fn restore_version(&self, page_id: String, revision: String) -> Result<String, VaultError>;
    pub fn restore_version_if_current(&self, page_id: String, revision: String, expected_current: String) -> Result<String, VaultError>;
    pub fn revert_change(&self, page_id: String, old_revision: Option<String>, new_revision: String)
        -> Result<FfiRevertOutcome, VaultError>;
    pub fn agent_changes(&self, since_ms: u64) -> Vec<FfiAgentChange>;
}
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiVersion {
    pub revision: String, pub t_ms: u64, pub writer: String, pub source: FfiVersionSource, pub kind: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiVersionSource { Current, Change, Snapshot }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiPageDiff { pub frontmatter: Vec<FfiKeyChange>, pub hunks: Vec<FfiHunk>, pub identical: bool }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiKeyChange { pub key: String, pub old: Option<String>, pub new: Option<String> }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiHunk { pub old_start: u32, pub new_start: u32, pub lines: Vec<FfiDiffLine> }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiDiffLine { pub kind: FfiDiffKind, pub text: String, pub changed: Vec<FfiRange> }
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiDiffKind { Context, Added, Removed }
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiRange { pub start: u32, pub end: u32 }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiRevertOutcome { pub revision: String, pub against: String }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAgentChange {
    pub page_id: String, pub title: String, pub path: String, pub t_ms: u64,
    pub writer: String, pub kind: String, pub old_revision: Option<String>, pub new_revision: Option<String>,
}
```

| Method (Rust / Swift) | Behaviour |
|---|---|
| `page_versions` / `pageVersions(pageId:)` | The versions of the page whose bytes can be read, the file now first (`source: Current`), then the others newest first by `t_ms`. Sources: the journal's committed changes of the page's path (and of the paths it had before a move the journal records) whose new revision the base store still holds (`Change`, 30 days of base store inside the journal's 7 days); the page's history snapshots (`Snapshot`). One entry per revision: the file now, else the newest journal line, else the snapshot. `writer` is the journal's, empty for a snapshot or a file written directly; `kind` is `applied`, `merged`, `created`, `snapshot`, or `direct` (the file now, unknown to the journal). A snapshot's `t_ms` is when it was replaced. `PageNotFound` for an unknown page or a folder-only page. |
| `page_diff` / `pageDiff(pageId:from:to:)` | The difference from `from_revision` to `to_revision`. `from_revision == None` is an empty file (a page an agent created: every line is added); `to_revision == None` is the file now. Either revision is any version `page_versions` lists, or a revision the base store holds. `frontmatter` is the keys whose value text differs (`old == nil`: added, `new == nil`: removed), in the old file's key order and then the added keys; a frontmatter whose keys cannot be split is one entry with key `frontmatter`. `hunks` is the body as a line diff with three lines of context, line numbers 1-based within the body; a modified line pair carries `changed` ranges in UTF-16 offsets of its `text`, a wholly added or removed line none. Line endings and a byte-order mark are not compared, so a difference only in them is `identical`. A revision that is stored nowhere is `PageNotFound { page_id }`. |
| `restore_version` / `restoreVersion(pageId:revision:)` | Writes the bytes of `revision` as the page's whole file, built on the file's current revision, snapshotting what it replaces. Returns the new revision. A revision whose bytes are gone, a read-only page, or a failed write is `WriteRefused { message }`; an unknown page is `PageNotFound`. The restore is itself a version. |
| `restore_version_if_current` | The same restore, but only when the file is still at `expected_current`, the revision the person reviewed; a changed page is `WriteRefused` with no write and no snapshot. The check and the write's base use the same read under the vault lock. |
| `revert_change` / `revertChange(pageId:old:new:)` | Undoes the change `old_revision` → `new_revision` on the file as it is now, with a three-way merge whose base is `new_revision`, ours the file now and theirs `old_revision`: edits made after the change stay. Returns an `FfiRevertOutcome`: `revision` is the file's revision after the revert, and `against` is the revision of the file the revert was built on, read under the workspace lock (when another process wrote before the revert landed, the file it found then); undoing the revert is `revert_change(against, revision)`. `old_revision == None` (the change created the page) is refused with a message that says to trash the page; an edit since in the same place is refused with a message that quotes the conflicting text, and no conflict copy is written. Every refusal is `WriteRefused { message }` and changes nothing. |
| `agent_changes` / `agentChanges(since:)` | Journal commits at or after `since_ms` whose writer is not `app`, of kind `applied`, `merged` or `created` (not a conflict copy, a deletion, or the `created` half of a move), for a path that is a page in the index now, newest first. A creation has `old_revision == nil`. The journal keeps 7 days, so nothing older appears. `title` is the page's display title now; a page that has since moved is not listed. |

Swift: `FfiRevertOutcome { revision, against: String }`.

### Inbox read state

Four methods on `VaultHandle` keep what the person did with the Inbox's changes, on this device and on the hub
(`crates/ffi/src/inbox.rs`, `basa_sync::inbox`). The state is one entry per change, keyed `<page id>@<new revision>`
(the key of `FfiAgentChange`): `Read`, `Unread` or `Cleared`, the latest action on it. A change with no entry is
unread; `Read` and `Cleared` count as read, and `Cleared` hides the change from the list. The device's copy is
`<state>/inbox-state.json` (FORMAT ST-2); the hub's is a map of the same shape that it merges per key and never
replaces (an incoming entry wins only with a strictly greater Lamport number `l`), reached by `GET` and `POST
/v1/inbox` with a device token. An entry is forgotten 30 days after the change it names.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum FfiInboxState { Read, Unread, Cleared }
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiInboxEntry { pub key: String, pub state: FfiInboxState, pub change_ms: u64 }
impl VaultHandle {
    pub fn inbox_state(&self) -> Result<Vec<FfiInboxEntry>, VaultError>;
    pub fn inbox_mark(&self, keys: Vec<String>, state: FfiInboxState) -> Result<(), VaultError>;
    pub fn inbox_import(&self, entries: Vec<FfiInboxEntry>) -> Result<bool, VaultError>;
    pub fn inbox_sync(&self, token: String) -> Result<bool, VaultError>;
    pub fn inbox_sync_for(&self, url: String, token: String) -> Result<bool, VaultError>;
}
```

| Method | Does |
|---|---|
| `inbox_state` | The device's entries without the expired ones. |
| `inbox_mark(keys, state)` | The person's action on the changes named by `keys`, merged into the stored file under the core's own lock with one new Lamport number, so a state the hub delivered meanwhile is never overwritten by a copy the shell made earlier; the shell sends actions, never a whole state. `change_ms` of an entry is the journal's time of the change, or now for a key the journal does not list. A key that is not `<page id>@<64 lowercase hex>` is `InvalidArgument`, and nothing is written. "Keep all" must name only the changes that are listed and not `Cleared`: marking a cleared key `Read` shows it again on every device. |
| `inbox_import(entries)` | Takes an older store's state in with `l = 0`, so every later action on any device beats it. It does something only while this device has no `inbox-state.json`, and then returns `true`; the caller removes its own copy after it returns. An expired entry is not imported. |
| `inbox_sync(token)` | One exchange with the hub named in `hub.json`: `GET`, then `POST` of the entries the hub lacks or holds with a lower `l` (4,000 per request), then the hub's map is merged into the file as it is by then. The request names the `ETag` of the map the last exchange ended with, held in memory per handle. Returns whether an entry changed, so the shell reloads the Inbox and its badge: the exchange produces no change event. It is not a part of `sync_now`: a sync hold does not stop it, and its failure is an error of this call and never a failed cycle. Call it off the main thread after each cycle and shortly after an action. A hub that answers `404` (it predates the routes) changes nothing and returns `false`; `InvalidArgument` for no stored hub or an empty token, `Io` when the hub cannot be reached or refuses the token. |
| `inbox_sync_for(url, token)` | `inbox_sync` for the hub address the credential was obtained for, `InvalidArgument` when `hub.json` names another (as `sync_now_for`). |

The hub accepts an `l` only up to 2^20 above its own counter (and never above 2^52), and the counter rises only with
an entry the hub stores, so no request can push it out of reach of later actions; an entry carried over with `l = 0` is
never affected. A device ignores a counter or an entry above 2^52. At 20,000 entries the hub and the devices keep the
ones whose change is newest and drop the oldest, and no request is refused for it; a request of more than 4,000 entries
is refused whole (`inbox_sync` sends in several). The device sends the `ETag` of the last answer it held in memory, so an
unchanged map is not sent again.

A state file that cannot be used does not stop anything. A hub moves an unreadable file or one of an unknown version aside
as `inbox.json.corrupt-<ms>` and starts empty, and the devices fill it again from their own copies. A number above 2^52 in
either file is dropped when the file is read. To start over by hand, stop the hub and delete `<hub state>/sync/inbox.json`,
and delete `inbox-state.json` in each device's state directory: every change is unread again, and nothing else is lost.

Limits: a reverted change syncs as plain `Read`, since the revert itself is a page change; a revision that one device
never listed stays unread there after another device marked everything read; and a page written by an adopt that merged
locally has a revision only that device has, so its key is that device's.

### Assistant

The in-app assistant (`crates/ffi/src/assistant.rs`, `basa_vault::assistant`). Records and enums are in that file; its
calls throw `FfiAssistantError`: `NotSetUp`, `Cancelled`, `Provider`, `EditNotFound`, `Stale` or `Vault`, each message
fit to show. The calls that ask a model (`assistant_check`, `assistant_ask`, `assistant_upkeep_run`) block until it has
answered, so they are made off the main thread; the workspace is never locked while a model is asked.

A model is a server with the OpenAI chat API (Claude's own API at `api.anthropic.com`), or a program on a computer:
Codex, Claude Code, omp, pi, or one the person enters. A key is passed with each call and never stored. Plain HTTP is
accepted only for this computer, private and link-local addresses and `.local` names, and never together with a key;
redirects are not followed. A program runs in an empty temporary folder and is not told where the workspace is. The known ones
run without hooks, plugins and MCP servers: Claude Code, omp and pi without tools, Codex in its read-only sandbox with its
tools switched off. The model may request a scoped lookup or propose an action. Only the workspace applies changes,
under `basa-agent`. A note, a quoted example or model prose cannot grant a tool permission.

Each send has a fresh `request_id` within a stable `conversation_id`. Pass the current prompt, page, explicit
connections, selection, workspace and calendar scope, account generation and edit mode, not a transcript.
`reply_to` identifies an earlier request. Earlier chat search is opt-in (`use_earlier`); `excluded_fact_ids` omits
individual saved details. Never restore authority from history. A `page_authored` conversation stays review-only.
Changing accounts or narrowing access cancels the outstanding send. Keep credentials outside local conversation state.

Use `outcome` to distinguish an answer, a request for scope or clarification, no matches, incomplete work,
review, applied, partial and failed results. `pages_read` records supplied/read pages; `citations` identifies
references supporting the answer. `assistant_page_ref` resolves a current navigation target, not a grant.
The absence of an edit on an informational turn is not a warning.

A program the person enters (`command`) is started directly, never through a shell, by its full path or by a bare name
found in the usual install folders. It has the person's own rights on the computer; Basa grants it nothing beyond them.

- `CustomAcp` speaks the [Agent Client Protocol](https://agentclientprotocol.com), version 1, over standard input and
  output. Basa offers it no files, terminals or MCP servers and turns down each permission it asks for. Every question is
  a session of its own, which the program may keep in its own history. Its models are the session's `model` option. omp is
  used the same way.
- `CustomCli` gets the whole prompt on standard input and answers on standard output; an exit status other than 0 is an
  error. `{model}` in an argument stands for the model. A model without that place for it, or the place without a model, is
  refused.

[Orca](https://orca.dev/docs/cli/reference) is a place to choose a program from, not one that answers: it runs agents in
its own app, with their tools. Basa asks a running Orca which agents it offers (`orca status`, `orca agent installed`;
`orca-ide` on Linux), and starts the chosen one itself in the way above, without tools. Of Orca's answer it uses only the
ids it knows and names of models, never a path or an argument. With `via_orca`, the check and every question first ask
Orca again, and fail when it is closed or no longer offers the agent. Basa never opens Orca or sends it a prompt. The
check of Codex or Claude Code then lists the models with `orca agent models`, for which Orca may start the agent.

Without Orca, the check asks the program itself: `codex debug models`, or the reply of Claude Code to `initialize`, which
comes before any prompt. One that does not answer with a list is still `Ready`, and the message says why there is none.

A choice that cannot be used is an error; Basa never answers with another model or program instead.
Codex is not asked at all when its list of features cannot be read, as its tools could then not be switched off.

`Ready` with a message other than `Ready.` is a program that is there and signed in, but whose chosen model or answer is
not proven yet: show the message. A shell in Rust gets this and whether Orca was the one to refuse as flags from
`assistant_check_detail`, and asks `assistant_upkeep_due` before it loads a model for upkeep. Neither is exported.

| Method | Does |
|---|---|
| `assistant_config()`, `assistant_set_config(config?)` | The chosen model for this workspace on this device; `None` turns the assistant off. Storage only, except that a change stops every running request. |
| `assistant_agents()` | A function of its own, not of the workspace: the agent programs Basa knows and where each is. Starts none of them. Orca has no `provider`, as it only offers other agents. Empty on a phone. |
| `assistant_orca_agents()` | Also not of the workspace: whether Orca runs, and which of its agents Basa can use. Blocks until Orca has answered. |
| `assistant_check(config, api_key?)` | Whether the model can be used, and the models the server or program offers. Starts a program without asking it anything; a `CustomCli` program is only looked for. |
| `assistant_ask(config, request, api_key?)` | Save the open editor and flush the draft first. Send its `draft_generation` to consume only that draft. Only directly authorized existing text can be saved immediately; all other actions require review. |
| `assistant_events(request_id, after_seq)` | Ordered updates for a live request. Advance the watermark to the last `seq`. Append `Delta` to the provisional answer; `Reset` replaces it. Discard previews on error or cancellation. The final reply and its non-text `steps` are authoritative even if no poll ran. |
| `assistant_cancel(request_id)` | Stop before saving. `false` means too late or not running; early cancellation is remembered for the pending start. Upkeep retains earlier completed pages. |
| `assistant_history`, `assistant_conversation`, `assistant_search_history`, `assistant_delete_conversation`, `assistant_import_conversation` | Local conversations, not synced pages. Imported transcripts without trusted provenance are for display only. Removing a conversation does not undo changes. |
| `assistant_draft`, `assistant_save_draft`, `assistant_context` | Restore unsent text separately from history. Inspect the context before sending. |
| `assistant_facts`, `assistant_fact_preview`, `assistant_remember`, `assistant_correct_fact`, `assistant_pause_fact`, `assistant_forget_fact` | User-controlled local details. A detail derived from a page still needs access to that page. |
| `assistant_edits(page_id?)` | The actions, newest first, each with its diff and, in `problem`, why it cannot be accepted or undone now. |
| `assistant_accept(edit_id)`, `assistant_undo(edit_id)` | Apply or undo a reviewed action. Move to Trash always requires review. Undo restores the original entry or reports a conflict, never silently chooses another destination. The assistant cannot permanently delete. |
| `assistant_dismiss(edit_id)`, `assistant_mark_seen(edit_ids)` | Decline a proposal or clear a completed card without discarding its inverse; record that actions have been seen. |
| `review_feed(since_ms)`, `review_detail(id)`, `review_mark(ids, state)` | Inbox uses tagged journal or assistant action IDs. Apply each mark to its proper store; handle per-item errors. Local action records are not synced as revision keys. |
| `assistant_filing_preview(conversation_id)`, `assistant_save_conversation(conversation_id, local_date)` | Preview then explicitly file committed exchanges under Sources. Repeating the call appends only new turns. |
| `assistant_upkeep_rules()`, `assistant_set_upkeep(scope, on?)`, `assistant_upkeep_on(page_id)` | Where the assistant may look after pages on its own: the workspace, a page with everything under it, or one page. The nearest switch decides, and without any it is off. |
| `assistant_upkeep_run(config, request_id, api_key?)` | Looks at up to ten pages that changed since the last run where upkeep is on, and leaves proposals. It never writes to a page, sends no page whose switch is off, also when it is turned off during the run, and asks no model when nothing changed. Stopped or failing after its first page, it returns what it has with the reason in `notices`; it throws only with nothing to show. |

### Hub sync

`VaultHandle` exposes the following sync methods; the records are in `crates/ffi/src/hub_sync.rs`.

| Method | Does |
|---|---|
| `sync_configure(hub_url, device_name)` | Writes `<state>/sync/hub.json`. The URL must be HTTPS, or `http://127.0.0.1[:port]`, and the device name must not be empty; a refused URL or name writes nothing and is `InvalidArgument`. The token is not stored here. |
| `sync_config() -> FfiHubConfig?` | The stored hub `url` and `device` name, or `None` before `sync_configure`, so the app keeps them in one place. Throws `Io` when the file cannot be read. |
| `sync_now(token) -> FfiSyncReport` | Runs one `basa_sync::cycle` on this handle's workspace with `token`. Blocking: call it off the main thread. The workspace mutex is held only to copy the index and for each adopt write, never across network I/O. |
| `sync_status() -> FfiSyncReport?` | The last report of this handle, from memory; `None` before the first cycle. |
| `sync_check_device(url, token)` | Verify the device credential without exchanging files or changing configuration. |
| `sync_mobile(url, token) -> FfiSyncReport` | Sync with the configured hub, leaving non-page files over 15 MiB on demand. The URL must match the stored address. |
| `sync_large_files() -> [FfiLargeFile]` | List the last mobile catalog (`path`, `size` in bytes, `downloaded`). A remote-only entry has no local sync base, so its absence does not generate a delete. |
| `sync_download(url, token, path)` | Fetch one catalog entry from the configured hub. Check its current revision and verify the transfer before installing the local file. |
| `sync_evict(path)` | Remove only an unchanged, synced download. Clear the local sync base before unlinking so an interruption cannot turn an eviction into a remote deletion. |
| `sync_hold() -> FfiSyncHold?` | The sync hold from `<state>/sync/hold.json`, without a cycle or a request; `None` when sync is not held. |
| `sync_release(holder, taken_ms) -> FfiSyncHold?` | The person's release of the hold the app showed: removed, expired or not, only while it is still that hold (same holder and `taken_ms`, compared under the cycle lock), and returned. A hold another writer took since stays, and the call is `WriteRefused`; `None` when nothing holds sync. Waits up to 10 s for a running cycle (`WriteRefused` after that), so call it off the main thread. |

`FfiSyncReport` has `finished_ms`, `device`, `complete` (every item of the hub's manifest was processed), `pushed` and
`adopted` (each an `FfiSyncCounts { puts, moves, deletes }`), `conflicts` (`FfiSyncConflict { path, conflict_file? }`,
the copy as a workspace-relative path), `rejected` (`FfiSyncRejected { path, code?, message? }`), `deferred`
(`FfiSyncDeferred { path, reason }`: items left for the next cycle), `excluded` (`FfiSyncExcluded { item, reason }`:
key collisions, incomplete folders), `incomplete_local` and `incomplete_hub` (folders that could not be read
completely on each side), `warnings`, `errors`, and `held`: the `FfiSyncHold { holder, reason, taken_ms, expires_ms,
expired }` that stopped the cycle before it walked or sent anything. A cycle that stopped is a report with `errors`, not
an FFI error; an FFI error means the call could not start (no hub configured, an empty token or an unusable hub
address).

**Events.** The core's sync writes update the index themselves, so the watcher reports nothing for them. `sync_now`
compares the index (id → path and file modification time) before and after the cycle and publishes one change event
with origin `Sync` for what differs, through the same listener as every other change; an idle cycle publishes nothing.
The files other than pages that the cycle adopted (the index does not track them) are named in the event's `files`,
taken from the cycle's own outcome, because the in-process write does not reliably reach the watcher. A page can be
adopted in one cycle and a file it links in a later one; the later event is then the one that names the file. The
watcher's batches publish `files` as well: a batch that holds only such files is an event with empty `changed` and
`removed`.

`VaultHandle::open_in(path, state_root)` (Swift `VaultHandle.openIn(path:stateRoot:)`) is `open` with the workspace's
index state under `state_root` instead of the usual state directory; the template picker uses it to preview a starter
without touching the user's state.
