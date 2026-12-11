import CryptoKit
import Foundation

// The interface the SwiftUI views of the shell (sidebar, search, backlinks, graph, page, today) read the
// vault through. It has no dependency on the UniFFI bindings: the adapter that implements it over
// `VaultHandle` is `FFIVaultStore`, and `FakeVaultStore` below serves previews and tests.
// The FFI it mirrors, and the mapping table, are in spec/FFI.md.
//
// Every value type here is plain, `Codable` and `Sendable`. The JSON key of a field is its property
// name, except `MirrorEntry`, whose keys are fixed by the bridge (spec/BRIDGE.md).

// MARK: - Values

typealias PageID = String
/// SHA-256 of the page file's bytes as 64 lowercase hex digits.
typealias Revision = String

/// Page kinds decoded from the Basa FFI and bridge records.
enum PageKind: String, Codable, Hashable, Sendable {
    case page, journal, templates, database, canvas
}

/// One row of the sidebar tree.
struct PageNode: Codable, Hashable, Identifiable, Sendable {
    var id: PageID
    var parentID: PageID?
    /// Vault-relative path with `/` separators.
    var path: String
    var title: String
    var icon: String?
    var kind: PageKind
    /// 0 for a top-level page.
    var depth: Int
    /// False for a folder-only page that has no note yet.
    var hasFile: Bool
}

/// The sidebar rows grouped by parent, in the order the store listed them (pre-order, siblings in the
/// core's sibling order).
struct PageTree: Sendable {
    let nodes: [PageNode]
    private let childrenByParent: [PageID?: [PageNode]]
    private let nodesByID: [PageID: PageNode]

    init(nodes: [PageNode]) {
        self.nodes = nodes
        childrenByParent = Dictionary(grouping: nodes, by: { $0.parentID })
        nodesByID = Dictionary(nodes.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    var roots: [PageNode] { childrenByParent[nil] ?? [] }

    func children(of id: PageID) -> [PageNode] { childrenByParent[id] ?? [] }

    func node(_ id: PageID) -> PageNode? { nodesByID[id] }
}

/// Why a page opens read-only. `code` is a stable snake_case string; the known values are in `Code`.
/// `message` is English text, passed to the editor as `readOnlyReason` (spec/BRIDGE.md).
struct ReadOnlyReason: Codable, Hashable, Sendable {
    enum Code {
        static let overLimit = "over_limit"
        static let invalidUTF8 = "invalid_utf8"
        static let frontmatterError = "frontmatter_error"
        static let depthLimit = "depth_limit"
        static let nodeLimit = "node_limit"
        static let unknownType = "unknown_type"
    }

    var code: String
    var message: String
}

/// A page read for display.
struct PageContent: Codable, Hashable, Identifiable, Sendable {
    var id: PageID
    var path: String
    var title: String
    var revision: Revision
    /// The block tree as a JSON string, `{"type":"doc",…}`. The bridge sends it as a JSON value, not as a
    /// string, so embed it unescaped.
    var docJSON: String
    /// Non-nil when this page cannot be edited, with the reason.
    var readOnly: ReadOnlyReason?

    var isReadOnly: Bool { readOnly != nil }
}

/// One entry of the index mirror the web view reads. The keys are the bridge's (`id`, `path`,
/// `title`, `icon`, `parent`); `icon` and `parent` are encoded as `null`, never omitted.
struct MirrorEntry: Codable, Hashable, Sendable {
    var id: PageID
    var path: String
    var title: String
    var icon: String?
    var parent: PageID?
    var hideTasks: Bool = false
    var kind: PageKind = .page
    var trashedAt: Double? = nil

    private enum CodingKeys: String, CodingKey {
        case id, path, title, icon, parent, hideTasks, kind, trashedAt
    }

    init(id: PageID, path: String, title: String, icon: String?, parent: PageID?, hideTasks: Bool = false, kind: PageKind = .page, trashedAt: Double? = nil) {
        self.id = id
        self.path = path
        self.title = title
        self.icon = icon
        self.parent = parent
        self.hideTasks = hideTasks
        self.kind = kind
        self.trashedAt = trashedAt
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(PageID.self, forKey: .id)
        path = try container.decode(String.self, forKey: .path)
        title = try container.decode(String.self, forKey: .title)
        icon = try container.decodeIfPresent(String.self, forKey: .icon)
        parent = try container.decodeIfPresent(PageID.self, forKey: .parent)
        hideTasks = try container.decodeIfPresent(Bool.self, forKey: .hideTasks) ?? false
        kind = try container.decodeIfPresent(PageKind.self, forKey: .kind) ?? .page
        trashedAt = try container.decodeIfPresent(Double.self, forKey: .trashedAt)
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(id, forKey: .id)
        try container.encode(path, forKey: .path)
        try container.encode(title, forKey: .title)
        try container.encode(icon, forKey: .icon)
        try container.encode(parent, forKey: .parent)
        try container.encode(hideTasks, forKey: .hideTasks)
        try container.encode(kind, forKey: .kind)
        try container.encode(trashedAt, forKey: .trashedAt)
    }

    /// Decodes the string `VaultStore.mirrorJSON()` returns.
    static func decode(json: String) throws -> [MirrorEntry] {
        try JSONDecoder().decode([MirrorEntry].self, from: Data(json.utf8))
    }
}

struct SearchSnippet: Codable, Hashable, Sendable {
    var before: String
    var match: String
    var after: String
}

/// One search result. The store returns results in the core's order; views do not re-sort them.
struct SearchHit: Codable, Hashable, Identifiable, Sendable {
    var pageID: PageID
    var title: String
    var icon: String?
    /// Titles of the ancestors, the top-level page first, the page itself excluded.
    var path: [String]
    var score: Double
    var titleMatch: Bool
    var snippet: SearchSnippet?

    var id: PageID { pageID }
}

/// A page that links to the queried page, with the text around each link.
struct Backlink: Codable, Hashable, Identifiable, Sendable {
    var sourceID: PageID
    var title: String
    var icon: String?
    var contexts: [String]

    var id: PageID { sourceID }
}

/// Options for the vault graph: orphans, tags, hierarchy and optional local focus with depth.
struct GraphOptions: Codable, Hashable, Sendable {
    var orphans = true
    var tags = false
    var hierarchy = false
    var focus: PageID? = nil
    var depth = 1

    static let defaults = GraphOptions()
}

enum GraphNodeKind: String, Codable, Hashable, Sendable {
    case page, tag
}

enum GraphLinkKind: String, Codable, Hashable, Sendable {
    case link, child, tag
}

/// A graph node with the position the core's layout gave it, in layout units around the origin.
struct GraphNode: Codable, Hashable, Identifiable, Sendable {
    /// A page id, or `#tag` for a tag node.
    var id: String
    var label: String
    var kind: GraphNodeKind
    var pageID: PageID?
    /// Links at this node before orphans were filtered out.
    var degree: Int
    /// The id of the top-level page this node sits under.
    var group: String
    var x: Double
    var y: Double
}

/// A link between two `GraphNode.id` values.
struct GraphLink: Codable, Hashable, Identifiable, Sendable {
    var source: String
    var target: String
    var kind: GraphLinkKind

    var id: String { "\(source)|\(target)|\(kind.rawValue)" }
}

/// The graph the view draws. The counts the core reports are `nodeCount` and `linkCount`.
struct GraphSnapshot: Codable, Hashable, Sendable {
    var nodes: [GraphNode]
    var links: [GraphLink]

    var nodeCount: Int { nodes.count }
    var linkCount: Int { links.count }
}

struct DailyNote: Codable, Hashable, Identifiable, Sendable {
    var pageID: PageID
    var path: String
    /// True when this call created the file, false when it already existed.
    var created: Bool

    var id: PageID { pageID }
}

/// A page named in a list that is not the tree: a tag's pages, the favorites. `path` holds the titles of the ancestors,
/// the top-level page first, the page itself excluded (as `SearchHit.path`).
struct PageRef: Hashable, Identifiable, Sendable {
    var id: PageID
    var title: String
    var icon: String?
    var path: [String]
}

/// One tag with the number of pages that carry it.
struct TagSummary: Hashable, Identifiable, Sendable {
    var name: String
    var count: Int

    var id: String { name }
}

/// One task list item of a page, `index` counting the page's tasks from 0 (the number `task.setChecked` takes).
struct TaskItem: Hashable, Identifiable, Sendable {
    var pageID: PageID
    var pageTitle: String
    var pageIcon: String?
    var index: Int
    var text: String
    var checked: Bool
    var due: String? = nil
    /// The `#tags` written in the task's own text, in order of appearance. `text` still holds them.
    var ownTags: [String] = []
    /// The page's `tags:` property, the same for every task of the page. A screen that counts or groups tasks by tag
    /// uses `ownTags` for the task and shows `pageTags` once, with the page.
    var pageTags: [String] = []

    var id: String { "\(pageID):\(index)" }
}

/// A page in the trash. `restoreTo` is the title of the parent the page returns under, `nil` for the top level.
struct TrashedPage: Hashable, Identifiable, Sendable {
    var id: PageID
    var title: String
    var icon: String?
    var path: String
    var trashedAt: Date
    var restoreTo: String?
}

/// A file of the vault that is not a page: an attachment, or any other file kept beside the pages. `path` is
/// vault-relative, the name pages link the file by; `linkedFrom` are the pages outside the Trash that hold it as an image
/// or an attachment, by title.
struct VaultFile: Hashable, Identifiable, Sendable {
    var path: String
    var size: Int64
    var modified: Date
    var linkedFrom: [PageRef] = []

    var id: String { path }
    /// The file's name, the last part of `path`.
    var name: String { path.split(separator: "/").last.map(String.init) ?? path }
}

// MARK: Version history and agent inbox

/// Where one entry of a page's version list comes from.
enum VersionSource: Hashable, Sendable {
    /// The file as it is now.
    case current
    /// The result of a coordinated write the journal remembers.
    case change
    /// A history snapshot.
    case snapshot
}

/// One version of a page whose bytes the vault can still read. `kind` is the journal's kind (`applied`, `merged`,
/// `created`, `deleted`, `conflict_copy`) or `snapshot`; `writer` is `app` for this app, otherwise the agent's name.
struct PageVersion: Hashable, Identifiable, Sendable {
    var revision: Revision
    /// Milliseconds since 1970.
    var timeMs: UInt64
    var writer: String
    var source: VersionSource
    var kind: String

    var id: Revision { revision }
    var date: Date { Date(timeIntervalSince1970: Double(timeMs) / 1000) }
}

enum DiffLineKind: Hashable, Sendable {
    case context, added, removed
}

/// One line of a diff. `changed` holds the parts of the line that differ from its counterpart, as UTF-16 offsets into
/// `text`, which is what `NSRange` and `NSAttributedString` count in.
struct DiffLine: Hashable, Sendable {
    var kind: DiffLineKind
    var text: String
    var changed: [Range<Int>] = []
}

/// A run of changed lines with their context. The line numbers are 1-based and name the first line of `lines` in the old
/// and the new body.
struct DiffHunk: Hashable, Identifiable, Sendable {
    var oldStart: Int
    var newStart: Int
    var lines: [DiffLine]

    var id: String { "\(oldStart):\(newStart)" }
}

/// A frontmatter key whose value differs; `nil` on one side means the key is absent there. The values are YAML text.
struct FrontmatterChange: Hashable, Identifiable, Sendable {
    var key: String
    var old: String?
    var new: String?

    var id: String { key }
}

struct PageDiff: Hashable, Sendable {
    var frontmatter: [FrontmatterChange]
    var hunks: [DiffHunk]
    var identical: Bool
}

/// What a revert did: the revision it wrote, and the revision of the file it was built on, read by the core under its own
/// lock. Undoing the revert is `revert(old: against, new: written)`; a revision read by the caller before the revert would
/// also undo an edit that landed in between.
struct RevertResult: Hashable, Sendable {
    var written: Revision
    var against: Revision
}

/// A coordinated write by a program other than this app, from the journal. `oldRevision` is `nil` for a page the write
/// created, `newRevision` for one it deleted.
struct AgentChange: Hashable, Identifiable, Sendable {
    var pageID: PageID
    var title: String
    var path: String
    /// Milliseconds since 1970.
    var timeMs: UInt64
    var writer: String
    var kind: String
    var oldRevision: Revision?
    var newRevision: Revision?

    /// What tells this change from the page's others: the revision it produced, or its time for a deletion.
    var revisionKey: String { newRevision ?? "removed-\(timeMs)" }
    /// `pageId@newRevision`, the key the read state is kept under.
    var id: String { "\(pageID)@\(revisionKey)" }
    var date: Date { Date(timeIntervalSince1970: Double(timeMs) / 1000) }
}

/// One batch of index changes. Every event means "re-read what you show".
struct VaultChange: Codable, Hashable, Sendable {
    enum Origin: String, Codable, Hashable, Sendable {
        /// A write that went through the core's write path.
        case coordinated
        /// A file changed by a program that bypassed the write path.
        case direct
        /// Pages a sync cycle adopted from the hub: no new cycle is scheduled for them.
        case sync
    }

    /// The index generation after the batch; strictly increasing.
    var generation: UInt64
    var changed: [PageID]
    var removed: [PageID]
    /// Vault-relative paths of files other than pages that were created or changed: attachments, HTML files, media.
    /// A page can arrive before a file it links (sync), so the open pages are told which files arrived.
    var files: [String]
    var origin: Origin
}

/// Mirrors `VaultError` of the FFI, case for case (spec/FFI.md, section 2).
enum VaultStoreError: Error, Hashable, Sendable {
    case notADirectory(path: String)
    case io(path: String, message: String)
    case pageNotFound(pageID: PageID)
    case invalidArgument(name: String, message: String)
    case writeRefused(message: String)
    case internalFailure(message: String)
}

extension VaultStoreError: LocalizedError {
    var errorDescription: String? {
        switch self {
        case let .notADirectory(path): return String(localized: "Not a folder: \(path)")
        case let .io(path, message): return String(localized: "Cannot read or write \(path): \(message)")
        case let .pageNotFound(pageID): return String(localized: "No page with id \(pageID)")
        case let .invalidArgument(name, message): return String(localized: "Invalid \(name): \(message)")
        case let .writeRefused(message): return String(localized: "Write refused: \(message)")
        case let .internalFailure(message): return String(localized: "Internal error: \(message)")
        }
    }
}

/// Format the caller’s local civil date as `YYYY-MM-DD`. The shell supplies the date; the
/// core does not read the clock or time zone (FORMAT DAY-1).
enum LocalDateKey {
    static func string(for date: Date = Date(), calendar: Calendar = .current) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0)
    }

    /// True for a real calendar date written as four, two and two ASCII digits.
    static func isValid(_ key: String) -> Bool {
        let parts = key.split(separator: "-", omittingEmptySubsequences: false)
        guard parts.count == 3, parts[0].utf8.count == 4, parts[1].utf8.count == 2, parts[2].utf8.count == 2,
              parts.allSatisfy({ $0.utf8.allSatisfy { (48 ... 57).contains($0) } }),
              let year = Int(parts[0]), let month = Int(parts[1]), let day = Int(parts[2])
        else { return false }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone.gmt
        guard let date = calendar.date(from: DateComponents(year: year, month: month, day: day)) else {
            return false
        }
        let back = calendar.dateComponents([.year, .month, .day], from: date)
        return back.year == year && back.month == month && back.day == day
    }
}

// MARK: - Protocol

/// What the views need from the vault. All methods are `async` because the FFI calls block; the adapter
/// runs them off the main actor. Methods throw `VaultStoreError`.
protocol PageEditing: Sendable {
    func load() async throws -> String
    func write(json: String) async -> [String]
    func externalChange() async -> String?
    func patchResult(toRevision: String, applied: Bool) async
    func refreshConflictCopy(copy: String, docJSON: String) async throws
    func keepMine(copy: String) async throws -> String
}

protocol VaultStore: Sendable {
    var vaultRoot: URL? { get }
    /// The vault's local state folder, `<state-root>/vaults/<key>/` (FORMAT ST-1), where the shell keeps UI state that
    /// belongs to the vault but not in it. `nil` for a store without one (the fake store): such a store keeps nothing.
    var stateDirectory: URL? { get }
    func openPage(id: PageID) async throws -> any PageEditing
    func execute(json: String) async -> String
    func storeFile(name: String, bytes: Data) async throws -> String
    func embedHtml(pageID: PageID, anchor: String?) async -> String?
    func reorder(pageID: PageID, newIndex: UInt32) async throws -> String
    func watching() async -> Bool
    /// The sidebar tree, flat, in pre-order. Wrap it in `PageTree` to look up children.
    func pageTree() async throws -> [PageNode]

    /// Reads one page for the page view.
    func readPage(id: PageID) async throws -> PageContent

    /// The index mirror as the JSON array string of the bridge's `mirror` message. Embed it as
    /// `{"type":"mirror","pages": <this string>}`; `MirrorEntry.decode(json:)` reads it.
    func mirrorJSON() async throws -> String

    /// Searches titles and bodies. `limit` caps the number of results; an empty query returns none.
    func search(_ query: String, limit: Int) async throws -> [SearchHit]

    /// Pages that link to `id`, in the core's order.
    func backlinks(of id: PageID) async throws -> [Backlink]

    func graph(options: GraphOptions) async throws -> GraphSnapshot

    /// Finds or creates the daily note for a local date given as `YYYY-MM-DD`.
    func today(localDate: String) async throws -> DailyNote

    /// The index generation; it increases with every applied change batch.
    func indexGeneration() async throws -> UInt64

    /// Every tag with its page count, in the core's order; views sort them.
    func tags() async throws -> [TagSummary]

    /// The pages that carry `tag` (its name without the `#`).
    func pages(withTag tag: String) async throws -> [PageRef]

    /// Every task of every page, grouped by page in the core's order.
    func tasks() async throws -> [TaskItem]

    /// The favorite pages in favorite order.
    func favorites() async throws -> [PageRef]

    /// The trashed pages, newest first.
    func trash() async throws -> [TrashedPage]

    /// The files of the vault that are not pages, by path, each with the pages that link it.
    func files() async throws -> [VaultFile]

    /// Writes the page as Markdown into `directory` and returns the path written (a file, or a folder when the page
    /// has attachments).
    func exportMarkdown(pageID: PageID, to directory: URL) async throws -> URL

    /// The page's body as Markdown, without its frontmatter.
    func pageMarkdown(pageID: PageID) async throws -> String

    /// The versions of a page whose bytes can still be read, newest first, the current file first.
    func versions(of id: PageID) async throws -> [PageVersion]

    /// What changed in the page from revision `from` to revision `to`; `nil` for `from` is the empty file (a page that was
    /// just created), `nil` for `to` is the file as it is now.
    func diff(of id: PageID, from: Revision?, to: Revision?) async throws -> PageDiff

    /// Writes the bytes of `revision` as the page's file, as this app's write, and returns the new revision. The open
    /// editor learns of it through `changes()`.
    func restore(_ id: PageID, to revision: Revision) async throws -> Revision

    /// Undoes the change `old` → `new` on the current file by a three-way merge, as this app's write. `old` is `nil` for a
    /// change that created the page. A conflict throws `writeRefused`.
    func revert(_ id: PageID, old: Revision?, new: Revision) async throws -> RevertResult

    /// The coordinated writes of programs other than this app since `since`, newest first.
    func agentChanges(since: Date) async -> [AgentChange]

    /// A new stream of change batches. Each call returns an independent stream; ending the iteration
    /// removes its subscription. There is no initial event: read the store first, then listen.
    func changes() -> AsyncStream<VaultChange>
}

extension VaultStore {
    var stateDirectory: URL? { nil }

    /// The daily note for the local calendar date of `date`.
    func today(on date: Date = Date(), calendar: Calendar = .current) async throws -> DailyNote {
        try await today(localDate: LocalDateKey.string(for: date, calendar: calendar))
    }
}

// MARK: - Fake

/// A deterministic in-memory vault for previews and tests. It is not a model of the core: search supports
/// words, `-word` and `#tag` only (no quoted phrases), ties break by title, positions are on a circle, and
/// the daily note's title is its date. It follows the core's graph rules (self links dropped, one link per
/// pair, orphans removed as nodes while links between survivors stay) so the views can be checked against
/// something with the right shape.
///
/// The sample includes a read-only page (`oversize`, `over_limit`), a page with “café” to
/// exercise diacritic matching, and an unlinked `lonely` page.
final class FakeVaultStore: VaultStore, @unchecked Sendable {
    struct SamplePage: Sendable {
        var id: PageID
        var parentID: PageID?
        var path: String
        var title: String
        var icon: String? = nil
        var kind: PageKind = .page
        var hasFile = true
        var tags: [String] = []
        /// One entry per paragraph.
        var body: [String] = []
        var readOnly: ReadOnlyReason? = nil
        /// Orders backlinks, newest first.
        var updatedAt = 0
    }

    struct SampleLink: Sendable {
        var source: PageID
        var target: PageID
        var context: String
    }

    private struct State {
        var pages: [SamplePage]
        var links: [SampleLink]
        var generation: UInt64
        var continuations: [UUID: AsyncStream<VaultChange>.Continuation] = [:]
        var tasks: [TaskItem]
        var trashed: [TrashedPage]
        var files: [VaultFile]
        var favoriteIDs: [PageID]
        var executed: [String] = []
        var versions: [PageID: [PageVersion]] = [:]
        var diffs: [String: PageDiff] = [:]
        var agentChanges: [AgentChange] = []
        var restoreCalls: [RestoreCall] = []
        var revertCalls: [RevertCall] = []
        /// The revision of each page's file as the fake core sees it, set by `setFileRevision` and by a revert.
        var fileRevisions: [PageID: Revision] = [:]
        var diffCalls: [DiffCall] = []
        var treeHeld = false
        var executeHeld = false
        var executeWaiters: [CheckedContinuation<Void, Never>] = []
        var treeWaiters: [CheckedContinuation<Void, Never>] = []
    }

    private let lock = NSLock()
    private var state: State
    private let failure: VaultStoreError?

    /// - Parameter failure: when set, every read and write throws it, for error states in previews.
    init(
        pages: [SamplePage] = FakeVaultStore.samplePages,
        links: [SampleLink] = FakeVaultStore.sampleLinks,
        generation: UInt64 = 1,
        tasks: [TaskItem] = [TaskItem(pageID: "orchard", pageTitle: "Orchard", pageIcon: nil, index: 0,
                                      text: "Plan the next note", checked: false, due: "2026-11-15",
                                      ownTags: ["project/orchard", "writing"])],
        trashed: [TrashedPage] = [],
        files: [VaultFile] = [],
        favoriteIDs: [PageID] = [],
        failure: VaultStoreError? = nil
    ) {
        state = State(pages: pages, links: links, generation: generation, tasks: tasks, trashed: trashed, files: files,
                      favoriteIDs: favoriteIDs)
        self.failure = failure
    }

    var vaultRoot: URL? { nil }
    var editingSessions: [PageID: FakePageEditing] = [:]
    var commandResult = "{\"type\":\"commandResult\",\"commandId\":\"\",\"ok\":false,\"error\":\"not built: XS5\"}"
    func openPage(id: PageID) async throws -> any PageEditing {
        guard let session = editingSessions[id] else { throw VaultStoreError.pageNotFound(pageID: id) }
        return session
    }
    /// The `execute` requests received, oldest first.
    var executedRequests: [String] { lock.withLock { state.executed } }
    func execute(json: String) async -> String {
        lock.withLock { state.executed.append(json) }
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            let wait = lock.withLock { () -> Bool in
                guard state.executeHeld else { return false }
                state.executeWaiters.append(continuation)
                return true
            }
            if !wait { continuation.resume() }
        }
        return commandResult
    }

    /// Makes `execute` wait after it recorded the request, until `releaseExecute()`: a command that took long.
    func holdExecute() { lock.withLock { state.executeHeld = true } }

    func releaseExecute() {
        let waiters = lock.withLock { () -> [CheckedContinuation<Void, Never>] in
            state.executeHeld = false
            defer { state.executeWaiters = [] }
            return state.executeWaiters
        }
        for waiter in waiters { waiter.resume() }
    }
    func storeFile(name: String, bytes: Data) async throws -> String { throw VaultStoreError.writeRefused(message: "not built: XS3") }
    func embedHtml(pageID: PageID, anchor: String?) async -> String? { nil }
    func reorder(pageID: PageID, newIndex: UInt32) async throws -> String { throw VaultStoreError.writeRefused(message: "not built: XS7") }
    func watching() async -> Bool { false }

    // MARK: VaultStore

    /// Makes `pageTree` wait after it read the pages, until `releasePageTree()`: a read that took long, whose snapshot is
    /// older than what the vault has when it answers.
    func holdPageTree() { lock.withLock { state.treeHeld = true } }

    func releasePageTree() {
        let waiters = lock.withLock { () -> [CheckedContinuation<Void, Never>] in
            state.treeHeld = false
            defer { state.treeWaiters = [] }
            return state.treeWaiters
        }
        for waiter in waiters { waiter.resume() }
    }

    func pageTree() async throws -> [PageNode] {
        try checkFailure()
        let nodes = Self.pageNodes(snapshot().pages)
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            let wait = lock.withLock { () -> Bool in
                guard state.treeHeld else { return false }
                state.treeWaiters.append(continuation)
                return true
            }
            if !wait { continuation.resume() }
        }
        return nodes
    }

    func readPage(id: PageID) async throws -> PageContent {
        try checkFailure()
        guard let page = snapshot().pages.first(where: { $0.id == id }) else {
            throw VaultStoreError.pageNotFound(pageID: id)
        }
        return PageContent(
            id: page.id,
            path: page.path,
            title: page.title,
            revision: Self.sha256Hex(page.hasFile ? Self.fileText(page) : ""),
            docJSON: page.hasFile ? Self.docJSON(page) : Self.emptyDocJSON,
            readOnly: page.readOnly
        )
    }

    func mirrorJSON() async throws -> String {
        try checkFailure()
        let entries = Self.pageNodes(snapshot().pages).map {
            MirrorEntry(id: $0.id, path: $0.path, title: $0.title, icon: $0.icon, parent: $0.parentID)
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return String(decoding: try encoder.encode(entries), as: UTF8.self)
    }

    func search(_ query: String, limit: Int) async throws -> [SearchHit] {
        try checkFailure()
        return Self.runSearch(query, limit: limit, pages: snapshot().pages)
    }

    func backlinks(of id: PageID) async throws -> [Backlink] {
        try checkFailure()
        let snap = snapshot()
        guard snap.pages.contains(where: { $0.id == id }) else {
            throw VaultStoreError.pageNotFound(pageID: id)
        }
        var contextsBySource: [PageID: [String]] = [:]
        for link in snap.links where link.target == id && link.source != id {
            contextsBySource[link.source, default: []].append(link.context)
        }
        return snap.pages
            .filter { contextsBySource[$0.id] != nil }
            .sorted { a, b in
                if a.updatedAt != b.updatedAt { return a.updatedAt > b.updatedAt }
                if a.title != b.title { return a.title < b.title }
                return a.id < b.id
            }
            .map { Backlink(sourceID: $0.id, title: $0.title, icon: $0.icon, contexts: contextsBySource[$0.id] ?? []) }
    }

    func graph(options: GraphOptions) async throws -> GraphSnapshot {
        try checkFailure()
        let snap = snapshot()
        return Self.buildGraph(pages: snap.pages, links: snap.links, options: options)
    }

    func today(localDate: String) async throws -> DailyNote {
        try checkFailure()
        guard LocalDateKey.isValid(localDate) else {
            throw VaultStoreError.invalidArgument(name: "localDate", message: "expected YYYY-MM-DD, got \(localDate)")
        }
        let path = "Journal/\(localDate).md"
        let outcome: (note: DailyNote, change: VaultChange?) = lock.withLock {
            if let existing = state.pages.first(where: { $0.path == path }) {
                return (DailyNote(pageID: existing.id, path: path, created: false), nil)
            }
            let id = "daily-\(localDate)"
            let journalIndex = state.pages.firstIndex { $0.id == "journal" }
            let page = SamplePage(
                id: id,
                parentID: journalIndex == nil ? nil : "journal",
                path: path,
                title: localDate,
                body: ["Daily note for \(localDate)."],
                updatedAt: (state.pages.map(\.updatedAt).max() ?? 0) + 1
            )
            // List daily notes in the journal newest first (FORMAT DAY-6, KEY-8).
            state.pages.insert(page, at: (journalIndex ?? -1) + 1)
            state.generation += 1
            let change = VaultChange(generation: state.generation, changed: [id], removed: [], files: [], origin: .coordinated)
            return (DailyNote(pageID: id, path: path, created: true), change)
        }
        if let change = outcome.change { emit(change) }
        return outcome.note
    }

    func indexGeneration() async throws -> UInt64 {
        try checkFailure()
        return snapshot().generation
    }

    func tags() async throws -> [TagSummary] {
        try checkFailure()
        var counts: [String: (name: String, count: Int)] = [:]
        for page in snapshot().pages {
            for tag in Set(page.tags.map { $0.lowercased() }) {
                let name = page.tags.first { $0.lowercased() == tag } ?? tag
                counts[tag, default: (name, 0)].count += 1
            }
        }
        return counts.values.map { TagSummary(name: $0.name, count: $0.count) }.sorted { $0.name < $1.name }
    }

    func pages(withTag tag: String) async throws -> [PageRef] {
        try checkFailure()
        return snapshot().pages
            .filter { page in page.tags.contains { $0.compare(tag, options: Self.foldOptions) == .orderedSame } }
            .map(Self.pageRef)
    }

    func tasks() async throws -> [TaskItem] {
        try checkFailure()
        return lock.withLock { state.tasks }
    }

    func favorites() async throws -> [PageRef] {
        try checkFailure()
        let snap = snapshot()
        let ids = lock.withLock { state.favoriteIDs }
        return ids.compactMap { id in snap.pages.first { $0.id == id }.map(Self.pageRef) }
    }

    func trash() async throws -> [TrashedPage] {
        try checkFailure()
        return lock.withLock { state.trashed.sorted { $0.trashedAt > $1.trashedAt } }
    }

    func files() async throws -> [VaultFile] {
        try checkFailure()
        return lock.withLock { state.files }
    }

    func exportMarkdown(pageID: PageID, to directory: URL) async throws -> URL {
        try checkFailure()
        guard let page = snapshot().pages.first(where: { $0.id == pageID }) else {
            throw VaultStoreError.pageNotFound(pageID: pageID)
        }
        let file = directory.appendingPathComponent("\(page.title).md")
        try Data(Self.fileText(page).utf8).write(to: file)
        return file
    }

    func pageMarkdown(pageID: PageID) async throws -> String {
        try checkFailure()
        guard let page = snapshot().pages.first(where: { $0.id == pageID }) else {
            throw VaultStoreError.pageNotFound(pageID: pageID)
        }
        return page.body.joined(separator: "\n\n") + "\n"
    }

    // MARK: Version history

    func versions(of id: PageID) async throws -> [PageVersion] {
        try checkFailure()
        return lock.withLock { state.versions[id] ?? [] }
    }

    func diff(of id: PageID, from: Revision?, to: Revision?) async throws -> PageDiff {
        try checkFailure()
        let call = DiffCall(pageID: id, from: from, to: to)
        let scripted: PageDiff? = lock.withLock {
            state.diffCalls.append(call)
            return state.diffs[Self.diffKey(call)]
        }
        return scripted ?? PageDiff(frontmatter: [], hunks: [], identical: true)
    }

    func restore(_ id: PageID, to revision: Revision) async throws -> Revision {
        try checkFailure()
        lock.withLock { state.restoreCalls.append(RestoreCall(pageID: id, revision: revision)) }
        let written = try restoreResult.get()
        // the app's write is a coordinated change, which the open editor learns of through the stream
        simulateChange(changed: [id], origin: .coordinated)
        return written
    }

    func revert(_ id: PageID, old: Revision?, new: Revision) async throws -> RevertResult {
        try checkFailure()
        lock.withLock { state.revertCalls.append(RevertCall(pageID: id, old: old, new: new)) }
        if let refusal = revertRefusals[id] { throw refusal }
        let written = try revertResult.get()
        // the core reads the file under its own lock: whatever it is now, edits that landed since the caller last read included
        let against = lock.withLock { () -> Revision in
            let current = state.fileRevisions[id] ?? "current-of-\(id)"
            state.fileRevisions[id] = written
            return current
        }
        simulateChange(changed: [id], origin: .coordinated)
        return RevertResult(written: written, against: against)
    }

    func agentChanges(since: Date) async -> [AgentChange] {
        let floor = UInt64(max(since.timeIntervalSince1970, 0) * 1000)
        return lock.withLock {
            state.agentChanges.filter { $0.timeMs >= floor }.sorted { $0.timeMs > $1.timeMs }
        }
    }

    func changes() -> AsyncStream<VaultChange> {
        let token = UUID()
        return AsyncStream { continuation in
            lock.withLock { state.continuations[token] = continuation }
            continuation.onTermination = { [weak self] _ in
                self?.removeContinuation(token)
            }
        }
    }

    // MARK: Test hooks

    struct RestoreCall: Hashable, Sendable {
        var pageID: PageID
        var revision: Revision
    }

    struct RevertCall: Hashable, Sendable {
        var pageID: PageID
        var old: Revision?
        var new: Revision
    }

    struct DiffCall: Hashable, Sendable {
        var pageID: PageID
        var from: Revision?
        var to: Revision?
    }

    /// What `restore` and `revert` answer; a failure is a refusal, as the core's conflict or read-only reply.
    var restoreResult: Result<Revision, VaultStoreError> = .success("restored-revision")
    var revertResult: Result<Revision, VaultStoreError> = .success("reverted-revision")
    /// Pages whose revert is refused, as the core's conflict; the other pages answer `revertResult`.
    var revertRefusals: [PageID: VaultStoreError] = [:]

    /// An edit lands: the file of `id` is at `revision` from now on, as the next revert will find it.
    func setFileRevision(_ revision: Revision, for id: PageID) {
        lock.withLock { state.fileRevisions[id] = revision }
    }

    func setVersions(_ versions: [PageVersion], for id: PageID) {
        lock.withLock { state.versions[id] = versions }
    }

    /// Scripts the diff `diff(of:from:to:)` answers; a request nobody scripted answers an identical diff.
    func setDiff(_ diff: PageDiff, of id: PageID, from: Revision?, to: Revision?) {
        lock.withLock { state.diffs[Self.diffKey(DiffCall(pageID: id, from: from, to: to))] = diff }
    }

    func setAgentChanges(_ changes: [AgentChange]) {
        lock.withLock { state.agentChanges = changes }
    }

    var restoreCalls: [RestoreCall] { lock.withLock { state.restoreCalls } }
    var revertCalls: [RevertCall] { lock.withLock { state.revertCalls } }
    var diffCalls: [DiffCall] { lock.withLock { state.diffCalls } }

    private static func diffKey(_ call: DiffCall) -> String {
        "\(call.pageID)|\(call.from ?? "empty")|\(call.to ?? "current")"
    }

    /// Bumps the generation and delivers a change to every open stream, as the watcher would.
    @discardableResult
    func simulateChange(
        changed: [PageID] = [],
        removed: [PageID] = [],
        files: [String] = [],
        origin: VaultChange.Origin = .direct
    ) -> VaultChange {
        let change: VaultChange = lock.withLock {
            state.generation += 1
            return VaultChange(generation: state.generation, changed: changed, removed: removed, files: files, origin: origin)
        }
        emit(change)
        return change
    }

    // MARK: Internals

    private func checkFailure() throws {
        if let failure { throw failure }
    }

    private func snapshot() -> (pages: [SamplePage], links: [SampleLink], generation: UInt64) {
        lock.withLock { (state.pages, state.links, state.generation) }
    }

    private func emit(_ change: VaultChange) {
        let targets = lock.withLock { Array(state.continuations.values) }
        for continuation in targets { continuation.yield(change) }
    }

    private func removeContinuation(_ token: UUID) {
        lock.withLock { state.continuations[token] = nil }
    }

    private static let emptyDocJSON = #"{"content":[{"type":"paragraph"}],"type":"doc"}"#

    private static func pageRef(_ page: SamplePage) -> PageRef {
        PageRef(id: page.id, title: page.title, icon: page.icon, path: [])
    }

    private static func pageNodes(_ pages: [SamplePage]) -> [PageNode] {
        let byID = Dictionary(pages.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        func depth(of page: SamplePage) -> Int {
            var depth = 0
            var current = page
            while depth < 256, let parent = current.parentID, let next = byID[parent] {
                depth += 1
                current = next
            }
            return depth
        }
        return pages.map {
            PageNode(
                id: $0.id,
                parentID: $0.parentID,
                path: $0.path,
                title: $0.title,
                icon: $0.icon,
                kind: $0.kind,
                depth: depth(of: $0),
                hasFile: $0.hasFile
            )
        }
    }

    /// The text of the page file the revision is computed from.
    private static func fileText(_ page: SamplePage) -> String {
        (["# \(page.title)"] + page.body).joined(separator: "\n\n") + "\n"
    }

    /// A block tree with sorted keys, so the string is the same on every run. It is not checked against
    /// the editor schema.
    private static func docJSON(_ page: SamplePage) -> String {
        func text(_ value: String) -> [String: Any] { ["type": "text", "text": value] }
        var content: [[String: Any]] = [
            ["type": "heading", "attrs": ["level": 1], "content": [text(page.title)]],
        ]
        for paragraph in page.body {
            content.append(["type": "paragraph", "content": [text(paragraph)]])
        }
        let doc: [String: Any] = ["type": "doc", "content": content]
        let data = try! JSONSerialization.data(withJSONObject: doc, options: [.sortedKeys, .withoutEscapingSlashes])
        return String(decoding: data, as: UTF8.self)
    }

    private static func sha256Hex(_ text: String) -> Revision {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    // MARK: Search

    private static let foldOptions: String.CompareOptions = [.caseInsensitive, .diacriticInsensitive]

    private static func has(_ text: String, _ term: String) -> Bool {
        text.range(of: term, options: foldOptions) != nil
    }

    private static func hasPrefix(_ text: String, _ term: String) -> Bool {
        text.range(of: term, options: foldOptions.union(.anchored)) != nil
    }

    private static func occurrences(_ text: String, _ term: String) -> Int {
        var count = 0
        var start = text.startIndex
        while start < text.endIndex,
              let found = text.range(of: term, options: foldOptions, range: start ..< text.endIndex) {
            count += 1
            start = found.upperBound
        }
        return count
    }

    private static func snippet(in body: String, terms: [String]) -> SearchSnippet? {
        for term in terms {
            guard let found = body.range(of: term, options: foldOptions) else { continue }
            let radius = 60
            let start = body.index(found.lowerBound, offsetBy: -radius, limitedBy: body.startIndex) ?? body.startIndex
            let end = body.index(found.upperBound, offsetBy: radius, limitedBy: body.endIndex) ?? body.endIndex
            return SearchSnippet(
                before: String(body[start ..< found.lowerBound]),
                match: String(body[found]),
                after: String(body[found.upperBound ..< end])
            )
        }
        return nil
    }

    private static func runSearch(_ query: String, limit: Int, pages: [SamplePage]) -> [SearchHit] {
        var terms: [String] = []
        var excluded: [String] = []
        var wantedTags: [String] = []
        for word in query.split(whereSeparator: \.isWhitespace).map(String.init) {
            if word.count > 1, word.hasPrefix("#") {
                wantedTags.append(String(word.dropFirst()))
            } else if word.count > 1, word.hasPrefix("-") {
                excluded.append(String(word.dropFirst()))
            } else {
                terms.append(word)
            }
        }
        if (terms.isEmpty && wantedTags.isEmpty) || limit <= 0 { return [] }
        let phrase = terms.joined(separator: " ")
        let byID = Dictionary(pages.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })

        var scored: [(page: SamplePage, score: Double, titleMatch: Bool, body: String)] = []
        for page in pages {
            let hasEveryTag = wantedTags.allSatisfy { wanted in
                page.tags.contains { $0.compare(wanted, options: foldOptions) == .orderedSame }
            }
            if !hasEveryTag { continue }
            let title = page.title
            let body = page.body.joined(separator: " ")
            if excluded.contains(where: { has(title, $0) || has(body, $0) }) { continue }
            var score = 0.0
            var matchedAll = true
            for term in terms {
                let inTitle = has(title, term)
                let inBody = has(body, term)
                if !inTitle && !inBody {
                    matchedAll = false
                    break
                }
                if inTitle { score += hasPrefix(title, term) ? 12 : 8 }
                if inBody { score += Double(min(5, occurrences(body, term))) }
            }
            if !matchedAll { continue }
            if !phrase.isEmpty {
                if title.compare(phrase, options: foldOptions) == .orderedSame {
                    score += 30
                } else if hasPrefix(title, phrase) {
                    score += 15
                }
                if has(body, phrase) { score += 6 }
            }
            scored.append((page, score, terms.allSatisfy { has(title, $0) }, body))
        }

        scored.sort { a, b in
            if a.score != b.score { return a.score > b.score }
            if a.page.title != b.page.title { return a.page.title < b.page.title }
            return a.page.id < b.page.id
        }
        return scored.prefix(limit).map { entry in
            var ancestors: [String] = []
            var current = entry.page
            while ancestors.count < 256, let parent = current.parentID, let next = byID[parent] {
                ancestors.append(next.title)
                current = next
            }
            return SearchHit(
                pageID: entry.page.id,
                title: entry.page.title,
                icon: entry.page.icon,
                path: ancestors.reversed(),
                score: entry.score,
                titleMatch: entry.titleMatch,
                snippet: snippet(in: entry.body, terms: terms)
            )
        }
    }

    // MARK: Graph

    /// Build the sample graph and place its nodes around a circle for the preview.
    private static func buildGraph(pages: [SamplePage], links: [SampleLink], options: GraphOptions) -> GraphSnapshot {
        let live = Set(pages.map(\.id))
        let byID = Dictionary(pages.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var order: [String] = []
        var nodes: [String: GraphNode] = [:]
        var found: [GraphLink] = []
        var seen = Set<String>()

        func rootID(of id: String) -> String {
            var current = id
            var steps = 0
            while steps < 256, let parent = byID[current]?.parentID, byID[parent] != nil {
                current = parent
                steps += 1
            }
            return current
        }
        func addLink(_ source: String, _ target: String, _ kind: GraphLinkKind) {
            if source == target { return }
            let key = source < target ? "\(source)|\(target)" : "\(target)|\(source)"
            if !seen.insert(key).inserted { return }
            found.append(GraphLink(source: source, target: target, kind: kind))
        }

        for page in pages {
            nodes[page.id] = GraphNode(
                id: page.id,
                label: page.title.isEmpty ? String(localized: "Untitled") : page.title,
                kind: .page,
                pageID: page.id,
                degree: 0,
                group: rootID(of: page.id),
                x: 0,
                y: 0
            )
            order.append(page.id)
        }
        for page in pages {
            for link in links where link.source == page.id && live.contains(link.target) {
                addLink(page.id, link.target, .link)
            }
            if options.hierarchy, let parent = page.parentID, live.contains(parent) {
                addLink(parent, page.id, .child)
            }
            if options.tags {
                for tag in page.tags {
                    let id = "#" + tag.lowercased()
                    if nodes[id] == nil {
                        nodes[id] = GraphNode(
                            id: id, label: "#" + tag, kind: .tag, pageID: nil, degree: 0, group: id, x: 0, y: 0
                        )
                        order.append(id)
                    }
                    addLink(page.id, id, .tag)
                }
            }
        }
        for link in found {
            nodes[link.source]?.degree += 1
            nodes[link.target]?.degree += 1
        }

        var kept = order
        if let focus = options.focus, nodes[focus] != nil {
            var near: Set<String> = [focus]
            for _ in 0 ..< max(1, options.depth) {
                for link in found {
                    if near.contains(link.source) {
                        near.insert(link.target)
                    } else if near.contains(link.target) {
                        near.insert(link.source)
                    }
                }
            }
            kept = kept.filter { near.contains($0) }
        } else if !options.orphans {
            kept = kept.filter { (nodes[$0]?.degree ?? 0) > 0 }
        }

        let count = Double(max(kept.count, 1))
        var placed: [GraphNode] = []
        for (index, id) in kept.enumerated() {
            guard var node = nodes[id] else { continue }
            let angle = 2 * Double.pi * Double(index) / count
            node.x = (100 * cos(angle) * 1000).rounded() / 1000
            node.y = (100 * sin(angle) * 1000).rounded() / 1000
            placed.append(node)
        }
        let survivors = Set(kept)
        return GraphSnapshot(
            nodes: placed,
            links: found.filter { survivors.contains($0.source) && survivors.contains($0.target) }
        )
    }

    // MARK: Sample data

    static let samplePages: [SamplePage] = [
        SamplePage(
            id: "home", parentID: nil, path: "Home.md", title: "Home", icon: "🏠",
            body: ["Welcome to the fixture vault. See [[Projects]], [[Notes]], [[Ideas]], [[Journal]] and [[Oversize page]]."],
            updatedAt: 10
        ),
        SamplePage(
            id: "projects", parentID: nil, path: "Projects.md", title: "Projects",
            body: ["Active work: [[Basa]] and [[Orchard]]."],
            updatedAt: 9
        ),
        SamplePage(
            id: "basa", parentID: "projects", path: "Projects/Basa.md", title: "Basa",
            tags: ["project"],
            body: ["A personal knowledge base. Reference: [[Orchard]].", "The graph view is next."],
            updatedAt: 8
        ),
        SamplePage(
            id: "orchard", parentID: "projects", path: "Projects/Orchard.md", title: "Orchard",
            tags: ["project", "reference"],
            body: ["A small orchard behind the house.", "Notes from the café about pruning the apple trees."],
            updatedAt: 7
        ),
        SamplePage(
            id: "notes", parentID: nil, path: "Notes.md", title: "Notes", hasFile: false,
            updatedAt: 0
        ),
        SamplePage(
            id: "ideas", parentID: "notes", path: "Notes/Ideas.md", title: "Ideas", icon: "💡",
            tags: ["idea"],
            body: ["Link the graph to search. See [[Basa]]."],
            updatedAt: 6
        ),
        SamplePage(
            id: "journal", parentID: nil, path: "Journal.md", title: "Journal", kind: .journal,
            body: ["Daily notes live below."],
            updatedAt: 5
        ),
        SamplePage(
            id: "daily-2026-11-11", parentID: "journal", path: "Journal/2026-11-11.md", title: "2026-11-11",
            body: ["Reviewed the plan for [[Basa]]."],
            updatedAt: 4
        ),
        SamplePage(
            id: "oversize", parentID: nil, path: "Oversize page.md", title: "Oversize page",
            body: ["The page is over the size limit, so it opens read-only."],
            readOnly: ReadOnlyReason(
                code: ReadOnlyReason.Code.overLimit,
                message: "The page is over the size limit and opens read-only."
            ),
            updatedAt: 3
        ),
        SamplePage(
            id: "lonely", parentID: nil, path: "Lonely page.md", title: "Lonely page",
            body: ["Nothing links here."],
            updatedAt: 2
        ),
    ]

    static let sampleLinks: [SampleLink] = [
        SampleLink(source: "home", target: "projects", context: "See [[Projects]]"),
        SampleLink(source: "home", target: "notes", context: "[[Notes]]"),
        SampleLink(source: "home", target: "ideas", context: "[[Ideas]]"),
        SampleLink(source: "home", target: "journal", context: "[[Journal]]"),
        SampleLink(source: "home", target: "oversize", context: "[[Oversize page]]"),
        SampleLink(source: "projects", target: "basa", context: "Active work: [[Basa]]"),
        SampleLink(source: "projects", target: "orchard", context: "and [[Orchard]]"),
        SampleLink(source: "basa", target: "orchard", context: "Reference: [[Orchard]]"),
        SampleLink(source: "ideas", target: "basa", context: "See [[Basa]]"),
        SampleLink(source: "daily-2026-11-11", target: "basa", context: "Reviewed the plan for [[Basa]]"),
    ]
}


actor FakePageEditing: PageEditing {
    var loadResult: Result<String, VaultStoreError>
    var writes: [[String]]
    var externalChanges: [String?]
    var keepMineResult: Result<String, VaultStoreError>
    var refreshResult: Result<Void, VaultStoreError>
    private(set) var patchResults: [(String, Bool)] = []
    private(set) var writeRequests: [String] = []
    private(set) var refreshRequests: [(String, String)] = []

    init(load: Result<String, VaultStoreError> = .failure(.internalFailure(message: "not scripted")),
         writes: [[String]] = [], externalChanges: [String?] = [],
         keepMine: Result<String, VaultStoreError> = .failure(.internalFailure(message: "not scripted")),
         refresh: Result<Void, VaultStoreError> = .success(())) {
        self.loadResult = load; self.writes = writes; self.externalChanges = externalChanges
        self.keepMineResult = keepMine; self.refreshResult = refresh
    }
    func load() async throws -> String { try loadResult.get() }
    func write(json: String) async -> [String] {
        writeRequests.append(json)
        return writes.isEmpty ? ["{\"type\":\"ack\",\"requestId\":\"\",\"ok\":false,\"outcome\":\"rejected\",\"error\":\"not scripted\"}"] : writes.removeFirst()
    }
    func externalChange() async -> String? { externalChanges.isEmpty ? nil : externalChanges.removeFirst() }
    func patchResult(toRevision: String, applied: Bool) async { patchResults.append((toRevision, applied)) }
    func refreshConflictCopy(copy: String, docJSON: String) async throws {
        refreshRequests.append((copy, docJSON)); try refreshResult.get()
    }
    func keepMine(copy: String) async throws -> String { try keepMineResult.get() }
}
