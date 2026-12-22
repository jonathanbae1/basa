import SwiftUI

struct BasaShell: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.layoutDirection) private var direction
    @State private var drawerOpen = false
    @State private var keyboard = ShellKeyboard()
    @State private var tabFrame = CGRect.zero
    @State private var preview: CGFloat?
    @State private var expanded: Set<String> = []
    @State private var drawerSlide: CGFloat = 0
    @State private var historySlide: CGFloat = 0
    @State private var headerHeight: CGFloat = 0
    @State private var dockHeight: CGFloat = 0
    @Namespace private var captureSource

    private var sign: CGFloat { direction == .rightToLeft ? -1 : 1 }
    private var settle: Animation? { reduceMotion ? nil : .snappy(duration: 0.26) }
    private var showsDock: Bool {
        if case .page = workspace.route { return true }
        return !workspace.route.isDetail
    }

    private var tabPosition: CGFloat? {
        guard let index = workspace.route.tabIndex else { return nil }
        return preview ?? CGFloat(index)
    }

    var body: some View {
        @Bindable var workspace = workspace
        GeometryReader { proxy in
            let width = max(1, min(390, proxy.size.width - 72))
            let position = min(width, max(0, (drawerOpen ? width : 0) + drawerSlide))
            let progress = position / width
            let panel = PanelShape(insets: proxy.safeAreaInsets, progress: reduceMotion ? 0 : progress)
            ZStack(alignment: .leading) {
                WorkspaceDrawer.surfaceColor.ignoresSafeArea()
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
                surface(insets: proxy.safeAreaInsets, width: proxy.size.width)
                    .background(Color(uiColor: .systemBackground).ignoresSafeArea())
                    .overlay { Color.black.opacity(0.44 * progress).ignoresSafeArea().allowsHitTesting(false) }
                    .clipShape(panel)
                    .background {
                        panel.fill(Color(uiColor: .systemBackground))
                            .shadow(color: .black.opacity(0.24 * progress), radius: 18, x: -4 * sign)
                    }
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
            .coordinateSpace(name: "shell")
            .contentShape(Rectangle())
            .gesture(ShellPan(drawerOpen: drawerOpen, sign: sign, width: proxy.size.width,
                              tabFrame: showsDock && !keyboard.obscuresDock && !workspace.chrome.compact ? tabFrame : .zero,
                              route: workspace.route, canGoBack: workspace.canGoBack,
                              canGoForward: workspace.canGoForward, navigating: workspace.navigating) {
                action, distance, velocity, phase in
                if action == .pageTabs || action == .scrub {
                    page(action, distance: distance, velocity: velocity, phase: phase, width: proxy.size.width)
                    return
                }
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
                    case .pageTabs, .scrub: return
                    }
                    Feedback.snap()
                }
            })
        }
        .background { ShellKeyboardProbe(keyboard: keyboard).ignoresSafeArea() }
        .onChange(of: workspace.route) {
            preview = nil
            closeDrawer()
        }
        .sheet(isPresented: $workspace.showSettings) {
            SettingsView()
                .presentationDetents([.fraction(0.72), .large])
                .presentationBackground(Color(uiColor: .systemGroupedBackground))
                .presentationDragIndicator(.visible)
        }
        .modifier(PageSheets())
        .sheet(item: $workspace.assistant) { request in
            AssistantSheet(request: request)
        }
        .fullScreenCover(isPresented: $workspace.showMeeting) { MeetingView().environment(workspace) }
        .onChange(of: workspace.showCapture) { if workspace.showCapture { closeDrawer() } }
        .sheet(isPresented: $workspace.showCapture) {
            if reduceMotion || !showsDock { CaptureView() }
            else { CaptureView().navigationTransition(.zoom(sourceID: "capture", in: captureSource)) }
        }
    }

    private func page(_ action: ShellPan.Action, distance: CGFloat, velocity: CGFloat,
                      phase: UIGestureRecognizer.State, width: CGFloat) {
        guard let index = workspace.route.tabIndex, width > 0 else { return }
        let start = CGFloat(index)
        let last = CGFloat(Route.tabs.count - 1)
        let scrub = action == .scrub
        let raw = scrub ? distance / max(1, tabFrame.width) * CGFloat(Route.tabs.count) - 0.5
                        : start - distance / width
        let target = min(last, max(0, raw))
        if phase == .began || phase == .changed {
            if !reduceMotion { preview = target }
            return
        }
        let projected = scrub ? target : min(start + 1, max(start - 1, target - velocity * 0.16 / width))
        let next = Int(min(last, max(0, projected)).rounded())
        withAnimation(settle) {
            preview = nil
            if phase == .ended, next != index, !workspace.navigating {
                Feedback.selection()
                workspace.go(Route.tabs[next].route)
            }
        }
    }

    // Native destinations transition independently. Every page shares the same mounted editor.
    private var destinationID: Route? {
        if case .page = workspace.route { return nil }
        return workspace.route.tabIndex == nil ? workspace.route : .home
    }

    private func surface(insets: EdgeInsets, width: CGFloat) -> some View {
        ZStack {
            content(insets: insets, width: width)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .id(destinationID)
                .transition(reduceMotion ? .opacity : .push(from: workspace.wentBack ? .leading : .trailing))
        }
        .animation(reduceMotion ? .easeOut(duration: 0.14) : settle, value: destinationID)
        .safeAreaInset(edge: .top, spacing: 0) {
            ShellHeader(position: tabPosition, openDrawer: openDrawer)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { headerHeight = $0 }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if !keyboard.obscuresDock {
                Color.clear.frame(height: dockHeight).allowsHitTesting(false)
            }
        }
        .overlay(alignment: .bottom) {
            // A running meeting stays in reach on every route, also where there is no dock.
            VStack(spacing: 0) {
                MeetingMiniBar()
                if showsDock {
                    ShellDock(captureSource: captureSource, position: tabPosition, tabFrame: $tabFrame)
                }
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { dockHeight = $0 }
            .opacity(keyboard.obscuresDock ? 0 : 1)
            .allowsHitTesting(!keyboard.obscuresDock)
            .accessibilityHidden(keyboard.obscuresDock)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: keyboard.obscuresDock)
            .frame(maxHeight: .infinity, alignment: .bottom)
            .ignoresSafeArea(.keyboard, edges: .bottom)
        }
    }

    @ViewBuilder private func content(insets: EdgeInsets, width: CGFloat) -> some View {
        if case let .page(id) = workspace.route {
            // Keep one EditorHost across page changes. WebKit handles its own scroll clearance;
            // SwiftUI still shortens its viewport for the keyboard.
            let clearance = EdgeInsets(top: insets.top + headerHeight, leading: 0,
                                       bottom: keyboard.obscuresDock ? 0 : insets.bottom + dockHeight, trailing: 0)
            PageEditor(pageID: id)
                .disabled(drawerOpen || workspace.showCapture || workspace.showSettings || workspace.showMeeting
                          || workspace.assistant != nil || workspace.pageSheet != nil)
                .ignoresSafeArea(.container, edges: .vertical)
                .onChange(of: clearance, initial: true) {
                    workspace.chrome.setInsets(top: clearance.top, bottom: clearance.bottom)
                }
        } else if let position = tabPosition {
            ZStack {
                ForEach(Route.tabs.indices, id: \.self) { index in
                    let route = Route.tabs[index].route
                    let selected = workspace.route == route
                    let distance = CGFloat(index) - position
                    nativePage(route)
                        .frame(width: width)
                        .allowsHitTesting(selected)
                        .accessibilityElement(children: .contain)
                        .accessibilityHidden(!selected)
                        .opacity(reduceMotion && !selected ? 0 : 1)
                        .offset(x: reduceMotion ? 0 : sign * width * distance)
                }
            }
            .clipped()
        } else {
            nativePage(workspace.route)
        }
    }

    private func nativePage(_ route: Route) -> some View {
        nativeContent(route)
            .onScrollGeometryChange(for: CGFloat.self) { geometry in
                let insets = geometry.contentInsets
                let end = geometry.contentSize.height + insets.top + insets.bottom - geometry.containerSize.height
                return max(0, min(end, geometry.contentOffset.y + insets.top))
            } action: { _, offset in
                if route == workspace.route { workspace.chrome.scrolled(to: offset) }
            }
    }

    @ViewBuilder private func nativeContent(_ route: Route) -> some View {
        switch route {
        case .home: ShellHome()
        case .page: EmptyView() // The editor owns its scroll observation.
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

    private func openDrawer() {
        guard !drawerOpen else { return }
        if keyboard.obscuresDock {
            UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        }
        withAnimation(settle) { drawerOpen = true }
    }

    private func closeDrawer() {
        guard drawerOpen else { return }
        withAnimation(settle) { drawerOpen = false }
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
        .presentationDragIndicator(.visible)
    }
}

/// Clip in screen coordinates, not at the safe-area boundary. The editor can
/// therefore scroll behind the glass even when the menu is closed.
private struct PanelShape: Shape {
    let insets: EdgeInsets
    var progress: CGFloat
    var animatableData: CGFloat {
        get { progress }
        set { progress = newValue }
    }

    func path(in rect: CGRect) -> Path {
        let margin = progress * 16
        let bounds = CGRect(x: rect.minX, y: rect.minY - insets.top + margin,
                            width: rect.width, height: rect.height + insets.top + insets.bottom - 2 * margin)
        return RoundedRectangle(cornerRadius: progress * 42, style: .continuous).path(in: bounds)
    }
}

extension Route {
    var isDetail: Bool {
        switch self {
        case .page, .history, .run, .tag: true
        case let .graph(focus): focus != nil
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
        case .history: "Page history"
        case let .run(id): AgentRun.scope(id) == nil ? "Page changes" : "Run"
        case .files: "Files"
        case .calendar: "Calendar"
        case .meetings: "Meetings"
        case .graph: "Graph"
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
