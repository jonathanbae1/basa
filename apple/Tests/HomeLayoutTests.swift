import XCTest
@testable import Basa

final class HomeLayoutTests: XCTestCase {
    private func visible(_ stored: [String]) -> [String] { HomeLayout.visible(stored).map(\.id) }

    func testAnUncustomizedHomeIsTheNotebookTemplate() {
        XCTAssertEqual(visible([]), ["daily", "continue", "pinned", "brief", "balance", "rhythm"])
        XCTAssertEqual(HomeTemplate.current([]), .notebook)
        XCTAssertEqual(HomeLayout.options([], .recent).limit, 5)
        XCTAssertTrue(HomeLayout.options([], .balance).bars)
    }

    func testTemplatesReplaceKnownChoicesAndKeepWhatANewerVersionAdded() {
        let stored = ["goals", "today_right_n12_sparkline", "-tasks"]
        let desk = HomeTemplate.desk.apply(to: stored)
        XCTAssertEqual(HomeTemplate.current(desk), .desk)
        XCTAssertEqual(visible(desk), ["focus", "continue", "outlook", "pinned", "pages"])
        XCTAssertEqual(HomeLayout.options(desk, .outlook).limit, 3)
        XCTAssertTrue(desk.contains("goals"))
        XCTAssertTrue(desk.contains("today_sparkline"))
        XCTAssertFalse(desk.contains("today_right_n12_sparkline"))
        XCTAssertLessThanOrEqual(desk.count, 32)
    }

    func testOptionsKeepUnknownTokensAndDropDefaults() {
        let stored = ["today", "today_n12_glow"]
        var options = HomeLayout.options(stored, .today)
        XCTAssertEqual(options.limit, 12)
        options.limit = 6
        let next = HomeLayout.configure(stored, .today, options)
        XCTAssertEqual(next, ["today", "today_glow"])
        options.limit = 3
        XCTAssertEqual(HomeLayout.configure(next, .today, options).last, "today_n3_glow")
    }

    func testEncodingKeepsAHiddenSectionsPlaceAndUnknownEntries() {
        var entries = HomeLayout.resolve(["today", "-pinned", "continue", "goals"])
        XCTAssertEqual(entries.prefix(3).map(\.section.id), ["today", "pinned", "continue"])
        entries[0].shown = false
        let stored = HomeLayout.encode(entries, over: ["today", "-pinned", "continue", "goals"])
        XCTAssertEqual(Array(stored.prefix(3)), ["-today", "-pinned", "continue"])
        XCTAssertEqual(stored.last, "goals")
        XCTAssertFalse(stored.contains("-board"))
    }

    func testSevenDaysCountEventsDueAndOverdueTasks() {
        let days = ["2027-03-01", "2027-03-02", "2027-03-03", "2027-03-04", "2027-03-05", "2027-03-06", "2027-03-07"]
        let tally = HomeDayTally.week(events: [("2027-02-27", "2027-03-02"), ("2027-03-07", "2027-03-09")],
                                      due: ["2027-02-01", "2027-03-01", "2027-03-03", "2027-04-01"], days: days)
        XCTAssertEqual(tally[0], HomeDayTally(events: 1, due: 1, overdue: 1))
        XCTAssertEqual(tally[1], HomeDayTally(events: 1, due: 0, overdue: 0))
        XCTAssertEqual(tally[2], HomeDayTally(events: 0, due: 1, overdue: 0))
        XCTAssertEqual(tally[6], HomeDayTally(events: 1, due: 0, overdue: 0))
    }

    func testBalanceBucketsOpenTasksByDueDay() {
        let balance = HomeBalance(due: ["2027-02-28", "2027-03-01", "2027-03-07", "2027-03-08", nil],
                                  today: "2027-03-01", weekEnd: "2027-03-07")
        XCTAssertEqual([balance.overdue, balance.today, balance.week, balance.later, balance.undated], [1, 1, 1, 1, 1])
        XCTAssertEqual(balance.open, 5)
    }

    func testPageActivitySkipsTrashAndTemplates() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "UTC"))
        // 2027-03-01T12:00:00Z
        let mirror = """
        [{"createdAt":1803902400000,"updatedAt":1803902400000,"dailyDate":"2027-03-01"},
         {"createdAt":1803902400000,"trashedAt":1803902400000},
         {"createdAt":1803902400000,"kind":"templates"}]
        """
        let activity = HomePageActivity(mirrorJSON: mirror, earliest: "2027-01-01", today: "2027-03-01", calendar: calendar)
        XCTAssertEqual(activity.counts(.created), ["2027-03-01": 1])
        XCTAssertEqual(activity.counts(.edited), ["2027-03-01": 1])
        XCTAssertEqual(activity.counts(.notes), ["2027-03-01": 1])
    }

    func testOverlappingDayItemsShareTheWidth() {
        let places = DayColumns.arrange([(540, 600), (570, 630), (600, 660), (720, 750)])
        XCTAssertEqual(places.map(\.column), [0, 1, 0, 0])
        XCTAssertEqual(places.map(\.columns), [2, 2, 2, 1])
    }

    func testTasksGroupByPageTagAndDueDate() {
        func task(_ page: String, _ text: String, due: String? = nil, own: [String] = [], inherited: [String] = []) -> TaskItem {
            .page(FfiTask(pageId: page, pageTitle: page.uppercased(), pageIcon: nil, index: 0, text: text, due: due,
                          remindAt: nil, tags: own + inherited, ownTags: own, pageTags: inherited, checked: false))
        }
        let items = [task("b", "one", due: "2027-03-02", own: ["work"]), task("a", "two", inherited: ["home"]),
                     task("b", "three", due: "2027-02-01")]
        let pages = TaskSection.group(items, by: .page, today: "2027-03-01")
        XCTAssertEqual(pages.map(\.title), ["B", "A"])
        XCTAssertEqual(pages[0].items.map(\.name), ["one", "three"])
        XCTAssertEqual(TaskSection.group(items, by: .tag, today: "2027-03-01").map(\.id), ["tag.home", "tag.work", "tag."])
        XCTAssertEqual(TaskSection.group(items, by: .due, today: "2027-03-01").compactMap(\.due), [.overdue, .upcoming, .undated])
    }
}
