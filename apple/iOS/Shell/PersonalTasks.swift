import SwiftUI

/// The person's own tasks (`Basa Tasks/`), the same ones the desktop lists under My tasks.
struct PersonalTasks: View {
    private enum Filter: Hashable {
        case today, inbox, upcoming, overdue, undated, all, completed, list(String)

        static let fixed: [Filter] = [.today, .inbox, .upcoming, .overdue, .undated, .all, .completed]

        var title: String {
            switch self {
            case .today: String(localized: "Today")
            case .inbox: String(localized: "Inbox")
            case .upcoming: String(localized: "Upcoming")
            case .overdue: String(localized: "Overdue")
            case .undated: String(localized: "No date")
            case .all: String(localized: "All tasks")
            case .completed: String(localized: "Completed")
            case let .list(name): name
            }
        }

        func includes(_ task: FfiTodo, today: String) -> Bool {
            guard !task.done else { return self == .completed }
            switch self {
            case .today: return task.due.map { $0 <= today } ?? false
            case .inbox: return task.list.isEmpty
            case .upcoming: return task.due.map { $0 > today } ?? false
            case .overdue: return task.due.map { $0 < today } ?? false
            case .undated: return task.due == nil
            case .all: return true
            case .completed: return false
            case let .list(name): return task.list == name
            }
        }
    }

    private enum Order: String, CaseIterable {
        case manual, due, priority, title
        var name: LocalizedStringKey {
            switch self {
            case .manual: "Manual"
            case .due: "Due date"
            case .priority: "Priority"
            case .title: "Title"
            }
        }
    }

    private struct Editing: Identifiable {
        let task: FfiTodo
        let isNew: Bool
        var id: String { task.id }
    }

    @Environment(Workspace.self) private var workspace
    @State private var filter = Filter.today
    @AppStorage("tasks.order") private var order = Order.manual
    @State private var quick = ""
    @State private var query = ""
    @State private var searching = false
    @State private var editing: Editing?
    @State private var lists = false
    @State private var deleting: FfiTodo?
    @State private var saving = false
    /// A task just added that the filter does not show.
    @State private var elsewhere: FfiTodo?
    @FocusState private var adding: Bool

    private var data: FfiPersonalTasks { workspace.personal }

    var body: some View {
        VStack(spacing: 0) {
            controls
            if searching {
                TextField("Search my tasks", text: $query).autocorrectionDisabled().textFieldStyle(.roundedBorder)
                    .padding(.horizontal, 20).padding(.bottom, 6)
            }
            if let failure = workspace.personalFailure {
                ContentUnavailableView {
                    Label("Couldn’t read your tasks", systemImage: "exclamationmark.triangle")
                } description: { Text(failure) } actions: {
                    Button("Try again") { Task { await workspace.reloadShared() } }
                }
            } else {
                TimelineView(.everyMinute) { context in list(today: TaskDate.day(context.date)) }
            }
        }
        .sheet(item: $editing) { TodoEditor(task: $0.task, isNew: $0.isNew) }
        .sheet(isPresented: $lists) { TaskLists() }
        .confirmationDialog("Delete this task?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible, presenting: deleting) { task in
            Button("Delete task", role: .destructive) {
                Task { if await workspace.savePersonal(task, as: nil) { Feedback.warning() } }
            }
        } message: { Text($0.title) }
        .task { await workspace.reloadShared() }
        .onChange(of: workspace.revealPersonal, initial: true) { reveal() }
        .onChange(of: data.lists) {
            if case let .list(name) = filter, !data.lists.contains(name) { filter = .inbox }
        }
    }

    private func reveal() {
        guard let id = workspace.revealPersonal else { return }
        workspace.revealPersonal = nil
        if let task = data.tasks.first(where: { $0.id == id }) { editing = Editing(task: task, isNew: false) }
    }

    private var controls: some View {
        HStack(spacing: 0) {
            Menu {
                Picker("Show", selection: $filter) {
                    ForEach(Filter.fixed, id: \.self) { Text($0.title).tag($0) }
                    if !data.lists.isEmpty {
                        Section("Lists") { ForEach(data.lists, id: \.self) { Text($0).tag(Filter.list($0)) } }
                    }
                }
                Divider()
                Button("Edit lists…", systemImage: "folder") { lists = true }
            } label: {
                HStack(spacing: 6) {
                    Text(filter.title).font(.headline).lineLimit(1)
                    Image(systemName: "chevron.down").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                }.frame(minHeight: 44).contentShape(Rectangle())
            }.accessibilityIdentifier("todos.filter")
            Spacer(minLength: 8)
            Button {
                searching.toggle()
                if !searching { query = "" }
            } label: { ShellSymbol(searching ? "xmark" : "magnifyingglass") }
                .accessibilityLabel(searching ? "Close search" : "Search my tasks")
            Menu {
                Picker("Sort by", selection: $order) { ForEach(Order.allCases, id: \.self) { Text($0.name).tag($0) } }
            } label: { ShellSymbol("arrow.up.arrow.down") }.accessibilityLabel("Sort tasks")
            Button { editing = Editing(task: draft(""), isNew: true) } label: { ShellSymbol("plus") }
                .accessibilityLabel("New task").accessibilityIdentifier("todos.new")
        }
        .buttonStyle(.plain).padding(.leading, 20).padding(.trailing, 12)
    }

    private func shown(today: String) -> [FfiTodo] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let tasks = data.tasks.filter { task in
            filter.includes(task, today: today) && (term.isEmpty
                || ([task.title, task.notes] + task.tags.map { "#\($0)" } + task.subtasks.map(\.title)).contains { $0.localizedStandardContains(term) })
        }
        switch order {
        case .manual: return tasks
        case .due: return tasks.sorted { ($0.due ?? "~", $0.time ?? "~", $0.order) < ($1.due ?? "~", $1.time ?? "~", $1.order) }
        case .priority: return tasks.sorted { ($1.priority, $0.order) < ($0.priority, $1.order) }
        case .title: return tasks.sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
        }
    }

    private func list(today: String) -> some View {
        let tasks = shown(today: today)
        return List {
            if filter != .completed {
                quickEntry(today: today)
                    .listRowInsets(EdgeInsets(top: 2, leading: 12, bottom: 2, trailing: 12))
            }
            ForEach(tasks, id: \.id) { task in
                TodoRow(task: task, today: today, showsList: !task.list.isEmpty && filter != .list(task.list)) {
                    editing = Editing(task: task, isNew: false)
                }
                .listRowInsets(EdgeInsets(top: 2, leading: 12, bottom: 2, trailing: 12))
                .listRowSeparator(.hidden)
                .contextMenu { menu(task, today: today) }
            }
            .onMove(perform: order == .manual && query.isEmpty ? { move(tasks, from: $0, to: $1) } : nil)
            if tasks.isEmpty {
                Text(query.isEmpty ? filter == .today ? "Nothing due today" : "No tasks here" : "No matching tasks")
                    .foregroundStyle(.secondary).frame(maxWidth: .infinity).padding(.vertical, 24).listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain).scrollContentBackground(.hidden).contentMargins(.bottom, 24, for: .scrollContent)
        .scrollDismissesKeyboard(.interactively).scrollEdgeEffectStyle(.soft, for: .all)
        .refreshable { await workspace.sync.synchronize() }
    }

    @ViewBuilder private func menu(_ task: FfiTodo, today: String) -> some View {
        Button("Today", systemImage: "sun.max") { schedule(task, today) }
        Button("Tomorrow", systemImage: "sunrise") { schedule(task, TaskDate.day(today, plus: 1)) }
        Button("Next week", systemImage: "calendar") { schedule(task, TaskDate.day(today, plus: 7)) }
        if task.due != nil { Button("Remove date", systemImage: "calendar.badge.minus") { schedule(task, nil) } }
        Menu("Move to list", systemImage: "folder") {
            Button("Inbox") { move(task, to: "") }.disabled(task.list.isEmpty)
            ForEach(data.lists, id: \.self) { name in Button(name) { move(task, to: name) }.disabled(task.list == name) }
        }
        Divider()
        Button("Delete", systemImage: "trash", role: .destructive) { deleting = task }
    }

    private func schedule(_ task: FfiTodo, _ day: String?) {
        Task { if await workspace.savePersonal(task, as: personalRescheduled(task: task, due: day, minutes: nil)) { Feedback.success() } }
    }

    private func move(_ task: FfiTodo, to list: String) {
        var next = task
        next.list = list
        Task { if await workspace.savePersonal(task, as: next) { Feedback.success() } }
    }

    /// Only the shown tasks trade places: their stored positions are dealt out again in the new order.
    private func move(_ tasks: [FfiTodo], from source: IndexSet, to target: Int) {
        var moved = tasks
        moved.move(fromOffsets: source, toOffset: target)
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
        let today = TaskDate.day(.now)
        switch filter {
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
                if let parsed = quickDue(text: quick, today: today) {
                    // What the date in the text will become, before it is added.
                    let day = TaskDate.relative(parsed.due, today: today) + (parsed.time.map { " " + TaskDate.displayTime($0) } ?? "")
                    Label(parsed.title.isEmpty ? "\(day) · Enter a task name" : day, systemImage: "calendar")
                } else if quick.isEmpty, let elsewhere {
                    HStack(spacing: 8) {
                        Text("Added to \(elsewhere.due.map { TaskDate.relative($0, today: today) } ?? filterName(of: elsewhere))")
                        Button("Show") { editing = Editing(task: elsewhere, isNew: false) }
                            .buttonStyle(.borderless).fontWeight(.medium).frame(minWidth: 44, minHeight: 36)
                            .accessibilityIdentifier("todos.showAdded")
                    }
                }
            }
            .font(.footnote).foregroundStyle(.secondary).padding(.leading, 48).padding(.bottom, 6)
        }
    }

    private func filterName(of task: FfiTodo) -> String { task.list.isEmpty ? Filter.inbox.title : task.list }

    /// A date at either end of the text, in English or Korean, is the task's date and leaves its title.
    private func add() {
        let text = quick.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !saving else { return }
        let today = TaskDate.day(.now)
        let parsed = quickDue(text: text, today: today)
        // A date alone still needs a name: the field keeps it for the rest of the text.
        guard parsed?.title.isEmpty != true else { return }
        var task = draft(parsed?.title ?? text)
        if let parsed {
            task.due = parsed.due
            task.time = parsed.time
            if let time = parsed.time {
                guard let moment = TaskDate.moment(day: parsed.due, time: time), TaskDate.time(moment) == time else {
                    workspace.errorMessage = "This time does not exist on that day. Choose another time."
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
                elsewhere = filter.includes(task, today: today) ? nil : task
            }
        }
    }
}

private struct TodoRow: View {
    @Environment(Workspace.self) private var workspace
    let task: FfiTodo
    let today: String
    let showsList: Bool
    let open: () -> Void
    @State private var saving = false

    var body: some View {
        let title = task.title.isEmpty ? "Untitled task" : task.title
        HStack(alignment: .top, spacing: 4) {
            Button {
                saving = true
                Task {
                    await workspace.toggle(task)
                    saving = false
                }
            } label: {
                Image(systemName: task.done ? "checkmark.circle.fill" : "circle").font(.title3)
                    .foregroundStyle(task.done ? Color.accentColor : priority).frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .disabled(saving).accessibilityLabel(task.done ? "Reopen \(title)" : "Complete \(title)")
            .accessibilityIdentifier("todos.toggle.\(task.id)")
            Button(action: open) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).strikethrough(task.done).foregroundStyle(task.done ? .secondary : .primary).lineLimit(4)
                    let details = details
                    if !details.isEmpty {
                        Text(details.joined(separator: " · ")).font(.caption.weight(.medium)).lineLimit(2)
                            .foregroundStyle(!task.done && (task.due ?? today) < today ? Color.red : .secondary)
                    }
                }.padding(.vertical, 11).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
            }.accessibilityIdentifier("todos.open.\(task.id)")
        }.buttonStyle(.plain)
    }

    private var priority: Color {
        switch task.priority {
        case 3: .red
        case 2: .orange
        case 1: .blue
        default: Color(uiColor: .tertiaryLabel)
        }
    }

    private var details: [String] {
        var parts: [String] = []
        if let due = task.due {
            parts.append(TaskDate.relative(due, today: today) + (task.time.map { " " + TaskDate.displayTime($0) } ?? ""))
        }
        if !task.repeat.isEmpty { parts.append(TodoRepeat(rawValue: task.repeat)?.name ?? task.repeat) }
        if !task.subtasks.isEmpty { parts.append("\(task.subtasks.count(where: \.done))/\(task.subtasks.count)") }
        if showsList { parts.append(task.list) }
        parts += task.tags.map { "#\($0)" }
        return parts
    }
}

enum TodoRepeat: String, CaseIterable {
    case never = "", daily, weekly, monthly, yearly
    var name: String {
        switch self {
        case .never: String(localized: "Never")
        case .daily: String(localized: "Daily")
        case .weekly: String(localized: "Weekly")
        case .monthly: String(localized: "Monthly")
        case .yearly: String(localized: "Yearly")
        }
    }
}

struct TodoEditor: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @AppStorage(TaskReminders.key) private var remindersEnabled = false
    let original: FfiTodo
    let isNew: Bool
    @State private var task: FfiTodo
    @State private var tags: String
    @State private var subtask = ""
    @State private var saving = false
    @State private var discard = false
    @State private var deleting = false
    @State private var linking = false
    @State private var failure: String?

    init(task: FfiTodo, isNew: Bool) {
        original = task
        self.isNew = isNew
        _task = State(initialValue: task)
        _tags = State(initialValue: task.tags.joined(separator: ", "))
    }

    private var result: FfiTodo {
        var next = task
        next.title = task.title.trimmingCharacters(in: .whitespacesAndNewlines)
        var seen = Set<String>()
        next.tags = tags.split(whereSeparator: { $0 == "," || $0.isWhitespace })
            .map { String($0.drop { $0 == "#" }) }.filter { !$0.isEmpty && seen.insert($0).inserted }
        let last = subtask.trimmingCharacters(in: .whitespacesAndNewlines)
        if !last.isEmpty { next.subtasks.append(FfiSubtask(title: last, done: false)) }
        next.subtasks.removeAll { $0.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        return next
    }
    private var changed: Bool { result != original }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Task", text: $task.title, axis: .vertical).lineLimit(1...5).accessibilityIdentifier("todo.title")
                    TextField("Notes", text: $task.notes, axis: .vertical).lineLimit(2...12)
                }
                dates
                Section {
                    Picker("List", selection: $task.list) {
                        Text("Inbox").tag("")
                        ForEach(listNames, id: \.self) { Text($0).tag($0) }
                    }
                    Picker("Priority", selection: $task.priority) {
                        Text("None").tag(UInt8(0))
                        Text("Low").tag(UInt8(1))
                        Text("Medium").tag(UInt8(2))
                        Text("High").tag(UInt8(3))
                    }
                    TextField("Tags", text: $tags).autocorrectionDisabled().textInputAutocapitalization(.never)
                }
                Section("Subtasks") {
                    ForEach(task.subtasks.enumerated(), id: \.offset) { index, step in
                        HStack {
                            Button { task.subtasks[index].done.toggle() } label: {
                                Image(systemName: step.done ? "checkmark.circle.fill" : "circle")
                                    .frame(width: 32, height: 44).contentShape(Rectangle())
                            }
                            .buttonStyle(.plain).accessibilityLabel(step.done ? "Mark incomplete" : "Mark complete")
                            // A field that is going away may still write: its row can be gone by then.
                            TextField("Subtask", text: Binding(get: { step.title }, set: {
                                if task.subtasks.indices.contains(index) { task.subtasks[index].title = $0 }
                            }))
                        }
                    }
                    .onDelete { task.subtasks.remove(atOffsets: $0) }
                    .onMove { task.subtasks.move(fromOffsets: $0, toOffset: $1) }
                    TextField("Add a subtask", text: $subtask).onSubmit {
                        let title = subtask.trimmingCharacters(in: .whitespacesAndNewlines)
                        if !title.isEmpty { task.subtasks.append(FfiSubtask(title: title, done: false)) }
                        subtask = ""
                    }
                }
                Section("Linked pages") {
                    ForEach(task.pages, id: \.self) { id in
                        Button {
                            guard !changed else { return }
                            dismiss()
                            workspace.open(id)
                        } label: {
                            HStack {
                                PageMark(icon: workspace.page(id)?.icon)
                                Text(workspace.page(id)?.title ?? "Page not found")
                            }.frame(minHeight: 44)
                        }.disabled(workspace.page(id) == nil)
                    }.onDelete { task.pages.remove(atOffsets: $0) }
                    Button("Link a page…", systemImage: "link") { linking = true }
                }
                if !isNew {
                    Button("Delete task", role: .destructive) { deleting = true }.accessibilityIdentifier("todo.delete")
                }
            }
            .disabled(saving)
            .navigationTitle(isNew ? "New task" : "Edit task").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { if changed { discard = true } else { dismiss() } }.disabled(saving)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if saving { ProgressView() }
                    else {
                        Button(isNew ? "Add" : "Save") { save(result) }
                            .disabled(result.title.isEmpty || !(isNew || changed)).accessibilityIdentifier("todo.save")
                    }
                }
            }
            .confirmationDialog("Discard your changes?", isPresented: $discard, titleVisibility: .visible) {
                Button("Discard changes", role: .destructive) { dismiss() }
            }
            .confirmationDialog("Delete this task?", isPresented: $deleting, titleVisibility: .visible) {
                Button("Delete task", role: .destructive) { save(nil) }
            }
            .navigationDestination(isPresented: $linking) {
                PagePicker(title: "Link a page", excluded: Set(task.pages)) { task.pages.append($0); linking = false }
            }
            .alert("Couldn’t save the task", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }
        .interactiveDismissDisabled(saving || changed)
        .holdsArrival(when: saving || changed)
    }

    /// The vault's rule moves the reminder along with the day and the time. It also reopens the task, which a change
    /// of its schedule in this form does not mean.
    private func reschedule(day: String, minutes: Int32? = nil) {
        let done = task.done
        task = personalRescheduled(task: task, due: day, minutes: minutes)
        task.done = done
    }

    /// A task may name a list that `lists.json` does not have.
    private var listNames: [String] {
        let names = workspace.personal.lists
        return task.list.isEmpty || names.contains(task.list) ? names : names + [task.list]
    }

    private var dates: some View {
        Section {
            Toggle("Due date", isOn: Binding(get: { task.due != nil }, set: { on in
                task = personalRescheduled(task: task, due: on ? TaskDate.day(.now) : nil, minutes: nil)
            }))
            if let due = task.due {
                DatePicker("Date", selection: Binding(get: { TaskDate.parse(due) }, set: { reschedule(day: TaskDate.day($0)) }),
                           displayedComponents: .date)
                Toggle("Time", isOn: Binding(get: { task.time != nil }, set: { task.time = $0 ? "09:00" : nil }))
                if let time = task.time {
                    DatePicker("At", selection: Binding(get: { TaskDate.parseTime(time) }, set: {
                        let clock = Calendar.current.dateComponents([.hour, .minute], from: $0)
                        reschedule(day: due, minutes: Int32((clock.hour ?? 0) * 60 + (clock.minute ?? 0)))
                    }), displayedComponents: .hourAndMinute)
                }
                Picker("Repeat", selection: $task.repeat) {
                    ForEach(TodoRepeat.allCases, id: \.self) { Text($0.name).tag($0.rawValue) }
                }
                Toggle("Remind me", isOn: Binding(get: { task.reminder != nil }, set: { on in
                    let moment = TaskDate.moment(day: due, time: task.time ?? "09:00") ?? .now
                    task.reminder = on ? Int64(moment.timeIntervalSince1970 * 1_000) : nil
                }))
                if let stamp = task.reminder {
                    DatePicker("Reminder", selection: Binding(
                        get: { Date(timeIntervalSince1970: Double(stamp) / 1_000) },
                        set: { task.reminder = Int64($0.timeIntervalSince1970 * 1_000) }
                    ))
                }
            }
        } footer: {
            if task.reminder != nil && !remindersEnabled { Text("Turn on Task reminders in Settings to receive notifications.") }
        }
    }

    private func save(_ next: FfiTodo?) {
        saving = true
        Task {
            defer { saving = false }
            do {
                try await workspace.storePersonal(FfiPersonalTasks(tasks: isNew ? [] : [original], lists: []),
                                                  as: FfiPersonalTasks(tasks: next.map { [$0] } ?? [], lists: []))
                next == nil ? Feedback.warning() : Feedback.success()
                dismiss()
            } catch {
                Feedback.error()
                failure = Workspace.message(for: error)
            }
        }
    }
}

/// Adds, renames and removes the lists. Removing one moves its tasks to the inbox.
private struct TaskLists: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var editing: String?
    @State private var asking = false
    @State private var removing: String?
    @State private var saving = false

    private var entered: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        let data = workspace.personal
        NavigationStack {
            List {
                ForEach(data.lists, id: \.self) { list in
                    Button {
                        editing = list
                        name = list
                        asking = true
                    } label: {
                        LabeledContent(list) { Text(data.tasks.count { $0.list == list && !$0.done }, format: .number) }
                            .foregroundStyle(.primary).frame(minHeight: 44)
                    }
                    .swipeActions(allowsFullSwipe: false) { Button("Remove", role: .destructive) { removing = list } }
                }
                .onMove { source, target in
                    var lists = data.lists
                    lists.move(fromOffsets: source, toOffset: target)
                    save(lists, tasks: [])
                }
                Button("New list", systemImage: "plus") {
                    editing = nil
                    name = ""
                    asking = true
                }.frame(minHeight: 44)
            }
            .disabled(saving || workspace.personalFailure != nil)
            .navigationTitle("Lists").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { EditButton() }
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .alert(editing == nil ? "New list" : "Rename list", isPresented: $asking) {
                TextField("List name", text: $name)
                Button("Cancel", role: .cancel) {}
                Button("Save") { commit() }.disabled(entered.isEmpty || (entered != editing && data.lists.contains(entered)))
            }
            .confirmationDialog("Remove this list?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                                titleVisibility: .visible, presenting: removing) { list in
                Button("Move tasks to Inbox and remove list", role: .destructive) {
                    save(data.lists.filter { $0 != list }, tasks: relisted(list, as: ""))
                }
            } message: { Text($0) }
        }.interactiveDismissDisabled(saving)
    }

    private func commit() {
        let lists = workspace.personal.lists
        if let editing {
            save(lists.map { $0 == editing ? entered : $0 }, tasks: relisted(editing, as: entered))
        } else { save(lists + [entered], tasks: []) }
    }

    private func relisted(_ list: String, as next: String) -> [(FfiTodo, FfiTodo)] {
        workspace.personal.tasks.filter { $0.list == list }.map { task in
            var moved = task
            moved.list = next
            return (task, moved)
        }
    }

    private func save(_ lists: [String], tasks: [(FfiTodo, FfiTodo)]) {
        saving = true
        Task {
            defer { saving = false }
            let before = FfiPersonalTasks(tasks: tasks.map(\.0), lists: workspace.personal.lists)
            if await workspace.savePersonal(before, as: FfiPersonalTasks(tasks: tasks.map(\.1), lists: lists)) { Feedback.success() }
        }
    }
}
