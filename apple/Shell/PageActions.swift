#if os(macOS)
import AppKit
#endif
import CryptoKit
import Foundation
import Observation

// New in Basa: what the sidebar's row menu, the toolbar's star and ⋯ menu,
// the Page and File menus do to a page. One instance per open vault (`ShellModels.actions`). It sends the commands
// (`PageCommands`), leaves a page before it is trashed, keeps the Undo toast, the Move To… request, the inline rename and the
// message of a failed action, which `PageActionsUI` shows. The rules it applies are in `PageActionRules`.

/// The toast after a page went to the Trash.
struct TrashToast: Identifiable, Equatable {
    let id = UUID()
    var pageID: PageID
    var title: String
}

/// A page the user asked to move; the Move To… sheet is shown while it is set.
struct MoveRequest: Identifiable, Equatable {
    var pageID: PageID
    var title: String
    var id: PageID { pageID }
}

/// The sidebar sections that list a page's row.
enum SidebarSite: Hashable {
    case tree, favorites
}

struct RenameTarget: Equatable {
    var id: PageID
    var site: SidebarSite
}

/// The notice after a page was saved as a template.
struct TemplateNotice: Identifiable, Equatable {
    let id = UUID()
    var title: String
}

@MainActor @Observable
final class PageActions {
    /// How long the toast offers Undo.
    static let toastDuration: Duration = .seconds(6)

    @ObservationIgnored let store: any VaultStore
    @ObservationIgnored let commands: PageCommands
    @ObservationIgnored let tabs: Tabs
    @ObservationIgnored let sidebar: SidebarModel
    @ObservationIgnored let favorites: FavoritesModel

    private(set) var toast: TrashToast?
    var moveRequest: MoveRequest?
    /// The page whose Version History sheet is shown (`PageActionsUI` presents it).
    var historyRequest: HistoryRequest?
    /// The sidebar row being renamed: the page and the section whose row shows the field (a page can be in several).
    private(set) var renaming: RenameTarget?
    /// The message of the last action that failed, shown in an alert until dismissed.
    var failure: String?
    /// The notice after a page was saved as a template.
    private(set) var templateNotice: TemplateNotice?

    /// The pages New page made in this app session, until one was left with something in it or trashed.
    @ObservationIgnored private var createdPages: Set<PageID> = []
    @ObservationIgnored private var toastTimer: Task<Void, Never>?
    @ObservationIgnored private var noticeTimer: Task<Void, Never>?

    init(store: any VaultStore, commands: PageCommands, tabs: Tabs, sidebar: SidebarModel, favorites: FavoritesModel) {
        self.store = store
        self.commands = commands
        self.tabs = tabs
        self.sidebar = sidebar
        self.favorites = favorites
    }

    private var navigation: Navigation { tabs.navigation }

    /// The page the selected tab shows.
    var shownPageID: PageID? { navigation.selectedID }

    func title(of id: PageID) -> String {
        let title = sidebar.displayTitle(of: id) ?? ""
        return title.isEmpty ? UnusedNewPage.defaultTitle : title
    }

    /// The text of a failed action: the core's own message for a refused write, without the error's prefix.
    static func message(for error: Error) -> String {
        if case .writeRefused(let message) = error as? VaultStoreError { return message }
        return error.localizedDescription
    }

    private func report(_ error: Error) {
        failure = Self.message(for: error)
    }

    // MARK: Opening and links

    func openInNewTab(_ id: PageID) {
        tabs.newTab(.page(id))
    }

    func copyLink(_ id: PageID) {
        PlatformPasteboard.setString("[[\(title(of: id))]]")
    }

    func fileURL(of id: PageID) -> URL? {
        guard let node = sidebar.tree.node(id), node.hasFile else { return nil }
        return store.vaultRoot?.appendingPathComponent(node.path)
    }

    #if os(macOS)
    func revealInFinder(_ id: PageID) {
        if let url = fileURL(of: id) { NSWorkspace.shared.activateFileViewerSelecting([url]) }
    }
    #endif

    // MARK: Favorites

    func isFavorite(_ id: PageID) -> Bool { favorites.contains(id) }

    func toggleFavorite(_ id: PageID) {
        let make = !isFavorite(id)
        Task {
            do {
                try await commands.setFavorite(id, make)
                await favorites.reload()
            } catch {
                report(error)
            }
        }
    }

    func hidesTasks(_ id: PageID) -> Bool { commands.hidesTasks(id) }

    func canToggleTasks(_ id: PageID) -> Bool {
        sidebar.tree.node(id)?.hasFile == true && !commands.hiddenByAncestor(id)
    }

    func toggleTasks(_ id: PageID) {
        Task {
            do {
                try await commands.setHideTasks(id, !commands.hidesTasks(id))
            } catch {
                report(error)
            }
        }
    }

    /// A favorite was dropped on another: it takes that favorite's place.
    func dropFavorite(_ moving: PageID, onto target: PageID) -> Bool {
        guard let index = FavoriteOrder.dropIndex(moving: moving, onto: target, in: favorites.pages.map(\.id)) else {
            return false
        }
        Task {
            do {
                try await commands.setFavorite(moving, true, index: index)
                await favorites.reload()
            } catch {
                report(error)
            }
        }
        return true
    }

    // MARK: Rename

    func beginRename(_ id: PageID, in site: SidebarSite) {
        renaming = RenameTarget(id: id, site: site)
    }

    func cancelRename() {
        renaming = nil
    }

    func isRenaming(_ id: PageID, in site: SidebarSite) -> Bool {
        renaming == RenameTarget(id: id, site: site)
    }

    /// Ends the rename of `id` with the text typed; an empty or unchanged title renames nothing. A second call for the same
    /// rename (Return, then the field losing the focus) does nothing.
    func commitRename(_ id: PageID, _ text: String) {
        guard renaming?.id == id else { return }
        renaming = nil
        let title = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty, title != sidebar.tree.node(id)?.title else { return }
        Task {
            do { try await commands.rename(id, to: title) } catch { report(error) }
        }
    }

    // MARK: Icon

    /// Opens the page, then has its editor open the emoji picker. The editor ignores the message until the page is loaded,
    /// so it is sent again until the picker is in the page.
    func changeIcon(of id: PageID) {
        Task {
            if navigation.selectedID != id { navigation.select(id) }
            for _ in 0..<80 {
                guard navigation.selectedID == id else { return }
                if let host = tabs.selected.host, host.pageID == id, host.session.readyNs != nil {
                    await host.openingSettled()
                    if await Self.openIconPicker(in: host, pageID: id) { return }
                }
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }

    private static func openIconPicker(in host: PageHost, pageID: PageID) async -> Bool {
        do { _ = try await host.session.send(.raw(["type": "openIconPicker", "pageId": pageID])) } catch { return false }
        try? await Task.sleep(for: .milliseconds(150))
        let shown = try? await host.session.controller.webView.callAsyncJavaScript(
            "return document.querySelector('.emoji-picker') !== null;", contentWorld: .page
        ) as? Bool
        return shown == true
    }

    // MARK: Duplicate and Move To…

    /// Copies the page with its subpages and shows the copy.
    func duplicate(_ id: PageID) {
        Task {
            do {
                let copy = try await commands.duplicate(id)
                navigation.select(copy)
            } catch {
                report(error)
            }
        }
    }

    // MARK: Templates

    /// Copies the page and its subpages under the Templates page; a row of a database becomes a template of that database.
    /// The notice says so and leads to the gallery.
    func saveAsTemplate(_ id: PageID) {
        let title = title(of: id)
        Task {
            do {
                try await commands.saveAsTemplate(id)
                showNotice(TemplateNotice(title: title))
            } catch {
                report(error)
            }
        }
    }

    /// The notice's "Open Templates": the gallery in the selected tab.
    func openTemplates() {
        dismissNotice()
        navigation.show(.templates)
    }

    private func showNotice(_ notice: TemplateNotice) {
        templateNotice = notice
        noticeTimer?.cancel()
        noticeTimer = Task { [weak self] in
            try? await Task.sleep(for: Self.toastDuration)
            guard !Task.isCancelled else { return }
            self?.dismissNotice(notice.id)
        }
    }

    func dismissNotice(_ id: UUID? = nil) {
        guard id == nil || templateNotice?.id == id else { return }
        noticeTimer?.cancel()
        templateNotice = nil
    }

    func requestMove(_ id: PageID) {
        moveRequest = MoveRequest(pageID: id, title: title(of: id))
    }

    /// Moves the page under `parent` (`nil`: the top level). Throws the core's refusal, which the sheet shows.
    func move(_ id: PageID, to parent: PageID?) async throws {
        try await commands.move(id, to: parent)
    }

    /// Makes a move dropped on the sidebar tree (`SidebarDrop`); a refusal of the core shows as the actions' failure.
    func drop(_ move: SidebarMove) async {
        do {
            try await commands.move(move.pageID, to: move.parent, index: move.index)
        } catch {
            report(error)
        }
    }

    // MARK: Trash with Undo

    /// Moves a page and its subpages to the Trash. A tab showing one of them leaves it first, by the leave protocol a page
    /// switch uses, and nothing is trashed when a leave is refused (the page's status bar says why). Each such tab then goes
    /// to its Back page, or Home, and the Undo toast follows. `unusedAt` is for a page New page made: the page was
    /// already left and judged unused at that file revision, so the core trashes it only while the file still has it; a
    /// page changed since is kept, quietly, as the user asked for nothing.
    func trash(_ id: PageID, unusedAt revision: Revision? = nil) async {
        let title = title(of: id)
        let subtree = MoveTargets.subtree(of: id, in: sidebar.tree)
        let affected = tabs.tabs.filter { tab in tab.navigation.selectedID.map(subtree.contains) ?? false }
        if revision == nil {
            for tab in affected { guard await tab.navigation.leavePage() else { return } }
        }
        for tab in affected { Self.stepAway(tab.navigation, from: subtree) }
        do {
            try await commands.trash(id, base: revision)
        } catch {
            if revision == nil { report(error) }
            return
        }
        for page in subtree { tabs.forget(page) }
        showToast(TrashToast(pageID: id, title: title))
    }

    /// The tab's page goes: Back's page when it is outside the trashed pages, otherwise Home.
    private static func stepAway(_ navigation: Navigation, from subtree: Set<PageID>) {
        if let back = navigation.backStack.last, let page = back.pageID, !subtree.contains(page) {
            navigation.goBack()
        } else {
            navigation.show(.home)
        }
    }

    private func showToast(_ toast: TrashToast) {
        self.toast = toast
        toastTimer?.cancel()
        toastTimer = Task { [weak self] in
            try? await Task.sleep(for: Self.toastDuration)
            guard !Task.isCancelled else { return }
            self?.dismissToast(toast.id)
        }
    }

    func dismissToast(_ id: UUID? = nil) {
        guard id == nil || toast?.id == id else { return }
        toastTimer?.cancel()
        toast = nil
    }

    /// The toast's Undo: the page comes back under the parent it had.
    func undoTrash() {
        guard let toast else { return }
        dismissToast(toast.id)
        Task {
            do { try await commands.restore(toast.pageID) } catch { report(error) }
        }
    }

    // MARK: Markdown

    func copyAsMarkdown(_ id: PageID) {
        Task {
            do {
                let text = try await store.pageMarkdown(pageID: id)
                PlatformPasteboard.setString(text)
            } catch {
                report(error)
            }
        }
    }

    #if os(macOS)
    /// Asks for a folder, has the core write the page there (its file, or a folder with its attachments) and shows the
    /// result in Finder.
    func exportMarkdown(_ id: PageID) {
        Task {
            let panel = NSOpenPanel()
            panel.canChooseDirectories = true
            panel.canChooseFiles = false
            panel.allowsMultipleSelection = false
            panel.canCreateDirectories = true
            panel.title = String(localized: "Export as Markdown")
            panel.message = String(localized: "Choose the folder to export “\(title(of: id))” to.")
            panel.prompt = String(localized: "Export")
            guard await panel.begin() == .OK, let folder = panel.url else { return }
            do {
                let written = try await store.exportMarkdown(pageID: id, to: folder)
                NSWorkspace.shared.activateFileViewerSelecting([written])
            } catch {
                report(error)
            }
        }
    }

    /// Prints the shown page to a PDF file in the light theme.
    func exportPDF(_ id: PageID) {
        guard navigation.selectedID == id, let host = tabs.selected.host, host.pageID == id else { return }
        let name = title(of: id)
        Task {
            do { try await PagePDFExport.run(host: host, title: name) } catch { report(error) }
        }
    }
    #endif

    // MARK: A page New page made

    func noteCreated(_ id: PageID) {
        createdPages.insert(id)
    }

    /// Whether New page made the page in this session and nothing has been left with it yet: the editor offers its templates
    /// while it is empty (`loadPage.fresh`).
    func isFresh(_ id: PageID) -> Bool {
        createdPages.contains(id)
    }

    /// A page's leave succeeded. A page New page made is trashed when nothing was ever put in it. The core is read now, after
    /// the leave: the tree for the kind and the children, the page and its file for the title, the frontmatter and the body.
    /// A file that no longer has the revision the core read, or a page a tab shows again, is kept.
    func pageLeft(_ id: PageID) {
        guard createdPages.contains(id) else { return }
        Task { await trashIfUnused(id) }
    }

    private func trashIfUnused(_ id: PageID) async {
        do {
            guard let root = store.vaultRoot else { return }
            let tree = PageTree(nodes: try await store.pageTree())
            guard let node = tree.node(id) else {
                createdPages.remove(id)
                return
            }
            let page = try await store.readPage(id: id)
            let url = root.appendingPathComponent(page.path)
            let data = try await Task.detached { try Data(contentsOf: url) }.value
            guard Self.revision(of: data) == page.revision, let text = String(data: data, encoding: .utf8) else { return }
            let facts = UnusedNewPage.Facts(
                kind: node.kind,
                parentKind: node.parentID.flatMap { tree.node($0)?.kind },
                childCount: tree.children(of: id).count,
                title: page.title,
                fileText: text
            )
            guard UnusedNewPage.shouldTrash(facts) else {
                createdPages.remove(id)
                return
            }
            let isLinked = try await !store.backlinks(of: id).isEmpty
            guard !tabs.tabs.contains(where: { $0.navigation.route == .page(id) }) else { return }
            createdPages.remove(id)
            if !isLinked { await trash(id, unusedAt: page.revision) }
        } catch {
            // the page stays: nothing was read that says it is unused
        }
    }

    /// SHA-256 of a file's bytes as 64 lowercase hex digits, the form of `PageContent.revision`.
    static func revision(of data: Data) -> Revision {
        SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
}
