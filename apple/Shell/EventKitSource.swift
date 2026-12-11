import EventKit
import Foundation
import os

// New in Basa: the Mac's calendars through EventKit. The actor owns one `EKEventStore`, created when the
// first read needs it: `EKEventStore` is not Sendable, and constructing it early costs a connection to the calendar
// daemon that a launch without calendars should not pay. `access()` reads the class-level authorization status, so it
// creates no store and never prompts; `requestAccess()` is the only call that can show the system prompt.
//
// The prompt needs `NSCalendarsFullAccessUsageDescription` in the app's Info.plist (`apple/project.yml`); without the
// key macOS terminates the process at the first request.

actor EventKitSource: EventSource {
    private static let log = Logger(subsystem: "dev.basa.mac", category: "calendar")

    private var cachedStore: EKEventStore?

    private func store() -> EKEventStore {
        if let cachedStore { return cachedStore }
        let created = EKEventStore()
        cachedStore = created
        return created
    }

    func access() async -> CalendarAccess { Self.currentAccess() }

    func requestAccess() async -> CalendarAccess {
        do {
            _ = try await store().requestFullAccessToEvents()
        } catch {
            // The answer is read back from the status below, which is what the model shows.
            Self.log.error("requestFullAccessToEvents failed: \(error.localizedDescription, privacy: .public)")
        }
        return Self.currentAccess()
    }

    func accounts() async -> [CalendarAccount] {
        guard Self.currentAccess() == .granted else { return [] }
        return store().sources
            .filter { !$0.calendars(for: .event).isEmpty }
            .map { CalendarAccount(id: $0.sourceIdentifier, title: $0.title) }
            .sorted { ($0.title, $0.id) < ($1.title, $1.id) }
    }

    func calendars() async -> [CalendarInfo] {
        guard Self.currentAccess() == .granted else { return [] }
        return store().calendars(for: .event)
            .map { calendar in
                CalendarInfo(id: calendar.calendarIdentifier, accountID: calendar.source?.sourceIdentifier ?? "",
                             title: calendar.title, colorHex: Self.hex(of: calendar.cgColor),
                             isWritable: calendar.allowsContentModifications)
            }
            .sorted { ($0.title, $0.id) < ($1.title, $1.id) }
    }

    func events(from start: Date, to end: Date, calendarIDs: Set<String>) async throws -> [CalendarEvent] {
        // `nil` means every calendar to EventKit, so an empty selection must not reach the predicate.
        guard Self.currentAccess() == .granted, !calendarIDs.isEmpty else { return [] }
        let eventStore = store()
        let selected = eventStore.calendars(for: .event).filter { calendarIDs.contains($0.calendarIdentifier) }
        guard !selected.isEmpty else { return [] }
        let predicate = eventStore.predicateForEvents(withStart: start, end: end, calendars: selected)
        return eventStore.events(matching: predicate)
            .map { event in
                // A saved event always has `eventIdentifier`; the item identifier covers the rest.
                let eventID = event.eventIdentifier ?? event.calendarItemIdentifier
                return CalendarEvent(eventID: eventID, calendarID: event.calendar.calendarIdentifier,
                                     title: event.title ?? "", start: event.startDate, end: event.endDate,
                                     isAllDay: event.isAllDay, location: Self.nonEmpty(event.location),
                                     notes: Self.nonEmpty(event.notes),
                                     isEditable: event.calendar.allowsContentModifications)
            }
            .sorted { ($0.start, $0.title, $0.id) < ($1.start, $1.title, $1.id) }
    }

    func defaultCalendarID() async -> String? {
        guard Self.currentAccess() == .granted else { return nil }
        let eventStore = store()
        if let calendar = eventStore.defaultCalendarForNewEvents, calendar.allowsContentModifications {
            return calendar.calendarIdentifier
        }
        return eventStore.calendars(for: .event).first(where: \.allowsContentModifications)?.calendarIdentifier
    }

    /// `save(_:span:commit:)` with `.thisEvent`, on the occurrence `draft.occurrenceStart` names, so a repeating event's
    /// first occurrence is not the one that changes. `requestAccess()` is not called: without full access this throws.
    func save(_ draft: EventDraft) async throws -> CalendarEvent {
        if let reason = draft.validationMessage { throw EventSaveError.invalid(reason) }
        guard Self.currentAccess() == .granted else { throw EventSaveError.invalid(String(localized: "Calendar access is not granted.")) }
        let stored = draft.normalized(calendar: .current)
        let eventStore = store()
        guard let target = eventStore.calendar(withIdentifier: stored.calendarID) else {
            throw EventSaveError.invalid(String(localized: "The calendar no longer exists."))
        }
        guard target.allowsContentModifications else { throw EventSaveError.readOnlyCalendar }
        let event: EKEvent
        if let existingID = stored.eventID {
            guard let existing = Self.existingEvent(id: existingID, occurrenceStart: stored.occurrenceStart, in: eventStore)
            else { throw EventSaveError.notFound }
            guard existing.calendar.allowsContentModifications else { throw EventSaveError.readOnlyCalendar }
            event = existing
        } else {
            event = EKEvent(eventStore: eventStore)
        }
        event.calendar = target
        event.title = stored.title
        event.isAllDay = stored.isAllDay
        event.startDate = stored.start
        event.endDate = stored.end
        event.location = stored.location
        event.notes = stored.notes
        do {
            try eventStore.save(event, span: .thisEvent, commit: true)
        } catch {
            // A failed save leaves the object changed in the store's memory; the next read must not see it.
            eventStore.reset()
            throw error
        }
        let eventID = event.eventIdentifier ?? event.calendarItemIdentifier
        return CalendarEvent(eventID: eventID, calendarID: target.calendarIdentifier, title: stored.title,
                             start: stored.start, end: stored.end, isAllDay: stored.isAllDay,
                             location: stored.location, notes: stored.notes, isEditable: true)
    }

    /// The occurrence of `id` that starts at `occurrenceStart`, found in the day either side of it (`event(withIdentifier:)`
    /// alone returns a repeating event's first occurrence). It falls back to `event(withIdentifier:)` for an event that
    /// does not repeat, and when `occurrenceStart` is nil. A repeating event whose occurrence is not found is nil.
    /// An occurrence moved on its own has `startDate` and `occurrenceDate` apart; the editor sends the start it showed,
    /// so either one matches.
    private static func existingEvent(id: String, occurrenceStart: Date?, in eventStore: EKEventStore) -> EKEvent? {
        guard let occurrenceStart else { return eventStore.event(withIdentifier: id) }
        let day: TimeInterval = 86_400
        let predicate = eventStore.predicateForEvents(withStart: occurrenceStart.addingTimeInterval(-day),
                                                      end: occurrenceStart.addingTimeInterval(day), calendars: nil)
        let found = eventStore.events(matching: predicate).first { event in
            event.eventIdentifier == id
                && (event.startDate == occurrenceStart || (event.occurrenceDate ?? event.startDate) == occurrenceStart)
        }
        if let found { return found }
        guard let single = eventStore.event(withIdentifier: id), !single.hasRecurrenceRules else { return nil }
        return single
    }

    /// Needs no store: `EKEventStoreChanged` is posted per store, and observing every object means a store created
    /// later (after the user allows access) is covered without re-subscribing.
    nonisolated func changes() -> AsyncStream<Void> {
        AsyncStream { continuation in
            let observer = NotificationCenter.default.addObserver(
                forName: .EKEventStoreChanged, object: nil, queue: nil
            ) { _ in _ = continuation.yield() }
            let token = ObserverToken(observer)
            continuation.onTermination = { _ in NotificationCenter.default.removeObserver(token.observer) }
        }
    }

    private static func currentAccess() -> CalendarAccess {
        switch EKEventStore.authorizationStatus(for: .event) {
        case .notDetermined: return .notDetermined
        case .restricted: return .restricted
        case .denied: return .denied
        case .fullAccess: return .granted
        case .writeOnly: return .writeOnly
        default:
            // `.authorized` is the pre-macOS 14 spelling of full access and is never returned on this deployment
            // target; a status added later reads as no access until it is handled here.
            return .denied
        }
    }

    private static func nonEmpty(_ text: String?) -> String? {
        guard let text, !text.isEmpty else { return nil }
        return text
    }

    private static func hex(of color: CGColor?) -> UInt32 {
        let fallback: UInt32 = 0x808080
        guard let color, let space = CGColorSpace(name: CGColorSpace.sRGB),
              let converted = color.converted(to: space, intent: .defaultIntent, options: nil),
              let components = converted.components, components.count >= 3 else { return fallback }
        func byte(_ value: CGFloat) -> UInt32 { UInt32((min(max(value, 0), 1) * 255).rounded()) }
        return byte(components[0]) << 16 | byte(components[1]) << 8 | byte(components[2])
    }
}

/// `NSObjectProtocol` observer tokens are not Sendable, and `onTermination` is a `@Sendable` closure.
private struct ObserverToken: @unchecked Sendable {
    let observer: NSObjectProtocol
    init(_ observer: NSObjectProtocol) { self.observer = observer }
}
