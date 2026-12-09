import XCTest
@testable import Basa

/// `Navigation`: Back and Forward, the leave before a route without a page view, page switches the page view
/// finishes (`pageShown`) or cancels (`revert`), and a page removed from the vault. A page to page move is finished by
/// the page view, so the tests call `pageShown` where the page view would.
@MainActor
final class NavigationTests: XCTestCase {
    /// Lets the task that `move` starts for a leave run to its end.
    private func settle() async {
        for _ in 0..<20 { await Task.yield() }
    }

    /// Shows page `id` and finishes the page view's switch to it.
    private func open(_ id: PageID, in navigation: Navigation) {
        navigation.select(id)
        navigation.pageShown(id)
    }

    func testBackAndForwardWalkTheShownRoutes() async {
        let navigation = Navigation()
        open("a", in: navigation)
        open("b", in: navigation)
        navigation.goBack()
        navigation.pageShown("a")
        XCTAssertEqual(navigation.route, .page("a"))
        navigation.goBack()
        // leaving a page for Home waits for the page's leave
        await settle()
        XCTAssertEqual(navigation.route, .home)
        XCTAssertFalse(navigation.canGoBack)
        navigation.goForward()
        navigation.goForward()
        navigation.pageShown("b")
        XCTAssertEqual(navigation.route, .page("b"))
        XCTAssertEqual(navigation.backStack, [.home, .page("a")])
        XCTAssertFalse(navigation.canGoForward)
    }

    func testShowingANewRouteClearsForward() {
        let navigation = Navigation()
        open("a", in: navigation)
        open("b", in: navigation)
        navigation.goBack()
        navigation.pageShown("a")
        open("c", in: navigation)
        XCTAssertFalse(navigation.canGoForward)
        XCTAssertEqual(navigation.backStack, [.home, .page("a")])
    }

    func testLeavingAPageForHomeWaitsForTheLeaveAndACancelledLeaveKeepsThePage() async {
        let navigation = Navigation()
        var leaves = 0
        var allow = false
        navigation.leavePage = { leaves += 1; return allow }
        open("a", in: navigation)

        navigation.show(.home)
        await settle()
        XCTAssertEqual(leaves, 1)
        XCTAssertEqual(navigation.route, .page("a"), "a refused leave must keep the page")
        XCTAssertEqual(navigation.backStack, [.home], "a refused leave must keep the history")

        allow = true
        navigation.show(.graph)
        await settle()
        XCTAssertEqual(navigation.route, .graph)
        navigation.goBack()
        XCTAssertEqual(navigation.route, .page("a"), "Back from the graph returns to the page without a leave")
        XCTAssertEqual(leaves, 2)
    }

    func testAPageSwitchDoesNotAskNavigationToLeave() {
        let navigation = Navigation()
        var leaves = 0
        navigation.leavePage = { leaves += 1; return true }
        open("a", in: navigation)
        navigation.select("b")
        XCTAssertEqual(navigation.route, .page("b"))
        XCTAssertEqual(leaves, 0, "the page view leaves a page for another page itself")
    }

    func testRevertAfterACancelledPageSwitchRestoresTheHistory() {
        let navigation = Navigation()
        open("a", in: navigation)
        open("b", in: navigation)
        navigation.goBack()
        navigation.pageShown("a")
        navigation.select("c")
        navigation.revert(to: "a")
        XCTAssertEqual(navigation.route, .page("a"))
        XCTAssertEqual(navigation.backStack, [.home])
        XCTAssertEqual(navigation.forwardStack, [.page("b")], "the cancelled switch must not drop Forward")
    }

    /// A → B → C while A cannot be left: neither B nor C was shown, so the refusal returns to A with A's history.
    func testRapidSwitchesWhileTheLeaveIsRefusedReturnToTheShownPage() {
        let navigation = Navigation()
        open("a", in: navigation)
        navigation.select("b")
        navigation.select("c")
        XCTAssertEqual(navigation.backStack, [.home, .page("a")], "the unshown B must not enter Back")
        navigation.revert(to: "a")
        XCTAssertEqual(navigation.route, .page("a"))
        XCTAssertEqual(navigation.backStack, [.home])
        XCTAssertEqual(navigation.forwardStack, [])
    }

    /// A → B → C while A's save is delayed, then the switch succeeds: Back from C goes to A, not to the unshown B.
    func testRapidSwitchesThatFinishSkipTheUnshownPage() {
        let navigation = Navigation()
        open("a", in: navigation)
        navigation.select("b")
        navigation.select("c")
        navigation.pageShown("c")
        XCTAssertEqual(navigation.route, .page("c"))
        XCTAssertEqual(navigation.backStack, [.home, .page("a")])
        XCTAssertEqual(navigation.forwardStack, [])
        navigation.goBack()
        XCTAssertEqual(navigation.route, .page("a"))
    }

    /// A → B → A while A cannot be left yet: A is shown again with its own history.
    func testAskingForTheShownPageDuringASwitchRestoresIt() {
        let navigation = Navigation()
        open("a", in: navigation)
        navigation.select("b")
        navigation.select("a")
        XCTAssertEqual(navigation.route, .page("a"))
        XCTAssertEqual(navigation.backStack, [.home])
        XCTAssertEqual(navigation.forwardStack, [])
    }

    func testARemovedPageLeavesTheHistoryAndTheDetailColumn() {
        let navigation = Navigation()
        open("a", in: navigation)
        open("b", in: navigation)
        open("a", in: navigation)
        navigation.forget("a")
        XCTAssertEqual(navigation.route, .home)
        XCTAssertEqual(navigation.backStack, [.home, .page("b")], "Back must not lead to the removed page")
        navigation.goBack()
        XCTAssertEqual(navigation.route, .page("b"))
    }

    func testOnSelectReportsShownPagesOnly() async {
        let navigation = Navigation()
        var shown: [PageID] = []
        navigation.onSelect = { shown.append($0) }
        open("a", in: navigation)
        navigation.show(.graph)
        await settle()
        navigation.goBack()
        XCTAssertEqual(shown, ["a", "a"])
    }

    func testLastPageIDIsTheOpenPageOrTheLastPageInBack() async {
        let navigation = Navigation()
        XCTAssertNil(navigation.lastPageID)
        open("a", in: navigation)
        navigation.show(.graph)
        await settle()
        XCTAssertNil(navigation.selectedID)
        XCTAssertEqual(navigation.lastPageID, "a", "the local graph centers on the page shown before it")
    }

    /// The toolbar's graph button pressed twice from a page returns to that page, as Back would.
    func testTheGraphButtonPressedAgainReturnsToThePage() async {
        let navigation = Navigation()
        open("a", in: navigation)
        navigation.toggleGraph()
        await settle()
        XCTAssertEqual(navigation.route, .graph)
        navigation.toggleGraph()
        XCTAssertEqual(navigation.route, .page("a"))
        XCTAssertEqual(navigation.backStack, [.home])
        XCTAssertEqual(navigation.forwardStack, [.graph])
    }

    /// From the graph reached through Home, the button opens the page shown last; with none, Home.
    func testTheGraphButtonFromTheGraphOpensTheLastPageOrHome() async {
        let navigation = Navigation()
        navigation.toggleGraph()
        navigation.toggleGraph()
        XCTAssertEqual(navigation.route, .home)

        open("a", in: navigation)
        navigation.show(.home)
        await settle()
        navigation.toggleGraph()
        navigation.toggleGraph()
        XCTAssertEqual(navigation.route, .page("a"))
    }
}
