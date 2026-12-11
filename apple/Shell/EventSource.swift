import Foundation
import os

// New in Basa: where calendar events come from. `EventSource` is the seam between the app and EventKit:
// the calendar views and `CalendarsModel` read through it, `EventKitSource` implements it over the Mac's calendars, and
// `StaticEventSource` implements it in memory for tests, previews, `-fake-store YES` and the fixture file named by
// `BASA_EVENTS_FIXTURE`. Only `requestAccess()` may show the system permission prompt; the model calls it from
// `connect()`, which only a button calls, so launching the app (or its unit tests, whose host is the app) never asks.
// Writes: `save(_:)` creates or changes one event, and a source throws `EventSaveError.readOnlyCalendar`
// before changing anything when the calendar does not accept events.

enum CalendarAccess: String, Sendable {
    case notDetermined, granted, denied, restricted, writeOnly
}

struct CalendarAccount: Identifiable, Hashable, Sendable {
    var id: String
    var title: String
}

struct CalendarInfo: Identifiable, Hashable, Sendable {
    var id: String
    var accountID: String
    var title: String
    /// 0xRRGGBB in sRGB.
    var colorHex: UInt32
    var isWritable: Bool
}

struct CalendarEvent: Identifiable, Hashable, Sendable {
    /// Unique per occurrence: `"<eventID>@<start in ms>"`. A recurring event reports one occurrence per day it
    /// falls on, all sharing the `eventID`, so the view identity cannot be the event id alone.
    var id: String
    var eventID: String
    var calendarID: String
    var title: String
    var start: Date
    /// For an all-day event EventKit's end is the last second of the last day, so the event covers that day.
    var end: Date
    var isAllDay: Bool
    var location: String?
    var notes: String?
    var isEditable: Bool
}

extension CalendarEvent {
    static func occurrenceID(eventID: String, start: Date) -> String {
        "\(eventID)@\(Int64((start.timeIntervalSince1970 * 1000).rounded()))"
    }

    /// An event whose `id` follows `occurrenceID`; the memberwise initialiser stays for callers that have an id.
    init(eventID: String, calendarID: String, title: String, start: Date, end: Date, isAllDay: Bool,
         location: String? = nil, notes: String? = nil, isEditable: Bool = false) {
        self.init(id: Self.occurrenceID(eventID: eventID, start: start), eventID: eventID, calendarID: calendarID,
                  title: title, start: start, end: end, isAllDay: isAllDay, location: location, notes: notes,
                  isEditable: isEditable)
    }
}

/// What the editor sends to `EventSource.save`: every field the editor changes, and nothing else. `eventID` is nil for a
/// new event. An all-day draft covers the whole days from the day of `start` through the day of `end`, both inclusive,
/// whatever time of day either carries; a source stores it as midnight to the last second of the last day.
struct EventDraft: Hashable, Sendable {
    var eventID: String?
    var calendarID: String
    var title: String
    var start: Date
    var end: Date
    var isAllDay: Bool
    var location: String?
    var notes: String?
    /// The start the occurrence being edited had before the edit, so a repeating event changes that occurrence and not
    /// its first one. nil for a new event.
    var occurrenceStart: Date? = nil
}

enum EventSaveError: LocalizedError, Equatable {
    /// The calendar, or the calendar the event is on, does not accept changes.
    case readOnlyCalendar
    /// No event has the draft's `eventID` any more.
    case notFound
    /// The draft or the store's state cannot be saved; the text says why.
    case invalid(String)

    var errorDescription: String? {
        switch self {
        case .readOnlyCalendar: return String(localized: "This calendar is read-only.")
        case .notFound: return String(localized: "The event no longer exists.")
        case .invalid(let reason): return reason
        }
    }
}

extension EventDraft {
    /// Why this draft cannot be saved, or nil: the title is not blank and the end is not before the start.
    var validationMessage: String? {
        if title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return String(localized: "Enter a title.") }
        if end < start { return String(localized: "The end is before the start.") }
        return nil
    }

    /// What a source stores: the title trimmed, an empty location or notes as nil, and an all-day draft as whole days.
    func normalized(calendar: Calendar) -> EventDraft {
        var result = self
        result.title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        result.location = Self.nonBlank(location)
        result.notes = Self.nonBlank(notes)
        if isAllDay {
            result.start = calendar.startOfDay(for: start)
            let lastDay = calendar.startOfDay(for: end)
            let nextDay = calendar.date(byAdding: .day, value: 1, to: lastDay) ?? lastDay.addingTimeInterval(86_400)
            result.end = nextDay.addingTimeInterval(-1)
        }
        return result
    }

    private static func nonBlank(_ text: String?) -> String? {
        guard let text, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        return text
    }
}

protocol EventSource: Sendable {
    /// The permission as it stands. Never prompts.
    func access() async -> CalendarAccess
    /// The only call that may show the system prompt.
    func requestAccess() async -> CalendarAccess
    /// Empty unless access is `granted`, as are `calendars()` and `events(...)`.
    func accounts() async -> [CalendarAccount]
    func calendars() async -> [CalendarInfo]
    /// The occurrences overlapping `[start, end)` on the calendars in `calendarIDs`, by start. An empty set is no calendar.
    func events(from start: Date, to end: Date, calendarIDs: Set<String>) async throws -> [CalendarEvent]
    /// Ticks when the store changed outside the app. The subscription starts when this is called, not at the first tick.
    func changes() -> AsyncStream<Void>
    /// The calendar a new event should start on, or nil when none accepts events or access is not `granted`.
    func defaultCalendarID() async -> String?
    /// Creates the event when `draft.eventID` is nil, else changes that event (a repeating one with the span "this
    /// event"). Throws `readOnlyCalendar` before anything changes when the calendar does not accept events. Never prompts.
    func save(_ draft: EventDraft) async throws -> CalendarEvent
}

/// In memory: tests, previews, `-fake-store YES`, and the fixture file. It behaves like the real store in the two ways
/// the model depends on: nothing is readable before access is `granted`, and `requestAccess()` on `notDetermined` is the
/// user pressing Allow (a `denied` or `restricted` source stays so, as the system never asks twice).
final class StaticEventSource: EventSource, @unchecked Sendable {
    private struct State {
        var access: CalendarAccess
        var accounts: [CalendarAccount]
        var calendars: [CalendarInfo]
        var events: [CalendarEvent]
        var subscribers: [UUID: AsyncStream<Void>.Continuation] = [:]
    }

    private let lock = NSLock()
    /// Decides the days of an all-day draft.
    private let calendar: Calendar
    private var state: State

    init(access: CalendarAccess = .notDetermined, accounts: [CalendarAccount] = [], calendars: [CalendarInfo] = [],
         events: [CalendarEvent] = [], calendar: Calendar = .current) {
        self.calendar = calendar
        state = State(access: access, accounts: accounts, calendars: calendars, events: events)
    }

    func access() async -> CalendarAccess { lock.withLock { state.access } }

    func requestAccess() async -> CalendarAccess {
        lock.withLock {
            if state.access == .notDetermined { state.access = .granted }
            return state.access
        }
    }

    func accounts() async -> [CalendarAccount] {
        lock.withLock { state.access == .granted ? state.accounts : [] }
    }

    func calendars() async -> [CalendarInfo] {
        lock.withLock { state.access == .granted ? state.calendars : [] }
    }

    func events(from start: Date, to end: Date, calendarIDs: Set<String>) async throws -> [CalendarEvent] {
        let (granted, all) = lock.withLock { (state.access == .granted, state.events) }
        guard granted else { return [] }
        return all
            .filter { event in
                guard calendarIDs.contains(event.calendarID) else { return false }
                // A zero-length event is a point: it belongs to the range holding it.
                if event.end <= event.start { return event.start >= start && event.start < end }
                return event.start < end && event.end > start
            }
            .sorted { ($0.start, $0.title, $0.id) < ($1.start, $1.title, $1.id) }
    }

    func changes() -> AsyncStream<Void> {
        AsyncStream { continuation in
            let key = UUID()
            lock.withLock { state.subscribers[key] = continuation }
            continuation.onTermination = { [weak self] _ in
                guard let self else { return }
                _ = self.lock.withLock { self.state.subscribers.removeValue(forKey: key) }
            }
        }
    }

    func defaultCalendarID() async -> String? {
        lock.withLock { state.access == .granted ? state.calendars.first(where: \.isWritable)?.id : nil }
    }

    func save(_ draft: EventDraft) async throws -> CalendarEvent {
        if let reason = draft.validationMessage { throw EventSaveError.invalid(reason) }
        let stored = draft.normalized(calendar: calendar)
        let saved: CalendarEvent = try lock.withLock {
            guard state.access == .granted else { throw EventSaveError.invalid(String(localized: "Calendar access is not granted.")) }
            guard let target = state.calendars.first(where: { $0.id == stored.calendarID }) else {
                throw EventSaveError.invalid(String(localized: "The calendar no longer exists."))
            }
            guard target.isWritable else { throw EventSaveError.readOnlyCalendar }
            let eventID: String
            var index: Int?
            if let existingID = stored.eventID {
                // A repeating event is several occurrences of one `eventID`; `occurrenceStart` picks the one edited.
                guard let found = state.events.firstIndex(where: {
                    $0.eventID == existingID && (stored.occurrenceStart == nil || $0.start == stored.occurrenceStart)
                }) else {
                    throw EventSaveError.notFound
                }
                guard state.events[found].isEditable else { throw EventSaveError.readOnlyCalendar }
                eventID = existingID
                index = found
            } else {
                eventID = UUID().uuidString
            }
            let event = CalendarEvent(eventID: eventID, calendarID: stored.calendarID, title: stored.title,
                                      start: stored.start, end: stored.end, isAllDay: stored.isAllDay,
                                      location: stored.location, notes: stored.notes, isEditable: true)
            if let index { state.events[index] = event } else { state.events.append(event) }
            return event
        }
        notifyChange()
        return saved
    }

    /// What the store posts when another app edits a calendar; tests and `save` call it.
    func notifyChange() {
        let subscribers = lock.withLock { Array(state.subscribers.values) }
        for subscriber in subscribers { subscriber.yield() }
    }
}

// MARK: - Fixture file

/// `BASA_EVENTS_FIXTURE=<path>`: a JSON file the in-app checks use instead of the Mac's calendars, because ad-hoc
/// signing makes macOS ask for calendar permission again after every rebuild.
///
///     { "access": "granted", "accounts": [{ "id", "title" }],
///       "calendars": [{ "id", "accountId", "title", "color": "#RRGGBB", "writable": true }],
///       "events": [{ "id", "calendarId", "title", "start", "end", "allDay", "location", "notes" }] }
///
/// Dates are ISO 8601 with an offset. `writable` defaults to false, `allDay` to false; `location` and `notes` are optional.
private struct EventFixture: Decodable {
    struct Account: Decodable { var id: String; var title: String }
    struct Calendar: Decodable {
        var id: String; var accountId: String; var title: String; var color: String; var writable: Bool?
    }
    struct Event: Decodable {
        var id: String; var calendarId: String; var title: String; var start: String; var end: String
        var allDay: Bool?; var location: String?; var notes: String?
    }
    var access: String?
    var accounts: [Account]?
    var calendars: [Calendar]?
    var events: [Event]?
}

private func fixtureError(_ message: String) -> DecodingError {
    DecodingError.dataCorrupted(.init(codingPath: [], debugDescription: message))
}

private func fixtureDate(_ text: String) throws -> Date {
    // `ISO8601DateFormatter` takes fractional seconds only when asked, so a file may use either form.
    let plain = ISO8601DateFormatter()
    plain.formatOptions = [.withInternetDateTime]
    if let date = plain.date(from: text) { return date }
    let fractional = ISO8601DateFormatter()
    fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    if let date = fractional.date(from: text) { return date }
    throw fixtureError("not an ISO 8601 date with an offset: \(text)")
}

private func fixtureColor(_ text: String) throws -> UInt32 {
    guard text.hasPrefix("#"), text.count == 7, let value = UInt32(text.dropFirst(), radix: 16) else {
        throw fixtureError("not a #RRGGBB colour: \(text)")
    }
    return value
}

extension StaticEventSource {
    convenience init(fixture: URL) throws {
        let file = try JSONDecoder().decode(EventFixture.self, from: Data(contentsOf: fixture))
        let access: CalendarAccess
        if let raw = file.access {
            guard let parsed = CalendarAccess(rawValue: raw) else { throw fixtureError("unknown access: \(raw)") }
            access = parsed
        } else {
            access = .granted
        }
        let calendars = try (file.calendars ?? []).map {
            CalendarInfo(id: $0.id, accountID: $0.accountId, title: $0.title, colorHex: try fixtureColor($0.color),
                         isWritable: $0.writable ?? false)
        }
        let writable = Dictionary(uniqueKeysWithValues: calendars.map { ($0.id, $0.isWritable) })
        let events = try (file.events ?? []).map {
            CalendarEvent(eventID: $0.id, calendarID: $0.calendarId, title: $0.title, start: try fixtureDate($0.start),
                          end: try fixtureDate($0.end), isAllDay: $0.allDay ?? false, location: $0.location,
                          notes: $0.notes, isEditable: writable[$0.calendarId] ?? false)
        }
        self.init(access: access, accounts: (file.accounts ?? []).map { CalendarAccount(id: $0.id, title: $0.title) },
                  calendars: calendars, events: events)
    }
}

// MARK: - Choosing the source

enum EventSources {
    private static let log = Logger(subsystem: "dev.basa.mac", category: "calendar")

    /// The source of this launch. The fixture comes first so an in-app check can use it under any other flag.
    /// `-fake-store` and XCTest runs (the unit-test host is the app itself) get an empty source: EventKit there would
    /// show a permission prompt nobody can answer.
    static func live(environment: [String: String] = ProcessInfo.processInfo.environment,
                     launch: ShellLaunch = ShellLaunch()) -> any EventSource {
        if let path = environment["BASA_EVENTS_FIXTURE"], !path.isEmpty {
            do {
                return try StaticEventSource(fixture: URL(fileURLWithPath: (path as NSString).expandingTildeInPath))
            } catch {
                // A fixture that does not load must not fall through to EventKit: the check asked for no real calendars.
                log.error("BASA_EVENTS_FIXTURE \(path, privacy: .public) did not load: \(error.localizedDescription, privacy: .public)")
                return StaticEventSource()
            }
        }
        if launch.fakeStore || environment["XCTestConfigurationFilePath"] != nil {
            return StaticEventSource()
        }
        return EventKitSource()
    }
}
