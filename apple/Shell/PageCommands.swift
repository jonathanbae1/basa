import Foundation
import Observation

// New in Basa: the page commands the shell sends itself, rather than through the editor's
// bridge: rename, icon, favorite, task check, trash, restore, delete forever, empty trash, move and duplicate. Each is a
// one-command `execute` batch through `VaultStore.execute(json:)`, the call the editor's own commands and New Page use, with no `bases` (a page absent from `bases` is written against its file's current revision),
// except a trash given the revision it was decided on. The core answers with a `commandResult`; a refused batch throws `VaultStoreError.writeRefused` carrying the core's `error`.
//
// One instance per open vault: `ShellModels.commands`.
// Every batch is registered in `NativeCommands` while it runs. The shell sends these from untracked tasks, with no
// editor involved (a Home tab has no open page), so quit and window close wait on that registry rather than on a page.

/// The child was saved, so callers can still show it even when a late parent write was refused.
struct SavedSubpageWithoutLink: LocalizedError {
    let id: PageID
    let path: String?
    let reason: String

    var errorDescription: String? {
        if let path {
            String(localized: "The subpage was saved at “\(path)”, but its link could not be added to the parent page: \(reason)")
        } else {
            String(localized: "The subpage was saved (page ID: \(id) in the sidebar), but its link could not be added to the parent page: \(reason)")
        }
    }
}

@MainActor @Observable
final class PageCommands {
    private let store: any VaultStore
    private let now: () -> Date
    private let makeID: () -> PageID
    private(set) var mirror: [MirrorEntry] = []

    init(store: any VaultStore, now: @escaping () -> Date = Date.init, makeID: @escaping () -> PageID = PageCommands.randomID) {
        self.store = store
        self.now = now
        self.makeID = makeID
    }

    /// A new page id from 12 random bytes in the URL-safe base64 alphabet, which the core accepts (`^[A-Za-z0-9_-]{1,64}$`).
    nonisolated static func randomID() -> PageID {
        Data((0..<12).map { _ in UInt8.random(in: 0...255) }).base64EncodedString()
            .replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
    }

    func rename(_ id: PageID, to title: String) async throws {
        try await run(["type": "page.rename", "id": id, "title": title, "now": nowMillis])
    }

    /// Sets the page's icon (an emoji); `nil` removes it.
    func setIcon(_ id: PageID, _ icon: String?) async throws {
        try await run(["type": "page.setIcon", "id": id, "icon": icon ?? NSNull(), "now": nowMillis])
    }

    func reloadMirror() async throws {
        mirror = try MirrorEntry.decode(json: await store.mirrorJSON())
    }

    func setHideTasks(_ id: PageID, _ hide: Bool) async throws {
        try await run(["type": "page.setHideTasks", "id": id, "hide": hide, "now": nowMillis])
        try await reloadMirror()
    }

    func hidesTasks(_ id: PageID) -> Bool {
        mirror.first { $0.id == id }?.hideTasks ?? false
    }

    func hiddenByAncestor(_ id: PageID) -> Bool {
        var parent = mirror.first { $0.id == id }?.parent
        var visited: Set<PageID> = []
        while let current = parent, visited.insert(current).inserted {
            guard let page = mirror.first(where: { $0.id == current }) else { break }
            if page.hideTasks || page.kind == .templates { return true }
            parent = page.parent
        }
        return false
    }

    var hiddenPages: [MirrorEntry] {
        mirror.filter { page in
            guard page.hideTasks, page.kind != .templates, page.trashedAt == nil else { return false }
            var parent = page.parent
            var visited: Set<PageID> = []
            while let current = parent, visited.insert(current).inserted {
                guard let ancestor = mirror.first(where: { $0.id == current }) else { break }
                if ancestor.kind == .templates || ancestor.trashedAt != nil { return false }
                parent = ancestor.parent
            }
            return true
        }
    }

    /// Adds the page to the favorites, or removes it. `index` is the position among the favorites; without it a new
    /// favorite goes last.
    func setFavorite(_ id: PageID, _ favorite: Bool, index: Int? = nil) async throws {
        var command: [String: Any] = ["type": "page.setFavorite", "id": id, "favorite": favorite]
        if let index { command["index"] = index }
        try await run(command)
    }

    func setTaskChecked(pageID: PageID, index: Int, checked: Bool) async throws {
        try await run(["type": "task.setChecked", "pageId": pageID, "index": index, "checked": checked, "now": nowMillis])
    }

    /// Moves the page, with its subpages, to the trash. With `base`, the core trashes it only while its file still has that
    /// revision (a stale base is a conflict and nothing moves); without, against the file as it is now.
    func trash(_ id: PageID, base: Revision? = nil) async throws {
        try await run(["type": "page.trash", "id": id, "now": nowMillis], bases: base.map { [id: $0] } ?? [:])
    }

    func restore(_ id: PageID) async throws {
        try await run(["type": "page.restore", "id": id])
    }

    /// Deletes a trashed page for good.
    func deleteForever(_ id: PageID) async throws {
        try await run(["type": "page.deleteForever", "id": id])
    }

    func emptyTrash() async throws {
        try await run(["type": "trash.empty"])
    }

    /// Moves the page under `parent` (`nil`: the top level), at `index` among its new siblings when given.
    func move(_ id: PageID, to parent: PageID?, index: Int? = nil) async throws {
        var command: [String: Any] = ["type": "page.move", "id": id, "parentId": parent ?? NSNull()]
        if let index { command["index"] = index }
        try await run(command)
    }

    /// Copies the page and its subpages beside it; returns the id of the copy.
    @discardableResult
    func duplicate(_ id: PageID) async throws -> PageID {
        let copy = makeID()
        try await run(["type": "page.duplicate", "id": id, "newId": copy, "now": nowMillis])
        return copy
    }

    /// Makes a blank page and links it from `parent` when it has one.
    func createPage(under parent: PageID?, title: String) async throws -> PageID {
        let id = makeID()
        try await runCreation([
            "type": "page.create", "id": id, "parentId": parent ?? NSNull(), "now": nowMillis, "title": title,
        ], id: id, parent: parent)
        return id
    }

    /// Makes a page from the template page `templateID` under `parent` (`nil`: the top level); under a database it is a row
    /// with the template's values. The core copies the body and subpages and fills `{{title}}`, `{{date}}` and `{{time}}` for
    /// the local day; without `title` the page is named after the template. Returns the new page's id.
    @discardableResult
    func createFromTemplate(_ templateID: PageID, under parent: PageID?, title: String? = nil) async throws -> PageID {
        let id = makeID()
        var command: [String: Any] = [
            "type": "page.createFromTemplate", "id": id, "templateId": templateID, "parentId": parent ?? NSNull(),
            "now": nowMillis, "tzOffsetMinutes": zoneOffsetMinutes,
        ]
        if let title { command["title"] = title }
        try await runCreation(command, id: id, parent: parent, linkingDatabaseRow: false)
        return id
    }

    /// Copies the page and its subpages under the Templates page, made when the vault has none; `templateFor` names the
    /// database whose rows it makes (a row saved without it is a template of its own database). Returns the template's id.
    @discardableResult
    func saveAsTemplate(_ pageID: PageID, templateFor: PageID? = nil) async throws -> PageID {
        let id = makeID()
        var command: [String: Any] = ["type": "page.saveAsTemplate", "pageId": pageID, "id": id, "now": nowMillis]
        if let templateFor { command["templateFor"] = templateFor }
        try await run(command)
        return id
    }

    /// Makes a page from a starter of the app, the pages of its folder (`page.createFromFolder`): the root page as the new
    /// page, its rows or subpages with their values, and its row templates under the vault's Templates page, pointing at the
    /// copy of their database. The core fills the placeholders for the local day and points links between the starter's pages
    /// at the copies. Returns the id of the root page.
    @discardableResult
    func createFromFolder(_ files: [StarterFile], under parent: PageID?, title: String? = nil) async throws -> PageID {
        let id = makeID()
        var command: [String: Any] = [
            "type": "page.createFromFolder", "id": id, "parentId": parent ?? NSNull(), "now": nowMillis,
            "files": files.map { ["path": $0.path, "text": $0.text] }, "tzOffsetMinutes": zoneOffsetMinutes,
        ]
        if let title { command["title"] = title }
        try await runCreation(command, id: id, parent: parent)
        return id
    }

    /// Imports the Markdown file `text` as a new page under `parent` (`nil`: the top level): a one-file starter that the core
    /// copies as written (`literal`), so `{{date}}` and the like stay in the text. The page is titled by the file's own
    /// `title:` when it has one, else by `stem`, the file's name without its extension; a name that is taken gets a numeric
    /// suffix. The frontmatter stays, except the `id:` (the page gets a new one) and the keys that belong to the vault's
    /// own bookkeeping. Returns the new page's id.
    @discardableResult
    func importMarkdown(_ text: String, named stem: String, under parent: PageID?) async throws -> PageID {
        let id = makeID()
        try await runCreation([
            "type": "page.createFromFolder", "id": id, "parentId": parent ?? NSNull(), "now": nowMillis,
            "files": [["path": MarkdownImport.starterPath(forStem: stem), "text": text]], "literal": true,
        ], id: id, parent: parent)
        return id
    }

    /// Fills the empty page `page` from the template page `templateID` (`page.applyTemplate`): the page keeps its id and its
    /// place, and takes the template's body, icon, cover and properties with the tokens filled for the local day; the
    /// template's subpages become its children. The core refuses a page that has a body, properties or subpages. A tab that
    /// shows the page loads it again, since the file changed behind its editor.
    func applyTemplate(_ templateID: PageID, to page: PageID) async throws {
        try await run([
            "type": "page.applyTemplate", "id": page, "templateId": templateID, "now": nowMillis,
            "tzOffsetMinutes": zoneOffsetMinutes,
        ])
        EditCoordinator.reloadFilledPages([page])
    }

    /// Fills the empty page `page` from a starter of the app (`page.applyTemplate` with `folderFiles`): a database starter
    /// turns the page into that database, with its views, sample rows and row templates. A tab that shows the page loads it
    /// again.
    func applyFolder(_ files: [StarterFile], to page: PageID) async throws {
        try await run([
            "type": "page.applyTemplate", "id": page, "folderFiles": files.map { ["path": $0.path, "text": $0.text] },
            "now": nowMillis, "tzOffsetMinutes": zoneOffsetMinutes,
        ])
        EditCoordinator.reloadFilledPages([page])
    }

    /// Makes a database page with one Table view; its first column is the page title (Name), the properties come later.
    @discardableResult
    func createDatabase(under parent: PageID?, title: String = "Untitled database") async throws -> PageID {
        let id = makeID()
        let database: [String: Any] = [
            "properties": [Any](),
            "views": [["id": makeID(), "name": "Table", "type": "table"] as [String: Any]],
        ]
        try await runCreation([
            "type": "page.create", "id": id, "parentId": parent ?? NSNull(), "now": nowMillis, "title": title,
            "kind": "database", "database": database,
        ], id: id, parent: parent)
        return id
    }

    /// Minutes east of UTC at `now`, for the local day the core's placeholders show.
    private var zoneOffsetMinutes: Int { TimeZone.current.secondsFromGMT(for: now()) / 60 }

    private var nowMillis: Int64 { Int64((now().timeIntervalSince1970 * 1000).rounded()) }

    private func runCreation(
        _ command: [String: Any], id: PageID, parent: PageID?, linkingDatabaseRow: Bool = true
    ) async throws {
        NativeCommands.begin()
        defer { NativeCommands.end() }
        let parentIsDatabase = if let parent, !linkingDatabaseRow {
            try await store.pageTree().first { $0.id == parent }?.kind == .database
        } else {
            false
        }
        guard let parent, !parentIsDatabase else {
            try await execute(command)
            return
        }
        try await EditCoordinator.saveBeforeNativeEdit(of: parent, in: store)
        let editing = try await store.openPage(id: parent)
        let base = try await loadParentEdit(editing)
        try await execute(command)
        do {
            // The new page may resolve a previously unresolved link in the parent body. Read it back in that case
            // so the resolved link counts and we do not add a second one.
            let current = if Self.hasPageLink(in: base.doc, matching: { $0["target"] is String }) {
                try await loadParentEdit(editing)
            } else {
                base
            }
            try await appendLink(to: id, in: parent, editing: editing, base: current)
        } catch {
            // Never roll back by deleting a saved child; still open it and report the link failure.
            let path = try? await store.readPage(id: id).path
            throw SavedSubpageWithoutLink(id: id, path: path, reason: error.localizedDescription)
        }
    }

    private struct ParentEdit {
        let doc: [String: Any]
        let revision: Revision
        let generation: Int
    }

    private func loadParentEdit(_ editing: any PageEditing) async throws -> ParentEdit {
        guard let load = PageEditFlow.parse(try await editing.load()),
              let doc = load["doc"] as? [String: Any],
              let revision = load["revision"] as? String,
              let generation = load["generation"] as? Int
        else {
            throw VaultStoreError.internalFailure(message: "The core did not return an editable parent page.")
        }
        guard load["readOnly"] as? Bool != true else {
            let reason = load["readOnlyReason"] as? [String: Any]
            throw VaultStoreError.writeRefused(message: reason?["message"] as? String ?? String(localized: "The parent page is read-only."))
        }
        return ParentEdit(doc: doc, revision: revision, generation: generation)
    }

    /// Reuse the validated revision and let the core merge concurrent changes and serialize the link.
    private func appendLink(to child: PageID, in parent: PageID, editing: any PageEditing, base: ParentEdit) async throws {
        if Self.hasPageLink(in: base.doc, matching: { $0["id"] as? String == child }) { return }
        let blocks = base.doc["content"] as? [[String: Any]] ?? []
        let placeholder = blocks.count == 1 && blocks[0]["type"] as? String == "paragraph"
            && blocks[0]["content"] == nil && blocks[0]["attrs"] == nil
        let count = placeholder ? 0 : blocks.count
        let prefix = "b\(base.generation)-"
        let newID = "\(prefix)\(blocks.count)"
        var order = (0..<count).map { "\(prefix)\($0)" }
        order.append(newID)
        let write: [String: Any] = [
            "type": "write", "requestId": UUID().uuidString, "pageId": parent, "baseRevision": base.revision, "order": order,
            "blocks": [["id": newID, "node": ["type": "paragraph", "content": [
                ["type": "pageLink", "attrs": ["id": child]],
            ]]]],
        ]
        guard let json = PageEditFlow.encode(write),
              let first = await editing.write(json: json).first,
              let ack = PageEditFlow.parse(first),
              ack["type"] as? String == "ack"
        else {
            throw VaultStoreError.internalFailure(message: "The core did not acknowledge the parent page write.")
        }
        guard ack["ok"] as? Bool == true else {
            throw VaultStoreError.writeRefused(message: ack["error"] as? String ?? String(localized: "The parent page could not be saved."))
        }
    }

    private static func hasPageLink(in node: [String: Any], matching: ([String: Any]) -> Bool) -> Bool {
        if node["type"] as? String == "pageLink", let attrs = node["attrs"] as? [String: Any] {
            return matching(attrs)
        }
        return (node["content"] as? [[String: Any]])?.contains { hasPageLink(in: $0, matching: matching) } ?? false
    }

    private func run(_ command: [String: Any], bases: [String: String] = [:]) async throws {
        NativeCommands.begin()
        defer { NativeCommands.end() }
        try await execute(command, bases: bases)
    }

    private func execute(_ command: [String: Any], bases: [String: String] = [:]) async throws {
        let request: [String: Any] = [
            "type": "execute", "commandId": UUID().uuidString, "commands": [command], "bases": bases,
        ]
        let data = try JSONSerialization.data(withJSONObject: request, options: [.sortedKeys, .withoutEscapingSlashes])
        let reply = await store.execute(json: String(decoding: data, as: UTF8.self))
        guard let result = try? JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any],
              let ok = result["ok"] as? Bool
        else {
            throw VaultStoreError.internalFailure(message: "The core's reply to \(command["type"] ?? "a command") was not a command result.")
        }
        guard ok else {
            throw VaultStoreError.writeRefused(message: result["error"] as? String ?? "The command was refused.")
        }
    }
}

/// The process-wide registry of in-flight native command batches (`PageCommands.run`). A batch counts from the moment
/// `run` is called until the core's reply was read, also when it was refused or unreadable.
@MainActor
enum NativeCommands {
    private final class Watch {
        var timedOut = false
        var waiter: CheckedContinuation<Void, Never>?
        func resume() {
            let current = waiter
            waiter = nil
            current?.resume()
        }
    }

    private static var pending = 0
    private static var watches: [Watch] = []

    /// A native batch is running.
    static var hasPending: Bool { pending > 0 }

    fileprivate static func begin() { pending += 1 }

    fileprivate static func end() {
        pending -= 1
        if pending == 0 { watches.forEach { $0.resume() } }
    }

    /// Returns once every batch running now, and any started meanwhile, has finished: true. False when `timeout` passed
    /// first; the batches still finish on their own.
    static func drain(timeout: Duration) async -> Bool {
        guard pending > 0 else { return true }
        let watch = Watch()
        watches.append(watch)
        defer { watches.removeAll { $0 === watch } }
        let timer = Task { @MainActor in
            try? await Task.sleep(for: timeout)
            guard !Task.isCancelled else { return }
            watch.timedOut = true
            watch.resume()
        }
        await withCheckedContinuation { watch.waiter = $0 }
        timer.cancel()
        return !watch.timedOut
    }
}
