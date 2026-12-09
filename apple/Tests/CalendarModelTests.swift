import XCTest
@testable import Basa

/// The Calendar route's model and the daily note rules: the grid for both first weekdays, a week over a year
/// end and a DST change, what a day holds, the notes' neighbours, and opening a day. A fixed calendar and clock throughout;
/// no EventKit store is created.
@MainActor
final class CalendarModelTests: XCTestCase {
    // MARK: Fixtures

    private func fixedCalendar(firstWeekday: Int = 1, zone: String = "UTC") -> Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: zone)!
        calendar.firstWeekday = firstWeekday
        calendar.locale = Locale(identifier: "en_US_POSIX")
        return calendar
    }

    private func at(_ iso: String) -> Date {
        ISO8601DateFormatter().date(from: iso)!
    }

    private func keys(_ dates: [Date], _ calendar: Calendar) -> [String] {
        dates.map { LocalDateKey.string(for: $0, calendar: calendar) }
    }

    private func node(_ id: String, parent: String? = nil, path: String, kind: PageKind = .page) -> PageNode {
        PageNode(id: id, parentID: parent, path: path, title: id, icon: nil, kind: kind, depth: parent == nil ? 0 : 1, hasFile: true)
    }

    private let calendarA = CalendarInfo(id: "A", accountID: "acc", title: "Work", colorHex: 0x1E88D8, isWritable: true)
    private let calendarB = CalendarInfo(id: "B", accountID: "acc", title: "Private", colorHex: 0xD63F6E, isWritable: true)

    private func event(_ id: String, _ calendarID: String, _ title: String, _ start: String, _ end: String, allDay: Bool = false)
        -> CalendarEvent {
        CalendarEvent(
            id: id + "@0", eventID: id, calendarID: calendarID, title: title, start: at(start), end: at(end),
            isAllDay: allDay, location: nil, notes: nil, isEditable: false
        )
    }

    private func task(_ page: String, _ index: Int, _ text: String, due: String?, checked: Bool = false) -> TaskItem {
        TaskItem(pageID: page, pageTitle: page, pageIcon: nil, index: index, text: text, checked: checked, due: due)
    }

    private func pages() -> [FakeVaultStore.SamplePage] {
        [
            .init(id: "journal", parentID: nil, path: "Journal.md", title: "Journal", kind: .journal),
            .init(id: "d-11-11", parentID: "journal", path: "Journal/2026-11-11.md", title: "2026-11-11"),
            .init(id: "d-11-12", parentID: "journal", path: "Journal/2026-11-12.md", title: "2026-11-12"),
            .init(id: "notes", parentID: nil, path: "Notes.md", title: "Notes"),
        ]
    }

    private struct Rig {
        var store: FakeVaultStore
        var tabs: Tabs
        var sidebar: SidebarModel
        var tasks: TasksModel
        var calendars: CalendarsModel
        var model: CalendarModel
        var defaults: UserDefaults
    }

    /// A model over a sample vault with a journal, the calendars A and B, and the given events and tasks, loaded.
    private func makeRig(
        events: [CalendarEvent] = [], tasks: [TaskItem] = [], firstWeekday: Int = 1,
        failing: VaultStoreError? = nil, access: CalendarAccess = .granted
    ) async -> Rig {
        let suite = "CalendarModelTests-" + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        addTeardownBlock { defaults.removePersistentDomain(forName: suite) }
        let store = FakeVaultStore(pages: pages(), links: [], tasks: tasks)
        let tabs = Tabs()
        let sidebar = SidebarModel(store: store, tabs: tabs)
        let taskModel = TasksModel(store: store, commands: PageCommands(store: store))
        let source = StaticEventSource(
            access: access, accounts: [CalendarAccount(id: "acc", title: "iCloud")], calendars: [calendarA, calendarB], events: events
        )
        let calendars = CalendarsModel(source: source, defaults: defaults)
        // the model may write through a store that refuses, while the sidebar read the tree from a working one
        let writer: any VaultStore = failing.map { FakeVaultStore(pages: pages(), links: [], failure: $0) } ?? store
        let now = at("2026-11-14T12:00:00Z")
        let model = CalendarModel(
            store: writer, tabs: tabs, sidebar: sidebar, tasks: taskModel, calendars: calendars,
            calendar: fixedCalendar(firstWeekday: firstWeekday), now: { now }, defaults: defaults
        )
        await sidebar.reload()
        await taskModel.reload()
        await calendars.refresh()
        await model.reload()
        return Rig(store: store, tabs: tabs, sidebar: sidebar, tasks: taskModel, calendars: calendars, model: model, defaults: defaults)
    }

    private func day(_ key: String, in rig: Rig) throws -> CalendarDay {
        try XCTUnwrap(rig.model.days.first { $0.dateKey == key }, "no cell for \(key)")
    }

    // MARK: Grid dates

    func testNovember2026StartsOnTheFirstWeekdayOnOrBeforeTheFirst() {
        // 2026-11-01 is a Sunday
        let sunday = fixedCalendar(firstWeekday: 1)
        let sundayGrid = keys(CalendarModel.gridDates(around: at("2026-11-14T12:00:00Z"), mode: .month, calendar: sunday), sunday)
        XCTAssertEqual(sundayGrid.count, 42)
        XCTAssertEqual(sundayGrid.first, "2026-11-01")
        XCTAssertEqual(sundayGrid.last, "2026-12-12")

        let monday = fixedCalendar(firstWeekday: 2)
        let mondayGrid = keys(CalendarModel.gridDates(around: at("2026-11-14T12:00:00Z"), mode: .month, calendar: monday), monday)
        XCTAssertEqual(mondayGrid.count, 42)
        XCTAssertEqual(mondayGrid.first, "2026-10-26")
        XCTAssertEqual(mondayGrid.last, "2026-12-06")
    }

    func testAWeekOverTheYearEndHasSevenDaysOfBothYears() {
        let anchor = at("2026-12-30T08:00:00Z")
        let sunday = fixedCalendar(firstWeekday: 1)
        XCTAssertEqual(
            keys(CalendarModel.gridDates(around: anchor, mode: .week, calendar: sunday), sunday),
            ["2026-12-27", "2026-12-28", "2026-12-29", "2026-12-30", "2026-12-31", "2027-01-01", "2027-01-02"]
        )
        // 2026-12-28 is a Monday: it starts a Monday week and ends a Sunday-first one
        let monday = fixedCalendar(firstWeekday: 2)
        XCTAssertEqual(
            keys(CalendarModel.gridDates(around: at("2026-12-28T00:00:00Z"), mode: .week, calendar: monday), monday),
            ["2026-12-28", "2026-12-29", "2026-12-30", "2026-12-31", "2027-01-01", "2027-01-02", "2027-01-03"]
        )
        XCTAssertEqual(
            keys(CalendarModel.gridDates(around: at("2026-12-28T00:00:00Z"), mode: .week, calendar: sunday), sunday).first,
            "2026-12-27"
        )
    }

    func testADayOf25HoursIsStillOneCell() {
        // New York leaves daylight time on 2026-11-01
        let calendar = fixedCalendar(firstWeekday: 1, zone: "America/New_York")
        let dates = CalendarModel.gridDates(around: at("2026-11-14T17:00:00Z"), mode: .month, calendar: calendar)
        let expected = (1 ... 30).map { String(format: "2026-11-%02d", $0) } + (1 ... 12).map { String(format: "2026-12-%02d", $0) }
        XCTAssertEqual(keys(dates, calendar), expected)
        XCTAssertTrue(dates.allSatisfy { $0 == calendar.startOfDay(for: $0) })
    }

    // MARK: What a day holds

    func testADayHoldsItsNoteItsDatedTasksAndItsEvents() async throws {
        let rig = await makeRig(
            events: [
                event("standup", "A", "Standup", "2026-11-12T10:00:00Z", "2026-11-12T11:00:00Z"),
                // EventKit ends an all-day event on the last second of its last day
                event("holiday", "A", "Holiday", "2026-11-13T00:00:00Z", "2026-11-13T23:59:59Z", allDay: true),
                event("flight", "A", "Flight", "2026-11-16T22:00:00Z", "2026-11-17T02:00:00Z"),
            ],
            tasks: [
                task("notes", 0, "send invoice", due: "2026-11-12"),
                task("notes", 1, "far away", due: "2027-05-01"),
                task("notes", 2, "undated", due: nil),
            ]
        )
        XCTAssertEqual(rig.model.days.count, 42)

        let twelfth = try day("2026-11-12", in: rig)
        XCTAssertEqual(twelfth.note?.id, "d-11-12")
        XCTAssertEqual(twelfth.tasks.map(\.text), ["send invoice"])
        XCTAssertEqual(twelfth.events.map(\.title), ["Standup"])
        XCTAssertTrue(twelfth.inMonth)
        XCTAssertFalse(twelfth.isToday)

        let thirteenth = try day("2026-11-13", in: rig)
        XCTAssertEqual(thirteenth.events.map(\.title), ["Holiday"])
        XCTAssertNil(thirteenth.note)
        XCTAssertEqual(try day("2026-11-14", in: rig).events.map(\.title), [], "an all-day event ends with its last day")
        XCTAssertTrue(try day("2026-11-14", in: rig).isToday)

        // a two-day event is on each of its days and on no other
        XCTAssertEqual(try day("2026-11-15", in: rig).events.map(\.title), [])
        XCTAssertEqual(try day("2026-11-16", in: rig).events.map(\.title), ["Flight"])
        XCTAssertEqual(try day("2026-11-17", in: rig).events.map(\.title), ["Flight"])
        XCTAssertEqual(try day("2026-11-18", in: rig).events.map(\.title), [])

        // a task dated outside the range, and one with no date, are in no cell
        XCTAssertEqual(rig.model.days.flatMap(\.tasks).map(\.text), ["send invoice"])
        // days of the next month are in the grid, out of the month
        XCTAssertFalse(try day("2026-12-05", in: rig).inMonth)
    }

    func testAllDayEventsComeFirstThenTimedOnesByStart() async throws {
        let rig = await makeRig(events: [
            event("late", "A", "Late", "2026-11-12T16:00:00Z", "2026-11-12T17:00:00Z"),
            event("early", "A", "Early", "2026-11-12T08:00:00Z", "2026-11-12T09:00:00Z"),
            event("all", "A", "Offsite", "2026-11-12T00:00:00Z", "2026-11-12T23:59:59Z", allDay: true),
        ])
        XCTAssertEqual(try day("2026-11-12", in: rig).events.map(\.title), ["Offsite", "Early", "Late"])
    }

    func testEventsOfHiddenCalendarsAreAbsent() async throws {
        let rig = await makeRig(events: [
            event("standup", "A", "Standup", "2026-11-12T10:00:00Z", "2026-11-12T11:00:00Z"),
            event("secret", "B", "Secret", "2026-11-12T12:00:00Z", "2026-11-12T13:00:00Z"),
        ])
        XCTAssertEqual(try day("2026-11-12", in: rig).events.map(\.title), ["Standup", "Secret"])
        rig.calendars.setVisible("B", false)
        await rig.model.reload()
        XCTAssertEqual(try day("2026-11-12", in: rig).events.map(\.title), ["Standup"])
    }

    func testWithoutAccessThereAreNoEventsAndNoError() async throws {
        let rig = await makeRig(
            events: [event("standup", "A", "Standup", "2026-11-12T10:00:00Z", "2026-11-12T11:00:00Z")],
            tasks: [task("notes", 0, "send invoice", due: "2026-11-12")], access: .denied
        )
        let twelfth = try day("2026-11-12", in: rig)
        XCTAssertEqual(twelfth.events, [])
        XCTAssertEqual(twelfth.tasks.map(\.text), ["send invoice"], "notes and tasks show whatever the access")
        XCTAssertNil(rig.model.errorMessage)
    }

    func testTwoNotesOfOneDateListTheFirstOfTheTree() {
        let tree = PageTree(nodes: [
            node("journal", path: "Journal.md", kind: .journal),
            node("first", parent: "journal", path: "Journal/2026-11-12.md"),
            node("second", parent: "journal", path: "Journal/Archive/2026-11-12.md"),
        ])
        XCTAssertEqual(DailyNotes.byDate(in: tree)["2026-11-12"]?.id, "first")
    }

    // MARK: Daily notes

    func testOnlyARealDateInAJournalIsADailyNote() {
        let tree = PageTree(nodes: [
            node("journal", path: "Journal.md", kind: .journal),
            node("ok", parent: "journal", path: "Journal/2026-11-14.md"),
            node("feb", parent: "journal", path: "Journal/2026-02-31.md"),
            node("short", parent: "journal", path: "Journal/2026-1-4.md"),
            node("named", parent: "journal", path: "Journal/Trip.md"),
            node("notes", path: "Notes.md"),
            node("dated", parent: "notes", path: "Notes/2026-11-14.md"),
        ])
        XCTAssertEqual(DailyNotes.dateKey(of: "ok", in: tree), "2026-11-14")
        XCTAssertNil(DailyNotes.dateKey(of: "feb", in: tree))
        XCTAssertNil(DailyNotes.dateKey(of: "short", in: tree))
        XCTAssertNil(DailyNotes.dateKey(of: "named", in: tree))
        XCTAssertNil(DailyNotes.dateKey(of: "dated", in: tree), "a dated file outside a journal is a page")
        XCTAssertNil(DailyNotes.dateKey(of: "journal", in: tree))
        XCTAssertNil(DailyNotes.dateKey(of: "missing", in: tree))
        XCTAssertEqual(Set(DailyNotes.byDate(in: tree).keys), ["2026-11-14"])
    }

    func testThePreviousAndNextNotesAreTheNearestExistingOnes() {
        let notes = [
            "2026-11-02": node("a", path: "Journal/2026-11-02.md"),
            "2026-11-05": node("b", path: "Journal/2026-11-05.md"),
            "2026-11-09": node("c", path: "Journal/2026-11-09.md"),
        ]
        var near = DailyNotes.neighbours(of: "2026-11-05", in: notes)
        XCTAssertEqual(near.previous?.id, "a")
        XCTAssertEqual(near.next?.id, "c")
        // a day with no note of its own still has neighbours
        near = DailyNotes.neighbours(of: "2026-11-07", in: notes)
        XCTAssertEqual(near.previous?.id, "b")
        XCTAssertEqual(near.next?.id, "c")
        near = DailyNotes.neighbours(of: "2026-11-02", in: notes)
        XCTAssertNil(near.previous)
        XCTAssertEqual(near.next?.id, "b")
        near = DailyNotes.neighbours(of: "2026-11-09", in: notes)
        XCTAssertEqual(near.previous?.id, "b")
        XCTAssertNil(near.next)
        // across a year
        let years = ["2025-12-31": node("x", path: "Journal/2025-12-31.md"), "2027-01-01": node("y", path: "Journal/2027-01-01.md")]
        near = DailyNotes.neighbours(of: "2026-06-15", in: years)
        XCTAssertEqual(near.previous?.id, "x")
        XCTAssertEqual(near.next?.id, "y")
    }

    // MARK: Opening a day

    func testOpeningADayWithoutANoteCreatesItOnceAndShowsIt() async throws {
        let rig = await makeRig()
        let before = try await rig.store.pageTree().count
        await rig.model.openDay("2026-11-20")
        XCTAssertNil(rig.model.errorMessage)
        XCTAssertEqual(rig.tabs.navigation.selectedID, "daily-2026-11-20")
        let created = try await rig.store.pageTree().count
        XCTAssertEqual(created, before + 1)
        // the tree has not been re-read yet, so the model asks the store again, which finds the file
        await rig.model.openDay("2026-11-20")
        let again = try await rig.store.pageTree().count
        XCTAssertEqual(again, before + 1)
    }

    func testOpeningADayWithANoteShowsItWithoutTheStore() async throws {
        // the store refuses every call: only a day found in the tree can be opened
        let rig = await makeRig(failing: .writeRefused(message: "locked"))
        await rig.model.openDay("2026-11-11")
        XCTAssertNil(rig.model.errorMessage)
        XCTAssertEqual(rig.tabs.navigation.selectedID, "d-11-11")
    }

    func testARefusedDayShowsTheReasonAndOpensNothing() async throws {
        let rig = await makeRig(failing: .writeRefused(message: "locked"))
        let shown = rig.tabs.navigation.route
        await rig.model.openDay("2026-11-20")
        XCTAssertNotNil(rig.model.errorMessage)
        XCTAssertEqual(rig.tabs.navigation.route, shown)
    }

    func testAnInvalidDateIsRefusedBeforeTheStoreIsAsked() async throws {
        let rig = await makeRig()
        let before = try await rig.store.pageTree().count
        let shown = rig.tabs.navigation.route
        await rig.model.openDay("2026-02-31")
        XCTAssertNotNil(rig.model.errorMessage)
        XCTAssertEqual(rig.tabs.navigation.route, shown)
        let after = try await rig.store.pageTree().count
        XCTAssertEqual(after, before)
        // the next day that opens clears the reason
        await rig.model.openDay("2026-11-11")
        XCTAssertNil(rig.model.errorMessage)
    }

    // MARK: Stepping and mode

    func testStepMovesAMonthOrAWeekAndTodayComesBack() async throws {
        let rig = await makeRig()
        XCTAssertTrue(rig.model.title.contains("November"))
        XCTAssertTrue(rig.model.title.contains("2026"))
        await rig.model.step(1)
        XCTAssertTrue(rig.model.title.contains("December"))
        XCTAssertEqual(rig.model.days.count, 42)
        await rig.model.step(-2)
        XCTAssertTrue(rig.model.title.contains("October"))
        await rig.model.showToday()
        XCTAssertTrue(rig.model.title.contains("November"))

        rig.model.mode = .week
        XCTAssertEqual(rig.model.days.map(\.dateKey).first, "2026-11-08")
        XCTAssertEqual(rig.model.days.count, 7)
        XCTAssertTrue(rig.model.days.allSatisfy(\.inMonth))
        await rig.model.step(1)
        XCTAssertEqual(rig.model.days.map(\.dateKey).first, "2026-11-15")
        await rig.model.step(-3)
        XCTAssertEqual(rig.model.days.map(\.dateKey).first, "2026-10-25")
        XCTAssertTrue(rig.model.title.contains("2026"))
    }

    func testTheModeIsKeptAndEventsAreReadForTheShownRange() async throws {
        let rig = await makeRig(events: [event("jan", "A", "New year", "2027-01-01T09:00:00Z", "2027-01-01T10:00:00Z")])
        XCTAssertNil(rig.defaults.string(forKey: CalendarModel.modeKey))
        rig.model.mode = .week
        XCTAssertEqual(rig.defaults.string(forKey: CalendarModel.modeKey), "week")
        XCTAssertTrue(rig.model.rangeEvents.isEmpty)
        // seven weeks on, the week of 2026-12-27 holds 2027-01-01; the event is read when the range moves
        await rig.model.step(7)
        XCTAssertEqual(rig.model.days.first?.dateKey, "2026-12-27")
        XCTAssertEqual(try day("2027-01-01", in: rig).events.map(\.title), ["New year"])
    }

    /// The Mac's Agenda lists the days of a month, so it reads the month's grid, steps by months and is titled by the month.
    func testTheAgendaReadsStepsAndIsTitledLikeAMonth() async throws {
        let sunday = fixedCalendar(firstWeekday: 1)
        let anchor = at("2026-11-14T12:00:00Z")
        XCTAssertEqual(
            CalendarModel.gridDates(around: anchor, mode: .agenda, calendar: sunday),
            CalendarModel.gridDates(around: anchor, mode: .month, calendar: sunday)
        )
        let rig = await makeRig(events: [event("jan", "A", "New year", "2027-01-01T09:00:00Z", "2027-01-01T10:00:00Z")])
        XCTAssertTrue(rig.model.isLoaded, "the first read of the events ended")
        rig.model.mode = .agenda
        XCTAssertEqual(rig.defaults.string(forKey: CalendarModel.modeKey), "agenda")
        XCTAssertTrue(rig.model.title.contains("November"))
        XCTAssertEqual(rig.model.days.count, 42)
        XCTAssertTrue(try day("2026-11-12", in: rig).inMonth)
        XCTAssertFalse(try day("2026-12-01", in: rig).inMonth, "the days of the next month are not the agenda's")
        await rig.model.step(2)
        XCTAssertTrue(rig.model.title.contains("January"))
        XCTAssertEqual(try day("2027-01-01", in: rig).events.map(\.title), ["New year"])
    }

    func testCellsShowEventStartsOnlyWhereTheyFit() {
        // a 980 pt window leaves about 90 pt for a cell, a 1440 pt one about 157 pt
        XCTAssertFalse(CalendarCellMetrics.showsStart(cellWidth: 91))
        XCTAssertTrue(CalendarCellMetrics.showsStart(cellWidth: 157))
        XCTAssertFalse(CalendarCellMetrics.showsStart(cellWidth: 0), "before the first layout pass")
    }
}
