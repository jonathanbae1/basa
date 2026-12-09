import XCTest
@testable import Basa

/// `Tabs`: closing and unloading leave the tab's page first and keep the tab when the leave is refused;
/// the tabs are stored per vault and restored.
@MainActor
final class TabsTests: XCTestCase {
    private var root: URL!

    override func setUp() {
        root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("tabs-test-\(UUID().uuidString)")
    }

    override func tearDown() {
        UserDefaults.standard.removeObject(forKey: "basa.tabs." + root.standardizedFileURL.resolvingSymlinksInPath().path)
    }

    /// Lets the tasks that unload tabs run to their end.
    private func settle() async {
        for _ in 0..<40 { await Task.yield() }
    }

    /// Opens page `id` in the selected tab as the window would: the tab's navigation moves, the page view reports the
    /// page shown, and the window tells the tabs the route changed.
    private func show(_ id: PageID, in tabs: Tabs) {
        tabs.navigation.select(id)
        tabs.navigation.pageShown(id)
        tabs.routesChanged()
    }

    func testClosingATabLeavesItsPageAndARefusedLeaveKeepsIt() async {
        var allow = false
        var left: [Route] = []
        let tabs = Tabs(leave: { tab in left.append(tab.navigation.route); return allow })
        show("a", in: tabs)
        tabs.newTab(.page("b"))
        let b = tabs.selectedID

        await tabs.close(b)
        XCTAssertEqual(left, [.page("b")])
        XCTAssertEqual(tabs.tabs.count, 2, "a tab whose page cannot be left must stay")
        XCTAssertFalse(tabs.canReopen)

        allow = true
        await tabs.close(b)
        XCTAssertEqual(tabs.tabs.map(\.navigation.route), [.page("a")])
        XCTAssertEqual(tabs.navigation.route, .page("a"))
        tabs.reopenClosed()
        XCTAssertEqual(tabs.tabs.map(\.navigation.route), [.page("a"), .page("b")])
        XCTAssertEqual(tabs.navigation.route, .page("b"))
    }

    func testClosingTheLastTabClosesTheWindowInstead() async {
        var leaves = 0
        let tabs = Tabs(leave: { _ in leaves += 1; return true })
        var closed = false
        tabs.closeWindow = { closed = true }
        await tabs.closeSelected()
        XCTAssertTrue(closed)
        XCTAssertEqual(tabs.tabs.count, 1)
        XCTAssertEqual(leaves, 0, "the window's own close leaves the page (WindowCloseGuard)")
    }

    func testOnlyTheThreePageTabsUsedLastStayLoaded() async {
        var left: [Route] = []
        let tabs = Tabs(leave: { tab in left.append(tab.navigation.route); return true })
        show("a", in: tabs)
        for id in ["b", "c", "d"] {
            tabs.newTab(.page(id))
        }
        await settle()
        XCTAssertEqual(left, [.page("a")], "the fourth page tab unloads the one used longest ago, after leaving it")
        XCTAssertEqual(Set(tabs.loadedPageTabs.map(\.navigation.route)), [.page("b"), .page("c"), .page("d")])

        tabs.select(index: 0)
        await settle()
        XCTAssertEqual(left, [.page("a"), .page("b")])
        XCTAssertEqual(Set(tabs.loadedPageTabs.map(\.navigation.route)), [.page("a"), .page("c"), .page("d")])
    }

    func testARefusedUnloadKeepsTheEditorLoaded() async {
        let tabs = Tabs(leave: { _ in false })
        show("a", in: tabs)
        for id in ["b", "c", "d"] { tabs.newTab(.page(id)) }
        await settle()
        XCTAssertEqual(tabs.loadedPageTabs.count, 4, "an editor whose page cannot be left must not be dropped")
    }

    /// The first tab's leave is still waiting (a slow save) when the user chooses it again. The leave then succeeds
    /// and closed the page's edit flow, so the tab must get a new page view (a new identity), not keep the old one.
    func testAnEditorUnloadedWhileItsTabWasChosenAgainIsMadeAnew() async {
        var release: CheckedContinuation<Void, Never>?
        let tabs = Tabs(leave: { tab in
            guard tab.navigation.route == .page("a") else { return true }
            await withCheckedContinuation { release = $0 }
            return true
        })
        show("a", in: tabs)
        let first = tabs.tabs[0]
        let before = tabs.editorID(of: first)
        for id in ["b", "c", "d"] { tabs.newTab(.page(id)) }
        await settle()
        XCTAssertNotNil(release, "the first tab's page is being left")

        tabs.select(first.id)
        XCTAssertEqual(tabs.editorID(of: first), before, "nothing changes before the leave ends")
        release?.resume()
        await settle()

        XCTAssertNotEqual(tabs.editorID(of: first), before, "the left editor must be replaced by a new page view")
        XCTAssertTrue(tabs.loadedPageTabs.contains { $0.id == first.id }, "the chosen tab must show its page again")
        XCTAssertEqual(tabs.selectedID, first.id)
    }

    /// A page tab that goes to Home keeps its editor (the web view is parked, not torn down), so the page it shows next
    /// opens without loading the editor again; it still counts toward the limit and is unloaded like any other.
    func testATabThatLeavesItsPageForHomeKeepsItsEditorWithinTheLimit() async {
        var left: [UUID] = []
        let tabs = Tabs(leave: { tab in left.append(tab.id); return true })
        show("a", in: tabs)
        let first = tabs.tabs[0]
        tabs.navigation.show(.home)
        await settle()
        tabs.routesChanged()
        XCTAssertEqual(tabs.navigation.route, .home)
        XCTAssertEqual(left, [first.id], "the page is left before Home is shown")
        XCTAssertEqual(tabs.loadedPageTabs.map(\.id), [first.id], "the parked editor must stay")

        for id in ["b", "c", "d"] { tabs.newTab(.page(id)) }
        await settle()
        XCTAssertEqual(left, [first.id, first.id], "past the limit the parked editor, used longest ago, is unloaded")
        XCTAssertFalse(tabs.loadedPageTabs.contains { $0.id == first.id })
    }

    func testHomeAndGraphTabsLoadNoEditor() async {
        let tabs = Tabs(leave: { _ in true })
        tabs.newTab(.graph)
        tabs.newTab(.home)
        XCTAssertTrue(tabs.loadedPageTabs.isEmpty)
    }

    func testTabsAreStoredPerVaultAndRestored() {
        let tabs = Tabs(root: root, leave: { _ in true })
        show("a", in: tabs)
        tabs.newTab(.graph)
        tabs.newTab(.page("b"))
        tabs.select(index: 1)

        let restored = Tabs(root: root, leave: { _ in true })
        XCTAssertEqual(restored.tabs.map(\.navigation.route), [.page("a"), .graph, .page("b")])
        XCTAssertEqual(restored.selectedIndex, 1)

        restored.forgetMissing(keeping: ["b"])
        XCTAssertEqual(restored.tabs.map(\.navigation.route), [.home, .graph, .page("b")])
    }

    func testNumbersSelectTabsAndNineTheLast() {
        let tabs = Tabs(leave: { _ in true })
        tabs.newTab(.graph)
        tabs.newTab(.page("a"))
        tabs.selectNumber(1)
        XCTAssertEqual(tabs.selectedIndex, 0)
        tabs.selectNumber(9)
        XCTAssertEqual(tabs.selectedIndex, 2)
        tabs.selectNext()
        XCTAssertEqual(tabs.selectedIndex, 0)
        tabs.selectPrevious()
        XCTAssertEqual(tabs.selectedIndex, 2)
    }
}
