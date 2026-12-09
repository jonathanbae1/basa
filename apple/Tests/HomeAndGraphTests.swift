import XCTest
@testable import Basa

/// Home's "On this day" and the graph's colour groups, both read from the page tree.
@MainActor
final class HomeAndGraphTests: XCTestCase {
    private func page(_ id: PageID, parent: PageID? = nil, path: String, kind: PageKind = .page) -> PageNode {
        PageNode(id: id, parentID: parent, path: path, title: id, icon: nil, kind: kind, depth: 0, hasFile: true)
    }

    private func date(_ text: String) -> Date {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let parts = text.split(separator: "-").map { Int($0)! }
        return calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2], hour: 12))!
    }

    func testOnThisDayListsEarlierYearsOfTheJournalOnly() {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let tree = PageTree(nodes: [
            page("journal", path: "Journal.md", kind: .journal),
            page("d2024", parent: "journal", path: "Journal/2024-11-14.md"),
            page("d2025", parent: "journal", path: "Journal/2025-11-14.md"),
            page("today", parent: "journal", path: "Journal/2026-11-14.md"),
            page("otherDay", parent: "journal", path: "Journal/2025-11-13.md"),
            page("notes", path: "Notes.md"),
            // a page named like a date outside a journal is not a daily note
            page("dated", parent: "notes", path: "Notes/2024-11-14.md"),
        ])
        let found = HomeView.onThisDay(in: tree, on: date("2026-11-14"), calendar: calendar).map(\.id)
        XCTAssertEqual(found, ["d2025", "d2024"])
    }

    // MARK: Agenda and next event

    private func event(_ id: String, _ start: String, hours: Double = 1, allDay: Bool = false, title: String? = nil) -> CalendarEvent {
        let from = date(start)
        return CalendarEvent(id: id, eventID: id, calendarID: "c", title: title ?? id, start: from,
                             end: from.addingTimeInterval(hours * 3600), isAllDay: allDay, location: nil, notes: nil, isEditable: false)
    }

    private func task(_ id: Int, due: String) -> TaskItem {
        TaskItem(pageID: "p", pageTitle: "P", pageIcon: nil, index: id, text: "task \(id)", checked: false, due: due)
    }

    func testAgendaMergesEventsAndDatedTasksIntoTodayTomorrowAndTheRestOfTheWeek() {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let now = date("2026-11-14") // 12:00
        let sections = HomeAgenda.sections(
            events: [
                event("later", "2026-11-14", hours: 1), // 12:00-13:00 today, still running
                event("done", "2026-11-13", hours: 1), // ended yesterday
                event("tomorrow", "2026-11-15"),
                event("friday", "2026-11-18"),
                event("far", "2026-11-21"), // the seventh day after: outside the week
            ],
            tasks: [task(0, due: "2026-11-14"), task(1, due: "2026-11-10"), task(2, due: "2026-11-16"), task(3, due: "2026-12-01")],
            now: now, calendar: calendar)
        XCTAssertEqual(sections.map(\.span), [.today, .tomorrow, .thisWeek])
        XCTAssertEqual(sections[0].items.map(\.id), ["event:later", "task:p:1", "task:p:0"],
                       "events first, then the tasks: the overdue one, then the one due today")
        XCTAssertEqual(sections[1].items.map(\.id), ["event:tomorrow"])
        XCTAssertEqual(sections[2].items.map(\.id), ["task:p:2", "event:friday"],
                       "by day: Monday's task, then Wednesday's event")
        XCTAssertTrue(sections[0].items[1].isOverdue)
        XCTAssertEqual(HomeAgenda.leading(of: sections[0].items[1], span: .today), "Overdue")
    }

    func testNextEventPrefersATimedEventThatHasNotEnded() {
        let now = date("2026-11-14")
        let events = [
            event("allday", "2026-11-14", hours: 12, allDay: true), event("past", "2026-11-13"),
            event("second", "2026-11-16"), event("first", "2026-11-15"),
        ]
        XCTAssertEqual(HomeAgenda.nextEvent(in: events, now: now)?.id, "first")
        XCTAssertEqual(HomeAgenda.nextEvent(in: [events[0]], now: now)?.id, "allday", "an all-day event is the fallback")
        XCTAssertNil(HomeAgenda.nextEvent(in: [events[1]], now: now))
    }

    func testColorGroupsSplitBelowAVaultsOnlyTopLevelPage() {
        // a Notion import: almost every page under one top-level page
        let tree = PageTree(nodes: [
            page("root", path: "Job Applications.md"),
            page("a", parent: "root", path: "Job Applications/A.md"),
            page("a1", parent: "a", path: "Job Applications/A/1.md"),
            page("b", parent: "root", path: "Job Applications/B.md"),
            page("b1", parent: "b", path: "Job Applications/B/1.md"),
            page("other", path: "Other.md"),
        ])
        let nodes = tree.nodes.map {
            GraphNode(id: $0.id, label: $0.title, kind: .page, pageID: $0.id, degree: 1, group: "", x: 0, y: 0)
        }
        let groups = GraphModel.colorGroups(for: nodes, tree: tree)
        XCTAssertEqual(groups["a1"], "a")
        XCTAssertEqual(groups["b1"], "b")
        XCTAssertNotEqual(groups["a1"], groups["b1"], "the children of the dominant top-level page must differ")
        XCTAssertEqual(groups["root"], "root", "a page above the chosen level is its own group")
        XCTAssertEqual(groups["other"], "other")
    }

    func testZoomKeepsAnchorFixedAndClampsScale() {
        let original = GraphTransform(
            size: CGSize(width: 800, height: 600),
            extent: CGSize(width: 100, height: 100),
            scale: 2,
            offset: CGSize(width: 30, height: -40)
        )
        let anchor = original.point(x: 25, y: -12)
        for factor: CGFloat in [1.5, 100, 0.001] {
            let zoomed = original.zoomed(by: factor, anchoredAt: anchor)
            let point = zoomed.point(x: 25, y: -12)
            XCTAssertEqual(point.x, anchor.x, accuracy: 0.0001)
            XCTAssertEqual(point.y, anchor.y, accuracy: 0.0001)
        }
        XCTAssertEqual(original.zoomed(by: 100, anchoredAt: anchor).scale, GraphModel.maxScale)
        XCTAssertEqual(original.zoomed(by: 0.001, anchoredAt: anchor).scale, GraphModel.minScale)
    }

    func testScrollZoomUsesWheelStepsAndSmoothPreciseDeltas() {
        XCTAssertEqual(GraphTransform.zoomFactor(scrollDelta: 1, precise: false), 1.25, accuracy: 0.0001)
        XCTAssertEqual(GraphTransform.zoomFactor(scrollDelta: -1, precise: false), 0.8, accuracy: 0.0001)
        let small = GraphTransform.zoomFactor(scrollDelta: 1, precise: true)
        let large = GraphTransform.zoomFactor(scrollDelta: 2, precise: true)
        XCTAssertGreaterThan(small, 1)
        XCTAssertLessThan(small, 1.25)
        XCTAssertEqual(large, small * small, accuracy: 0.0001)
        XCTAssertEqual(GraphTransform.zoomFactor(scrollDelta: -1, precise: true), 1 / small, accuracy: 0.0001)
    }
}
