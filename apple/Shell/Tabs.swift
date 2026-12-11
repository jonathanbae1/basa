import Foundation
import Observation

// The tabs of the window. Each tab has its own `Navigation` (route and Back/Forward history);
// the detail column shows the selected tab's route. A page tab keeps its editor (a `PageView` with its own web view)
// while it is one of the `loadedLimit` tabs used last (one web view peaks near 188 MB); an older one
// is unloaded, and its page is left first (flush and command drain, as for a page switch). A refused leave keeps it
// loaded, over the limit, so no edit is lost. A tab that goes from its page to a route without one (Home, Tasks) keeps its
// editor, hidden, so its next page opens in the same web view (`PageView.shown`). Closing a tab leaves its page the same
// way. The routes of the tabs and the selected tab are kept per vault in UserDefaults and opened again with the vault;
// their histories are not.

extension Route {
    /// `home`, `graph`, `tasks`, `tags`, `trash`, `calendar`, `inbox`, `templates`, `files`, `tag:<name>`, `page:<id>` or `htmlfile:<path>`: the form the tabs are stored in
    /// and the probes report.
    var key: String {
        switch self {
        case .home: "home"
        case .graph: "graph"
        case .tasks: "tasks"
        case .tags: "tags"
        case .trash: "trash"
        case .calendar: "calendar"
        case .inbox: "inbox"
        case .templates: "templates"
        case .files: "files"
        case .htmlFile(let path): "htmlfile:" + path
        case .tag(let name): "tag:" + name
        case .page(let id): "page:" + id
        }
    }

    init?(key: String) {
        switch key {
        case "home": self = .home
        case "graph": self = .graph
        case "tasks": self = .tasks
        case "tags": self = .tags
        case "trash": self = .trash
        case "calendar": self = .calendar
        case "inbox": self = .inbox
        case "templates": self = .templates
        case "files": self = .files
        default:
            if key.hasPrefix("page:"), key.count > 5 {
                self = .page(String(key.dropFirst(5)))
            } else if key.hasPrefix("tag:"), key.count > 4 {
                self = .tag(String(key.dropFirst(4)))
            } else if key.hasPrefix("htmlfile:"), HtmlFileLocation.isOpenable(String(key.dropFirst(9))) {
                // a stored path that could not be opened now is dropped with the tab, not shown as an error page
                self = .htmlFile(String(key.dropFirst(9)))
            } else {
                return nil
            }
        }
    }
}

/// One tab: its navigation, and the page view host while its page editor is loaded.
@MainActor @Observable
final class BrowserTab: Identifiable {
    let id = UUID()
    let navigation: Navigation
    /// Set by the tab's page view when it appears; weak, since the view owns it. Not observed itself; a view that reads
    /// it reads `hostGeneration` too (the tab strip's save state).
    @ObservationIgnored weak var host: PageHost? { didSet { hostGeneration += 1 } }
    /// Changes whenever `host` is set.
    private(set) var hostGeneration = 0

    init(route: Route) {
        navigation = Navigation(route: route)
    }

    /// Leaves the tab's page (flush, then command drain) if its editor is loaded; false when the page has to stay.
    func leavePage() async -> Bool {
        guard let coordinator = host?.coordinator else { return true }
        return await coordinator.leave(.pageSwitch).allowsLeaving
    }
}

@MainActor @Observable
final class Tabs {
    /// How many page tabs keep their editor loaded.
    static let loadedLimit = 3
    static let closedLimit = 20

    private(set) var tabs: [BrowserTab]
    private(set) var selectedID: UUID
    /// The tabs whose editor is loaded, the one used last first: page tabs, and tabs that showed a page and went on to a
    /// route without one, whose editor waits for their next page.
    private(set) var loaded: [UUID] = []
    /// The routes of closed tabs, the last closed last, for Reopen Closed Tab.
    private(set) var closedRoutes: [Route] = []
    /// How many times each tab's editor was unloaded. The page view's identity includes it (`editorID(of:)`), so an
    /// unloaded editor, whose edit flow the leave closed, is always torn down and a new one made, even when the tab was
    /// chosen again while its page was being left and so never left the window.
    private(set) var editorGenerations: [UUID: Int] = [:]

    /// Called with every page a tab shows, for the recents.
    @ObservationIgnored private let onPageShown: (PageID) -> Void
    /// Leaves a tab's page; `BrowserTab.leavePage` except in tests.
    @ObservationIgnored private let leave: (BrowserTab) async -> Bool
    /// Closes the window, when the last tab is closed.
    @ObservationIgnored var closeWindow: () -> Void = { PlatformWindow.closeKey() }
    @ObservationIgnored private let storeKey: String?
    /// The page each tab was restored with, until `forgetMissing` has checked them.
    @ObservationIgnored private var restoredPages: [UUID: PageID] = [:]

    /// `restore: false` starts with one Home tab and does not read the stored tabs (the launch setting "Open with Home");
    /// the tabs are still saved from then on.
    init(
        root: URL? = nil,
        onPageShown: @escaping (PageID) -> Void = { _ in },
        leave: @escaping (BrowserTab) async -> Bool = { await $0.leavePage() },
        restore: Bool = true
    ) {
        self.onPageShown = onPageShown
        self.leave = leave
        storeKey = root.map { "basa.tabs." + VaultIdentity.key(of: $0) }
        DeferredDefaults.drain()
        let stored = restore ? storeKey.flatMap { UserDefaults.standard.dictionary(forKey: $0) } : nil
        var routes = (stored?["routes"] as? [String] ?? []).compactMap(Route.init(key:))
        var selected = stored?["selected"] as? Int ?? 0
        #if os(iOS)
        // the iPhone has no tab strip and shows the selected tab only, so that tab alone is restored (the stack of pages
        // the iPhone kept before it had the sidebar comes back as its top page, not as tabs nothing can reach)
        routes = routes.indices.contains(selected) ? [routes[selected]] : Array(routes.prefix(1))
        selected = 0
        #endif
        let first = (routes.isEmpty ? [Route.home] : routes).map(BrowserTab.init(route:))
        tabs = first
        let index = min(max(selected, 0), first.count - 1)
        selectedID = first[index].id
        first.forEach(wire)
        for tab in first { if let id = tab.navigation.selectedID { restoredPages[tab.id] = id } }
        if first[index].navigation.selectedID != nil { loaded = [first[index].id] }
    }

    var selected: BrowserTab { tabs.first { $0.id == selectedID } ?? tabs[0] }

    /// The selected tab's navigation: what the detail column, the sidebar and the commands move.
    var navigation: Navigation { selected.navigation }

    var selectedIndex: Int { tabs.firstIndex { $0.id == selectedID } ?? 0 }

    /// The tabs whose page view exists, in tab order: the loaded ones and the selected one (which a route change may have
    /// made a page tab before `routesChanged` ran).
    var loadedPageTabs: [BrowserTab] {
        tabs.filter { ($0.id == selectedID && $0.navigation.selectedID != nil) || loaded.contains($0.id) }
    }

    // MARK: Opening

    /// Opens page `id` from a click: in a new tab while ⌘ is held, otherwise in the selected tab.
    func open(_ id: PageID) {
        if PlatformInput.commandHeld {
            newTab(.page(id))
        } else {
            navigation.select(id)
            noteShown(selected)
        }
    }

    /// Opens a route from a click: in a new tab while ⌘ is held, otherwise in the selected tab. A page goes through
    /// `open(_:)`, which also keeps its editor loaded.
    func open(route: Route) {
        if let id = route.pageID {
            open(id)
        } else if PlatformInput.commandHeld {
            newTab(route)
        } else {
            navigation.show(route)
        }
    }

    /// A new tab with `route` after the selected one, selected.
    func newTab(_ route: Route = .home) {
        let tab = BrowserTab(route: route)
        wire(tab)
        tabs.insert(tab, at: selectedIndex + 1)
        select(tab.id)
        if let id = route.pageID { onPageShown(id) }
        save()
    }

    func select(_ id: UUID) {
        guard tabs.contains(where: { $0.id == id }) else { return }
        selectedID = id
        PageSwitchTrace.mark("tab", page: selected.navigation.route.key)
        noteShown(selected)
        save()
    }

    func select(index: Int) {
        guard tabs.indices.contains(index) else { return }
        select(tabs[index].id)
    }

    /// ⌘9 is the last tab, as in browsers.
    func selectNumber(_ number: Int) {
        select(index: number == 9 ? tabs.count - 1 : number - 1)
    }

    func selectNext() { select(index: (selectedIndex + 1) % tabs.count) }
    func selectPrevious() { select(index: (selectedIndex - 1 + tabs.count) % tabs.count) }

    // MARK: Closing

    /// Closes a tab after leaving its page; a page that cannot be left keeps the tab. The last tab closes the window.
    func close(_ id: UUID) async {
        guard let tab = tabs.first(where: { $0.id == id }) else { return }
        guard tabs.count > 1 else {
            closeWindow()
            return
        }
        guard await leave(tab) else { return }
        guard let index = tabs.firstIndex(where: { $0.id == id }) else { return }
        closedRoutes.append(tab.navigation.route)
        if closedRoutes.count > Self.closedLimit { closedRoutes.removeFirst() }
        tabs.remove(at: index)
        loaded.removeAll { $0 == id }
        if selectedID == id { select(tabs[min(index, tabs.count - 1)].id) }
        save()
    }

    func closeSelected() async { await close(selectedID) }

    func reopenClosed() {
        guard let route = closedRoutes.popLast() else { return }
        newTab(route)
    }

    var canReopen: Bool { !closedRoutes.isEmpty }

    // MARK: Vault changes

    /// A page is gone from the vault: it leaves every tab's history.
    func forget(_ id: PageID) {
        tabs.forEach { $0.navigation.forget(id) }
        save()
    }

    /// The tabs restored with the vault may name pages that are gone; they are forgotten once the tree is read. Only a tab
    /// that still shows the page it was restored with is checked: the tree was read some time ago, and a page made since
    /// (New page, Today) is not in it. Runs once; the restored pages are not remembered afterwards.
    func forgetMissing(keeping ids: Set<PageID>) {
        let restored = restoredPages
        restoredPages = [:]
        for tab in tabs {
            if let id = tab.navigation.selectedID, restored[tab.id] == id, !ids.contains(id) { tab.navigation.forget(id) }
        }
        save()
    }

    /// The tabs' routes changed (a tab's navigation moved); keeps the stored tabs and the loaded editors current. A tab
    /// that left its page for a route without one stays loaded.
    func routesChanged() {
        noteShown(selected)
        save()
    }

    // MARK: Loading

    /// The selected tab, if it shows a page, becomes the most recent loaded one; the oldest past the limit is unloaded
    /// after its page is left.
    private func noteShown(_ tab: BrowserTab) {
        guard tab.navigation.selectedID != nil else { return }
        loaded.removeAll { $0 == tab.id }
        loaded.insert(tab.id, at: 0)
        unloadOverLimit()
    }

    private func unloadOverLimit() {
        guard loaded.count > Self.loadedLimit else { return }
        for id in loaded.dropFirst(Self.loadedLimit) {
            guard let tab = tabs.first(where: { $0.id == id }) else { continue }
            Task {
                guard await leave(tab) else { return }
                // the leave closed the page's edit flow: the page view goes, and a tab chosen again meanwhile gets a
                // new one (a new identity), which opens its page afresh
                loaded.removeAll { $0 == id }
                editorGenerations[id, default: 0] += 1
                if selectedID == id { noteShown(tab) }
            }
        }
    }

    /// The identity of a tab's page view: the tab and how many times its editor was unloaded.
    func editorID(of tab: BrowserTab) -> String {
        "\(tab.id.uuidString)#\(editorGenerations[tab.id] ?? 0)"
    }

    private func wire(_ tab: BrowserTab) {
        let onPageShown = onPageShown
        tab.navigation.onSelect = onPageShown
        tab.navigation.leavePage = { [weak tab, weak self] in
            guard let tab, let self else { return true }
            return await self.leave(tab)
        }
    }

    private func save() {
        guard let storeKey else { return }
        DeferredDefaults.set(["routes": tabs.map(\.navigation.route.key), "selected": selectedIndex], forKey: storeKey)
    }
}
