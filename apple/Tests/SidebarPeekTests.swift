import XCTest
import SwiftUI
@testable import Basa

/// The peek at a hidden sidebar: the state machine alone, without timers or a window.
final class SidebarPeekTests: XCTestCase {
    private let free = SidebarPeek.Pointer()

    private func hiddenPeek() -> SidebarPeek {
        var peek = SidebarPeek()
        peek.send(.sidebarHidden(true))
        return peek
    }

    private func shownPeek() -> SidebarPeek {
        var peek = hiddenPeek()
        peek.send(.edgeEntered(free))
        XCTAssertEqual(peek.send(.dwellElapsed(free)), .startWatching)
        return peek
    }

    func testDockedSidebarIgnoresTheEdge() {
        var peek = SidebarPeek()
        XCTAssertEqual(peek.send(.edgeEntered(free)), .none)
        XCTAssertEqual(peek.send(.dwellElapsed(free)), .none)
        XCTAssertEqual(peek.phase, .docked)
    }

    func testEdgeThenDwellShowsThePanel() {
        var peek = hiddenPeek()
        XCTAssertEqual(peek.phase, .hidden)
        XCTAssertEqual(peek.send(.edgeEntered(free)), .startDwell)
        XCTAssertEqual(peek.phase, .dwelling)
        peek.send(.dwellElapsed(free))
        XCTAssertEqual(peek.phase, .shown)
    }

    func testLeavingTheEdgeBeforeTheDwellEndsCancelsIt() {
        var peek = hiddenPeek()
        peek.send(.edgeEntered(free))
        XCTAssertEqual(peek.send(.edgeExited), .cancelDwell)
        XCTAssertEqual(peek.phase, .hidden)
        // a dwell timer that fired anyway finds nothing to show
        peek.send(.dwellElapsed(free))
        XCTAssertEqual(peek.phase, .hidden)
    }

    func testAMouseButtonDownSuppressesThePeekAtTheEdgeAndAtTheEndOfTheDwell() {
        var peek = hiddenPeek()
        let dragging = SidebarPeek.Pointer(buttonsDown: true)
        XCTAssertEqual(peek.send(.edgeEntered(dragging)), .none)
        XCTAssertEqual(peek.phase, .hidden)
        // pressed during the dwell
        peek.send(.edgeEntered(free))
        peek.send(.dwellElapsed(dragging))
        XCTAssertEqual(peek.phase, .hidden)
    }

    func testFullScreenTopBandSuppressesThePeek() {
        var peek = hiddenPeek()
        let towardsMenuBar = SidebarPeek.Pointer(inFullScreenTopBand: true)
        XCTAssertEqual(peek.send(.edgeEntered(towardsMenuBar)), .none)
        peek.send(.edgeEntered(free))
        peek.send(.dwellElapsed(towardsMenuBar))
        XCTAssertEqual(peek.phase, .hidden)
    }

    func testPointerLeavingThePanelHidesIt() {
        var peek = shownPeek()
        XCTAssertEqual(peek.send(.pointerOutsidePanel(free)), .stopWatching)
        XCTAssertEqual(peek.phase, .hidden)
    }

    func testPointerOutsideThePanelDuringADragOrWithAMenuOpenKeepsIt() {
        for busy in [SidebarPeek.Pointer(buttonsDown: true), SidebarPeek.Pointer(menuOpen: true)] {
            var peek = shownPeek()
            XCTAssertEqual(peek.send(.pointerOutsidePanel(busy)), .none)
            XCTAssertEqual(peek.phase, .shown)
            // the next look, after the drag or the menu ended, finds the pointer still outside
            peek.send(.pointerOutsidePanel(free))
            XCTAssertEqual(peek.phase, .hidden)
        }
    }

    func testAPointerThatLeftTheWindowBeforeTheDwellEndedShowsNothing() {
        var peek = hiddenPeek()
        peek.send(.edgeEntered(free))
        peek.send(.dwellElapsed(SidebarPeek.Pointer(atEdge: false)))
        XCTAssertEqual(peek.phase, .hidden)
    }

    func testEscapeAndAChoiceHideThePanel() {
        for event in [SidebarPeek.Event.escape, .picked] {
            var peek = shownPeek()
            XCTAssertEqual(peek.send(event), .stopWatching)
            XCTAssertEqual(peek.phase, .hidden)
        }
        // with nothing shown, neither does anything
        var peek = hiddenPeek()
        peek.send(.escape)
        peek.send(.picked)
        XCTAssertEqual(peek.phase, .hidden)
    }

    func testPinDocksTheSidebar() {
        var peek = shownPeek()
        XCTAssertEqual(peek.send(.pin), .dock)
        XCTAssertEqual(peek.phase, .docked)
        // the column then reports itself shown: still docked
        peek.send(.sidebarHidden(false))
        XCTAssertEqual(peek.phase, .docked)
    }

    func testDockingByOtherMeansEndsAPeekAndADwell() {
        var peek = shownPeek()
        XCTAssertEqual(peek.send(.sidebarHidden(false)), .stopWatching)
        XCTAssertEqual(peek.phase, .docked)
        peek = hiddenPeek()
        peek.send(.edgeEntered(free))
        XCTAssertEqual(peek.send(.sidebarHidden(false)), .cancelDwell)
        XCTAssertEqual(peek.phase, .docked)
    }

    /// The strip is wide enough to hit without being at the edge of the screen, and stays narrow where the traffic lights are.
    func testStripIsWideBelowTheTitlebarAndNarrowInsideIt() {
        let titlebar: CGFloat = 40
        // 15 pt in, in the page's area: a peek
        XCTAssertTrue(SidebarPeek.isInStrip(x: 15, fromTop: 300, titlebarHeight: titlebar))
        XCTAssertTrue(SidebarPeek.isInStrip(x: SidebarPeek.edgeWidth, fromTop: 300, titlebarHeight: titlebar))
        XCTAssertFalse(SidebarPeek.isInStrip(x: SidebarPeek.edgeWidth + 1, fromTop: 300, titlebarHeight: titlebar))
        // the close button is 12 to 26 pt from the edge: the pointer over it, in the title bar, does not peek
        XCTAssertFalse(SidebarPeek.isInStrip(x: 15, fromTop: 20, titlebarHeight: titlebar))
        XCTAssertTrue(SidebarPeek.isInStrip(x: 3, fromTop: 20, titlebarHeight: titlebar))
        // the first point below the title bar is the page's
        XCTAssertTrue(SidebarPeek.isInStrip(x: 15, fromTop: titlebar, titlebarHeight: titlebar))
        // outside the window, to its left, is not
        XCTAssertFalse(SidebarPeek.isInStrip(x: -2, fromTop: 300, titlebarHeight: titlebar))
        // a window with no title bar has the wide strip all the way up
        XCTAssertTrue(SidebarPeek.isInStrip(x: 15, fromTop: 0, titlebarHeight: 0))
    }

    func testHidingTheSidebarWhileItIsPeekedLeavesThePeek() {
        var peek = shownPeek()
        peek.send(.sidebarHidden(true))
        XCTAssertEqual(peek.phase, .shown)
    }
}

/// The panel in a window: Esc, as the keyboard sends it through the application, hides it.
@MainActor
final class SidebarPeekLayerTests: XCTestCase {
    private func spin(_ seconds: Double) {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
    }

    /// Spins until `condition` holds or `timeout` passes; whether it held.
    private func spin(until condition: () -> Bool, timeout: Double = 5) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while !condition(), Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        return condition()
    }

    /// Presses Esc in `window` until the panel hides, or 5 s pass; whether it hid. The key is a shortcut of a button
    /// in the shown panel, which exists only once SwiftUI has drawn the panel, a render after the phase turned `shown`.
    private func pressEscape(in window: NSWindow, hiding peek: SidebarPeekModel) -> Bool {
        spin(until: {
            guard peek.phase != .hidden else { return true }
            let escape = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: "\u{1B}", charactersIgnoringModifiers: "\u{1B}",
                isARepeat: false, keyCode: 53)!
            NSApp.sendEvent(escape)
            return peek.phase == .hidden
        })
    }

    func testEscapeKeyHidesAShownPanel() {
        let peek = SidebarPeekModel()
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: SidebarPeekLayer(peek: peek, width: 280) { Color.clear })
        window.makeKeyAndOrderFront(nil)
        spin(0.1)
        // the pointer stays in the panel, so only the key can end the peek
        peek.pointerLocation = { CGPoint(x: window.frame.minX + 20, y: window.frame.midY) }
        peek.send(.sidebarHidden(true))
        peek.send(.edgeEntered(SidebarPeek.Pointer()))
        peek.send(.dwellElapsed(SidebarPeek.Pointer()))
        XCTAssertTrue(spin(until: { peek.phase == .shown }), "\(peek.phase)")
        XCTAssertTrue(pressEscape(in: window, hiding: peek), "Esc did not hide the panel")
        window.close()
    }

    /// Esc with the pointer still in the edge strip hides the panel for good: the strip stays latched until the pointer leaves
    /// it, and a pointer that comes back peeks again.
    func testEscapeAtTheEdgeDoesNotReopenThePanelUntilThePointerLeavesAndComesBack() {
        let peek = SidebarPeekModel()
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: SidebarPeekLayer(peek: peek, width: 280) { Color.clear })
        window.makeKeyAndOrderFront(nil)
        spin(0.1)
        // The model looks at the pointer on its own loop (50 ms) after a 150 ms dwell, so the test waits on what the model
        // read and on the phase rather than on fixed spans, which a loaded machine overruns.
        let edge = CGPoint(x: window.frame.minX + 2, y: window.frame.midY)
        let away = CGPoint(x: window.frame.minX + 200, y: window.frame.midY)
        var location = away
        var readsAway = 0, reads = 0
        peek.pointerLocation = {
            reads += 1
            if location == away { readsAway += 1 }
            return location
        }
        peek.appIsActive = { true }
        peek.windowNumberAt = { _ in window.windowNumber }
        peek.send(.sidebarHidden(true))
        // `send` itself reads the pointer; a read after it is the edge loop's, which then has the pointer away from the strip
        readsAway = 0
        // the pointer arrives at the edge: the edge loop sees it and the dwell shows the panel
        XCTAssertTrue(spin(until: { readsAway > 0 }), "the edge loop never looked at the pointer")
        location = edge
        XCTAssertTrue(spin(until: { peek.phase == .shown }), "\(peek.phase)")
        XCTAssertTrue(pressEscape(in: window, hiding: peek), "Esc did not hide the panel")
        // the pointer has not moved: after the loop has looked at it several times, longer than the dwell, the panel
        // stays hidden
        reads = 0
        XCTAssertTrue(spin(until: { reads >= 6 }), "the edge loop stopped looking")
        spin(0.3)
        XCTAssertEqual(peek.phase, .hidden)
        // it leaves the strip, and once the loop has seen it away, comes back: a new peek
        location = away
        readsAway = 0
        XCTAssertTrue(spin(until: { readsAway > 0 }), "the edge loop never saw the pointer leave")
        location = edge
        XCTAssertTrue(spin(until: { peek.phase == .shown }), "\(peek.phase)")
        window.close()
    }

    /// The model reads the pointer against the window's own title bar: 15 pt in below it is at the edge, 15 pt in beside the
    /// traffic lights is not.
    func testPointerAtEdgeFollowsTheWindowsTitlebar() {
        let peek = SidebarPeekModel()
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: Color.clear)
        window.makeKeyAndOrderFront(nil)
        spin(0.1)
        peek.window = window
        peek.windowNumberAt = { _ in window.windowNumber }
        let frame = window.frame
        XCTAssertGreaterThan(frame.height - window.contentLayoutRect.maxY, 10, "the window has a title bar")
        func atEdge(_ dx: CGFloat, fromTop: CGFloat) -> Bool {
            peek.pointerLocation = { CGPoint(x: frame.minX + dx, y: frame.maxY - fromTop) }
            return peek.pointer().atEdge
        }
        XCTAssertTrue(atEdge(15, fromTop: 200))
        XCTAssertFalse(atEdge(25, fromTop: 200))
        XCTAssertFalse(atEdge(15, fromTop: 10))
        XCTAssertTrue(atEdge(3, fromTop: 10))
        window.close()
    }

    /// The layer fills the window over the page and lies in the way of nothing: a click outside the panel reaches the page.
    func testLayerTakesNoClickOutsideItsPanel() {
        let peek = SidebarPeekModel()
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let page = Button("Page") {}.frame(maxWidth: .infinity, maxHeight: .infinity)
        window.contentView = NSHostingView(rootView: page.overlay(alignment: .leading) { SidebarPeekLayer(peek: peek, width: 280) { Color.clear } })
        window.makeKeyAndOrderFront(nil)
        spin(0.2)
        let content = window.contentView!
        for point in [NSPoint(x: 400, y: 250), NSPoint(x: 3, y: 250), NSPoint(x: 150, y: 250)] {
            let hit = content.hitTest(content.superview!.convert(point, from: content))
            XCTAssertFalse(hit.map { NSStringFromClass(type(of: $0)).contains("WindowReader") } ?? false, "the view at \(point) is the layer's own")
        }
        window.close()
    }
}
