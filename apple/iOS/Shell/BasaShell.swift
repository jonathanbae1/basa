import SwiftUI

enum ShellTab: Hashable {
    case home, tasks, inbox, search

    var route: Route {
        switch self {
        case .home: .home
        case .tasks: .tasks
        case .inbox: .inbox
        case .search: .search
        }
    }
}

struct BasaShell: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var phase
    @State private var editors = EditorPool()
    @State private var drawerOpen = false
    // What the tab bar and the stacks show. They move as soon as they are touched, while `Workspace` commits a visit
    // only once the open page is saved. `follow` brings them back when it is refused.
    @State private var tab = ShellTab.home
    @State private var stacks: [ShellTab: [Visit]] = [:]
    @Namespace private var captureSource

    private var visible: Visit? { stacks[tab]?.last }
    private var covered: Bool {
        drawerOpen || workspace.showCapture || workspace.showSettings || workspace.showMeeting
            || workspace.assistant != nil || workspace.pageSheet != nil
    }

    var body: some View {
        @Bindable var workspace = workspace
        DrawerHost(isOpen: $drawerOpen, canOpenByEdgeSwipe: visible == nil) {
            TabView(selection: selection) {
                Tab("Home", systemImage: "house", value: ShellTab.home) { stack(.home) }
                    .accessibilityIdentifier("tab.home")
                Tab("Tasks", systemImage: "checkmark.circle", value: ShellTab.tasks) { stack(.tasks) }
                    .accessibilityIdentifier("tab.tasks")
                Tab("Inbox", systemImage: "tray", value: ShellTab.inbox) { stack(.inbox) }
                    .badge(workspace.assistantSession.edits.unread)
                    .accessibilityIdentifier("tab.inbox")
                Tab(value: ShellTab.search, role: .search) { stack(.search) }
                    .accessibilityIdentifier("tab.search")
            }
            .tabBarMinimizeBehavior(.onScrollDown)
        }
        .task(id: [workspace.generation, workspace.sync.inboxGeneration]) {
            await workspace.assistantSession.edits.load(in: workspace)
        }
        .onChange(of: workspace.path, initial: true) { follow() }
        .onChange(of: workspace.tab) { follow() }
        .onChange(of: workspace.settled) { follow() }
        .onChange(of: workspace.route) { drawerOpen = false }
        // Again at each return: the system may have ended the waiting editor in the background.
        .onChange(of: phase, initial: true) { if phase == .active { editors.warm(for: workspace) } }
        .onChange(of: workspace.events.generation) {
            let session = workspace.assistantSession
            if session.submitted?.events.isEmpty == false { session.chat.stop(in: workspace) }
            session.current.events = []
        }
        .onDisappear {
            workspace.assistantSession.stop(in: workspace)
            Task { await workspace.assistantSession.persist(in: workspace) }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didReceiveMemoryWarningNotification)) { _ in
            editors.drain()
        }
        .sheet(isPresented: $workspace.showSettings) {
            SettingsView()
                .presentationDetents([.fraction(0.72), .large])
                .presentationBackground(Color.basaCanvas)
                .presentationDragIndicator(.visible)
        }
        .modifier(PageSheets())
        .sheet(item: $workspace.assistant) { request in
            AssistantSheet(request: request)
        }
        .fullScreenCover(isPresented: $workspace.showMeeting) { MeetingView().environment(workspace) }
        .onChange(of: workspace.showCapture) { if workspace.showCapture { drawerOpen = false } }
        .sheet(isPresented: $workspace.showCapture) {
            Group {
                if reduceMotion || visible?.route.isDetail == true { CaptureView() }
                else { CaptureView().navigationTransition(.zoom(sourceID: captureID(tab, visible), in: captureSource)) }
            }
            .presentationBackground(Color.basaCanvas)
        }
    }

    private var selection: Binding<ShellTab> {
        Binding { tab } set: { next in
            tab = next
            if next != workspace.tab { workspace.go(next.route) }
        }
    }

    private func path(_ tab: ShellTab) -> Binding<[Visit]> {
        Binding { stacks[tab] ?? [] } set: { next in
            guard next != stacks[tab] ?? [] else { return }
            stacks[tab] = next
            if tab == workspace.tab { workspace.syncPopped(to: next.count) }
        }
    }

    private func follow() {
        guard !workspace.navigating else { return }
        var next = stacks
        for other in next.keys where other != workspace.tab { next[other] = [] }
        next[workspace.tab] = workspace.path
        if stacks != next { stacks = next }
        if tab != workspace.tab { tab = workspace.tab }
    }

    private func stack(_ tab: ShellTab) -> some View {
        NavigationStack(path: path(tab)) {
            screen(tab.route)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) { ShellMenuButton(openDrawer: openDrawer) }
                    captureItem(tab, nil)
                }
                .navigationDestination(for: Visit.self) { visit in
                    if case let .page(id) = visit.route {
                        ShellPage(visit: visit, pageID: id, editors: editors, covered: covered, openDrawer: openDrawer)
                    } else {
                        screen(visit.route)
                            .toolbar {
                                ToolbarItem(placement: .topBarLeading) {
                                    ShellLocationButton(pageID: nil, openDrawer: openDrawer)
                                }
                                if !visit.route.isDetail { captureItem(tab, visit) }
                            }
                    }
                }
        }
        .modifier(MeetingBar())
    }

    private func screen(_ route: Route) -> some View {
        content(route)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.basaCanvas)
            .shellTitle(route.shellTitle)
    }

    @ViewBuilder private func content(_ route: Route) -> some View {
        switch route {
        case .home: ShellHome()
        case .page: EmptyView() // `ShellPage` shows it.
        case .search: ShellSearch()
        case .tasks: ShellTasks()
        case .tags: ShellTags(tag: nil)
        case .tag(let name): ShellTags(tag: name)
        case .trash: ShellTrash()
        case .inbox: InboxView()
        case .templates: StarterGallery()
        case .history(let id): HistoryView(pageID: id)
        case .run(let id): RunView(runID: id)
        case .files: FilesView()
        case .calendar: CalendarView()
        case .meetings: MeetingsView()
        case .graph(let focus): ShellGraph(focus: focus)
        }
    }

    /// Several screens stay mounted, each with its own button for the capture sheet to grow from.
    private func captureID(_ tab: ShellTab, _ visit: Visit?) -> String {
        "capture." + (visit?.id.uuidString ?? "\(tab)")
    }

    private func captureItem(_ tab: ShellTab, _ visit: Visit?) -> some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) { ShellCaptureButton() }
            .matchedTransitionSource(id: captureID(tab, visit), in: captureSource)
    }

    private func openDrawer() { drawerOpen = true }
}

private struct ShellPage: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let visit: Visit
    let pageID: String
    let editors: EditorPool
    let covered: Bool
    let openDrawer: () -> Void
    @State private var editingFolderNote = false

    var body: some View {
        let page = workspace.page(pageID)
        let title = page?.title ?? String(localized: "Page")
        let isFolder = page?.isFolder == true
        let isCurrent = workspace.current == visit
        // A task to show is in the folder's own page, not in its overview.
        let revealing = isFolder && isCurrent && workspace.revealTask?.pageID == pageID
        // Not `disabled`: that would dim the page while the next one slides over it.
        let interactive = !covered && isCurrent
        Group {
            if isFolder && !editingFolderNote && !revealing {
                FolderOverview(pageID: pageID, openAsPage: { editFolderNote() })
                    .onAppear { closeEditor() }
            } else {
                PageEditor(visit: visit, pageID: pageID, title: title, editors: editors, interactive: interactive)
            }
        }
        .allowsHitTesting(interactive)
        .shellTitle(title)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) { ShellLocationButton(pageID: pageID, openDrawer: openDrawer) }
            if isFolder && editingFolderNote {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        withAnimation(fade) { editingFolderNote = false }
                    } label: {
                        Label("Folder overview", systemImage: "folder")
                    }
                    .accessibilityIdentifier("folder.overview")
                }
            }
            PageActions(pageID: pageID)
        }
        .onChange(of: revealing, initial: true) { if revealing { editingFolderNote = true } }
    }

    private var fade: Animation? { reduceMotion ? nil : .easeOut(duration: 0.2) }

    private func editFolderNote() {
        // The editor that the overview replaced is still being saved.
        guard !workspace.navigating else { return }
        withAnimation(fade) { editingFolderNote = true }
    }

    /// The overview may have replaced this page's editor. When its edits cannot be saved, the editor comes back.
    private func closeEditor() {
        guard workspace.editor?.visit == visit.id else { return }
        Task {
            if await !workspace.closeEditor(of: visit) { editingFolderNote = true }
        }
    }
}

/// A running meeting stays in reach above the tab bar on every screen. The keyboard covers it.
private struct MeetingBar: ViewModifier {
    @State private var height: CGFloat = 0

    func body(content: Content) -> some View {
        content
            .safeAreaInset(edge: .bottom, spacing: 0) {
                Color.clear.frame(height: height).allowsHitTesting(false)
            }
            .overlay(alignment: .bottom) {
                MeetingMiniBar()
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
                    .frame(maxHeight: .infinity, alignment: .bottom)
                    .ignoresSafeArea(.keyboard, edges: .bottom)
            }
    }
}

private struct AssistantSheet: View {
    @Environment(\.dismiss) private var dismiss
    let request: AssistantRequest

    var body: some View {
        NavigationStack {
            AssistantView(pageID: request.pageID, selection: request.selection, prompt: request.prompt)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Close") { dismiss() }.accessibilityIdentifier("assistant.close")
                    }
                }
        }
        .presentationBackground(Color.basaCanvas)
        .presentationDragIndicator(.visible)
    }
}

extension Route {
    var tab: ShellTab? {
        switch self {
        case .home: .home
        case .tasks: .tasks
        case .inbox: .inbox
        case .search: .search
        default: nil
        }
    }

    var isDetail: Bool {
        switch self {
        case .page, .history, .run, .tag: true
        case let .graph(focus): focus != nil
        default: false
        }
    }

    var shellTitle: String {
        switch self {
        case .home: String(localized: "Home")
        case .page: String(localized: "Page")
        case .search: String(localized: "Search")
        case .tasks: String(localized: "Tasks")
        case .tags: String(localized: "Tags")
        case let .tag(name): "#\(name)"
        case .trash: String(localized: "Trash")
        case .inbox: String(localized: "Inbox")
        case .templates: String(localized: "Starters")
        case .history: String(localized: "Page history")
        case let .run(id): AgentRun.scope(id) == nil ? String(localized: "Page changes") : String(localized: "Run")
        case .files: String(localized: "Files")
        case .calendar: String(localized: "Calendar")
        case .meetings: String(localized: "Meetings")
        case .graph: String(localized: "Graph")
        }
    }
}
