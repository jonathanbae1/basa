import SwiftUI

/// A to-do of a page, or one of the person's own tasks (`Basa Tasks/`). Every list shows them together; a change goes
/// back to where the task is stored.
enum TaskItem: Identifiable, Hashable {
    case page(FfiTask)
    case own(FfiTodo)

    var id: String {
        switch self {
        case let .page(task): "page.\(task.shellID)"
        case let .own(task): "own.\(task.id)"
        }
    }

    var name: String {
        let text = switch self {
        case let .page(task): task.text
        case let .own(task): task.title
        }
        return text.isEmpty ? String(localized: "Untitled task") : text
    }

    var done: Bool {
        switch self {
        case let .page(task): task.checked
        case let .own(task): task.done
        }
    }

    var due: String? {
        switch self {
        case let .page(task): task.due
        case let .own(task): task.due
        }
    }

    var time: String? {
        switch self {
        case let .page(task): task.remindAt
        case let .own(task): task.time
        }
    }

    var tags: [String] {
        switch self {
        case let .page(task): task.tags
        case let .own(task): task.tags
        }
    }

    /// The page the to-do is written in, unless the page is named after it, or the list of an own task.
    var place: String? {
        switch self {
        case let .page(task): task.pageTitle == task.text ? nil : task.pageTitle
        case let .own(task): task.list.isEmpty ? nil : task.list
        }
    }

    /// To-dos of pages have no priority and no position of their own: they follow the own tasks.
    fileprivate var priority: UInt8 { if case let .own(task) = self { task.priority } else { 0 } }
    fileprivate var position: Int64 { if case let .own(task) = self { task.order } else { .max } }

    fileprivate func matches(_ term: String) -> Bool {
        let texts = switch self {
        case let .page(task): [task.text, task.pageTitle]
        case let .own(task): [task.title, task.notes] + task.subtasks.map(\.title)
        }
        return (texts + tags.map { "#\($0)" }).contains { $0.localizedStandardContains(term) }
    }
}

/// What Tasks shows: every open task, unless it is narrowed.
struct TaskFilter: Equatable {
    enum Scope: Hashable {
        case open, today, upcoming, overdue, undated, completed
        /// Own tasks only: a to-do of a page is in its page, not in a list.
        case inbox, list(String)

        static let dates: [Scope] = [.open, .today, .upcoming, .overdue, .undated, .completed]

        var title: String {
            switch self {
            case .open: String(localized: "All open tasks")
            case .today: String(localized: "Today")
            case .upcoming: String(localized: "Upcoming")
            case .overdue: String(localized: "Overdue")
            case .undated: String(localized: "No date")
            case .completed: String(localized: "Completed")
            case .inbox: String(localized: "Inbox")
            case let .list(name): name
            }
        }
    }

    var scope = Scope.open
    var tag: String?
    var query = ""

    func includes(_ item: TaskItem, today: String) -> Bool {
        guard item.done == (scope == .completed) else { return false }
        if let tag, !item.tags.contains(tag) { return false }
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard term.isEmpty || item.matches(term) else { return false }
        switch scope {
        case .open, .completed: return true
        case .today: return item.due.map { $0 <= today } ?? false
        case .upcoming: return item.due.map { $0 > today } ?? false
        case .overdue: return item.due.map { $0 < today } ?? false
        case .undated: return item.due == nil
        case .inbox: if case let .own(task) = item { return task.list.isEmpty } else { return false }
        case let .list(name): if case let .own(task) = item { return task.list == name } else { return false }
        }
    }
}

/// How Tasks groups its lines.
enum TaskGroupBy: String, CaseIterable, Identifiable {
    case due, page, tag
    var id: String { rawValue }

    var title: LocalizedStringKey {
        switch self {
        case .due: "Due date"
        case .page: "Page"
        case .tag: "Tag"
        }
    }
}

struct TaskSection: Identifiable, Equatable {
    /// The due bucket of a due-date group.
    enum Due: String, CaseIterable {
        case overdue, today, upcoming, undated

        var title: String {
            switch self {
            case .overdue: String(localized: "Overdue")
            case .today: String(localized: "Today")
            case .upcoming: String(localized: "Upcoming")
            case .undated: String(localized: "No date")
            }
        }
    }

    let id: String
    let title: String
    var due: Due?
    var items: [TaskItem]

    /// `items` grouped as the desktop groups them: pages and lists in the order their first task shows, tags by name
    /// with untagged tasks last, due dates from overdue to none. The order within a group is the order given.
    static func group(_ items: [TaskItem], by: TaskGroupBy, today: String) -> [TaskSection] {
        var groups: [TaskSection] = []
        var index: [String: Int] = [:]
        for item in items {
            let key: String, title: String
            var due: Due?
            switch by {
            case .due:
                let bucket: Due = if let day = item.due { day < today ? .overdue : day == today ? .today : .upcoming }
                    else { .undated }
                (key, title, due) = ("due.\(bucket.rawValue)", bucket.title, bucket)
            case .page:
                switch item {
                case let .page(task): (key, title) = ("page.\(task.pageId)", task.pageTitle)
                case let .own(task):
                    (key, title) = ("list.\(task.list)", task.list.isEmpty ? String(localized: "Inbox") : task.list)
                }
            case .tag:
                let tags: [String] = switch item {
                case let .page(task): task.ownTags.first.map { [$0] } ?? task.pageTags
                case let .own(task): Array(task.tags.prefix(1))
                }
                key = "tag.\(tags.joined(separator: " ").lowercased())"
                title = tags.isEmpty ? String(localized: "No tag") : tags.map { "#\($0)" }.joined(separator: " ")
            }
            if let at = index[key] { groups[at].items.append(item) }
            else {
                index[key] = groups.count
                groups.append(TaskSection(id: key, title: title, due: due, items: [item]))
            }
        }
        switch by {
        case .page: break
        case .due:
            groups.sort { Due.allCases.firstIndex(of: $0.due ?? .undated)! < Due.allCases.firstIndex(of: $1.due ?? .undated)! }
        case .tag:
            groups.sort { ($0.id == "tag." ? 1 : 0, $0.id) < ($1.id == "tag." ? 1 : 0, $1.id) }
        }
        return groups
    }
}

/// The last tick, as it can be taken back.
enum CompletedTask: Hashable {
    /// The to-do as it was ticked.
    case page(FfiTask)
    /// A repeating task moves to its next day and clears its subtasks instead of being done, so all of it is kept.
    case own(FfiTodo, before: FfiTodo)

    var message: String {
        switch self {
        case let .page(task): return String(localized: "Completed “\(TaskItem.page(task).name)”")
        case let .own(task, _):
            let name = TaskItem.own(task).name
            guard !task.done, let due = task.due else { return String(localized: "Completed “\(name)”") }
            return String(localized: "Completed “\(name)”. Next: \(TaskDate.relative(due))")
        }
    }
}

struct ShellTasks: View {
    private enum Order: String, CaseIterable {
        case due, priority, title, manual

        var name: LocalizedStringKey {
            switch self {
            case .due: "Due date"
            case .priority: "Priority"
            case .title: "Title"
            case .manual: "Manual"
            }
        }

        /// `items` hold the own tasks in their stored order, then the to-dos of pages.
        func arrange(_ items: [TaskItem]) -> [TaskItem] {
            switch self {
            case .due: items.sorted { ($0.due ?? "~", $0.time ?? "~", $0.position) < ($1.due ?? "~", $1.time ?? "~", $1.position) }
            case .priority: items.sorted { ($1.priority, $0.position) < ($0.priority, $1.position) }
            case .title: items.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
            case .manual: items
            }
        }
    }

    private struct Editing: Identifiable {
        let task: FfiTodo
        let isNew: Bool
        var id: String { task.id }
    }

    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("tasks.order") private var order = Order.due
    @AppStorage("tasks.group") private var groupBy = TaskGroupBy.due
    /// The folded groups, one per line.
    @AppStorage("tasks.collapsed") private var collapsed = ""
    @State private var pageTasks: [FfiTask]?
    @State private var searching = false
    @State private var choosingPages = false
    @State private var lists = false
    @State private var editing: Editing?
    @State private var scheduling: FfiTask?
    @State private var deleting: FfiTodo?
    @State private var quick = ""
    @State private var saving = false
    /// A task just added that the filter does not show.
    @State private var elsewhere: FfiTodo?
    @FocusState private var adding: Bool

    private var data: FfiPersonalTasks { workspace.personal }

    var body: some View {
        @Bindable var workspace = workspace
        VStack(spacing: 0) {
            controls
            if searching || !workspace.taskFilter.query.isEmpty {
                TextField("Search tasks", text: $workspace.taskFilter.query).autocorrectionDisabled().textFieldStyle(.roundedBorder)
                    .padding(.horizontal, 20).padding(.bottom, 6).accessibilityIdentifier("tasks.query")
            }
            if let pageTasks {
                TimelineView(.everyMinute) { context in list(pageTasks, today: TaskDate.day(context.date)) }
            } else { DelayedActivityMark(.waiting).frame(maxWidth: .infinity, maxHeight: .infinity) }
        }
        .sheet(item: $editing) { TodoEditor(task: $0.task, isNew: $0.isNew) }
        .sheet(isPresented: $lists) { TaskLists() }
        .sheet(isPresented: $choosingPages) { TaskPages() }
        .sheet(isPresented: Binding(get: { scheduling != nil }, set: { if !$0 { scheduling = nil } })) {
            if let scheduling {
                TaskSchedule(task: scheduling) { due, time in
                    self.scheduling = nil
                    schedule(scheduling, due: due, time: time)
                }
            }
        }
        .confirmationDialog("Delete this task?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible, presenting: deleting) { task in
            Button("Delete task", role: .destructive) {
                Task { if await workspace.savePersonal(task, as: nil) { Feedback.warning() } }
            }
        } message: { Text($0.title) }
        .task { await workspace.reloadShared() }
        .task(id: workspace.generation) { await load() }
        .onChange(of: workspace.revealPersonal, initial: true) { reveal() }
        .onChange(of: workspace.taskFilter.scope) { Feedback.selection() }
        .onChange(of: data.lists) {
            if case let .list(name) = workspace.taskFilter.scope, !data.lists.contains(name) { workspace.taskFilter.scope = .inbox }
        }
    }

    private func load() async {
        do {
            let values = try await workspace.perform { vault in
                vault.tasks().sorted {
                    ($0.due ?? "~", $0.remindAt ?? "~") < ($1.due ?? "~", $1.remindAt ?? "~")
                }
            }
            guard !Task.isCancelled else { return }
            withAnimation(reduceMotion || pageTasks == nil ? nil : .snappy(duration: 0.22)) { pageTasks = values }
        } catch { workspace.report(error) }
    }

    private func reveal() {
        guard let id = workspace.revealPersonal else { return }
        workspace.revealPersonal = nil
        if let task = data.tasks.first(where: { $0.id == id }) { editing = Editing(task: task, isNew: false) }
    }

    private var controls: some View {
        @Bindable var workspace = workspace
        let filter = workspace.taskFilter
        return HStack(spacing: 0) {
            Menu {
                Picker("Show", selection: $workspace.taskFilter.scope) {
                    ForEach(TaskFilter.Scope.dates, id: \.self) { Text($0.title).tag($0) }
                    Section("Lists") {
                        Text(TaskFilter.Scope.inbox.title).tag(TaskFilter.Scope.inbox)
                        ForEach(data.lists, id: \.self) { Text($0).tag(TaskFilter.Scope.list($0)) }
                    }
                }
                Divider()
                Button("Edit lists…", systemImage: "folder") { lists = true }
            } label: {
                HStack(spacing: 6) {
                    Text(filter.scope.title).font(.headline).lineLimit(1)
                    Image(systemName: "chevron.down").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                }.frame(minHeight: 44).contentShape(Rectangle())
            }.accessibilityIdentifier("tasks.show")
            Spacer(minLength: 8)
            Button {
                searching = !searching && filter.query.isEmpty
                if !searching { workspace.taskFilter.query = "" }
            } label: { ShellSymbol(searching || !filter.query.isEmpty ? "xmark" : "magnifyingglass") }
                .accessibilityLabel(searching || !filter.query.isEmpty ? "Close search" : "Search tasks")
            options
            Button { editing = Editing(task: draft(""), isNew: true) } label: { ShellSymbol("plus") }
                .accessibilityLabel("New task").accessibilityIdentifier("todos.new")
        }
        .buttonStyle(PressHighlightButtonStyle(cornerRadius: 8))
        .padding(.leading, 20).padding(.trailing, 12).padding(.top, 4)
    }

    private var options: some View {
        @Bindable var workspace = workspace
        let tag = workspace.taskFilter.tag
        var tags = Set((pageTasks ?? []).flatMap(\.tags)).union(data.tasks.flatMap(\.tags))
        if let tag { tags.insert(tag) }
        return Menu {
            Picker("Sort by", selection: $order) {
                ForEach(Order.allCases, id: \.self) { Text($0.name).tag($0) }
            }.pickerStyle(.menu)
            Picker("Group by", selection: $groupBy) {
                ForEach(TaskGroupBy.allCases) { Text($0.title).tag($0) }
            }.pickerStyle(.menu)
                .disabled(order == .manual)
            if !tags.isEmpty {
                Picker("Filter by tag", selection: $workspace.taskFilter.tag) {
                    Text("All tags").tag(String?.none)
                    ForEach(tags.sorted { $0.localizedStandardCompare($1) == .orderedAscending }, id: \.self) {
                        Text("#\($0)").tag(Optional($0))
                    }
                }.pickerStyle(.menu)
            }
            Button("Choose pages…", systemImage: "eye") { choosingPages = true }
        } label: {
            ShellSymbol(tag == nil ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill")
        }
        .accessibilityLabel("Sort and filter tasks").accessibilityValue(tag.map { "#\($0)" } ?? "")
        .accessibilityIdentifier("tasks.filter")
    }

    private func list(_ pageTasks: [FfiTask], today: String) -> some View {
        let filter = workspace.taskFilter
        // Own tasks that could not be read again may have changed: only the to-dos of pages are shown then.
        let own = workspace.personalFailure == nil ? data.tasks : []
        let all = own.map(TaskItem.own) + pageTasks.map(TaskItem.page)
        let items = order.arrange(all.filter { filter.includes($0, today: today) })
        return List {
            if let failure = workspace.personalFailure {
                VStack(alignment: .leading, spacing: 6) {
                    Label("Couldn’t read your own tasks", systemImage: "exclamationmark.triangle").font(.headline)
                    Text(failure).font(.footnote).foregroundStyle(.secondary)
                    Button("Try again") { Task { await workspace.reloadShared() } }
                        .buttonStyle(.borderless).frame(minHeight: 44)
                }
                .padding(.horizontal, 8).taskListRow()
            } else if filter.scope != .completed {
                quickEntry(today: today).taskListRow()
            }
            // Manual order is dragged, so it stays one list.
            if order != .manual, filter.scope != .completed {
                let folded = Set(collapsed.split(separator: "\n").map(String.init))
                ForEach(TaskSection.group(items, by: groupBy, today: today)) { group in
                    Section {
                        if !folded.contains(group.id) {
                            // A rescheduled row must capture the new date, not the
                            // previous section's snapshot.
                            ForEach(group.items, id: \.self) { row($0, today: today, group: group.due).taskListRow() }
                        }
                    } header: { heading(group, folded: folded.contains(group.id)) }
                        .listSectionSeparator(.hidden)
                }
            } else {
                ForEach(items) { item in
                    row(item, today: today, group: nil).taskListRow().moveDisabled(item.position == .max)
                }
                .onMove(perform: order == .manual && filter.query.isEmpty ? { move(items, from: $0, to: $1) } : nil)
            }
            if items.isEmpty { empty(none: all.isEmpty).taskListRow() }
        }
        .listStyle(.plain).scrollContentBackground(.hidden).contentMargins(.bottom, 24, for: .scrollContent)
        .scrollDismissesKeyboard(.interactively).scrollEdgeEffectStyle(.soft, for: .all)
        .refreshable { await workspace.sync.synchronize() }
    }

    private func heading(_ group: TaskSection, folded: Bool) -> some View {
        Button {
            Feedback.selection()
            var keys = Set(collapsed.split(separator: "\n").map(String.init))
            keys.formSymmetricDifference([group.id])
            withAnimation(reduceMotion ? nil : .snappy(duration: 0.22)) { collapsed = keys.sorted().joined(separator: "\n") }
        } label: {
            HStack(spacing: 6) {
                Text(verbatim: group.title)
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(group.due == .overdue ? Color.red : group.due == .today ? .primary : .secondary)
                    .lineLimit(1)
                Text(group.items.count, format: .number)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(.tertiary)
                    .monospacedDigit()
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary)
                    .rotationEffect(.degrees(folded ? 0 : 90))
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .textCase(nil)
        .padding(.top, 10)
        .padding(.bottom, 2)
        .accessibilityElement(children: .combine)
        .accessibilityValue(folded ? Text("Collapsed") : Text("Expanded"))
        .accessibilityIdentifier("tasks.group.\(group.id)")
    }

    @ViewBuilder private func empty(none: Bool) -> some View {
        let filter = workspace.taskFilter
        if none {
            VStack(spacing: 6) {
                ArtworkUnavailableView("No tasks yet", systemImage: "checkmark.circle",
                                       description: Text("Add one here, add a to-do to a page or choose Task in Quick Capture."))
                Button("Open today’s note") { workspace.today() }
                    .buttonStyle(.borderless).frame(minHeight: 44)
            }
            .multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.vertical, 16)
        } else {
            VStack(spacing: 6) {
                Text(!filter.query.isEmpty ? "No matching tasks" : filter.tag != nil ? "No tasks with this tag"
                     : filter.scope == .completed ? "Nothing completed yet" : filter.scope == .today ? "Nothing due today"
                     : filter.scope == .open ? "All caught up" : "No tasks here").font(.headline)
                if filter != TaskFilter() {
                    Button("Show all open tasks") {
                        searching = false
                        workspace.taskFilter = TaskFilter()
                    }.frame(minHeight: 44)
                }
            }
            .buttonStyle(.borderless).multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.vertical, 24)
        }
    }

    private func row(_ item: TaskItem, today: String, group: TaskSection.Due?) -> some View {
        HStack(alignment: .top, spacing: 4) {
            TaskCheck(item: item)
                .accessibilityIdentifier("tasks.toggle.\(item.id)")
            Button { open(item) } label: { TaskText(item: item, today: today, underToday: group == .today) }
                .accessibilityIdentifier("tasks.open.\(item.id)")
            // An own task has its dates in the form that a tap opens; a to-do opens its page.
            if case let .page(task) = item {
                Button {
                    Feedback.selection()
                    scheduling = task
                } label: {
                    Image(systemName: "calendar")
                        .font(.subheadline)
                        .foregroundStyle(task.due != nil && !task.checked ? Color.basaAccent : Color(uiColor: .tertiaryLabel))
                        .frame(width: 44, height: 44).contentShape(Rectangle())
                }
                .accessibilityLabel("Schedule \(item.name)")
                .accessibilityIdentifier("tasks.schedule.\(item.id)")
            }
        }
        .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
        .contextMenu { menu(item, today: today) }
        .swipeActions(edge: .leading, allowsFullSwipe: true) {
            Button {
                Task { await workspace.toggle(item) }
            } label: {
                Label(item.done ? "Reopen" : "Complete", systemImage: item.done ? "arrow.uturn.backward" : "checkmark.circle")
            }
            .tint(Color.basaAccent)
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            Button {
                schedule(item, TaskDate.day(today, plus: 1))
            } label: {
                Label("Tomorrow", systemImage: "sunrise")
            }
            .tint(.orange)
            if case let .own(task) = item {
                Button(role: .destructive) {
                    deleting = task
                } label: {
                    Label("Delete", systemImage: "trash")
                }
            }
        }
    }

    private func open(_ item: TaskItem) {
        switch item {
        case let .page(task):
            Feedback.selection()
            workspace.open(task)
        case let .own(task): editing = Editing(task: task, isNew: false)
        }
    }

    @ViewBuilder private func menu(_ item: TaskItem, today: String) -> some View {
        Button("Today", systemImage: "sun.max") { schedule(item, today) }
        Button("Tomorrow", systemImage: "sunrise") { schedule(item, TaskDate.day(today, plus: 1)) }
        Button("Next week", systemImage: "calendar") { schedule(item, TaskDate.day(today, plus: 7)) }
        if item.due != nil { Button("Remove date", systemImage: "calendar.badge.minus") { schedule(item, nil) } }
        if case let .own(task) = item {
            Menu("Move to list", systemImage: "folder") {
                Button("Inbox") { move(task, to: "") }.disabled(task.list.isEmpty)
                ForEach(data.lists, id: \.self) { name in Button(name) { move(task, to: name) }.disabled(task.list == name) }
            }
            Divider()
            Button("Delete", systemImage: "trash", role: .destructive) { deleting = task }
        }
    }

    private func schedule(_ item: TaskItem, _ day: String?) {
        switch item {
        case let .page(task): schedule(task, due: day, time: day == nil ? nil : task.remindAt)
        case let .own(task):
            Task { if await workspace.savePersonal(task, as: personalRescheduled(task: task, due: day, minutes: nil)) { Feedback.success() } }
        }
    }

    private func schedule(_ task: FfiTask, due: String?, time: String?) {
        Task {
            if await workspace.update(task, fields: ["type": "task.setDue", "due": due as Any, "remindAt": time as Any]) {
                due == nil ? Feedback.warning() : Feedback.success()
            }
        }
    }

    private func move(_ task: FfiTodo, to list: String) {
        var next = task
        next.list = list
        Task { if await workspace.savePersonal(task, as: next) { Feedback.success() } }
    }

    /// Only the shown own tasks trade places: their stored positions are dealt out again in the new order. They come
    /// before the to-dos of pages, which have no stored position.
    private func move(_ items: [TaskItem], from source: IndexSet, to target: Int) {
        let tasks = items.compactMap { if case let .own(task) = $0 { task } else { nil } }
        var moved = tasks
        moved.move(fromOffsets: source, toOffset: min(target, tasks.count))
        var places = tasks.map(\.order)
        for index in places.indices.dropFirst() where places[index] <= places[index - 1] { places[index] = places[index - 1] + 1 }
        let after = zip(moved, places).map { task, place in
            var next = task
            next.order = place
            return next
        }
        Task { await workspace.savePersonal(FfiPersonalTasks(tasks: tasks, lists: []), as: FfiPersonalTasks(tasks: after, lists: [])) }
    }

    /// A new task takes what the filter stands for, so it shows where it was added.
    private func draft(_ title: String) -> FfiTodo {
        var task = personalNew(title: title)
        task.order = (data.tasks.map(\.order).max() ?? -1) + 1
        if let tag = workspace.taskFilter.tag { task.tags = [tag] }
        let today = TaskDate.day(.now)
        switch workspace.taskFilter.scope {
        case .today: task.due = today
        case .upcoming: task.due = TaskDate.day(today, plus: 1)
        case let .list(name): task.list = name
        default: break
        }
        return task
    }

    private func quickEntry(today: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 4) {
                Image(systemName: "plus").foregroundStyle(.secondary).frame(width: 44)
                TextField("Add a task", text: $quick).focused($adding).submitLabel(.done).onSubmit(add)
                    .frame(minHeight: 44).disabled(saving).accessibilityIdentifier("todos.quick")
            }
            Group {
                if let parsed = TaskDate.quick(quick, today: today) {
                    // What the date in the text will become, before it is added.
                    let day = TaskDate.relative(parsed.due, today: today) + (parsed.time.map { " " + TaskDate.displayTime($0) } ?? "")
                    Label(parsed.title.isEmpty ? "\(day) · Enter a task name" : day, systemImage: "calendar")
                } else if quick.isEmpty, let elsewhere {
                    HStack(spacing: 8) {
                        Text("Added to \(elsewhere.due.map { TaskDate.relative($0, today: today) } ?? listName(of: elsewhere))")
                        Button("Show") { editing = Editing(task: elsewhere, isNew: false) }
                            .buttonStyle(.borderless).fontWeight(.medium).frame(minWidth: 44, minHeight: 36)
                            .accessibilityIdentifier("todos.showAdded")
                    }
                }
            }
            .font(.footnote).foregroundStyle(.secondary).padding(.leading, 48).padding(.bottom, 6)
        }
    }

    private func listName(of task: FfiTodo) -> String { task.list.isEmpty ? TaskFilter.Scope.inbox.title : task.list }

    /// A date at either end of the text, in English or Korean, is the task's date and leaves its title.
    private func add() {
        let text = quick.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !saving else { return }
        let today = TaskDate.day(.now)
        let parsed = TaskDate.quick(text, today: today)
        // A date alone still needs a name: the field keeps it for the rest of the text.
        guard parsed?.title.isEmpty != true else { return }
        var task = draft(parsed?.title ?? text)
        if let parsed {
            task.due = parsed.due
            task.time = parsed.time
            if let time = parsed.time {
                guard let moment = TaskDate.moment(day: parsed.due, time: time), TaskDate.time(moment) == time else {
                    workspace.errorMessage = String(localized: "This time does not exist on that day. Choose another time.")
                    return
                }
                if moment > .now { task.reminder = Int64(moment.timeIntervalSince1970 * 1_000) }
            }
        }
        saving = true
        Task {
            defer { saving = false }
            if await workspace.savePersonal(nil, as: task) {
                Feedback.success()
                quick = ""
                adding = true
                elsewhere = workspace.taskFilter.includes(.own(task), today: today) ? nil : task
            }
        }
    }
}

private extension View {
    func taskListRow() -> some View {
        listRowInsets(EdgeInsets(top: 2, leading: 12, bottom: 2, trailing: 12))
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
    }
}

/// The checkbox of a task, wherever the task is listed.
struct TaskCheck: View {
    @Environment(Workspace.self) private var workspace
    let item: TaskItem

    var body: some View {
        Button { Task { await workspace.toggle(item) } } label: {
            if workspace.changingTask == item.id { ProgressView().frame(width: 44, height: 44) }
            else {
                Image(systemName: item.done ? "checkmark.circle.fill" : "circle").font(.title3).fontWeight(.regular)
                    .foregroundStyle(item.done ? Color.basaAccent : priority)
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            }
        }
        .buttonStyle(.plain).disabled(workspace.changingTask != nil)
        .accessibilityLabel(item.done ? "Reopen \(item.name)" : "Complete \(item.name)")
    }

    private var priority: Color {
        switch item.priority {
        case 3: .red
        case 2: .orange
        case 1: .blue
        default: Color(uiColor: .tertiaryLabel)
        }
    }
}

private struct TaskText: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    let item: TaskItem
    let today: String
    /// Under the heading Today the day itself is left out.
    let underToday: Bool

    var body: some View {
        let details = details
        VStack(alignment: .leading, spacing: 3) {
            Text(item.name).strikethrough(item.done).foregroundStyle(item.done ? .secondary : .primary)
                .lineLimit(typeSize.isAccessibilitySize ? nil : 4)
            if let place = item.place { Text(place).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
            if !details.isEmpty {
                Text(details.joined(separator: " · ")).font(.caption.weight(.medium)).lineLimit(2)
                    .foregroundStyle(!item.done && (item.due ?? today) < today ? Color.red : .secondary)
            }
        }
        .multilineTextAlignment(.leading)
        .padding(.vertical, 9).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
    }

    private var details: [String] {
        var parts: [String] = []
        if let due = item.due {
            let time = item.time.map(TaskDate.displayTime)
            if !underToday { parts.append(TaskDate.relative(due, today: today) + (time.map { " " + $0 } ?? "")) }
            else if let time { parts.append(time) }
        }
        // The text of a page's to-do still holds its own tags.
        if case let .own(task) = item {
            if !task.repeat.isEmpty { parts.append(TodoRepeat(rawValue: task.repeat)?.name ?? task.repeat) }
            if !task.subtasks.isEmpty { parts.append("\(task.subtasks.count(where: \.done))/\(task.subtasks.count)") }
            parts += task.tags.map { "#\($0)" }
        }
        return parts
    }
}

extension FfiTask {
    var shellID: String { "\(pageId).\(index)" }
}

/// Which pages put their to-dos in Tasks. A page that is off keeps them, and takes its subpages along.
private struct TaskPages: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var hidden: Set<String>?

    var body: some View {
        NavigationStack {
            Group {
                if let hidden {
                    CanvasList { ForEach(rows(hidden), id: \.page.id) { row in
                        Toggle(isOn: Binding(get: { !row.off }, set: { set(row.page.id, hide: !$0) })) {
                            HStack {
                                PageMark(icon: row.page.icon, kind: row.page.kind, isFolder: row.page.isFolder)
                                Text(row.page.title).lineLimit(2)
                            }.padding(.leading, CGFloat(min(row.page.depth, 4)) * 12)
                        }
                        .disabled(row.inherited || workspace.working)
                        .accessibilityHint(row.inherited ? "Turn on the page above it first" : "")
                    } }
                    .overlay { if workspace.pages.isEmpty { Text("No pages yet").foregroundStyle(.secondary) } }
                } else {
                    DelayedActivityMark(.waiting).frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .navigationTitle("Show tasks from").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .task(id: workspace.generation) {
            struct Record: Decodable { let id: String; let hideTasks: Bool? }
            do {
                let ids = try await workspace.perform { vault in
                    try JSONDecoder().decode([Record].self, from: Data(vault.mirrorJson().utf8)).filter { $0.hideTasks == true }.map(\.id)
                }
                hidden = Set(ids)
            } catch { workspace.report(error) }
        }
    }

    private func rows(_ hidden: Set<String>) -> [(page: FfiPageNode, off: Bool, inherited: Bool)] {
        var covered: UInt32?
        return workspace.pages.compactMap { page in
            if let depth = covered, page.depth <= depth { covered = nil }
            let inherited = covered != nil
            if !inherited, hidden.contains(page.id) || page.kind == .templates { covered = page.depth }
            guard page.kind != .templates else { return nil }
            return (page, inherited || hidden.contains(page.id), inherited)
        }
    }

    private func set(_ id: String, hide: Bool) {
        if hide { hidden?.insert(id) } else { hidden?.remove(id) }
        workspace.change([VaultHandle.command("page.setHideTasks", ["id": id, "hide": hide])], feedback: .selection)
    }
}

/// Civil days (`YYYY-MM-DD`) and local times (`HH:MM`), as the vault stores them.
enum TaskDate {
    private static func formatter(_ pattern: String) -> DateFormatter {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.timeZone = .autoupdatingCurrent
        formatter.dateFormat = pattern
        return formatter
    }
    private static let civil = formatter("yyyy-MM-dd")
    private static let clock = formatter("HH:mm")
    static func day(_ value: Date) -> String { civil.string(from: value) }
    static func time(_ value: Date) -> String { clock.string(from: value) }
    static func date(_ day: String) -> Date? { civil.date(from: day) }
    static func day(_ day: String, plus days: Int) -> String {
        date(day).flatMap { Calendar(identifier: .gregorian).date(byAdding: .day, value: days, to: $0) }.map(self.day) ?? day
    }
    /// The moment `time` on `day`; midnight without a time.
    static func moment(day: String, time: String?) -> Date? {
        guard let start = date(day) else { return nil }
        guard let time else { return start }
        let parts = time.split(separator: ":").compactMap { Int($0) }
        guard parts.count == 2 else { return start }
        return Calendar(identifier: .gregorian).date(bySettingHour: parts[0], minute: parts[1], second: 0, of: start)
    }
    static func relative(_ day: String, today: String = TaskDate.day(.now)) -> String {
        switch day {
        case today: String(localized: "Today")
        case self.day(today, plus: 1): String(localized: "Tomorrow")
        case self.day(today, plus: -1): String(localized: "Yesterday")
        default: label(day: day, time: nil)
        }
    }
    /// The date at either end of a new task's title, or the time it ends in.
    static func quick(_ text: String, today: String = TaskDate.day(.now), now: Date = .now) -> FfiQuickDue? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return quickDue(text: text, today: today) ?? trailingTaskTime(text: text, now: "\(today) \(time(now))")
    }
    static func parse(_ day: String?) -> Date { day.flatMap(civil.date(from:)) ?? .now }
    static func parseTime(_ time: String?) -> Date { time.flatMap(clock.date(from:)) ?? .now }
    static func displayTime(_ time: String) -> String {
        clock.date(from: time)?.formatted(date: .omitted, time: .shortened) ?? time
    }
    static func label(day: String, time: String?) -> String {
        let text = date(day)?.formatted(date: .abbreviated, time: .omitted) ?? day
        return time.map { "\(text) · \(displayTime($0))" } ?? text
    }
}

private struct TaskSchedule: View {
    @Environment(\.dismiss) private var dismiss
    let task: FfiTask
    let save: (String?, String?) -> Void
    @State private var date: Date
    @State private var time: Date
    @State private var includeTime: Bool
    @State private var choosingDate = false
    @State private var formHeight: CGFloat = 300
    @AppStorage(TaskReminders.key) private var remindersEnabled = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize

    init(task: FfiTask, save: @escaping (String?, String?) -> Void) {
        self.task = task
        self.save = save
        _date = State(initialValue: TaskDate.parse(task.due))
        _time = State(initialValue: TaskDate.parseTime(task.remindAt))
        _includeTime = State(initialValue: task.remindAt != nil)
    }

    var body: some View {
        NavigationStack {
            CanvasForm {
                Section {
                    Button {
                        Feedback.selection()
                        withAnimation(reduceMotion ? nil : .snappy(duration: 0.22)) { choosingDate.toggle() }
                    } label: {
                        LabeledContent("Due date") {
                            Text(date, style: .date).foregroundStyle(.tint)
                        }.foregroundStyle(.primary).frame(minHeight: 44)
                    }.accessibilityHint(choosingDate ? "Hides the calendar" : "Shows the calendar")
                    if choosingDate {
                        DatePicker("Due date", selection: $date, displayedComponents: .date)
                            .datePickerStyle(.graphical).labelsHidden()
                    }
                    Toggle("Include time", isOn: $includeTime)
                    if includeTime { DatePicker("Time", selection: $time, displayedComponents: .hourAndMinute) }
                } header: {
                    Text(task.text.isEmpty ? "Untitled task" : task.text).textCase(nil).lineLimit(3)
                } footer: {
                    if includeTime && !remindersEnabled && !task.checked {
                        Text("Turn on Task reminders in Settings to receive notifications.")
                    }
                }
                if task.due != nil {
                    Button("Remove date", role: .destructive) { save(nil, nil) }
                        .accessibilityIdentifier("schedule.remove")
                }
            }
            .onScrollGeometryChange(for: CGFloat.self) { geometry in
                ceil(geometry.contentSize.height + geometry.contentInsets.top)
            } action: { _, height in
                if !choosingDate && height > 0 { formHeight = height }
            }
            .navigationTitle("Schedule task").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { save(TaskDate.day(date), includeTime ? TaskDate.time(time) : nil) }
                        .accessibilityIdentifier("schedule.save")
                }
            }
        }
        .holdsArrival(when: TaskDate.day(date) != (task.due ?? TaskDate.day(.now))
                      || (includeTime ? TaskDate.time(time) : nil) != task.remindAt)
        .presentationBackground(Color.basaCanvas)
        .presentationDetents(choosingDate || typeSize.isAccessibilitySize ? [.large] : [.height(formHeight), .large])
    }
}
