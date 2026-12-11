import SwiftUI

// New in Basa: the Calendar route. A month of six weeks or a single week as a grid of day
// cells. A cell shows the day's daily note (its page icon, or a `+` under the pointer when there is none, which creates
// it), then the day's events, all-day ones first and timed ones with their start, each with its calendar's colour, then the
// tasks dated that day. Rows past what a cell fits become "+N more" and open the whole day in a popover. The week has no
// hour axis: its seven cells list the same rows, only taller. Notes and tasks show whatever the calendar access is;
// events need it, so a line above the grid offers the prompt, or the Privacy pane once it was refused.
//
// Events can be created and changed: "New Event" in the header and a double-click on a day's empty space open
// `EventEditorView` in a sheet on an all-day draft of that day; clicking an event opens a popover with its details and,
// when its calendar accepts changes, Edit. Both need access `granted` and a writable calendar.
//
// The screen takes the window's whole width, under the shared header. The shown month or week is the title, and
// the controls are ‹ Today ›, Month / Week / Agenda (the Mac's Agenda lists the days of the month that hold something) and
// + for a new event. The first read of the events shows `ScreenSkeleton`.
//
// Accessibility identifiers: `calendar.view`, `calendar.mode`, `calendar.previous`, `calendar.today`, `calendar.next`,
// `calendar.newEvent`, `calendar.connect`, `calendar.openSettings`, `calendar.error`, `calendar.day.<date>`,
// `calendar.open.<date>`, `calendar.note.<date>`, `calendar.more.<date>`, `calendar.event.<id>`,
// `calendar.event.edit.<id>`, `calendar.task.<pageID>.<index>`.

struct CalendarView: View {
    var state: AppState
    var models: ShellModels

    @State private var editorRequest: EventEditorRequest?
    #if os(iOS)
    /// The day whose agenda the phone shows under the grid; nil until one is tapped.
    @State private var selectedKey: String?
    #endif

    /// Creating needs full access and a visible calendar that accepts writes.
    private var canCreate: Bool {
        state.calendars.access == .granted && !state.calendars.writableCalendars.isEmpty
    }

    /// An all-day draft on `dateKey`, in the default calendar when it is writable, else the first writable one.
    private func newEvent(on dateKey: String) {
        Task {
            let writable = state.calendars.writableCalendars
            let preferred = await state.calendars.defaultCalendarID()
            guard let id = writable.first(where: { $0.id == preferred })?.id ?? writable.first?.id else { return }
            editorRequest = EventEditorRequest(
                draft: .new(on: dateKey, calendarID: id, calendar: models.calendar.calendar)
            )
        }
    }

    var body: some View {
        let model = models.calendar
        Group {
            if model.isLoaded {
                loaded(model)
            } else {
                ScreenSkeleton()
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("calendar.view")
        .task {
            await state.calendars.refresh()
            await models.tasks.reload()
            await model.reload()
        }
        .onChange(of: state.calendars.revision) { Task { await model.reload() } }
        .sheet(item: $editorRequest) { request in
            EventEditorView(calendars: state.calendars, draft: request.draft) { editorRequest = nil }
        }
    }

    @ViewBuilder private func loaded(_ model: CalendarModel) -> some View {
        let days = model.days
        #if os(macOS)
        // the header stays where it is while the days scroll, and they take the window's whole width
        VStack(alignment: .leading, spacing: 0) {
            header(model)
                .padding(.horizontal, 20)
                .padding(.top, 20)
                .padding(.bottom, 10)
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    accessLine
                    errorLine(model)
                    if model.mode == .agenda {
                        CalendarAgendaList(
                            state: state, models: models, days: days, edit: { editorRequest = EventEditorRequest(draft: $0) }
                        )
                    } else {
                        weekdayRow(days)
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: 7), spacing: 0) {
                            ForEach(days) { day in
                                CalendarDayCell(
                                    state: state, models: models, day: day, mode: model.mode, canCreate: canCreate,
                                    newEvent: newEvent(on:), edit: { editorRequest = EventEditorRequest(draft: $0) }
                                )
                            }
                        }
                        .overlay(Rectangle().strokeBorder(Color.primary.opacity(0.12), lineWidth: 0.5))
                    }
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 24)
            }
        }
        #else
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                header(model)
                accessLine
                errorLine(model)
                weekdayRow(days)
                // a cell is too narrow on a phone to list a day's rows: it shows the day's number and a dot for each kind of
                // row, and the day tapped lists its rows under the grid
                let selected = selectedDay(in: days)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: 7), spacing: 4) {
                    ForEach(days) { day in
                        CalendarCompactDayCell(state: state, day: day, isSelected: day.dateKey == selected?.dateKey) {
                            selectedKey = day.dateKey
                        }
                    }
                }
                if let selected {
                    Divider()
                    CalendarAgenda(
                        state: state, models: models, day: selected, canCreate: canCreate,
                        newEvent: newEvent(on:), edit: { editorRequest = EventEditorRequest(draft: $0) }
                    )
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 12)
            .padding(.bottom, 24)
        }
        #endif
    }

    @ViewBuilder private func errorLine(_ model: CalendarModel) -> some View {
        if let message = model.errorMessage {
            Text(message)
                .font(.caption)
                .foregroundStyle(.red)
                .accessibilityIdentifier("calendar.error")
        }
    }

    @ViewBuilder private func header(_ model: CalendarModel) -> some View {
        #if os(macOS)
        // the shown month or week is the title; the controls are the compact ones of the brief: ‹ Today ›, the view, and +
        ScreenHeader(title: model.title, systemImage: "calendar", identifier: "calendar") {
            macSteps(model)
            modePicker(model)
                .controlSize(.small)
                .fixedSize()
                .padding(.horizontal, 6)
            if canCreate {
                ScreenIconButton(title: String(localized: "New Event"), systemImage: "plus", identifier: "calendar.newEvent") {
                    let today = model.days.first(where: \.isToday)?.dateKey
                    newEvent(on: today ?? LocalDateKey.string(for: model.anchor, calendar: model.calendar))
                }
            }
        }
        #else
        // the title and the arrows share one line, the view's picker takes the next; New Event is in the day's agenda
        VStack(alignment: .leading, spacing: 8) {
            ScreenHeader(title: model.title, systemImage: "calendar", identifier: "calendar") { stepButtons(model) }
            modePicker(model)
                .controlSize(.large)
        }
        #endif
    }

    #if os(macOS)
    private func macSteps(_ model: CalendarModel) -> some View {
        let weeks = model.mode == .week
        return HStack(spacing: 2) {
            ScreenIconButton(title: weeks ? String(localized: "Previous week") : String(localized: "Previous month"), systemImage: "chevron.left", identifier: "calendar.previous") {
                Task { await model.step(-1) }
            }
            Button("Today") { Task { await model.showToday() } }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .help("Show today")
                .accessibilityIdentifier("calendar.today")
            ScreenIconButton(title: weeks ? String(localized: "Next week") : String(localized: "Next month"), systemImage: "chevron.right", identifier: "calendar.next") {
                Task { await model.step(1) }
            }
        }
    }
    #endif

    private func modePicker(_ model: CalendarModel) -> some View {
        Picker("View", selection: Binding(get: { model.mode }, set: { mode in
            model.mode = mode
            Task { await model.reload() }
        })) {
            Text("Month").tag(CalendarMode.month)
            Text("Week").tag(CalendarMode.week)
            #if os(macOS)
            Text("Agenda").tag(CalendarMode.agenda)
            #endif
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .accessibilityLabel("View")
        .accessibilityIdentifier("calendar.mode")
    }

    #if os(iOS)
    private func stepButtons(_ model: CalendarModel) -> some View {
        HStack(spacing: 4) {
            Button { Task { await model.step(-1) } } label: {
                Image(systemName: "chevron.left").frame(width: 20, height: 20).touchTarget()
            }
            .accessibilityLabel(model.mode == .month ? "Previous month" : "Previous week")
            .accessibilityIdentifier("calendar.previous")
            Button { Task { await model.showToday() } } label: { Text("Today").touchTarget() }
                .accessibilityIdentifier("calendar.today")
            Button { Task { await model.step(1) } } label: {
                Image(systemName: "chevron.right").frame(width: 20, height: 20).touchTarget()
            }
            .accessibilityLabel(model.mode == .month ? "Next month" : "Next week")
            .accessibilityIdentifier("calendar.next")
        }
    }
    #endif

    #if os(iOS)
    /// The day tapped, or today, or the first day of the shown month when neither is in the grid.
    private func selectedDay(in days: [CalendarDay]) -> CalendarDay? {
        days.first { $0.dateKey == selectedKey } ?? days.first(where: \.isToday) ?? days.first(where: \.inMonth) ?? days.first
    }
    #endif

    /// Without access the events are absent and the line says why; granted shows nothing.
    @ViewBuilder private var accessLine: some View {
        switch state.calendars.access {
        case .granted:
            EmptyView()
        case .notDetermined:
            HStack(spacing: 10) {
                Text("Connect calendars to see your events")
                    .foregroundStyle(.secondary)
                Button { Task { await state.calendars.connect() } } label: { Text("Connect").touchTarget() }
                    .accessibilityIdentifier("calendar.connect")
            }
        case .denied, .restricted, .writeOnly:
            HStack(spacing: 10) {
                Text(deniedMessage)
                    .foregroundStyle(.secondary)
                #if os(macOS)
                Button("Open System Settings") {
                    if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars") {
                        NSWorkspace.shared.open(url)
                    }
                }
                .accessibilityIdentifier("calendar.openSettings")
                #endif
            }
        }
    }

    private var deniedMessage: String {
        switch state.calendars.access {
        case .restricted:
            PlatformMetrics.isTouch
                ? String(localized: "Calendar access is restricted on this iPhone, so Basa cannot show your events.")
                : String(localized: "Calendar access is restricted on this Mac, so Basa cannot show your events.")
        case .writeOnly: String(localized: "Basa can only add events to your calendars. Allow full access to see them.")
        default: String(localized: "Calendar access is off. Allow Basa in System Settings to see your events.")
        }
    }

    private func weekdayRow(_ days: [CalendarDay]) -> some View {
        let calendar = models.calendar.calendar
        let symbols = calendar.shortStandaloneWeekdaySymbols
        return HStack(spacing: 0) {
            ForEach(days.prefix(7)) { day in
                Text(symbols[(calendar.component(.weekday, from: day.date) - 1) % max(symbols.count, 1)])
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: PlatformMetrics.isTouch ? .center : .leading)
                    .padding(.horizontal, PlatformMetrics.isTouch ? 0 : 6)
            }
        }
        .accessibilityHidden(true)
    }
}

/// One row of a cell: an event or a task.
private enum CalendarEntry: Identifiable {
    case event(CalendarEvent)
    case task(TaskItem)

    var id: String {
        switch self {
        case .event(let event): "e:" + event.id
        case .task(let task): "t:" + task.id
        }
    }
}

/// The rows of a day: its events, then its tasks.
private extension CalendarDay {
    var entries: [CalendarEntry] { events.map(CalendarEntry.event) + tasks.map(CalendarEntry.task) }
}

/// What a day cell of the Mac grid decides from its width.
enum CalendarCellMetrics {
    /// The narrowest cell that shows the start of a timed event ("10:00 AM") before its title: the dot, the time at 11 pt and
    /// room for a few letters of the title.
    static let startMinimumWidth: CGFloat = 124

    static func showsStart(cellWidth: CGFloat) -> Bool { cellWidth >= startMinimumWidth }
}

#if os(macOS)
/// The Mac's Agenda: the days of the shown month that hold a note, an event or a task (and today), one block each, with the
/// weekday and the number on the left and the rows of the day on the right.
private struct CalendarAgendaList: View {
    var state: AppState
    var models: ShellModels
    var days: [CalendarDay]
    /// Opens the editor sheet on a draft.
    var edit: (EventDraft) -> Void

    @Environment(\.vaultAccent) private var accent

    var body: some View {
        let shown = days.filter { $0.inMonth && ($0.isToday || $0.note != nil || !$0.entries.isEmpty) }
        VStack(alignment: .leading, spacing: 0) {
            if shown.isEmpty {
                Text("Nothing is planned this month.")
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 24)
            }
            ForEach(shown) { day in
                block(day)
                Divider()
            }
        }
        .accessibilityIdentifier("calendar.agenda")
    }

    private func block(_ day: CalendarDay) -> some View {
        let calendar = models.calendar.calendar
        let number = calendar.component(.day, from: day.date)
        return HStack(alignment: .top, spacing: 16) {
            VStack(spacing: 0) {
                Text(day.date.formatted(.dateTime.weekday(.abbreviated)))
                    .font(.caption)
                    .foregroundStyle(day.isToday ? AnyShapeStyle(accent) : AnyShapeStyle(.secondary))
                Text("\(number)")
                    .font(.system(size: 20, weight: .semibold))
                    .foregroundStyle(day.isToday ? AnyShapeStyle(accent) : AnyShapeStyle(.primary))
            }
            .frame(width: 44)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                if let note = day.note {
                    Button { state.tabs.open(note.id) } label: {
                        HStack(spacing: 6) {
                            PageNodeIcon(node: note, width: 18)
                            Text(note.title.isEmpty ? String(localized: "Untitled") : note.title)
                                .lineLimit(1)
                            Spacer(minLength: 0)
                        }
                        .font(.system(size: 13))
                        .padding(.horizontal, 4)
                        .frame(minHeight: 24)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help("Open the note of this day")
                    .accessibilityLabel(String(localized: "Open note, \(day.date.formatted(date: .complete, time: .omitted))"))
                    .accessibilityIdentifier("calendar.note.\(day.dateKey)")
                }
                ForEach(day.entries) { entry in
                    CalendarEntryRow(state: state, models: models, entry: entry, day: day, edit: edit, large: true)
                }
                if day.note == nil, day.entries.isEmpty {
                    Text("Nothing planned")
                        .font(.system(size: 13))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 4)
                        .frame(minHeight: 24, alignment: .leading)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 10)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("calendar.day.\(day.dateKey)")
    }
}

private struct CalendarDayCell: View {
    var state: AppState
    var models: ShellModels
    var day: CalendarDay
    var mode: CalendarMode
    /// Whether an event can be created: access is granted and a calendar accepts writes.
    var canCreate: Bool
    /// Starts an all-day draft on the day with the given key.
    var newEvent: (String) -> Void
    /// Opens the editor sheet on a draft.
    var edit: (EventDraft) -> Void

    @State private var hovered = false
    @State private var showAll = false
    /// The cell's width as laid out; 0 until the first pass, which leaves the start out.
    @State private var width: CGFloat = 0

    /// Rows that fit before "+N more".
    private var limit: Int { mode == .month ? 4 : 14 }
    private var entries: [CalendarEntry] { day.entries }

    var body: some View {
        let all = entries
        // one row less than the limit is shown when some do not fit, so "+N more" never stands for a single row
        let shown = all.count > limit ? limit - 1 : all.count
        VStack(alignment: .leading, spacing: 2) {
            CalendarDayHeader(state: state, models: models, day: day, hovered: hovered)
            ForEach(all.prefix(shown)) { entry in
                CalendarEntryRow(
                    state: state, models: models, entry: entry, day: day, edit: edit,
                    showsStart: CalendarCellMetrics.showsStart(cellWidth: width)
                )
            }
            if all.count > shown {
                Button("+\(all.count - shown) more") { showAll = true }
                    .buttonStyle(.plain)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 2)
                    .accessibilityIdentifier("calendar.more.\(day.dateKey)")
                    .popover(isPresented: $showAll, arrowEdge: .bottom) {
                        VStack(alignment: .leading, spacing: 4) {
                            CalendarDayHeader(state: state, models: models, day: day, hovered: true, showsDate: true)
                            ForEach(all) { entry in
                                CalendarEntryRow(state: state, models: models, entry: entry, day: day, edit: editFromMore)
                            }
                        }
                        .padding(12)
                        .frame(width: 280, alignment: .leading)
                    }
            }
            Spacer(minLength: 0)
        }
        .padding(6)
        .frame(maxWidth: .infinity, minHeight: mode == .month ? 112 : 360, alignment: .topLeading)
        .background(background)
        .overlay(Rectangle().strokeBorder(Color.primary.opacity(0.08), lineWidth: 0.5))
        .contentShape(Rectangle())
        // empty space only: the buttons of the cell take their own clicks
        .onTapGesture(count: 2) {
            if canCreate { newEvent(day.dateKey) }
        }
        .onHover { hovered = $0 }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("calendar.day.\(day.dateKey)")
    }

    /// The popover of the whole day closes before the sheet opens.
    private func editFromMore(_ draft: EventDraft) {
        showAll = false
        edit(draft)
    }

    private var background: Color {
        if day.isToday { return Color.accentColor.opacity(0.07) }
        return day.inMonth ? .clear : Color.primary.opacity(0.03)
    }
}
#endif

#if os(iOS)
/// A day of the grid on a phone: its number, and a dot for each of its first events and one for its tasks. Tapping it
/// selects the day, whose rows the agenda lists under the grid.
private struct CalendarCompactDayCell: View {
    var state: AppState
    var day: CalendarDay
    var isSelected: Bool
    var select: () -> Void

    var body: some View {
        Button(action: select) {
            VStack(spacing: 3) {
                Text(String(Int(day.dateKey.suffix(2)) ?? 0))
                    .font(.system(size: 17, weight: day.isToday || isSelected ? .semibold : .regular))
                    .foregroundStyle(numberStyle)
                    .frame(width: 34, height: 34)
                    .background(day.isToday ? Color.accentColor : .clear, in: Circle())
                    .overlay(Circle().strokeBorder(isSelected ? Color.primary.opacity(0.5) : .clear, lineWidth: 1.5))
                HStack(spacing: 3) {
                    ForEach(Array(day.events.prefix(3).enumerated()), id: \.offset) { _, event in
                        Circle()
                            .fill(Color(hex: state.calendars.colorHex(of: event.calendarID) ?? 0x808080))
                            .frame(width: 6, height: 6)
                    }
                    if !day.tasks.isEmpty {
                        Circle().strokeBorder(Color.secondary, lineWidth: 1).frame(width: 6, height: 6)
                    }
                }
                .frame(height: 6)
            }
            .frame(maxWidth: .infinity, minHeight: 52)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityIdentifier("calendar.day.\(day.dateKey)")
    }

    private var numberStyle: AnyShapeStyle {
        if day.isToday { return AnyShapeStyle(Color.white) }
        return day.inMonth ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary)
    }

    /// "Thursday, December 3, 2026, 2 events, 1 task, has a note": what the dots and the number stand for.
    private var label: String {
        var parts = [day.date.formatted(date: .complete, time: .omitted)]
        if !day.events.isEmpty { parts.append(String(localized: "\(day.events.count) events")) }
        if !day.tasks.isEmpty { parts.append(String(localized: "\(day.tasks.count) tasks")) }
        if day.note != nil { parts.append(String(localized: "has a note")) }
        return parts.joined(separator: ", ")
    }
}

/// The rows of the selected day on a phone: its date and note, its events and tasks as rows a finger can hit, and the
/// button that starts an event on it.
private struct CalendarAgenda: View {
    var state: AppState
    var models: ShellModels
    var day: CalendarDay
    var canCreate: Bool
    /// Starts an all-day draft on the day with the given key.
    var newEvent: (String) -> Void
    /// Opens the editor sheet on a draft.
    var edit: (EventDraft) -> Void

    var body: some View {
        let all = day.entries
        VStack(alignment: .leading, spacing: 4) {
            CalendarDayHeader(state: state, models: models, day: day, hovered: true, showsDate: true)
            if all.isEmpty {
                Text("Nothing on this day.")
                    .foregroundStyle(.secondary)
                    .frame(minHeight: PlatformMetrics.touchTarget)
            }
            ForEach(all) { entry in
                CalendarEntryRow(state: state, models: models, entry: entry, day: day, edit: edit)
            }
            if canCreate {
                Button { newEvent(day.dateKey) } label: { Label("New Event", systemImage: "plus").touchTarget() }
                    .accessibilityIdentifier("calendar.newEvent")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("calendar.agenda")
    }
}
#endif

/// The top row of a cell: the day number, which opens the day's note, and the note's icon or the `+` that creates it.
private struct CalendarDayHeader: View {
    var state: AppState
    var models: ShellModels
    var day: CalendarDay
    var hovered: Bool
    var showsDate = false

    var body: some View {
        HStack(spacing: 4) {
            Button(action: open) {
                if showsDate {
                    Text(day.date.formatted(date: .complete, time: .omitted))
                        .font(PlatformMetrics.isTouch ? .headline : .system(size: 13, weight: .semibold))
                        .touchTarget()
                } else {
                    Text(String(Int(day.dateKey.suffix(2)) ?? 0))
                        .font(.system(size: 12, weight: day.isToday ? .semibold : .regular))
                        .foregroundStyle(numberStyle)
                        .frame(minWidth: 22, minHeight: 22)
                        .background(day.isToday ? Color.accentColor : .clear, in: Circle())
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel(day.date.formatted(date: .complete, time: .omitted))
            .accessibilityIdentifier("calendar.open.\(day.dateKey)")
            Spacer(minLength: 0)
            Button(action: open) {
                if let note = day.note {
                    PageNodeIcon(node: note, width: 18)
                        .touchTarget()
                } else {
                    Image(systemName: "plus")
                        .foregroundStyle(.secondary)
                        .frame(width: 18, height: 18)
                        // under the pointer only, but still there for the accessibility tree
                        .opacity(hovered ? 1 : 0)
                        .touchTarget()
                }
            }
            .buttonStyle(.plain)
            .help(day.note == nil ? "Create the note of this day" : "Open the note of this day")
            .accessibilityLabel(day.note == nil ? "Create note" : "Open note")
            .accessibilityIdentifier("calendar.note.\(day.dateKey)")
        }
    }

    private var numberStyle: AnyShapeStyle {
        if day.isToday { return AnyShapeStyle(Color.white) }
        return day.inMonth ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary)
    }

    /// A day with a note opens it; one without creates it. ⌘ opens a new tab (`Tabs.open`).
    private func open() {
        if let note = day.note {
            state.tabs.open(note.id)
        } else {
            Task { await models.calendar.openDay(day.dateKey) }
        }
    }
}

private struct CalendarEntryRow: View {
    var state: AppState
    var models: ShellModels
    var entry: CalendarEntry
    var day: CalendarDay
    /// Opens the editor sheet of the Calendar route on a draft.
    var edit: (EventDraft) -> Void
    /// Whether a timed event shows its start before the title; the cells of a narrow window leave it out.
    var showsStart = true
    /// The agenda's rows are a text line; a day's cell keeps them small.
    var large = false

    @State private var showDetails = false

    var body: some View {
        switch entry {
        case .event(let event): eventRow(event)
        case .task(let task): taskRow(task)
        }
    }

    private func eventRow(_ event: CalendarEvent) -> some View {
        let color = Color(hex: state.calendars.colorHex(of: event.calendarID) ?? 0x808080)
        // the start belongs to the event's first day; the days after it are a continuation
        let startsHere = !event.isAllDay && event.start >= day.date
        // a row is one line: the dot and the title, which truncates; the start only where the cell has room for it
        let showsTime = startsHere && showsStart
        return Button { showDetails = true } label: {
            HStack(spacing: 4) {
                Circle().fill(color).frame(width: PlatformMetrics.isTouch ? 8 : 6, height: PlatformMetrics.isTouch ? 8 : 6)
                if showsTime {
                    Text(event.start.formatted(date: .omitted, time: .shortened))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .fixedSize()
                }
                Text(event.title.isEmpty ? String(localized: "Untitled event") : event.title)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 0)
            }
            .font(PlatformMetrics.isTouch ? .body : .system(size: large ? 13 : 11))
            .padding(.horizontal, PlatformMetrics.isTouch ? 8 : 4)
            .frame(minHeight: PlatformMetrics.isTouch ? PlatformMetrics.touchTarget : large ? 24 : 18)
            .background(event.isAllDay ? color.opacity(0.16) : .clear, in: RoundedRectangle(cornerRadius: 4))
            .contentShape(Rectangle())
            .accessibilityElement(children: .combine)
        }
        .buttonStyle(.plain)
        .help(startsHere ? event.start.formatted(date: .omitted, time: .shortened) + "  " + event.title : event.title)
        .accessibilityIdentifier("calendar.event.\(event.id)")
        .popover(isPresented: $showDetails, arrowEdge: .bottom) {
            EventDetailsView(calendars: state.calendars, event: event, calendar: models.calendar.calendar) {
                showDetails = false
                edit(EventDraft(editing: event))
            }
        }
    }

    private func taskRow(_ task: TaskItem) -> some View {
        Button { state.tabs.open(task.pageID) } label: {
            HStack(spacing: 4) {
                Image(systemName: task.checked ? "checkmark.square" : "square")
                    .foregroundStyle(.secondary)
                Text(task.text.isEmpty ? String(localized: "Untitled task") : task.text)
                    .strikethrough(task.checked)
                    .foregroundStyle(task.checked ? .secondary : .primary)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .font(PlatformMetrics.isTouch ? .body : .system(size: large ? 13 : 11))
            .padding(.horizontal, PlatformMetrics.isTouch ? 8 : 4)
            .frame(minHeight: PlatformMetrics.isTouch ? PlatformMetrics.touchTarget : large ? 24 : 18)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(task.pageTitle)
        .accessibilityIdentifier("calendar.task.\(task.pageID).\(task.index)")
    }
}

/// What the sheet of the route shows: one draft per opening, so the sheet starts fresh each time.
private struct EventEditorRequest: Identifiable {
    let id = UUID()
    var draft: EventDraft
}

/// The popover of an event: its time, calendar, location and notes, and Edit when its calendar accepts changes. There is
/// no delete.
private struct EventDetailsView: View {
    var calendars: CalendarsModel
    var event: CalendarEvent
    var calendar: Calendar
    var onEdit: () -> Void

    var body: some View {
        let info = calendars.calendars.first { $0.id == event.calendarID }
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Circle()
                    .fill(Color(hex: info?.colorHex ?? 0x808080))
                    .frame(width: 8, height: 8)
                Text(event.title.isEmpty ? String(localized: "Untitled event") : event.title)
                    .font(.headline)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text(whenText)
                .foregroundStyle(.secondary)
            if let info {
                Text(info.title)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            if let location = event.location, !location.isEmpty {
                Label(location, systemImage: "mappin.and.ellipse")
            }
            if let notes = event.notes, !notes.isEmpty {
                Text(notes)
                    .lineLimit(8)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if event.isEditable {
                Button(action: onEdit) { Text("Edit").touchTarget() }
                    .accessibilityIdentifier("calendar.event.edit.\(event.id)")
            } else {
                Text("This calendar is read-only.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .font(PlatformMetrics.isTouch ? .body : .system(size: 12))
        .padding(14)
        #if os(macOS)
        .frame(width: 280, alignment: .leading)
        #else
        // a phone shows the details in a sheet of the screen's width
        .frame(maxWidth: .infinity, alignment: .leading)
        .presentationDetents([.medium])
        #endif
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("calendar.eventDetails")
    }

    /// "Fri, Nov 14, 2026 · All day", "Nov 14 – Nov 16 · All day", "Fri, Nov 14, 2026 · 3:00 PM – 4:00 PM", or both
    /// ends in full for a timed event over midnight.
    private var whenText: String {
        if event.isAllDay {
            // an end at midnight does not reach that day (EventKit's ends on the last second)
            var last = event.end
            if event.end > event.start, event.end == calendar.startOfDay(for: event.end) {
                last = event.end.addingTimeInterval(-1)
            }
            if calendar.isDate(event.start, inSameDayAs: last) {
                return event.start.formatted(date: .complete, time: .omitted) + " · " + String(localized: "All day")
            }
            return event.start.formatted(date: .abbreviated, time: .omitted) + " – "
                + last.formatted(date: .abbreviated, time: .omitted) + " · " + String(localized: "All day")
        }
        if calendar.isDate(event.start, inSameDayAs: event.end) {
            return event.start.formatted(date: .complete, time: .omitted) + " · "
                + event.start.formatted(date: .omitted, time: .shortened) + " – "
                + event.end.formatted(date: .omitted, time: .shortened)
        }
        return event.start.formatted(date: .abbreviated, time: .shortened) + " – "
            + event.end.formatted(date: .abbreviated, time: .shortened)
    }
}
