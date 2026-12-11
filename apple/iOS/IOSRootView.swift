import SwiftUI

// New in Basa: the iPhone's window, laid out as the Mac's. The sidebar is the Mac's own (`SidebarView` with
// its header and footer, sized for a finger): on the iPhone it is a drawer over the page, opened by the sidebar button
// or by dragging from the left edge, and closed by a choice in it, a tap beside it or a drag back. On an iPad (regular
// width) it is a column beside the page, as on the Mac. The rest of the screen is the Mac's detail column: the route the
// selected tab shows (Home, Tasks, Inbox, Tags, a tag, Calendar, Trash, or a page in the editor), under a bar with the
// sidebar button, Back and Forward, and on a page its title, the star and the ⋯ menu.
//
// The iPhone has one tab (it has no tab strip): a page opened from the sidebar, a link or Search is shown in it, and Back
// and Forward walk its history, as in a Mac tab. Leaving a page flushes its edits first (`Navigation.leavePage`).
// Search is the iPhone's own sheet (`IOSSearchView`) in place of the Mac's ⌘P palette, and Settings is the sync sheet.
//
// Accessibility identifiers: `ios.shell`, `ios.sidebar` (the drawer or column), `ios.sidebar.toggle`, `ios.sidebar.edge`
// (the strip at the left edge a drag opens the drawer from), `ios.sidebar.dismiss` (the dimmed page beside the open
// drawer), `ios.back`, `ios.forward`, `ios.page.menu`, `ios.search`, `ios.opening`, `ios.openError`, and the
// sidebar's own (`SidebarView`).

struct IOSRootView: View {
    var state: AppState

    var body: some View {
        Group {
            if let models = state.models {
                IOSShell(state: state, models: models)
            } else if let message = state.openVault.errorMessage {
                ContentUnavailableView("The vault did not open", systemImage: "exclamationmark.triangle", description: Text(message))
                    .accessibilityIdentifier("ios.openError")
            } else {
                ProgressView("Opening the vault…")
                    .accessibilityIdentifier("ios.opening")
            }
        }
        .vaultAccent(root: state.models?.store.vaultRoot)
    }
}

private struct IOSShell: View {
    var state: AppState
    var models: ShellModels

    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The drawer on a compact width; the column on a regular one.
    @State private var sidebarShown = false
    @State private var columnShown = true
    /// How far a drag has moved the drawer from where it rests, while the drag lasts.
    @State private var dragOffset: CGFloat = 0
    @State private var settingsShown = false
    @State private var searchShown = false

    var body: some View {
        GeometryReader { proxy in
            let width = Self.drawerWidth(in: proxy.size.width)
            Group {
                if sizeClass == .regular {
                    HStack(spacing: 0) {
                        if columnShown {
                            sidebar
                                .frame(width: width)
                                .transition(.move(edge: .leading))
                            Divider().ignoresSafeArea()
                        }
                        detail
                    }
                } else {
                    ZStack(alignment: .leading) {
                        detail
                            .overlay(alignment: .leading) { edgeStrip(width: width) }
                        drawer(width: width)
                    }
                }
            }
        }
        .accessibilityIdentifier("ios.shell")
        .pageActions(models.actions)
        .sheet(isPresented: $settingsShown) {
            NavigationStack {
                SyncSettings(state: state)
                    .navigationTitle("Settings")
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) { Button("Done") { settingsShown = false } }
                    }
            }
        }
        .sheet(isPresented: $searchShown) {
            NavigationStack {
                IOSSearchView(models: models, open: { id in
                    searchShown = false
                    state.tabs.open(id)
                })
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel") { searchShown = false } }
                }
            }
            .presentationDetents([.large])
        }
        .task(id: state.navigation.selectedID) { await models.backlinks.showSelected() }
        // a route changed (sidebar, links, Back): the stored tab and the loaded editor follow, as in the Mac window
        .onChange(of: state.navigation.route) { state.tabs.routesChanged() }
        .task {
            IOSProbe.shared.showSidebar = { shown in setSidebar(shown) }
        }
    }

    // MARK: Sidebar

    /// The Mac's sidebar, sized for a finger: the vault row with Search and the New page menu, the four destinations,
    /// Favorites and Pages (with Sort and +), then Settings, the More menu (Tags, Trash) and the sync mark. Pull down in
    /// it to sync.
    private var sidebar: some View {
        VStack(spacing: 0) {
            SidebarHeader(
                vaultName: models.store.vaultRoot?.lastPathComponent ?? "Basa",
                vaultURL: models.store.vaultRoot,
                appearances: state.vaultAppearances,
                recents: [],
                onOpenVault: { _ in },
                onNewVault: {},
                onForgetVault: { _ in },
                appearanceShown: .constant(false),
                onSearch: {
                    closeDrawer()
                    searchShown = true
                },
                templates: models.templates.index.pageTemplates,
                onNew: { item in
                    state.perform(item)
                    closeDrawer()
                },
                onUseTemplate: { template in
                    state.useTemplate(.vault(template.id))
                    closeDrawer()
                }
            )
            SidebarView(
                models: models,
                onNewPage: { parent in
                    state.createPage(under: parent)
                    closeDrawer()
                },
                onPick: closeDrawer
            )
            .refreshable { await models.sync.syncNow() }
            SidebarFooter(models: models, onPick: closeDrawer, onSettings: { settingsShown = true })
        }
        .background(Color(.secondarySystemBackground).ignoresSafeArea())
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ios.sidebar")
        .task(id: models.sidebar.tree.nodes.count) { await models.templates.reload() }
    }

    /// The sidebar over the page, from the left, with the page dimmed beside it.
    @ViewBuilder private func drawer(width: CGFloat) -> some View {
        let offset = sidebarShown ? min(0, dragOffset) : -width + max(0, dragOffset)
        let progress = max(0, min(1, (width + offset) / width))
        Color.black
            .opacity(0.35 * progress)
            .ignoresSafeArea()
            .allowsHitTesting(sidebarShown)
            .onTapGesture { setSidebar(false) }
            .gesture(closeDrag(width: width))
            .accessibilityLabel("Close Sidebar")
            .accessibilityAddTraits(.isButton)
            .accessibilityHidden(!sidebarShown)
            .accessibilityIdentifier("ios.sidebar.dismiss")
        sidebar
            .frame(width: width)
            .offset(x: offset)
            .simultaneousGesture(closeDrag(width: width))
            .shadow(color: .black.opacity(0.18 * progress), radius: 16)
            .accessibilityHidden(!sidebarShown)
    }

    /// A strip along the left edge of the page: dragging from it pulls the drawer out.
    private func edgeStrip(width: CGFloat) -> some View {
        Color.clear
            .frame(width: 16)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 8)
                    .onChanged { value in
                        if !sidebarShown { dragOffset = min(width, max(0, value.translation.width)) }
                    }
                    .onEnded { value in
                        let open = value.predictedEndTranslation.width > width / 2
                        withAnimation(drawerAnimation) {
                            dragOffset = 0
                            if open { sidebarShown = true }
                        }
                        if open { endEditing() }
                    }
            )
            .allowsHitTesting(!sidebarShown)
            .accessibilityHidden(true)
            .accessibilityIdentifier("ios.sidebar.edge")
    }

    /// Dragging the open drawer to the left closes it; a mostly vertical drag is the list's scroll and is left alone.
    private func closeDrag(width: CGFloat) -> some Gesture {
        DragGesture(minimumDistance: 12)
            .onChanged { value in
                guard sidebarShown, abs(value.translation.width) > abs(value.translation.height) else { return }
                dragOffset = min(0, value.translation.width)
            }
            .onEnded { value in
                let close = sidebarShown && dragOffset < 0 && value.predictedEndTranslation.width < -width / 3
                withAnimation(drawerAnimation) {
                    dragOffset = 0
                    if close { sidebarShown = false }
                }
            }
    }

    private var drawerAnimation: Animation? { reduceMotion ? nil : .snappy(duration: 0.28) }

    private func setSidebar(_ shown: Bool) {
        if shown { endEditing() }
        withAnimation(drawerAnimation) {
            if sizeClass == .regular { columnShown = shown } else { sidebarShown = shown }
        }
    }

    /// A choice in the sidebar closes the drawer; the iPad's column stays.
    private func closeDrawer() {
        guard sizeClass != .regular, sidebarShown else { return }
        withAnimation(drawerAnimation) { sidebarShown = false }
    }

    /// The keyboard goes down while the sidebar is opened over a page being typed in.
    private func endEditing() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }

    /// The drawer leaves a strip of the page in view to tap back to it.
    private static func drawerWidth(in available: CGFloat) -> CGFloat {
        min(available - 56, 340)
    }

    // MARK: Detail

    private var detail: some View {
        NavigationStack {
            IOSDetail(state: state, models: models)
                .navigationTitle(pageTitle)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { toolbar }
        }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarLeading) {
            Button("Sidebar", systemImage: "sidebar.left") {
                setSidebar(sizeClass == .regular ? !columnShown : !sidebarShown)
            }
            .accessibilityIdentifier("ios.sidebar.toggle")
            Button("Back", systemImage: "chevron.left") { state.navigation.goBack() }
                .disabled(!state.navigation.canGoBack)
                .accessibilityIdentifier("ios.back")
            Button("Forward", systemImage: "chevron.right") { state.navigation.goForward() }
                .disabled(!state.navigation.canGoForward)
                .accessibilityIdentifier("ios.forward")
        }
        if let pageID = state.navigation.selectedID {
            ToolbarItemGroup(placement: .topBarTrailing) {
                FavoriteToolbarButton(actions: models.actions, pageID: pageID)
                PageToolbarMenu(
                    actions: models.actions, pageID: pageID, backlinkCount: models.backlinks.backlinks.count,
                    onBacklinks: { state.backlinksOpen = true },
                    onGraph: {}
                )
                .accessibilityIdentifier("ios.page.menu")
                .popover(isPresented: Binding(get: { state.backlinksOpen }, set: { state.backlinksOpen = $0 })) {
                    BacklinksView(model: models.backlinks) { state.backlinksOpen = false }
                        .presentationCompactAdaptation(.popover)
                }
            }
        }
    }

    /// The page's title in the bar, with the draft being typed; a route's view has its own heading.
    private var pageTitle: String {
        guard let id = state.navigation.selectedID else { return "" }
        let title = models.sidebar.displayTitle(of: id) ?? ""
        return title.isEmpty ? String(localized: "Untitled") : title
    }
}

/// The route of the selected tab, as the Mac window's detail column shows it.
private struct IOSDetail: View {
    var state: AppState
    var models: ShellModels

    var body: some View {
        VStack(spacing: 0) {
            if let message = state.errorMessage {
                Text(message)
                    .font(.footnote)
                    .foregroundStyle(.red)
                    .padding(8)
                    .accessibilityIdentifier("main.error")
            }
            if let id = state.navigation.selectedID, let key = DailyNotes.dateKey(of: id, in: models.sidebar.tree) {
                DailyNoteBar(state: state, models: models, pageID: id, dateKey: key)
            }
            ZStack {
                // a tab that went from its page to another route keeps its page view, hidden, for its next page
                ForEach(state.tabs.loadedPageTabs) { tab in
                    let active = tab.id == state.tabs.selectedID && tab.navigation.selectedID != nil
                    pageView(for: tab, active: active)
                        .opacity(active ? 1 : 0)
                        .allowsHitTesting(active)
                        .accessibilityHidden(!active)
                        .zIndex(active ? 1 : 0)
                }
                route.zIndex(2)
            }
        }
    }

    @ViewBuilder private var route: some View {
        switch state.navigation.route {
        case .home: HomeView(state: state, models: models)
        case .tasks: TasksView(state: state, models: models)
        case .tags, .tag: TagsView(state: state, models: models, selected: state.navigation.route.selectedTag)
        case .trash: TrashView(models: models)
        case .calendar: CalendarView(state: state, models: models)
        case .inbox: InboxView(state: state, models: models)
        case .files: FilesView(models: models)
        case .graph, .templates, .htmlFile:
            // the graph, the template gallery and the HTML viewer are Mac views
            ContentUnavailableView(
                "Not on the iPhone yet", systemImage: state.navigation.route.systemImage,
                description: Text("Open this on the Mac.")
            )
        case .page: EmptyView()
        }
    }

    @ViewBuilder private func pageView(for tab: BrowserTab, active: Bool) -> some View {
        if let pageID = tab.navigation.selectedID ?? tab.host?.pageID {
            PageView(
                store: models.store,
                pageID: pageID,
                refresh: state.pageRefresh,
                isActive: active,
                shown: tab.navigation.selectedID != nil,
                onOpenPage: { id, _, _ in state.tabs.open(id) },
                onOpenTag: { tag in state.tabs.open(route: .tag(tag)) },
                onOpenToday: { date in state.openDay(date) },
                onTitleDraft: { id, title in state.models?.sidebar.setTitleDraft(title, for: id) },
                onSwitchEnded: { [weak tab] id, shown in
                    if shown { tab?.navigation.pageShown(id) } else { tab?.navigation.revert(to: id) }
                },
                onHost: { [weak tab] host in tab?.host = host },
                onViewState: { [weak tab] id, view in tab?.navigation.saveViewState(view, of: id) },
                viewStateFor: { [weak tab] id in tab?.navigation.takeViewState(for: id) }
            )
            // a new identity after the tab's editor was unloaded, so a closed edit flow is never shown again
            .id(state.tabs.editorID(of: tab))
            // the page runs under the navigation bar, as a scrolling page does in iOS: the web view's scroll view insets
            // its content by the bar (`env(safe-area-inset-top)` in the editor), and the bar shows the page through its
            // glass instead of a band of its own
            .ignoresSafeArea(.container, edges: .vertical)
        }
    }
}

// MARK: - Search

/// Full-text search over the vault, and the pages opened last while nothing is typed: the sidebar's Search.
private struct IOSSearchView: View {
    var models: ShellModels
    var open: (PageID) -> Void
    @State private var query = ""

    var body: some View {
        List {
            let recents = models.sidebar.recentIDs.compactMap { models.sidebar.tree.node($0) }
            if query.allSatisfy(\.isWhitespace), !recents.isEmpty {
                Section("Recent") {
                    ForEach(recents) { node in
                        Button { open(node.id) } label: {
                            Label {
                                Text(node.title.isEmpty ? String(localized: "Untitled") : node.title).foregroundStyle(.primary)
                            } icon: {
                                PageGlyph(icon: node.icon, kind: node.kind)
                            }
                        }
                        .tint(.primary)
                    }
                }
            } else if !query.allSatisfy(\.isWhitespace) {
                ForEach(models.search.results) { hit in
                    Button { open(hit.pageID) } label: { SearchHitRow(hit: hit) }
                        .tint(.primary)
                }
            }
        }
        .listStyle(.insetGrouped)
        .overlay {
            if models.search.hasNoResults {
                ContentUnavailableView.search(text: query)
            } else if let message = models.search.errorMessage {
                ContentUnavailableView("Search failed", systemImage: "exclamationmark.triangle", description: Text(message))
            }
        }
        .navigationTitle("Search")
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Pages and text")
        .onChange(of: query) { _, text in models.search.setQuery(text.trimmingCharacters(in: .whitespaces)) }
        .onDisappear { models.search.setQuery("") }
        .accessibilityIdentifier("ios.search")
    }
}

private struct SearchHitRow: View {
    var hit: SearchHit
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 8) {
                PageGlyph(icon: hit.icon, kind: .page)
                Text(hit.title.isEmpty ? String(localized: "Untitled") : hit.title)
                    .font(.body.weight(.medium))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
            }
            if !hit.path.isEmpty {
                Text(hit.path.joined(separator: " / "))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            if let snippet = hit.snippet {
                (Text(snippet.before) + Text(snippet.match).bold().foregroundStyle(accent) + Text(snippet.after))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 2)
    }
}

/// A page's own icon (an emoji) or a symbol for its kind, sized with the text.
private struct PageGlyph: View {
    var icon: String?
    var kind: PageKind

    var body: some View {
        Group {
            if let icon = PageIcon.own(icon) {
                Text(icon)
            } else {
                Image(systemName: symbol).foregroundStyle(.secondary)
            }
        }
        .frame(minWidth: 24)
    }

    private var symbol: String {
        switch kind {
        case .journal: "calendar"
        case .database: "tablecells"
        case .page, .templates, .canvas: "doc.text"
        }
    }
}
