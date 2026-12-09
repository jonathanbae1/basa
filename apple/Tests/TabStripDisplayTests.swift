import SwiftUI
import XCTest
@testable import Basa

/// The tab strip's opening and closing animation: the state machine of the tabs it draws.
final class TabStripDisplayTests: XCTestCase {
    private struct Item: Identifiable, Equatable { var id: Int }

    private func display(_ ids: [Int]) -> TabStripDisplay<Item> {
        var display = TabStripDisplay<Item>()
        display.reconcile(with: ids.map(Item.init), animated: false)
        return display
    }

    private func ids(_ display: TabStripDisplay<Item>) -> [Int] { display.entries.map(\.id) }
    private func phases(_ display: TabStripDisplay<Item>) -> [TabStripDisplay<Item>.Phase] { display.entries.map(\.phase) }

    func testANewTabIsDrawnAtZeroWidthUntilItHasAppeared() {
        var display = display([1, 2])
        display.reconcile(with: [1, 3, 2].map(Item.init), animated: true)
        XCTAssertEqual(ids(display), [1, 3, 2])
        XCTAssertEqual(phases(display), [.steady, .entering, .steady])
        XCTAssertEqual(display.gapsBefore, [false, false, true], "an entering tab brings no gap yet")
        display.settle(3)
        XCTAssertEqual(phases(display), [.steady, .steady, .steady])
        XCTAssertEqual(display.gapsBefore, [false, true, true])
    }

    func testAClosingTabStaysAtItsPlaceUntilRemoved() {
        var display = display([1, 2, 3])
        display.reconcile(with: [1, 3].map(Item.init), animated: true)
        XCTAssertEqual(ids(display), [1, 2, 3], "tab 2 shrinks where it was while tab 3 slides over")
        XCTAssertEqual(phases(display), [.steady, .leaving, .steady])
        XCTAssertEqual(display.leavingIDs, [2])
        XCTAssertEqual(display.gapsBefore, [false, false, true], "the closing tab has no gap: removing it does not shift the others")
        display.remove(2)
        XCTAssertEqual(ids(display), [1, 3])
    }

    func testTheFirstTabClosingStaysFirstAndTheNextOneTakesNoGap() {
        var display = display([1, 2])
        display.reconcile(with: [Item(id: 2)], animated: true)
        XCTAssertEqual(ids(display), [1, 2])
        XCTAssertEqual(display.gapsBefore, [false, false])
    }

    func testSeveralTabsClosingAtOnceKeepTheirOrder() {
        var display = display([1, 2, 3, 4])
        display.reconcile(with: [Item(id: 1), Item(id: 4)], animated: true)
        XCTAssertEqual(ids(display), [1, 2, 3, 4])
        XCTAssertEqual(display.leavingIDs, [2, 3])
    }

    func testATabThatClosesWhileAnotherIsStillClosingKeepsBothAtTheirPlaces() {
        var display = display([1, 2, 3])
        display.reconcile(with: [1, 3].map(Item.init), animated: true)
        display.reconcile(with: [Item(id: 3)], animated: true)
        XCTAssertEqual(ids(display), [1, 2, 3])
        XCTAssertEqual(display.leavingIDs, [1, 2])
        display.remove(1)
        display.remove(2)
        XCTAssertEqual(ids(display), [3])
    }

    func testReconcilingTheSameTabsAgainChangesNothing() {
        var display = display([1, 2])
        display.reconcile(with: [1, 3, 2].map(Item.init), animated: true)
        display.reconcile(with: [1, 3, 2].map(Item.init), animated: true)
        XCTAssertEqual(phases(display), [.steady, .entering, .steady], "a body that runs twice does not settle or restart it")
        display.settle(3)
        display.reconcile(with: [1, 3, 2].map(Item.init), animated: true)
        XCTAssertEqual(phases(display), [.steady, .steady, .steady])
    }

    func testATabClosedBeforeItAppearedLeavesWithoutGrowing() {
        var display = display([1])
        display.reconcile(with: [1, 2].map(Item.init), animated: true)
        display.reconcile(with: [Item(id: 1)], animated: true)
        XCTAssertEqual(phases(display), [.steady, .leaving])
        display.settle(2)
        XCTAssertEqual(phases(display), [.steady, .leaving], "a closing tab does not grow")
    }

    func testWithoutAnimationATabAppearsAndGoesAtOnce() {
        var display = display([1, 2])
        display.reconcile(with: [1, 3].map(Item.init), animated: false)
        XCTAssertEqual(ids(display), [1, 3])
        XCTAssertEqual(phases(display), [.steady, .steady])
    }

    func testReduceMotionDropsTheTabsStillClosing() {
        var display = display([1, 2, 3])
        display.reconcile(with: [1, 3].map(Item.init), animated: true)
        display.reconcile(with: [1, 3].map(Item.init), animated: false)
        XCTAssertEqual(ids(display), [1, 3])
    }

    func testRemoveLeavesATabThatIsOpen() {
        var display = display([1, 2])
        display.remove(2)
        XCTAssertEqual(ids(display), [1, 2])
    }

    func testReduceMotionHasNoAnimationAndOtherwiseEasesOutInUnder200Milliseconds() {
        XCTAssertNil(TabMotion.animation(reduceMotion: true))
        XCTAssertNotNil(TabMotion.animation(reduceMotion: false))
        XCTAssertGreaterThanOrEqual(TabMotion.duration, 0.15)
        XCTAssertLessThanOrEqual(TabMotion.duration, 0.2)
    }
}
