import SwiftUI
import Observation

// The Tasks screen: every task of every page. Its controls say what they do: "Show" (the status filter: Open, Due, Done,
// All), "Tag" (chips for the tags written on the tasks, with their counts, and "Any tag"), a "Group: …" menu (page, tag,
// due date, kept per vault as UI state, never in a page) and "Pages" (which pages' tasks are listed). A group shows three
// rows until it is opened, the due date has a column of its own (today and overdue in the warning colour), and each group
// has a done/total meter. The header is the shared `ScreenHeader`; the screen shows `ScreenSkeleton` until the tasks are
// read.
//
// Tags: a task has its own `#tags` and its page has `tags:`. The chips, the tag filter and a row's tags use the task's own
// tags only, so a task is counted once per tag it carries and a page with two tags does not put every task under both
// chips. Group by tag lists a task once: under its first own tag, else under one heading for its page's whole tag set
// ("#a #b"), else under "No tag". A page's tags are shown once, on the heading of its group (Group by page). A chip is
// offered only for tags written on a task, so the filter matches exactly the tasks the chip counted; a page tag is
// not a chip, because it would count every task of the page.
//
// Accessibility identifiers: `tasks.view`, `tasks.header`, `tasks.count`, `tasks.filter`, `tasks.grouping`, `tasks.pages`,
// `tasks.group.<groupID>`, `tasks.more.<groupID>`, `tasks.progress.<groupID>`, `tasks.hide.<pageID>`,
// `tasks.text.<pageID>.<index>`, `tasks.pages.done`, `tasks.pages.toggle.<pageID>`.

// The store defines task identity and supplies the rows in document order.
enum TaskFilter: String, CaseIterable, Hashable {
    case open = "Open", due = "Due", done = "Done", all = "All"

    func includes(_ task: TaskItem) -> Bool {
        switch self {
        case .open: !task.checked
        case .due: !task.checked && task.due != nil
        case .done: task.checked
        case .all: true
        }
    }
}

/// What the Tasks screen groups its rows by.
enum TaskGrouping: String, CaseIterable, Hashable {
    case page, tag, due

    var title: String {
        switch self {
        case .page: String(localized: "Page")
        case .tag: String(localized: "Tag")
        case .due: String(localized: "Due date")
        }
    }
}

/// A run of rows under one heading: a page, a tag or a span of due dates.
struct TaskGroup: Identifiable {
    /// The page's id, `tag:<name>` or `due:<span>`.
    let id: String
    let title: String
    let icon: String?
    /// The page a page group stands for; `nil` for a tag or a due span.
    let pageID: PageID?
    /// The tags of the page a page group stands for, shown once on its heading; empty for a tag or a due span.
    let pageTags: [String]
    var tasks: [TaskItem]
    /// How many of the group's tasks are done, over every task of the group whatever the filters show.
    var progress: TaskProgress
}

struct TaskTagCount: Equatable, Identifiable {
    let tag: String
    let count: Int

    var id: String { tag }
}

struct TaskPageRow: Identifiable {
    let node: PageNode
    let openCount: Int
    let hidesTasks: Bool
    let hiddenByAncestor: Bool
    let hasChildren: Bool

    var id: PageID { node.id }
}

/// How many of a group's tasks are done. It counts every task of the group the store returned, whatever the status or tag
/// filter shows, so the meter does not shrink when a task is checked and leaves the Open list.
struct TaskProgress: Equatable {
    var done: Int
    var total: Int

    var fraction: Double { total == 0 ? 0 : Double(done) / Double(total) }
    /// "3/8".
    var label: String { "\(done)/\(total)" }

    static func byPage(_ tasks: [TaskItem]) -> [PageID: TaskProgress] {
        var progress: [PageID: TaskProgress] = [:]
        for task in tasks {
            progress[task.pageID, default: TaskProgress(done: 0, total: 0)].total += 1
            if task.checked { progress[task.pageID]?.done += 1 }
        }
        return progress
    }
}

/// Where a task row puts its tags and its due date: under the text, as on a phone, or in columns right of the text that
/// line up down the screen's rows.
enum TaskMetaLayout: Equatable {
    case stacked
    case columns(tags: Bool, due: Bool)

    /// The columns the listed rows need: one for tags when any row has a tag, one for dates when any row has a due date.
    /// A phone is too narrow for columns.
    static func forTasks(_ tasks: [TaskItem]) -> TaskMetaLayout {
        if PlatformMetrics.isTouch { return .stacked }
        return .columns(tags: tasks.contains { !$0.ownTags.isEmpty }, due: tasks.contains { $0.due != nil })
    }
}

/// The span of days a due date falls in, for grouping by due date and for Home's counts.
enum TaskDueSpan: Int, CaseIterable {
    case overdue, today, tomorrow, thisWeek, later, none

    var title: String {
        switch self {
        case .overdue: String(localized: "Overdue")
        case .today: String(localized: "Today")
        case .tomorrow: String(localized: "Tomorrow")
        case .thisWeek: String(localized: "This week")
        case .later: String(localized: "Later")
        case .none: String(localized: "No date")
        }
    }

    /// `thisWeek` is the five days after tomorrow, so Today, Tomorrow and This week together cover the next seven days.
    static func of(_ due: String?, now: Date = Date(), calendar: Calendar = .current) -> TaskDueSpan {
        guard let due, let date = DailyNotes.date(of: due, calendar: calendar) else { return .none }
        let today = calendar.startOfDay(for: now)
        let days = calendar.dateComponents([.day], from: today, to: date).day ?? 0
        switch days {
        case ..<0: return .overdue
        case 0: return .today
        case 1: return .tomorrow
        case 2..<7: return .thisWeek
        default: return .later
        }
    }
}

@MainActor @Observable
final class TasksModel {
    private let store: any VaultStore
    private let commands: PageCommands
    private let defaults: UserDefaults
    private let preferenceKey: String?
    private let groupingKey: String?
    private let settleDelay: Duration
    private var readRevision = 0
    private var pending: [String: Bool] = [:]
    private var keptByFilter: Set<String> = []
    @ObservationIgnored private var timers: [String: Task<Void, Never>] = [:]

    private(set) var items: [TaskItem] = []
    private(set) var settling: Set<String> = []
    private(set) var isLoaded = false
    private(set) var errorMessage: String?
    var filter: TaskFilter = .open {
        didSet { if filter != oldValue { keptByFilter.removeAll() } }
    }
    var selectedTag: String? {
        didSet {
            guard let preferenceKey else { return }
            if let selectedTag { defaults.set(selectedTag, forKey: preferenceKey) }
            else { defaults.removeObject(forKey: preferenceKey) }
        }
    }
    /// What the rows are grouped by. Kept per vault in UserDefaults, like the selected tag.
    var grouping: TaskGrouping = .page {
        didSet {
            guard grouping != oldValue, let groupingKey else { return }
            defaults.set(grouping.rawValue, forKey: groupingKey)
        }
    }

    init(store: any VaultStore, commands: PageCommands, defaults: UserDefaults = .standard,
         root: URL? = nil, settleDelay: Duration = .milliseconds(600)) {
        let path = (root ?? store.vaultRoot).map { $0.standardizedFileURL.path }
        let key = path.map { "basa.tasks.selectedTag.\($0)" }
        self.store = store
        self.commands = commands
        preferenceKey = key
        groupingKey = path.map { "basa.tasks.groupBy.\($0)" }
        selectedTag = key.flatMap { defaults.string(forKey: $0) }
        self.defaults = defaults
        self.settleDelay = settleDelay
        grouping = groupingKey.flatMap { defaults.string(forKey: $0) }.flatMap(TaskGrouping.init(rawValue:)) ?? .page
    }

    var openCount: Int { items.count(where: { !$0.checked }) }
    var doneCount: Int { items.count - openCount }
    var dueCount: Int { items.count(where: TaskFilter.due.includes) }
    var listedCount: Int { items.count(where: filter.includes) }
    var tagCounts: [TaskTagCount] { Self.tagCounts(of: items.filter(filter.includes), selected: selectedTag) }
    var groups: [TaskGroup] {
        Self.grouped(of: items, filter: filter, tag: selectedTag, keeping: keptByFilter, by: grouping)
    }

    func openTasks(limit: Int) -> [TaskItem] {
        Array(items.lazy.filter { !$0.checked || self.settling.contains($0.id) }.prefix(max(0, limit)))
    }

    /// The open tasks due in the week from today (today, tomorrow and the five days after) and the ones overdue.
    func dueCounts(now: Date = Date(), calendar: Calendar = .current) -> (thisWeek: Int, overdue: Int) {
        var week = 0
        var overdue = 0
        for task in items where !task.checked {
            switch TaskDueSpan.of(task.due, now: now, calendar: calendar) {
            case .overdue: overdue += 1
            case .today, .tomorrow, .thisWeek: week += 1
            case .later, .none: break
            }
        }
        return (week, overdue)
    }

    func reload() async {
        readRevision += 1
        let revision = readRevision
        do {
            var fresh = try await store.tasks()
            guard revision == readRevision, !Task.isCancelled else { return }
            for index in fresh.indices {
                if let value = pending[fresh[index].id] { fresh[index].checked = value }
            }
            items = fresh
            isLoaded = true
            errorMessage = nil
        } catch {
            if revision == readRevision, !Task.isCancelled { errorMessage = error.localizedDescription }
        }
    }

    func toggle(_ task: TaskItem) async {
        let id = task.id
        guard pending[id] == nil, let row = items.firstIndex(where: { $0.id == id }) else { return }
        let checked = !items[row].checked
        errorMessage = nil
        pending[id] = checked
        items[row].checked = checked
        clearTimer(id)
        // A task the new state takes out of the current filter stays listed while its change plays, then leaves.
        let leavesFilter = (checked && filter != .all && filter != .done) || (!checked && filter == .done)
        if leavesFilter { keptByFilter.insert(id) }
        if checked || leavesFilter {
            settling.insert(id)
            timers[id] = Task { [weak self, settleDelay] in
                do { try await Task.sleep(for: settleDelay) }
                catch { return } // A newer toggle or a refusal removed this pin.
                if !Task.isCancelled { self?.clearTimer(id) }
            }
        }
        defer {
            pending[id] = nil
            readRevision += 1 // Do not apply a read that started before this write was resolved.
        }
        do {
            try await commands.setTaskChecked(pageID: task.pageID, index: task.index, checked: checked)
        } catch {
            if let current = items.firstIndex(where: { $0.id == id }) { items[current].checked = !checked }
            clearTimer(id)
            errorMessage = error.localizedDescription
        }
    }

    private func clearTimer(_ id: String) {
        timers.removeValue(forKey: id)?.cancel()
        settling.remove(id)
        keptByFilter.remove(id)
    }

    func setPageHidden(_ page: PageID, _ hidden: Bool) async {
        do {
            try await commands.setHideTasks(page, hidden)
            await reload()
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    /// The headings a task is listed under: its page, one tag heading (none: "No tag"), or its due span.
    private struct GroupKey {
        var id: String
        var title: String
        var icon: String? = nil
        var pageID: PageID? = nil
        var pageTags: [String] = []
        var rank = 0
    }

    private static func key(of task: TaskItem, by grouping: TaskGrouping, now: Date, calendar: Calendar) -> GroupKey {
        switch grouping {
        case .page:
            return GroupKey(id: task.pageID, title: task.pageTitle, icon: task.pageIcon, pageID: task.pageID,
                            pageTags: task.pageTags)
        case .tag:
            if let first = task.ownTags.first { return GroupKey(id: "tag:" + first.lowercased(), title: "#" + first) }
            if task.pageTags.isEmpty { return GroupKey(id: "tag:", title: String(localized: "No tag"), rank: 1) }
            return GroupKey(id: "tag:" + task.pageTags.map { $0.lowercased() }.joined(separator: " "),
                            title: task.pageTags.map { "#" + $0 }.joined(separator: " "))
        case .due:
            let span = TaskDueSpan.of(task.due, now: now, calendar: calendar)
            return GroupKey(id: "due:\(span)", title: span.title, rank: span.rawValue)
        }
    }

    static func grouped(of tasks: [TaskItem], filter: TaskFilter, tag: String? = nil,
                        keeping: Set<String> = [], by grouping: TaskGrouping = .page,
                        now: Date = Date(), calendar: Calendar = .current) -> [TaskGroup] {
        let selection = tag?.lowercased()
        let descendant = selection.map { $0 + "/" }
        var progress: [String: TaskProgress] = [:]
        var groups: [TaskGroup] = []
        var groupIndex: [String: Int] = [:]
        var ranks: [String: Int] = [:]
        for task in tasks {
            let key = key(of: task, by: grouping, now: now, calendar: calendar)
            progress[key.id, default: TaskProgress(done: 0, total: 0)].total += 1
            if task.checked { progress[key.id]?.done += 1 }
            guard filter.includes(task) || keeping.contains(task.id) else { continue }
            if let selection, let descendant, !task.ownTags.contains(where: {
                let name = $0.lowercased()
                return name == selection || name.hasPrefix(descendant)
            }) { continue }
            if let existing = groupIndex[key.id] {
                groups[existing].tasks.append(task)
            } else {
                groupIndex[key.id] = groups.count
                ranks[key.id] = key.rank
                groups.append(TaskGroup(id: key.id, title: key.title, icon: key.icon, pageID: key.pageID,
                                        pageTags: key.pageTags, tasks: [task],
                                        progress: TaskProgress(done: 0, total: 0)))
            }
        }
        for index in groups.indices { groups[index].progress = progress[groups[index].id] ?? groups[index].progress }
        switch grouping {
        case .page: break // the core's order
        case .tag:
            groups.sort { (ranks[$0.id] ?? 0, $0.title.lowercased()) < (ranks[$1.id] ?? 0, $1.title.lowercased()) }
        case .due:
            groups.sort { (ranks[$0.id] ?? 0) < (ranks[$1.id] ?? 0) }
        }
        return groups
    }

    static func tagCounts(of tasks: [TaskItem], selected: String? = nil) -> [TaskTagCount] {
        var counts: [String: TaskTagCount] = [:]
        for task in tasks {
            var seen: Set<String> = []
            for tag in task.ownTags {
                var prefix = tag[...]
                while !prefix.isEmpty {
                    let key = prefix.lowercased()
                    if seen.insert(key).inserted {
                        let previous = counts[key]
                        counts[key] = TaskTagCount(tag: previous?.tag ?? String(prefix), count: (previous?.count ?? 0) + 1)
                    }
                    guard let slash = prefix.lastIndex(of: "/") else { break }
                    prefix = prefix[..<slash]
                }
            }
        }
        if let selected, counts[selected.lowercased()] == nil {
            counts[selected.lowercased()] = TaskTagCount(tag: selected, count: 0)
        }
        return counts.values.sorted { first, second in
            first.tag.lowercased().split(separator: "/").lexicographicallyPrecedes(second.tag.lowercased().split(separator: "/"))
        }
    }

    static func pageRows(tree: PageTree, items: [TaskItem], hiding: Set<PageID>, collapsed: Set<PageID>) -> [TaskPageRow] {
        var totals = Dictionary(uniqueKeysWithValues: hiding.map { ($0, 0) })
        var parentIDs: Set<PageID> = []
        for task in items { totals[task.pageID, default: 0] += task.checked ? 0 : 1 }
        for node in tree.nodes.reversed() {
            if let total = totals[node.id], let parent = node.parentID {
                parentIDs.insert(parent)
                totals[parent, default: 0] += total
            }
        }

        var rows: [TaskPageRow] = []
        func append(_ nodes: [PageNode], ancestorHidden: Bool) {
            for node in nodes {
                guard let openCount = totals[node.id] else { continue }
                let hidden = hiding.contains(node.id)
                rows.append(TaskPageRow(node: node, openCount: openCount, hidesTasks: hidden,
                                        hiddenByAncestor: ancestorHidden, hasChildren: parentIDs.contains(node.id)))
                if !collapsed.contains(node.id) {
                    append(tree.children(of: node.id), ancestorHidden: ancestorHidden || hidden)
                }
            }
        }
        append(tree.roots, ancestorHidden: false)
        return rows
    }
}

struct TasksView: View {
    let state: AppState
    let models: ShellModels
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.shellPalette) private var palette
    @State private var showsPages = false
    /// The groups opened past their first three rows; opening is a view state of this visit only.
    @State private var openGroups: Set<String> = []

    /// A group longer than this shows this many rows until it is opened.
    static let collapsedRows = 3
    /// The width of the grey word before a control row ("Show", "Tag"), so that the two rows' controls line up.
    static let controlLabelWidth: CGFloat = 36

    private var model: TasksModel { models.tasks }
    private var hiddenPages: Int { models.commands.hiddenPages.count }

    var body: some View {
        let groups = model.groups
        let layout = TaskMetaLayout.forTasks(groups.flatMap(\.tasks))
        ScreenPage(
            title: String(localized: "Tasks"), systemImage: Route.tasks.systemImage, count: model.isLoaded ? model.openCount : nil,
            identifier: "tasks", isLoaded: model.isLoaded || model.errorMessage != nil
        ) {
        } content: {
            VStack(alignment: .leading, spacing: 10) {
                showRow
                tagRow
            }
            if let error = model.errorMessage {
                Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
            }
            if model.isLoaded {
                if groups.isEmpty {
                    CollectionEmptyState(systemImage: "checklist", message: String(localized: "No tasks match these filters."))
                }
                ForEach(groups) { group in
                    groupSection(group, layout: layout)
                        .transition(TaskMotion.leaving(reduceMotion: reduceMotion))
                }
            }
        }
        .animation(reduceMotion ? nil : TaskMotion.collapse, value: model.settling)
        .task { if !model.isLoaded { await model.reload() } }
        .sheet(isPresented: $showsPages) { TaskPagesSheet(models: models) }
    }

    /// "Show": which tasks by status, with "Group" and "Pages" at the other end of the row (below it on a phone).
    @ViewBuilder private var showRow: some View {
        let show = controlRow(String(localized: "Show")) { statusButtons }
        let options = HStack(spacing: 6) { groupMenu; pagesButton }
        if PlatformMetrics.isTouch {
            VStack(alignment: .leading, spacing: 8) { show; options }
        } else {
            HStack(spacing: 12) { show; Spacer(minLength: 0); options }
        }
    }

    /// "Tag": the tags written on the tasks; "Any tag" shows the tasks whatever their tags.
    private var tagRow: some View {
        controlRow(String(localized: "Tag")) {
            ScrollView(.horizontal) {
                HStack(spacing: 5) {
                    chip(String(localized: "Any tag · \(model.listedCount)"), active: model.selectedTag == nil,
                         help: String(localized: "Show the tasks whatever their tags")) { model.selectedTag = nil }
                    ForEach(model.tagCounts) { item in
                        chip("#\(item.tag) · \(item.count)", active: model.selectedTag?.lowercased() == item.tag.lowercased(),
                             help: String(localized: "Show only the tasks tagged #\(item.tag)")) {
                            model.selectedTag = item.tag
                        }
                    }
                }
            }
            .scrollIndicators(.hidden)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Filter by tag")
        .accessibilityIdentifier("tasks.tags")
    }

    /// A control with a short grey word before it that says what the control does.
    private func controlRow<Control: View>(_ label: String, @ViewBuilder _ control: () -> Control) -> some View {
        HStack(spacing: 8) {
            Text(label)
                .font(.callout)
                .foregroundStyle(.secondary)
                .frame(width: Self.controlLabelWidth, alignment: .leading)
                .accessibilityHidden(true)
            control()
        }
    }

    private var statusButtons: some View {
        Picker("Show", selection: Binding(get: { model.filter }, set: { model.filter = $0 })) {
            Text("Open \(model.openCount)").tag(TaskFilter.open)
            Text("Due \(model.dueCount)").tag(TaskFilter.due)
            Text("Done \(model.doneCount)").tag(TaskFilter.done)
            Text("All \(model.items.count)").tag(TaskFilter.all)
        }
        .labelsHidden()
        .pickerStyle(.segmented)
        .fixedSize(horizontal: true, vertical: false)
        .help("Show the open tasks, the ones with a due date, the done ones or all of them")
        .accessibilityLabel("Show tasks")
        .accessibilityIdentifier("tasks.filter")
    }

    private var groupMenu: some View {
        Menu {
            Picker("Group by", selection: Binding(get: { model.grouping }, set: { model.grouping = $0 })) {
                ForEach(TaskGrouping.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .pickerStyle(.inline)
        } label: {
            optionLabel(String(localized: "Group: \(model.grouping.title)"), systemImage: "rectangle.3.group", chevron: true)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help("Group the tasks by page, tag or due date")
        .accessibilityLabel("Group tasks by \(model.grouping.title.lowercased())")
        .accessibilityIdentifier("tasks.grouping")
    }

    private var pagesButton: some View {
        Button { showsPages = true } label: {
            optionLabel(hiddenPages == 0 ? String(localized: "Pages") : String(localized: "Pages · \(hiddenPages) hidden"), systemImage: "eye", chevron: false)
        }
        .buttonStyle(.plain)
        .ringButton(cornerRadius: CardRadius.control)
        .help("Choose which pages' tasks are listed")
        .accessibilityLabel(hiddenPages == 0 ? "Choose which pages' tasks are listed" : "Pages in Tasks, \(hiddenPages) hidden")
        .accessibilityIdentifier("tasks.pages")
    }

    /// The look of a button that changes the list rather than filters it: control radius and a hairline border, where the
    /// filters are filled capsules.
    private func optionLabel(_ title: String, systemImage: String, chevron: Bool) -> some View {
        HStack(spacing: 5) {
            Image(systemName: systemImage)
            Text(title)
            if chevron { Image(systemName: "chevron.down").font(.caption2.weight(.semibold)) }
        }
        .font(.callout)
        .foregroundStyle(.secondary)
        .padding(.horizontal, 8).padding(.vertical, 4)
        .overlay(RoundedRectangle(cornerRadius: CardRadius.control)
            .strokeBorder(palette?.separator ?? Color.hairline, lineWidth: 1))
        .contentShape(RoundedRectangle(cornerRadius: CardRadius.control))
        .touchTarget()
    }

    private func chip(_ title: String, active: Bool, help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.callout)
                .padding(.horizontal, 8).padding(.vertical, 4)
                .foregroundStyle(active ? Color.accentColor : Color.secondary)
                .background(active ? Color.accentColor.opacity(0.13) : Color.secondary.opacity(0.08), in: Capsule())
                .touchTarget()
        }
        .ringButton(cornerRadius: 13)
        .help(help)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    private func groupSection(_ group: TaskGroup, layout: TaskMetaLayout) -> some View {
        let isOpen = openGroups.contains(group.id)
        let hidden = isOpen ? 0 : max(0, group.tasks.count - Self.collapsedRows)
        let shown = hidden == 0 ? group.tasks : Array(group.tasks.prefix(Self.collapsedRows))
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                groupTitle(group)
                Spacer()
                TaskMeter(progress: group.progress)
                    .accessibilityIdentifier("tasks.progress.\(group.id)")
                if let pageID = group.pageID {
                    Menu {
                        Button("Hide This Page's Tasks") {
                            Task { await model.setPageHidden(pageID, true) }
                        }
                    } label: {
                        Image(systemName: "ellipsis").touchTarget()
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    .accessibilityLabel("Task options for \(group.title)")
                    .accessibilityIdentifier("tasks.hide.\(pageID)")
                }
            }
            Divider()
            ForEach(shown) { task in
                TaskRow(task: task, layout: layout, onToggle: { Task { await model.toggle(task) } },
                        onSelectTag: { model.selectedTag = $0 }, onOpen: { state.tabs.open(task.pageID) })
                    .transition(TaskMotion.leaving(reduceMotion: reduceMotion))
            }
            if group.tasks.count > Self.collapsedRows {
                Button {
                    if isOpen { openGroups.remove(group.id) } else { openGroups.insert(group.id) }
                } label: {
                    Text(isOpen ? "Show fewer" : "Show \(hidden) more").font(.callout).touchTarget()
                }
                .linkButtonStyle()
                .accessibilityIdentifier("tasks.more.\(group.id)")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("tasks.group.\(group.id)")
    }

    @ViewBuilder private func groupTitle(_ group: TaskGroup) -> some View {
        if let pageID = group.pageID {
            HStack(spacing: 8) {
                Button { state.tabs.open(pageID) } label: {
                    HStack {
                        PageRefIcon(icon: group.icon)
                        Text(group.title).font(.headline)
                    }
                    .touchTarget()
                }
                .ringButton(cornerRadius: 4)
                // The page's own tags, once, here and not on each of its rows.
                ForEach(group.pageTags, id: \.self) { tag in
                    Text("#\(tag)").lineLimit(1).cardChip()
                        .accessibilityLabel("Page tag \(tag)")
                }
            }
        } else {
            Text(group.title).font(.headline).touchTarget()
        }
    }
}

private struct TaskPagesSheet: View {
    let models: ShellModels
    @Environment(\.dismiss) private var dismiss
    @State private var collapsed: Set<PageID> = []

    var body: some View {
        let hidden = Set(models.commands.hiddenPages.map(\.id))
        let rows = TasksModel.pageRows(tree: models.sidebar.tree, items: models.tasks.items,
                                       hiding: hidden, collapsed: collapsed)
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Pages in Tasks").font(.headline).accessibilityAddTraits(.isHeader)
                Text("Turn a page off to leave its tasks and its subpages’ tasks out of Tasks. The page keeps them.")
                    .foregroundStyle(.secondary)
                if let message = models.tasks.errorMessage { Text(message).foregroundStyle(.red) }
            }
            .padding()
            Divider()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 4) {
                    ForEach(rows) { row in pageRow(row) }
                }
                .padding()
            }
            Divider()
            HStack {
                Spacer()
                Button { dismiss() } label: { Text("Done").touchTarget() }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("tasks.pages.done")
            }
            .padding()
        }
        #if os(macOS)
        .frame(minWidth: 460, idealWidth: 520, minHeight: 420, idealHeight: 550)
        #endif
        .onEscape { dismiss() }
    }

    private func pageRow(_ row: TaskPageRow) -> some View {
        let isCollapsed = collapsed.contains(row.id)
        let visible = !row.hidesTasks && !row.hiddenByAncestor
        return HStack(spacing: 6) {
            if row.hasChildren {
                Button {
                    if isCollapsed { collapsed.remove(row.id) } else { collapsed.insert(row.id) }
                } label: {
                    Image(systemName: isCollapsed ? "chevron.right" : "chevron.down")
                        .font(.caption).frame(width: 15).touchTarget()
                }
                .ringButton(cornerRadius: 4)
                .accessibilityLabel(isCollapsed ? "Expand \(row.node.title)" : "Collapse \(row.node.title)")
            } else {
                Color.clear.frame(width: PlatformMetrics.isTouch ? 44 : 15, height: 1).accessibilityHidden(true)
            }
            Toggle(isOn: Binding(get: { visible }, set: { listed in
                Task { await models.tasks.setPageHidden(row.id, !listed) }
            })) {
                HStack(spacing: 6) {
                    PageNodeIcon(node: row.node)
                    Text(models.sidebar.displayTitle(of: row.node))
                    Spacer(minLength: 4)
                    Text(visible ? "\(row.openCount) open" : "hidden")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            .checkboxToggleStyle()
            .disabled(row.hiddenByAncestor)
            .accessibilityIdentifier("tasks.pages.toggle.\(row.id)")
        }
        .padding(.leading, CGFloat(min(row.node.depth, PlatformMetrics.isTouch ? 5 : 12)) * 12)
    }
}

enum TaskMotion {
    static let collapse: Animation = .easeInOut(duration: 0.25)

    /// How a row or a group enters and leaves the list: it fades while the gap it leaves closes, so the rows below
    /// slide up with it instead of jumping when it is gone.
    static func leaving(reduceMotion: Bool) -> AnyTransition {
        reduceMotion ? .identity : AnyTransition(Settle())
    }

    private struct Settle: Transition {
        func body(content: Content, phase: TransitionPhase) -> some View {
            Collapse(progress: phase.isIdentity ? 1 : 0) {
                content.opacity(phase.isIdentity ? 1 : 0)
            }
            .clipped()
        }
    }

    /// Lays its one child out at its own height scaled by `progress` (1: whole, 0: none), top-aligned.
    private struct Collapse: Layout {
        var progress: Double

        var animatableData: Double {
            get { progress }
            set { progress = newValue }
        }

        func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
            let size = subviews.first?.sizeThatFits(proposal) ?? .zero
            return CGSize(width: size.width, height: size.height * progress)
        }

        func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
            subviews.first?.place(at: bounds.origin, anchor: .topLeading,
                                  proposal: ProposedViewSize(width: bounds.width, height: nil))
        }
    }
}

/// The done-over-total count of a page's tasks with a bar: "3/8".
struct TaskMeter: View {
    let progress: TaskProgress

    var body: some View {
        HStack(spacing: 6) {
            Capsule()
                .fill(Color.primary.opacity(0.08))
                .frame(width: 44, height: 4)
                .overlay(alignment: .leading) {
                    GeometryReader { bar in
                        Capsule()
                            .fill(progress.done == progress.total ? Color.green : Color.accentColor)
                            .frame(width: bar.size.width * progress.fraction)
                    }
                }
            Text(progress.label)
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(progress.done) of \(progress.total) tasks done")
    }
}

struct TaskRow: View {
    static let tagColumnWidth: CGFloat = 176
    static let dueColumnWidth: CGFloat = 92
    /// Space above and below a row's text; with the 4 pt between rows it sets the pitch of the list.
    static let verticalPadding: CGFloat = PlatformMetrics.isTouch ? 2 : 5

    let task: TaskItem
    var layout: TaskMetaLayout = .stacked
    let onToggle: () -> Void
    let onSelectTag: (String) -> Void
    let onOpen: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Button(action: onToggle) {
                checkbox.padding(.top, PlatformMetrics.isTouch ? 0 : 2).touchTarget()
            }
            .ringButton(cornerRadius: 4)
            .accessibilityLabel(task.checked ? "Mark incomplete" : "Mark complete")
            .accessibilityValue(task.checked ? "Checked" : "Unchecked")
            VStack(alignment: .leading, spacing: 2) {
                Button(action: onOpen) {
                    taskText
                    .multilineTextAlignment(.leading)
                    .touchTarget()
                }
                .ringButton(cornerRadius: 4)
                .accessibilityIdentifier("tasks.text.\(task.pageID).\(task.index)")
                if layout == .stacked, task.due != nil || !task.ownTags.isEmpty { metadata }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if case .columns(let tags, let due) = layout {
                if tags { tagColumn }
                if due { dueColumn }
            }
        }
        .padding(.vertical, Self.verticalPadding)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.26), value: task.checked)
    }

    private var taskText: some View {
        Text(task.displayText)
            .overlay(alignment: .leading) {
                Text(task.displayText).strikethrough()
                    .mask(alignment: .leading) {
                        GeometryReader { layout in
                            Rectangle().frame(width: task.checked ? layout.size.width : 0)
                        }
                    }
                    .accessibilityHidden(true)
            }
            .foregroundStyle(task.checked ? Color.secondary : Color.primary)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.26), value: task.checked)
    }

    /// The due date and the tags under the text, for Home and for a phone.
    private var metadata: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 6) {
                dueLabelView
                ForEach(task.ownTags, id: \.self) { tag in tagButton(tag) }
            }
        }
        .scrollIndicators(.hidden)
    }

    /// The tags in a column of fixed width, right-aligned when they fit and scrolling when they do not.
    private var tagColumn: some View {
        let chips = HStack(spacing: 6) { ForEach(task.ownTags, id: \.self) { tag in tagButton(tag) } }
        return ViewThatFits(in: .horizontal) {
            chips.fixedSize()
            ScrollView(.horizontal) { chips }.scrollIndicators(.hidden)
        }
        .frame(width: Self.tagColumnWidth, alignment: .trailing)
    }

    /// The due date in a column of fixed width, so the dates line up down the page's rows.
    private var dueColumn: some View {
        dueLabelView
            .frame(width: Self.dueColumnWidth, alignment: .trailing)
            .padding(.top, 2)
    }

    @ViewBuilder private var dueLabelView: some View {
        if let date = Self.dueLabel(task.due) {
            Label(date.text, systemImage: "calendar")
                .font(.caption.monospacedDigit())
                .foregroundStyle(Self.dueColor(overdue: date.overdue, today: date.today, checked: task.checked))
                .lineLimit(1)
        }
    }

    private func tagButton(_ tag: String) -> some View {
        Button { onSelectTag(tag) } label: {
            Text("#\(tag)").lineLimit(1).cardChip().touchTarget()
        }
        .ringButton(cornerRadius: CardRadius.chip)
    }

    private var checkbox: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 4)
                .strokeBorder(task.checked ? Color.accentColor : Color.secondary, lineWidth: 1)
                .background(task.checked ? Color.accentColor : .clear, in: RoundedRectangle(cornerRadius: 4))
            Path { tick in
                tick.move(to: CGPoint(x: 4, y: 8))
                tick.addLine(to: CGPoint(x: 7, y: 11))
                tick.addLine(to: CGPoint(x: 12, y: 5))
            }
            .trim(from: 0, to: task.checked ? 1 : 0)
            .stroke(.white, style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round))
            .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: task.checked)
            if !reduceMotion {
                Circle().stroke(Color.accentColor, lineWidth: 1.5)
                    .phaseAnimator([0, 1, 2], trigger: task.checked) { ring, phase in
                        ring.scaleEffect(phase == 0 ? 1 : 1.8).opacity(phase == 1 && task.checked ? 0.6 : 0)
                    } animation: { _ in .easeOut(duration: 0.14) }
            }
        }
        .frame(width: 16, height: 16)
        // An unchecked box is a stroke over a clear fill, and a button style hit-tests only what its label draws, so
        // without a shape the centre of an empty box would pass the click through.
        .contentShape(Rectangle())
        .scaleEffect(task.checked ? 1 : 0.92)
        .animation(reduceMotion ? nil : .spring(duration: 0.28, bounce: 0.45), value: task.checked)
    }

    static func dueLabel(
        _ key: String?, now: Date = Date(), calendar: Calendar = .current
    ) -> (text: String, overdue: Bool, today: Bool)? {
        guard let key, let date = DailyNotes.date(of: key, calendar: calendar) else { return nil }
        let today = calendar.startOfDay(for: now)
        if date == today { return (String(localized: "Today"), false, true) }
        if date == calendar.date(byAdding: .day, value: 1, to: today).map(calendar.startOfDay(for:)) {
            return (String(localized: "Tomorrow"), false, false)
        }
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.setLocalizedDateFormatFromTemplate(calendar.isDate(date, equalTo: now, toGranularity: .year) ? "MMMd" : "yMMMd")
        return (formatter.string(from: date), date < today, false)
    }

    /// Today and overdue are in the warning colour; a checked task is grey whatever its date.
    static func dueColor(overdue: Bool, today: Bool, checked: Bool) -> Color {
        (overdue || today) && !checked ? .orange : .secondary
    }
}

extension TaskItem {
    /// The text as a row draws it: the trailing `#tag` words that the row's tag chips already show are left out. A tag in
    /// the middle of the sentence stays, so does the whole text when it is only tags. Display only: the file, the
    /// task's index and the toggle use `text`.
    var displayText: String {
        func trimmedEnd(_ text: Substring) -> Substring {
            var text = text
            while text.last?.isWhitespace == true { text.removeLast() }
            return text
        }
        var shown = trimmedEnd(Substring(text))
        let chips = Set(ownTags.map { $0.lowercased() })
        while true {
            let start = shown.lastIndex(where: \.isWhitespace).map(shown.index(after:)) ?? shown.startIndex
            let word = shown[start...]
            guard word.first == "#", chips.contains(word.dropFirst().lowercased()) else { break }
            shown = trimmedEnd(shown[..<start])
        }
        return shown.isEmpty ? text : String(shown)
    }
}

