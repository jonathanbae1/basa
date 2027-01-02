import SwiftUI

/// The pages inside a folder, in preorder, with how many pages lie below each.
private struct FolderTree {
    struct Line: Identifiable {
        let page: FfiPageNode
        let level: Int
        let below: Int
        var id: String { page.id }
    }

    let nodes: [FfiPageNode]
    private let below: [Int]

    init(_ inside: ArraySlice<FfiPageNode>) {
        let nodes = Array(inside)
        var below = [Int](repeating: 0, count: nodes.count)
        var open: [Int] = []
        for (index, node) in nodes.enumerated() {
            while let last = open.last, nodes[last].depth >= node.depth {
                below[last] = index - last - 1
                open.removeLast()
            }
            open.append(index)
        }
        for index in open { below[index] = nodes.count - index - 1 }
        self.nodes = nodes
        self.below = below
    }

    /// The pages directly inside the folder.
    var top: [Line] { children(in: nodes.indices, level: 0).map(\.line) }

    /// The given top pages with everything below an expanded one.
    func lines(_ top: [Line], expanded: Set<String>) -> [Line] {
        guard top.contains(where: { $0.below > 0 && expanded.contains($0.id) }) else { return top }
        let wanted = Set(top.map(\.id))
        var result: [Line] = []
        func add(_ range: Range<Int>, _ level: Int) {
            for (index, line) in children(in: range, level: level) where level > 0 || wanted.contains(line.id) {
                result.append(line)
                if line.below > 0, expanded.contains(line.id) { add(index + 1..<index + 1 + line.below, level + 1) }
            }
        }
        add(nodes.indices, 0)
        return result
    }

    private func children(in range: Range<Int>, level: Int) -> [(index: Int, line: Line)] {
        var result: [(index: Int, line: Line)] = []
        var index = range.lowerBound
        while index < range.upperBound {
            result.append((index, Line(page: nodes[index], level: level, below: below[index])))
            index += below[index] + 1
        }
        return result
    }
}

/// A folder of the workspace: its cover, what is inside it, the open tasks of its pages and what is connected to it.
/// Customize folder chooses the sections, their order and the cover.
struct FolderOverview: View {
    private enum Mode: String {
        case overview, pages, tasks, connections

        var title: LocalizedStringKey {
            switch self {
            case .overview: "Overview"
            case .pages: "Pages"
            case .tasks: "Tasks"
            case .connections: "Connections"
            }
        }
    }

    private static let coverHeight: CGFloat = 132
    /// Pages and cards on Overview.
    private static let pageLimit = 12
    /// Tasks and connections on Overview.
    private static let rowLimit = 5
    private static let searchFrom = 6

    @Environment(Workspace.self) private var workspace
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    let pageID: String
    let openAsPage: () -> Void

    /// Nil until read, as are the to-dos: nothing is called empty before that.
    @State private var metadata: FolderMetadata?
    @State private var pageTasks: [FfiTask]?
    @State private var mode = Mode.overview
    @State private var expanded: Set<String> = []
    @State private var query = ""
    @State private var showsCompleted = false
    /// The large title has scrolled under the bar, which then shows it.
    @State private var titlePassed = false
    @State private var customizing = false
    @State private var connecting: ConnectionEditor.Draft?
    @State private var disconnecting: FolderConnection?
    /// The page's own cover, which is the folder's picture while the layout follows it.
    @State private var picture: String?
    @State private var width: CGFloat = 390

    var body: some View {
        if let folder = workspace.page(pageID) {
            screen(folder, FolderTree(workspace.pages.descendants(of: pageID)))
        }
    }

    private func screen(_ folder: FfiPageNode, _ tree: FolderTree) -> some View {
        let tasks = self.tasks(in: tree)
        let open = tasks.filter { !$0.done }
        let connections = metadata?.connections ?? []
        let hasContent = !tree.nodes.isEmpty || !tasks.isEmpty || !connections.isEmpty
        let titleEnd: CGFloat = metadata?.cover == .hidden || beside ? 72 : Self.coverHeight + 72
        return ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                hero(folder, summary: summary(pages: tree.nodes.count, tasks: open.count, connections: connections.count))
                actions(folder).padding(.top, 18)
                modePicker.padding(.top, 20)
                switch mode {
                case .overview:
                    if hasContent { overview(tree, tasks: open, connections: connections) }
                    else if metadata != nil, pageTasks != nil { empty }
                case .pages: pages(tree)
                case .tasks: tasksList(tasks)
                case .connections: connectionsList(connections)
                }
            }
            .padding(.horizontal, 20).padding(.top, 8).padding(.bottom, 32)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .background(Color.basaCanvas.ignoresSafeArea())
        .sheet(isPresented: $customizing, onDismiss: { Task { await load() } }) { FolderCustomize(folderID: pageID) }
        .sheet(item: $connecting) { draft in
            ConnectionEditor(draft: draft) { next, old in try await connect(next, replacing: old) }
        }
        .confirmationDialog("Remove this connection?",
                            isPresented: Binding(get: { disconnecting != nil }, set: { if !$0 { disconnecting = nil } }),
                            titleVisibility: .visible, presenting: disconnecting) { connection in
            Button("Remove connection", role: .destructive) { disconnect(connection) }
        } message: { Text(verbatim: $0.name) }
        .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
        .scrollEdgeEffectStyle(.soft, for: .all)
        .scrollDismissesKeyboard(.interactively)
        .refreshable {
            await workspace.sync.synchronize()
            await load()
        }
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > titleEnd } action: { _, passed in
            titlePassed = passed
            reportTitle(passed)
        }
        // A new visit starts with the bar's title hidden; returning here keeps the place.
        .onChange(of: workspace.current, initial: true) { reportTitle(titlePassed) }
        .onChange(of: mode) { Feedback.selection() }
        .task(id: workspace.generation) { await load() }
        .accessibilityIdentifier("folder.overview")
    }

    private func reportTitle(_ passed: Bool) {
        guard workspace.route == .page(pageID) else { return }
        workspace.chrome.scrolled(to: passed ? 64 : 0)
    }

    // MARK: Data

    private func load() async {
        let root = workspace.root
        let id = pageID
        let inside = workspace.pages.descendants(of: id)
        let children = inside.filter { $0.parentId == id }.map(\.id)
        let pages = Set(inside.map(\.id)).union([id])
        var stored = await Task.detached(priority: .userInitiated) {
            FolderMetadata.load(root: root, folderID: id, children: children)
        }.value
        guard !Task.isCancelled else { return }
        stored.add(local: localConnections.list(folderID: id))
        if stored != metadata { withAnimation(change) { metadata = stored } }
        do {
            let cover = try await workspace.perform { $0.pageCover(pageId: id) }
            if !Task.isCancelled { picture = cover }
        } catch { workspace.report(error) }
        do {
            let found = try await workspace.perform { vault in vault.tasks().filter { pages.contains($0.pageId) } }
            guard !Task.isCancelled else { return }
            if found != pageTasks { withAnimation(change) { pageTasks = found } }
        } catch { workspace.report(error) }
    }

    private var change: Animation? { reduceMotion ? nil : .snappy(duration: 0.22) }

    private var localConnections: LocalConnections { LocalConnections(vaultKey: workspace.vault.stateKey()) }

    /// A cover that is not across the top stands beside the title where there is room, as on the desktop.
    private var beside: Bool { metadata?.layout.wide == false && width >= 680 }

    private func connect(_ next: FolderConnection, replacing old: FolderConnection?) async throws {
        let root = workspace.root, id = pageID
        if !next.local, workspace.page(id)?.hasFile == false {
            // A folder that is only a directory has no page for other devices to know it by.
            try await workspace.perform { vault in
                _ = try vault.apply([VaultHandle.command("page.setFolder", ["id": id, "folder": true])])
            }
        }
        if let old, old.local {
            localConnections.remove(id: old.id, folderID: id)
        } else if let old, next.local {
            try await workspace.perform { _ in try FolderRecords.remove(root: root, folderID: id, connection: old) }
        }
        if next.local {
            localConnections.save(next, folderID: id)
        } else {
            let previous = old?.local == true ? nil : old
            try await workspace.perform { _ in
                try FolderRecords.save(root: root, folderID: id, connection: next, replacing: previous)
            }
        }
        workspace.scheduleSync()
        await load()
    }

    private func disconnect(_ connection: FolderConnection) {
        let root = workspace.root, id = pageID
        Task {
            do {
                if connection.local { localConnections.remove(id: connection.id, folderID: id) }
                else {
                    try await workspace.perform { _ in try FolderRecords.remove(root: root, folderID: id, connection: connection) }
                    workspace.scheduleSync()
                }
                Feedback.warning()
            } catch { workspace.report(error) }
            await load()
        }
    }

    /// The person's own tasks that are linked to a page of this folder, and the to-dos written in its pages.
    private func tasks(in tree: FolderTree) -> [TaskItem] {
        var own = workspace.personalFailure == nil ? workspace.personal.tasks.filter { !$0.pages.isEmpty } : []
        if !own.isEmpty {
            let inside = Set(tree.nodes.map(\.id)).union([pageID])
            own = own.filter { !inside.isDisjoint(with: $0.pages) }
        }
        let all = own.map(TaskItem.own) + (pageTasks ?? []).map(TaskItem.page)
        return all.enumerated().sorted { a, b in
            (a.element.due ?? "~", a.element.time ?? "~", a.offset) < (b.element.due ?? "~", b.element.time ?? "~", b.offset)
        }.map(\.element)
    }

    private func pageCount(_ count: Int) -> String {
        count == 1 ? String(localized: "1 page") : String(localized: "\(count) pages")
    }

    private func summary(pages: Int, tasks: Int, connections: Int) -> String {
        var parts = [pages == 0 ? String(localized: "Empty folder") : pageCount(pages)]
        if tasks > 0 { parts.append(tasks == 1 ? String(localized: "1 open task") : String(localized: "\(tasks) open tasks")) }
        if connections > 0 {
            parts.append(connections == 1 ? String(localized: "1 connection") : String(localized: "\(connections) connections"))
        }
        return parts.joined(separator: " · ")
    }

    private func open(_ page: FfiPageNode) {
        Feedback.selection()
        workspace.open(page.id)
    }

    private func open(_ item: TaskItem) {
        Feedback.selection()
        switch item {
        case let .page(task) where task.pageId == pageID:
            // The to-do is in the folder's own note.
            workspace.revealTask = (pageID: task.pageId, index: Int(task.index))
            openAsPage()
        case let .page(task): workspace.open(task)
        case let .own(task):
            workspace.revealPersonal = task.id
            workspace.go(.tasks)
        }
    }

    private func show(_ next: Mode) { withAnimation(change) { mode = next } }

    // MARK: Header

    private func cover(height: CGFloat) -> some View {
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        return ZStack {
            FolderColor.color(for: pageID).opacity(colorScheme == .dark ? 0.08 : 0.12)
            // The ground alone while the choice is read, so that one drawing never replaces another.
            if let metadata {
                let drawn = AnyView(FolderCoverView(folderID: pageID, art: art(metadata.cover), height: height))
                if metadata.cover == .automatic, let picture, !picture.isEmpty {
                    Color.clear.overlay { FolderCoverImage(cover: picture, fallback: drawn) }.clipped()
                } else {
                    drawn.transition(.opacity)
                }
            }
        }
        .frame(height: height)
        .clipShape(shape)
        .overlay { shape.strokeBorder(Color.primary.opacity(colorScheme == .dark ? 0.10 : 0.08), lineWidth: 0.5) }
        .accessibilityHidden(true)
    }

    @ViewBuilder private func hero(_ folder: FfiPageNode, summary: String) -> some View {
        if metadata?.cover != .hidden && !beside {
            cover(height: Self.coverHeight).padding(.bottom, 16)
        }
        HStack(spacing: 12) {
            if metadata?.cover != .hidden && beside {
                cover(height: 72).frame(width: 150)
            }
            if metadata?.showsIcon != false {
                if let icon = folder.icon, !icon.isEmpty {
                    Text(icon).font(.system(size: 34)).accessibilityHidden(true)
                } else {
                    Image(systemName: "folder.fill").font(.system(size: 32)).foregroundStyle(FolderColor.color(for: pageID))
                        .accessibilityHidden(true)
                }
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(folder.title).font(.title.bold()).tracking(-0.4).lineLimit(3).foregroundStyle(Color.basaInk)
                    .accessibilityAddTraits(.isHeader)
                Text(summary).font(.subheadline).foregroundStyle(.secondary).monospacedDigit()
            }
            Spacer(minLength: 0)
            Button { customizing = true } label: { ShellSymbol("slider.horizontal.3").foregroundStyle(.secondary) }
                .accessibilityLabel("Customize folder").accessibilityIdentifier("folder.customize")
        }
    }

    private func art(_ cover: FolderLayout.Cover) -> FolderCoverArt {
        if case let .drawn(art) = cover { art } else { .automatic(folderID: pageID) }
    }

    private func actions(_ folder: FfiPageNode) -> some View {
        let focused = workspace.focusedFolder == pageID
        let columns = Array(repeating: GridItem(.flexible(), spacing: 8), count: typeSize.isAccessibilitySize ? 2 : 4)
        return LazyVGrid(columns: columns, spacing: 8) {
            action("New page", "square.and.pencil", id: "folder.newPage") {
                Feedback.snap()
                workspace.newPage(parentID: pageID)
            }
            action("New folder", "folder.badge.plus", id: "folder.newFolder") {
                Feedback.selection()
                workspace.pagePrompt = .newFolder(parent: pageID)
            }
            action(focused ? "Exit focus" : "Focus", focused ? "xmark.circle" : "scope", id: "folder.focus") {
                Feedback.snap()
                withAnimation(change) { workspace.focus(on: focused ? nil : pageID) }
            }
            .accessibilityHint(focused ? "Shows all pages in the sidebar and Search" : "Narrows the sidebar and Search to this folder")
            action(folder.hasFile ? "Open page" : "Write note", folder.hasFile ? "doc.text" : "square.and.pencil.circle",
                   id: "folder.openPage") {
                Feedback.selection()
                openAsPage()
            }
        }
    }

    private func action(_ title: LocalizedStringKey, _ icon: String, id: String, perform: @escaping () -> Void) -> some View {
        Button(action: perform) {
            VStack(spacing: 5) {
                Image(systemName: icon).font(.body.weight(.medium)).foregroundStyle(Color.basaAccent).frame(height: 22)
                Text(title).font(.caption.weight(.medium)).lineLimit(1).minimumScaleFactor(0.8)
            }
            .padding(.horizontal, 4).padding(.vertical, 8)
            .frame(maxWidth: .infinity, minHeight: 58).contentShape(Rectangle())
        }
        .buttonStyle(PressHighlightButtonStyle(cornerRadius: 14))
        .surfaceCard(cornerRadius: 14)
        .accessibilityIdentifier(id)
    }

    private var modePicker: some View {
        Picker("Show", selection: $mode.animation(change)) {
            Text(Mode.overview.title).tag(Mode.overview)
            Text(Mode.pages.title).tag(Mode.pages)
            Text(Mode.tasks.title).tag(Mode.tasks)
            Text(Mode.connections.title).tag(Mode.connections)
        }
        .pickerStyle(.segmented)
        .accessibilityIdentifier("folder.mode")
    }

    // MARK: Overview

    @ViewBuilder
    private func overview(_ tree: FolderTree, tasks: [TaskItem], connections: [FolderConnection]) -> some View {
        let sections = metadata?.sections ?? FolderLayout.Section.allCases
        if sections.isEmpty {
            note("Every section is hidden", "Choose what this folder shows in Customize folder.")
        }
        ForEach(sections) { section in
            switch section {
            case .pages: pagesPreview(tree)
            case .tasks:
                if !tasks.isEmpty {
                    ShellHeading(String(localized: "Open tasks"))
                    card {
                        taskRows(Array(tasks.prefix(Self.rowLimit)))
                        if tasks.count > Self.rowLimit {
                            Divider()
                            more(String(localized: "All \(tasks.count) tasks"), id: "folder.allTasks") {
                                showsCompleted = false
                                show(.tasks)
                            }
                        }
                    }
                }
            case .connections:
                if !connections.isEmpty {
                    ShellHeading(String(localized: "Connections"))
                    card {
                        connectionRows(Array(connections.prefix(Self.rowLimit)))
                        if connections.count > Self.rowLimit {
                            Divider()
                            more(String(localized: "All \(connections.count) connections"), id: "folder.allConnections") {
                                show(.connections)
                            }
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private func pagesPreview(_ tree: FolderTree) -> some View {
        let top = tree.top
        let pageCards = metadata?.pageCards == true
        let cards = top.filter { $0.page.isFolder || (pageCards && $0.below > 0) }
        let rest = top.filter { !($0.page.isFolder || (pageCards && $0.below > 0)) }
        if !cards.isEmpty {
            ShellHeading(cards.allSatisfy(\.page.isFolder) ? String(localized: "Folders") : String(localized: "Folders and pages"))
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12), count: typeSize.isAccessibilitySize ? 1 : 2),
                      spacing: 12) {
                ForEach(cards.prefix(Self.pageLimit)) { folderCard($0) }
            }
        }
        let hidden = cards.count > Self.pageLimit || rest.count > Self.pageLimit
        if !rest.isEmpty {
            ShellHeading(String(localized: "Pages"))
        } else if hidden {
            Color.clear.frame(height: 12)
        }
        if !rest.isEmpty || hidden {
            card {
                pageRows(tree.lines(Array(rest.prefix(Self.pageLimit)), expanded: expanded))
                if hidden {
                    if !rest.isEmpty { Divider() }
                    more(String(localized: "Show all \(tree.nodes.count) pages"), id: "folder.allPages") { show(.pages) }
                }
            }
        }
    }

    private func folderCard(_ line: FolderTree.Line) -> some View {
        let page = line.page
        let color = FolderColor.color(for: page.id)
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        return Button { open(page) } label: {
            VStack(alignment: .leading, spacing: 0) {
                FolderCoverView(folderID: page.id, art: metadata?.childCovers[page.id] ?? .automatic(folderID: page.id), height: 46)
                    .background(color.opacity(colorScheme == .dark ? 0.08 : 0.12))
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 7) {
                        if page.isFolder, page.icon?.isEmpty != false {
                            Image(systemName: "folder.fill").foregroundStyle(color).accessibilityHidden(true)
                        } else {
                            PageMark(icon: page.icon, kind: page.kind, isFolder: page.isFolder)
                        }
                        Text(page.title).fontWeight(.medium).lineLimit(1)
                    }
                    Text(verbatim: line.below == 0 ? String(localized: "Empty") : pageCount(line.below))
                        .font(.footnote).foregroundStyle(.secondary).monospacedDigit()
                }
                .padding(.horizontal, 12).padding(.vertical, 10)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .clipShape(shape).contentShape(shape)
        }
        .buttonStyle(PressHighlightButtonStyle(cornerRadius: 14))
        .surfaceCard(cornerRadius: 14)
        .contentShape(.contextMenuPreview, shape)
        .contextMenu { PageMenu(pageID: page.id) }
        .accessibilityIdentifier("folder.page.\(page.id)")
    }

    // MARK: Pages

    @ViewBuilder private func pages(_ tree: FolderTree) -> some View {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let searchable = tree.nodes.count >= Self.searchFrom
        if searchable { searchField.padding(.top, 16) }
        Group {
            if tree.nodes.isEmpty {
                note("No pages yet", "Add a page or subfolder to start organizing here.")
            } else if searchable, !term.isEmpty {
                let found = tree.nodes.filter { $0.title.localizedStandardContains(term) }
                if found.isEmpty {
                    note("No matching pages", "Try another word from the title.")
                } else {
                    let titles = Dictionary(tree.nodes.map { ($0.id, $0.title) }, uniquingKeysWith: { first, _ in first })
                    card {
                        ForEach(found, id: \.id) { page in
                            VStack(spacing: 0) {
                                pageLink(page, detail: page.parentId.flatMap { titles[$0] })
                                if page.id != found.last?.id { Divider() }
                            }
                        }
                    }
                }
            } else {
                card { pageRows(tree.lines(tree.top, expanded: expanded)) }
            }
        }
        .padding(.top, 16)
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
            TextField("Search in this folder", text: $query).autocorrectionDisabled().submitLabel(.search)
                .accessibilityIdentifier("folder.search")
            if !query.isEmpty {
                Button { query = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                        .frame(width: 44, height: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain).accessibilityLabel("Clear search")
            }
        }
        .padding(.leading, 14).padding(.trailing, query.isEmpty ? 14 : 0).frame(minHeight: 44)
        .background(Color.primary.opacity(colorScheme == .dark ? 0.09 : 0.055), in: Capsule())
    }

    private func pageRows(_ lines: [FolderTree.Line]) -> some View {
        ForEach(lines) { line in
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    pageLink(line.page)
                    if line.below > 0 { disclosure(line) }
                }
                .padding(.leading, CGFloat(min(line.level, 6)) * 20)
                if line.id != lines.last?.id { Divider() }
            }
            .transition(.opacity)
        }
    }

    private func pageLink(_ page: FfiPageNode, detail: String? = nil) -> some View {
        Button { open(page) } label: {
            HStack(spacing: 12) {
                PageMark(icon: page.icon, kind: page.kind, isFolder: page.isFolder)
                VStack(alignment: .leading, spacing: 2) {
                    Text(page.title).lineLimit(2)
                    if let detail { Text(detail).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
                }
                .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
            }
            .padding(.vertical, 6).frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
        }
        .contextMenu { PageMenu(pageID: page.id) }
        .accessibilityIdentifier("folder.page.\(page.id)")
    }

    private func disclosure(_ line: FolderTree.Line) -> some View {
        let isOpen = expanded.contains(line.id)
        return Button {
            Feedback.selection()
            withAnimation(change) { expanded.formSymmetricDifference([line.id]) }
        } label: {
            HStack(spacing: 8) {
                Text(line.below, format: .number).font(.footnote).foregroundStyle(.secondary).monospacedDigit()
                Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary)
                    .rotationEffect(.degrees(isOpen ? 90 : 0)).flipsForRightToLeftLayoutDirection(true)
            }
            .padding(.horizontal, 8).frame(minWidth: 44, minHeight: 46, alignment: .trailing).contentShape(Rectangle())
        }
        .accessibilityLabel(isOpen ? Text("Collapse \(line.page.title)") : Text("Expand \(line.page.title)"))
        .accessibilityValue(Text(verbatim: pageCount(line.below)))
        .accessibilityIdentifier("folder.expand.\(line.id)")
    }

    // MARK: Tasks

    @ViewBuilder private func tasksList(_ tasks: [TaskItem]) -> some View {
        let shown = tasks.filter { $0.done == showsCompleted }
        HStack(spacing: 8) {
            filterChip("To do", count: tasks.count { !$0.done }, completed: false)
            filterChip("Completed", count: tasks.count(where: \.done), completed: true)
        }
        .padding(.top, 12).padding(.bottom, 8)
        if !shown.isEmpty {
            card { taskRows(shown) }
        } else if pageTasks != nil {
            if showsCompleted { note("Nothing completed yet", "Tasks you finish in this folder’s pages are kept here.") }
            else if tasks.isEmpty { note("No tasks yet", "To-dos you write in this folder’s pages appear here.") }
            else { note("All caught up", "Every task in this folder is done.") }
        }
    }

    private func filterChip(_ title: LocalizedStringKey, count: Int, completed: Bool) -> some View {
        let selected = showsCompleted == completed
        return Button {
            guard !selected else { return }
            Feedback.selection()
            withAnimation(change) { showsCompleted = completed }
        } label: {
            HStack(spacing: 6) {
                Text(title).fontWeight(selected ? .semibold : .regular)
                if count > 0 { Text(count, format: .number).foregroundStyle(.secondary).monospacedDigit() }
            }
            .font(.subheadline)
            .padding(.horizontal, 14).frame(minHeight: 34)
            .background(Color.primary.opacity(selected ? 0.1 : 0.04), in: Capsule())
            // The finger's target is taller than the chip.
            .padding(.vertical, 5).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier(completed ? "folder.tasks.completed" : "folder.tasks.open")
    }

    private func taskRows(_ tasks: [TaskItem]) -> some View {
        let today = TaskDate.day(.now)
        return ForEach(tasks) { item in
            VStack(spacing: 0) {
                HStack(alignment: .top, spacing: 0) {
                    TaskCheck(item: item).accessibilityIdentifier("folder.toggle.\(item.id)")
                    Button { open(item) } label: { taskLabel(item, today: today) }
                        .accessibilityIdentifier("folder.task.\(item.id)")
                }
                .padding(.leading, -10)
                if item.id != tasks.last?.id { Divider() }
            }
            .transition(.opacity)
        }
    }

    private func taskLabel(_ item: TaskItem, today: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(item.name).strikethrough(item.done).foregroundStyle(item.done ? .secondary : .primary)
                .lineLimit(typeSize.isAccessibilitySize ? nil : 3)
            if let place = item.place { Text(place).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
            if let due = item.due {
                Text(TaskDate.relative(due, today: today) + (item.time.map { " " + TaskDate.displayTime($0) } ?? ""))
                    .font(.caption.weight(.medium)).foregroundStyle(!item.done && due < today ? Color.red : .secondary)
            }
        }
        .multilineTextAlignment(.leading)
        .padding(.vertical, 11).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
    }

    // MARK: Connections

    @ViewBuilder private func connectionsList(_ connections: [FolderConnection]) -> some View {
        if connections.isEmpty {
            note("No connections yet", "Keep the website, repository or folder of this project here.")
        } else {
            card { connectionRows(connections) }.padding(.top, 16)
        }
        Menu {
            ForEach(FolderConnection.Kind.allCases, id: \.self) { kind in
                Button {
                    connecting = ConnectionEditor.Draft(kind: kind)
                } label: { Label { Text(verbatim: kind.title) } icon: { Image(systemName: kind.symbol) } }
            }
        } label: {
            Label("Connect", systemImage: "plus").font(.subheadline.weight(.medium))
                .frame(maxWidth: .infinity, minHeight: 44).contentShape(Rectangle())
        }
        .surfaceCard(cornerRadius: 14)
        .padding(.top, 12)
        .accessibilityIdentifier("folder.connect")
        Text("Connection names and website links sync with the workspace. Repositories and folders open on your computer.")
            .font(.footnote).foregroundStyle(.secondary).padding(.horizontal, 16).padding(.top, 8)
    }

    private func connectionRows(_ connections: [FolderConnection]) -> some View {
        ForEach(connections) { connection in
            VStack(spacing: 0) {
                Group {
                    if let url = connection.link {
                        Link(destination: url) { connectionLabel(connection, detail: url.absoluteString) }
                            .accessibilityHint("Opens the website")
                    } else {
                        connectionLabel(connection, detail: connection.kind.title)
                            .accessibilityElement(children: .combine)
                    }
                }
                .contextMenu {
                    Button("Edit", systemImage: "pencil") {
                        connecting = ConnectionEditor.Draft(kind: connection.kind, old: connection)
                    }
                    Button("Remove", systemImage: "trash", role: .destructive) { disconnecting = connection }
                }
                if connection.id != connections.last?.id { Divider() }
            }
            .accessibilityIdentifier("folder.connection.\(connection.id)")
        }
    }

    private func connectionLabel(_ connection: FolderConnection, detail: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: connection.kind.symbol).foregroundStyle(.secondary).frame(width: 24).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: connection.name).foregroundStyle(Color.primary).lineLimit(1)
                Text(verbatim: detail).font(.footnote).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 0)
            if connection.url != nil {
                Image(systemName: "arrow.up.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary)
                    .accessibilityHidden(true)
            }
        }
        .padding(.vertical, 8).frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
    }

    // MARK: Parts

    /// Lazy: a folder can hold hundreds of pages.
    private func card<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        LazyVStack(alignment: .leading, spacing: 0) { content() }
            .padding(.horizontal, 16)
            .surfaceCard(cornerRadius: 14)
    }

    private func more(_ title: String, id: String, perform: @escaping () -> Void) -> some View {
        Button(action: perform) {
            Text(title).font(.subheadline.weight(.medium)).foregroundStyle(.tint).monospacedDigit()
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
        }
        .accessibilityIdentifier(id)
    }

    private func note(_ title: LocalizedStringKey, _ text: LocalizedStringKey) -> some View {
        VStack(spacing: 6) {
            Text(title).font(.headline)
            Text(text).font(.subheadline).foregroundStyle(.secondary)
        }
        .multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.vertical, 28)
    }

    private var empty: some View {
        VStack(spacing: 0) {
            PixelField(around: "folder", ink: .secondary)
            Text("Empty folder").font(.title2.bold()).padding(.top, 16).accessibilityAddTraits(.isHeader)
            Text("Add a page or subfolder to start organizing here.")
                .foregroundStyle(.secondary).multilineTextAlignment(.center).padding(.top, 6)
            Button {
                Feedback.snap()
                workspace.newPage(parentID: pageID)
            } label: {
                Label("Create a page", systemImage: "square.and.pencil")
                    .font(.headline).foregroundStyle(.white).frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.glassProminent).padding(.top, 20).accessibilityIdentifier("folder.createPage")
        }
        .padding(.top, 24)
    }
}
