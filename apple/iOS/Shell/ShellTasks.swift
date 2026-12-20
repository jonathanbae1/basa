import SwiftUI

struct ShellTasks: View {
    @Environment(Workspace.self) private var workspace
    @State private var tasks: [FfiTask]?
    @State private var completed = false
    @State private var editing: FfiTask?
    @State private var changing: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(spacing: 0) {
            Group {
                if typeSize.isAccessibilitySize {
                    statusPicker.pickerStyle(.menu)
                } else {
                    statusPicker.pickerStyle(.segmented)
                }
            }.frame(minHeight: 44).padding(.horizontal, 20).padding(.vertical, 4)
            if let tasks {
                if tasks.isEmpty {
                    ContentUnavailableView {
                        Text("No tasks yet").font(.headline)
                    } description: {
                        Text("Add a to-do to a page or choose Task in Quick Capture.")
                    } actions: {
                        Button("Open today’s note") { workspace.today() }.frame(minHeight: 44)
                    }
                } else if !tasks.contains(where: { $0.checked == completed }) {
                    ContentUnavailableView {
                        Text(completed ? "Nothing completed yet" : "All caught up").font(.headline)
                    }
                } else {
                    TimelineView(.everyMinute) { context in
                        let today = TaskDate.day(context.date)
                        let sections = Dictionary(grouping: tasks.filter { $0.checked == completed }) { task in
                            Grouping(task: task, today: today)
                        }
                        List {
                            ForEach(Grouping.allCases, id: \.self) { group in
                                if let items = sections[group] {
                                    Section {
                                        // A rescheduled row must capture the new date, not the
                                        // previous section's snapshot.
                                        ForEach(items, id: \.self) { task in
                                            row(task, group: group)
                                                .listRowInsets(EdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12))
                                                .alignmentGuide(.listRowSeparatorLeading) { _ in 48 }
                                        }
                                    } header: {
                                        if group != .done {
                                            HStack(spacing: 6) {
                                                Text(group.rawValue)
                                                    .font(.subheadline.weight(.semibold))
                                                    .foregroundStyle(group == .overdue ? Color.red : .secondary)
                                                Text(items.count, format: .number)
                                                    .font(.caption.weight(.medium))
                                                    .foregroundStyle(.secondary)
                                                    .monospacedDigit()
                                            }
                                            .textCase(nil)
                                            .padding(.top, 4)
                                            .accessibilityElement(children: .combine)
                                        }
                                    }
                                }
                            }
                        }
                        .listStyle(.plain)
                        .scrollEdgeEffectStyle(.soft, for: .all)
                    }
                }
            } else { ProgressView().frame(maxHeight: .infinity) }
        }
        .onChange(of: completed) { Feedback.selection() }
        .task(id: workspace.generation) { await load() }
        .sheet(isPresented: Binding(get: { editing != nil }, set: { if !$0 { editing = nil } })) {
            if let editing {
                TaskSchedule(task: editing) { due, time in
                    self.editing = nil
                    change(
                        editing,
                        fields: ["type": "task.setDue", "due": due as Any, "remindAt": time as Any],
                        feedback: due == nil ? .warning : .success
                    )
                }
            }
        }
    }

    private var statusPicker: some View {
        Picker("Task status", selection: $completed) {
            Text("Open").tag(false)
            Text("Completed").tag(true)
        }.accessibilityIdentifier("tasks.status")
    }

    private enum Grouping: String, CaseIterable {
        case overdue = "Overdue", today = "Today", upcoming = "Upcoming", undated = "No date", done = "Completed"
        init(task: FfiTask, today: String) {
            if task.checked { self = .done }
            else if let due = task.due { self = due < today ? .overdue : due == today ? .today : .upcoming }
            else { self = .undated }
        }
    }

    private func row(_ task: FfiTask, group: Grouping) -> some View {
        let title = task.text.isEmpty ? "Untitled task" : task.text
        return HStack(alignment: .top, spacing: 4) {
            Button { toggle(task) } label: {
                if changing == task.shellID { ProgressView().frame(width: 44, height: 44) }
                else {
                    Image(systemName: task.checked ? "checkmark.circle.fill" : "circle")
                        .font(.title2).foregroundStyle(task.checked ? Color.accentColor : .secondary)
                        .frame(width: 44, height: 44).contentShape(Rectangle())
                }
            }
            .disabled(changing != nil).accessibilityIdentifier("tasks.toggle.\(task.shellID)")
            .accessibilityLabel(task.checked ? "Reopen \(title)" : "Complete \(title)")
            Button {
                Feedback.selection()
                workspace.revealTask = (pageID: task.pageId, index: Int(task.index))
                workspace.open(task.pageId)
            } label: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(title)
                        .strikethrough(task.checked)
                        .foregroundStyle(task.checked ? .secondary : .primary)
                        .lineLimit(typeSize.isAccessibilitySize ? nil : 4)
                    if task.pageTitle != title {
                        Text(task.pageTitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                    }
                    if group == .today {
                        if let time = task.remindAt {
                            Label(TaskDate.displayTime(time), systemImage: "clock")
                                .font(.caption.weight(.medium)).foregroundStyle(.secondary)
                        }
                    } else if let due = task.due {
                        Text(TaskDate.label(day: due, time: task.remindAt))
                            .font(.caption.weight(.medium))
                            .foregroundStyle(group == .overdue ? Color.red : .secondary)
                    }
                }.padding(.vertical, 10).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
            }.accessibilityIdentifier("tasks.open.\(task.shellID)")
            Button {
                Feedback.selection()
                editing = task
            } label: {
                Image(systemName: "calendar")
                    .font(.subheadline)
                    .foregroundStyle(task.due != nil && !task.checked ? Color.accentColor : .secondary)
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .disabled(changing != nil).accessibilityLabel("Schedule \(title)")
            .accessibilityIdentifier("tasks.schedule.\(task.shellID)")
        }.buttonStyle(.plain).padding(.vertical, 2)
        .swipeActions(edge: .leading) {
            Button(task.checked ? "Reopen" : "Complete", systemImage: task.checked ? "arrow.uturn.backward" : "checkmark") {
                toggle(task)
            }.tint(Color.accentColor).disabled(changing != nil)
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            Button("Schedule", systemImage: "calendar") {
                Feedback.selection()
                editing = task
            }
            .disabled(changing != nil)
        }
    }

    private enum TaskFeedback { case snap, selection, success, warning }

    private func toggle(_ task: FfiTask) {
        change(
            task,
            fields: ["type": "task.setChecked", "checked": !task.checked],
            feedback: task.checked ? .selection : .snap
        )
    }

    private func load() async {
        do {
            let values = try await workspace.perform { vault in
                vault.tasks().sorted {
                    ($0.due ?? "~", $0.remindAt ?? "~") < ($1.due ?? "~", $1.remindAt ?? "~")
                }
            }
            guard !Task.isCancelled else { return }
            withAnimation(reduceMotion || tasks == nil ? nil : .snappy(duration: 0.22)) {
                tasks = values
            }
        } catch { workspace.report(error) }
    }

    private func change(_ task: FfiTask, fields: [String: Any], feedback: TaskFeedback) {
        guard changing == nil else { return }
        changing = task.shellID
        Task {
            defer { changing = nil }
            do {
                try await workspace.perform { vault in
                    // The bridge addresses checkboxes by position. A reordered list must not
                    // silently turn the tapped row into a different task.
                    let revision = try vault.readPage(pageId: task.pageId).revision
                    guard vault.tasks().contains(task) else {
                        throw VaultError.WriteRefused(message: "This task changed. Check the updated list and try again.")
                    }
                    var command = fields
                    command["pageId"] = task.pageId
                    command["index"] = task.index
                    command["now"] = Date.now.timeIntervalSince1970 * 1000
                    try vault.apply([command], bases: [task.pageId: revision])
                }
                switch feedback {
                case .snap: Feedback.snap()
                case .selection: Feedback.selection()
                case .success: Feedback.success()
                case .warning: Feedback.warning()
                }
                workspace.refresh()
            } catch { workspace.report(error); await load() }
        }
    }
}

private extension FfiTask {
    var shellID: String { "\(pageId).\(index)" }
}

private enum TaskDate {
    private static func formatter(_ pattern: String) -> DateFormatter {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.timeZone = .autoupdatingCurrent
        formatter.dateFormat = pattern
        return formatter
    }
    private static let date = formatter("yyyy-MM-dd")
    private static let clock = formatter("HH:mm")
    static func day(_ value: Date) -> String { date.string(from: value) }
    static func time(_ value: Date) -> String { clock.string(from: value) }
    static func parse(_ day: String?) -> Date { day.flatMap(date.date(from:)) ?? .now }
    static func parseTime(_ time: String?) -> Date { time.flatMap(clock.date(from:)) ?? .now }
    static func displayTime(_ time: String) -> String {
        clock.date(from: time)?.formatted(date: .omitted, time: .shortened) ?? time
    }
    static func label(day: String, time: String?) -> String {
        let text = date.date(from: day)?.formatted(date: .abbreviated, time: .omitted) ?? day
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
            Form {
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
            .scrollContentBackground(.hidden)
            .background(Color(uiColor: .systemGroupedBackground))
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
        .presentationBackground(Color(uiColor: .systemGroupedBackground))
        .presentationDetents(choosingDate || typeSize.isAccessibilitySize ? [.large] : [.height(formHeight), .large])
    }
}
