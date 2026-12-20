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
    var body: some View {
        Group {
            if let icon, !icon.isEmpty { Text(icon).lineLimit(1) }
            else {
                switch kind {
                case .database: Image(systemName: "tablecells").foregroundStyle(.indigo)
                case .canvas: Image(systemName: "scribble.variable").foregroundStyle(.orange)
                case .journal: Image(systemName: "book.closed").foregroundStyle(.teal)
                case .templates: Image(systemName: "square.on.square").foregroundStyle(.purple)
                case .page: Image(systemName: "doc.text").foregroundStyle(.secondary)
                }
            }
        }.frame(width: 26).accessibilityHidden(true)
    }
}

struct WorkspaceDrawer: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Binding var expanded: Set<String>
    let reveal: CGFloat
    let close: () -> Void

    private static let disclosureSlot: CGFloat = 44

    private struct Branch: Identifiable {
        let page: FfiPageNode
        let hasChildren: Bool
        var id: String { "branch." + page.id }
    }

    private var branches: [Branch] {
        let pages = workspace.pages
        var result: [Branch] = []
        var visibleDepth: UInt32 = 0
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

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                BasaMark(size: 32)
                Text("Basa").font(.title2.bold())
                Spacer()
                Button { navigate(.settings) } label: {
                    ShellSymbol("gearshape")
                        .overlay(alignment: .topTrailing) {
                            if workspace.sync.errorMessage != nil {
                                Image(systemName: "exclamationmark.circle.fill")
                                    .symbolRenderingMode(.palette).foregroundStyle(.white, .red)
                                    .font(.caption).padding(4)
                            }
                        }
                }
                .accessibilityLabel("Settings").accessibilityIdentifier("drawer.settings")
                .accessibilityValue(workspace.sync.errorMessage == nil ? "" : "Sync needs attention")
                .opacity(min(1, max(0, (reveal - 0.84) / 0.16)))
            }.padding(.leading, 14).padding(.vertical, 6)
            Divider().padding(.horizontal, 12)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    Button { close(); workspace.today() } label: {
                        row("Today", "calendar", .red)
                    }.accessibilityIdentifier("drawer.today")
                    link(.templates, "templates", "rectangle.stack", .orange)
                    let favorites = workspace.pages.ordered(by: workspace.favorites)
                    if !favorites.isEmpty {
                        heading("Favorites")
                        ForEach(favorites, id: \.id) { page in
                            pageLink(page, key: "favorite").padding(.horizontal, 12)
                                .background(selection(.page(page.id)))
                        }
                    }
                    let visible = branches
                    pagesHeading(showCollapse: visible.contains { $0.hasChildren && expanded.contains($0.page.id) })
                    if workspace.pages.isEmpty {
                        emptyPages
                    } else {
                        ForEach(visible) { branch in
                            branchRow(branch)
                        }
                        .animation(branchAnimation, value: expanded)
                    }
                    heading("Library")
                    link(.tags, "tags", "number", .teal)
                    link(.files, "files", "folder", .blue)
                    link(.trash, "trash", "trash", .secondary)
                }.padding(.vertical, 12)
            }
        }
        .padding(.horizontal, 12).buttonStyle(.plain)
        .accessibilityAction(.escape, close)
    }

    private func heading(_ title: String) -> some View {
        Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
            .padding(.leading, 14).padding(.top, 20).padding(.bottom, 4).accessibilityAddTraits(.isHeader)
    }

    private func pagesHeading(showCollapse: Bool) -> some View {
        HStack(spacing: 8) {
            Text("Pages").font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            if showCollapse {
                Button { collapseAll() } label: {
                    Text("Collapse all").font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
                        .padding(.horizontal, 10).frame(minHeight: 44).contentShape(Rectangle())
                }
                .accessibilityLabel("Collapse all")
                .accessibilityIdentifier("drawer.collapseAll")
            }
        }
        .frame(minHeight: 44)
        .padding(.leading, 14).padding(.trailing, 4).padding(.top, 8)
    }

    private var emptyPages: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text("No pages yet").font(.subheadline.weight(.medium)).foregroundStyle(.secondary)
                .accessibilityIdentifier("drawer.pages.empty")
            Text(workspace.sync.configuration == nil
                 ? "Create a page with the + button, or connect a hub in Settings."
                 : "Create a page with the + button.")
                .font(.footnote).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 14).padding(.vertical, 10)
    }

    private func branchRow(_ branch: Branch) -> some View {
        let page = branch.page
        let open = expanded.contains(page.id)
        return HStack(spacing: 0) {
            if branch.hasChildren {
                Button {
                    toggleBranch(page, open: open)
                } label: {
                    Image(systemName: "chevron.right")
                        .rotationEffect(.degrees(open ? 90 : 0))
                        .flipsForRightToLeftLayoutDirection(true)
                        .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                        .frame(width: Self.disclosureSlot, height: 44).contentShape(Rectangle())
                }
                .accessibilityLabel("\(open ? "Collapse" : "Expand") \(page.title)")
                .accessibilityValue(open ? "Expanded" : "Collapsed")
                .accessibilityHint(open ? "Hides subpages" : "Shows subpages")
                .accessibilityIdentifier("drawer.expand.\(page.id)")
            } else {
                Color.clear.frame(width: Self.disclosureSlot, height: 44).accessibilityHidden(true)
            }
            pageLink(page, key: "page")
        }
        .padding(.leading, CGFloat(min(page.depth, 6)) * 14).padding(.trailing, 8)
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
        RoundedRectangle(cornerRadius: 13).fill(.primary.opacity(workspace.route == route ? 0.07 : 0))
    }

    private func row(_ title: String, _ icon: String, _ color: Color) -> some View {
        HStack(spacing: 10) {
            Image(systemName: icon).foregroundStyle(color).frame(width: 26)
            Text(title)
        }.frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
            .padding(.horizontal, 12).contentShape(Rectangle())
    }

    private func link(_ route: Route, _ key: String, _ icon: String, _ color: Color) -> some View {
        Button { navigate(route) } label: {
            row(route.shellTitle, icon, color)
        }.background(selection(route)).accessibilityIdentifier("drawer.\(key)")
            .accessibilityAddTraits(workspace.route == route ? .isSelected : [])
    }

    private func navigate(_ route: Route) {
        close()
        if workspace.route != route {
            Feedback.selection()
            workspace.go(route)
        }
    }

    private func pageLink(_ page: FfiPageNode, key: String) -> some View {
        Button {
            close()
            if workspace.route != .page(page.id) {
                Feedback.selection()
                workspace.open(page.id)
            }
        } label: {
            HStack(spacing: 10) {
                PageMark(icon: page.icon, kind: page.kind)
                Text(page.title).lineLimit(2)
            }.frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
        }
        .accessibilityIdentifier("drawer.\(key).\(page.id)")
        .accessibilityAddTraits(workspace.route == .page(page.id) ? .isSelected : [])
        .contextMenu {
            Button("New subpage", systemImage: "plus") { close(); workspace.newPage(parentID: page.id) }
            Button(workspace.favorites.contains(page.id) ? "Remove from Favorites" : "Add to Favorites", systemImage: "star") {
                workspace.toggleFavorite(page.id)
            }
        }
    }
}
