import Foundation
import Observation

// New in Basa: the calendars of the Mac as the views see them, app-wide (a calendar belongs to the Mac,
// not to a vault). The model holds the permission, the accounts and calendars, which calendars the user hid, and the
// events of today and tomorrow that Home lists. The Calendar route, Home and Settings read it; a view that shows events
// reloads when `revision` changes, which happens on a permission change, a visibility change and a change of the store
// outside the app. Hidden calendars are never asked of the source, so their events never reach a view.
//
// `refresh()` only reads. The system prompt appears in `connect()`, which only a button calls: a launch, a tab restore
// and the unit tests (whose host is the app) never ask.

@MainActor @Observable
final class CalendarsModel {
    /// The hidden calendar ids in app-wide `UserDefaults`. An id of a calendar that was deleted stays and is harmless.
    static let hiddenKey = "basa.calendar.hidden"

    @ObservationIgnored private let source: any EventSource
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var refreshGeneration = 0
    @ObservationIgnored private var upcomingGeneration = 0
    @ObservationIgnored private var changeListener: ChangeListener?

    /// `notDetermined` until the first `refresh()`: nothing is read before the permission is known.
    private(set) var access: CalendarAccess = .notDetermined
    private(set) var accounts: [CalendarAccount] = []
    private(set) var calendars: [CalendarInfo] = []
    private(set) var hiddenIDs: Set<String>
    /// Events overlapping today and tomorrow on the visible calendars, by day, then all-day first, then start.
    private(set) var upcoming: [CalendarEvent] = []
    /// +1 on a permission change, a visibility change, a store change and a saved event.
    private(set) var revision = 0
    private(set) var errorMessage: String?

    init(source: any EventSource, defaults: UserDefaults = .standard) {
        self.source = source
        self.defaults = defaults
        hiddenIDs = Set(defaults.stringArray(forKey: Self.hiddenKey) ?? [])
        // The stream is requested here, not inside the task, so a change posted right after `init` is not missed.
        let changes = source.changes()
        changeListener = ChangeListener(task: Task { [weak self] in
            for await _ in changes {
                guard let self else { return }
                await self.storeChanged()
            }
        })
    }

    /// Reads the permission, the accounts and the calendars. Never prompts.
    func refresh() async {
        refreshGeneration += 1
        let generation = refreshGeneration
        let newAccess = await source.access()
        let newAccounts = await source.accounts()
        let newCalendars = await source.calendars()
        // A later refresh already holds a newer answer.
        guard generation == refreshGeneration else { return }
        if newAccess != access { revision += 1 }
        access = newAccess
        accounts = newAccounts
        calendars = newCalendars
    }

    /// Asks the system for access, then reads again. Only a button calls this.
    func connect() async {
        _ = await source.requestAccess()
        await refresh()
    }

    func setVisible(_ calendarID: String, _ visible: Bool) {
        let changed = visible ? hiddenIDs.remove(calendarID) != nil : hiddenIDs.insert(calendarID).inserted
        guard changed else { return }
        defaults.set(hiddenIDs.sorted(), forKey: Self.hiddenKey)
        // A calendar that just became hidden leaves the list now; one that became visible comes with the next reload.
        upcoming.removeAll { hiddenIDs.contains($0.calendarID) }
        revision += 1
    }

    func calendars(of accountID: String) -> [CalendarInfo] {
        calendars.filter { $0.accountID == accountID }
    }

    func colorHex(of calendarID: String) -> UInt32? {
        calendars.first { $0.id == calendarID }?.colorHex
    }

    /// The calendars a new or edited event can be put on: visible and accepting changes.
    var writableCalendars: [CalendarInfo] {
        calendars.filter { $0.isWritable && !hiddenIDs.contains($0.id) }
    }

    /// The source's default for new events when it is among `writableCalendars`, else the first of them.
    func defaultCalendarID() async -> String? {
        let preferred = await source.defaultCalendarID()
        if let preferred, writableCalendars.contains(where: { $0.id == preferred }) { return preferred }
        return writableCalendars.first?.id
    }

    /// nil when `draft` can be saved: the title is not blank and the end is not before the start.
    static func validate(_ draft: EventDraft) -> String? {
        draft.validationMessage
    }

    /// Creates the event (`draft.eventID == nil`) or changes it, then tells the views to reload. A refusal by the source
    /// throws and changes nothing here.
    func save(_ draft: EventDraft) async throws {
        if let reason = Self.validate(draft) { throw EventSaveError.invalid(reason) }
        _ = try await source.save(draft)
        revision += 1
        await reloadUpcoming()
    }

    /// The occurrences overlapping `[start, end)` on the visible calendars; empty unless access is `granted`.
    func events(from start: Date, to end: Date) async throws -> [CalendarEvent] {
        guard access == .granted else { return [] }
        let visible = Set(calendars.map(\.id)).subtracting(hiddenIDs)
        let found = try await source.events(from: start, to: end, calendarIDs: visible)
        // The source filters by calendar, but this model is what promises that a hidden calendar never leaks.
        return found.filter { !hiddenIDs.contains($0.calendarID) }
    }

    /// Fills `upcoming` with the events overlapping `[start of today, start of the day after tomorrow)`, so an event that
    /// began yesterday and still runs is listed.
    func reloadUpcoming(now: Date = Date(), calendar: Calendar = .current) async {
        upcomingGeneration += 1
        let generation = upcomingGeneration
        let windowStart = calendar.startOfDay(for: now)
        guard let windowEnd = calendar.date(byAdding: .day, value: 2, to: windowStart) else { return }
        do {
            let found = try await events(from: windowStart, to: windowEnd)
            guard generation == upcomingGeneration else { return }
            upcoming = found.sorted { lhs, rhs in
                // An event that began before today is listed on today.
                let lhsDay = calendar.startOfDay(for: max(lhs.start, windowStart))
                let rhsDay = calendar.startOfDay(for: max(rhs.start, windowStart))
                if lhsDay != rhsDay { return lhsDay < rhsDay }
                if lhs.isAllDay != rhs.isAllDay { return lhs.isAllDay }
                return (lhs.start, lhs.title, lhs.id) < (rhs.start, rhs.title, rhs.id)
            }
            errorMessage = nil
        } catch {
            guard generation == upcomingGeneration else { return }
            upcoming = []
            errorMessage = error.localizedDescription
        }
    }

    private func storeChanged() async {
        // The calendar list may have changed with the events, so it is read before views are told to reload.
        await refresh()
        revision += 1
    }
}

/// Cancels the task that listens to the source when the model goes away. The task ends on cancellation, which also
/// ends the stream and lets the source drop its subscription.
private final class ChangeListener {
    private let task: Task<Void, Never>
    init(task: Task<Void, Never>) { self.task = task }
    deinit { task.cancel() }
}
