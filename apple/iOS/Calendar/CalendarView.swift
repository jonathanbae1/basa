import SwiftUI

/// Events of this iPhone's calendars beside the vault's daily notes, dated pages and tasks.
struct CalendarView: View {
    private enum Mode: String, CaseIterable, Identifiable {
        case month, week, day, agenda
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .month: "Month"
            case .week: "Week"
            case .day: "Day"
            case .agenda: "Agenda"
            }
        }
        var unit: Calendar.Component {
            switch self {
            case .week: .weekOfYear
            case .day: .day
            default: .month
            }
        }
        var previous: LocalizedStringKey {
            switch self {
            case .week: "Previous week"
            case .day: "Previous day"
            default: "Previous month"
            }
        }
        var next: LocalizedStringKey {
            switch self {
            case .week: "Next week"
            case .day: "Next day"
            default: "Next month"
            }
        }
    }

    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    @AppStorage("calendar.mode") private var mode = Mode.month
    @AppStorage("calendar.hideTasks") private var hideTasks = false
    @State private var selected = Calendar.current.startOfDay(for: .now)
    @State private var agenda = CalendarAgenda()
    @State private var events: [CalendarEvent] = []
    @State private var loaded = false
    @State private var sheet: CalendarSheet?
    @State private var sources = false

    private var calendar: Calendar { .current }

    var body: some View {
        let days = visibleDays
        var shown = agenda
        if hideTasks { shown.removeTasks() }
        let content = DayContents(events: events, agenda: shown, personal: hideTasks ? [] : workspace.personal.tasks)
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                header
                Picker("View", selection: $mode) {
                    ForEach(Mode.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented).padding(.bottom, 10)
                .accessibilityIdentifier("calendar.mode")
                connection
                switch mode {
                case .month:
                    weekdays
                    grid(days, content: content).gesture(paging)
                    CalendarDay(day: selected, content: content, sheet: $sheet)
                case .week:
                    weekdays
                    grid(days, content: content).gesture(paging)
                    ForEach(days, id: \.self) { CalendarDay(day: $0, content: content, sheet: $sheet) }
                case .day:
                    CalendarDayGrid(day: selected, content: content, sheet: $sheet)
                        .simultaneousGesture(paging)
                case .agenda:
                    let busy = days.filter { !content.items(on: TaskDate.day($0)).isEmpty }
                    ForEach(busy, id: \.self) { CalendarDay(day: $0, content: content, sheet: $sheet) }
                    if busy.isEmpty, loaded {
                        ArtworkUnavailableView("Nothing planned", systemImage: "calendar",
                                               description: Text("No events, dated pages or tasks in the next 60 days."))
                            .frame(maxWidth: .infinity).padding(.vertical, 24)
                    }
                }
            }
            .padding(.horizontal, 20).padding(.bottom, 32)
        }
        .scrollEdgeEffectStyle(.soft, for: .all)
        .buttonStyle(.plain)
        .task(id: Query(first: days.first, last: days.last, vault: workspace.generation, events: workspace.events.generation)) {
            await load(days)
        }
        .refreshable { await workspace.sync.synchronize(); await load(days) }
        .sheet(item: $sheet) { sheet in
            switch sheet {
            case let .event(event, day): EventEditor(original: event, day: day)
            case let .task(task, isNew): TodoEditor(task: task, isNew: isNew)
            case let .date(page): MoveDatedPage(page: page)
            }
        }
        .sheet(isPresented: $sources) { CalendarSources() }
    }

    private struct Query: Equatable {
        let first: Date?, last: Date?
        let vault: UInt64
        let events: Int
    }

    private func load(_ days: [Date]) async {
        guard let first = days.first, let last = days.last,
              let end = calendar.date(byAdding: .day, value: 1, to: last) else { return }
        do {
            let next = try await workspace.perform { try CalendarAgenda($0).narrowed(from: TaskDate.day(first), to: TaskDate.day(last)) }
            guard !Task.isCancelled else { return }
            agenda = next
        } catch { workspace.report(error) }
        let next = await workspace.events.events(in: first..<end)
        guard !Task.isCancelled else { return }
        events = next
        loaded = true
    }

    /// The days on screen: whole weeks around the month, one week, or 60 days from today.
    private var visibleDays: [Date] {
        let first: Date, count: Int
        switch mode {
        case .month:
            guard let month = calendar.dateInterval(of: .month, for: selected),
                  let start = calendar.dateInterval(of: .weekOfYear, for: month.start)?.start,
                  let weeks = calendar.range(of: .weekOfMonth, in: .month, for: selected)?.count else { return [] }
            (first, count) = (start, weeks * 7)
        case .week:
            (first, count) = (calendar.dateInterval(of: .weekOfYear, for: selected)?.start ?? selected, 7)
        case .day:
            (first, count) = (calendar.startOfDay(for: selected), 1)
        case .agenda:
            (first, count) = (calendar.startOfDay(for: .now), 60)
        }
        return (0..<count).compactMap { calendar.date(byAdding: .day, value: $0, to: first) }
    }

    private var header: some View {
        HStack(spacing: 0) {
            Text(mode == .agenda ? Date.now : selected, format: .dateTime.month(.wide).year())
                .font(.title2.bold()).tracking(-0.3).lineLimit(1).minimumScaleFactor(0.7)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            if mode != .agenda {
                Button { page(-1) } label: { ShellSymbol("chevron.backward") }
                    .accessibilityLabel(mode.previous)
                Button {
                    Feedback.selection()
                    withAnimation(reduceMotion ? nil : .snappy(duration: 0.22)) { selected = calendar.startOfDay(for: .now) }
                } label: { Text("Today").font(.subheadline.weight(.medium)).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
                    .accessibilityIdentifier("calendar.today")
                Button { page(1) } label: { ShellSymbol("chevron.forward") }
                    .accessibilityLabel(mode.next)
            }
            Menu {
                Button("New event", systemImage: "calendar.badge.plus") { sheet = .event(nil, day: newDay) }
                    .disabled(!canAddEvents)
                Button("New task", systemImage: "checkmark.circle") {
                    var task = personalNew(title: "")
                    task.due = TaskDate.day(newDay)
                    sheet = .task(task, isNew: true)
                }
                Button("Open daily note", systemImage: "note.text") { workspace.dailyNote(on: TaskDate.day(newDay)) }
                Divider()
                Toggle("Hide tasks", systemImage: "checkmark.circle", isOn: $hideTasks)
                    .accessibilityIdentifier("calendar.hideTasks")
                Button("Calendars…", systemImage: "list.bullet") { sources = true }
            } label: { ShellSymbol("plus") }
                .accessibilityLabel("Add to calendar").accessibilityIdentifier("calendar.add")
        }
        .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
        .padding(.top, 6)
    }

    private var newDay: Date { mode == .agenda ? calendar.startOfDay(for: .now) : selected }
    private var canAddEvents: Bool {
        workspace.events.connected && workspace.events.failure == nil && workspace.events.calendars.contains(where: \.editable)
    }

    @ViewBuilder private var connection: some View {
        if !workspace.events.connected || workspace.events.failure != nil { CalendarConnection().padding(.bottom, 12) }
    }

    private var weekdays: some View {
        let symbols = calendar.veryShortStandaloneWeekdaySymbols
        return HStack(spacing: 0) {
            ForEach(0..<7, id: \.self) { index in
                Text(symbols[(index + calendar.firstWeekday - 1) % 7])
                    .font(.caption.weight(.semibold)).foregroundStyle(.secondary).frame(maxWidth: .infinity)
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge).accessibilityHidden(true).padding(.bottom, 4)
    }

    private func grid(_ days: [Date], content: DayContents) -> some View {
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: 7), spacing: 2) {
            ForEach(days, id: \.self) { day in
                let items = content.items(on: TaskDate.day(day))
                let chosen = calendar.isDate(day, inSameDayAs: selected)
                let today = calendar.isDateInToday(day)
                let outside = mode == .month && !calendar.isDate(day, equalTo: selected, toGranularity: .month)
                Button {
                    Feedback.selection()
                    withAnimation(reduceMotion ? nil : .snappy(duration: 0.18)) { selected = day }
                } label: {
                    VStack(spacing: 3) {
                        Text(day, format: .dateTime.day())
                            .font(.body.weight(today || chosen ? .semibold : .regular)).monospacedDigit()
                            .foregroundStyle(chosen ? (today ? Color.white : Color(uiColor: .systemBackground))
                                             : today ? Color.basaAccent : outside ? Color.secondary : Color.primary)
                            .frame(width: 34, height: 34)
                            .background { if chosen { Circle().fill(today ? Color.basaAccent : Color.primary) } }
                        HStack(spacing: 3) {
                            ForEach(items.prefix(3)) { item in
                                Circle().fill(item.color(in: workspace.events)).frame(width: 5, height: 5)
                            }
                        }.frame(height: 5).opacity(outside ? 0.5 : 1)
                    }
                    .frame(maxWidth: .infinity, minHeight: 48).contentShape(Rectangle())
                }
                .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
                .contextMenu {
                    Button("New event", systemImage: "calendar.badge.plus") { selected = day; sheet = .event(nil, day: day) }
                        .disabled(!canAddEvents)
                    Button("Open daily note", systemImage: "note.text") { workspace.dailyNote(on: TaskDate.day(day)) }
                }
                .accessibilityLabel(Text(day, format: .dateTime.weekday(.wide).month(.wide).day()))
                .accessibilityValue(items.isEmpty ? "" : "\(items.count) items")
                .accessibilityAddTraits(chosen ? .isSelected : [])
                .accessibilityIdentifier("calendar.day.\(TaskDate.day(day))")
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .contentShape(Rectangle())
    }

    private var paging: some Gesture {
        DragGesture(minimumDistance: 24).onEnded { drag in
            let across = drag.translation.width
            guard abs(across) > 60, abs(across) > abs(drag.translation.height) * 1.6 else { return }
            page(across < 0 ? 1 : -1)
        }
    }

    private func page(_ step: Int) {
        guard let day = calendar.date(byAdding: mode.unit, value: step, to: selected) else { return }
        Feedback.snap()
        withAnimation(reduceMotion ? nil : .snappy(duration: 0.22)) { selected = calendar.startOfDay(for: day) }
    }
}

enum CalendarSheet: Identifiable {
    case event(CalendarEvent?, day: Date)
    case task(FfiTodo, isNew: Bool)
    case date(DatedPage)

    var id: String {
        switch self {
        case let .event(event, day): "event.\(event?.id ?? TaskDate.day(day))"
        case let .task(task, _): "task.\(task.id)"
        case let .date(page): "date.\(page.id)"
        }
    }
}

enum DayItem: Identifiable {
    case event(CalendarEvent)
    case page(DatedPage)
    case task(TaskItem)

    var id: String {
        switch self {
        case let .event(event): "event.\(event.id)"
        case let .page(page): "page.\(page.id)"
        case let .task(task): "task.\(task.id)"
        }
    }

    @MainActor func color(in events: CalendarEvents) -> Color {
        switch self {
        case let .event(event): events.color(of: event.calendarID)
        case .page: Color.basaAccent
        case .task: .secondary
        }
    }
}

/// Everything on a day, whole-day items first, then by time.
struct DayContents {
    let events: [CalendarEvent]
    let agenda: CalendarAgenda
    let personal: [FfiTodo]

    func items(on day: String) -> [DayItem] {
        guard let start = TaskDate.date(day), let end = Calendar.current.date(byAdding: .day, value: 1, to: start) else { return [] }
        var timed: [(at: Date, item: DayItem)] = []
        for event in events where event.start < end && (event.end > start || event.start >= start) {
            timed.append((event.allDay ? .distantPast : max(event.start, start), .event(event)))
        }
        for page in agenda.pages(on: day) { timed.append((.distantPast, .page(page))) }
        for task in agenda.tasks where task.due == day {
            timed.append((task.remindAt.flatMap { TaskDate.moment(day: day, time: $0) } ?? .distantFuture, .task(.page(task))))
        }
        for task in personal where !task.done && task.due == day {
            timed.append((task.time.flatMap { TaskDate.moment(day: day, time: $0) } ?? .distantFuture, .task(.own(task))))
        }
        // The order of equal times is the order they were read in.
        return timed.enumerated().sorted { ($0.element.at, $0.offset) < ($1.element.at, $1.offset) }.map(\.element.item)
    }
}

private struct CalendarDay: View {
    @Environment(Workspace.self) private var workspace
    let day: Date
    let content: DayContents
    @Binding var sheet: CalendarSheet?

    var body: some View {
        let key = TaskDate.day(day)
        let items = content.items(on: key)
        let note = content.agenda.notes[key]
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(day, format: .dateTime.weekday(.wide).month().day()).font(.headline).accessibilityAddTraits(.isHeader)
                Spacer()
                Button { workspace.dailyNote(on: key) } label: {
                    Label(note == nil ? "Create daily note" : "Daily note", systemImage: note == nil ? "plus" : "note.text")
                        .font(.subheadline).foregroundStyle(.tint).frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
                .accessibilityIdentifier("calendar.note.\(key)")
            }.padding(.top, 14)
            if items.isEmpty {
                Text("Nothing planned").foregroundStyle(.secondary).padding(.vertical, 8)
            }
            ForEach(items) { DayItemRow(item: $0, sheet: $sheet) }
        }
    }
}

struct DayItemRow: View {
    @Environment(Workspace.self) private var workspace
    let item: DayItem
    @Binding var sheet: CalendarSheet?

    var body: some View {
        switch item {
        case let .event(event):
            Button { sheet = .event(event, day: event.start) } label: {
                line(event.name, detail: event.location.isEmpty ? nil : event.location, time: time(event)) {
                    Capsule().fill(item.color(in: workspace.events)).frame(width: 4, height: 28).frame(width: 44)
                }
            }
            .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
            .accessibilityHint(event.editable ? "Opens the event" : "Shows a read-only event")
        case let .page(page):
            Button { workspace.open(page.pageID) } label: {
                line(page.title.isEmpty ? String(localized: "Untitled") : page.title,
                     detail: page.first == page.last ? nil : "\(TaskDate.label(day: page.first, time: nil)) – \(TaskDate.label(day: page.last, time: nil))",
                     time: nil) { PageMark(icon: workspace.page(page.pageID)?.icon).frame(width: 44) }
            }
            .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
            .contextMenu {
                Button("Change date…", systemImage: "calendar") { sheet = .date(page) }
            }
        case let .task(item):
            HStack(spacing: 0) {
                TaskCheck(item: item)
                Button {
                    switch item {
                    case let .page(task): workspace.open(task)
                    case let .own(task): sheet = .task(task, isNew: false)
                    }
                } label: { line(item.name, detail: item.place, time: item.time.map(TaskDate.displayTime)) { EmptyView() } }
                .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
            }
        }
    }

    private func time(_ event: CalendarEvent) -> String {
        event.allDay ? String(localized: "All day") : event.start.formatted(date: .omitted, time: .shortened)
    }

    private func line<Mark: View>(_ title: String, detail: String?, time: String?, @ViewBuilder mark: () -> Mark) -> some View {
        HStack(spacing: 4) {
            mark()
            VStack(alignment: .leading, spacing: 2) {
                Text(title).lineLimit(2)
                if let detail { Text(detail).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
            }
            Spacer(minLength: 8)
            if let time { Text(time).font(.subheadline).foregroundStyle(.secondary).monospacedDigit() }
        }
        .padding(.vertical, 6).frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
        .multilineTextAlignment(.leading)
    }
}

/// Connects the calendars, or says why their events are missing.
struct CalendarConnection: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.openURL) private var openURL

    var body: some View {
        let events = workspace.events
        VStack(alignment: .leading, spacing: 8) {
            Text(verbatim: events.failure?.errorDescription ?? String(localized: "Connect your calendars to see events here and on Home. Event changes are saved in Calendar, not in your workspace."))
                .font(.subheadline).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if events.failure?.inSettings == true {
                Button("Open Settings") {
                    if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                }.buttonStyle(.bordered).frame(minHeight: 44)
            } else if events.failure == nil {
                Button { Task { await events.connect() } } label: {
                    if events.connecting { ProgressView() } else { Text("Connect Calendar") }
                }
                .buttonStyle(.borderedProminent).disabled(events.connecting).frame(minHeight: 44)
                .accessibilityIdentifier("calendar.connect")
            }
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.basaCard, in: .rect(cornerRadius: 14))
    }
}

/// Which calendars are shown. Presented from Calendar and pushed from Settings.
struct CalendarSources: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            CalendarSourceList()
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }.presentationDetents([.medium, .large])
    }
}

struct CalendarSourceList: View {
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let events = workspace.events
        CanvasForm {
            if !events.connected || events.failure != nil {
                CalendarConnection().listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
            }
            let accounts = Dictionary(grouping: events.calendars, by: \.account)
            ForEach(accounts.keys.sorted(), id: \.self) { account in
                Section(account.isEmpty ? String(localized: "Calendars") : account) {
                    ForEach(accounts[account] ?? []) { source in
                        Toggle(isOn: Binding(get: { !events.hidden.contains(source.id) }, set: { events.setHidden(source.id, !$0) })) {
                            Label { Text(source.title) } icon: {
                                Circle().fill(events.color(of: source.id)).frame(width: 12, height: 12)
                            }
                        }
                    }
                }
            }
            if events.connected {
                Section {
                    Button("Disconnect calendars", role: .destructive) { events.disconnect() }
                } footer: { Text("Basa stops showing events. Your calendars are not changed.") }
            }
        }
        .navigationTitle("Calendars").navigationBarTitleDisplayMode(.inline)
        .task(id: events.generation) { _ = await events.events(in: Date.now..<Date.now.addingTimeInterval(1)) }
    }
}
