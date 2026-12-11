import XCTest
@testable import Basa

/// The routes of the list screens: Tasks, Tags, one tag, the Trash and the Calendar go through `Navigation`
/// like Home and the graph, and the tabs store them.
@MainActor
final class RoutesTests: XCTestCase {
    private let newRoutes: [Route] = [.tasks, .tags, .tag("project"), .trash, .calendar]

    private func settle() async {
        for _ in 0..<20 { await Task.yield() }
    }

    func testEveryRouteKeyReadsBackAsItsRoute() {
        let routes: [Route] = [
            .home, .graph, .page("abc_-9"), .tasks, .tags, .trash, .calendar, .tag("project"), .tag("a:b"), .tag("한글"),
        ]
        for route in routes {
            XCTAssertEqual(Route(key: route.key), route, "\(route.key)")
        }
        XCTAssertEqual(Set(routes.map(\.key)).count, routes.count, "two routes share a key")
        XCTAssertNil(Route(key: "tag:"))
        XCTAssertNil(Route(key: "page:"))
        XCTAssertEqual(Route(key: "calendar"), .calendar)
        XCTAssertNil(Route(key: "calendars"), "an unknown key is still dropped")
    }

    func testARouteWithoutAPageHasNoPageID() {
        for route in newRoutes { XCTAssertNil(route.pageID) }
        XCTAssertEqual(Route.tag("project").title, "#project")
        XCTAssertNil(Route.page("a").title)
        XCTAssertEqual(Route.calendar.title, "Calendar")
        XCTAssertEqual(Route.calendar.systemImage, "calendar")
    }

    func testLeavingAPageForARouteWaitsForTheLeaveAndARefusedLeaveKeepsThePage() async {
        for route in newRoutes {
            let navigation = Navigation()
            var allow = false
            var leaves = 0
            navigation.leavePage = { leaves += 1; return allow }
            navigation.select("a")
            navigation.pageShown("a")

            navigation.show(route)
            await settle()
            XCTAssertEqual(leaves, 1, route.key)
            XCTAssertEqual(navigation.route, .page("a"), "a refused leave must keep the page: \(route.key)")
            XCTAssertEqual(navigation.backStack, [.home], "a refused leave must keep the history: \(route.key)")

            allow = true
            navigation.show(route)
            await settle()
            XCTAssertEqual(navigation.route, route)
            XCTAssertEqual(navigation.backStack, [.home, .page("a")])
            XCTAssertEqual(leaves, 2)
        }
    }

    /// Open on an HTML file's frame leaves the page for the viewer, and Back (⌘[, a side button) returns to the same page.
    func testBackFromTheHtmlFileViewerReturnsToThePage() async {
        let navigation = Navigation()
        var leaves = 0
        navigation.leavePage = { leaves += 1; return true }
        navigation.select("a")
        navigation.pageShown("a")

        navigation.show(.htmlFile("Job Applications/Sankey.html"))
        await settle()
        XCTAssertEqual(navigation.route, .htmlFile("Job Applications/Sankey.html"))
        XCTAssertEqual(leaves, 1, "the page is left once, as for any route without an editor")
        XCTAssertEqual(navigation.backTarget, .page("a"))

        navigation.goBack()
        await settle()
        XCTAssertEqual(navigation.route, .page("a"))
        XCTAssertEqual(navigation.forwardTarget, .htmlFile("Job Applications/Sankey.html"))
        navigation.goForward()
        await settle()
        XCTAssertEqual(navigation.route, .htmlFile("Job Applications/Sankey.html"))
    }

    func testBackAndForwardWalkTheNewRoutes() async {
        let navigation = Navigation()
        navigation.show(.tasks)
        navigation.show(.tags)
        navigation.show(.tag("project"))
        navigation.show(.trash)
        XCTAssertEqual(navigation.backStack, [.home, .tasks, .tags, .tag("project")])

        navigation.goBack()
        navigation.goBack()
        XCTAssertEqual(navigation.route, .tags)
        XCTAssertEqual(navigation.forwardStack, [.trash, .tag("project")])
        navigation.goForward()
        XCTAssertEqual(navigation.route, .tag("project"))

        // a page opened from the tag leaves the tag route with no leave, and Back returns to it
        var leaves = 0
        navigation.leavePage = { leaves += 1; return true }
        navigation.select("a")
        navigation.pageShown("a")
        XCTAssertEqual(navigation.route, .page("a"))
        XCTAssertEqual(navigation.backStack.last, .tag("project"))
        XCTAssertFalse(navigation.canGoForward)
        navigation.goBack()
        await settle()
        XCTAssertEqual(navigation.route, .tag("project"))
        XCTAssertEqual(leaves, 1, "leaving the page for the tag route leaves the page once")
    }

    func testTabsStoreAndRestoreTheNewRoutes() {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("routes-test-\(UUID().uuidString)")
        defer {
            UserDefaults.standard.removeObject(forKey: "basa.tabs." + root.standardizedFileURL.resolvingSymlinksInPath().path)
        }
        let tabs = Tabs(root: root, leave: { _ in true })
        tabs.newTab(.tasks)
        tabs.newTab(.tag("project"))
        tabs.newTab(.trash)
        XCTAssertEqual(tabs.tabs.map(\.navigation.route), [.home, .tasks, .tag("project"), .trash])
        XCTAssertTrue(tabs.loadedPageTabs.isEmpty, "these routes have no editor")

        let restored = Tabs(root: root, leave: { _ in true })
        XCTAssertEqual(restored.tabs.map(\.navigation.route), [.home, .tasks, .tag("project"), .trash])
        XCTAssertEqual(restored.selectedIndex, 3)
    }

    /// The Tags screen is one screen: a `#tag` in a page, the probe's `tag:<name>` key and a stored tab all end on the route
    /// whose chosen tag it shows (`Route.selectedTag`), and the tag list alone has none.
    func testAHashTagClickAnOldKeyAndAStoredTabOpenTagsWithThatTagChosen() {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("routes-test-\(UUID().uuidString)")
        let key = "basa.tabs." + root.standardizedFileURL.resolvingSymlinksInPath().path
        defer { UserDefaults.standard.removeObject(forKey: key) }
        let tabs = Tabs(root: root, leave: { _ in true })
        // what the editor's `#tag` click does (`MainWindow`'s onOpenTag)
        tabs.open(route: .tag("project"))
        XCTAssertEqual(tabs.navigation.route.selectedTag, "project")
        tabs.open(route: .tags)
        XCTAssertNil(tabs.navigation.route.selectedTag, "the list alone has no tag chosen")

        XCTAssertEqual(Route(key: "tag:project")?.selectedTag, "project")
        XCTAssertEqual(Route(key: "tag:한글")?.selectedTag, "한글")
        XCTAssertNil(Route(key: "tags")?.selectedTag)
        XCTAssertNil(Route.trash.selectedTag)
        XCTAssertNil(Route.page("project").selectedTag)

        UserDefaults.standard.set(["routes": ["home", "tags", "tag:jobs"], "selected": 2], forKey: key)
        let restored = Tabs(root: root, leave: { _ in true })
        XCTAssertEqual(restored.navigation.route.selectedTag, "jobs")
        XCTAssertEqual(TabPath.make(route: restored.navigation.route, lookup: { _ in nil }).title, "#jobs")
    }

    func testStoredTabsHoldingTheCalendarRestoreAndAnUnknownKeyIsDropped() {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("routes-test-\(UUID().uuidString)")
        let key = "basa.tabs." + root.standardizedFileURL.resolvingSymlinksInPath().path
        defer { UserDefaults.standard.removeObject(forKey: key) }
        UserDefaults.standard.set(["routes": ["home", "calendar", "calendars", "tasks"], "selected": 1], forKey: key)

        let tabs = Tabs(root: root, leave: { _ in true })
        XCTAssertEqual(tabs.tabs.map(\.navigation.route), [.home, .calendar, .tasks])
        XCTAssertEqual(tabs.navigation.route, .calendar)
    }

    func testAnHtmlFileRouteIsNamedByItsFileAndSurvivesTheStoredTabs() {
        let route = Route.htmlFile("Job Applications/Sankey 2026.html")
        XCTAssertEqual(route.title, "Sankey 2026.html")
        XCTAssertNil(route.pageID)
        XCTAssertEqual(TabPath.make(route: route, lookup: { _ in nil }), TabPath(parents: [], title: "Sankey 2026.html"))
        XCTAssertEqual(Route(key: route.key), route)
        XCTAssertNotEqual(route.key, Route.htmlFile("other.html").key)

        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("routes-test-\(UUID().uuidString)")
        let key = "basa.tabs." + root.standardizedFileURL.resolvingSymlinksInPath().path
        defer { UserDefaults.standard.removeObject(forKey: key) }
        let tabs = Tabs(root: root, leave: { _ in true })
        tabs.newTab(route)
        XCTAssertTrue(tabs.loadedPageTabs.isEmpty, "an HTML file has no editor")
        let restored = Tabs(root: root, leave: { _ in true })
        XCTAssertEqual(restored.tabs.map(\.navigation.route), [.home, route])
        XCTAssertEqual(restored.navigation.route, route)
    }

    /// A stored path that the viewer could not open (a hand-edited preference, an old format) is dropped with its tab.
    func testStoredHtmlFileRoutesThatCannotBeOpenedAreDropped() {
        for key in ["htmlfile:", "htmlfile:../secret.html", "htmlfile:/etc/x.html", "htmlfile:a/../b.html", "htmlfile:notes.md",
                    "htmlfile:.obsidian/page.html", "htmlfile:a//b.html", "htmlfile:dir/"] {
            XCTAssertNil(Route(key: key), key)
        }
        XCTAssertEqual(Route(key: "htmlfile:a/b.HTM"), .htmlFile("a/b.HTM"))
    }

    /// The two-finger sideways scroll is the content's on the graph and on an HTML file, never on a page (a swipe there goes Back).
    func testOnlyTheGraphAndAnHtmlFileKeepTheSidewaysScrollForThemselves() {
        XCTAssertTrue(Route.graph.ownsSidewaysScroll)
        XCTAssertTrue(Route.htmlFile("a.html").ownsSidewaysScroll)
        for route in [Route.home, .page("a"), .tasks, .tags, .tag("x"), .trash, .calendar, .inbox, .templates, .files] {
            XCTAssertFalse(route.ownsSidewaysScroll, route.key)
        }
    }

    func testWithoutRestoreTheTabsStartAsOneHomeTabAndStillSave() {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("routes-test-\(UUID().uuidString)")
        let key = "basa.tabs." + root.standardizedFileURL.resolvingSymlinksInPath().path
        defer { UserDefaults.standard.removeObject(forKey: key) }
        UserDefaults.standard.set(["routes": ["tasks", "calendar", "trash"], "selected": 2], forKey: key)

        let restored = Tabs(root: root, leave: { _ in true }, restore: true)
        XCTAssertEqual(restored.tabs.map(\.navigation.route), [.tasks, .calendar, .trash])
        XCTAssertEqual(restored.selectedIndex, 2)

        let fresh = Tabs(root: root, leave: { _ in true }, restore: false)
        XCTAssertEqual(fresh.tabs.map(\.navigation.route), [.home])
        XCTAssertEqual(fresh.selectedIndex, 0)

        // the stored tabs are replaced by the first change, so the next launch with "last tabs" sees this window
        fresh.newTab(.calendar)
        let next = Tabs(root: root, leave: { _ in true })
        XCTAssertEqual(next.tabs.map(\.navigation.route), [.home, .calendar])
        XCTAssertEqual(next.selectedIndex, 1)
    }

    func testShowingTheCalendarFromAPageLeavesThePageFirst() async {
        let navigation = Navigation()
        var leaves = 0
        navigation.leavePage = { leaves += 1; return true }
        navigation.select("a")
        navigation.pageShown("a")

        navigation.show(.calendar)
        XCTAssertEqual(navigation.route, .page("a"), "the page stays until its leave has finished")
        await settle()
        XCTAssertEqual(leaves, 1)
        XCTAssertEqual(navigation.route, .calendar)
        XCTAssertEqual(navigation.backStack, [.home, .page("a")])
    }

    func testOpeningARouteFromAClickShowsItInTheSelectedTab() {
        let tabs = Tabs(leave: { _ in true })
        tabs.open(route: .tags)
        XCTAssertEqual(tabs.tabs.count, 1)
        XCTAssertEqual(tabs.navigation.route, .tags)
    }
}
