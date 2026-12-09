import XCTest
@testable import Basa

/// The calendars model over `StaticEventSource`. No `EKEventStore` is created here: the unit-test host is
/// the app, and a store would show the calendar permission prompt.
@MainActor
final class CalendarsModelTests: XCTestCase {
    private var utc: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    private func at(_ text: String) -> Date {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        return formatter.date(from: text)!
    }

    /// A suite of its own, so a test never reads or leaves the app's `basa.calendar.hidden`.
    private func suite() -> UserDefaults {
        let name = "basa.tests.calendars.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        addTeardownBlock { defaults.removePersistentDomain(forName: name) }
        return defaults
    }

    private let home = CalendarInfo(id: "home", accountID: "icloud", title: "Home", colorHex: 0xFF0000, isWritable: true)
    private let work = CalendarInfo(id: "work", accountID: "google", title: "Work", colorHex: 0x0000FF, isWritable: false)
    private let accounts = [CalendarAccount(id: "icloud", title: "iCloud"), CalendarAccount(id: "google", title: "Google")]

    private func event(_ id: String, _ calendar: String, _ start: String, _ end: String, allDay: Bool = false) -> CalendarEvent {
        CalendarEvent(eventID: id, calendarID: calendar, title: id, start: at(start), end: at(end), isAllDay: allDay,
                      isEditable: calendar == "home")
    }

    private func source(access: CalendarAccess = .granted, events: [CalendarEvent] = []) -> StaticEventSource {
        StaticEventSource(access: access, accounts: accounts, calendars: [home, work], events: events)
    }

    /// Waits for what a source's `changes()` tick sets off on the main actor.
    private func until(_ condition: () -> Bool) async throws {
        for _ in 0..<300 where !condition() { try await Task.sleep(nanoseconds: 10_000_000) }
    }

    // MARK: Permission

    func testRefreshNeverRequestsAccessAndConnectDoes() async {
        let counting = CountingSource(source(access: .notDetermined))
        let model = CalendarsModel(source: counting, defaults: suite())
        await model.refresh()
        await model.refresh()
        XCTAssertEqual(counting.requests, 0)
        XCTAssertEqual(model.access, .notDetermined)
        XCTAssertTrue(model.calendars.isEmpty, "nothing is readable before the user allows it")

        await model.connect()
        XCTAssertEqual(counting.requests, 1)
        XCTAssertEqual(model.access, .granted)
        XCTAssertEqual(model.calendars.map(\.id), ["home", "work"])
        XCTAssertEqual(model.accounts.map(\.id), ["icloud", "google"])
    }

    func testDeniedGivesNoCalendarsNoEventsAndNoError() async throws {
        let model = CalendarsModel(
            source: source(access: .denied, events: [event("a", "home", "2026-11-14T09:00:00Z", "2026-11-14T10:00:00Z")]),
            defaults: suite())
        await model.refresh()
        XCTAssertEqual(model.access, .denied)
        XCTAssertTrue(model.calendars.isEmpty)
        let found = try await model.events(from: at("2026-11-14T00:00:00Z"), to: at("2026-11-15T00:00:00Z"))
        XCTAssertTrue(found.isEmpty)
        await model.reloadUpcoming(now: at("2026-11-14T12:00:00Z"), calendar: utc)
        XCTAssertTrue(model.upcoming.isEmpty)
        XCTAssertNil(model.errorMessage)
    }

    func testWriteOnlyAndRestrictedAlsoGiveNoEvents() async throws {
        for access in [CalendarAccess.writeOnly, .restricted] {
            let model = CalendarsModel(
                source: source(access: access, events: [event("a", "home", "2026-11-14T09:00:00Z", "2026-11-14T10:00:00Z")]),
                defaults: suite())
            await model.refresh()
            let found = try await model.events(from: at("2026-11-14T00:00:00Z"), to: at("2026-11-15T00:00:00Z"))
            XCTAssertTrue(found.isEmpty, "\(access)")
        }
    }

    // MARK: Visibility

    func testVisibilityPersistsInTheSuiteAndFiltersEventsAndUpcoming() async throws {
        let defaults = suite()
        let events = [
            event("mine", "home", "2026-11-14T09:00:00Z", "2026-11-14T10:00:00Z"),
            event("theirs", "work", "2026-11-14T11:00:00Z", "2026-11-14T12:00:00Z"),
        ]
        let model = CalendarsModel(source: source(events: events), defaults: defaults)
        await model.refresh()
        let day = (from: at("2026-11-14T00:00:00Z"), to: at("2026-11-15T00:00:00Z"))
        var found = try await model.events(from: day.from, to: day.to)
        XCTAssertEqual(found.map(\.title), ["mine", "theirs"])
        await model.reloadUpcoming(now: at("2026-11-14T08:00:00Z"), calendar: utc)
        XCTAssertEqual(model.upcoming.map(\.title), ["mine", "theirs"])

        let revision = model.revision
        model.setVisible("work", false)
        XCTAssertEqual(model.hiddenIDs, ["work"])
        XCTAssertEqual(model.revision, revision + 1)
        XCTAssertEqual(model.upcoming.map(\.title), ["mine"], "a calendar hidden now leaves upcoming at once")
        found = try await model.events(from: day.from, to: day.to)
        XCTAssertEqual(found.map(\.title), ["mine"])

        model.setVisible("work", false)
        XCTAssertEqual(model.revision, revision + 1, "hiding a hidden calendar changes nothing")

        // A new model over the same suite starts with the same calendars hidden.
        let again = CalendarsModel(source: source(events: events), defaults: defaults)
        XCTAssertEqual(again.hiddenIDs, ["work"])
        await again.refresh()
        found = try await again.events(from: day.from, to: day.to)
        XCTAssertEqual(found.map(\.title), ["mine"])

        again.setVisible("work", true)
        found = try await again.events(from: day.from, to: day.to)
        XCTAssertEqual(found.map(\.title), ["mine", "theirs"])
        XCTAssertTrue(again.hiddenIDs.isEmpty)
        XCTAssertEqual(defaults.stringArray(forKey: CalendarsModel.hiddenKey), [])
    }

    func testAHiddenIDOfADeletedCalendarIsHarmless() async throws {
        let defaults = suite()
        defaults.set(["deleted-long-ago"], forKey: CalendarsModel.hiddenKey)
        let model = CalendarsModel(
            source: source(events: [event("a", "home", "2026-11-14T09:00:00Z", "2026-11-14T10:00:00Z")]), defaults: defaults)
        await model.refresh()
        let found = try await model.events(from: at("2026-11-14T00:00:00Z"), to: at("2026-11-15T00:00:00Z"))
        XCTAssertEqual(found.map(\.title), ["a"])
        XCTAssertEqual(model.hiddenIDs, ["deleted-long-ago"])
    }

    func testCalendarsOfAnAccountAndColors() async {
        let model = CalendarsModel(source: source(), defaults: suite())
        XCTAssertNil(model.colorHex(of: "home"), "no calendars are known before refresh")
        await model.refresh()
        XCTAssertEqual(model.calendars(of: "google").map(\.id), ["work"])
        XCTAssertTrue(model.calendars(of: "nobody").isEmpty)
        XCTAssertEqual(model.colorHex(of: "home"), 0xFF0000)
        XCTAssertNil(model.colorHex(of: "gone"))
    }

    // MARK: Upcoming

    func testUpcomingHoldsTodayAndTomorrowWithAllDayFirst() async {
        let events = [
            event("tomorrow 08", "home", "2026-11-15T08:00:00Z", "2026-11-15T09:00:00Z"),
            event("today 09", "home", "2026-11-14T09:00:00Z", "2026-11-14T10:00:00Z"),
            // All-day: EventKit's end is the last second of the last day.
            event("tomorrow all-day", "home", "2026-11-15T00:00:00Z", "2026-11-15T23:59:59Z", allDay: true),
            event("today all-day", "home", "2026-11-14T00:00:00Z", "2026-11-14T23:59:59Z", allDay: true),
            // Began yesterday and still runs: listed, and on today.
            event("overnight", "work", "2026-11-13T22:00:00Z", "2026-11-14T02:00:00Z"),
            // Ended at the very start of today, and starts at the very start of the day after tomorrow: both outside.
            event("ended at midnight", "home", "2026-11-13T22:00:00Z", "2026-11-14T00:00:00Z"),
            event("day after tomorrow", "home", "2026-11-16T00:00:00Z", "2026-11-16T01:00:00Z"),
        ]
        let model = CalendarsModel(source: source(events: events), defaults: suite())
        await model.refresh()
        await model.reloadUpcoming(now: at("2026-11-14T10:30:00Z"), calendar: utc)
        XCTAssertEqual(model.upcoming.map(\.title),
                       ["today all-day", "overnight", "today 09", "tomorrow all-day", "tomorrow 08"])
        XCTAssertNil(model.errorMessage)
    }

    func testAnAllDayEventCoversItsLastDay() async throws {
        let allDay = event("trip", "home", "2026-11-15T00:00:00Z", "2026-11-15T23:59:59Z", allDay: true)
        let model = CalendarsModel(source: source(events: [allDay]), defaults: suite())
        await model.refresh()
        let found = try await model.events(from: at("2026-11-15T20:00:00Z"), to: at("2026-11-16T00:00:00Z"))
        XCTAssertEqual(found.map(\.title), ["trip"])
        let after = try await model.events(from: at("2026-11-16T00:00:00Z"), to: at("2026-11-17T00:00:00Z"))
        XCTAssertTrue(after.isEmpty)
    }

    func testOccurrencesOfOneEventHaveOneIDEach() {
        let first = CalendarEvent(eventID: "weekly", calendarID: "home", title: "Standup", start: at("2026-11-14T09:00:00Z"),
                                  end: at("2026-11-14T09:15:00Z"), isAllDay: false)
        let second = CalendarEvent(eventID: "weekly", calendarID: "home", title: "Standup", start: at("2026-11-21T09:00:00Z"),
                                   end: at("2026-11-21T09:15:00Z"), isAllDay: false)
        XCTAssertEqual(first.id, "weekly@1794646800000")
        XCTAssertNotEqual(first.id, second.id)
        XCTAssertEqual(first.eventID, second.eventID)
    }

    // MARK: Store changes

    func testAChangesTickRaisesTheRevision() async throws {
        let backing = source()
        let model = CalendarsModel(source: backing, defaults: suite())
        await model.refresh()
        let before = model.revision
        backing.notifyChange()
        try await until { model.revision > before }
        XCTAssertGreaterThan(model.revision, before)
        XCTAssertEqual(model.calendars.map(\.id), ["home", "work"], "the calendar list is read again with the change")
    }

    func testTheSourceDropsItsSubscriptionWhenTheModelGoesAway() async throws {
        let backing = source()
        var model: CalendarsModel? = CalendarsModel(source: backing, defaults: suite())
        weak var weakModel = model
        model = nil
        try await until { weakModel == nil }
        XCTAssertNil(weakModel)
        backing.notifyChange()
    }

    // MARK: Event writes

    private func draft(_ calendar: String = "home", title: String = "Dentist", id: String? = nil,
                       start: Date? = nil, end: Date? = nil, allDay: Bool = false) -> EventDraft {
        let begin = start ?? at("2026-11-16T09:00:00Z")
        return EventDraft(eventID: id, calendarID: calendar, title: title, start: begin,
                          end: end ?? begin.addingTimeInterval(3600), isAllDay: allDay, location: nil, notes: nil)
    }

    private func saveError(_ model: CalendarsModel, _ draft: EventDraft) async -> EventSaveError? {
        do {
            try await model.save(draft)
            return nil
        } catch {
            return error as? EventSaveError
        }
    }

    private let november = (from: "2026-11-01T00:00:00Z", to: "2026-12-01T00:00:00Z")

    func testACreatedDraftAppearsInEventsAndUpcomingAndRaisesTheRevision() async throws {
        let model = CalendarsModel(source: source(), defaults: suite())
        await model.refresh()
        let before = model.revision
        let now = Date()
        var created = draft(title: "  Dentist  ", start: now, end: now.addingTimeInterval(1800))
        created.location = "Main St"
        created.notes = "   "
        try await model.save(created)

        XCTAssertGreaterThan(model.revision, before)
        let found = try await model.events(from: now.addingTimeInterval(-86_400), to: now.addingTimeInterval(86_400 * 2))
        XCTAssertEqual(found.map(\.title), ["Dentist"], "the title is stored trimmed")
        let stored = try XCTUnwrap(found.first)
        XCTAssertFalse(stored.eventID.isEmpty)
        XCTAssertEqual(stored.calendarID, "home")
        XCTAssertEqual(stored.location, "Main St")
        XCTAssertNil(stored.notes, "blank notes are stored as none")
        XCTAssertTrue(stored.isEditable)
        XCTAssertEqual(model.upcoming.map(\.eventID), [stored.eventID])
    }

    func testAnEditKeepsTheSameEventID() async throws {
        let backing = source(events: [event("standup", "home", "2026-11-14T09:00:00Z", "2026-11-14T10:00:00Z")])
        let model = CalendarsModel(source: backing, defaults: suite())
        await model.refresh()
        let before = model.revision
        var edited = draft(title: "Standup moved", id: "standup")
        edited.notes = "Room 2"
        try await model.save(edited)

        XCTAssertGreaterThan(model.revision, before)
        let found = try await model.events(from: at(november.from), to: at(november.to))
        XCTAssertEqual(found.count, 1, "an edit changes the event, it does not add one")
        let stored = try XCTUnwrap(found.first)
        XCTAssertEqual(stored.eventID, "standup")
        XCTAssertEqual(stored.title, "Standup moved")
        XCTAssertEqual(stored.start, at("2026-11-16T09:00:00Z"))
        XCTAssertEqual(stored.end, at("2026-11-16T10:00:00Z"))
        XCTAssertEqual(stored.notes, "Room 2")
    }

    func testEditingOneOccurrenceOfARepeatingEventChangesOnlyThatOccurrence() async throws {
        let first = event("weekly", "home", "2026-11-14T09:00:00Z", "2026-11-14T10:00:00Z")
        let second = event("weekly", "home", "2026-11-21T09:00:00Z", "2026-11-21T10:00:00Z")
        XCTAssertEqual(first.eventID, second.eventID)
        let model = CalendarsModel(source: source(events: [first, second]), defaults: suite())
        await model.refresh()

        var edited = draft(title: "Weekly moved", id: "weekly", start: at("2026-11-21T14:00:00Z"))
        edited.occurrenceStart = second.start
        try await model.save(edited)

        let found = try await model.events(from: at(november.from), to: at(november.to))
        XCTAssertEqual(found.count, 2)
        XCTAssertEqual(found.first { $0.start == first.start }, first, "the first occurrence is untouched")
        let changed = try XCTUnwrap(found.first { $0.title == "Weekly moved" })
        XCTAssertEqual(changed.eventID, "weekly")
        XCTAssertEqual(changed.start, at("2026-11-21T14:00:00Z"))

        var missing = draft(title: "Nowhere", id: "weekly")
        missing.occurrenceStart = at("2026-12-05T09:00:00Z")
        let refused = await saveError(model, missing)
        XCTAssertEqual(refused, .notFound, "no occurrence starts there")
    }

    func testAReadOnlyCalendarRefusesAndNothingChanges() async throws {
        let backing = source(events: [event("standup", "home", "2026-11-14T09:00:00Z", "2026-11-14T10:00:00Z"),
                                      event("review", "work", "2026-11-14T11:00:00Z", "2026-11-14T12:00:00Z")])
        let model = CalendarsModel(source: backing, defaults: suite())
        await model.refresh()
        let before = model.revision
        let original = try await model.events(from: at(november.from), to: at(november.to))

        let created = await saveError(model, draft("work"))
        XCTAssertEqual(created, .readOnlyCalendar, "a new event on a read-only calendar")
        let edited = await saveError(model, draft("work", title: "Review moved", id: "review"))
        XCTAssertEqual(edited, .readOnlyCalendar, "an event that is on a read-only calendar")
        let moved = await saveError(model, draft("work", title: "Standup", id: "standup"))
        XCTAssertEqual(moved, .readOnlyCalendar, "an event moved onto a read-only calendar")

        XCTAssertEqual(model.revision, before)
        let after = try await model.events(from: at(november.from), to: at(november.to))
        XCTAssertEqual(after, original)
    }

    func testSavingAnUnknownEventOrWithoutAccessRefuses() async throws {
        let model = CalendarsModel(source: source(), defaults: suite())
        await model.refresh()
        let unknown = await saveError(model, draft(id: "gone"))
        XCTAssertEqual(unknown, .notFound)
        let nowhere = await saveError(model, draft("missing"))
        XCTAssertEqual(nowhere, .invalid("The calendar no longer exists."))

        let closed = CalendarsModel(source: source(access: .denied), defaults: suite())
        let denied = await saveError(closed, draft())
        XCTAssertEqual(denied, .invalid("Calendar access is not granted."))
    }

    func testAnAllDayDraftIsStoredAsWholeDays() async throws {
        let backing = StaticEventSource(access: .granted, accounts: accounts, calendars: [home, work], events: [],
                                        calendar: utc)
        let model = CalendarsModel(source: backing, defaults: suite())
        await model.refresh()
        try await model.save(draft(title: "Trip", start: at("2026-11-14T15:30:00Z"), end: at("2026-11-15T08:00:00Z"),
                                   allDay: true))
        let found = try await model.events(from: at(november.from), to: at(november.to))
        let stored = try XCTUnwrap(found.first)
        XCTAssertTrue(stored.isAllDay)
        XCTAssertEqual(stored.start, at("2026-11-14T00:00:00Z"))
        XCTAssertEqual(stored.end, at("2026-11-15T23:59:59Z"), "it covers the last day, as EventKit stores it")
    }

    func testWritableCalendarsAreVisibleAndWritableAndTheDefaultFollowsThem() async {
        let defaults = suite()
        let model = CalendarsModel(source: source(), defaults: defaults)
        let beforeRefresh = await model.defaultCalendarID()
        XCTAssertNil(beforeRefresh, "no calendar is known before the first refresh")
        await model.refresh()
        XCTAssertEqual(model.writableCalendars.map(\.id), ["home"], "work is read-only")
        let preferred = await model.defaultCalendarID()
        XCTAssertEqual(preferred, "home")

        model.setVisible("home", false)
        XCTAssertTrue(model.writableCalendars.isEmpty, "a hidden calendar takes no new events")
        let hidden = await model.defaultCalendarID()
        XCTAssertNil(hidden)
    }

    func testValidateNeedsATitleAndAnEndNotBeforeTheStart() {
        XCTAssertNil(CalendarsModel.validate(draft()))
        XCTAssertNotNil(CalendarsModel.validate(draft(title: "")))
        XCTAssertNotNil(CalendarsModel.validate(draft(title: " \n\t ")))
        let start = at("2026-11-16T09:00:00Z")
        XCTAssertNil(CalendarsModel.validate(draft(start: start, end: start)), "an end equal to the start is allowed")
        XCTAssertNotNil(CalendarsModel.validate(draft(start: start, end: start.addingTimeInterval(-1))))
    }

    func testSaveRefusesAnInvalidDraftBeforeTheSourceSeesIt() async throws {
        let model = CalendarsModel(source: source(), defaults: suite())
        await model.refresh()
        let before = model.revision
        let blank = await saveError(model, draft(title: " "))
        XCTAssertEqual(blank, .invalid("Enter a title."))
        XCTAssertEqual(model.revision, before)
        let found = try await model.events(from: at(november.from), to: at(november.to))
        XCTAssertTrue(found.isEmpty)
    }

    // MARK: Fixture

    private func writeFixture(_ json: String) throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("events-\(UUID().uuidString).json")
        try json.write(to: url, atomically: true, encoding: .utf8)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }

    private let fixtureJSON = """
    { "access": "granted",
      "accounts": [{ "id": "icloud", "title": "iCloud" }],
      "calendars": [
        { "id": "home", "accountId": "icloud", "title": "Home", "color": "#FF8800", "writable": true },
        { "id": "holidays", "accountId": "icloud", "title": "Holidays", "color": "#00AA55", "writable": false } ],
      "events": [
        { "id": "e1", "calendarId": "home", "title": "Dentist", "start": "2026-11-14T09:00:00+09:00",
          "end": "2026-11-14T10:00:00+09:00", "allDay": false, "location": "Main St" },
        { "id": "e2", "calendarId": "holidays", "title": "Day off", "start": "2026-11-15T00:00:00.000+09:00",
          "end": "2026-11-15T23:59:59+09:00", "allDay": true } ] }
    """

    func testTheFixtureFileDecodes() async throws {
        let fixture = try StaticEventSource(fixture: try writeFixture(fixtureJSON))
        let model = CalendarsModel(source: fixture, defaults: suite())
        await model.refresh()
        XCTAssertEqual(model.access, .granted)
        XCTAssertEqual(model.accounts, [CalendarAccount(id: "icloud", title: "iCloud")])
        XCTAssertEqual(model.calendars.map(\.title), ["Home", "Holidays"])
        XCTAssertEqual(model.colorHex(of: "home"), 0xFF8800)
        XCTAssertEqual(model.calendars.map(\.isWritable), [true, false])

        let found = try await model.events(from: at("2026-11-13T00:00:00Z"), to: at("2026-11-17T00:00:00Z"))
        XCTAssertEqual(found.map(\.title), ["Dentist", "Day off"])
        XCTAssertEqual(found[0].start, at("2026-11-14T00:00:00Z"))
        XCTAssertEqual(found[0].location, "Main St")
        XCTAssertFalse(found[0].isAllDay)
        XCTAssertTrue(found[0].isEditable)
        XCTAssertTrue(found[1].isAllDay)
        XCTAssertFalse(found[1].isEditable, "an event is editable when its calendar is writable")
        XCTAssertEqual(found[0].id, CalendarEvent.occurrenceID(eventID: "e1", start: found[0].start))
    }

    func testABrokenFixtureThrows() throws {
        let badColor = fixtureJSON.replacingOccurrences(of: "#FF8800", with: "orange")
        XCTAssertThrowsError(try StaticEventSource(fixture: try writeFixture(badColor)))
        let badDate = fixtureJSON.replacingOccurrences(of: "2026-11-14T09:00:00+09:00", with: "tomorrow")
        XCTAssertThrowsError(try StaticEventSource(fixture: try writeFixture(badDate)))
        let badAccess = fixtureJSON.replacingOccurrences(of: "\"granted\"", with: "\"maybe\"")
        XCTAssertThrowsError(try StaticEventSource(fixture: try writeFixture(badAccess)))
        XCTAssertThrowsError(try StaticEventSource(fixture: URL(fileURLWithPath: "/nonexistent/events.json")))
    }

    // MARK: Choosing the source

    func testLiveChoosesTheFixtureThenAnEmptySourceUnderFakeStoreAndXCTest() async throws {
        let path = try writeFixture(fixtureJSON).path
        let fromFixture = EventSources.live(environment: ["BASA_EVENTS_FIXTURE": path],
                                            launch: ShellLaunch(arguments: ["-fake-store", "YES"]))
        let fixtureCalendars = await fromFixture.calendars()
        XCTAssertEqual(fixtureCalendars.count, 2, "the fixture wins over -fake-store")

        let missing = EventSources.live(environment: ["BASA_EVENTS_FIXTURE": "/nonexistent/events.json"],
                                        launch: ShellLaunch(arguments: []))
        XCTAssertTrue(missing is StaticEventSource, "a fixture that does not load never falls through to EventKit")

        let fake = EventSources.live(environment: [:], launch: ShellLaunch(arguments: ["-fake-store", "YES"]))
        XCTAssertTrue(fake is StaticEventSource)
        let underXCTest = EventSources.live(environment: ["XCTestConfigurationFilePath": "/tmp/x.xctestconfiguration"],
                                            launch: ShellLaunch(arguments: []))
        XCTAssertTrue(underXCTest is StaticEventSource)
        let access = await fake.access()
        XCTAssertEqual(access, .notDetermined)
        let fakeCalendars = await fake.calendars()
        XCTAssertTrue(fakeCalendars.isEmpty)
    }
}

/// Counts `requestAccess()` calls; everything else is the wrapped source.
private final class CountingSource: EventSource, @unchecked Sendable {
    private let inner: StaticEventSource
    private let lock = NSLock()
    private var count = 0

    init(_ inner: StaticEventSource) { self.inner = inner }

    var requests: Int { lock.withLock { count } }

    func access() async -> CalendarAccess { await inner.access() }
    func requestAccess() async -> CalendarAccess {
        lock.withLock { count += 1 }
        return await inner.requestAccess()
    }
    func accounts() async -> [CalendarAccount] { await inner.accounts() }
    func calendars() async -> [CalendarInfo] { await inner.calendars() }
    func events(from start: Date, to end: Date, calendarIDs: Set<String>) async throws -> [CalendarEvent] {
        try await inner.events(from: start, to: end, calendarIDs: calendarIDs)
    }
    func changes() -> AsyncStream<Void> { inner.changes() }
    func defaultCalendarID() async -> String? { await inner.defaultCalendarID() }
    func save(_ draft: EventDraft) async throws -> CalendarEvent { try await inner.save(draft) }
}
