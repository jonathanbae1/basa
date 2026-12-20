import SwiftUI

struct BasaShell: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.layoutDirection) private var direction
    @State private var drawerOpen = false
    @State private var keyboardVisible = false
    @State private var expanded: Set<String> = []
    @State private var drawerSlide: CGFloat = 0
    @State private var historySlide: CGFloat = 0
    @State private var headerHeight: CGFloat = 0
    @State private var dockHeight: CGFloat = 0
    @Namespace private var captureSource

    private var sign: CGFloat { direction == .rightToLeft ? -1 : 1 }
    private var settle: Animation? { reduceMotion ? nil : .snappy(duration: 0.26) }
    private var showsDock: Bool {
        if keyboardVisible { return false }
        if case .page = workspace.route { return true }
        return !workspace.route.isDetail
    }

    var body: some View {
        @Bindable var workspace = workspace
        GeometryReader { proxy in
            let width = max(1, min(390, proxy.size.width - 56))
            let position = min(width, max(0, (drawerOpen ? width : 0) + drawerSlide))
            let progress = position / width
            ZStack(alignment: .leading) {
                Color(uiColor: .secondarySystemBackground).ignoresSafeArea()
                if drawerOpen || drawerSlide != 0 {
                    WorkspaceDrawer(expanded: $expanded, reveal: progress, close: closeDrawer)
                        .frame(width: width)
                        .allowsHitTesting(drawerOpen)
                        .accessibilityHidden(!drawerOpen)
                        .transition(.opacity)
                }
                if historySlide != 0 {
                    ShellSymbol(historySlide > 0 ? "chevron.backward" : "chevron.forward")
                        .frame(maxWidth: .infinity, alignment: historySlide > 0 ? .leading : .trailing)
                        .accessibilityHidden(true)
                }
                surface(insets: proxy.safeAreaInsets, visibility: max(0, 1 - progress * 4))
                    .background(Color(uiColor: .systemBackground).ignoresSafeArea())
                    .overlay { Color.black.opacity(0.48 * progress).ignoresSafeArea().allowsHitTesting(false) }
                    .allowsHitTesting(!drawerOpen)
                    .accessibilityHidden(drawerOpen)
                    .offset(x: sign * (position + historySlide))
                if drawerOpen {
                    Button(action: closeDrawer) {
                        Color.clear.contentShape(Rectangle())
                    }
                    .accessibilityLabel("Close menu")
                    .accessibilityIdentifier("shell.closeMenu")
                    .frame(width: proxy.size.width - width)
                    .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .contentShape(Rectangle())
            .gesture(ShellPan(drawerOpen: drawerOpen, sign: sign, width: proxy.size.width,
                              route: workspace.route, canGoBack: workspace.canGoBack,
                              canGoForward: workspace.canGoForward, navigating: workspace.navigating) {
                action, distance, velocity, phase in
                let isDrawer = action == .open || action == .close
                let extent = isDrawer ? width : proxy.size.width
                let toward: CGFloat = action == .close || action == .forward ? -1 : 1
                let travel = max(0, distance * toward)
                if phase == .changed || phase == .began {
                    guard !reduceMotion else { return }
                    if isDrawer { drawerSlide = toward * travel }
                    else { historySlide = toward * min(travel, extent) * 0.42 }
                    return
                }
                let commit = phase == .ended && !workspace.navigating && travel > 20
                    && travel + toward * velocity * 0.15 > extent * 0.38
                withAnimation(settle) {
                    drawerSlide = 0
                    historySlide = 0
                    guard commit else { return }
                    switch action {
                    case .open: openDrawer()
                    case .close: closeDrawer()
                    case .back: workspace.back()
                    case .forward: workspace.forward()
                    }
                    Feedback.snap()
                }
            })
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
            guard !workspace.showCapture else { return }
            keyboardVisible = true
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
            keyboardVisible = false
        }
        .onChange(of: workspace.route) { closeDrawer() }
        .onChange(of: workspace.showCapture) { if workspace.showCapture { closeDrawer() } }
        .sheet(isPresented: $workspace.showCapture) {
            if reduceMotion || !showsDock { CaptureView() }
            else { CaptureView().navigationTransition(.zoom(sourceID: "capture", in: captureSource)) }
        }
    }

    // Native destinations transition independently. Every page shares the same mounted editor.
    private var destinationID: Route? {
        if case .page = workspace.route { return nil }
        return workspace.route
    }

    private func surface(insets: EdgeInsets, visibility: CGFloat) -> some View {
        ZStack {
            content(insets: insets)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .id(destinationID)
                .transition(reduceMotion ? .opacity : .push(from: workspace.wentBack ? .leading : .trailing))
        }
        .animation(reduceMotion ? .easeOut(duration: 0.14) : settle, value: destinationID)
        .safeAreaInset(edge: .top, spacing: 0) {
            ShellHeader(openDrawer: openDrawer)
                .opacity(visibility)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { headerHeight = $0 }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if showsDock {
                ShellDock(captureSource: captureSource)
                    .opacity(visibility)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { dockHeight = $0 }
            }
        }
    }

    @ViewBuilder private func content(insets: EdgeInsets) -> some View {
        if case let .page(id) = workspace.route {
            // Keep one EditorHost across page changes. WebKit handles its own scroll clearance;
            // SwiftUI still shortens its viewport for the keyboard.
            let clearance = EdgeInsets(top: insets.top + headerHeight, leading: 0,
                                       bottom: keyboardVisible ? 0 : insets.bottom + dockHeight, trailing: 0)
            PageEditor(pageID: id)
                .disabled(drawerOpen || workspace.showCapture)
                .ignoresSafeArea(.container, edges: .vertical)
                .onChange(of: clearance, initial: true) {
                    workspace.chrome.setInsets(top: clearance.top, bottom: clearance.bottom)
                }
        } else {
            let route = workspace.route
            nativeContent
                .onScrollGeometryChange(for: CGFloat.self) { geometry in
                    let insets = geometry.contentInsets
                    let end = geometry.contentSize.height + insets.top + insets.bottom - geometry.containerSize.height
                    return max(0, min(end, geometry.contentOffset.y + insets.top))
                } action: { _, offset in
                    if route == workspace.route { workspace.chrome.scrolled(to: offset) }
                }
        }
    }

    @ViewBuilder private var nativeContent: some View {
        switch workspace.route {
        case .home: ShellHome()
        case .page: EmptyView() // The editor owns its scroll observation.
        case .search: ShellSearch()
        case .tasks: ShellTasks()
        case .tags: ShellTags(tag: nil)
        case .tag(let name): ShellTags(tag: name)
        case .trash: ShellTrash()
        case .inbox: InboxView()
        case .templates: StarterGallery()
        case .settings: SettingsView()
        case .history(let id): HistoryView(pageID: id)
        case .run(let id): RunView(runID: id)
        case .files: FilesView()
        }
    }

    private func openDrawer() {
        guard !drawerOpen else { return }
        if keyboardVisible {
            UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        }
        withAnimation(settle) { drawerOpen = true }
    }

    private func closeDrawer() {
        guard drawerOpen else { return }
        withAnimation(settle) { drawerOpen = false }
    }
}

extension Route {
    var isDetail: Bool {
        switch self {
        case .page, .history, .run, .settings, .tag: true
        default: false
        }
    }

    var shellTitle: String {
        switch self {
        case .home: "Basa"
        case .page: "Page"
        case .search: "Search"
        case .tasks: "Tasks"
        case .tags: "Tags"
        case let .tag(name): "#\(name)"
        case .trash: "Trash"
        case .inbox: "Inbox"
        case .templates: "Starters"
        case .settings: "Settings"
        case .history: "Page history"
        case let .run(id): AgentRun.scope(id) == nil ? "Page changes" : "Run"
        case .files: "Files"
        }
    }
}

struct ShellSymbol: View {
    let symbol: String
    init(_ symbol: String) { self.symbol = symbol }
    var body: some View {
        Image(systemName: symbol).font(.body.weight(.medium))
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            .frame(width: 44, height: 44).contentShape(Rectangle())
    }
}
