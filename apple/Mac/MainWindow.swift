import SwiftUI

// New in Basa: the Mac window of the read side. Sidebar column: the vault row (the vault menu, Search and the New page
// menu), the sidebar (the four destinations, Favorites, Pages with Sort and +) and the footer (Settings, Tags, Graph,
// Templates, Trash, the sync mark). Detail column: the route `Navigation` holds, Home, a page (editor) or the graph. The toolbar is
// one compact row: Back and Forward, the tabs (the selected one shows the page's path, `TabStrip`), New Tab, then on a
// page its save state (from `PageView`), the star and ⋯, whose menu has the backlinks (a popover with them) and the
// graph. Opening a vault is in the vault menu of the sidebar header. While no vault is open the window shows
// `OpenVaultView`.
// Under the toolbar a daily note shows `DailyNoteBar` (previous and next note, the month, Today); the Calendar route
// shows `CalendarView` in the detail column.
//
// With the sidebar hidden, the pointer held at the window's left edge shows it as an overlay (`SidebarPeek.swift`).
//
// Accessibility identifiers: `main.window` (the whole content), `main.split` (the open-vault layout), `main.error`,
// `toolbar.back`, `toolbar.forward`.

struct MainWindow: View {
    var state: AppState

    var body: some View {
        ZStack {
            if let models = state.models {
                VaultSplitView(state: state, models: models)
            } else {
                OpenVaultView(model: state.openVault, onImportNotion: { state.notionImportShown = true })
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("main.window")
        .vaultAccent(root: state.models?.store.vaultRoot)
        .sheet(isPresented: Binding(get: { state.notionImportShown }, set: { state.notionImportShown = $0 })) {
            NotionImportSheet(model: state.openVault)
        }
        .task { await state.start() }
    }
}

private struct VaultSplitView: View {
    var state: AppState
    var models: ShellModels
    @State private var columnVisibility = NavigationSplitViewVisibility.all
    @State private var metrics = ToolbarMetrics()
    @State private var peek = SidebarPeekModel()
    @Environment(\.openSettings) private var openSettings
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        // read here, not in the toolbar's closure: the closure is run again only when this body is, and the toolbar
        // does not follow a width that only the row's own view reads
        let rowWidth = metrics.rowWidth
        return NavigationSplitView(columnVisibility: $columnVisibility) {
            sidebarColumn
                .shellBackground(.sidebar)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: {
                    // the width of a shown sidebar, not the 0 it animates to when it is hidden
                    if !metrics.sidebarHidden, $0 > 150 { metrics.sidebarWidth = $0 }
                }
                .navigationSplitViewColumnWidth(min: 220, ideal: 280, max: 420)
        } detail: {
            detailColumn
                .shellBackground(.window)
        }
        // the selected tab names the route in the toolbar (its last part is the page); the window keeps its title for the
        // Window menu and Mission Control
        .navigationTitle(windowTitle)
        .toolbar(removing: .title)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { metrics.windowWidth = $0 }
        .onChange(of: columnVisibility) {
            metrics.sidebarHidden = columnVisibility == .detailOnly
            peek.send(.sidebarHidden(columnVisibility == .detailOnly))
        }
        // the hidden sidebar's peek (SidebarPeek.swift): an overlay with the same sidebar column, over the detail column
        .overlay(alignment: .leading) {
            SidebarPeekLayer(peek: peek, width: metrics.sidebarWidth) { sidebarColumn }
        }
        .onAppear {
            let visibility = $columnVisibility
            peek.dock = { visibility.wrappedValue = .all }
        }
        // a window made much narrower in one step puts the row into the toolbar's "»" before the row has its new width
        .background(ToolbarOverflowWatcher(rowWidth: rowWidth))
        .accessibilityIdentifier("main.split")
        .overlay { palette }
        .overlay { htmlPreview }
        // the Trash toast, the Move To… sheet and the alert of a refused page action
        .pageActions(models.actions)
        // a new vault that was refused (its folder is not empty, ...): over the window, since the vault that is open stays
        .alert("The new vault could not be made", isPresented: Binding(
            get: { state.vaultProblem != nil }, set: { if !$0 { state.vaultProblem = nil } }
        )) {
            Button("OK") { state.vaultProblem = nil }
        } message: {
            Text(state.vaultProblem ?? "")
        }
        // "Browse templates…" of a new page: the template picker, whose choice fills that page
        .sheet(item: Binding(get: { state.applyRequest }, set: { state.applyRequest = $0 })) { request in
            ApplyTemplateSheet(state: state, models: models, pageID: request.pageID)
        }
        // The ⋯ menu shows the number of backlinks, so the model follows the page even while the popover is closed.
        .task(id: state.navigation.selectedID) { await models.backlinks.showSelected() }
        // a tab's route changed (sidebar, links, Back): the stored tabs and the loaded editors follow
        .onChange(of: state.navigation.route) {
            state.tabs.routesChanged()
            state.htmlPreview = nil
            // a row or a destination of the peeked sidebar was chosen
            peek.send(.picked)
        }
        // the palette (the peeked sidebar's Search icon) takes the focus: the panel goes
        .onChange(of: state.palette != nil) { if state.palette != nil { peek.send(.picked) } }
        .toolbar {
            ToolbarItem(placement: .navigation) {
                ToolbarRow(state: state, models: models, width: rowWidth)
            }
            .sharedBackgroundVisibility(.hidden)
        }
    }

    /// The window's title: the page's title, with the draft being typed in its editor, or the name of the route.
    private var windowTitle: String {
        switch state.navigation.route {
        case .home, .graph, .tasks, .tags, .tag, .trash, .calendar, .inbox, .templates, .files, .htmlFile: state.navigation.route.title ?? "Basa"
        case .page(let id): models.sidebar.displayTitle(of: id).flatMap { $0.isEmpty ? nil : $0 } ?? "Basa"
        }
    }

    /// The sidebar column: the vault row (its Search icon opens the palette), the sidebar and the footer. The first
    /// templates of the vault are read for the New page menu, and again when the pages change.
    private var sidebarColumn: some View {
        VStack(spacing: 0) {
            SidebarHeader(
                vaultName: models.store.vaultRoot?.lastPathComponent ?? "Basa",
                vaultURL: models.store.vaultRoot,
                appearances: state.vaultAppearances,
                recents: RecentVaultItem.items(state.openVault.recentPaths.filter { $0 != state.openVault.currentPath },
                                               alongside: state.openVault.currentPath),
                onOpenVault: { path in Task { await state.switchVault(to: path) } },
                onNewVault: { Task { await state.newVault() } },
                onImportNotion: { state.notionImportShown = true },
                onForgetVault: { state.openVault.forget(path: $0) },
                appearanceShown: Binding(get: { state.vaultAppearanceShown }, set: { state.vaultAppearanceShown = $0 }),
                onSearch: { state.showPalette() },
                templates: models.templates.index.pageTemplates,
                onNew: { state.perform($0) },
                onUseTemplate: { state.useTemplate(.vault($0.id)) }
            )
            // a pick in the peeked sidebar hides it even when the route stays (the row of the page already shown)
            SidebarView(models: models, onNewPage: { state.createPage(under: $0) }, onPick: { peek.send(.picked) })
            SidebarFooter(models: models)
        }
        .task(id: models.sidebar.tree.nodes.count) { await models.templates.reload() }
        // a recent vault whose folder was deleted or moved meanwhile leaves the list when the app comes back
        .onAppear { state.openVault.refreshRecents() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            state.openVault.refreshRecents()
        }
    }

    @ViewBuilder private var detailColumn: some View {
        VStack(spacing: 0) {
            if let message = state.errorMessage {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(8)
                    .accessibilityIdentifier("main.error")
            }
            // what the repeating templates just made (or could not make), and why no reminder fires when notifications are off
            if let notice = state.repeatNotice ?? ReminderScheduler.shared.notice {
                Text(notice)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding(8)
                    .accessibilityIdentifier("main.notice")
            }
            if let id = state.navigation.selectedID, let key = DailyNotes.dateKey(of: id, in: models.sidebar.tree) {
                DailyNoteBar(state: state, models: models, pageID: id, dateKey: key)
            }
            ZStack {
                // the page views of the loaded tabs stay, hidden, so a tab shows its page again at once, and a tab that
                // went from its page to Home or another route opens its next page in the same web view
                ForEach(state.tabs.loadedPageTabs) { tab in
                    let active = tab.id == state.tabs.selectedID && tab.navigation.selectedID != nil
                    pageView(for: tab, active: active)
                        .opacity(active ? 1 : 0)
                        .allowsHitTesting(active)
                        .accessibilityHidden(!active)
                        .zIndex(active ? 1 : 0)
                }
                switch state.navigation.route {
                case .home: HomeView(state: state, models: models).zIndex(2)
                case .graph: GraphView(model: models.graph).zIndex(2)
                case .tasks: TasksView(state: state, models: models).zIndex(2)
                case .tags, .tag: TagsView(state: state, models: models, selected: state.navigation.route.selectedTag).zIndex(2)
                case .trash: TrashView(models: models).zIndex(2)
                case .calendar: CalendarView(state: state, models: models).zIndex(2)
                case .inbox: InboxView(state: state, models: models).zIndex(2)
                case .templates: TemplatesView(state: state, models: models).zIndex(2)
                case .files: FilesView(models: models).zIndex(2)
                case .htmlFile(let path):
                    // a new view for each file: the web view belongs to one file
                    HtmlFileView(path: path, vaultRoot: models.store.vaultRoot).id(path).zIndex(2)
                case .page: EmptyView()
                }
            }
            // A native scroll view (Home, Tasks, Inbox, Tags, Calendar, Trash) extends under the toolbar and only insets its
            // content, so scrolled content showed through the tab row, whose shared background is hidden. The routes stop
            // at the toolbar's bottom edge, as a page's web view does.
            .clipped()
            // the slide of Back and Forward (trackpad swipe, side buttons, ⌘[ ⌘]) covers the page area only
            .swipeNavigationOverlay()
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { metrics.detailWidth = $0 }
    }

    @ViewBuilder private func pageView(for tab: BrowserTab, active: Bool) -> some View {
        // a parked tab's page view keeps the page it showed last (it is not opened again until the tab shows a page)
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
                onHost: { [weak tab, weak tabs = state.tabs] host in
                    tab?.host = host
                    host.session.onOpenPageInNewTab = { [weak tabs] id in tabs?.newTab(.page(id)) }
                },
                onViewState: { [weak tab] id, view in tab?.navigation.saveViewState(view, of: id) },
                viewStateFor: { [weak tab] id in tab?.navigation.takeViewState(for: id) },
                onOpenHtmlFile: { path in
                    // the user asked for a preview over the window, as a long press shows a link's page:
                    // the page stays where it was under it, and the preview's Open in Tab gives the file a tab of its own
                    guard HtmlFileLocation.resolve(path, in: models.store.vaultRoot) != nil else { return false }
                    state.htmlPreview = path
                    return true
                }
            )
            // a new identity after the tab's editor was unloaded, so a closed edit flow is never shown again
            .id(state.tabs.editorID(of: tab))
        }
    }

    /// The overlay stays in the hierarchy while `state.palette` is `nil` so the removal transitions can play: the
    /// backdrop fades, the panel scales from 0.96 and fades (only fades with Reduce Motion), and the other way round
    /// on close. The animation is tied to whether the palette is shown, so a new request while it is open does not
    /// replay it, and it covers this overlay only.
    @ViewBuilder private var palette: some View {
        ZStack(alignment: .top) {
            if let request = state.palette {
                Color.black.opacity(0.12)
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture { state.palette = nil }
                    .transition(.opacity)
                SearchPalette(state: state, models: models, request: request, commands: paletteCommands)
                    .padding(.top, 64)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.96, anchor: .top)))
            }
        }
        .animation(.easeOut(duration: 0.18), value: state.palette != nil)
        // the closing palette no longer takes clicks, so the window answers at once
        .allowsHitTesting(state.palette != nil)
    }

    /// The preview of an `.html` file over the window, shown and hidden like the palette: the backdrop fades, the panel
    /// grows from 0.94 and fades (only fades with Reduce Motion). A click on the backdrop, Esc or the close button ends it.
    @ViewBuilder private var htmlPreview: some View {
        ZStack {
            if let path = state.htmlPreview {
                Color.black.opacity(0.18)
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture { state.htmlPreview = nil }
                    .transition(.opacity)
                HtmlFilePreview(
                    path: path,
                    vaultRoot: models.store.vaultRoot,
                    onOpenInTab: {
                        state.htmlPreview = nil
                        state.tabs.newTab(.htmlFile(path))
                    },
                    onClose: { state.htmlPreview = nil }
                )
                .padding(.horizontal, 24)
                .padding(.vertical, 16)
                .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.94)))
            }
        }
        .animation(.snappy(duration: 0.24), value: state.htmlPreview)
        .allowsHitTesting(state.htmlPreview != nil)
    }

    /// The commands of the palette, as in the menus. The "Go to" entries are the screens the sidebar reaches with an icon.
    private var paletteCommands: [PaletteCommand] {
        let tabs = state.tabs
        let navigation = state.navigation
        func goTo(_ id: String, _ name: String, _ systemImage: String, _ shortcut: AppShortcut? = nil, listedByDefault: Bool = false,
                  run: @escaping () -> Void) -> PaletteCommand {
            PaletteCommand(id: id, title: String(localized: "Go to \(name)"), systemImage: systemImage, shortcut: shortcut?.display, goTo: true,
                           listedByDefault: listedByDefault, run: run)
        }
        var commands = [
            PaletteCommand(id: "newPage", title: String(localized: "New Page"), systemImage: "square.and.pencil", shortcut: AppShortcut.newPage.display) {
                state.createPage()
            },
            PaletteCommand(id: "newTab", title: String(localized: "New Tab"), systemImage: "plus.square.on.square", shortcut: AppShortcut.newTab.display) {
                tabs.newTab()
            },
            PaletteCommand(id: "closeTab", title: String(localized: "Close Tab"), systemImage: "xmark.square", shortcut: AppShortcut.closeTab.display) {
                Task { await tabs.closeSelected() }
            },
            goTo("home", String(localized: "Home"), Route.home.systemImage, .home) { navigation.show(.home) },
            goTo("today", String(localized: "Today's Note"), AppState.NewItem.today.systemImage, .today, listedByDefault: true) { state.openToday() },
            goTo("tasks", String(localized: "Tasks"), Route.tasks.systemImage, .tasks) { navigation.show(.tasks) },
            goTo("inbox", String(localized: "Inbox"), Route.inbox.systemImage, .inbox) { navigation.show(.inbox) },
            goTo("calendar", String(localized: "Calendar"), Route.calendar.systemImage, .calendar) { navigation.show(.calendar) },
            goTo("graph", String(localized: "Graph"), Route.graph.systemImage, .graph, listedByDefault: true) { navigation.show(.graph) },
            goTo("tags", String(localized: "Tags"), Route.tags.systemImage, listedByDefault: true) { navigation.show(.tags) },
            goTo("templates", String(localized: "Templates"), Route.templates.systemImage, listedByDefault: true) { navigation.show(.templates) },
            goTo("files", String(localized: "Files"), Route.files.systemImage, listedByDefault: true) { navigation.show(.files) },
            goTo("trash", String(localized: "Trash"), Route.trash.systemImage, listedByDefault: true) { navigation.show(.trash) },
        ]
        commands += TemplatePaletteCommands.make(state: state)
        if tabs.canReopen {
            commands.append(PaletteCommand(id: "reopenTab", title: String(localized: "Reopen Closed Tab"), systemImage: "arrow.uturn.backward",
                                           shortcut: AppShortcut.reopenClosedTab.display) { tabs.reopenClosed() })
        }
        if navigation.canGoBack {
            commands.append(PaletteCommand(id: "back", title: String(localized: "Back"), systemImage: "chevron.left", shortcut: AppShortcut.back.display) { navigation.goBack() })
        }
        if navigation.canGoForward {
            commands.append(PaletteCommand(id: "forward", title: String(localized: "Forward"), systemImage: "chevron.right", shortcut: AppShortcut.forward.display) {
                navigation.goForward()
            })
        }
        if navigation.selectedID != nil {
            commands.append(PaletteCommand(id: "backlinks", title: String(localized: "Show Backlinks"), systemImage: "link", shortcut: nil) {
                state.backlinksOpen = true
            })
        }
        commands.append(PaletteCommand(id: "settings", title: String(localized: "Settings"), systemImage: "gearshape", shortcut: "⌘,") { openSettings() })
        commands.append(PaletteCommand(id: "newVault", title: String(localized: "New Vault…"), systemImage: "folder.badge.plus", shortcut: nil) {
            Task { await state.newVault() }
        })
        commands.append(PaletteCommand(id: "openVault", title: String(localized: "Open Vault…"), systemImage: "folder", shortcut: AppShortcut.openVault.display) {
            Task { await state.switchVault(to: nil) }
        })
        return commands
    }
}

/// The widths the toolbar row needs, which change with the window, the sidebar and the detail column.
///
/// A toolbar item has a width of its own, and the toolbar follows it only when the window's body runs again with a new
/// value, so `VaultSplitView` reads `rowWidth` in its body and hands it to the row. A toolbar item that does not fit is also
/// moved into the "»" overflow menu and stays there until the window is resized again, and the detail column's measured
/// width follows a resize one frame late, so a sidebar that is shown again (the detail column loses its 280 pt at once)
/// would drop the row. The width is therefore the smaller of what the detail column measures and what the window less the
/// sidebar leaves: the sidebar's width is taken off as soon as it is shown, and added back only when the detail column
/// has measured the room.
@MainActor @Observable
final class ToolbarMetrics {
    var windowWidth: CGFloat = 1280
    var sidebarWidth: CGFloat = 280
    var detailWidth: CGFloat = 1000
    var sidebarHidden = false

    /// What the system toolbar keeps of the width around the row.
    nonisolated static let reserve: CGFloat = 28
    /// The traffic lights and the sidebar button, while the sidebar is hidden and the detail column reaches the
    /// window's left edge.
    nonisolated static let hiddenSidebarReserve: CGFloat = 120
    nonisolated static let minimum: CGFloat = 200

    var rowWidth: CGFloat {
        Self.rowWidth(window: windowWidth, sidebar: sidebarWidth, detail: detailWidth, sidebarHidden: sidebarHidden)
    }

    nonisolated static func rowWidth(window: CGFloat, sidebar: CGFloat, detail: CGFloat, sidebarHidden: Bool) -> CGFloat {
        let kept = reserve + (sidebarHidden ? hiddenSidebarReserve : 0)
        return max(min(detail - kept, window - (sidebarHidden ? 0 : sidebar) - kept), minimum)
    }
}

/// The detail column's toolbar row: Back, Forward, the tabs and New Tab, then on a page its save state, the star and ⋯.
/// Backlinks and the graph are in the ⋯ menu (and ⇧⌘G). One toolbar item holds the whole row: without the system title
/// nothing in the toolbar is flexible and a `ToolbarSpacer(.flexible)` did not push the trailing buttons right, so the
/// row takes the width `ToolbarMetrics` gives it and lays itself out. A view of its own so that it observes the models
/// itself: the toolbar's content closure is not tracked as the window's body is.
private struct ToolbarRow: View {
    var state: AppState
    var models: ShellModels
    var width: CGFloat

    /// The room for the save state at the right end of the row.
    private static let statusSlot: CGFloat = 104

    var body: some View {
        HStack(spacing: 4) {
            Button { state.navigation.goBack() } label: { Image(systemName: "chevron.left") }
                .toolbarIconButton()
                .help("Back")
                .accessibilityLabel("Back")
                .disabled(!state.navigation.canGoBack)
                .accessibilityIdentifier("toolbar.back")
            Button { state.navigation.goForward() } label: { Image(systemName: "chevron.right") }
                .toolbarIconButton()
                .help("Forward")
                .accessibilityLabel("Forward")
                .disabled(!state.navigation.canGoForward)
                .accessibilityIdentifier("toolbar.forward")
            TabStrip(tabs: state.tabs, sidebar: models.sidebar)
                .padding(.leading, 6)
            if let pageID = state.navigation.selectedID {
                Group {
                    if let status = selectedStatus {
                        PageSaveIndicator(status: status, fileURL: models.actions.fileURL(of: pageID))
                    }
                }
                .frame(width: Self.statusSlot, alignment: .trailing)
                FavoriteToolbarButton(actions: models.actions, pageID: pageID)
                PageToolbarMenu(
                    actions: models.actions, pageID: pageID, backlinkCount: models.backlinks.backlinks.count,
                    onBacklinks: { state.backlinksOpen.toggle() },
                    onGraph: { state.navigation.toggleGraph() }
                )
                .popover(isPresented: Binding(get: { state.backlinksOpen }, set: { state.backlinksOpen = $0 })) {
                    BacklinksView(model: models.backlinks) { state.backlinksOpen = false }
                }
            }
        }
        .frame(width: width, height: 28)
    }

    /// The save state of the selected tab's page, `nil` on Home and the graph and before its editor exists.
    private var selectedStatus: PageStatusBar? {
        let tab = state.tabs.selected
        _ = tab.hostGeneration
        guard tab.navigation.selectedID != nil else { return nil }
        return tab.host?.features.compactMap { $0 as? PageStatusBar }.first
    }
}
