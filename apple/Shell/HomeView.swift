import SwiftUI

// Home: a greeting and the date on one line (the shared `ScreenHeader`), four summary tiles, the agenda, the pages to jump
// back to, and the daily notes from this day in earlier years. Calendar access is refreshed without requesting permission.
//
// - Tiles: Today's note (opens it, or creates it), the next event, the tasks (open, and how many are due this week), and
//   the latest change an agent made in the Inbox.
// - Agenda: today, tomorrow and the rest of the week, with events and dated tasks together (`HomeAgenda`).
// - Jump back in: the pages opened last with their parents and when they were opened (UI state of this vault, never in a
//   page: `RecentOpenTimes`).
// - On this day: only when an earlier year has a note for today's date.
// The screen shows `ScreenSkeleton` until the tasks and the Inbox are read.
//
// Accessibility identifiers: `home.view`, `home.header`, `home.today`, `home.nextEvent`, `home.tasks`, `home.inbox`,
// `home.agenda.<today|tomorrow|thisWeek>`, `home.agenda.event.<id>`, `home.agenda.task.<id>`, `home.agenda.more`,
// `home.recent.<pageID>`, `home.onThisDay.<pageID>`.

struct HomeView: View {
    var state: AppState
    var models: ShellModels

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The visible calendars' events from the start of today to the end of the sixth day after.
    @State private var weekEvents: [CalendarEvent] = []
    @State private var agendaError: String?

    var body: some View {
        let now = Date()
        let tasks = models.tasks
        let loaded = (tasks.isLoaded || tasks.errorMessage != nil) && models.inbox.isLoaded
        ScreenPage(
            title: HomeView.greeting(at: now), systemImage: Route.home.systemImage,
            detail: now.formatted(date: .complete, time: .omitted), identifier: "home", isLoaded: loaded
        ) {
        } content: {
            tiles(now: now)
            agenda(now: now)
            jumpBackIn(now: now)
            onThisDay(now: now)
        }
        // a task just checked leaves the list after its check animation; only that change moves
        .animation(reduceMotion ? nil : TaskMotion.collapse, value: tasks.settling)
        .task { if !tasks.isLoaded { await tasks.reload() } }
        .task(id: state.calendars.revision) {
            await state.calendars.refresh()
            await loadAgenda()
        }
    }

    // MARK: Tiles

    private var columns: [GridItem] { [GridItem(.adaptive(minimum: PlatformMetrics.isTouch ? 150 : 170, maximum: 260), spacing: 12)] }

    private func tiles(now: Date) -> some View {
        let tasks = models.tasks
        let inbox = models.inbox
        let due = tasks.dueCounts(now: now)
        let noteExists = DailyNotes.byDate(in: models.sidebar.tree)[LocalDateKey.string(for: now)] != nil
        let next = HomeAgenda.nextEvent(in: weekEvents, now: now)
        let latest = inbox.changes.first
        return LazyVGrid(columns: columns, spacing: 12) {
            HomeTile(
                systemImage: "calendar", label: String(localized: "Today's note"), title: noteExists ? String(localized: "Open") : String(localized: "Create"),
                detail: now.formatted(.dateTime.weekday(.abbreviated).month(.abbreviated).day()),
                action: state.openToday
            )
            .accessibilityIdentifier("home.today")
            HomeTile(
                systemImage: Route.calendar.systemImage, label: String(localized: "Next event"),
                title: next?.title ?? String(localized: "Nothing scheduled"),
                detail: next.map { HomeAgenda.when($0, now: now) }
                    ?? (state.calendars.access == .granted ? String(localized: "Next 7 days") : String(localized: "Calendar access is off")),
                action: { state.tabs.open(route: .calendar) }
            )
            .accessibilityIdentifier("home.nextEvent")
            HomeTile(
                systemImage: Route.tasks.systemImage, label: String(localized: "Tasks"), title: String(localized: "\(tasks.openCount) open"),
                detail: due.overdue > 0 ? String(localized: "\(due.thisWeek) due this week · \(due.overdue) overdue") : String(localized: "\(due.thisWeek) due this week"),
                detailTone: due.overdue > 0 ? .orange : nil,
                action: { state.tabs.open(route: .tasks) }
            )
            .accessibilityIdentifier("home.tasks")
            HomeTile(
                systemImage: Route.inbox.systemImage, label: String(localized: "Inbox"),
                title: latest.map { "\(VersionLabels.writer($0.writer)) · \(InboxLabels.kindWord($0.kind))" } ?? String(localized: "No changes"),
                detail: latest.map {
                    ($0.title.isEmpty ? String(localized: "Untitled") : $0.title) + " · " + VersionLabels.relative($0.date, now: now)
                } ?? String(localized: "Last 7 days"),
                badge: inbox.unreadCount > 0,
                action: { state.tabs.open(route: .inbox) }
            )
            .accessibilityIdentifier("home.inbox")
        }
    }

    // MARK: Agenda

    private func loadAgenda() async {
        guard state.calendars.access == .granted else {
            weekEvents = []
            agendaError = nil
            return
        }
        let calendar = Calendar.current
        let start = calendar.startOfDay(for: Date())
        guard let end = calendar.date(byAdding: .day, value: 7, to: start) else { return }
        do {
            weekEvents = try await state.calendars.events(from: start, to: end)
            agendaError = nil
        } catch {
            weekEvents = []
            agendaError = String(localized: "Events could not be read: \(error.localizedDescription)")
        }
    }

    @ViewBuilder private func agenda(now: Date) -> some View {
        let tasks = models.tasks
        let dated = tasks.items.filter { $0.due != nil && (!$0.checked || tasks.settling.contains($0.id)) }
        let sections = HomeAgenda.sections(events: weekEvents, tasks: dated, now: now)
        if !sections.isEmpty || agendaError != nil {
            section("Agenda") {
                VStack(alignment: .leading, spacing: 14) {
                    ForEach(sections) { agendaSection in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(agendaSection.span.title)
                                .font(PlatformMetrics.isTouch ? .subheadline : .caption)
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 6)
                            ForEach(agendaSection.items.prefix(HomeAgenda.rowLimit)) { item in
                                agendaRow(item, span: agendaSection.span, now: now)
                            }
                            if agendaSection.items.count > HomeAgenda.rowLimit {
                                Button { state.tabs.open(route: .calendar) } label: {
                                    Text("\(agendaSection.items.count - HomeAgenda.rowLimit) more").touchTarget()
                                }
                                .linkButtonStyle()
                                .padding(.horizontal, 6)
                                .accessibilityIdentifier("home.agenda.more")
                            }
                        }
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier("home.agenda.\(agendaSection.span)")
                    }
                    if let agendaError {
                        Text(agendaError).font(.caption).foregroundStyle(.red)
                    }
                    if let message = tasks.errorMessage {
                        Text(message).font(.caption).foregroundStyle(.red)
                    }
                }
            }
        }
    }

    @ViewBuilder private func agendaRow(_ item: HomeAgenda.Item, span: HomeAgenda.Span, now: Date) -> some View {
        let touch = PlatformMetrics.isTouch
        switch item.kind {
        case .event(let event):
            Button { state.tabs.open(route: .calendar) } label: {
                HStack(spacing: 8) {
                    Text(HomeAgenda.leading(of: item, span: span))
                        .font(touch ? .subheadline : .caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .frame(width: 88, alignment: .leading)
                    Circle()
                        .fill(Color(hex: state.calendars.colorHex(of: event.calendarID) ?? 0x808080))
                        .frame(width: 8, height: 8)
                    Text(event.title).lineLimit(1)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 6)
                .frame(minHeight: touch ? PlatformMetrics.touchTarget : 28)
                .contentShape(Rectangle())
            }
            .hoverRowButton()
            .accessibilityIdentifier("home.agenda.event.\(event.id)")
        case .task(let task):
            let tone = TaskRow.dueColor(overdue: item.isOverdue, today: span == .today && !item.isOverdue, checked: task.checked)
            HStack(spacing: 8) {
                Text(HomeAgenda.leading(of: item, span: span))
                    .font(touch ? .subheadline : .caption)
                    .foregroundStyle(tone)
                    .lineLimit(1)
                    .frame(width: 88, alignment: .leading)
                Button { Task { await models.tasks.toggle(task) } } label: {
                    Image(systemName: task.checked ? "checkmark.square.fill" : "square")
                        .foregroundStyle(task.checked ? Color.accentColor : Color.secondary)
                        .touchTarget()
                }
                .ringButton(cornerRadius: 4)
                .accessibilityLabel(task.checked ? "Mark incomplete" : "Mark complete")
                Button { state.tabs.open(task.pageID) } label: {
                    Text(task.text)
                        .lineLimit(1)
                        .strikethrough(task.checked)
                        .foregroundStyle(task.checked ? Color.secondary : Color.primary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .touchTarget()
                }
                .ringButton(cornerRadius: 4)
                .accessibilityIdentifier("home.agenda.task.\(task.id)")
            }
            .padding(.horizontal, 6)
            .frame(minHeight: touch ? PlatformMetrics.touchTarget : 28)
            .transition(TaskMotion.leaving(reduceMotion: reduceMotion))
        }
    }

    // MARK: Jump back in

    @ViewBuilder private func jumpBackIn(now: Date) -> some View {
        let recents = models.sidebar.recentPages
        if !recents.isEmpty {
            section("Jump back in") {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(recents) { node in
                        Button { state.tabs.open(node.id) } label: {
                            HStack(spacing: 8) {
                                PageNodeIcon(node: node)
                                Text(models.sidebar.displayTitle(of: node).isEmpty ? String(localized: "Untitled") : models.sidebar.displayTitle(of: node))
                                    .lineLimit(1)
                                let path = models.sidebar.parentPath(of: node.id)
                                if !path.isEmpty {
                                    Text(path)
                                        .font(.callout)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                        .truncationMode(.middle)
                                }
                                Spacer(minLength: 8)
                                if let opened = models.sidebar.recentOpened[node.id] {
                                    Text(VersionLabels.relative(opened, now: now))
                                        .font(.callout)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                        .help(VersionLabels.absolute(opened))
                                }
                            }
                            .padding(.horizontal, 6)
                            .frame(height: PlatformMetrics.isTouch ? PlatformMetrics.touchTarget : 32)
                            .contentShape(Rectangle())
                        }
                        .hoverRowButton()
                        .accessibilityIdentifier("home.recent.\(node.id)")
                    }
                }
            }
        }
    }

    // MARK: On this day

    @ViewBuilder private func onThisDay(now: Date) -> some View {
        let earlier = HomeView.onThisDay(in: models.sidebar.tree, on: now)
        if !earlier.isEmpty {
            section("On this day") {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(earlier) { node in
                        Button { state.tabs.open(node.id) } label: {
                            HStack(spacing: 6) {
                                PageNodeIcon(node: node)
                                Text(models.sidebar.displayTitle(of: node))
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, 6)
                            .frame(height: PlatformMetrics.isTouch ? PlatformMetrics.touchTarget : 30)
                            .contentShape(Rectangle())
                        }
                        .hoverRowButton()
                        .accessibilityIdentifier("home.onThisDay.\(node.id)")
                    }
                }
            }
        }
    }

    private func section(_ title: LocalizedStringKey, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(PlatformMetrics.isTouch ? .subheadline.weight(.semibold) : .caption.weight(.semibold))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 6)
            content()
        }
    }

    static func greeting(at date: Date, calendar: Calendar = .current) -> String {
        switch calendar.component(.hour, from: date) {
        case 5..<12: String(localized: "Good morning")
        case 12..<18: String(localized: "Good afternoon")
        default: String(localized: "Good evening")
        }
    }

    /// The daily notes of earlier years with today's month and day, newest first. A daily note is a page under a
    /// journal whose file is named by its date (FORMAT DAY-*), `YYYY-MM-DD.md`.
    static func onThisDay(in tree: PageTree, on date: Date, calendar: Calendar = .current) -> [PageNode] {
        let today = calendar.dateComponents([.year, .month, .day], from: date)
        return tree.nodes.compactMap { node -> (PageNode, Int)? in
            guard let key = DailyNotes.dateKey(of: node, in: tree) else { return nil }
            let parts = key.split(separator: "-").compactMap { Int($0) }
            guard parts.count == 3, let thisYear = today.year, parts[0] < thisYear,
                  parts[1] == today.month, parts[2] == today.day else { return nil }
            let year = parts[0]
            return (node, year)
        }
        .sorted { $0.1 > $1.1 }
        .map(\.0)
    }
}

/// What the agenda lists: the events of the next seven days that have not ended and the open tasks with a due date, in
/// three spans (today, tomorrow, the five days after), each by day. A task due before today is listed under Today as
/// overdue.
enum HomeAgenda {
    /// Rows a span shows before "N more".
    static let rowLimit = 6

    enum Span: Int, CaseIterable, Hashable, Sendable {
        case today, tomorrow, thisWeek

        var title: String {
            switch self {
            case .today: String(localized: "Today")
            case .tomorrow: String(localized: "Tomorrow")
            case .thisWeek: String(localized: "This week")
            }
        }
    }

    struct Item: Identifiable {
        enum Kind {
            case event(CalendarEvent)
            case task(TaskItem)
        }

        var kind: Kind
        /// The start of the day the item is listed on.
        var day: Date
        var isOverdue = false

        var id: String {
            switch kind {
            case .event(let event): "event:" + event.id
            case .task(let task): "task:" + task.id
            }
        }

        /// All-day events, timed events, overdue tasks, then the tasks due that day, inside a day.
        fileprivate var order: (Int, Date, String) {
            switch kind {
            case .event(let event): (event.isAllDay ? 0 : 1, event.start, event.title)
            case .task(let task): (isOverdue ? 2 : 3, day, task.text)
            }
        }
    }

    struct Section: Identifiable {
        var span: Span
        var items: [Item]

        var id: Span { span }
    }

    static func sections(events: [CalendarEvent], tasks: [TaskItem], now: Date, calendar: Calendar = .current) -> [Section] {
        let today = calendar.startOfDay(for: now)
        func offset(of day: Date) -> Int { calendar.dateComponents([.day], from: today, to: day).day ?? 0 }
        func span(forOffset days: Int) -> Span? {
            switch days {
            case ..<0, 0: .today
            case 1: .tomorrow
            case 2..<7: .thisWeek
            default: nil
            }
        }
        var items: [Item] = []
        for event in events where event.end > now {
            // an event that began before today is listed on today
            let day = calendar.startOfDay(for: max(event.start, today))
            if span(forOffset: offset(of: day)) != nil { items.append(Item(kind: .event(event), day: day)) }
        }
        for task in tasks {
            guard let key = task.due, let due = DailyNotes.date(of: key, calendar: calendar) else { continue }
            let days = offset(of: due)
            guard span(forOffset: days) != nil else { continue }
            items.append(Item(kind: .task(task), day: max(due, today), isOverdue: days < 0))
        }
        return Span.allCases.compactMap { span in
            let inSpan = items.filter { self.span(of: $0, today: today, calendar: calendar) == span }
                .sorted { ($0.day, $0.order.0, $0.order.1, $0.order.2) < ($1.day, $1.order.0, $1.order.1, $1.order.2) }
            return inSpan.isEmpty ? nil : Section(span: span, items: inSpan)
        }
    }

    private static func span(of item: Item, today: Date, calendar: Calendar) -> Span {
        switch calendar.dateComponents([.day], from: today, to: item.day).day ?? 0 {
        case ..<1: .today
        case 1: .tomorrow
        default: .thisWeek
        }
    }

    /// The text before an agenda row's marker: the time of an event, "All day", "Overdue", "Due", and for the days after
    /// tomorrow the weekday first.
    static func leading(of item: Item, span: Span, calendar: Calendar = .current) -> String {
        let weekday = span == .thisWeek ? item.day.formatted(.dateTime.weekday(.abbreviated)) + " " : ""
        switch item.kind {
        case .event(let event):
            return weekday + (event.isAllDay ? String(localized: "All day") : event.start.formatted(date: .omitted, time: .shortened))
        case .task:
            return item.isOverdue ? String(localized: "Overdue") : weekday + String(localized: "Due")
        }
    }

    /// The next event: the first timed event that has not ended, else the first all-day event that has not.
    static func nextEvent(in events: [CalendarEvent], now: Date) -> CalendarEvent? {
        let ahead = events.filter { $0.end > now }
        return ahead.filter { !$0.isAllDay }.min { $0.start < $1.start } ?? ahead.min { $0.start < $1.start }
    }

    /// "Today 10:00 AM", "Tomorrow 3:00 PM", "Fri 9:30 AM"; an all-day event has no time.
    static func when(_ event: CalendarEvent, now: Date, calendar: Calendar = .current) -> String {
        let start = max(event.start, now)
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: now), to: calendar.startOfDay(for: start)).day ?? 0
        let day = switch days {
        case ..<1: String(localized: "Today")
        case 1: String(localized: "Tomorrow")
        default: start.formatted(.dateTime.weekday(.abbreviated))
        }
        return event.isAllDay ? day + " · " + String(localized: "All day") : day + " " + event.start.formatted(date: .omitted, time: .shortened)
    }
}

/// One of Home's four tiles: an icon and a label, a line in the tile's own weight, and a line of detail.
private struct HomeTile: View {
    var systemImage: String
    var label: String
    var title: String
    var detail: String
    var detailTone: Color?
    /// A dot beside the label: something unread.
    var badge = false
    var action: () -> Void

    @Environment(\.vaultAccent) private var accent
    @State private var hovered = false

    init(systemImage: String, label: String, title: String, detail: String, detailTone: Color? = nil, badge: Bool = false,
         action: @escaping () -> Void) {
        self.systemImage = systemImage
        self.label = label
        self.title = title
        self.detail = detail
        self.detailTone = detailTone
        self.badge = badge
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    Image(systemName: systemImage)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(accent)
                    Text(label)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(.secondary)
                    if badge {
                        Circle().fill(accent).frame(width: 6, height: 6).accessibilityHidden(true)
                    }
                }
                Text(title)
                    .font(.system(size: 15, weight: .semibold))
                    .lineLimit(1)
                    .truncationMode(.tail)
                Text(detail)
                    .font(.system(size: 12))
                    .foregroundStyle(detailTone ?? Color.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .padding(12)
            .frame(maxWidth: .infinity, minHeight: 84, alignment: .topLeading)
            .background(Color.primary.opacity(hovered ? 0.07 : 0.04), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.primary.opacity(0.08)))
            .contentShape(RoundedRectangle(cornerRadius: 10))
        }
        .ringButton(cornerRadius: CardRadius.card)
        .onHover { hovered = $0 }
        .accessibilityLabel("\(label): \(title), \(detail)")
    }
}
