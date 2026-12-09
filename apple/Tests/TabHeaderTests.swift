import XCTest
@testable import Basa

/// The toolbar row's pure parts ("the active tab is the location bar"): how the tabs share the strip, how a
/// long path collapses, the tooltip of a tab, and how the save state words the age of the page file.
final class TabHeaderTests: XCTestCase {
    // MARK: Tab widths

    func testSingleTabTakesItsNaturalWidthWithinTheFloorAndTheStrip() {
        XCTAssertEqual(TabLayout.layout(count: 1, selected: 0, selectedNatural: 300, available: 800).widths, [300])
        XCTAssertEqual(TabLayout.layout(count: 1, selected: 0, selectedNatural: 50, available: 800).widths, [160],
                       "the selected tab is at least 160 pt")
        XCTAssertEqual(TabLayout.layout(count: 1, selected: 0, selectedNatural: 900, available: 800).widths, [800])
    }

    func testSelectedTabSizesToItsContentAndTheOthersShareTheRestUpTo180() {
        let layout = TabLayout.layout(count: 3, selected: 1, selectedNatural: 300, available: 900)
        XCTAssertEqual(layout.widths, [180, 300, 180])
        XCTAssertFalse(layout.iconOnly)
        XCTAssertFalse(layout.scrolls)
        XCTAssertEqual(layout.contentWidth, 180 + 300 + 180 + 2 * TabLayout.spacing)
    }

    func testSelectedTabTakesWhatTheOthersLeaveAboveTheirFloor() {
        let layout = TabLayout.layout(count: 3, selected: 0, selectedNatural: 700, available: 900)
        XCTAssertEqual(layout.widths, [696, 100, 100], "more than half the strip while the others keep 100 pt")
        XCTAssertFalse(layout.iconOnly)
    }

    func testTabsGoToIconsRatherThanTruncateTheSelectedPathWithinHalfTheStrip() {
        let layout = TabLayout.layout(count: 5, selected: 0, selectedNatural: 395, available: 800)
        XCTAssertTrue(layout.iconOnly, "the others would get 99 pt")
        XCTAssertEqual(layout.widths, [395, 32, 32, 32, 32])
    }

    func testOthersKeepAtLeast100AndShrinkToIconsBelow() {
        // 2 tabs, 160 pt selected: the other one gets 262 - 2 - 160 = 100; with 261 available it gets 99
        XCTAssertEqual(TabLayout.layout(count: 2, selected: 0, selectedNatural: 160, available: 262).widths, [160, 100])
        let crowded = TabLayout.layout(count: 2, selected: 0, selectedNatural: 160, available: 261)
        XCTAssertTrue(crowded.iconOnly, "99 pt would be under the floor")
        XCTAssertEqual(crowded.widths[1], TabLayout.iconOnlyWidth)
    }

    func testIconsLeaveTheRestToTheSelectedTab() {
        let layout = TabLayout.layout(count: 6, selected: 0, selectedNatural: 300, available: 500)
        XCTAssertTrue(layout.iconOnly)
        XCTAssertEqual(layout.widths, [300, 32, 32, 32, 32, 32])
        XCTAssertFalse(layout.scrolls)
    }

    func testStripScrollsWhenEvenIconsDoNotFit() {
        let layout = TabLayout.layout(count: 12, selected: 5, selectedNatural: 300, available: 400)
        XCTAssertTrue(layout.iconOnly)
        XCTAssertTrue(layout.scrolls)
        XCTAssertEqual(layout.widths[5], 160)
        XCTAssertEqual(layout.widths[0], 32)
        XCTAssertEqual(layout.contentWidth, 160 + 11 * 32 + 11 * TabLayout.spacing)
    }

    // MARK: Path

    private let tree: [PageID: (title: String, parent: PageID?)] = [
        "a": ("Job Applications", nil), "b": ("Interviews", "a"), "c": ("Round 2", "b"), "d": ("Quiz Notes", "c"),
        "loop1": ("Loop 1", "loop2"), "loop2": ("Loop 2", "loop1"),
    ]

    private func path(_ route: Route) -> TabPath { TabPath.make(route: route) { self.tree[$0] } }

    func testPathOfANestedPageListsItsParentsTopLevelFirst() {
        let path = path(.page("d"))
        XCTAssertEqual(path.parents.map(\.title), ["Job Applications", "Interviews", "Round 2"])
        XCTAssertEqual(path.parents.map(\.route), [.page("a"), .page("b"), .page("c")])
        XCTAssertEqual(path.title, "Quiz Notes")
        XCTAssertEqual(path.tooltip, "Job Applications / Interviews / Round 2 / Quiz Notes")
    }

    func testPathOfOtherRoutes() {
        XCTAssertEqual(path(.home), TabPath(parents: [], title: "Home"))
        XCTAssertEqual(path(.graph), TabPath(parents: [], title: "Graph"))
        let tag = path(.tag("project"))
        XCTAssertEqual(tag.title, "#project")
        XCTAssertEqual(tag.parents, [TabPath.Crumb(id: "tags", title: "Tags", route: .tags)], "Tags opens the tag list")
        XCTAssertEqual(tag.tooltip, "Tags / #project")
        XCTAssertEqual(path(.page("unknown")), TabPath(parents: [], title: "Untitled"))
    }

    func testPathStopsAtAParentCycle() {
        XCTAssertEqual(path(.page("loop1")).parents.map(\.title), ["Loop 2"])
    }

    func testMoreThanTwoParentsCollapseToFirstEllipsisLast() {
        let items = path(.page("d")).items(compact: false)
        XCTAssertEqual(items.count, 4)
        guard case .crumb(let first) = items[0], case .more(let middle) = items[1], case .crumb(let last) = items[2] else {
            return XCTFail("expected first, …, last: \(items)")
        }
        XCTAssertEqual(first.title, "Job Applications")
        XCTAssertEqual(middle.map(\.title), ["Interviews"])
        XCTAssertEqual(last.title, "Round 2")
        XCTAssertEqual(items[3], .current)
    }

    func testTwoParentsAreAllShownAndANarrowTabPutsEveryParentInTheMenu() {
        let two = path(.page("c"))
        XCTAssertEqual(two.items(compact: false).count, 3, "two crumbs and the page")
        guard case .more(let all) = two.items(compact: true).first else { return XCTFail("expected the … menu") }
        XCTAssertEqual(all.map(\.title), ["Job Applications", "Interviews"])
        XCTAssertEqual(two.items(compact: true).count, 2)
        XCTAssertEqual(path(.page("a")).items(compact: true), [.current], "no parents, no menu")
    }

    func testTheSelectedTabNeedsMoreWidthForALongerPathAndForTheCloseButton() {
        let short = TabLayout.naturalWidth(of: path(.page("a")), closable: false)
        let deep = TabLayout.naturalWidth(of: path(.page("d")), closable: false)
        XCTAssertGreaterThan(deep, short)
        XCTAssertGreaterThan(TabLayout.naturalWidth(of: path(.page("d")), closable: true), deep)
    }

    // MARK: Edited …

    private var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    private func edited(_ seconds: TimeInterval, now: Date = Date(timeIntervalSince1970: 1_800_000_000)) -> String {
        EditedAgo.text(modified: now.addingTimeInterval(-seconds), now: now, calendar: calendar, locale: Locale(identifier: "en_US"))
    }

    func testEditedAgoWordsMinutesHoursThenADate() {
        XCTAssertEqual(edited(0), "Edited just now")
        XCTAssertEqual(edited(59), "Edited just now")
        XCTAssertEqual(edited(-30), "Edited just now", "a date in the future")
        XCTAssertEqual(edited(60), "Edited 1 min ago")
        XCTAssertEqual(edited(5 * 60 + 20), "Edited 5 min ago")
        XCTAssertEqual(edited(3599), "Edited 59 min ago")
        XCTAssertEqual(edited(3600), "Edited 1 h ago")
        XCTAssertEqual(edited(2 * 3600 + 1800), "Edited 2 h ago")
        XCTAssertEqual(edited(86399), "Edited 23 h ago")
    }

    func testEditedAgoShowsTheDateAfterADayAndTheYearOnlyWhenItDiffers() {
        // 1_800_000_000 is 2027-01-15 08:00:00 UTC
        XCTAssertEqual(edited(86400), "Edited Jan 14")
        XCTAssertEqual(edited(10 * 86400), "Edited Jan 5")
        XCTAssertEqual(edited(30 * 86400), "Edited Dec 16, 2026")
    }

    func testSaveStateTextReadsAtLeast4Point5To1InBothThemes() {
        func luminance(_ gray: Double) -> Double {
            gray <= 0.03928 ? gray / 12.92 : pow((gray + 0.055) / 1.055, 2.4)
        }
        func contrast(_ a: Double, _ b: Double) -> Double {
            (max(luminance(a), luminance(b)) + 0.05) / (min(luminance(a), luminance(b)) + 0.05)
        }
        let alpha = PageSaveIndicator.textOpacity
        // the primary label colour over the background: black on white, white on the dark window (0.17 is its lightest
        // part, the toolbar row)
        let onLight = contrast(1 - alpha, 1)
        let onDark = contrast(alpha + (1 - alpha) * 0.17, 0.17)
        XCTAssertGreaterThanOrEqual(onLight, 4.5)
        XCTAssertGreaterThanOrEqual(onDark, 4.5)
    }
}

// MARK: - Toolbar row width

@MainActor
final class ToolbarMetricsTests: XCTestCase {
    func testRowTakesTheDetailColumnLessWhatTheToolbarKeeps() {
        XCTAssertEqual(ToolbarMetrics.rowWidth(window: 1280, sidebar: 280, detail: 1000, sidebarHidden: false), 972)
    }

    func testRowShrinksAtOnceWhenTheSidebarIsShownAgain() {
        // the detail column still measures its old 1280 pt; the window less the sidebar is what is left
        XCTAssertEqual(ToolbarMetrics.rowWidth(window: 1280, sidebar: 280, detail: 1280, sidebarHidden: false), 972)
    }

    func testRowWaitsForTheDetailColumnBeforeGrowingWhenTheSidebarIsHidden() {
        // the sidebar is hidden but the detail column still measures its 1000 pt
        let growing = ToolbarMetrics.rowWidth(window: 1280, sidebar: 280, detail: 1000, sidebarHidden: true)
        XCTAssertEqual(growing, 1000 - ToolbarMetrics.reserve - ToolbarMetrics.hiddenSidebarReserve)
        let settled = ToolbarMetrics.rowWidth(window: 1280, sidebar: 280, detail: 1280, sidebarHidden: true)
        XCTAssertEqual(settled, 1280 - ToolbarMetrics.reserve - ToolbarMetrics.hiddenSidebarReserve)
    }

    func testRowKeepsItsMinimum() {
        XCTAssertEqual(ToolbarMetrics.rowWidth(window: 300, sidebar: 280, detail: 20, sidebarHidden: false), ToolbarMetrics.minimum)
    }
}
