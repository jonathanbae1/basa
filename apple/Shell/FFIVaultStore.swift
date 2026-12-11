import Foundation

// New in Basa: the `VaultStore` over the generated `VaultHandle` (spec/FFI.md, section 5). This is
// the one file of the shell that names the UniFFI types. The FFI calls block, so every call runs on a
// background executor; the field-by-field mapping only renames fields and widens integers. `VaultError`
// maps to `VaultStoreError` case for case.

final class FFIVaultStore: VaultStore, Sendable {
    private let handle: VaultHandle
    let vaultRoot: URL?
    let stateDirectory: URL?

    init(handle: VaultHandle, vaultRoot: URL? = nil, stateDirectory: URL? = nil) {
        self.handle = handle
        self.vaultRoot = vaultRoot
        self.stateDirectory = stateDirectory
    }

    /// `<state root>/vaults/<key>/` (FORMAT ST-1). The state root is `$BASA_STATE_DIR` when set and not empty, else
    /// `~/Library/Application Support/Basa` (on the iPhone `~` is the app's container), as the core finds it; `<key>` is the
    /// one the core names the vault's state directory with. Read when the vault is opened, because the core's answer waits
    /// for the vault's lock.
    private static func stateDirectory(of handle: VaultHandle, stateRoot: URL?) -> URL? {
        let key = handle.stateKey()
        guard !key.isEmpty else { return nil }
        let root: URL
        if let stateRoot {
            root = stateRoot
        } else if let override = ProcessInfo.processInfo.environment["BASA_STATE_DIR"], !override.isEmpty {
            root = URL(fileURLWithPath: override, isDirectory: true)
        } else {
            root = URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true)
                .appendingPathComponent("Library/Application Support/Basa", isDirectory: true)
        }
        return root.appendingPathComponent("vaults", isDirectory: true).appendingPathComponent(key, isDirectory: true)
    }

    /// The key of the vault's local state directory (FORMAT ST-1), the same on every launch.
    var stateKey: String { handle.stateKey() }

    /// Opens the vault folder at `path`. The scan and the index build run off the calling actor.
    static func open(path: String) async throws -> FFIVaultStore {
        let (handle, state) = try await run {
            let handle = try VaultHandle.open(path: path)
            return (handle, stateDirectory(of: handle, stateRoot: nil))
        }
        return FFIVaultStore(handle: handle, vaultRoot: URL(fileURLWithPath: path, isDirectory: true), stateDirectory: state)
    }

    /// Opens the vault folder at `path` with its index state under `stateRoot`, not under the user's state directory. The
    /// template preview opens a temporary copy of a starter this way.
    static func open(path: String, stateRoot: String) async throws -> FFIVaultStore {
        let (handle, state) = try await run {
            let handle = try VaultHandle.openIn(path: path, stateRoot: stateRoot)
            return (handle, stateDirectory(of: handle, stateRoot: URL(fileURLWithPath: stateRoot, isDirectory: true)))
        }
        return FFIVaultStore(handle: handle, vaultRoot: URL(fileURLWithPath: path, isDirectory: true), stateDirectory: state)
    }

    #if os(macOS)
    /// Creates a new vault from a Notion export without blocking the window.
    static func importNotion(source: URL, target: URL, activeVault: URL?) async throws -> [String] {
        try await run {
            try importNotionVault(source: source.path, target: target.path, activeVault: activeVault?.path)
        }
    }
    #endif

    func openPage(id: PageID) async throws -> any PageEditing {
        let handle = handle
        return try await Self.run { FFIPageEditing(session: try handle.openPage(pageId: id)) }
    }

    func execute(json: String) async -> String {
        let handle = handle
        return await Task.detached { handle.execute(requestJson: json) }.value
    }

    func storeFile(name: String, bytes: Data) async throws -> String {
        let handle = handle
        return try await Self.run { try handle.storeFile(name: name, bytes: bytes) }
    }

    func embedHtml(pageID: PageID, anchor: String?) async -> String? {
        let handle = handle
        return await Task.detached { handle.embedHtml(pageId: pageID, anchor: anchor) }.value
    }

    func reorder(pageID: PageID, newIndex: UInt32) async throws -> String {
        let handle = handle
        return try await Self.run { try handle.reorder(pageId: pageID, newIndex: newIndex) }
    }

    func watching() async -> Bool {
        let handle = handle
        return await Task.detached { handle.watching() }.value
    }

    // MARK: VaultStore

    func pageTree() async throws -> [PageNode] {
        let handle = handle
        return try await Self.run { handle.pageTree().map(PageNode.init) }
    }

    func readPage(id: PageID) async throws -> PageContent {
        let handle = handle
        return try await Self.run { PageContent(try handle.readPage(pageId: id)) }
    }

    func mirrorJSON() async throws -> String {
        let handle = handle
        return try await Self.run { handle.mirrorJson() }
    }

    func search(_ query: String, limit: Int) async throws -> [SearchHit] {
        let handle = handle
        let capped = UInt32(clamping: max(limit, 0))
        return try await Self.run { handle.search(query: query, limit: capped).map(SearchHit.init) }
    }

    func backlinks(of id: PageID) async throws -> [Backlink] {
        let handle = handle
        return try await Self.run { try handle.backlinks(pageId: id).map(Backlink.init) }
    }

    func graph(options: GraphOptions) async throws -> GraphSnapshot {
        let handle = handle
        let ffiOptions = FfiGraphOptions(options)
        return try await Self.run { GraphSnapshot(handle.graph(options: ffiOptions)) }
    }

    func today(localDate: String) async throws -> DailyNote {
        let handle = handle
        return try await Self.run { DailyNote(try handle.today(localDate: localDate)) }
    }

    func indexGeneration() async throws -> UInt64 {
        let handle = handle
        return try await Self.run { handle.indexGeneration() }
    }

    func tags() async throws -> [TagSummary] {
        let handle = handle
        return try await Self.run { handle.tags().map(TagSummary.init) }
    }

    func pages(withTag tag: String) async throws -> [PageRef] {
        let handle = handle
        return try await Self.run { handle.pagesWithTag(tag: tag).map(PageRef.init) }
    }

    func tasks() async throws -> [TaskItem] {
        let handle = handle
        return try await Self.run { handle.tasks().map(TaskItem.init) }
    }

    func favorites() async throws -> [PageRef] {
        let handle = handle
        return try await Self.run { handle.favorites().map(PageRef.init) }
    }

    func trash() async throws -> [TrashedPage] {
        let handle = handle
        return try await Self.run { handle.trash().map(TrashedPage.init) }
    }

    func files() async throws -> [VaultFile] {
        let handle = handle
        return try await Self.run { handle.listFiles().map(VaultFile.init) }
    }

    func exportMarkdown(pageID: PageID, to directory: URL) async throws -> URL {
        let handle = handle
        let destination = directory.path
        let written = try await Self.run { try handle.exportMarkdown(pageId: pageID, destinationDir: destination) }
        return URL(fileURLWithPath: written)
    }

    func pageMarkdown(pageID: PageID) async throws -> String {
        let handle = handle
        return try await Self.run { try handle.pageMarkdown(pageId: pageID) }
    }

    func versions(of id: PageID) async throws -> [PageVersion] {
        let handle = handle
        return try await Self.run { try handle.pageVersions(pageId: id).map(PageVersion.init) }
    }

    func diff(of id: PageID, from: Revision?, to: Revision?) async throws -> PageDiff {
        let handle = handle
        return try await Self.run { PageDiff(try handle.pageDiff(pageId: id, fromRevision: from, toRevision: to)) }
    }

    func restore(_ id: PageID, to revision: Revision) async throws -> Revision {
        let handle = handle
        return try await Self.run { try handle.restoreVersion(pageId: id, revision: revision) }
    }

    func revert(_ id: PageID, old: Revision?, new: Revision) async throws -> RevertResult {
        let handle = handle
        return try await Self.run {
            let outcome = try handle.revertChange(pageId: id, oldRevision: old, newRevision: new)
            return RevertResult(written: outcome.revision, against: outcome.against)
        }
    }

    func agentChanges(since: Date) async -> [AgentChange] {
        let handle = handle
        let sinceMs = UInt64(max(since.timeIntervalSince1970, 0) * 1000)
        return await Task.detached { handle.agentChanges(sinceMs: sinceMs).map(AgentChange.init) }.value
    }

    func changes() -> AsyncStream<VaultChange> {
        AsyncStream { continuation in
            let handle = handle
            let subscription = Task.detached { [weak handle] in
                handle?.subscribe(subscriber: ChangeForwarder(continuation: continuation))
            }
            continuation.onTermination = { [weak handle] _ in
                Task.detached {
                    if let token = await subscription.value {
                        handle?.unsubscribe(token: token)
                    }
                }
            }
        }
    }

    // MARK: Threading

    /// Runs a blocking FFI call off the calling actor and maps `VaultError` to `VaultStoreError`.
    fileprivate static func run<T: Sendable>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
        do {
            return try await Task.detached(priority: .userInitiated, operation: body).value
        } catch let error as VaultError {
            throw VaultStoreError(error)
        }
    }
}

// MARK: - Sync

extension FFIVaultStore: VaultSyncing {
    func syncConfig() async throws -> SyncHub? {
        let handle = handle
        return try await Self.run { try handle.syncConfig().map { SyncHub(url: $0.url, device: $0.device) } }
    }

    func syncConfigure(url: String, device: String) async throws {
        let handle = handle
        try await Self.run { try handle.syncConfigure(hubUrl: url, deviceName: device) }
    }

    /// Blocks for the length of the cycle, on a background thread; the core holds the vault only for its short steps.
    func syncNow(token: String) async throws -> SyncReport {
        let handle = handle
        return try await Self.run { SyncReport(try handle.syncNow(token: token)) }
    }

    /// Reads the hold file; no cycle, no request.
    func syncHold() async throws -> SyncHold? {
        let handle = handle
        return try await Self.run { try handle.syncHold().map(SyncHold.init) }
    }

    /// Waits up to 10 s for a running cycle, on a background thread.
    func syncRelease(_ shown: SyncHold) async throws -> SyncHold? {
        let handle = handle
        return try await Self.run { try handle.syncRelease(holder: shown.holder, takenMs: shown.takenMs).map(SyncHold.init) }
    }
}

extension SyncHold {
    init(_ hold: FfiSyncHold) {
        self.init(
            holder: hold.holder, reason: hold.reason, takenMs: hold.takenMs,
            expires: Date(timeIntervalSince1970: Double(hold.expiresMs) / 1000), expired: hold.expired
        )
    }
}

extension SyncCounts {
    init(_ counts: FfiSyncCounts) {
        self.init(puts: Int(counts.puts), moves: Int(counts.moves), deletes: Int(counts.deletes))
    }
}

extension SyncReport {
    init(_ report: FfiSyncReport) {
        self.init(
            finished: Date(timeIntervalSince1970: Double(report.finishedMs) / 1000), device: report.device,
            complete: report.complete, pushed: SyncCounts(report.pushed), adopted: SyncCounts(report.adopted),
            conflicts: report.conflicts.map { SyncConflict(path: $0.path, copy: $0.conflictFile) },
            rejected: report.rejected.map {
                SyncNote(path: $0.path, reason: [$0.code, $0.message].compactMap { $0 }.joined(separator: ": "))
            },
            deferred: report.deferred.map { SyncNote(path: $0.path, reason: $0.reason) },
            excluded: report.excluded.map { SyncNote(path: $0.item, reason: $0.reason) },
            incompleteLocal: report.incompleteLocal, incompleteHub: report.incompleteHub,
            warnings: report.warnings, errors: report.errors, held: report.held.map(SyncHold.init)
        )
    }
}

private final class FFIPageEditing: PageEditing {
    private let session: PageSession

    init(session: PageSession) {
        self.session = session
    }

    func load() async throws -> String {
        let session = session
        return try await FFIVaultStore.run { try session.load() }
    }

    func write(json: String) async -> [String] {
        let session = session
        return await Task.detached { session.write(writeJson: json) }.value
    }

    func externalChange() async -> String? {
        let session = session
        return await Task.detached { session.externalChange() }.value
    }

    func patchResult(toRevision: String, applied: Bool) async {
        let session = session
        await Task.detached { session.patchResult(toRevision: toRevision, applied: applied) }.value
    }

    func refreshConflictCopy(copy: String, docJSON: String) async throws {
        let session = session
        try await FFIVaultStore.run { try session.refreshConflictCopy(copy: copy, docJson: docJSON) }
    }

    func keepMine(copy: String) async throws -> String {
        let session = session
        return try await FFIVaultStore.run { try session.keepMine(copy: copy) }
    }
}

/// Receives the core's change batches on a thread the core owns and yields them to a stream. It returns at
/// once and never calls the handle (spec/FFI.md, section 4.7).
private final class ChangeForwarder: VaultSubscriber {
    private let continuation: AsyncStream<VaultChange>.Continuation

    init(continuation: AsyncStream<VaultChange>.Continuation) {
        self.continuation = continuation
    }

    func onEvent(event: FfiChangeEvent) {
        continuation.yield(VaultChange(event))
    }
}

// MARK: - Mapping

extension VaultStoreError {
    init(_ error: VaultError) {
        switch error {
        case let .NotADirectory(path): self = .notADirectory(path: path)
        case let .Io(path, message): self = .io(path: path, message: message)
        case let .PageNotFound(pageId): self = .pageNotFound(pageID: pageId)
        case let .InvalidArgument(name, message): self = .invalidArgument(name: name, message: message)
        case let .WriteRefused(message): self = .writeRefused(message: message)
        case let .Internal(message): self = .internalFailure(message: message)
        }
    }
}

extension PageKind {
    init(_ kind: FfiPageKind) {
        switch kind {
        case .page: self = .page
        case .journal: self = .journal
        case .templates: self = .templates
        case .database: self = .database
        case .canvas: self = .canvas
        }
    }
}

extension PageNode {
    init(_ node: FfiPageNode) {
        self.init(
            id: node.id, parentID: node.parentId, path: node.path, title: node.title, icon: node.icon,
            kind: PageKind(node.kind), depth: Int(node.depth), hasFile: node.hasFile
        )
    }
}

extension PageContent {
    init(_ page: FfiPageRead) {
        self.init(
            id: page.pageId, path: page.path, title: page.title, revision: page.revision, docJSON: page.docJson,
            readOnly: page.readOnly.map { ReadOnlyReason(code: $0.code, message: $0.message) }
        )
    }
}

extension SearchHit {
    init(_ hit: FfiSearchHit) {
        self.init(
            pageID: hit.pageId, title: hit.title, icon: hit.icon, path: hit.path, score: hit.score,
            titleMatch: hit.titleMatch,
            snippet: hit.snippet.map { SearchSnippet(before: $0.before, match: $0.matched, after: $0.after) }
        )
    }
}

extension Backlink {
    init(_ link: FfiBacklink) {
        self.init(sourceID: link.sourceId, title: link.title, icon: link.icon, contexts: link.contexts)
    }
}

extension FfiGraphOptions {
    init(_ options: GraphOptions) {
        self.init(
            orphans: options.orphans, tags: options.tags, hierarchy: options.hierarchy, focus: options.focus,
            depth: UInt32(clamping: max(options.depth, 0))
        )
    }
}

extension GraphSnapshot {
    init(_ graph: FfiGraph) {
        self.init(
            nodes: graph.nodes.map { node in
                GraphNode(
                    id: node.id, label: node.label, kind: node.kind == .tag ? .tag : .page, pageID: node.pageId,
                    degree: Int(node.degree), group: node.group, x: node.x, y: node.y
                )
            },
            links: graph.links.map { link in
                let kind: GraphLinkKind
                switch link.kind {
                case .link: kind = .link
                case .child: kind = .child
                case .tag: kind = .tag
                }
                return GraphLink(source: link.source, target: link.target, kind: kind)
            }
        )
    }
}

extension DailyNote {
    init(_ note: FfiDailyNote) {
        self.init(pageID: note.pageId, path: note.path, created: note.created)
    }
}

extension TagSummary {
    init(_ tag: FfiTag) {
        self.init(name: tag.name, count: Int(tag.count))
    }
}

extension PageRef {
    init(_ page: FfiPageRef) {
        self.init(id: page.id, title: page.title, icon: page.icon, path: page.path)
    }
}

extension TaskItem {
    init(_ task: FfiTask) {
        self.init(
            pageID: task.pageId, pageTitle: task.pageTitle, pageIcon: task.pageIcon, index: Int(task.index),
            text: task.text, checked: task.checked, due: task.due, ownTags: task.ownTags, pageTags: task.pageTags
        )
    }
}

extension TrashedPage {
    /// `trashedAt` is milliseconds since 1970.
    init(_ page: FfiTrashedPage) {
        self.init(
            id: page.id, title: page.title, icon: page.icon, path: page.path,
            trashedAt: Date(timeIntervalSince1970: Double(page.trashedAt) / 1000), restoreTo: page.restoreTo
        )
    }
}

extension VaultFile {
    /// `modifiedAt` is milliseconds since 1970.
    init(_ file: FfiVaultFile) {
        self.init(
            path: file.path, size: Int64(clamping: file.size),
            modified: Date(timeIntervalSince1970: file.modifiedAt / 1000), linkedFrom: file.linkedFrom.map(PageRef.init)
        )
    }
}

extension VaultChange {
    init(_ event: FfiChangeEvent) {
        self.init(
            generation: event.generation, changed: event.changed, removed: event.removed, files: event.files,
            origin: { switch event.origin { case .coordinated: .coordinated; case .direct: .direct; case .sync: .sync } }()
        )
    }
}

extension PageVersion {
    init(_ version: FfiVersion) {
        let source: VersionSource
        switch version.source {
        case .current: source = .current
        case .change: source = .change
        case .snapshot: source = .snapshot
        }
        self.init(
            revision: version.revision, timeMs: version.tMs, writer: version.writer, source: source, kind: version.kind
        )
    }
}

extension PageDiff {
    init(_ diff: FfiPageDiff) {
        self.init(
            frontmatter: diff.frontmatter.map { FrontmatterChange(key: $0.key, old: $0.old, new: $0.new) },
            hunks: diff.hunks.map { hunk in
                DiffHunk(
                    oldStart: Int(hunk.oldStart), newStart: Int(hunk.newStart),
                    lines: hunk.lines.map { line in
                        let kind: DiffLineKind
                        switch line.kind {
                        case .context: kind = .context
                        case .added: kind = .added
                        case .removed: kind = .removed
                        }
                        return DiffLine(
                            kind: kind, text: line.text,
                            // a range the core reports reversed is empty, not a trap
                            changed: line.changed.map { Int($0.start) ..< max(Int($0.start), Int($0.end)) }
                        )
                    }
                )
            },
            identical: diff.identical
        )
    }
}

extension AgentChange {
    init(_ change: FfiAgentChange) {
        self.init(
            pageID: change.pageId, title: change.title, path: change.path, timeMs: change.tMs, writer: change.writer,
            kind: change.kind, oldRevision: change.oldRevision, newRevision: change.newRevision
        )
    }
}
