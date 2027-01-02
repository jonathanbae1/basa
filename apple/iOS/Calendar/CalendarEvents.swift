import EventKit
import Observation
import SwiftUI

/// One occurrence of an event, copied out of EventKit so that no view holds an `EKEvent`.
struct CalendarEvent: Identifiable, Hashable, Sendable {
    let eventID: String
    let calendarID: String
    /// The original date of an occurrence of a repeating event; nil for an event that does not repeat.
    let occurrence: Date?
    let title: String
    let location: String
    let notes: String
    let start: Date
    let end: Date
    let allDay: Bool
    let editable: Bool

    var id: String { "\(calendarID)/\(eventID)@\(start.timeIntervalSince1970)" }
    var name: String { title.isEmpty ? String(localized: "Untitled event") : title }
}

struct CalendarSource: Identifiable, Hashable, Sendable {
    let id: String
    let title: String
    let account: String
    let color: UInt32
    let editable: Bool
}

enum CalendarFailure: String, LocalizedError {
    case denied = "Allow calendar access for Basa in Settings → Privacy & Security → Calendars."
    case restricted = "Calendar access is restricted on this iPhone."
    case writeOnly = "To show events, give Basa full access in Settings → Privacy & Security → Calendars."
    case changed = "The event or calendar changed. Reopen the event."
    case readOnly = "This calendar is read-only."
    case dates = "Choose an end after the start."
    case save = "The event could not be saved. Check the calendar and try again."

    var errorDescription: String? { String(localized: String.LocalizationValue(rawValue)) }
    var inSettings: Bool { self == .denied || self == .writeOnly }
}

/// EventKit work runs here, off the main thread. The data stays in memory and never enters the vault.
private actor EventReader {
    private var store = EKEventStore()

    /// Objects of the store read before access was granted stay empty.
    func renew() { store = EKEventStore() }

    func request() async throws { _ = try await store.requestFullAccessToEvents() }

    func calendars() -> [CalendarSource] {
        store.calendars(for: .event).map { calendar in
            CalendarSource(id: calendar.calendarIdentifier, title: calendar.title, account: calendar.source?.title ?? "",
                           color: Self.rgb(calendar.cgColor), editable: calendar.allowsContentModifications)
        }.sorted {
            ($0.account, $0.title, $0.id) < ($1.account, $1.title, $1.id)
        }
    }

    func preferred() -> String? { store.defaultCalendarForNewEvents?.calendarIdentifier }

    func events(in range: Range<Date>, hidden: Set<String>) -> [CalendarEvent] {
        let visible = store.calendars(for: .event).filter { !hidden.contains($0.calendarIdentifier) }
        // An empty list would ask EventKit for every calendar.
        guard !visible.isEmpty else { return [] }
        let query = store.predicateForEvents(withStart: range.lowerBound, end: range.upperBound, calendars: visible)
        return store.events(matching: query).filter { $0.status != .canceled }.map(Self.copy).sorted {
            ($0.allDay ? 0 : 1, $0.start, $0.title) < ($1.allDay ? 0 : 1, $1.start, $1.title)
        }
    }

    func save(_ original: CalendarEvent?, as draft: EventDraft) throws {
        guard let target = store.calendar(withIdentifier: draft.calendarID) else { throw CalendarFailure.changed }
        guard target.allowsContentModifications else { throw CalendarFailure.readOnly }
        let event = try original.map(existing) ?? EKEvent(eventStore: store)
        event.calendar = target
        event.title = draft.title
        event.isAllDay = draft.allDay
        event.startDate = draft.start
        event.endDate = draft.end
        event.location = draft.location
        event.notes = draft.notes
        do { try store.save(event, span: .thisEvent, commit: true) }
        catch {
            store.reset()
            throw CalendarFailure.save
        }
    }

    /// The displayed occurrence in its calendar, unchanged since it was read: `event(withIdentifier:)` gives the first
    /// occurrence of a series, and an edit of a stale one would land on another event.
    private func existing(_ original: CalendarEvent) throws -> EKEvent {
        guard let source = store.calendar(withIdentifier: original.calendarID) else { throw CalendarFailure.changed }
        guard source.allowsContentModifications else { throw CalendarFailure.readOnly }
        let query = store.predicateForEvents(withStart: original.start.addingTimeInterval(-86_400),
                                             end: original.start.addingTimeInterval(86_400), calendars: [source])
        guard let event = store.events(matching: query).first(where: { $0.status != .canceled && Self.copy($0) == original }) else {
            throw CalendarFailure.changed
        }
        return event
    }

    private static func copy(_ event: EKEvent) -> CalendarEvent {
        CalendarEvent(eventID: event.eventIdentifier ?? event.calendarItemIdentifier,
                      calendarID: event.calendar.calendarIdentifier,
                      occurrence: event.hasRecurrenceRules || event.isDetached ? event.occurrenceDate ?? event.startDate : nil,
                      title: event.title ?? "", location: event.location ?? "", notes: event.notes ?? "",
                      start: event.startDate, end: event.endDate, allDay: event.isAllDay,
                      editable: event.calendar.allowsContentModifications)
    }

    private static func rgb(_ color: CGColor?) -> UInt32 {
        guard let color, let space = CGColorSpace(name: CGColorSpace.sRGB),
              let parts = color.converted(to: space, intent: .defaultIntent, options: nil)?.components, parts.count >= 3 else { return 0x808080 }
        return parts.prefix(3).reduce(0) { $0 << 8 | UInt32((min(1, max(0, $1)) * 255).rounded()) }
    }
}

struct EventDraft: Sendable {
    var calendarID: String
    var title = ""
    var location = ""
    var notes = ""
    var start: Date
    var end: Date
    var allDay = false

    /// Moves the start and keeps the length: in days for an all-day event, since a day is not always 24 hours.
    mutating func move(to date: Date, calendar: Calendar = .current) {
        if allDay {
            let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: start), to: calendar.startOfDay(for: end)).day ?? 0
            end = calendar.date(byAdding: .day, value: max(0, days), to: date) ?? date
        } else {
            end = date.addingTimeInterval(max(0, end.timeIntervalSince(start)))
        }
        start = date
    }
}

/// The connection to the calendars of this iPhone. It is off until the person connects it, and hiding a calendar or
/// disconnecting changes nothing in the Calendar app.
@MainActor @Observable
final class CalendarEvents {
    private static let connectedKey = "calendar.connected"
    private static let hiddenKey = "calendar.hidden"

    private(set) var connected = UserDefaults.standard.bool(forKey: connectedKey)
    private(set) var hidden = Set(UserDefaults.standard.stringArray(forKey: hiddenKey) ?? [])
    private(set) var calendars: [CalendarSource] = []
    private(set) var preferredCalendar: String?
    private(set) var failure: CalendarFailure?
    private(set) var connecting = false
    /// Rises when events may differ from what was read: views read again.
    private(set) var generation = 0
    @ObservationIgnored private let reader = EventReader()

    init() {
        // A calendar edited elsewhere, and an access changed in the system's Settings while Basa was away.
        for name in [Notification.Name.EKEventStoreChanged, UIApplication.willEnterForegroundNotification] {
            _ = NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { if self?.connected == true { self?.generation += 1 } }
            }
        }
    }

    /// Only this asks for access: reading never brings up the system's question.
    func connect() async {
        guard !connecting else { return }
        connecting = true
        defer { connecting = false }
        let status = EKEventStore.authorizationStatus(for: .event)
        if status == .notDetermined || status == .writeOnly {
            // The answer is the status below; a refusal is not an error of ours.
            try? await reader.request()
            await reader.renew()
        }
        failure = Self.access()
        guard failure == nil else { return }
        connected = true
        UserDefaults.standard.set(true, forKey: Self.connectedKey)
        await loadCalendars()
        generation += 1
    }

    func disconnect() {
        connected = false
        calendars = []
        failure = nil
        UserDefaults.standard.set(false, forKey: Self.connectedKey)
        generation += 1
    }

    func setHidden(_ id: String, _ hide: Bool) {
        if hide { hidden.insert(id) } else { hidden.remove(id) }
        UserDefaults.standard.set(hidden.sorted(), forKey: Self.hiddenKey)
        generation += 1
    }

    func events(in range: Range<Date>) async -> [CalendarEvent] {
        guard connected else { return [] }
        failure = Self.access()
        guard failure == nil else { return [] }
        await loadCalendars()
        return await reader.events(in: range, hidden: hidden)
    }

    func save(_ original: CalendarEvent?, as draft: EventDraft) async throws {
        if let failure = Self.access() { throw failure }
        guard draft.end > draft.start || (draft.allDay && draft.end == draft.start) else { throw CalendarFailure.dates }
        try await reader.save(original, as: draft)
        generation += 1
    }

    func color(of id: String) -> Color {
        Color(uiColor: UIColor(rgb: calendars.first { $0.id == id }?.color ?? 0x808080))
    }

    private func loadCalendars() async {
        calendars = await reader.calendars()
        preferredCalendar = await reader.preferred()
    }

    private static func access() -> CalendarFailure? {
        switch EKEventStore.authorizationStatus(for: .event) {
        case .fullAccess: nil
        case .writeOnly: .writeOnly
        case .restricted: .restricted
        default: .denied
        }
    }
}
