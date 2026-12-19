import SwiftUI

struct BasaShell: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.layoutDirection) private var direction
    @State private var drawerOpen = false
    @State private var keyboardVisible = false
    @State private var expanded: Set<String> = []
    @State private var slide: CGFloat = 0
    @Namespace private var tabSelection

    private var sign: CGFloat { direction == .rightToLeft ? -1 : 1 }
    private var settle: Animation { reduceMotion ? .easeOut(duration: 0.14) : .snappy(duration: 0.26) }

    var body: some View {
        @Bindable var workspace = workspace
        GeometryReader { proxy in
            let width = max(1, min(390, proxy.size.width - 56))
            let position = min(width, max(0, (drawerOpen ? width : 0) + slide))
            let progress = position / width
            let chrome = max(0, 1 - progress * 4)
            ZStack(alignment: .leading) {
                Color(uiColor: .secondarySystemBackground).ignoresSafeArea()
                if drawerOpen || slide != 0 {
                    WorkspaceDrawer(expanded: $expanded, reveal: progress, close: closeDrawer)
                        .frame(width: width)
                        .allowsHitTesting(drawerOpen)
                        .accessibilityHidden(!drawerOpen)
                        .transition(.opacity)
                }
                VStack(spacing: 0) {
                    header.opacity(chrome)
                    content.frame(maxWidth: .infinity, maxHeight: .infinity)
                        .safeAreaInset(edge: .bottom, spacing: 0) {
                            if !keyboardVisible && !workspace.route.isDetail {
                                dock.opacity(chrome)
                                    .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                            }
                        }
                }
                .background(Color(uiColor: .systemBackground))
                .overlay { Color.black.opacity(0.48 * progress).allowsHitTesting(false) }
                .clipShape(.rect(cornerRadius: progress * 26, style: .continuous))
                .scaleEffect(x: 1, y: reduceMotion ? 1 : 1 - 0.035 * progress)
                .background(Color(uiColor: .systemBackground).ignoresSafeArea().opacity(1 - progress))
                .allowsHitTesting(!drawerOpen)
                .accessibilityHidden(drawerOpen)
                .offset(x: sign * position)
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
            .gesture(DrawerPan(open: drawerOpen, sign: sign, container: proxy.size.width, route: workspace.route) { distance, velocity, phase in
                let travel = distance * sign
                if phase == .changed || phase == .began {
                    if !reduceMotion { slide = travel }
                    return
                }
                let intent = (travel + sign * velocity * 0.15) * (drawerOpen ? -1 : 1)
                let commit = phase == .ended && abs(travel) > 20 && intent > width * 0.38
                withAnimation(reduceMotion ? nil : settle) {
                    slide = 0
                    if commit {
                        if drawerOpen { closeDrawer() } else { openDrawer() }
                    }
                }
                if commit { Feedback.selection() }
            })
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
            withAnimation(.easeOut(duration: 0.16)) { keyboardVisible = true }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
            withAnimation(.easeOut(duration: 0.16)) { keyboardVisible = false }
        }
        .onChange(of: workspace.route) { closeDrawer() }
        .onChange(of: workspace.showCapture) { if workspace.showCapture { closeDrawer() } }
        .sheet(isPresented: $workspace.showCapture) { CaptureView() }
    }

    private func openDrawer() {
        guard !drawerOpen else { return }
        if keyboardVisible {
            UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        }
        if case let .page(id) = workspace.route {
            expanded.formUnion(workspace.pages.ancestors(of: id).map(\.id))
        }
        withAnimation(reduceMotion ? nil : settle) { drawerOpen = true }
    }

    private func closeDrawer() {
        guard drawerOpen else { return }
        withAnimation(reduceMotion ? nil : settle) { drawerOpen = false }
    }

    @ViewBuilder private var content: some View {
        switch workspace.route {
        case .home: ShellHome()
        case .page(let id): PageEditor(pageID: id)
        case .search: ShellSearch()
        case .tasks: ShellTasks()
        case .tags: ShellTags()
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

    private var header: some View {
        HStack(spacing: 8) {
            Group {
                if workspace.route.isDetail {
                    Button { workspace.back() } label: { ShellSymbol("chevron.backward") }
                        .accessibilityLabel("Back").accessibilityIdentifier("shell.back")
                        .accessibilityAction(named: "Open menu", openDrawer)
                } else {
                    Button(action: openDrawer) { ShellSymbol("line.3.horizontal") }
                        .accessibilityLabel("Open menu").accessibilityIdentifier("shell.menu")
                }
            }.glassEffect()
            Group {
                if case let .page(id) = workspace.route {
                    Button(action: openDrawer) {
                        HStack(spacing: 6) {
                            Image(systemName: "sidebar.left").font(.subheadline)
                            Text(workspace.pages.first { $0.id == id }?.title ?? "Page")
                        }.padding(.horizontal, 12).frame(minHeight: 44)
                    }
                    .glassEffect()
                    .accessibilityIdentifier("shell.location")
                    .accessibilityHint("Browse the vault. Touch and hold for parent pages.")
                    .contextMenu {
                        Button("Home", systemImage: "house") { workspace.go(.home) }
                        ForEach(workspace.pages.ancestors(of: id), id: \.id) { parent in
                            Button(parent.title, systemImage: "doc") { workspace.open(parent.id) }
                        }
                    }
                } else {
                    Text(workspace.route.shellTitle)
                        .contentTransition(.opacity)
                        .animation(.easeOut(duration: 0.14), value: workspace.route.shellTitle)
                        .accessibilityAddTraits(.isHeader)
                }
            }
            .font(.headline).lineLimit(1).frame(maxWidth: .infinity)
            if case let .page(id) = workspace.route {
                PageActions(pageID: id).id(id)
            } else {
                Color.clear.frame(width: 44, height: 44).allowsHitTesting(false)
            }
        }
        .buttonStyle(.plain).foregroundStyle(.primary)
        .padding(.horizontal, 16).padding(.vertical, 6)
    }

    private var dock: some View {
        HStack(spacing: 18) {
            HStack(spacing: 0) {
                tab(.home, "house", "home")
                tab(.search, "magnifyingglass", "search")
                tab(.tasks, "checkmark.circle", "tasks")
                tab(.inbox, "tray", "inbox")
            }
            .padding(4).glassEffect()
            .animation(settle, value: workspace.route)
            Button { workspace.showCapture = true } label: {
                Image(systemName: "plus").font(.title2.weight(.medium)).frame(width: 54, height: 54)
            }
            .foregroundStyle(Color(uiColor: .systemBackground))
            .background(.primary, in: Circle())
            .accessibilityLabel("Quick capture").accessibilityIdentifier("shell.capture")
            .contextMenu {
                Button("New page", systemImage: "square.and.pencil") { workspace.newPage() }
                Button("Browse starters", systemImage: "rectangle.stack") { workspace.go(.templates) }
            }
        }
        .buttonStyle(.plain).frame(maxWidth: 384)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .padding(.horizontal, 20).padding(.vertical, 6)
        .frame(maxWidth: .infinity)
        .background {
            let paper = Color(uiColor: .systemBackground)
            LinearGradient(colors: [paper.opacity(0), paper, paper, paper, paper], startPoint: .top, endPoint: .bottom)
                .padding(.top, -18)
                .ignoresSafeArea(edges: .bottom)
                .allowsHitTesting(false)
        }
    }

    private func tab(_ route: Route, _ icon: String, _ key: String) -> some View {
        let selected = workspace.route == route
        return Button { workspace.go(route) } label: {
            Image(systemName: icon).font(.title3.weight(.medium))
                .symbolVariant(selected ? .fill : .none)
                .frame(maxWidth: .infinity, minHeight: 46)
                .background {
                    if selected {
                        Capsule().fill(.primary.opacity(0.10))
                            .matchedGeometryEffect(id: "tab", in: tabSelection, properties: reduceMotion ? [] : .frame)
                    }
                }
                .contentShape(Capsule())
        }
        .accessibilityLabel(route == .home ? "Home" : route.shellTitle)
        .accessibilityIdentifier("tab.\(key)")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A simultaneous SwiftUI drag moves the tapped row along with the finger and
/// can activate it on release. Claim only a horizontal drawer pan, cancelling
/// that row's touch. Leave vertical scrolling and WebKit's block gutter alone.
private struct DrawerPan: UIGestureRecognizerRepresentable {
    let open: Bool
    let sign: CGFloat
    let container: CGFloat
    let route: Route
    let update: (CGFloat, CGFloat, UIGestureRecognizer.State) -> Void

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var pan: DrawerPan
        let converter: CoordinateSpaceConverter

        init(_ pan: DrawerPan, _ converter: CoordinateSpaceConverter) {
            self.pan = pan
            self.converter = converter
        }

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let velocity = converter.localVelocity, abs(velocity.x) > abs(velocity.y) * 1.45 else { return false }
            if pan.open { return velocity.x * pan.sign < 0 }
            guard velocity.x * pan.sign > 0, let delta = converter.localTranslation else { return false }
            let start = converter.localLocation
            if case .page = pan.route, start.y - delta.y > 56 { return false }
            let x = start.x - delta.x
            return (pan.sign > 0 ? x : pan.container - x) <= 24
        }
    }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator(self, converter) }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let recognizer = UIPanGestureRecognizer()
        recognizer.maximumNumberOfTouches = 1
        recognizer.delegate = context.coordinator
        return recognizer
    }

    func updateUIGestureRecognizer(_ recognizer: UIPanGestureRecognizer, context: Context) {
        context.coordinator.pan = self
    }

    func handleUIGestureRecognizerAction(_ recognizer: UIPanGestureRecognizer, context: Context) {
        update(recognizer.translation(in: recognizer.view).x, recognizer.velocity(in: recognizer.view).x, recognizer.state)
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
        case .tags, .tag: "Tags"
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
