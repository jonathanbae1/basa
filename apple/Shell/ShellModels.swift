import CoreGraphics
import Foundation
import Observation

// The observable view models of the read-side views. Each view
// of apple/Shell has exactly one model here, and every model reads the vault only through `VaultStore`, so
// a probe can drive a model without any UI and previews can inject `FakeVaultStore`.
//
// Every model has an async `reload()` (or an equivalent) that reads the store again. Refreshing on
// `VaultStore.changes()` is the integrator's job: it calls these methods when a batch arrives.

// MARK: - Navigation

/// What the detail column shows.
enum Route: Hashable, Sendable {
    case home
    case page(PageID)
    case graph
    case tasks
    case tags
    /// The Tags screen with one tag chosen, the tag named without the `#`. A `#tag` in a page, the probe's `tag:<name>`
    /// key and a stored tab open it; `tags` is the same screen with none chosen.
    case tag(String)
    case trash
    case calendar
    /// The changes agents made to pages, with what each changed.
    case inbox
    /// The template gallery: the vault's templates and the starters shipped with the app.
    case templates
    /// The files of the vault that are not pages: the attachments, with the pages that link each.
    case files
    /// An `.html` file of the vault shown by itself, filling the detail column; the vault-relative path. Reached from the
    /// Open button of an HTML file's frame in a page (spec/BRIDGE.md `openHtmlFile`).
    case htmlFile(String)

    var pageID: PageID? {
        if case .page(let id) = self { id } else { nil }
    }

    /// The tag the Tags screen has chosen; `nil` for `tags` and for every other route.
    var selectedTag: String? {
        if case .tag(let name) = self { name } else { nil }
    }

    /// What the tab and the window call the route; `nil` for a page, which has its own title. An HTML file is called by
    /// its file name.
    var title: String? {
        switch self {
        case .home: String(localized: "Home")
        case .page: nil
        case .graph: String(localized: "Graph")
        case .tasks: String(localized: "Tasks")
        case .tags: String(localized: "Tags")
        case .tag(let name): "#" + name
        case .trash: String(localized: "Trash")
        case .calendar: String(localized: "Calendar")
        case .inbox: String(localized: "Inbox")
        case .templates: String(localized: "Templates")
        case .files: String(localized: "Files")
        case .htmlFile(let path): HtmlFileLocation.name(of: path)
        }
    }

    /// The name of a screen in English, lowercase, which the accessibility identifiers of its buttons are built from: they
    /// do not change with the language the person reads the app in. Empty for a route that has no screen name.
    var identifierName: String {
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
        case .page, .tag, .htmlFile: ""
        }
    }

    /// Whether a two-finger sideways scroll belongs to the route's own content, so that it never starts Back or Forward: the
    /// graph pans with it and an HTML file scrolls its own page (`NavigationInputMonitor`).
    var ownsSidewaysScroll: Bool {
        switch self {
        case .graph, .htmlFile: true
        default: false
        }
    }

    /// The symbol a tab shows for a route without a page icon.
    var systemImage: String {
        switch self {
        case .home: "house"
        case .page: "doc.text"
        case .graph: "point.3.connected.trianglepath.dotted"
        case .tasks: "checkmark.square"
        case .tags, .tag: "number"
        case .trash: "trash"
        case .calendar: "calendar"
        case .inbox: "tray"
        case .templates: "doc.on.doc"
        case .files: "paperclip"
        case .htmlFile: "globe"
        }
    }
}

/// Where the reader was on a page when it was left: how far the editor's scroller is scrolled, and the selection as
/// positions of the editor's document. Back and Forward hand it to the editor with the page, so the page returns where
/// it was left (spec/BRIDGE.md, `flush` reply and `loadPage.restore`).
struct PageViewState: Equatable, Sendable {
    var scrollTop: Double
    var selection: ClosedRange<Int>?

    init(scrollTop: Double, selection: ClosedRange<Int>? = nil) {
        self.scrollTop = scrollTop
        self.selection = selection
    }

    /// The `view` of the editor's flush reply; `nil` when it is missing or malformed.
    init?(reply: Any?) {
        guard let dictionary = reply as? [String: Any], let scrollTop = (dictionary["scrollTop"] as? NSNumber)?.doubleValue,
              scrollTop.isFinite, scrollTop >= 0 else { return nil }
        self.scrollTop = scrollTop
        if let range = dictionary["selection"] as? [String: Any],
           let from = (range["from"] as? NSNumber)?.intValue, let to = (range["to"] as? NSNumber)?.intValue, from >= 0, to >= from {
            selection = from...to
        }
    }

    /// The `restore` of `loadPage`.
    var message: [String: Any] {
        var message: [String: Any] = ["scrollTop": scrollTop]
        if let selection { message["selection"] = ["from": selection.lowerBound, "to": selection.upperBound] }
        return message
    }
}

/// What the detail column shows, with the routes before and after it for Back and Forward. The sidebar,
/// the search results, the backlinks, the graph, Home and the commands all move it; the detail column, the sidebar's
/// highlight and the backlinks read it.
///
/// A page is left by the page view's own leave protocol when another page replaces it (`PageHost.show`), which reports
/// the switch done with `pageShown(_:)` or cancelled with `revert(to:)`. Until then the history keeps `settled`, the
/// state the detail column last showed: a page asked for while the switch is pending was never shown, so it does not enter
/// Back, and a cancelled switch returns to `settled` however many pages were asked for meanwhile. A route without a page
/// view (Home, the graph) removes the page view, so before it is shown `leavePage` leaves the open page, and a cancelled
/// leave keeps the page and the history as they were.
@MainActor @Observable
final class Navigation {
    private typealias State = (route: Route, back: [Route], forward: [Route])

    private(set) var route: Route {
        // where a gallery visit's page goes is for that visit: a tab that leaves the gallery forgets it, and a tab that is
        // only switched away from keeps it
        didSet {
            if route != .templates { templatesTarget = TemplatesTarget() }
            PageSwitchTrace.mark("route", page: route.key)
        }
    }
    /// Where the page the gallery's Use makes goes, as "From Template…" asked for it in this tab (`AppState.perform`).
    var templatesTarget = TemplatesTarget()
    /// The routes Back goes to, the most recent last.
    private(set) var backStack: [Route] = []
    /// The routes Forward goes to, the next one last.
    private(set) var forwardStack: [Route] = []

    /// Called with every page that is shown, for the recents.
    @ObservationIgnored var onSelect: ((PageID) -> Void)?
    /// Leaves the open page before a route without a page view replaces it; false keeps the page.
    @ObservationIgnored var leavePage: @MainActor () async -> Bool = { true }
    /// The route and history the detail column shows; differs from `route` while the page view switches pages.
    @ObservationIgnored private var settled: State
    /// Where each page was left, for the Back and Forward that return to it; the page left longest ago goes first when
    /// the table is full. A history keeps a page's route, so the place is kept per page and not per entry: a page that
    /// is in the history twice comes back where it was left last.
    @ObservationIgnored private var viewStates: [PageID: PageViewState] = [:]
    @ObservationIgnored private var viewStateOrder: [PageID] = []
    /// The page that a Back or Forward has just led to and whose view state its page view has not taken yet. Anything
    /// else that shows a page (a link, the sidebar, a new tab) opens it at its top.
    @ObservationIgnored private var arrival: PageID?
    static let viewStateLimit = 64

    init(route: Route = .home) {
        self.route = route
        settled = (route, [], [])
    }

    /// The page the detail column shows, `nil` on Home and the graph.
    var selectedID: PageID? { route.pageID }

    /// The page shown last: the open one, or the most recent page in the Back history (the graph centers on it).
    var lastPageID: PageID? { selectedID ?? backStack.last(where: { $0.pageID != nil })?.pageID }

    var canGoBack: Bool { !backStack.isEmpty }
    var canGoForward: Bool { !forwardStack.isEmpty }

    /// The routes Back and Forward lead to, whose images the slide of a swipe shows; the history `goBack` and
    /// `goForward` move from, which is the settled one while a page switch is pending.
    var backTarget: Route? { base.back.last }
    var forwardTarget: Route? { base.forward.last }

    /// Shows a page. Showing the route that is already shown does nothing.
    func select(_ id: PageID) {
        show(.page(id))
    }

    /// Shows a route and records the current one for Back; Forward is cleared.
    func show(_ target: Route) {
        guard target != route else { return }
        arrival = nil
        let from = base
        if target == from.route {
            restore(from)
            return
        }
        move(to: target, back: from.back + [from.route], forward: [])
    }

    func goBack() {
        let from = base
        guard let target = from.back.last else { return }
        arrival = target.pageID
        move(to: target, back: Array(from.back.dropLast()), forward: from.forward + [from.route])
    }

    func goForward() {
        let from = base
        guard let target = from.forward.last else { return }
        arrival = target.pageID
        move(to: target, back: from.back + [from.route], forward: Array(from.forward.dropLast()))
    }

    /// The page view left page `id`: where the reader was.
    func saveViewState(_ state: PageViewState, of id: PageID) {
        viewStateOrder.removeAll { $0 == id }
        viewStateOrder.append(id)
        viewStates[id] = state
        while viewStateOrder.count > Self.viewStateLimit { viewStates[viewStateOrder.removeFirst()] = nil }
    }

    /// What the page view opening page `id` restores: the place it was left at, once, when a Back or Forward led to it,
    /// otherwise nothing (the page opens at its top).
    func takeViewState(for id: PageID) -> PageViewState? {
        guard arrival == id else { return nil }
        arrival = nil
        return viewStates[id]
    }

    /// The page menu's Show in Graph (and ⇧⌘G): shows the graph, and from the graph returns to the page shown before it. Back is used
    /// when it leads to that page, so the history stays as if the person had pressed Back; otherwise the page shown last
    /// is opened, and without one, Home.
    func toggleGraph() {
        guard route == .graph else {
            show(.graph)
            return
        }
        if let previous = base.back.last, previous.pageID != nil {
            goBack()
        } else if let id = lastPageID {
            select(id)
        } else {
            show(.home)
        }
    }

    /// The page view finished leaving its page for page `id`.
    func pageShown(_ id: PageID) {
        if route == .page(id) { settled = current }
    }

    /// The page view could not leave page `id`: `id` is shown again with the history it had when it was shown.
    func revert(to id: PageID) {
        arrival = nil
        guard settled.route == .page(id) else {
            if route != .page(id) { route = .page(id) }
            return
        }
        restore(settled)
    }

    /// A vault was opened: Home, with no history.
    func reset() {
        arrival = nil
        viewStates = [:]
        viewStateOrder = []
        restore((.home, [], []))
    }

    /// Page `id` is gone from the vault: it leaves the history, and Home replaces it when it is shown. Its page view is
    /// not left first, since there is no file to save it to.
    func forget(_ id: PageID) {
        let gone = Route.page(id)
        viewStates[id] = nil
        viewStateOrder.removeAll { $0 == id }
        if arrival == id { arrival = nil }
        backStack = Self.collapsed(backStack.filter { $0 != gone })
        forwardStack = Self.collapsed(forwardStack.filter { $0 != gone })
        if route == gone { route = .home }
        // Back and Forward do not lead to the route that is shown
        if backStack.last == route { backStack.removeLast() }
        if forwardStack.last == route { forwardStack.removeLast() }
        settled = current
    }

    private func move(to target: Route, back: [Route], forward: [Route]) {
        let origin = route
        guard origin.pageID != nil, target.pageID == nil else {
            apply(target, back: back, forward: forward)
            return
        }
        Task {
            guard await leavePage(), route == origin else { return }
            apply(target, back: back, forward: forward)
        }
    }

    private func apply(_ target: Route, back: [Route], forward: [Route]) {
        route = target
        backStack = back
        forwardStack = forward
        // only a page view replacing its page with another one leaves it later (`pageShown`, `revert`)
        if settled.route.pageID == nil || target.pageID == nil { settled = current }
        if let id = target.pageID { onSelect?(id) }
    }

    private var current: State { (route, backStack, forwardStack) }

    /// The state a move starts from: the settled one while a page switch is pending, since the page asked for was not shown.
    private var base: State { route == settled.route ? current : settled }

    private func restore(_ state: State) {
        route = state.route
        backStack = state.back
        forwardStack = state.forward
        settled = state
    }

    /// Drops a route that repeats the one before it, which removing a page from the history can leave.
    private static func collapsed(_ routes: [Route]) -> [Route] {
        routes.enumerated().compactMap { index, route in index > 0 && routes[index - 1] == route ? nil : route }
    }
}

// MARK: - Sidebar

/// One visible row of the sidebar: a node, with whether it has children and whether they are shown.
struct SidebarRow: Identifiable, Hashable, Sendable {
    var node: PageNode
    var hasChildren: Bool
    var isExpanded: Bool

    var id: PageID { node.id }
}

/// The pages opened last in one vault, kept in UserDefaults under a key that holds the vault's root path. A store
/// without a root (the fake store) keeps nothing.
struct RecentPages {
    static let limit = 6

    let key: String?

    init(root: URL?) {
        key = root.map { "basa.recents." + VaultIdentity.key(of: $0) }
    }

    func load() -> [PageID] {
        guard let key else { return [] }
        DeferredDefaults.drain()
        return Array((UserDefaults.standard.stringArray(forKey: key) ?? []).prefix(Self.limit))
    }

    func save(_ ids: [PageID]) {
        guard let key else { return }
        DeferredDefaults.set(ids, forKey: key)
    }
}

/// When each recent page was opened last, per vault, in UserDefaults like the recents (UI state, never in a page). Home's
/// "Jump back in" shows it. A page opened before this was recorded has no time.
struct RecentOpenTimes {
    let key: String?

    init(root: URL?) {
        key = root.map { "basa.recentTimes." + VaultIdentity.key(of: $0) }
    }

    /// Seconds since 1970 by page.
    func load() -> [PageID: Double] {
        guard let key else { return [:] }
        DeferredDefaults.drain()
        return UserDefaults.standard.dictionary(forKey: key) as? [PageID: Double] ?? [:]
    }

    func save(_ times: [PageID: Double]) {
        guard let key else { return }
        DeferredDefaults.set(times, forKey: key)
    }
}

/// Which pages of one vault's sidebar tree are expanded, kept in UserDefaults under a key that holds the vault's root path,
/// so that a launch shows the tree as it was left. A store without a root (the fake store) keeps nothing.
struct SidebarExpansion {
    let key: String?

    init(root: URL?) {
        key = root.map { "basa.sidebar.expanded." + VaultIdentity.key(of: $0) }
    }

    /// The stored set, `nil` when this vault has none yet.
    func load() -> Set<PageID>? {
        guard let key else { return nil }
        DeferredDefaults.drain()
        return UserDefaults.standard.stringArray(forKey: key).map(Set.init)
    }

    func save(_ ids: Set<PageID>) {
        guard let key else { return }
        DeferredDefaults.set(ids.sorted(), forKey: key)
    }
}

@MainActor @Observable
final class SidebarModel {
    @ObservationIgnored let store: any VaultStore
    let tabs: Tabs
    /// The selected tab's navigation.
    var navigation: Navigation { tabs.navigation }

    private(set) var tree = PageTree(nodes: [])
    /// The visible rows, in the order of the tree, without the descendants of collapsed rows.
    private(set) var rows: [SidebarRow] = []
    private(set) var expanded: Set<PageID> = []
    /// Ancestors opened only to reveal the current selection, never saved as the user's preference.
    @ObservationIgnored private var transientExpansion: Set<PageID> = []
    private(set) var isLoading = false
    private(set) var errorMessage: String?
    /// Whether a database's rows are listed under it (Settings → Appearance, `AppSettings.showDatabaseRowsKey`). Off by
    /// default, as in Notion: a row is a page file in the database's folder, and the database's views show it.
    var showDatabaseRows = AppSettings.showDatabaseRows {
        didSet { if showDatabaseRows != oldValue { rebuildRows() } }
    }

    /// Called by the Today button; the shell sets it to the daily note action.
    @ObservationIgnored var onToday: (() -> Void)?

    /// Counts the requests to bring the selected row into view; the sidebar scrolls when it changes.
    private(set) var revealSerial = 0
    @ObservationIgnored private var seen: Set<PageID> = []
    @ObservationIgnored private var loadGeneration = 0

    /// The titles being typed in open editors, by page. Shown instead of the tree's title until the tree catches up.
    private(set) var titleDrafts: [PageID: String] = [:]
    /// The ids of the pages opened last, most recent first; they may name pages that no longer exist until the next read.
    private(set) var recentIDs: [PageID]
    @ObservationIgnored private let recentStore: RecentPages
    @ObservationIgnored private let recentTimeStore: RecentOpenTimes
    /// When each page of the recents was opened last, as far as it was recorded.
    private(set) var recentOpened: [PageID: Date]
    @ObservationIgnored private let expansionStore: SidebarExpansion
    /// The expansion stored for this vault, applied once, to the first tree read.
    @ObservationIgnored private var storedExpansion: Set<PageID>?

    init(store: any VaultStore, tabs: Tabs, expansionStore: SidebarExpansion? = nil) {
        self.store = store
        self.tabs = tabs
        recentStore = RecentPages(root: store.vaultRoot)
        recentIDs = recentStore.load()
        recentTimeStore = RecentOpenTimes(root: store.vaultRoot)
        recentOpened = recentTimeStore.load().mapValues { Date(timeIntervalSince1970: $0) }
        self.expansionStore = expansionStore ?? SidebarExpansion(root: store.vaultRoot)
        storedExpansion = self.expansionStore.load()
    }

    /// Reads `pageTree()`. The tree starts as the person left it in this vault (`SidebarExpansion`), else collapsed;
    /// pages that appear later stay collapsed, and only the ancestors of the open page are expanded to show it.
    func reload() async {
        loadGeneration += 1
        let generation = loadGeneration
        isLoading = true
        defer { if generation == loadGeneration { isLoading = false } }
        do {
            let nodes = try await store.pageTree()
            guard generation == loadGeneration else { return }
            apply(nodes)
            errorMessage = nil
        } catch {
            guard generation == loadGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    /// Opens a page the person picked in the sidebar: in a new tab while ⌘ is held (`Tabs.open`).
    func select(_ id: PageID) {
        tabs.open(id)
    }

    func toggle(_ id: PageID) {
        if transientExpansion.remove(id) != nil {
            // Taking ownership of an automatically opened branch keeps it open.
        } else if expanded.contains(id) {
            expanded.remove(id)
        } else {
            expanded.insert(id)
        }
        expansionStore.save(expanded.subtracting(transientExpansion))
        rebuildRows()
    }

    func expandAll() {
        transientExpansion.removeAll()
        expanded = Set(tree.nodes.filter { !tree.children(of: $0.id).isEmpty }.map(\.id))
        expansionStore.save(expanded)
        rebuildRows()
    }

    func collapseAll() {
        transientExpansion.removeAll()
        expanded = []
        expansionStore.save(expanded)
        rebuildRows()
    }

    func today() {
        onToday?()
    }

    private func apply(_ nodes: [PageNode]) {
        let newTree = PageTree(nodes: nodes)
        let ids = Set(nodes.map(\.id))
        let fresh = ids.subtracting(seen)
        if let stored = storedExpansion {
            expanded = stored
            storedExpansion = nil
        }
        expanded.formIntersection(ids)
        transientExpansion.formIntersection(ids)
        seen = ids
        tree = newTree
        // A draft ends when the tree reports the title it shows (the rename arrived), when its page is gone, or when
        // its page is no longer open: only the open page's title field sends drafts, and it committed when it closed.
        titleDrafts = titleDrafts.filter { id, draft in
            id == navigation.selectedID && newTree.node(id).map { $0.title != draft } ?? false
        }
        // The page that is open stays in the list even when this tree read is older than its creation.
        let kept = recentIDs.filter { ids.contains($0) || $0 == navigation.selectedID }
        if kept != recentIDs {
            recentIDs = kept
            recentStore.save(kept)
        }
        // A page selected before its row existed (Today, a new page) is brought into view once the row appears.
        if let selected = navigation.selectedID, fresh.contains(selected) { followSelection(selected) }
        rebuildRows()
        if let selected = navigation.selectedID, fresh.contains(selected) { revealSerial += 1 }
    }

    // MARK: Title drafts

    /// Shows `title` as the title of the page until the tree reports it or a newer draft replaces it. The editor
    /// sends every keystroke of the title field here; the rename itself is a separate command.
    func setTitleDraft(_ title: String, for id: PageID) {
        if tree.node(id)?.title == title {
            titleDrafts[id] = nil
        } else {
            titleDrafts[id] = title
        }
    }

    /// The title the sidebar and the window show for a page: the draft while there is one.
    func displayTitle(of node: PageNode) -> String {
        guard let draft = titleDrafts[node.id] else { return node.title }
        return draft.isEmpty ? String(localized: "Untitled") : draft
    }

    /// The displayed title of a page of the tree, `nil` when the tree does not hold it.
    func displayTitle(of id: PageID) -> String? {
        tree.node(id).map(displayTitle(of:))
    }

    // MARK: Recents

    /// The recently opened pages that still exist, most recent first.
    var recentPages: [PageNode] { recentIDs.compactMap { tree.node($0) } }

    /// Puts a page that was opened at the front of the recents.
    func recordOpened(_ id: PageID, at date: Date = Date()) {
        guard recentIDs.first != id else {
            // the page is already first; a later visit still moves its time
            if recentOpened[id].map({ date.timeIntervalSince($0) >= 60 }) ?? true { stampOpened(id, at: date) }
            return
        }
        recentIDs = Array(([id] + recentIDs.filter { $0 != id }).prefix(RecentPages.limit))
        recentStore.save(recentIDs)
        stampOpened(id, at: date)
    }

    /// Records when `id` was opened and forgets the times of pages that left the recents.
    private func stampOpened(_ id: PageID, at date: Date) {
        recentOpened[id] = date
        recentOpened = recentOpened.filter { recentIDs.contains($0.key) }
        recentTimeStore.save(recentOpened.mapValues(\.timeIntervalSince1970))
    }

    /// Keeps transient expansions only while they are needed to show the selected page.
    func followSelection(_ id: PageID?) {
        var ancestors: Set<PageID> = []
        var visited: Set<PageID> = id.map { [$0] } ?? []
        var parent = id.flatMap { tree.node($0)?.parentID }
        while let current = parent, visited.insert(current).inserted {
            ancestors.insert(current)
            parent = tree.node(current)?.parentID
        }
        let previous = expanded
        let noLongerNeeded = transientExpansion.subtracting(ancestors)
        expanded.subtract(noLongerNeeded)
        transientExpansion.subtract(noLongerNeeded)
        let newlyExpanded = ancestors.subtracting(expanded)
        transientExpansion.formUnion(newlyExpanded)
        expanded.formUnion(newlyExpanded)
        if expanded != previous { rebuildRows() }
    }

    /// Expands the ancestors of `id` temporarily and asks the view to scroll its row into view.
    func reveal(_ id: PageID) {
        followSelection(id)
        revealSerial += 1
    }

    private func rebuildRows() {
        var out: [SidebarRow] = []
        var visited: Set<PageID> = []
        // A node whose parent is missing from the list is shown at the top level instead of vanishing.
        let roots = tree.nodes.filter { node in
            guard let parent = node.parentID else { return true }
            return tree.node(parent) == nil
        }
        func walk(_ node: PageNode) {
            guard visited.insert(node.id).inserted else { return }
            let children = node.kind == .database && !showDatabaseRows ? [] : tree.children(of: node.id)
            let isExpanded = expanded.contains(node.id)
            out.append(SidebarRow(node: node, hasChildren: !children.isEmpty, isExpanded: isExpanded))
            if isExpanded { children.forEach(walk) }
        }
        roots.forEach(walk)
        rows = out
    }

    /// The row the sidebar shows for a page: the page's own, or its nearest shown ancestor (a hidden database row
    /// scrolls to its database).
    func shownRowID(for id: PageID) -> PageID? {
        var current: PageID? = id
        var visited: Set<PageID> = []
        while let page = current, visited.insert(page).inserted {
            if rows.contains(where: { $0.id == page }) { return page }
            current = tree.node(page)?.parentID
        }
        return nil
    }
}

// MARK: - Search

@MainActor @Observable
final class SearchModel {
    @ObservationIgnored private let store: any VaultStore
    let tabs: Tabs
    var navigation: Navigation { tabs.navigation }
    /// The most results one search asks the store for.
    let limit: Int
    /// How long the query has to stay unchanged before the store is asked.
    let debounce: Duration

    private(set) var query = ""
    /// The results for `lastSearched`, in the order the store returned them.
    private(set) var results: [SearchHit] = []
    /// The query `results` belong to, or `nil` when no search has completed for the current state.
    private(set) var lastSearched: String?
    private(set) var isSearching = false
    private(set) var errorMessage: String?

    @ObservationIgnored private var pending: Task<Void, Never>?

    init(store: any VaultStore, tabs: Tabs, limit: Int = 50, debounce: Duration = .milliseconds(200)) {
        self.store = store
        self.tabs = tabs
        self.limit = limit
        self.debounce = debounce
    }

    /// True when there is a completed, non-empty search without results.
    var hasNoResults: Bool {
        lastSearched != nil && results.isEmpty && !isSearching && errorMessage == nil
    }

    /// Sets the query. An empty or whitespace-only query clears the results at once; any other query is
    /// searched after `debounce`, and a newer query cancels an older one that has not finished.
    func setQuery(_ newQuery: String) {
        query = newQuery
        pending?.cancel()
        guard !newQuery.allSatisfy(\.isWhitespace) else {
            pending = nil
            results = []
            lastSearched = nil
            isSearching = false
            errorMessage = nil
            return
        }
        isSearching = true
        let debounce = debounce
        pending = Task { [weak self] in
            do { try await Task.sleep(for: debounce) } catch { return }
            await self?.run(newQuery)
        }
    }

    /// Waits until the search for the current query has finished. For probes and tests.
    func settle() async {
        await pending?.value
    }

    func open(_ hit: SearchHit) {
        tabs.open(hit.pageID)
    }

    private func run(_ searched: String) async {
        do {
            let hits = try await store.search(searched, limit: limit)
            guard !Task.isCancelled, searched == query else { return }
            results = hits
            lastSearched = searched
            errorMessage = nil
        } catch {
            guard !Task.isCancelled, searched == query else { return }
            results = []
            lastSearched = nil
            errorMessage = error.localizedDescription
        }
        isSearching = false
    }
}

// MARK: - Backlinks

@MainActor @Observable
final class BacklinksModel {
    @ObservationIgnored private let store: any VaultStore
    let tabs: Tabs
    var navigation: Navigation { tabs.navigation }

    /// The page the panel shows backlinks for.
    private(set) var pageID: PageID?
    /// In the order the store returned them.
    private(set) var backlinks: [Backlink] = []
    private(set) var isLoading = false
    private(set) var errorMessage: String?

    @ObservationIgnored private var loadGeneration = 0

    init(store: any VaultStore, tabs: Tabs) {
        self.store = store
        self.tabs = tabs
    }

    /// Shows the backlinks of `id`; `nil` empties the panel.
    func show(_ id: PageID?) async {
        pageID = id
        await reload()
    }

    /// Shows the backlinks of the page the detail column shows; none on Home and the graph.
    func showSelected() async {
        await show(navigation.selectedID)
    }

    func reload() async {
        loadGeneration += 1
        let generation = loadGeneration
        guard let id = pageID else {
            backlinks = []
            errorMessage = nil
            isLoading = false
            return
        }
        isLoading = true
        defer { if generation == loadGeneration { isLoading = false } }
        do {
            let found = try await store.backlinks(of: id)
            guard generation == loadGeneration else { return }
            backlinks = found
            errorMessage = nil
        } catch {
            guard generation == loadGeneration else { return }
            backlinks = []
            errorMessage = error.localizedDescription
        }
    }

    func open(_ backlink: Backlink) {
        tabs.open(backlink.sourceID)
    }
}

// MARK: - Graph

/// What the graph's `Canvas` draw closure actually drew in its latest pass. The closure counts a node
/// when it fills the node's circle and a link when it strokes the link's line, so the numbers can differ
/// from the core's counts if the view skips something; the probe compares them.
///
/// `record` may be called from the draw closure on any thread; it publishes the numbers on the main actor,
/// so reads see them after the main run loop has turned once. `drawPasses` increases on every pass, which
/// lets a probe tell that a pass happened after its action.
@MainActor @Observable
final class GraphDrawStats {
    private(set) var nodesDrawn = 0
    private(set) var linksDrawn = 0
    private(set) var drawPasses = 0

    init() {}

    nonisolated func record(nodes: Int, links: Int) {
        Task { @MainActor in self.apply(nodes: nodes, links: links) }
    }

    func reset() {
        nodesDrawn = 0
        linksDrawn = 0
        drawPasses = 0
    }

    private func apply(nodes: Int, links: Int) {
        if nodesDrawn != nodes { nodesDrawn = nodes }
        if linksDrawn != links { linksDrawn = links }
        drawPasses += 1
    }
}

@MainActor @Observable
final class GraphModel {
    static let minScale: CGFloat = 0.1
    static let maxScale: CGFloat = 20
    /// The UserDefaults key of the orphans toggle.
    static let orphansKey = "basa.graph.orphans"

    /// The options the graph opens with: the core's defaults, with orphans off until the person turns them on.
    static var savedOptions: GraphOptions {
        var options = GraphOptions.defaults
        options.orphans = UserDefaults.standard.bool(forKey: orphansKey)
        return options
    }

    @ObservationIgnored private let store: any VaultStore
    let tabs: Tabs
    var navigation: Navigation { tabs.navigation }
    let stats: GraphDrawStats

    private(set) var options: GraphOptions
    /// Whether the graph shows only the page shown last (`Navigation.lastPageID`) and the pages linked to it.
    private(set) var isLocal = false
    /// The graph exactly as the core returned it, with the core's counts `nodeCount` and `linkCount`.
    private(set) var snapshot = GraphSnapshot(nodes: [], links: [])
    /// The colour group of each page node, by node id (`colorGroups(for:tree:)`); tag nodes have none.
    private(set) var colorGroups: [String: String] = [:]
    /// The largest absolute x and y of the node positions, in layout units.
    private(set) var extent = CGSize.zero
    private(set) var isLoading = false
    private(set) var errorMessage: String?
    /// User zoom on top of the scale that fits the whole layout into the view.
    private(set) var scale: CGFloat = 1
    /// User pan, in points.
    private(set) var offset = CGSize.zero

    @ObservationIgnored private var loadGeneration = 0

    init(store: any VaultStore, tabs: Tabs, options: GraphOptions = .defaults, stats: GraphDrawStats? = nil) {
        self.store = store
        self.tabs = tabs
        self.options = options
        self.stats = stats ?? GraphDrawStats()
    }

    var showOrphans: Bool { options.orphans }

    /// The page the local graph centers on, `nil` when it is off or no page was shown yet.
    var focus: PageID? { isLocal ? navigation.lastPageID : nil }

    func reload() async {
        loadGeneration += 1
        let generation = loadGeneration
        isLoading = true
        defer { if generation == loadGeneration { isLoading = false } }
        var asked = options
        asked.focus = focus
        do {
            let loaded = try await store.graph(options: asked)
            let tree = PageTree(nodes: try await store.pageTree())
            guard generation == loadGeneration else { return }
            snapshot = loaded
            colorGroups = Self.colorGroups(for: loaded.nodes, tree: tree)
            extent = Self.extent(of: loaded.nodes)
            errorMessage = nil
        } catch {
            guard generation == loadGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    /// Turns the local graph on or off and reads the graph again.
    func setLocal(_ local: Bool) async {
        isLocal = local
        resetViewport()
        await reload()
    }

    /// Turns the orphans option on or off and reads the graph again.
    func setOrphans(_ show: Bool) async {
        options.orphans = show
        await reload()
    }

    func zoom(by factor: CGFloat) {
        scale = min(Self.maxScale, max(Self.minScale, scale * factor))
    }

    func pan(by delta: CGSize) {
        offset = CGSize(width: offset.width + delta.width, height: offset.height + delta.height)
    }

    func resetViewport() {
        scale = 1
        offset = .zero
    }

    /// Selects the page of a node. Tag nodes have no page and select nothing.
    func select(node: GraphNode) {
        guard let pageID = node.pageID else { return }
        tabs.open(pageID)
    }

    private static func extent(of nodes: [GraphNode]) -> CGSize {
        var x = 0.0, y = 0.0
        for node in nodes where node.x.isFinite && node.y.isFinite {
            x = max(x, abs(node.x))
            y = max(y, abs(node.y))
        }
        return CGSize(width: x, height: y)
    }

    /// Colours pages by the shallowest level of the tree at which no group holds more than 60% of them. The
    /// core groups by top-level page (`GraphNode.group`), which gives one colour to most of a vault whose pages sit under
    /// one top-level page (a Notion import); there the groups are its children, and so on down. A page above that level
    /// is its own group.
    static func colorGroups(for nodes: [GraphNode], tree: PageTree) -> [String: String] {
        var chains: [String: [PageID]] = [:]
        for node in nodes {
            guard let pageID = node.pageID else { continue }
            var chain = [pageID]
            var seen: Set<PageID> = [pageID]
            var parent = tree.node(pageID)?.parentID
            while let current = parent, seen.insert(current).inserted {
                chain.insert(current, at: 0)
                parent = tree.node(current)?.parentID
            }
            chains[node.id] = chain
        }
        let deepest = chains.values.map(\.count).max() ?? 0
        var level = 0
        while level + 1 < deepest {
            var counts: [PageID: Int] = [:]
            for chain in chains.values { counts[chain[min(level, chain.count - 1)], default: 0] += 1 }
            guard let largest = counts.values.max(), Double(largest) > Double(chains.count) * 0.6 else { break }
            level += 1
        }
        return chains.mapValues { $0[min(level, $0.count - 1)] }
    }
}

// MARK: - Open vault

@MainActor @Observable
final class OpenVaultModel {
    /// Opens the vault at a folder path. The integrator supplies it (over the FFI); it throws a
    /// `VaultStoreError` or any other error whose description is shown to the person.
    typealias Opener = @MainActor (String) async throws -> any VaultStore

    @ObservationIgnored private let picker: any VaultFolderPicking
    @ObservationIgnored private let opener: Opener
    @ObservationIgnored private let recentVaults: RecentVaultsStore

    /// The store of the vault that is open, or `nil`.
    private(set) var store: (any VaultStore)?
    private(set) var currentPath: String?
    /// The vaults that opened successfully, newest first, read from UserDefaults.
    private(set) var recentPaths: [String]
    private(set) var isOpening = false
    private(set) var errorMessage: String?

    /// The last vault that opened successfully.
    var lastPath: String? { recentPaths.first }

    init(picker: any VaultFolderPicking, opener: @escaping Opener, recentVaults: RecentVaultsStore = RecentVaultsStore()) {
        self.picker = picker
        self.opener = opener
        self.recentVaults = recentVaults
        recentPaths = recentVaults.paths
    }

    /// Asks the picker for a folder and opens it. Returns false when the person cancelled or opening failed.
    @discardableResult
    func chooseAndOpen() async -> Bool {
        guard let url = await picker.pickFolder() else { return false }
        return await open(path: url.path)
    }

    /// Asks the picker where a new vault goes and what its folder is called; `nil` when the person cancelled.
    func pickNewVault() async -> URL? { await picker.pickNewVaultFolder() }

    /// Makes the vault folder at `url`, a new folder or an empty one (`NewVaultFolder`), and opens it: it becomes the open vault
    /// and the newest recent one. A folder this made is taken away again when the vault does not open, but only while it is
    /// still empty: anything written into it during the open (by another app, a sync, or the open itself) is never deleted.
    @discardableResult
    func create(at url: URL) async -> Bool {
        let made: Bool
        do {
            made = try NewVaultFolder.prepare(url)
        } catch {
            errorMessage = error.localizedDescription
            return false
        }
        guard await open(path: url.path) else {
            if made { rmdir(url.path) }
            return false
        }
        return true
    }

    /// Takes `path` out of the recent vaults (Remove from Recent). The folder and its pages stay as they are.
    func forget(path: String) {
        recentVaults.forget(path)
        recentPaths = recentVaults.paths
    }

    /// Reads the recent vaults again without those whose folder is gone, and forgets them.
    func refreshRecents() {
        recentVaults.prune()
        recentPaths = recentVaults.paths
    }

    /// Opens the remembered vault again. Returns false when there is none or opening failed.
    @discardableResult
    func reopenLast() async -> Bool {
        guard let path = lastPath else { return false }
        return await open(path: path)
    }

    /// Opens the vault at `path`. The path is remembered only after the vault opened; a remembered path whose folder is
    /// gone is forgotten.
    @discardableResult
    func open(path: String) async -> Bool {
        isOpening = true
        defer { isOpening = false }
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory), isDirectory.boolValue else {
            errorMessage = VaultStoreError.notADirectory(path: path).localizedDescription
            recentVaults.forget(path)
            recentPaths = recentVaults.paths
            return false
        }
        do {
            let opened = try await opener(path)
            store = opened
            currentPath = path
            errorMessage = nil
            recentVaults.remember(path)
            recentPaths = recentVaults.paths
            return true
        } catch {
            errorMessage = error.localizedDescription
            return false
        }
    }

    func close() {
        store = nil
        currentPath = nil
    }
}
