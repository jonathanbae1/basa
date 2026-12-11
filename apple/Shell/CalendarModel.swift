import Foundation
import Observation

// New in Basa: the model behind the Calendar route and the daily note bar. A
// month is 42 day cells and a week 7, each holding the day's daily note, the tasks dated that day (`TaskItem.due`) and the
// events of the visible calendars that touch it. Notes come from the sidebar's tree and the tasks from the Tasks model,
// so the grid follows both without a read of its own; only the events are read here, for the visible range.
//
// A daily note is a child of a journal page whose file is named by a real date (FORMAT DAY-2, DAY-3). `DailyNotes` is the
// one place that says so; Home's "On this day", the window's daily note bar and this grid all ask it.

enum DailyNotes {
    /// `YYYY-MM-DD` when the node is a daily note: a child of a journal whose file name base is a real date (DAY-2, DAY-3).
    /// `2026-02-31.md` is not one, and neither is a dated file outside a journal.
    static func dateKey(of node: PageNode, in tree: PageTree) -> String? {
        guard let parent = node.parentID, tree.node(parent)?.kind == .journal else { return nil }
        let name = (node.path as NSString).lastPathComponent
        guard name.hasSuffix(".md") else { return nil }
        let key = String(name.dropLast(3))
        return LocalDateKey.isValid(key) ? key : nil
    }

    static func dateKey(of id: PageID, in tree: PageTree) -> String? {
        tree.node(id).flatMap { dateKey(of: $0, in: tree) }
    }

    /// The daily notes by date. Two notes of one date: the first the tree lists wins (KEY-8).
    static func byDate(in tree: PageTree) -> [String: PageNode] {
        var notes: [String: PageNode] = [:]
        for node in tree.nodes {
            if let key = dateKey(of: node, in: tree), notes[key] == nil { notes[key] = node }
        }
        return notes
    }

    /// The notes written before and after `dateKey`, nearest first. The bar's arrows use them so that stepping never
    /// creates a note for a day nobody wrote (DAY-5 writes the file on creation). Keys compare as text because they are
    /// zero-padded.
    static func neighbours(of dateKey: String, in notes: [String: PageNode]) -> (previous: PageNode?, next: PageNode?) {
        var previous: (key: String, node: PageNode)?
        var next: (key: String, node: PageNode)?
        for (key, node) in notes {
            if key < dateKey, previous.map({ key > $0.key }) ?? true { previous = (key, node) }
            if key > dateKey, next.map({ key < $0.key }) ?? true { next = (key, node) }
        }
        return (previous?.node, next?.node)
    }

    /// The start of the day a key names, in `calendar`; `nil` for a key that is not a real date.
    static func date(of dateKey: String, calendar: Calendar = .current) -> Date? {
        guard LocalDateKey.isValid(dateKey) else { return nil }
        let parts = dateKey.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2])).map(calendar.startOfDay(for:))
    }
}

/// What the Calendar shows of a range. The Mac offers all three; the iPhone's picker has Month and Week and lists the
/// tapped day under its grid.
enum CalendarMode: String, CaseIterable, Sendable {
    case month, week
    /// The days of the shown month that hold a note, an event or a task, as a list. It reads, steps and titles like a month.
    case agenda
}

/// One cell of the grid.
struct CalendarDay: Identifiable, Hashable, Sendable {
    var dateKey: String
    /// The start of the day.
    var date: Date
    /// In the month view: the day belongs to the shown month. Every day of a week is in.
    var inMonth: Bool
    var isToday: Bool
    var note: PageNode?
    var tasks: [TaskItem]
    /// All-day events first, then by start; a multi-day event is on each of its days.
    var events: [CalendarEvent]

    var id: String { dateKey }
}

@MainActor @Observable
final class CalendarModel {
    static let modeKey = "basa.calendar.mode"

    @ObservationIgnored private let store: any VaultStore
    @ObservationIgnored private let tabs: Tabs
    @ObservationIgnored private let sidebar: SidebarModel
    @ObservationIgnored private let tasks: TasksModel
    @ObservationIgnored private let calendars: CalendarsModel
    @ObservationIgnored private let now: () -> Date
    @ObservationIgnored private let defaults: UserDefaults
    /// The events of the shown range were read once, so a screen that shows the grid has something to draw.
    private(set) var isLoaded = false
    @ObservationIgnored private var loadGeneration = 0
    /// The calendar the grid is built in: its first weekday, its time zone.
    let calendar: Calendar

    /// Month or week, kept app-wide. Changing it keeps the shown day, and the current month shows the current week.
    var mode: CalendarMode {
        didSet {
            guard mode != oldValue else { return }
            defaults.set(mode.rawValue, forKey: Self.modeKey)
            if calendar.isDate(anchor, equalTo: now(), toGranularity: .month) { anchor = now() }
        }
    }

    /// A day inside the shown month or week.
    private(set) var anchor: Date
    /// The events of the shown range, from the visible calendars.
    private(set) var rangeEvents: [CalendarEvent] = []
    private var openError: String?
    private(set) var eventsError: String?

    /// The reason the last day could not be opened, or the events could not be read.
    var errorMessage: String? { openError ?? eventsError }

    init(
        store: any VaultStore, tabs: Tabs, sidebar: SidebarModel, tasks: TasksModel, calendars: CalendarsModel,
        calendar: Calendar = .current, now: @escaping () -> Date = Date.init, defaults: UserDefaults = .standard
    ) {
        self.store = store
        self.tabs = tabs
        self.sidebar = sidebar
        self.tasks = tasks
        self.calendars = calendars
        self.calendar = calendar
        self.now = now
        self.defaults = defaults
        mode = defaults.string(forKey: Self.modeKey).flatMap(CalendarMode.init(rawValue:)) ?? .month
        anchor = now()
    }

    // MARK: Grid

    /// The cells of the shown range: 42 days from the first week of the month, or the 7 days of the week.
    var days: [CalendarDay] {
        let notes = DailyNotes.byDate(in: sidebar.tree)
        let todayKey = LocalDateKey.string(for: now(), calendar: calendar)
        var tasksByDay: [String: [TaskItem]] = [:]
        for task in tasks.items {
            if let due = task.due { tasksByDay[due, default: []].append(task) }
        }
        return Self.gridDates(around: anchor, mode: mode, calendar: calendar).map { date in
            let key = LocalDateKey.string(for: date, calendar: calendar)
            return CalendarDay(
                dateKey: key, date: date,
                inMonth: mode == .week || calendar.isDate(date, equalTo: anchor, toGranularity: .month),
                isToday: key == todayKey, note: notes[key], tasks: tasksByDay[key] ?? [],
                events: Self.events(of: rangeEvents, on: date, calendar: calendar)
            )
        }
    }

    /// "November 2026", or "Nov 9 – 15, 2026" for a week (two months and two years write both ends).
    var title: String {
        let dates = Self.gridDates(around: anchor, mode: mode, calendar: calendar)
        let locale = calendar.locale ?? .current
        switch mode {
        case .month, .agenda:
            let formatter = DateFormatter()
            formatter.locale = locale
            formatter.calendar = calendar
            formatter.timeZone = calendar.timeZone
            formatter.setLocalizedDateFormatFromTemplate("yMMMM")
            return formatter.string(from: anchor)
        case .week:
            guard let first = dates.first, let last = dates.last else { return "" }
            let formatter = DateIntervalFormatter()
            formatter.locale = locale
            formatter.calendar = calendar
            formatter.timeZone = calendar.timeZone
            formatter.dateTemplate = "yMMMd"
            return formatter.string(from: first, to: last)
        }
    }

    /// The start of every day of the shown range. A month starts on the first weekday of `calendar` on or before the 1st
    /// and always has six weeks, so the grid does not change height. Days are built with `Calendar.date(byAdding:)` and
    /// snapped to the start of the day, so a day of 23 or 25 hours, or one whose midnight does not exist, stays one cell.
    static func gridDates(around anchor: Date, mode: CalendarMode, calendar: Calendar) -> [Date] {
        let first: Date
        let count: Int
        switch mode {
        case .month, .agenda:
            first = calendar.dateInterval(of: .month, for: anchor)?.start ?? calendar.startOfDay(for: anchor)
            count = 42
        case .week:
            first = calendar.startOfDay(for: anchor)
            count = 7
        }
        let back = (calendar.component(.weekday, from: first) - calendar.firstWeekday + 7) % 7
        let start = calendar.date(byAdding: .day, value: -back, to: first).map(calendar.startOfDay(for:)) ?? first
        return (0 ..< count).compactMap { offset in
            calendar.date(byAdding: .day, value: offset, to: start).map(calendar.startOfDay(for:))
        }
    }

    /// The events that touch the day of `date`, all-day ones first. An event ending exactly at the day's start does not
    /// touch it (an all-day event may end at midnight, EventKit's ends on the last second); an event of no length does.
    static func events(of events: [CalendarEvent], on date: Date, calendar: Calendar) -> [CalendarEvent] {
        let start = calendar.startOfDay(for: date)
        guard let end = calendar.date(byAdding: .day, value: 1, to: start) else { return [] }
        return events
            .filter { event in
                guard event.start < end else { return false }
                return event.end > start || (event.end == event.start && event.start >= start)
            }
            .sorted { a, b in
                if a.isAllDay != b.isAllDay { return a.isAllDay }
                if a.start != b.start { return a.start < b.start }
                return a.title < b.title
            }
    }

    // MARK: Actions

    /// Reads the events of the shown range. A read that lands after a newer one began is dropped.
    func reload() async {
        let dates = Self.gridDates(around: anchor, mode: mode, calendar: calendar)
        guard let first = dates.first, let last = dates.last, let end = calendar.date(byAdding: .day, value: 1, to: last) else {
            return
        }
        loadGeneration += 1
        let generation = loadGeneration
        do {
            let read = try await calendars.events(from: first, to: end)
            guard generation == loadGeneration else { return }
            rangeEvents = read
            eventsError = nil
        } catch {
            guard generation == loadGeneration else { return }
            rangeEvents = []
            eventsError = error.localizedDescription
        }
        isLoaded = true
    }

    /// A month (or the agenda of one) or a week, depending on `mode`.
    func step(_ delta: Int) async {
        let unit: Calendar.Component = mode == .week ? .weekOfYear : .month
        if let moved = calendar.date(byAdding: unit, value: delta, to: anchor) { anchor = moved }
        await reload()
    }

    func showToday() async {
        anchor = now()
        await reload()
    }

    /// Shows the daily note of `dateKey` in the selected tab (a new tab while ⌘ is held, `Tabs.open`). A day with a note
    /// in the tree is opened as it is; any other goes through `today(localDate:)`, which creates the file. A key that is
    /// not a real date, or a vault that refuses the write, sets `errorMessage` and opens nothing.
    func openDay(_ dateKey: String) async {
        guard LocalDateKey.isValid(dateKey) else {
            openError = String(localized: "Invalid date: \(dateKey)")
            return
        }
        if let note = DailyNotes.byDate(in: sidebar.tree)[dateKey] {
            openError = nil
            tabs.open(note.id)
            return
        }
        do {
            let note = try await store.today(localDate: dateKey)
            openError = nil
            tabs.open(note.pageID)
        } catch {
            openError = error.localizedDescription
        }
    }
}
