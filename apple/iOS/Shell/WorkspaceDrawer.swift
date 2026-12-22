import SwiftUI

extension Array where Element == FfiPageNode {
    // pageTree is a preorder traversal, so a single backwards pass finds the ancestry.
    func ancestors(of id: String) -> [FfiPageNode] {
        guard let index = firstIndex(where: { $0.id == id }) else { return [] }
        var parent = self[index].parentId
        var result: [FfiPageNode] = []
        for node in self[..<index].reversed() {
            guard let id = parent else { break }
            if node.id == id {
                result.append(node)
                parent = node.parentId
            }
        }
        return result.reversed()
    }

    // pageTree is a preorder traversal, so a page's subtree is contiguous after it.
    func descendants(of id: String) -> ArraySlice<FfiPageNode> {
        guard let index = firstIndex(where: { $0.id == id }) else { return [] }
        let depth = self[index].depth
        return dropFirst(index + 1).prefix { $0.depth > depth }
    }

    /// The same tree with every page's children by title.
    func alphabetical() -> [FfiPageNode] {
        guard let top = first?.depth else { return [] }
        let ids = Set(map(\.id))
        var children: [String: [FfiPageNode]] = [:]
        var roots: [FfiPageNode] = []
        for node in self {
            if node.depth > top, let parent = node.parentId, ids.contains(parent) { children[parent, default: []].append(node) }
            else { roots.append(node) }
        }
        func sorted(_ nodes: [FfiPageNode]) -> [FfiPageNode] {
            nodes.sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
                .flatMap { [$0] + sorted(children[$0.id] ?? []) }
        }
        return sorted(roots)
    }

    func ordered(by ids: [String]) -> [FfiPageNode] {
        guard !ids.isEmpty else { return [] }
        let wanted = Set(ids)
        var matches = [String: FfiPageNode]()
        for node in self where wanted.contains(node.id) { matches[node.id] = node }
        return ids.compactMap { matches[$0] }
    }
}

struct PageMark: View {
    var icon: String?
    var kind: FfiPageKind = .page
    var isFolder = false
    var body: some View {
        Group {
            if let icon, !icon.isEmpty {
                Text(icon).lineLimit(1)
            } else {
                switch kind {
                case .database:
                    Image(systemName: "tablecells").fontWeight(.regular).foregroundStyle(.indigo.opacity(0.88))
                case .canvas:
                    Image(systemName: "scribble.variable").fontWeight(.regular).foregroundStyle(.orange.opacity(0.88))
                case .journal:
                    Image(systemName: "book.closed").fontWeight(.regular).foregroundStyle(.teal.opacity(0.88))
                case .templates:
                    Image(systemName: "square.on.square").fontWeight(.regular).foregroundStyle(.purple.opacity(0.88))
                case .page:
                    Image(systemName: isFolder ? "folder" : "doc.text").fontWeight(.regular).foregroundStyle(.secondary)
                }
            }
        }.frame(width: 24).accessibilityHidden(true)
    }
}

struct WorkspaceDrawer: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.layoutDirection) private var direction
    @Binding var expanded: Set<String>
    @State private var position = ScrollPosition(idType: String.self)
    /// Pages chosen together; nil while the drawer navigates.
    @State private var chosen: Set<String>?
    @AppStorage("drawer.alphabetical") private var alphabetical = false
    let reveal: CGFloat
    let close: () -> Void

    private static let disclosureSlot: CGFloat = 44
    private static let indentStep: CGFloat = 16
    static let surfaceColor = Color(uiColor: UIColor { traits in
        traits.userInterfaceStyle == .dark
            ? UIColor(red: 0.106, green: 0.106, blue: 0.114, alpha: 1)
            : UIColor(red: 0.961, green: 0.957, blue: 0.945, alpha: 1)
    })

    private struct Branch: Identifiable {
        let page: FfiPageNode
        let hasChildren: Bool
        var id: String { "branch." + page.id }
    }

    /// The focused folder with what is under it, or every page.
    private var tree: [FfiPageNode] {
        let pages: [FfiPageNode]
        if let folder = workspace.page(workspace.focusedFolder) {
            pages = [folder] + workspace.pages.descendants(of: folder.id)
        } else { pages = workspace.pages }
        return alphabetical ? pages.alphabetical() : pages
    }

    private var branches: [Branch] {
        let pages = tree
        var result: [Branch] = []
        var visibleDepth: UInt32 = pages.first?.depth ?? 0
        for (index, page) in pages.enumerated() where page.depth <= visibleDepth {
            let children = index + 1 < pages.count && pages[index + 1].depth > page.depth
            result.append(Branch(page: page, hasChildren: children))
            visibleDepth = page.depth + (expanded.contains(page.id) ? 1 : 0)
        }
        return result
    }

    private var branchAnimation: Animation? {
        reduceMotion ? nil : .snappy(duration: 0.21)
    }

    private var connectorColor: Color {
        Color.primary.opacity(colorScheme == .dark ? 0.14 : 0.085)
    }

    var body: some View {
        let favorites = workspace.pages.ordered(by: workspace.favorites)
        let visible = branches
        let pagesOrderBase = 3 + (favorites.isEmpty ? 0 : favorites.count + 1)
        let libraryOrderBase = pagesOrderBase + 1 + max(1, min(visible.count, 5))

        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Button {
                    close()
                    workspace.pageSheet = .appearance
                } label: {
                    HStack(spacing: 10) {
                        if let icon = workspace.settings.icon, !icon.isEmpty {
                            Text(icon).font(.title2).frame(width: 30, height: 30)
                                .background(accent.opacity(0.18), in: .rect(cornerRadius: 7))
                        } else { BasaMark(size: 30) }
                        Text(workspace.settings.name ?? "Basa").font(.title3.bold()).lineLimit(1)
                    }.frame(minHeight: 44).contentShape(Rectangle())
                }
                .accessibilityHint("Changes the name, icon and color").accessibilityIdentifier("drawer.workspace")
                Spacer()
                Button {
                    close()
                    Feedback.selection()
                    workspace.showSettings = true
                } label: {
                    ShellSymbol("gearshape")
                        .foregroundStyle(.secondary)
                        .overlay(alignment: .topTrailing) {
                            if workspace.sync.errorMessage != nil {
                                Circle()
                                    .fill(.red)
                                    .frame(width: 8, height: 8)
                                    .padding(9)
                            }
                        }
                }
                .accessibilityLabel("Settings").accessibilityIdentifier("drawer.settings")
                .accessibilityValue(workspace.sync.errorMessage == nil ? "" : "Sync needs attention")
                .opacity(revealStep(start: 0.56, span: 0.34))
            }
            .padding(.leading, 14)
            .padding(.trailing, 2)
            .padding(.top, 8)
            .padding(.bottom, 10)
            .modifier(DrawerRowReveal(reveal: reveal, order: 0, reduceMotion: reduceMotion, direction: direction))

            Rectangle()
                .fill(Color.primary.opacity(colorScheme == .dark ? 0.09 : 0.06))
                .frame(height: 0.5)
                .padding(.horizontal, 12)

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    Button {
                        close()
                        Feedback.selection()
                        workspace.today()
                    } label: {
                        row("Today", "calendar", .red.opacity(0.88), selected: false)
                    }
                    .accessibilityIdentifier("drawer.today")
                    .modifier(DrawerRowReveal(reveal: reveal, order: 1, reduceMotion: reduceMotion, direction: direction))

                    link(.calendar, "calendar", "calendar.day.timeline.left", .pink.opacity(0.88))
                        .modifier(DrawerRowReveal(reveal: reveal, order: 1, reduceMotion: reduceMotion, direction: direction))
                    launch("Ask assistant", "assistant", "sparkles", .purple.opacity(0.88)) { workspace.askAssistant(about: nil) }
                        .modifier(DrawerRowReveal(reveal: reveal, order: 2, reduceMotion: reduceMotion, direction: direction))
                    launch("Record a meeting", "meeting", "waveform", .teal.opacity(0.88)) { workspace.showMeeting = true }
                        .modifier(DrawerRowReveal(reveal: reveal, order: 2, reduceMotion: reduceMotion, direction: direction))

                    link(.templates, "templates", "rectangle.stack", .orange.opacity(0.88))
                        .modifier(DrawerRowReveal(reveal: reveal, order: 2, reduceMotion: reduceMotion, direction: direction))

                    if !favorites.isEmpty {
                        heading("Favorites")
                            .modifier(DrawerRowReveal(reveal: reveal, order: 3, reduceMotion: reduceMotion, direction: direction))
                        ForEach(favorites.enumerated(), id: \.element.id) { index, page in
                            pageLink(page, key: "favorite")
                                .padding(.horizontal, 12)
                                .background(selection(.page(page.id)))
                                .modifier(DrawerRowReveal(reveal: reveal, order: 4 + index, reduceMotion: reduceMotion, direction: direction))
                        }
                    }

                    pagesHeading(showCollapse: visible.contains { $0.hasChildren && expanded.contains($0.page.id) })
                        .modifier(DrawerRowReveal(reveal: reveal, order: pagesOrderBase, reduceMotion: reduceMotion, direction: direction))
                    if let folder = workspace.page(workspace.focusedFolder) {
                        Button {
                            Feedback.selection()
                            withAnimation(branchAnimation) { workspace.focus(on: nil) }
                        } label: {
                            Label("Only \(folder.title)", systemImage: "xmark.circle.fill").font(.subheadline.weight(.medium))
                                .lineLimit(1).frame(minHeight: 44).padding(.horizontal, 14).contentShape(Rectangle())
                        }
                        .foregroundStyle(.tint).accessibilityHint("Shows all pages").accessibilityIdentifier("drawer.unfocus")
                    }

                    if workspace.pages.isEmpty {
                        emptyPages
                            .modifier(DrawerRowReveal(reveal: reveal, order: pagesOrderBase + 1, reduceMotion: reduceMotion, direction: direction))
                    } else {
                        ForEach(visible.enumerated(), id: \.element.id) { index, branch in
                            branchRow(branch)
                                .modifier(DrawerRowReveal(reveal: reveal, order: pagesOrderBase + 1 + index, reduceMotion: reduceMotion, direction: direction))
                                .id(branch.id)
                        }
                    }

                    heading("Library")
                        .modifier(DrawerRowReveal(reveal: reveal, order: libraryOrderBase, reduceMotion: reduceMotion, direction: direction))
                    link(.tags, "tags", "number", .teal.opacity(0.88))
                        .modifier(DrawerRowReveal(reveal: reveal, order: libraryOrderBase + 1, reduceMotion: reduceMotion, direction: direction))
                    link(.graph(nil), "graph", "point.3.connected.trianglepath.dotted", .indigo.opacity(0.88))
                        .modifier(DrawerRowReveal(reveal: reveal, order: libraryOrderBase + 1, reduceMotion: reduceMotion, direction: direction))
                    link(.files, "files", "folder", .blue.opacity(0.88))
                        .modifier(DrawerRowReveal(reveal: reveal, order: libraryOrderBase + 2, reduceMotion: reduceMotion, direction: direction))
                    link(.trash, "trash", "trash", .secondary)
                        .modifier(DrawerRowReveal(reveal: reveal, order: libraryOrderBase + 3, reduceMotion: reduceMotion, direction: direction))
                }
                .scrollTargetLayout()
                .padding(.top, 10)
                .padding(.bottom, 24)
            }
            .scrollPosition($position)
            .onChange(of: workspace.focusedFolder, initial: true) { _, folder in
                if let folder { expanded.insert(folder) }
            }
            .onAppear {
                // Reveal the current place without overriding a collapsed branch.
                guard case let .page(id) = workspace.route else { return }
                let ancestor = workspace.pages.ancestors(of: id).first { !expanded.contains($0.id) }
                position.scrollTo(id: "branch." + (ancestor?.id ?? id), anchor: .center)
            }
            .scrollIndicators(.hidden)
            .scrollEdgeEffectStyle(.soft, for: .all)
            if let chosen { selectionBar(chosen) }
        }
        .padding(.horizontal, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Self.surfaceColor.ignoresSafeArea())
        .buttonStyle(.plain)
        .accessibilityAction(.escape, close)
    }

    private func revealStep(start: CGFloat, span: CGFloat) -> CGFloat {
        if reduceMotion { return reveal > 0.01 ? min(1, reveal * 1.4) : 0 }
        return min(1, max(0, (reveal - start) / span))
    }

    private func heading(_ title: String) -> some View {
        Text(title)
            .font(.footnote.weight(.semibold))
            .foregroundStyle(.secondary)
            .padding(.leading, 14)
            .padding(.top, 22)
            .padding(.bottom, 4)
            .accessibilityAddTraits(.isHeader)
    }

    private var accent: Color { workspace.settings.color.flatMap(WorkspaceAccent.init)?.color ?? .secondary }

    private func launch(_ title: String, _ key: String, _ icon: String, _ color: Color, action: @escaping () -> Void) -> some View {
        Button {
            close()
            Feedback.selection()
            action()
        } label: { row(title, icon, color, selected: false) }
            .accessibilityIdentifier("drawer.\(key)")
    }

    private func selectionBar(_ chosen: Set<String>) -> some View {
        // Commands take the pages in the order the drawer shows them.
        let ids = workspace.pages.map(\.id).filter(chosen.contains)
        return HStack(spacing: 0) {
            Text("\(ids.count) selected").font(.subheadline).monospacedDigit().foregroundStyle(.secondary)
            Spacer()
            Group {
                Button { finish { workspace.pin(ids, true) } } label: { ShellSymbol("star") }.accessibilityLabel("Add to Favorites")
                Button { finish { workspace.pageSheet = .move(ids) } } label: { ShellSymbol("folder") }.accessibilityLabel("Move to…")
                Button { finish { workspace.pagePrompt = .trash(ids) } } label: { ShellSymbol("trash").foregroundStyle(.red) }
                    .accessibilityLabel("Move to Trash")
            }.disabled(ids.isEmpty || workspace.working)
            Button("Done") { self.chosen = nil }.fontWeight(.medium).frame(minWidth: 52, minHeight: 44)
        }
        .padding(.leading, 14).padding(.vertical, 4)
    }

    private func finish(_ action: () -> Void) {
        chosen = nil
        action()
    }

    private var pagesMenu: some View {
        Menu {
            Button("New page", systemImage: "square.and.pencil") { close(); workspace.newPage(parentID: workspace.focusedFolder) }
            Button("New folder…", systemImage: "folder.badge.plus") { workspace.pagePrompt = .newFolder(parent: workspace.focusedFolder) }
            Button("New database", systemImage: "tablecells") { close(); workspace.newDatabase(parentID: workspace.focusedFolder) }
            Button("From a template…", systemImage: "square.on.square") {
                workspace.pageSheet = .newFromTemplate(parent: workspace.focusedFolder)
            }
            Divider()
            Button("Select pages", systemImage: "checkmark.circle") { chosen = [] }
            Button("Expand all", systemImage: "arrow.down.right.and.arrow.up.left") {
                withAnimation(branchAnimation) { expanded = Set(workspace.pages.compactMap(\.parentId)) }
            }
            Picker("Sort", selection: $alphabetical) {
                Text("Manual order").tag(false)
                Text("By title").tag(true)
            }
        } label: { ShellSymbol("ellipsis").foregroundStyle(.secondary) }
            .accessibilityLabel("Page list actions").accessibilityIdentifier("drawer.pagesMenu")
    }

    private func pagesHeading(showCollapse: Bool) -> some View {
        HStack(spacing: 8) {
            Text("Pages")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(.secondary)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            if showCollapse {
                Button { collapseAll() } label: {
                    Text("Collapse all")
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 10)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("Collapse all")
                .accessibilityIdentifier("drawer.collapseAll")
            }
            pagesMenu
        }
        .frame(minHeight: 44)
        .padding(.leading, 14)
        .padding(.trailing, 2)
        .padding(.top, 10)
    }

    private var emptyPages: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("No pages yet")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("drawer.pages.empty")
            Text(workspace.sync.configuration == nil
                 ? "Create a page with the + button, or connect a hub in Settings."
                 : "Create a page with the + button.")
                .font(.footnote)
                .foregroundStyle(.tertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
    }

    private func branchRow(_ branch: Branch) -> some View {
        let page = branch.page
        let open = expanded.contains(page.id)
        let depth = Int(min(page.depth, 6))
        return HStack(spacing: 0) {
            if branch.hasChildren {
                Button {
                    toggleBranch(page, open: open)
                } label: {
                    Image(systemName: "chevron.right")
                        .rotationEffect(.degrees(open ? 90 : 0))
                        .flipsForRightToLeftLayoutDirection(true)
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.tertiary)
                        .frame(width: Self.disclosureSlot, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("\(open ? "Collapse" : "Expand") \(page.title)")
                .accessibilityValue(open ? "Expanded" : "Collapsed")
                .accessibilityHint(open ? "Hides subpages" : "Shows subpages")
                .accessibilityIdentifier("drawer.expand.\(page.id)")
            } else {
                Color.clear
                    .frame(width: Self.disclosureSlot, height: 44)
                    .accessibilityHidden(true)
            }
            pageLink(page, key: "page")
        }
        .padding(.leading, CGFloat(depth) * Self.indentStep)
        .padding(.trailing, 10)
        .background(alignment: .leading) {
            if depth > 0 {
                ZStack(alignment: .leading) {
                    ForEach(0..<depth, id: \.self) { level in
                        Rectangle()
                            .fill(connectorColor)
                            .frame(width: 1)
                            .padding(.leading, Self.disclosureSlot * 0.5 + CGFloat(level) * Self.indentStep)
                    }
                }
                .allowsHitTesting(false)
            }
        }
        .background(selection(.page(page.id)))
    }

    private func toggleBranch(_ page: FfiPageNode, open: Bool) {
        withAnimation(branchAnimation) {
            if open {
                expanded.remove(page.id)
                expanded.subtract(workspace.pages.descendants(of: page.id).lazy.map(\.id))
            } else {
                expanded.insert(page.id)
            }
        }
        Feedback.selection()
    }

    private func collapseAll() {
        guard !expanded.isEmpty else { return }
        withAnimation(branchAnimation) { expanded.removeAll() }
        Feedback.selection()
    }

    private func selection(_ route: Route) -> some View {
        let active = workspace.route == route
        let fillOpacity: Double = colorScheme == .dark ? 0.095 : 0.055
        return RoundedRectangle(cornerRadius: 12, style: .continuous)
            .fill(.primary.opacity(active ? fillOpacity : 0))
    }

    private func row(_ title: String, _ icon: String, _ color: Color, selected: Bool) -> some View {
        HStack(spacing: 10) {
            Image(systemName: icon)
                .fontWeight(.regular)
                .foregroundStyle(color)
                .frame(width: 24)
            Text(title)
                .fontWeight(selected ? .medium : .regular)
        }
        .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
        .padding(.horizontal, 12)
        .contentShape(Rectangle())
    }

    private func link(_ route: Route, _ key: String, _ icon: String, _ color: Color) -> some View {
        let selected = workspace.route == route
        return Button { navigate(route) } label: {
            row(route.shellTitle, icon, color, selected: selected)
        }
        .background(selection(route))
        .accessibilityIdentifier("drawer.\(key)")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func navigate(_ route: Route) {
        close()
        if workspace.route != route {
            Feedback.selection()
            workspace.go(route)
        }
    }

    private func pageLink(_ page: FfiPageNode, key: String) -> some View {
        let selected = workspace.route == .page(page.id)
        let marked = chosen?.contains(page.id) == true
        return Button {
            if chosen != nil {
                Feedback.selection()
                if marked { chosen?.remove(page.id) } else { chosen?.insert(page.id) }
                return
            }
            close()
            if !selected {
                Feedback.selection()
                workspace.open(page.id)
            }
        } label: {
            HStack(spacing: 10) {
                if chosen != nil {
                    Image(systemName: marked ? "checkmark.circle.fill" : "circle")
                        .foregroundStyle(marked ? Color.accentColor : .secondary).frame(width: 24)
                } else { PageMark(icon: page.icon, kind: page.kind, isFolder: page.isFolder) }
                Text(page.title)
                    .fontWeight(selected ? .medium : .regular)
                    .lineLimit(2)
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .contentShape(Rectangle())
        }
        .accessibilityIdentifier("drawer.\(key).\(page.id)")
        .accessibilityAddTraits(chosen == nil ? selected ? .isSelected : [] : marked ? .isSelected : [])
        .contextMenu {
            if chosen == nil {
                PageMenu(pageID: page.id, inDrawer: !alphabetical)
                Divider()
                Button("Select", systemImage: "checkmark.circle") { chosen = [page.id] }
            }
        }
        .draggable(page.id)
        .dropDestination(for: String.self) { ids, _ in
            // Only a page of this vault, and never into itself.
            let above = Set(workspace.pages.ancestors(of: page.id).map(\.id)).union([page.id])
            let moving = ids.filter { workspace.page($0) != nil && !above.contains($0) }
            guard !moving.isEmpty else { return false }
            workspace.move(moving, to: page.id)
            return true
        }
    }
}

private struct DrawerRowReveal: ViewModifier {
    let reveal: CGFloat
    let order: Int
    let reduceMotion: Bool
    let direction: LayoutDirection

    func body(content: Content) -> some View {
        let clampedOrder = min(order, 10)
        let start = CGFloat(clampedOrder) * 0.03
        let progress: CGFloat = reduceMotion
            ? (reveal > 0.01 ? min(1, reveal * 1.4) : 0)
            : min(1, max(0, (reveal - start) / 0.52))
        let shift = reduceMotion ? 0 : (1 - progress) * (direction == .rightToLeft ? 10 : -10)
        content
            .opacity(Double(progress))
            .offset(x: shift)
    }
}
