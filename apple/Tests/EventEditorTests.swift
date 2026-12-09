import XCTest
@testable import Basa

/// The event editor's drafts and what saving one does: `EventDraft.new(on:)` covers exactly its day,
/// `EventDraft(editing:)` copies every field, and a draft saved through a `CalendarsModel` over `StaticEventSource` shows
/// on its day of a `CalendarModel`. No EventKit store is created: the unit-test host is the app.
@MainActor
final class EventEditorTests: XCTestCase {
    private func fixedCalendar(zone: String = "UTC") -> Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: zone)!
        calendar.firstWeekday = 1
        calendar.locale = Locale(identifier: "en_US_POSIX")
        return calendar
    }

    private func at(_ iso: String) -> Date {
        ISO8601DateFormatter().date(from: iso)!
    }

    private let writable = CalendarInfo(id: "A", accountID: "acc", title: "Work", colorHex: 0x1E88D8, isWritable: true)

    // MARK: Drafts

    func testANewDraftIsAnEmptyAllDayDraftOfExactlyItsDay() throws {
        let calendar = fixedCalendar()
        let draft = EventDraft.new(on: "2026-11-14", calendarID: "A", calendar: calendar)
        XCTAssertNil(draft.eventID)
        XCTAssertNil(draft.occurrenceStart)
        XCTAssertEqual(draft.calendarID, "A")
        XCTAssertEqual(draft.title, "")
        XCTAssertTrue(draft.isAllDay)
        XCTAssertNil(draft.location)
        XCTAssertNil(draft.notes)
        XCTAssertEqual(draft.start, at("2026-11-14T00:00:00Z"))
        XCTAssertEqual(draft.end, at("2026-11-14T23:59:59Z"))

        // as an event it touches its day and neither neighbour
        let event = CalendarEvent(
            eventID: "e", calendarID: "A", title: "x", start: draft.start, end: draft.end, isAllDay: true
        )
        for (key, expected) in [("2026-11-13", 0), ("2026-11-14", 1), ("2026-11-15", 0)] {
            let date = try XCTUnwrap(DailyNotes.date(of: key, calendar: calendar))
            XCTAssertEqual(CalendarModel.events(of: [event], on: date, calendar: calendar).count, expected, key)
        }
    }

    func testANewDraftOfADayOfTwentyFiveHoursStaysOnThatDay() throws {
        // 2026-11-01 ends daylight saving time in New York: the day has 25 hours
        let calendar = fixedCalendar(zone: "America/New_York")
        let draft = EventDraft.new(on: "2026-11-01", calendarID: "A", calendar: calendar)
        XCTAssertEqual(draft.start, calendar.startOfDay(for: draft.start))
        XCTAssertEqual(LocalDateKey.string(for: draft.start, calendar: calendar), "2026-11-01")
        XCTAssertEqual(LocalDateKey.string(for: draft.end, calendar: calendar), "2026-11-01")
        let nextMidnight = try XCTUnwrap(calendar.date(byAdding: .day, value: 1, to: draft.start))
        XCTAssertEqual(draft.end.addingTimeInterval(1), nextMidnight)
    }

    func testEditingCopiesEveryFieldOfTheEvent() {
        let event = CalendarEvent(
            id: "e1@1", eventID: "e1", calendarID: "A", title: "Dentist", start: at("2026-11-14T15:00:00Z"),
            end: at("2026-11-14T16:30:00Z"), isAllDay: false, location: "Main St 4", notes: "Bring the card",
            isEditable: true
        )
        let draft = EventDraft(editing: event)
        XCTAssertEqual(draft.eventID, "e1", "the event id, not the occurrence id")
        XCTAssertEqual(draft.calendarID, "A")
        XCTAssertEqual(draft.title, "Dentist")
        XCTAssertEqual(draft.start, event.start)
        XCTAssertEqual(draft.end, event.end)
        XCTAssertFalse(draft.isAllDay)
        XCTAssertEqual(draft.location, "Main St 4")
        XCTAssertEqual(draft.notes, "Bring the card")
        XCTAssertEqual(draft.occurrenceStart, event.start, "an occurrence of a repeating event is saved alone")

        let bare = EventDraft(editing: CalendarEvent(
            eventID: "e2", calendarID: "A", title: "", start: at("2026-11-14T00:00:00Z"),
            end: at("2026-11-14T23:59:59Z"), isAllDay: true
        ))
        XCTAssertTrue(bare.isAllDay)
        XCTAssertNil(bare.location)
        XCTAssertNil(bare.notes)
    }

    func testANewDraftCannotBeSavedUntilItHasATitle() {
        var draft = EventDraft.new(on: "2026-11-14", calendarID: "A", calendar: fixedCalendar())
        XCTAssertNotNil(CalendarsModel.validate(draft))
        draft.title = "Dentist"
        XCTAssertNil(CalendarsModel.validate(draft))
    }

    // MARK: Saving

    private struct Rig {
        var source: StaticEventSource
        var calendars: CalendarsModel
        var model: CalendarModel
    }

    /// A Calendar route model over a granted source with one writable calendar, loaded, on 2026-11-14.
    private func makeRig(events: [CalendarEvent] = []) async -> Rig {
        let suite = "EventEditorTests-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        addTeardownBlock { defaults.removePersistentDomain(forName: suite) }
        let calendar = fixedCalendar()
        let source = StaticEventSource(
            access: .granted, accounts: [CalendarAccount(id: "acc", title: "iCloud")], calendars: [writable],
            events: events, calendar: calendar
        )
        let calendars = CalendarsModel(source: source, defaults: defaults)
        let store = FakeVaultStore(pages: [], links: [], tasks: [])
        let tabs = Tabs()
        let sidebar = SidebarModel(store: store, tabs: tabs)
        let tasks = TasksModel(store: store, commands: PageCommands(store: store))
        let now = at("2026-11-14T12:00:00Z")
        let model = CalendarModel(
            store: store, tabs: tabs, sidebar: sidebar, tasks: tasks, calendars: calendars,
            calendar: calendar, now: { now }, defaults: defaults
        )
        await calendars.refresh()
        await model.reload()
        return Rig(source: source, calendars: calendars, model: model)
    }

    private func titles(on key: String, in rig: Rig) -> [String] {
        rig.model.days.first { $0.dateKey == key }?.events.map(\.title) ?? []
    }

    func testASavedNewDraftShowsOnItsDay() async throws {
        let rig = await makeRig()
        XCTAssertEqual(titles(on: "2026-11-14", in: rig), [])
        let before = rig.calendars.revision

        var draft = EventDraft.new(on: "2026-11-14", calendarID: "A", calendar: fixedCalendar())
        draft.title = "Dentist"
        draft.location = "Main St 4"
        try await rig.calendars.save(draft)
        XCTAssertGreaterThan(rig.calendars.revision, before, "the view reloads when the revision changes")
        await rig.model.reload()

        XCTAssertEqual(titles(on: "2026-11-14", in: rig), ["Dentist"])
        XCTAssertEqual(titles(on: "2026-11-13", in: rig), [])
        XCTAssertEqual(titles(on: "2026-11-15", in: rig), [])
        let saved = try XCTUnwrap(rig.model.days.first { $0.dateKey == "2026-11-14" }?.events.first)
        XCTAssertTrue(saved.isAllDay)
        XCTAssertEqual(saved.location, "Main St 4")
        XCTAssertEqual(saved.calendarID, "A")
    }

    func testAnEditedEventKeepsItsIdentityAndMovesToTheNewDay() async throws {
        let rig = await makeRig()
        var draft = EventDraft.new(on: "2026-11-14", calendarID: "A", calendar: fixedCalendar())
        draft.title = "Dentist"
        try await rig.calendars.save(draft)
        await rig.model.reload()
        let created = try XCTUnwrap(rig.model.days.first { $0.dateKey == "2026-11-14" }?.events.first)

        var edit = EventDraft(editing: created)
        edit.title = "Dentist, moved"
        edit.start = at("2026-11-16T00:00:00Z")
        edit.end = at("2026-11-16T23:59:59Z")
        try await rig.calendars.save(edit)
        await rig.model.reload()

        XCTAssertEqual(titles(on: "2026-11-14", in: rig), [])
        XCTAssertEqual(titles(on: "2026-11-16", in: rig), ["Dentist, moved"])
        let moved = try XCTUnwrap(rig.model.days.first { $0.dateKey == "2026-11-16" }?.events.first)
        XCTAssertEqual(moved.eventID, created.eventID, "the same event, not a second one")
    }

    func testASaveThatTheSourceRefusesThrowsAndChangesNothing() async throws {
        let rig = await makeRig()
        var draft = EventDraft.new(on: "2026-11-14", calendarID: "missing", calendar: fixedCalendar())
        draft.title = "Dentist"
        do {
            try await rig.calendars.save(draft)
            XCTFail("a calendar that does not exist cannot take the event")
        } catch {
            XCTAssertFalse(error.localizedDescription.isEmpty, "the sheet shows this text")
        }
        await rig.model.reload()
        XCTAssertEqual(titles(on: "2026-11-14", in: rig), [])
    }
}
