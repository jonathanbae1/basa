import AppKit
import XCTest
@testable import Basa

/// Which input means Back or Forward: the mouse side buttons, ⌘[ ⌘], and the trackpad swipes with natural scrolling on
/// and off. The decisions are pure functions, so no event is posted.
final class NavigationInputTests: XCTestCase {
    func testSideButtonsAreBackAndForward() {
        XCTAssertEqual(NavigationInput.direction(forOtherMouseButton: 3), .back)
        XCTAssertEqual(NavigationInput.direction(forOtherMouseButton: 4), .forward)
        // left, right, middle and the buttons past the side ones belong to the page
        for button in [0, 1, 2, 5, 6] {
            XCTAssertNil(NavigationInput.direction(forOtherMouseButton: button), "button \(button)")
        }
    }

    func testCommandBracketsAreBackAndForwardOnlyWithoutOtherModifiers() {
        XCTAssertEqual(NavigationInput.direction(forKeyEquivalent: "[", modifierFlags: [.command]), .back)
        XCTAssertEqual(NavigationInput.direction(forKeyEquivalent: "]", modifierFlags: [.command]), .forward)
        // a key press carries more flags than the four that matter
        XCTAssertEqual(NavigationInput.direction(forKeyEquivalent: "[", modifierFlags: [.command, .capsLock, .function]), .back)
        XCTAssertNil(NavigationInput.direction(forKeyEquivalent: "[", modifierFlags: []))
        XCTAssertNil(NavigationInput.direction(forKeyEquivalent: "[", modifierFlags: [.command, .shift]), "⌘⇧[ is another shortcut")
        XCTAssertNil(NavigationInput.direction(forKeyEquivalent: "]", modifierFlags: [.command, .option]))
        XCTAssertNil(NavigationInput.direction(forKeyEquivalent: "]", modifierFlags: [.control]))
        XCTAssertNil(NavigationInput.direction(forKeyEquivalent: "k", modifierFlags: [.command]))
        XCTAssertNil(NavigationInput.direction(forKeyEquivalent: nil, modifierFlags: [.command]))
    }

    func testCommandShiftTIsReopenTabAndCommandTIsNot() {
        XCTAssertTrue(NavigationInput.isReopenTab("T", modifierFlags: [.command, .shift]))
        XCTAssertTrue(NavigationInput.isReopenTab("t", modifierFlags: [.command, .shift, .capsLock]))
        XCTAssertFalse(NavigationInput.isReopenTab("t", modifierFlags: [.command]), "⌘T is New Tab")
        XCTAssertFalse(NavigationInput.isReopenTab("t", modifierFlags: [.command, .shift, .option]))
        XCTAssertFalse(NavigationInput.isReopenTab("y", modifierFlags: [.command, .shift]))
        XCTAssertFalse(NavigationInput.isReopenTab(nil, modifierFlags: [.command, .shift]))
    }

    func testFingersToTheRightGoBackWithNaturalScrolling() {
        XCTAssertEqual(NavigationInput.direction(forScrollingDeltaX: 14, directionInvertedFromDevice: true), .back)
        XCTAssertEqual(NavigationInput.direction(forScrollingDeltaX: -14, directionInvertedFromDevice: true), .forward)
    }

    func testFingersToTheRightGoBackWithoutNaturalScrolling() {
        // the content moves the other way, so the delta has the opposite sign for the same finger movement
        XCTAssertEqual(NavigationInput.direction(forScrollingDeltaX: -14, directionInvertedFromDevice: false), .back)
        XCTAssertEqual(NavigationInput.direction(forScrollingDeltaX: 14, directionInvertedFromDevice: false), .forward)
        XCTAssertNil(NavigationInput.direction(forScrollingDeltaX: 0, directionInvertedFromDevice: false))
    }

    private func decision(
        phase: NSEvent.Phase = .began,
        momentum: NSEvent.Phase = [],
        precise: Bool = true,
        dx: CGFloat,
        dy: CGFloat,
        natural: Bool = true
    ) -> ScrollSwipeDecision {
        NavigationInput.scrollSwipe(
            phase: phase,
            momentumPhase: momentum,
            hasPreciseScrollingDeltas: precise,
            deltaX: dx,
            deltaY: dy,
            directionInvertedFromDevice: natural
        )
    }

    func testHorizontalScrollStartsASwipeInTheFingersDirection() {
        XCTAssertEqual(decision(dx: 9, dy: 1), .start(.back))
        XCTAssertEqual(decision(dx: -9, dy: 1), .start(.forward))
        XCTAssertEqual(decision(dx: 9, dy: 1, natural: false), .start(.forward))
        XCTAssertEqual(decision(dx: -9, dy: 1, natural: false), .start(.back))
    }

    func testMostlyVerticalScrollsAreNotSwipes() {
        XCTAssertEqual(decision(dx: 2, dy: 30), .ignore)
        XCTAssertEqual(decision(dx: 0, dy: 12), .ignore)
        // a diagonal drag keeps scrolling the page: the horizontal part must dominate clearly
        XCTAssertEqual(decision(dx: 10, dy: 8), .ignore)
        XCTAssertEqual(decision(dx: 10, dy: 5), .start(.back))
    }

    func testOnlyTheOpeningEventsOfAGestureCanStartASwipe() {
        XCTAssertEqual(decision(phase: .began, dx: 9, dy: 0), .start(.back))
        XCTAssertEqual(decision(phase: .changed, dx: 9, dy: 0), .start(.back))
        for phase: NSEvent.Phase in [.mayBegin, .stationary, .ended, .cancelled, []] {
            XCTAssertEqual(decision(phase: phase, dx: 9, dy: 0), .ignore, "phase \(phase)")
        }
    }

    func testMomentumAndWheelEventsAreNotSwipes() {
        XCTAssertEqual(decision(phase: [], momentum: .began, dx: 9, dy: 0), .ignore)
        XCTAssertEqual(decision(phase: .changed, momentum: .changed, dx: 9, dy: 0), .ignore)
        XCTAssertEqual(decision(precise: false, dx: 9, dy: 0), .ignore, "a tilting wheel has no precise deltas")
    }

    func testAnOpeningEventWithoutMovementWaitsForTheNextOne() {
        XCTAssertEqual(decision(phase: .began, dx: 0, dy: 0), .undecided)
        XCTAssertEqual(decision(phase: .mayBegin, dx: 0, dy: 0), .ignore)
    }

    func testThreeFingerSwipeEventFollowsTheDocumentedSigns() {
        XCTAssertEqual(NavigationInput.direction(forSwipeEventDeltaX: -1), .back, "-1 is a swipe to the right")
        XCTAssertEqual(NavigationInput.direction(forSwipeEventDeltaX: 1), .forward, "1 is a swipe to the left")
        XCTAssertNil(NavigationInput.direction(forSwipeEventDeltaX: 0), "a vertical swipe")
    }

    func testASwipeCommitsOnlyWhenItsAnimationEndsAtAFullPage() {
        XCTAssertTrue(NavigationInput.swipeCommits(gestureAmount: 1, isComplete: true))
        XCTAssertTrue(NavigationInput.swipeCommits(gestureAmount: -1, isComplete: true))
        XCTAssertFalse(NavigationInput.swipeCommits(gestureAmount: 0, isComplete: true), "let go too early: back to 0")
        XCTAssertFalse(NavigationInput.swipeCommits(gestureAmount: 0.6, isComplete: false), "still following the fingers")
        XCTAssertFalse(NavigationInput.swipeCommits(gestureAmount: 1, isComplete: false))
    }

    func testTheSameGestureIsNotCountedTwice() {
        XCTAssertFalse(NavigationInput.isRepeatedSwipe(lastNavigation: nil, now: 100))
        XCTAssertTrue(NavigationInput.isRepeatedSwipe(lastNavigation: 100, now: 100.2))
        XCTAssertFalse(NavigationInput.isRepeatedSwipe(lastNavigation: 100, now: 101))
    }
}

/// The slide that follows a swipe: its progress and the moment it is known to commit, where each layer stands, and
/// which image sits under the page that leaves. Pure values, so no window or event is needed.
final class SwipeSlideTests: XCTestCase {
    private func feed(_ tracker: inout SwipeTracker, _ amounts: [CGFloat], released: Bool = false) -> [SwipeTracker.Outcome?] {
        amounts.map { tracker.update(gestureAmount: $0, released: released, isComplete: false) }
    }

    func testProgressFollowsTheFingersWhateverTheSignOfTheAmount() {
        var positive = SwipeTracker()
        _ = feed(&positive, [0.2, 0.5])
        XCTAssertEqual(positive.progress, 0.5, accuracy: 0.0001)
        var negative = SwipeTracker()
        _ = feed(&negative, [-0.2, -0.5])
        XCTAssertEqual(negative.progress, 0.5, accuracy: 0.0001)
        // turning back past the start does not slide the page the other way
        _ = feed(&negative, [-0.1, 0.1])
        XCTAssertEqual(negative.progress, 0)
    }

    func testNothingIsDecidedWhileTheFingersAreDown() {
        var tracker = SwipeTracker()
        XCTAssertEqual(feed(&tracker, [0.1, 0.4, 0.8, 0.95]), [nil, nil, nil, nil])
        XCTAssertNil(tracker.outcome)
    }

    func testALiftThatAnimatesToAFullPageCommitsBeforeTheAnimationEnds() {
        var tracker = SwipeTracker()
        _ = feed(&tracker, [0.2, 0.35])
        // the first sample after the lift is not enough, the second one shows the direction
        XCTAssertEqual(feed(&tracker, [0.4, 0.55], released: true), [nil, .commit])
        XCTAssertEqual(tracker.outcome, .commit)
        // it is reported once
        XCTAssertNil(tracker.update(gestureAmount: 1, released: true, isComplete: true))
    }

    func testALiftThatAnimatesBackCancelsBeforeTheAnimationEnds() {
        var tracker = SwipeTracker()
        _ = feed(&tracker, [-0.2, -0.3])
        XCTAssertEqual(feed(&tracker, [-0.28, -0.2], released: true), [nil, .cancel])
    }

    func testAPageThatHasSlidAllTheWayCommitsAtTheLift() {
        var tracker = SwipeTracker()
        XCTAssertEqual(feed(&tracker, [0.9995], released: true), [.commit])
    }

    func testAnAnimationThatShowsNoDirectionIsDecidedWhenItCompletes() {
        var committed = SwipeTracker()
        _ = feed(&committed, [0.5])
        XCTAssertEqual(feed(&committed, [0.5, 0.5, 0.5], released: true), [nil, nil, nil])
        XCTAssertEqual(committed.update(gestureAmount: 1, released: true, isComplete: true), .commit)

        var cancelled = SwipeTracker()
        _ = feed(&cancelled, [0.5])
        XCTAssertEqual(cancelled.update(gestureAmount: 0, released: true, isComplete: true), .cancel)
    }

    func testOnceTheFingersAreUpLaterSamplesCountAsReleased() {
        var tracker = SwipeTracker()
        _ = feed(&tracker, [0.3])
        XCTAssertNil(tracker.update(gestureAmount: 0.35, released: true, isComplete: false))
        // a sample that carries the phase of the drag again is still the animation's
        XCTAssertEqual(tracker.update(gestureAmount: 0.5, released: false, isComplete: false), .commit)
    }

    func testTheLeavingPageFollowsTheFingersAndTheOneUnderneathTrailsIt() {
        let width: CGFloat = 800
        let rest = SwipeMotion.layout(direction: .back, progress: 0, width: width, reduceMotion: false)
        XCTAssertEqual(rest.currentOffset, 0)
        XCTAssertEqual(rest.destinationOffset, -SwipeMotion.parallax * width, accuracy: 0.0001)
        XCTAssertEqual(rest.shadowOpacity, 0)

        let half = SwipeMotion.layout(direction: .back, progress: 0.5, width: width, reduceMotion: false)
        XCTAssertEqual(half.currentOffset, 400, accuracy: 0.0001, "Back: the page follows the fingers to the right")
        XCTAssertEqual(half.destinationOffset, -0.5 * SwipeMotion.parallax * width, accuracy: 0.0001)
        XCTAssertGreaterThan(half.shadowOpacity, 0)
        XCTAssertGreaterThan(half.destinationDim, 0)

        let done = SwipeMotion.layout(direction: .back, progress: 1, width: width, reduceMotion: false)
        XCTAssertEqual(done.currentOffset, width)
        XCTAssertEqual(done.destinationOffset, 0, accuracy: 0.0001)
        XCTAssertEqual(done.shadowOpacity, 0, accuracy: 0.0001)
        XCTAssertEqual(done.destinationDim, 0, accuracy: 0.0001)
    }

    func testForwardMirrorsBack() {
        let back = SwipeMotion.layout(direction: .back, progress: 0.3, width: 500, reduceMotion: false)
        let forward = SwipeMotion.layout(direction: .forward, progress: 0.3, width: 500, reduceMotion: false)
        XCTAssertEqual(forward.currentOffset, -back.currentOffset, accuracy: 0.0001)
        XCTAssertEqual(forward.destinationOffset, -back.destinationOffset, accuracy: 0.0001)
        XCTAssertEqual(forward.shadowOpacity, back.shadowOpacity, accuracy: 0.0001)
    }

    func testProgressOutsideTheRangeIsClamped() {
        let over = SwipeMotion.layout(direction: .back, progress: 1.4, width: 300, reduceMotion: false)
        XCTAssertEqual(over.currentOffset, 300)
        let under = SwipeMotion.layout(direction: .forward, progress: -0.2, width: 300, reduceMotion: false)
        XCTAssertEqual(under.currentOffset, 0)
    }

    func testReduceMotionFadesTheLeavingPageInPlace() {
        for direction in [NavigationDirection.back, .forward] {
            let start = SwipeMotion.layout(direction: direction, progress: 0, width: 800, reduceMotion: true)
            XCTAssertEqual(start, SwipeLayout(currentOffset: 0, destinationOffset: 0, currentAlpha: 1, shadowOpacity: 0, destinationDim: 0))
            let middle = SwipeMotion.layout(direction: direction, progress: 0.25, width: 800, reduceMotion: true)
            XCTAssertEqual(middle.currentOffset, 0)
            XCTAssertEqual(middle.destinationOffset, 0)
            XCTAssertEqual(middle.currentAlpha, 0.75, accuracy: 0.0001)
            XCTAssertEqual(SwipeMotion.layout(direction: direction, progress: 1, width: 800, reduceMotion: true).currentAlpha, 0)
        }
    }

    func testTheTimedSlideEasesOutBetweenItsEnds() {
        XCTAssertEqual(SwipeMotion.eased(0), 0)
        XCTAssertEqual(SwipeMotion.eased(1), 1)
        XCTAssertGreaterThan(SwipeMotion.eased(0.5), 0.5, "fast first, slow at the end")
        XCTAssertEqual(SwipeMotion.eased(2), 1)
        XCTAssertEqual(SwipeMotion.slideDuration, 0.18, accuracy: 0.0001)
    }

    func testTheDestinationIsTheCachedImageOfTheRouteWhenItFitsTheColumn() {
        let cached = "page a"
        XCTAssertEqual(SwipeDestination.resolve(cached: cached, fits: true, title: "A"), .snapshot("page a"))
        XCTAssertEqual(SwipeDestination.resolve(cached: cached, fits: false, title: "A"), .placeholder(title: "A"), "the window was resized since")
        XCTAssertEqual(SwipeDestination<String>.resolve(cached: nil, fits: false, title: "Home"), .placeholder(title: "Home"))
    }

    func testAnImageFitsTheColumnWithinOnePoint() {
        XCTAssertTrue(SwipeMotion.fits(CGSize(width: 900, height: 600), in: CGSize(width: 900.5, height: 599.5)))
        XCTAssertFalse(SwipeMotion.fits(CGSize(width: 900, height: 600), in: CGSize(width: 880, height: 600)))
        XCTAssertFalse(SwipeMotion.fits(CGSize(width: 900, height: 600), in: CGSize(width: 900, height: 560)))
    }

    func testTheCacheKeepsOneImagePerTabAndRoute() {
        let first = UUID()
        let second = UUID()
        var cache = SwipeSnapshotCache<String>(capacity: 4)
        cache.store("a in first", tab: first, route: .page("a"))
        cache.store("a in second", tab: second, route: .page("a"))
        cache.store("home in first", tab: first, route: .home)
        XCTAssertEqual(cache.snapshot(tab: first, route: .page("a")), "a in first")
        XCTAssertEqual(cache.snapshot(tab: second, route: .page("a")), "a in second")
        XCTAssertNil(cache.snapshot(tab: second, route: .home))
        cache.store("a again", tab: first, route: .page("a"))
        XCTAssertEqual(cache.snapshot(tab: first, route: .page("a")), "a again")
    }

    func testTheCacheDropsTheLeastRecentlyStoredImageWhenFull() {
        let tab = UUID()
        var cache = SwipeSnapshotCache<Int>(capacity: 2)
        cache.store(1, tab: tab, route: .page("a"))
        cache.store(2, tab: tab, route: .page("b"))
        cache.store(10, tab: tab, route: .page("a"))
        cache.store(3, tab: tab, route: .page("c"))
        XCTAssertNil(cache.snapshot(tab: tab, route: .page("b")))
        XCTAssertEqual(cache.snapshot(tab: tab, route: .page("a")), 10)
        XCTAssertEqual(cache.snapshot(tab: tab, route: .page("c")), 3)
    }
}

/// Back and Forward expose the routes they lead to, which the slide shows underneath the page that leaves.
@MainActor
final class NavigationTargetTests: XCTestCase {
    func testBackAndForwardTargetsAreTheRoutesTheyMoveTo() {
        let navigation = Navigation(route: .home)
        XCTAssertNil(navigation.backTarget)
        XCTAssertNil(navigation.forwardTarget)
        navigation.select("a")
        navigation.pageShown("a")
        navigation.select("b")
        navigation.pageShown("b")
        XCTAssertEqual(navigation.backTarget, .page("a"))
        XCTAssertNil(navigation.forwardTarget)
        navigation.goBack()
        navigation.pageShown("a")
        XCTAssertEqual(navigation.backTarget, .home)
        XCTAssertEqual(navigation.forwardTarget, .page("b"))
    }
}

/// Back and Forward return to a page where it was left, and only they do: the history keeps where each page was left, and
/// the page view takes it once when a Back or Forward has led to the page.
@MainActor
final class NavigationViewStateTests: XCTestCase {
    private let halfway = PageViewState(scrollTop: 1200, selection: 14...20)

    private func history() -> Navigation {
        let navigation = Navigation(route: .home)
        for id in ["a", "b"] {
            navigation.select(id)
            navigation.pageShown(id)
        }
        return navigation
    }

    func testBackReturnsToWhereThePageWasLeft() {
        let navigation = history()
        navigation.saveViewState(halfway, of: "a")
        navigation.goBack()
        XCTAssertEqual(navigation.takeViewState(for: "a"), halfway)
    }

    func testForwardReturnsToWhereThePageWasLeft() {
        let navigation = history()
        navigation.goBack()
        navigation.pageShown("a")
        navigation.saveViewState(halfway, of: "b")
        navigation.goForward()
        XCTAssertEqual(navigation.takeViewState(for: "b"), halfway)
    }

    func testTheViewStateIsTakenOnce() {
        let navigation = history()
        navigation.saveViewState(halfway, of: "a")
        navigation.goBack()
        XCTAssertNotNil(navigation.takeViewState(for: "a"))
        XCTAssertNil(navigation.takeViewState(for: "a"), "a later open of the page is no Back")
    }

    func testALinkOrTheSidebarOpensThePageAtItsTop() {
        let navigation = history()
        navigation.saveViewState(halfway, of: "a")
        navigation.select("a")
        XCTAssertNil(navigation.takeViewState(for: "a"))
    }

    func testAPageThatBackDidNotLeadToGetsNothing() {
        let navigation = history()
        navigation.saveViewState(halfway, of: "a")
        navigation.saveViewState(PageViewState(scrollTop: 5), of: "b")
        navigation.goBack()
        XCTAssertNil(navigation.takeViewState(for: "b"))
        XCTAssertNotNil(navigation.takeViewState(for: "a"), "and the one it did lead to is still waiting")
    }

    func testAPageNeverLeftHasNothingToRestore() {
        let navigation = history()
        navigation.goBack()
        XCTAssertNil(navigation.takeViewState(for: "a"))
    }

    func testANewNavigationBeforeTheViewTakesItDropsTheRequest() {
        let navigation = history()
        navigation.saveViewState(halfway, of: "a")
        navigation.goBack()
        navigation.select("c")
        XCTAssertNil(navigation.takeViewState(for: "a"))
    }

    func testACancelledSwitchLeavesNothingToRestore() {
        let navigation = history()
        navigation.saveViewState(halfway, of: "a")
        navigation.goBack()
        navigation.revert(to: "b")
        XCTAssertNil(navigation.takeViewState(for: "a"))
    }

    func testAPageGoneFromTheVaultKeepsNoViewState() {
        let navigation = history()
        navigation.saveViewState(halfway, of: "a")
        navigation.forget("a")
        navigation.goBack()
        XCTAssertNil(navigation.takeViewState(for: "a"))
    }

    func testTheLatestLeaveOfAPageWins() {
        let navigation = history()
        navigation.saveViewState(PageViewState(scrollTop: 10), of: "a")
        navigation.saveViewState(halfway, of: "a")
        navigation.goBack()
        XCTAssertEqual(navigation.takeViewState(for: "a"), halfway)
    }

    func testTheLeastRecentlyLeftPageGoesFirstWhenTheTableIsFull() {
        let navigation = Navigation(route: .home)
        for index in 0...Navigation.viewStateLimit {
            navigation.saveViewState(PageViewState(scrollTop: Double(index)), of: "page\(index)")
        }
        // go Back to a page whose place was kept, and to the one whose place was dropped
        for id in ["page0", "page\(Navigation.viewStateLimit)", "other"] {
            navigation.select(id)
            navigation.pageShown(id)
        }
        navigation.goBack()
        XCTAssertNotNil(navigation.takeViewState(for: "page\(Navigation.viewStateLimit)"), "the last one saved is kept")
        navigation.goBack()
        XCTAssertNil(navigation.takeViewState(for: "page0"), "the first one saved was dropped")
    }

    func testOpeningAnotherVaultForgetsEveryViewState() {
        let navigation = history()
        navigation.saveViewState(halfway, of: "a")
        navigation.reset()
        navigation.select("a")
        navigation.pageShown("a")
        navigation.select("b")
        navigation.pageShown("b")
        navigation.goBack()
        XCTAssertNil(navigation.takeViewState(for: "a"))
    }
}

/// The view state as the editor reports it in the reply to a flush and as the host sends it back in `loadPage`.
final class PageViewStateTests: XCTestCase {
    func testAFlushReplyViewIsParsed() {
        let view = PageViewState(reply: ["scrollTop": 812, "selection": ["from": 4, "to": 9]] as [String: Any])
        XCTAssertEqual(view, PageViewState(scrollTop: 812, selection: 4...9))
        XCTAssertEqual(PageViewState(reply: ["scrollTop": 0.5, "selection": NSNull()] as [String: Any]), PageViewState(scrollTop: 0.5))
    }

    func testAMalformedViewIsRefused() {
        XCTAssertNil(PageViewState(reply: nil))
        XCTAssertNil(PageViewState(reply: ["selection": ["from": 1, "to": 2]] as [String: Any]))
        XCTAssertNil(PageViewState(reply: ["scrollTop": -1] as [String: Any]))
        XCTAssertNil(PageViewState(reply: ["scrollTop": "far"] as [String: Any]))
        // a selection that does not make sense is dropped and the scroll position stays
        XCTAssertEqual(PageViewState(reply: ["scrollTop": 7, "selection": ["from": 9, "to": 4]] as [String: Any]), PageViewState(scrollTop: 7))
    }

    func testTheLoadPageRestoreCarriesTheScrollOffsetAndTheSelection() {
        XCTAssertEqual(PageViewState(scrollTop: 300).message as NSDictionary, ["scrollTop": 300.0] as NSDictionary)
        XCTAssertEqual(PageViewState(scrollTop: 300, selection: 2...5).message as NSDictionary,
                       ["scrollTop": 300.0, "selection": ["from": 2, "to": 5]] as NSDictionary)
    }
}

/// What the page edit flow does with the view state: it remembers the last one the editor reported, so that a leave hands
/// it to the history, and it sends the one to restore with the page it reads again from the core.
@MainActor
final class PageViewStateFlowTests: XCTestCase {
    private var link: FakeLink!
    private var flow: PageEditFlow!

    override func setUp() async throws {
        link = FakeLink()
        flow = PageEditFlow(pageID: "p", editing: ScriptedEditing(), link: link)
    }

    func testLoadPageCarriesTheRestoreOfABackOrForward() async throws {
        try await flow.start(leading: [], restore: PageViewState(scrollTop: 640, selection: 3...3))
        let load = try XCTUnwrap(link.delivered.last)
        XCTAssertEqual(load["type"] as? String, "loadPage")
        XCTAssertEqual(load["restore"] as? NSDictionary, ["scrollTop": 640.0, "selection": ["from": 3, "to": 3]] as NSDictionary)
    }

    func testLoadPageOfAnyOtherOpenHasNoRestore() async throws {
        try await flow.start(leading: [])
        XCTAssertNil(link.delivered.last?["restore"])
    }

    func testThePageIsReadAgainFromTheCoreWhenItIsRestored() async throws {
        let editing = ScriptedEditing()
        flow = PageEditFlow(pageID: "p", editing: editing, link: link)
        try await flow.start(leading: [], restore: PageViewState(scrollTop: 640))
        let log = await editing.log
        XCTAssertEqual(log, ["load"], "the file may have changed since the page was left")
    }

    func testALeaveKeepsTheLastViewTheEditorReported() async throws {
        try await flow.start(leading: [])
        XCTAssertNil(flow.lastView)
        var flushes = 0
        link.script = { json in
            guard json["type"] as? String == "flush" else { return nil }
            flushes += 1
            return ["requestId": NSNull(), "dirty": false, "view": ["scrollTop": Double(flushes) * 100, "selection": NSNull()]] as [String: Any]
        }
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(flow.lastView, PageViewState(scrollTop: 100))
    }

    func testAFlushWithoutAViewKeepsTheEarlierOne() async throws {
        try await flow.start(leading: [])
        link.script = { json in
            guard json["type"] as? String == "flush" else { return nil }
            return ["requestId": NSNull(), "dirty": false, "view": ["scrollTop": 42]] as [String: Any]
        }
        _ = await flow.leave(.windowClose)
        XCTAssertEqual(flow.lastView, PageViewState(scrollTop: 42))
        link.script = nil
        _ = await flow.leave(.windowClose)
        XCTAssertEqual(flow.lastView, PageViewState(scrollTop: 42))
    }
}

/// The overlay's animations are made of samples of `SwipeMotion.layout` along an ease-out, so the pure parts are what the
/// render server plays.
final class SwipeAnimationTests: XCTestCase {
    func testASlideSamplesGoFromRestToTheEndAndNeverBack() {
        let samples = SwipeMotion.progressSamples(from: 0, to: 1)
        XCTAssertEqual(samples.count, SwipeMotion.animationSamples + 1)
        XCTAssertEqual(samples.first, 0)
        XCTAssertEqual(samples.last ?? -1, 1, accuracy: 0.000001)
        XCTAssertEqual(samples, samples.sorted(), "an ease-out never turns back")
    }

    func testAReleaseStartsWhereTheFingersLeftThePage() {
        let toEnd = SwipeMotion.progressSamples(from: 0.4, to: 1)
        XCTAssertEqual(toEnd.first, 0.4)
        XCTAssertEqual(toEnd.last ?? -1, 1, accuracy: 0.000001)
        let back = SwipeMotion.progressSamples(from: 0.4, to: 0)
        XCTAssertEqual(back.first, 0.4)
        XCTAssertEqual(back.last ?? 1, 0, accuracy: 0.000001)
        XCTAssertEqual(back, back.sorted(by: >))
    }

    func testAReleaseTakesTheShareOfTheTimeThatIsLeftToTravel() {
        XCTAssertEqual(SwipeMotion.releaseTime(from: 0, to: 1), SwipeMotion.releaseDuration, accuracy: 0.0001)
        XCTAssertEqual(SwipeMotion.releaseTime(from: 0.5, to: 1), SwipeMotion.releaseDuration / 2, accuracy: 0.0001)
        XCTAssertEqual(SwipeMotion.releaseTime(from: 0.99, to: 1), SwipeMotion.minimumReleaseDuration, accuracy: 0.0001,
                       "a page that is almost there does not snap")
    }
}
