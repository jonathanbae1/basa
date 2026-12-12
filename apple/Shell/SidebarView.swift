import SwiftUI

// New in Basa: the sidebar after Notion, top to bottom. `SidebarHeader` is the vault
// row: the vault switcher on the left, Search (it opens the ⌘P palette) and the New page menu (Blank Page, Today's Note,
// New Database, the first vault templates, All Templates…) as icons on the right. `SidebarView` is the part between the
// header and the footer: one row of four destination icons (Home, Tasks with its open count beside the icon, Inbox with
// a dot while something is unread, Calendar), the Favorites while there are any (drag to reorder), and the Pages section,
// which takes the rest of the height: its header has a Sort menu (manual order or title A–Z, kept per vault in
// UserDefaults, never in a page) and + (a new top-level page), and only the page tree under it scrolls. `SidebarFooter`
// is the bottom row: Settings, a divider, Tags, Graph, Templates, Files and Trash as icons with tooltips, and the sync mark on
// the right. Recents are not in the sidebar: Home's "Jump back in" and the palette list them.
// It reads `SidebarModel`; a button moves `Navigation`, and the button of a route is highlighted while it is shown.
// A page's row uses `PageRowMenu` for right-click and, on the Mac, the ellipsis on hover. It renames inline;
// ⌘⌫ trashes the selected row.
//
// The tree is not a `List(selection:)`: a list draws its selection with the strong system accent while it has the focus
// and in grey after the focus moved to the editor, which showed as a flash of the wrong color when a page was clicked.
// The selected row is drawn here instead, with a low-opacity fill of the accent chosen in Settings (`vaultAccent`), the
// same whether or not the list has the focus. The arrow keys move the selection while the list has the focus.
//
// The Mac and the iPhone show this same sidebar (the iPhone in a drawer, `IOSRootView`). On the iPhone a row, a
// destination and an icon are a finger's height (44 points), the vault has no menu (the app has one vault, in its
// container), the footer keeps Settings and the sync mark and puts Tags, Files and Trash into a labelled More menu (touch has no
// tooltips; the graph and the template gallery are Mac views), and what the Mac shows on hover is always there: a row's
// chevron has a column of its own before its icon, and its New Subpage button is shown. The keyboard handling of the list
// is the Mac's only.
//
// Accessibility identifiers: `sidebar.header` (the vault row), `sidebar.vaultName` (the vault menu: recent vaults, Open
// Vault…, Reveal Vault in Finder), `sidebar.search` (opens the palette), `sidebar.newPage` (the New page menu; its items
// are `sidebar.new.page`, `sidebar.new.today`, `sidebar.new.database`, `sidebar.new.template.<templateID>` and
// `sidebar.new.template`, All Templates…), `sidebar.home`, `sidebar.tasks`, `sidebar.inbox`, `sidebar.calendar` (the
// destination icons; the label is the name, the value `<n> open` or `<n> unread`), `sidebar.list` (the page tree's scroll
// view), `sidebar.favorite.<pageID>`, `sidebar.pages.toggle`, `sidebar.pages.sort`, `sidebar.pages.add`,
// `sidebar.row.<pageID>` (label: the title; the selected row has the selected trait), `sidebar.rename.<pageID>` (the
// title field of a row being renamed), `sidebar.toggle.<pageID>` (the icon of a row with children, a chevron while the
// row is hovered, that expands or collapses it), `sidebar.add.<pageID>` (the button that creates a subpage, shown on
// hover), `sidebar.actions.tree.<pageID>` and `sidebar.actions.favorites.<pageID>` (the Mac row menus, shown on hover),
// `sidebar.settings`, `sidebar.tags`, `sidebar.graph`, `sidebar.templates`, `sidebar.files`, `sidebar.trash` (the footer's icons;
// on the iPhone Tags, Files and Trash are the items of `sidebar.more`), `sidebar.sync` (the footer's sync mark,
// absent while the vault does not sync; the value is `syncing`, `synced`, `waiting`, `held: <holder>` or `error:
// <message>`), `sidebar.error`.

// `rowCorner`, `selectedRowOpacity` and `rowBackground` are in PageRowViews.swift, with the row pieces Home and the
// Settings window share
extension EnvironmentValues {
    @Entry var sidebarRowHeight: CGFloat = SidebarDensity.comfortable.rowHeight
}

extension PageNode {
    // The identity of a page's row in Favorites. `ScrollViewProxy.scrollTo` matches the identity of a `ForEach` element,
    // so the rows of one page in two sections must not share it: with the page's own id in both, the scroll could stop at
    // the Favorites row and never reach the row of the tree.
    fileprivate var favoriteRowID: String { "favorite." + id }
}

/// How the Pages section orders the pages that share a parent. The tree's own order, the one the user sets by
/// dragging, is the default; the choice is a view of it and changes no page. It is kept per vault in UserDefaults
/// (`basa.sidebar.sort.<vault>`), as the expanded branches are.
enum SidebarSort: String, CaseIterable, Sendable {
    case manual, title

    var name: String {
        switch self {
        case .manual: String(localized: "Manual Order")
        case .title: String(localized: "Title A–Z")
        }
    }

    /// The UserDefaults key of a vault's choice; `nil` for a store without a folder (the fake store), which keeps nothing.
    static func key(for root: URL?) -> String? { root.map { "basa.sidebar.sort." + VaultIdentity.key(of: $0) } }

    static func stored(for root: URL?) -> SidebarSort {
        guard let key = key(for: root) else { return .manual }
        DeferredDefaults.drain()
        return UserDefaults.standard.string(forKey: key).flatMap(SidebarSort.init(rawValue:)) ?? .manual
    }

    func store(for root: URL?) {
        if let key = Self.key(for: root) { DeferredDefaults.set(rawValue, forKey: key) }
    }

    /// `rows`, the tree's visible rows in tree order, with the pages of every level in this order: each page is followed by
    /// its shown subpages, as in the tree. Pages with the same title keep their tree order.
    func ordered(_ rows: [SidebarRow], title: (PageNode) -> String) -> [SidebarRow] {
        guard self == .title else { return rows }
        let shown = Set(rows.map(\.id))
        var children: [PageID: [SidebarRow]] = [:]
        var roots: [SidebarRow] = []
        for row in rows {
            if let parent = row.node.parentID, shown.contains(parent) {
                children[parent, default: []].append(row)
            } else {
                roots.append(row)
            }
        }
        func sorted(_ siblings: [SidebarRow]) -> [SidebarRow] {
            siblings.enumerated()
                .map { (offset: $0.offset, row: $0.element, title: title($0.element.node)) }
                .sorted { lhs, rhs in
                    let order = lhs.title.localizedStandardCompare(rhs.title)
                    return order == .orderedSame ? lhs.offset < rhs.offset : order == .orderedAscending
                }
                .map(\.row)
        }
        var out: [SidebarRow] = []
        out.reserveCapacity(rows.count)
        func walk(_ row: SidebarRow) {
            out.append(row)
            sorted(children[row.id] ?? []).forEach(walk)
        }
        sorted(roots).forEach(walk)
        return out
    }
}

/// The spacing the sidebar's lists share. The iPhone's rows are a finger's height apart already, so its gap and its
/// place under the window's toolbar stay as they were.
enum SidebarMetrics {
    /// The space between two rows of a list (Favorites, Pages).
    static let rowGap: CGFloat = PlatformMetrics.isTouch ? 1 : 2
    /// The space between the window's toolbar row and the vault row, added to the header's own padding.
    static let toolbarGap: CGFloat = PlatformMetrics.isTouch ? 0 : 4
    /// The least height of the title row of a section (Favorites, Pages) and the side of the icons in it.
    static let sectionHeaderHeight: CGFloat = PlatformMetrics.isTouch ? PlatformMetrics.touchTarget : 26
    static let rowInset: CGFloat = 6
    static let rowContentGap: CGFloat = 6
    static let rowActionSide: CGFloat = 18
}

struct SidebarView: View {
    /// The UserDefaults key of the collapsed state of the Pages section.
    static let pagesExpandedKey = "basa.sidebar.pagesExpanded"
    /// How many Favorites show before that list scrolls by itself, so that the Pages keep their room.
    static let favoritesShown = 5

    var models: ShellModels
    /// Creates a page: top-level for `nil`, otherwise a subpage of the given page.
    var onNewPage: (PageID?) -> Void
    /// Called after a row or a destination moved the navigation; the iPhone closes its drawer.
    var onPick: () -> Void = {}

    private var model: SidebarModel { models.sidebar }
    private var pageActions: PageActions { models.actions }

    /// The height of a row: the density chosen in Settings on the Mac, a finger's height on the iPhone.
    private var rowHeight: CGFloat {
        #if os(iOS)
        PlatformMetrics.touchTarget
        #else
        (SidebarDensity(rawValue: density) ?? .comfortable).rowHeight
        #endif
    }

    @AppStorage(SidebarView.pagesExpandedKey) private var pagesExpanded = true
    @AppStorage(AppSettings.sidebarDensityKey) private var density = SidebarDensity.comfortable.rawValue
    @AppStorage(AppSettings.showDatabaseRowsKey) private var showDatabaseRows = false
    @Environment(\.vaultAccent) private var accent
    @FocusState private var listFocused: Bool
    /// The row a page is dragged over and where on it, for the indicator; a move that is being written blocks the next.
    @State private var dropTarget: SidebarDropTarget?
    @State private var movePending = false
    /// The page the user picked in this list, so that its own selection is not scrolled to.
    @State private var listSelection: PageID?
    /// The favorite being dragged, so that a drag from the tree is never taken for a reorder of the favorites.
    @State private var draggedFavoriteID: PageID?
    /// How the Pages are ordered; read for the open vault when the list appears and when the vault changes.
    @State private var sort = SidebarSort.manual

    /// The tree's visible rows in the order the Sort menu chose.
    private var shownRows: [SidebarRow] { sort.ordered(model.rows, title: model.displayTitle(of:)) }

    var body: some View {
        VStack(spacing: 0) {
            if let message = model.errorMessage {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(.horizontal, 8)
                    .accessibilityIdentifier("sidebar.error")
            }
            destinations
            favorites
            pagesHeader
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: SidebarMetrics.rowGap) {
                        if pagesExpanded {
                            tree
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.bottom, 4)
                }
                .accessibilityIdentifier("sidebar.list")
                #if os(macOS)
                .focusable()
                .focused($listFocused)
                .focusEffectDisabled()
                .onKeyPress(.upArrow) { moveSelection(by: -1, proxy: proxy) }
                .onKeyPress(.downArrow) { moveSelection(by: 1, proxy: proxy) }
                .onKeyPress(keys: [.delete, .deleteForward], phases: .down) { press in trashSelection(press) }
                #endif
                .onChange(of: model.revealSerial) {
                    if let selected = model.navigation.selectedID, let row = model.shownRowID(for: selected) {
                        proxy.scrollTo(row, anchor: .center)
                    }
                }
            }
        }
        .environment(\.sidebarRowHeight, rowHeight)
        #if os(macOS)
        // Markdown files from Finder dropped anywhere but on a page row become top-level pages (a row takes them as subpages)
        .contentShape(Rectangle())
        .onDrop(of: [.fileURL], delegate: SidebarFilesDropDelegate(actions: pageActions))
        #endif
        .onChange(of: showDatabaseRows, initial: true) { _, shown in model.showDatabaseRows = shown }
        .onChange(of: SidebarSort.key(for: model.store.vaultRoot), initial: true) { sort = SidebarSort.stored(for: model.store.vaultRoot) }
        .task {
            await model.reload()
            if let selected = model.navigation.selectedID { model.reveal(selected) }
        }
        .onChange(of: model.navigation.selectedID) { _, selected in
            // A selection made in this list is already in view; any other source (search, backlinks, Today, the
            // graph, a database row) is revealed.
            defer { listSelection = nil }
            if let selected, selected != listSelection {
                model.reveal(selected)
            } else {
                model.followSelection(selected)
            }
        }
    }

    // MARK: Sections

    /// One row of four icons, each a tooltip away from its name and shortcut: Home, Tasks (its open count beside the icon),
    /// Inbox (a dot while something is unread) and Calendar. Today's note has none: Home's first tile, the New page menu and
    /// the palette open it; the graph is in the footer.
    private var destinations: some View {
        let route = model.navigation.route
        let openTasks = models.tasks.openCount
        let unread = models.inbox.unreadCount
        return HStack(spacing: 2) {
            SidebarDestinationButton(
                title: String(localized: "Home"), shortcut: SidebarShortcuts.home, systemImage: "house", identifier: "sidebar.home",
                isSelected: route == .home
            ) {
                model.navigation.show(.home)
                onPick()
            }
            SidebarDestinationButton(
                title: String(localized: "Tasks"), shortcut: SidebarShortcuts.tasks, systemImage: "checkmark.square", identifier: "sidebar.tasks",
                isSelected: route == .tasks, count: openTasks, value: openTasks > 0 ? String(localized: "\(openTasks) open") : ""
            ) {
                model.tabs.open(route: .tasks)
                onPick()
            }
            SidebarDestinationButton(
                title: String(localized: "Inbox"), shortcut: SidebarShortcuts.inbox, systemImage: "tray", identifier: "sidebar.inbox",
                isSelected: route == .inbox, showsDot: unread > 0, value: unread > 0 ? String(localized: "\(unread) unread") : ""
            ) {
                model.tabs.open(route: .inbox)
                onPick()
            }
            SidebarDestinationButton(
                title: String(localized: "Calendar"), shortcut: SidebarShortcuts.calendar, systemImage: "calendar", identifier: "sidebar.calendar",
                isSelected: route == .calendar
            ) {
                model.tabs.open(route: .calendar)
                onPick()
            }
        }
        .padding(.horizontal, 8)
        .padding(.top, 2)
        .padding(.bottom, 8)
    }

    /// The favorite pages in favorite order; dragging one onto another moves it there. Hidden while there are none; more
    /// than `favoritesShown` scroll in a list of their own, so that the Pages below keep the rest of the height.
    @ViewBuilder private var favorites: some View {
        let nodes = models.favorites.pages.compactMap { model.tree.node($0.id) }
        if !nodes.isEmpty {
            let rows = VStack(alignment: .leading, spacing: SidebarMetrics.rowGap) {
                ForEach(nodes, id: \.favoriteRowID) { node in
                    SidebarListRow(
                        node: node,
                        title: model.displayTitle(of: node),
                        isSelected: model.navigation.selectedID == node.id,
                        site: .favorites,
                        identifier: "sidebar.favorite.\(node.id)",
                        actions: pageActions,
                        onNewSubpage: { onNewPage(node.id) }
                    ) {
                        pick(node.id)
                    }
                    .onDrag {
                        PageDrag.clear()
                        draggedFavoriteID = node.id
                        return NSItemProvider(object: node.id as NSString)
                    }
                    .onDrop(of: SidebarFileDrop.rowTypes, delegate: FavoriteDropDelegate(
                        targetID: node.id, actions: pageActions, model: model, draggedID: $draggedFavoriteID
                    ))
                }
            }
            VStack(alignment: .leading, spacing: 0) {
                SidebarSectionTitle(title: String(localized: "Favorites"))
                if nodes.count > Self.favoritesShown {
                    ScrollView { rows }
                        .frame(height: CGFloat(Self.favoritesShown) * (rowHeight + SidebarMetrics.rowGap))
                } else {
                    rows
                }
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 8)
        }
    }

    /// The Pages header: the title with its chevron collapses the section; Sort and + (a new top-level page) are icons on
    /// the right.
    private var pagesHeader: some View {
        HStack(spacing: 0) {
            Button {
                withAnimation(.snappy(duration: 0.2)) { pagesExpanded.toggle() }
            } label: {
                HStack(spacing: 4) {
                    Text("Pages")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 8, weight: .bold))
                        .foregroundStyle(.tertiary)
                        .rotationEffect(.degrees(pagesExpanded ? 90 : 0))
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 6)
                .padding(.vertical, 3)
                .frame(minHeight: SidebarMetrics.sectionHeaderHeight)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Pages")
            .accessibilityValue(pagesExpanded ? "Expanded" : "Collapsed")
            .accessibilityIdentifier("sidebar.pages.toggle")
            .contextMenu {
                Button("Collapse All") { withAnimation(.snappy(duration: 0.2)) { model.collapseAll() } }
                Button("Expand All") { withAnimation(.snappy(duration: 0.2)) { model.expandAll() } }
            }
            Menu {
                Picker("Sort", selection: Binding(get: { sort }, set: { chosen in
                    sort = chosen
                    chosen.store(for: model.store.vaultRoot)
                })) {
                    ForEach(SidebarSort.allCases, id: \.self) { Text($0.name).tag($0) }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            } label: {
                SidebarIcon(systemImage: "arrow.up.arrow.down", side: SidebarMetrics.sectionHeaderHeight)
            }
            .menuStyle(.button)
            .hoverRowButton()
            .menuIndicator(.hidden)
            .help("Sort Pages")
            .accessibilityLabel("Sort Pages")
            .accessibilityValue(sort.name)
            .accessibilityIdentifier("sidebar.pages.sort")
            Button { onNewPage(nil) } label: { SidebarIcon(systemImage: "plus", side: SidebarMetrics.sectionHeaderHeight) }
                .hoverRowButton()
                .help("New Page")
                .accessibilityLabel("New page in Pages")
                .accessibilityIdentifier("sidebar.pages.add")
        }
        .padding(.horizontal, 8)
    }

    // Lazy: only the rows near the visible part exist. Every row's hover, tap, menu and drag regions are hit-tested on
    // each pointer move, and with all 194 rows of the real vault built that cost about 3 ms per move
    private var tree: some View {
        return LazyVStack(alignment: .leading, spacing: SidebarMetrics.rowGap) {
            ForEach(shownRows) { row in
                SidebarRowView(
                    row: row,
                    title: model.displayTitle(of: row.node),
                    isSelected: model.navigation.selectedID == row.id,
                    // the list is one stop of the keyboard: the ring is on the row the arrow keys moved to
                    hasKeyboardFocus: listFocused && model.navigation.selectedID == row.id,
                    actions: pageActions,
                    onSelect: { pick(row.id) },
                    onToggle: { withAnimation(.snappy(duration: 0.2)) { model.toggle(row.id) } },
                    onNewSubpage: { onNewPage(row.id) }
                )
                .overlay { dropIndicator(for: row) }
                .id(row.id)
                .transition(.opacity.combined(with: .move(edge: .top)))
                .onDrag {
                    draggedFavoriteID = nil
                    PageDrag.began(row.id, from: .sidebar)
                    return NSItemProvider(object: row.id as NSString)
                }
                .onDrop(of: SidebarFileDrop.rowTypes, delegate: SidebarDropDelegate(
                    targetID: row.id,
                    rowHeight: rowHeight,
                    model: model,
                    actions: pageActions,
                    target: $dropTarget,
                    movePending: $movePending
                ))
            }
        }
        .clipped()
    }

    /// Where a dragged page would land on `row`: a line above or below it at the indent the page would take, or an outline
    /// around the row it would go into. A line below a row whose subpages are shown is drawn one level in: the page
    /// becomes its first subpage.
    @ViewBuilder private func dropIndicator(for row: SidebarRow) -> some View {
        if let target = dropTarget, target.rowID == row.id {
            switch target.zone {
            case .inside:
                RoundedRectangle(cornerRadius: rowCorner)
                    .strokeBorder(accent, lineWidth: 2)
                    .background(RoundedRectangle(cornerRadius: rowCorner).fill(accent.opacity(0.12)))
                    .allowsHitTesting(false)
            case .before, .after:
                let moving = PageDrag.pageID
                let nested = target.zone == .after && moving.map {
                    SidebarDrop.nestsBelow(row.id, moving: $0, tree: model.tree, expanded: model.expanded)
                } ?? false
                let depth = CGFloat(row.node.depth + (nested ? 1 : 0))
                Capsule()
                    .fill(accent)
                    .frame(height: 2)
                    .padding(.leading, 6 + depth * SidebarRowView.indentStep)
                    .frame(maxHeight: .infinity, alignment: target.zone == .before ? .top : .bottom)
                    .offset(y: target.zone == .before ? -1 : 1)
                    .allowsHitTesting(false)
            }
        }
    }

    // MARK: Selection

    /// Selects a page the user clicked in this list.
    private func pick(_ id: PageID) {
        listFocused = true
        if id != model.navigation.selectedID { listSelection = id }
        model.select(id)
        onPick()
    }

    /// The up and down arrow keys move the selection through the visible tree rows.
    private func moveSelection(by delta: Int, proxy: ScrollViewProxy) -> KeyPress.Result {
        let ids = shownRows.map(\.id)
        guard pagesExpanded, !ids.isEmpty, pageActions.renaming == nil else { return .ignored }
        let current = model.navigation.selectedID.flatMap { ids.firstIndex(of: $0) }
        let index = current.map { min(max($0 + delta, 0), ids.count - 1) } ?? (delta > 0 ? 0 : ids.count - 1)
        listSelection = ids[index]
        model.select(ids[index])
        proxy.scrollTo(ids[index])
        return .handled
    }

    /// ⌘⌫ with the list focused moves the selected page to the Trash; the Undo toast follows.
    private func trashSelection(_ press: KeyPress) -> KeyPress.Result {
        guard press.modifiers.contains(.command), pageActions.renaming == nil, let id = model.navigation.selectedID else {
            return .ignored
        }
        Task { await pageActions.trash(id) }
        return .handled
    }
}

// MARK: - Header and footer

/// The shortcut each sidebar control has in the Mac's menus, as the menus write it, for the tooltips. They come from the
/// same table as the menu bar (`AppShortcut`). The iPhone has no tooltips and no keyboard commands, so it has none.
enum SidebarShortcuts {
    #if os(macOS)
    static let search: String? = AppShortcut.search.display
    static let newPage: String? = AppShortcut.newPage.display
    static let home: String? = AppShortcut.home.display
    static let tasks: String? = AppShortcut.tasks.display
    static let inbox: String? = AppShortcut.inbox.display
    static let calendar: String? = AppShortcut.calendar.display
    static let graph: String? = AppShortcut.graph.display
    static let tags: String? = AppShortcut.tags.display
    static let templates: String? = AppShortcut.templates.display
    static let files: String? = AppShortcut.files.display
    static let trash: String? = AppShortcut.trash.display
    static let settings: String? = "⌘,"
    static let openVault: String? = AppShortcut.openVault.display
    #else
    static let search: String? = nil
    static let newPage: String? = nil
    static let home: String? = nil
    static let tasks: String? = nil
    static let inbox: String? = nil
    static let calendar: String? = nil
    static let graph: String? = nil
    static let tags: String? = nil
    static let templates: String? = nil
    static let files: String? = nil
    static let trash: String? = nil
    static let settings: String? = nil
    static let openVault: String? = nil
    #endif

    /// The shortcut of a screen of the sidebar's footer.
    static func footer(_ screen: Route) -> String? {
        switch screen {
        case .tags: tags
        case .graph: graph
        case .templates: templates
        case .files: files
        case .trash: trash
        default: nil
        }
    }

    /// A tooltip: the name, then the shortcut after two spaces, as the other tooltips of the app write it.
    static func tooltip(_ title: String, _ shortcut: String?) -> String {
        shortcut.map { "\(title)  \($0)" } ?? title
    }
}

extension View {
    /// Gives a New page menu item the shortcut the menu bar's item has, so the menu shows it.
    @ViewBuilder fileprivate func newItemShortcut(_ item: AppState.NewItem) -> some View {
        #if os(macOS)
        switch item {
        case .page: appShortcut(.newPage)
        case .today: appShortcut(.today)
        case .database, .fromTemplate: self
        }
        #else
        self
        #endif
    }
}

/// The vault row at the top of the sidebar: the vault switcher on the left, Search (it opens the palette) and the New page
/// menu as icons on the right.
struct SidebarHeader: View {
    /// How many of the vault's templates the New page menu lists; the rest are behind All Templates….
    static let templateLimit = 4

    var vaultName: String
    /// The vault's folder, for Reveal Vault in Finder and the key of its appearance.
    var vaultURL: URL?
    /// The colors and emojis of the vaults.
    var appearances: VaultAppearances
    /// The other vaults that opened before, newest first.
    var recents: [RecentVaultItem]
    /// Opens the vault at a path, or asks for a folder when the path is `nil`.
    var onOpenVault: (String?) -> Void
    /// Asks for a place and a name and makes a vault there.
    var onNewVault: () -> Void
    /// Starts a new vault from a Notion export when this platform offers it.
    var onImportNotion: (() -> Void)? = nil
    /// Takes a vault out of the recent ones.
    var onForgetVault: (String) -> Void
    /// Whether the sheet of Vault Appearance… is shown.
    @Binding var appearanceShown: Bool
    /// Opens the palette.
    var onSearch: () -> Void
    /// The vault's page templates, in the order of the template gallery; the menu lists the first `templateLimit`.
    var templates: [VaultTemplate]
    /// Does what an item of the New page menu says.
    var onNew: (AppState.NewItem) -> Void
    /// Makes a page of one of the listed templates.
    var onUseTemplate: (VaultTemplate) -> Void

    @Environment(\.vaultAccent) private var accent
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        HStack(spacing: 2) {
            #if os(macOS)
            Menu {
                if !recents.isEmpty {
                    Section("Recent Vaults") {
                        ForEach(recents) { item in
                            Button { onOpenVault(item.path) } label: { recentLabel(item) }
                        }
                    }
                }
                Button("New Vault…") { onNewVault() }
                    .accessibilityIdentifier("sidebar.vault.new")
                if let onImportNotion {
                    Button("Import from Notion…", action: onImportNotion)
                        .accessibilityIdentifier("sidebar.vault.importNotion")
                }
                Button("Open Vault…") { onOpenVault(nil) }
                    .appShortcut(.openVault)
                    .accessibilityIdentifier("sidebar.vault.open")
                if !recents.isEmpty {
                    // a submenu of the recent vaults, as the Open Recent menus of other apps end with Clear Menu: clicking a
                    // vault above opens it, and removing one is a second step that cannot be done by a slip
                    Menu("Remove from Recent") {
                        ForEach(recents) { item in
                            Button { onForgetVault(item.path) } label: { recentLabel(item) }
                        }
                    }
                    .accessibilityIdentifier("sidebar.vault.remove")
                }
                if let vaultURL {
                    Divider()
                    Button("Vault Appearance…") { appearanceShown = true }
                        .accessibilityIdentifier("sidebar.vault.appearance")
                    Button("Reveal Vault in Finder") { NSWorkspace.shared.activateFileViewerSelecting([vaultURL]) }
                }
            } label: {
                vaultLabel
            }
            .menuStyle(.button)
            .hoverRowButton()
            .menuIndicator(.hidden)
            .help(SidebarShortcuts.tooltip(String(localized: "Switch, open or make a vault"), SidebarShortcuts.openVault))
            .accessibilityLabel(vaultName)
            .accessibilityIdentifier("sidebar.vaultName")
            .sheet(isPresented: $appearanceShown) {
                VaultAppearanceEditor(
                    name: vaultName, appearance: appearance,
                    automaticColor: accent,
                    onChange: { if let vaultURL { appearances.set($0, for: vaultURL) } },
                    onDone: { appearanceShown = false }
                )
            }
            #else
            // the iPhone has one vault, in the app's container: its name, with nothing to switch to
            vaultLabel
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(vaultName)
                .accessibilityIdentifier("sidebar.vaultName")
            #endif
            Spacer(minLength: 0)
            Button(action: onSearch) { SidebarIcon(systemImage: "magnifyingglass") }
                .hoverRowButton()
                .help(SidebarShortcuts.tooltip(String(localized: "Search"), SidebarShortcuts.search))
                .accessibilityLabel("Search")
                .accessibilityIdentifier("sidebar.search")
            Menu {
                newItem(.page)
                newItem(.today)
                newItem(.database)
                newTemplates
            } label: {
                SidebarIcon(systemImage: "square.and.pencil")
            }
            .menuStyle(.button)
            .hoverRowButton()
            .menuIndicator(.hidden)
            .help(SidebarShortcuts.tooltip(String(localized: "New Page"), SidebarShortcuts.newPage))
            .accessibilityLabel("New Page")
            .accessibilityIdentifier("sidebar.newPage")
        }
        .padding(.leading, 8)
        .padding(.trailing, 8)
        .padding(.top, 2 + SidebarMetrics.toolbarGap)
        .padding(.bottom, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("sidebar.header")
    }

    @ViewBuilder private func newItem(_ item: AppState.NewItem) -> some View {
        Button { onNew(item) } label: { Label(item.title, systemImage: item.systemImage) }
            .newItemShortcut(item)
            .accessibilityIdentifier(item.identifier)
    }

    /// The first templates of the vault, then All Templates…, which opens the gallery. The iPhone has no gallery, so its menu
    /// ends with the templates.
    @ViewBuilder private var newTemplates: some View {
        let shown = templates.prefix(Self.templateLimit)
        if !shown.isEmpty || !PlatformMetrics.isTouch {
            Divider()
        }
        ForEach(Array(shown)) { template in
            Button { onUseTemplate(template) } label: { Label(template.displayTitle, systemImage: "doc.on.doc") }
                .accessibilityIdentifier("sidebar.new.template.\(template.id)")
        }
        #if os(macOS)
        newItem(.fromTemplate)
        #endif
    }

    /// The open vault's appearance, which the badge shows.
    private var appearance: VaultAppearance { appearances.appearance(of: vaultURL) }

    /// The vault's emoji or initial on its color, and its name; on the Mac the label of the vault menu.
    private var vaultLabel: some View {
        HStack(spacing: 8) {
            VaultBadge(name: vaultName, appearance: appearance,
                       color: appearance.color(dark: colorScheme == .dark, automatic: accent),
                       side: Self.badgeSide, fontSize: Self.badgeFontSize)
            Text(vaultName)
                .font(.system(size: Self.nameFontSize, weight: .semibold))
                .lineLimit(1)
                .truncationMode(.middle)
            #if os(macOS)
            Image(systemName: "chevron.up.chevron.down")
                .font(.system(size: 9, weight: .semibold))
                .foregroundStyle(.tertiary)
                .accessibilityHidden(true)
            #endif
        }
        .padding(.horizontal, 4)
        .frame(height: Self.height)
        .contentShape(Rectangle())
    }

    #if os(macOS)
    /// A recent vault in a menu: its color as a dot, then its name (and its folder when another vault has the name).
    private func recentLabel(_ item: RecentVaultItem) -> some View {
        let root = URL(fileURLWithPath: item.path)
        let dark = colorScheme == .dark
        let color = appearances.appearance(of: root).color(dark: dark, automatic: VaultAppearance.automaticColor(of: root, dark: dark))
        return Label { Text(item.title) } icon: { VaultAppearance.dot(color) }
            .labelStyle(.titleAndIcon)
    }
    #endif

    #if os(iOS)
    private static let badgeSide: CGFloat = 28
    private static let badgeFontSize: CGFloat = 15
    private static let nameFontSize: CGFloat = 17
    private static let height = PlatformMetrics.touchTarget
    #else
    private static let badgeSide: CGFloat = 20
    private static let badgeFontSize: CGFloat = 11
    private static let nameFontSize: CGFloat = 13
    private static let height: CGFloat = 28
    #endif
}

/// The bottom of the sidebar. On the Mac: Settings, a divider, then Tags, Graph, Templates, Files and Trash as icons with
/// tooltips, and the sync status mark (when the vault syncs) on the right. On the iPhone, which has no tooltips: Settings
/// (its sheet), a labelled More menu with the screens, and the sync mark. Opening a vault is in the vault menu.
struct SidebarFooter: View {
    var models: ShellModels
    /// Called after a button moved the navigation; the iPhone closes its drawer.
    var onPick: () -> Void = {}
    #if os(iOS)
    /// Shows the settings; the Mac opens its Settings window instead.
    var onSettings: () -> Void
    #endif

    /// The screens of the footer, in order. The graph and the template gallery are Mac views.
    static var screens: [Route] {
        #if os(iOS)
        [.tags, .files, .trash]
        #else
        [.tags, .graph, .templates, .files, .trash]
        #endif
    }

    /// The name of a footer screen, and the identifier its button has.
    static func title(of route: Route) -> String { route.title ?? "" }
    static func identifier(of route: Route) -> String { "sidebar." + route.identifierName }

    private var route: Route { models.sidebar.navigation.route }

    private func isShown(_ screen: Route) -> Bool {
        if screen == .tags, case .tag = route { return true }
        return route == screen
    }

    private func open(_ screen: Route) {
        models.tabs.open(route: screen)
        onPick()
    }

    var body: some View {
        HStack(spacing: 2) {
            #if os(macOS)
            SettingsLink { SidebarIcon(systemImage: "gearshape") }
                .hoverRowButton()
                .help(SidebarShortcuts.tooltip(String(localized: "Settings"), SidebarShortcuts.settings))
                .accessibilityLabel("Settings")
                .accessibilityIdentifier("sidebar.settings")
            Divider()
                .frame(height: 16)
                .padding(.horizontal, 4)
            ForEach(Self.screens, id: \.self) { screen in
                SidebarFooterButton(
                    title: Self.title(of: screen), shortcut: SidebarShortcuts.footer(screen),
                    systemImage: screen.systemImage, identifier: Self.identifier(of: screen), isSelected: isShown(screen)
                ) { open(screen) }
            }
            #else
            Button(action: onSettings) { SidebarIcon(systemImage: "gearshape") }
                .hoverRowButton()
                .accessibilityLabel("Settings")
                .accessibilityIdentifier("sidebar.settings")
            Menu {
                ForEach(Self.screens, id: \.self) { screen in
                    Button { open(screen) } label: { Label(Self.title(of: screen), systemImage: screen.systemImage) }
                        .accessibilityIdentifier(Self.identifier(of: screen))
                }
            } label: {
                Label("More", systemImage: "ellipsis.circle")
                    .labelStyle(.titleAndIcon)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 8)
                    .frame(height: PlatformMetrics.touchTarget)
                    .contentShape(Rectangle())
            }
            .menuStyle(.button)
            .hoverRowButton()
            .accessibilityIdentifier("sidebar.more")
            #endif
            Spacer(minLength: 0)
            SyncStatusMark(model: models.sync)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
    }
}

// MARK: - Rows

private struct SidebarSectionTitle: View {
    var title: String

    var body: some View {
        Text(title)
            .font(.caption.weight(.semibold))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 6)
            .padding(.vertical, 3)
            // on the iPhone the title keeps the height of its text
            .frame(minHeight: PlatformMetrics.isTouch ? nil : SidebarMetrics.sectionHeaderHeight)
    }
}

/// The icon of a sidebar icon button, centred in a square: a hand's width on the Mac, a finger's on the iPhone.
private struct SidebarIcon: View {
    var systemImage: String
    var side: CGFloat = 28

    var body: some View {
        Image(systemName: systemImage)
            .font(.system(size: PlatformMetrics.isTouch ? 17 : 13, weight: .medium))
            .foregroundStyle(.secondary)
            .frame(width: side, height: side)
            .contentShape(Rectangle())
            .touchTarget()
    }
}

/// An icon of the footer, highlighted as a selected row while its screen is shown.
private struct SidebarFooterButton: View {
    var title: String
    var shortcut: String?
    var systemImage: String
    var identifier: String
    var isSelected: Bool
    var action: () -> Void

    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage)
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(isSelected ? accent : .secondary)
                .frame(width: 28, height: 28)
                .contentShape(Rectangle())
        }
        .hoverRowButton(isSelected: isSelected)
        .help(SidebarShortcuts.tooltip(title, shortcut))
        .accessibilityLabel(title)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

/// One of the four destinations, an icon in a row of four, highlighted as a selected row while its route is shown. Tasks
/// has its open count beside the icon and the Inbox a dot while something is unread: a number there would ask to be read
/// and cleared like a mail badge, and what the Inbox needs is to be seen.
private struct SidebarDestinationButton: View {
    var title: String
    var shortcut: String?
    var systemImage: String
    var identifier: String
    var isSelected = false
    /// The count drawn beside the icon; nothing is drawn for 0.
    var count = 0
    /// A dot on the icon, in the accent: something is waiting.
    var showsDot = false
    /// What a screen reader says after the name ("3 open", "2 unread"); empty when there is nothing to say.
    var value = ""
    var action: () -> Void

    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Image(systemName: systemImage)
                    .font(.system(size: Self.iconSize))
                    .overlay(alignment: .topTrailing) {
                        if showsDot {
                            Circle()
                                .fill(accent)
                                .frame(width: 7, height: 7)
                                .overlay(Circle().strokeBorder(.background, lineWidth: 1.5))
                                .offset(x: 4, y: -3)
                                .accessibilityHidden(true)
                        }
                    }
                if count > 0 {
                    Text(count > 99 ? "99+" : "\(count)")
                        .font(.system(size: Self.countSize, weight: .medium))
                        .monospacedDigit()
                        .accessibilityHidden(true)
                }
            }
            .foregroundStyle(isSelected ? accent : .secondary)
            .frame(maxWidth: .infinity)
            .frame(height: Self.height)
            .contentShape(Rectangle())
        }
        .hoverRowButton(isSelected: isSelected)
        .help(SidebarShortcuts.tooltip(title, shortcut))
        .accessibilityLabel(title)
        .accessibilityValue(value)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }

    #if os(iOS)
    private static let iconSize: CGFloat = 20
    private static let countSize: CGFloat = 14
    private static let height = PlatformMetrics.touchTarget
    #else
    private static let iconSize: CGFloat = 14
    private static let countSize: CGFloat = 11
    private static let height: CGFloat = 34
    #endif
}

/// The title field of a row being renamed: Return commits, Escape cancels, and leaving the field commits.
private struct SidebarRenameField: View {
    var title: String
    var identifier: String
    var onCommit: (String) -> Void
    var onCancel: () -> Void

    @State private var text: String
    @FocusState private var focused: Bool

    init(title: String, identifier: String, onCommit: @escaping (String) -> Void, onCancel: @escaping () -> Void) {
        self.title = title
        self.identifier = identifier
        self.onCommit = onCommit
        self.onCancel = onCancel
        _text = State(initialValue: title)
    }

    var body: some View {
        TextField("Title", text: $text)
            .textFieldStyle(.plain)
            .lineLimit(1)
            .focused($focused)
            .onSubmit { onCommit(text) }
            .onEscape(onCancel)
            .onChange(of: focused) { _, isFocused in if !isFocused { onCommit(text) } }
            .onAppear {
                focused = true
                // select the whole title, as Finder does when a name is edited
                DispatchQueue.main.async {
                    #if os(macOS)
                    NSApp.sendAction(#selector(NSText.selectAll(_:)), to: nil, from: nil)
                    #else
                    UIApplication.shared.sendAction(#selector(UIResponder.selectAll(_:)), to: nil, from: nil, for: nil)
                    #endif
                }
            }
            .accessibilityIdentifier(identifier)
    }
}

#if os(macOS)
/// A second way to open `PageRowMenu` without navigating to its page.
private struct SidebarRowActionsButton: View {
    var menu: PageRowMenu
    var isShown: Bool
    var identifier: String

    var body: some View {
        Menu {
            menu
        } label: {
            SidebarIcon(systemImage: "ellipsis", side: SidebarMetrics.rowActionSide)
        }
        .menuStyle(.button)
        .hoverRowButton()
        .menuIndicator(.hidden)
        .fixedSize()
        .opacity(isShown ? 1 : 0)
        .allowsHitTesting(isShown)
        .accessibilityHidden(!isShown)
        .help("Page actions")
        .accessibilityLabel("Page Menu")
        .accessibilityIdentifier(identifier)
    }
}
#endif

/// The row of a page in the Favorites: icon and title, with the page's context menu.
private struct SidebarListRow: View {
    var node: PageNode
    var title: String
    var isSelected: Bool
    /// The section the row is in; a rename shows its field in that section's row only.
    var site: SidebarSite
    /// The accessibility identifier of the row.
    var identifier: String
    var actions: PageActions
    var onNewSubpage: () -> Void
    var onSelect: () -> Void

    @Environment(\.vaultAccent) private var accent
    @Environment(\.sidebarRowHeight) private var rowHeight
    @State private var hovered = false
    @FocusState private var focused: Bool

    var body: some View {
        let renaming = actions.isRenaming(node.id, in: site)
        let menu = PageRowMenu(actions: actions, pageID: node.id, site: site, onNewSubpage: onNewSubpage)
        HStack(spacing: SidebarMetrics.rowContentGap) {
            PageNodeIcon(node: node, width: SidebarRowView.iconWidth)
            if renaming {
                SidebarRenameField(
                    title: title, identifier: "sidebar.rename.\(node.id)",
                    onCommit: { actions.commitRename(node.id, $0) }, onCancel: actions.cancelRename
                )
            } else {
                Text(title)
                    .foregroundStyle(node.hasFile ? .primary : .secondary)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
        }
        #if os(macOS)
        .padding(.trailing, SidebarMetrics.rowActionSide + SidebarMetrics.rowContentGap)
        #endif
        .padding(.horizontal, SidebarMetrics.rowInset)
        .frame(height: rowHeight)
        .background(rowBackground(isSelected: isSelected, hovered: hovered, accent: accent))
        .focusRing(focused)
        .contentShape(Rectangle())
        .onTapGesture { if !renaming { onSelect() } }
        // a stop of the Tab key, opened with Return or Space; a click does not move the focus here
        .focusable(!renaming, interactions: .activate)
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(keys: [.return, .space], phases: .down) { _ in
            guard !renaming else { return .ignored }
            onSelect()
            return .handled
        }
        .contextMenu { menu }
        .accessibilityElement(children: renaming ? .contain : .ignore)
        .accessibilityLabel(title)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction(.default, onSelect)
        .accessibilityIdentifier(identifier)
        #if os(macOS)
        .overlay(alignment: .trailing) {
            SidebarRowActionsButton(menu: menu, isShown: hovered && !renaming, identifier: "sidebar.actions.favorites.\(node.id)")
                .padding(.trailing, SidebarMetrics.rowInset)
        }
        #endif
        .onHover { hovered = $0 }
    }
}

/// The row of a page in the tree: indent, the page's icon, title (a field while it is renamed), and on hover the actions
/// for that page. A row with children has no separate disclosure column: while the pointer is over the row its
/// icon turns into the chevron that expands or collapses it, so the tree loses the column the chevrons took at every
/// level. A touch screen has no hover, so on the iPhone the chevron has a column of its own before the icon and the
/// subpage button is always shown.
private struct SidebarRowView: View {
    #if os(iOS)
    static let indentStep: CGFloat = 16
    static let iconWidth: CGFloat = 24
    /// The width of the chevron's column: a finger's width, as the button is the column.
    static let disclosureWidth = PlatformMetrics.touchTarget
    #else
    /// How far each level of the tree is indented.
    static let indentStep: CGFloat = 12
    /// The width of the icon, and of the chevron that stands in for it.
    static let iconWidth: CGFloat = 20
    #endif

    var row: SidebarRow
    var title: String
    var isSelected: Bool
    /// The list has the keyboard and this is its row; the ring is drawn when the focus came from the keyboard.
    var hasKeyboardFocus = false
    var actions: PageActions
    var onSelect: () -> Void
    var onToggle: () -> Void
    var onNewSubpage: () -> Void

    @Environment(\.vaultAccent) private var accent
    @Environment(\.sidebarRowHeight) private var rowHeight
    @State private var hovered = false
    @State private var toggleHovered = false

    var body: some View {
        let renaming = actions.isRenaming(row.id, in: .tree)
        let menu = PageRowMenu(actions: actions, pageID: row.id, site: .tree, onNewSubpage: onNewSubpage)
        HStack(spacing: SidebarMetrics.rowContentGap) {
            #if os(iOS)
            touchDisclosure
            PageNodeIcon(node: row.node, width: Self.iconWidth)
                .accessibilityHidden(true)
            #else
            if row.hasChildren {
                Button(action: onToggle) {
                    ZStack {
                        PageNodeIcon(node: row.node, width: Self.iconWidth)
                            .opacity(hovered ? 0 : 1)
                        Image(systemName: "chevron.right")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(.secondary)
                            .rotationEffect(.degrees(row.isExpanded ? 90 : 0))
                            .opacity(hovered ? 1 : 0)
                    }
                    .frame(width: Self.iconWidth, height: Self.iconWidth)
                    .background(RoundedRectangle(cornerRadius: 4).fill(Color.primary.opacity(toggleHovered ? hoverRowOpacity : 0)))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .onHover { toggleHovered = $0 }
                .accessibilityLabel(row.isExpanded ? "Collapse \(title)" : "Expand \(title)")
                .accessibilityIdentifier("sidebar.toggle.\(row.id)")
            } else {
                PageNodeIcon(node: row.node, width: Self.iconWidth)
                    .accessibilityHidden(true)
            }
            #endif

            if renaming {
                SidebarRenameField(
                    title: title, identifier: "sidebar.rename.\(row.id)",
                    onCommit: { actions.commitRename(row.id, $0) }, onCancel: actions.cancelRename
                )
            } else {
                HStack(spacing: 0) {
                    Text(title)
                        .foregroundStyle(row.node.hasFile ? .primary : .secondary)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(title)
                .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
                .accessibilityAction(.default, onSelect)
                .accessibilityIdentifier("sidebar.row.\(row.id)")
            }

            // Reserve both action slots so titles do not jump on hover. On the iPhone only the plus is shown.
            #if os(macOS)
            Color.clear
                .frame(width: SidebarMetrics.rowActionSide)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
            #endif
            Button(action: onNewSubpage) {
                Image(systemName: "plus")
                    .font(.system(size: Self.plusSize, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .frame(width: SidebarMetrics.rowActionSide, height: SidebarMetrics.rowActionSide)
                    .contentShape(Rectangle())
                    .touchTarget()
            }
            .buttonStyle(.plain)
            .opacity(showsNewSubpage && !renaming ? 1 : 0)
            .allowsHitTesting(showsNewSubpage && !renaming)
            .accessibilityHidden(!showsNewSubpage || renaming)
            .help("New Subpage")
            .accessibilityLabel("New subpage in \(title)")
            .accessibilityIdentifier("sidebar.add.\(row.id)")
        }
        // the indent is padding, not a spacer view in the stack: a zero-width spacer at the top level still took the stack's
        // spacing and put top-level rows 6 points right of the Favorites
        .padding(.leading, CGFloat(row.node.depth) * Self.indentStep)
        .padding(.horizontal, SidebarMetrics.rowInset)
        .frame(height: rowHeight)
        .background(rowBackground(isSelected: isSelected, hovered: hovered, accent: accent))
        .focusRing(hasKeyboardFocus)
        .contentShape(Rectangle())
        .onTapGesture { if !renaming { onSelect() } }
        .contextMenu { menu }
        #if os(macOS)
        // Keep the menu's hit target outside the row's selection gesture, in the slot before the plus button.
        .overlay(alignment: .trailing) {
            SidebarRowActionsButton(menu: menu, isShown: hovered && !renaming, identifier: "sidebar.actions.tree.\(row.id)")
                .padding(.trailing, SidebarMetrics.rowInset + SidebarMetrics.rowActionSide + SidebarMetrics.rowContentGap)
        }
        #endif
        .onHover { hovered = $0 }
    }

    /// Whether the New Subpage button is shown: under the pointer on the Mac, always on a touch screen.
    private var showsNewSubpage: Bool { PlatformMetrics.isTouch || hovered }

    #if os(iOS)
    private static let plusSize: CGFloat = 14

    /// The chevron that expands or collapses the row, in a column of its own; an empty column for a page without
    /// subpages, so the icons of one level line up.
    @ViewBuilder private var touchDisclosure: some View {
        if row.hasChildren {
            Button(action: onToggle) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .rotationEffect(.degrees(row.isExpanded ? 90 : 0))
                    .frame(width: Self.disclosureWidth, height: PlatformMetrics.touchTarget)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(row.isExpanded ? String(localized: "Collapse \(title)") : String(localized: "Expand \(title)"))
            .accessibilityIdentifier("sidebar.toggle.\(row.id)")
        } else {
            Color.clear.frame(width: Self.disclosureWidth)
        }
    }
    #else
    private static let plusSize: CGFloat = 11
    #endif
}

#Preview("Sidebar") {
    SidebarView(models: ShellModels(store: FakeVaultStore(), tabs: Tabs()), onNewPage: { _ in })
        .frame(width: 260, height: 420)
}
