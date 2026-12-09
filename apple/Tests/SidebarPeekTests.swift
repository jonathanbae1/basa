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
        spin(0.3)
        XCTAssertEqual(peek.phase, .shown)
        let escape = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, characters: "\u{1B}", charactersIgnoringModifiers: "\u{1B}",
            isARepeat: false, keyCode: 53)!
        NSApp.sendEvent(escape)
        spin(0.2)
        XCTAssertEqual(peek.phase, .hidden)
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
        var location = CGPoint(x: window.frame.minX + 2, y: window.frame.midY)
        peek.pointerLocation = { location }
        peek.appIsActive = { true }
        peek.windowNumberAt = { _ in window.windowNumber }
        peek.send(.sidebarHidden(true))
        // the pointer arrives at the edge: the edge loop sees it and the dwell shows the panel
        location.x = window.frame.minX + 200
        spin(0.2)
        location.x = window.frame.minX + 2
        spin(0.5)
        XCTAssertEqual(peek.phase, .shown)
        let escape = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, characters: "\u{1B}", charactersIgnoringModifiers: "\u{1B}",
            isARepeat: false, keyCode: 53)!
        NSApp.sendEvent(escape)
        // the pointer has not moved: well past the dwell, the panel stays hidden
        spin(0.6)
        XCTAssertEqual(peek.phase, .hidden)
        // it leaves the strip and comes back: a new peek
        location.x = window.frame.minX + 200
        spin(0.2)
        location.x = window.frame.minX + 2
        spin(0.5)
        XCTAssertEqual(peek.phase, .shown)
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
