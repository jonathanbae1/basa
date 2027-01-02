import SwiftUI

/// `personalRescheduled` reopens the task; editing its schedule in a form changes no completion state.
func personalRescheduledKeepingDone(_ task: FfiTodo, due: String?, minutes: Int32? = nil) -> FfiTodo {
    let done = task.done
    var next = personalRescheduled(task: task, due: due, minutes: minutes)
    next.done = done
    return next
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
            CanvasForm {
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
                                Text(verbatim: workspace.page(id)?.title ?? String(localized: "Page not found"))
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
                PagePicker(title: String(localized: "Link a page"), excluded: Set(task.pages)) { task.pages.append($0); linking = false }
            }
            .alert("Couldn’t save the task", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }
        .interactiveDismissDisabled(saving || changed)
        .holdsArrival(when: saving || changed)
        .presentationBackground(Color.basaCanvas)
    }

    /// The vault's rule moves the reminder along with the day and the time, and reopens the task, which a schedule
    /// change in this form does not mean.
    private func reschedule(day: String?, minutes: Int32? = nil) {
        task = personalRescheduledKeepingDone(task, due: day, minutes: minutes)
    }

    /// A task may name a list that `lists.json` does not have.
    private var listNames: [String] {
        let names = workspace.personal.lists
        return task.list.isEmpty || names.contains(task.list) ? names : names + [task.list]
    }

    private var dates: some View {
        Section {
            Toggle("Due date", isOn: Binding(get: { task.due != nil }, set: { on in
                reschedule(day: on ? TaskDate.day(.now) : nil)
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
struct TaskLists: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var editing: String?
    @State private var asking = false
    @State private var removing: String?
    @State private var saving = false
    @State private var failure: String?

    private var entered: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        let data = workspace.personal
        NavigationStack {
            CanvasList {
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
            .alert("Couldn’t save lists", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }
        .interactiveDismissDisabled(saving)
        .presentationBackground(Color.basaCanvas)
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
            do {
                try await workspace.storePersonal(before, as: FfiPersonalTasks(tasks: tasks.map(\.1), lists: lists))
                Feedback.success()
            } catch {
                Feedback.error()
                failure = Workspace.message(for: error)
            }
        }
    }
}
