import SwiftUI

/// The person's own tasks, or the to-dos written in pages. The choice stays for the next visit.
struct ShellTasks: View {
    @Environment(Workspace.self) private var workspace
    @AppStorage("tasks.source") private var source = "pages"

    var body: some View {
        VStack(spacing: 0) {
            Picker("Tasks from", selection: $source) {
                Text("In pages").tag("pages")
                Text("My tasks").tag("mine")
            }
            .pickerStyle(.segmented)
            .frame(minHeight: 44).padding(.horizontal, 20)
            .accessibilityIdentifier("tasks.source")
            if source == "mine" { PersonalTasks() } else { PageTasks() }
        }
        .onChange(of: source) { Feedback.selection() }
        .onChange(of: workspace.revealPersonal, initial: true) {
            if workspace.revealPersonal != nil { source = "mine" }
        }
    }
}

private struct PageTasks: View {
    @Environment(Workspace.self) private var workspace
    @State private var tasks: [FfiTask]?
    @State private var tag: String?
    @State private var choosingPages = false
    @State private var completed = false
    @State private var editing: FfiTask?
    @State private var changing: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Group {
                    if typeSize.isAccessibilitySize {
                        statusPicker.pickerStyle(.menu)
                    } else {
                        statusPicker.pickerStyle(.segmented)
                    }
                }
                filterMenu
            }.frame(minHeight: 44).padding(.leading, 20).padding(.trailing, 12).padding(.vertical, 4)
            if let tasks = shown {
                if tasks.isEmpty {
                    ContentUnavailableView {
                        Text(tag == nil ? "No tasks yet" : "No tasks with this tag").font(.headline)
                    } description: {
                        if tag == nil { Text("Add a to-do to a page or choose Task in Quick Capture.") }
                    } actions: {
                        if tag == nil { Button("Open today’s note") { workspace.today() }.frame(minHeight: 44) }
                        else { Button("Show all tasks") { tag = nil }.frame(minHeight: 44) }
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
                                                .listRowInsets(EdgeInsets(top: 2, leading: 12, bottom: 2, trailing: 12))
                                                .listRowSeparator(.hidden)
                                                .listRowBackground(Color.clear)
                                        }
                                    } header: {
                                        if group != .done {
                                            HStack(spacing: 6) {
                                                Text(group.rawValue)
                                                    .font(.footnote.weight(.semibold))
                                                    .foregroundStyle(group == .overdue ? Color.red : group == .today ? .primary : .secondary)
                                                Text(items.count, format: .number)
                                                    .font(.caption.weight(.medium))
                                                    .foregroundStyle(.tertiary)
                                                    .monospacedDigit()
                                            }
                                            .textCase(nil)
                                            .padding(.top, 10)
                                            .padding(.bottom, 2)
                                            .accessibilityElement(children: .combine)
                                        }
                                    }
                                    .listSectionSeparator(.hidden)
                                }
                            }
                        }
                        .listStyle(.plain)
                        .scrollContentBackground(.hidden)
                        .contentMargins(.bottom, 24, for: .scrollContent)
                        .scrollEdgeEffectStyle(.soft, for: .all)
                    }
                }
            } else { ProgressView().frame(maxHeight: .infinity) }
        }
        .onChange(of: completed) { Feedback.selection() }
        .task(id: workspace.generation) { await load() }
        .sheet(isPresented: $choosingPages) { TaskPages() }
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

    private var shown: [FfiTask]? {
        guard let tag else { return tasks }
        return tasks?.filter { $0.tags.contains(tag) }
    }

    private var filterMenu: some View {
        let tags = Set((tasks ?? []).flatMap(\.tags)).sorted { $0.localizedStandardCompare($1) == .orderedAscending }
        return Menu {
            if !tags.isEmpty {
                Picker("Filter by tag", selection: $tag) {
                    Text("All tags").tag(String?.none)
                    ForEach(tags, id: \.self) { Text("#\($0)").tag(Optional($0)) }
                }.pickerStyle(.menu)
            }
            Button("Choose pages…", systemImage: "eye") { choosingPages = true }
        } label: {
            ShellSymbol(tag == nil ? "line.3.horizontal.decrease" : "line.3.horizontal.decrease.circle.fill")
        }
        .accessibilityLabel("Filter tasks").accessibilityValue(tag.map { "#\($0)" } ?? "")
        .accessibilityIdentifier("tasks.filter")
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
                        .font(.title3)
                        .fontWeight(.regular)
                        .foregroundStyle(task.checked ? Color.accentColor : Color(uiColor: .tertiaryLabel))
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
                VStack(alignment: .leading, spacing: 3) {
                    Text(title)
                        .strikethrough(task.checked)
                        .foregroundStyle(task.checked ? .secondary : .primary)
                        .lineLimit(typeSize.isAccessibilitySize ? nil : 4)
                    if task.pageTitle != title {
                        Text(task.pageTitle).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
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
                }.padding(.vertical, 9).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
            }.accessibilityIdentifier("tasks.open.\(task.shellID)")
            Button {
                Feedback.selection()
                editing = task
            } label: {
                Image(systemName: "calendar")
                    .font(.subheadline)
                    .foregroundStyle(task.due != nil && !task.checked ? Color.accentColor : Color(uiColor: .tertiaryLabel))
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .disabled(changing != nil).accessibilityLabel("Schedule \(title)")
            .accessibilityIdentifier("tasks.schedule.\(task.shellID)")
        }.buttonStyle(.plain)
    }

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

    private func change(_ task: FfiTask, fields: [String: Any], feedback: ChangeFeedback) {
        guard changing == nil else { return }
        changing = task.shellID
        Task {
            defer { changing = nil }
            if await workspace.update(task, fields: fields) { feedback.play() } else { await load() }
        }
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
                    List(rows(hidden), id: \.page.id) { row in
                        Toggle(isOn: Binding(get: { !row.off }, set: { set(row.page.id, hide: !$0) })) {
                            HStack {
                                PageMark(icon: row.page.icon, kind: row.page.kind, isFolder: row.page.isFolder)
                                Text(row.page.title).lineLimit(2)
                            }.padding(.leading, CGFloat(min(row.page.depth, 4)) * 12)
                        }
                        .disabled(row.inherited || workspace.working)
                        .accessibilityHint(row.inherited ? "Turn on the page above it first" : "")
                    }
                    .overlay { if workspace.pages.isEmpty { Text("No pages yet").foregroundStyle(.secondary) } }
                } else { ProgressView() }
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
        .holdsArrival(when: TaskDate.day(date) != (task.due ?? TaskDate.day(.now))
                      || (includeTime ? TaskDate.time(time) : nil) != task.remindAt)
        .presentationBackground(Color(uiColor: .systemGroupedBackground))
        .presentationDetents(choosingDate || typeSize.isAccessibilitySize ? [.large] : [.height(formHeight), .large])
    }
}
