import SwiftUI

struct ShellHeader: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let openDrawer: () -> Void

    var body: some View {
        GlassEffectContainer(spacing: 6) {
            ZStack {
                HStack(spacing: 0) {
                    HStack(spacing: 0) {
                        navigationButton
                            .contextMenu { navigationActions }
                            .accessibilityActions { navigationActions }
                        if case let .page(id) = workspace.route {
                            location(id)
                        }
                    }
                    .glassEffect()
                    Spacer(minLength: 0)
                    if case let .page(id) = workspace.route {
                        PageActions(pageID: id).id(id)
                    }
                }
                if case let .page(id) = workspace.route {
                    if workspace.chrome.titleHidden {
                        title(workspace.pages.first { $0.id == id }?.title ?? "Page")
                            .padding(.horizontal, 96)
                            .transition(.opacity)
                    }
                } else {
                    title(workspace.route.shellTitle).padding(.horizontal, 52)
                }
            }
        }
        .buttonStyle(.plain).foregroundStyle(.primary)
        .padding(.horizontal, 16).padding(.vertical, 6)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: workspace.chrome.titleHidden)
    }

    private func title(_ text: String) -> some View {
        Text(text).font(.headline).lineLimit(1)
            .padding(.horizontal, 14).frame(minHeight: 44)
            .glassEffect()
            .accessibilityAddTraits(.isHeader)
            .allowsHitTesting(false)
    }

    @ViewBuilder private var navigationButton: some View {
        if workspace.route.isDetail {
            Button {
                Feedback.snap()
                workspace.back()
            } label: { ShellSymbol("chevron.backward") }
                .accessibilityLabel("Back").accessibilityIdentifier("shell.back")
        } else {
            Button {
                Feedback.snap()
                openDrawer()
            } label: { ShellSymbol("line.3.horizontal") }
                .accessibilityLabel("Open menu").accessibilityIdentifier("shell.menu")
        }
    }

    @ViewBuilder private var navigationActions: some View {
        if workspace.route.isDetail {
            Button("Open menu", systemImage: "sidebar.leading", action: openDrawer)
        }
        if workspace.canGoForward {
            Button("Forward", systemImage: "chevron.forward") { workspace.forward() }
        }
        if workspace.route != .home {
            Button("Home", systemImage: "house") { workspace.go(.home) }
        }
    }

    private func location(_ id: String) -> some View {
        Button {
            Feedback.snap()
            openDrawer()
        } label: { ShellSymbol("sidebar.leading") }
            .accessibilityLabel("Open menu")
            .accessibilityIdentifier("shell.location")
            .accessibilityHint("Browse the vault. Touch and hold for parent pages.")
            .contextMenu {
                Button("Home", systemImage: "house") { workspace.go(.home) }
                ForEach(workspace.pages.ancestors(of: id), id: \.id) { parent in
                    Button(parent.title, systemImage: "doc") { workspace.open(parent.id) }
                }
            }
    }
}

struct ShellDock: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var selection
    @Namespace private var glass
    let captureSource: Namespace.ID

    private static let tabs: [(route: Route, icon: String, key: String)] = [
        (.home, "house", "home"),
        (.search, "magnifyingglass", "search"),
        (.tasks, "checkmark.circle", "tasks"),
        (.inbox, "tray", "inbox")
    ]

    private var compact: Bool { workspace.chrome.compact }
    private var animation: Animation? { reduceMotion ? nil : .snappy(duration: 0.26) }

    var body: some View {
        GlassEffectContainer(spacing: 10) {
            HStack(spacing: 14) {
                HStack(spacing: 0) {
                    ForEach(Self.tabs, id: \.route) { item in
                        tab(item.route, item.icon, item.key)
                    }
                    if compact && !Self.tabs.contains(where: { $0.route == workspace.route }) {
                        Button(action: expand) {
                            Image(systemName: "square.grid.2x2").font(.title3.weight(.medium))
                                .frame(width: 46, height: 46).contentShape(Circle())
                        }
                        .accessibilityLabel("Show tabs").accessibilityIdentifier("shell.expandTabs")
                    }
                }
                .padding(4)
                .frame(width: compact ? 54 : nil)
                .glassEffect()
                .glassEffectID("tabs", in: glass)
                .frame(maxWidth: .infinity, alignment: .leading)
                capture
            }
        }
        // Collapse horizontally only: neither scroll limits nor the editor's last line move.
        .frame(maxWidth: 384, minHeight: 54, maxHeight: 54)
        .buttonStyle(.plain).dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .padding(.horizontal, 20).padding(.vertical, 6)
        .frame(maxWidth: .infinity)
        .animation(animation, value: compact)
        .animation(animation, value: workspace.route)
    }

    private var capture: some View {
        Button {
            Feedback.snap()
            workspace.showCapture = true
        } label: {
            Image(systemName: "plus").font(.title2.weight(.medium))
                .frame(width: 54, height: 54).contentShape(Circle())
        }
        .foregroundStyle(Color(uiColor: .systemBackground))
        .glassEffect(.regular.tint(Color(uiColor: .label)).interactive(), in: .circle)
        .glassEffectID("capture", in: glass)
        .matchedTransitionSource(id: "capture", in: captureSource)
        .accessibilityLabel("Quick capture").accessibilityIdentifier("shell.capture")
        .accessibilityHint("Capture a note or task, or create a new page.")
        .contextMenu {
            Button("New page", systemImage: "square.and.pencil") { workspace.newPage() }
            Button("Browse starters", systemImage: "rectangle.stack") { workspace.go(.templates) }
        }
    }

    private func expand() {
        Feedback.selection()
        workspace.chrome.expand()
    }

    @ViewBuilder private func tab(_ route: Route, _ icon: String, _ key: String) -> some View {
        let selected = workspace.route == route
        if !compact || selected {
            Button {
                if compact { expand() }
                else if !selected {
                    Feedback.selection()
                    workspace.go(route)
                }
            } label: {
                Image(systemName: icon).font(.title3.weight(.medium))
                    .symbolVariant(selected ? .fill : .none)
                    .frame(maxWidth: .infinity, minHeight: 46)
                    .background {
                        if selected {
                            Capsule().fill(.primary.opacity(0.10))
                                .matchedGeometryEffect(id: "tab", in: selection, properties: reduceMotion ? [] : .frame)
                        }
                    }
                    .contentShape(Capsule())
            }
            .accessibilityLabel(route == .home ? "Home" : route.shellTitle)
            .accessibilityIdentifier("tab.\(key)")
            .accessibilityAddTraits(selected ? .isSelected : [])
            .accessibilityHint(compact ? "Show all tabs" : "")
            .transition(.opacity)
        }
    }
}
