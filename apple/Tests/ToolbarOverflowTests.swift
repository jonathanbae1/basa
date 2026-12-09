import AppKit
import SwiftUI
import XCTest
@testable import Basa

/// The header row stays in the toolbar after a window is made much narrower in one step:
/// AppKit moved the row into "»" then, and it stayed there until the next resize.
@MainActor
final class ToolbarOverflowTests: XCTestCase {
    func testOverflowIsFewerVisibleItemsThanItems() {
        XCTAssertFalse(ToolbarOverflowGuard.isOverflowed(itemCount: 0, visibleCount: 0), "no items, nothing to restore")
        XCTAssertFalse(ToolbarOverflowGuard.isOverflowed(itemCount: 1, visibleCount: 1))
        XCTAssertTrue(ToolbarOverflowGuard.isOverflowed(itemCount: 1, visibleCount: 0))
        XCTAssertTrue(ToolbarOverflowGuard.isOverflowed(itemCount: 3, visibleCount: 2))
    }

    func testRowWidthFitsTheWindowWhateverTheStaleDetailWidthSays() {
        // the window went from 1280 to 760 pt at once while the detail column still measures its old 1000 pt
        let width = ToolbarMetrics.rowWidth(window: 760, sidebar: 280, detail: 1000, sidebarHidden: false)
        XCTAssertEqual(width, 760 - 280 - ToolbarMetrics.reserve)
        let hidden = ToolbarMetrics.rowWidth(window: 760, sidebar: 280, detail: 1280, sidebarHidden: true)
        XCTAssertEqual(hidden, 760 - ToolbarMetrics.reserve - ToolbarMetrics.hiddenSidebarReserve)
    }

    private func spin(_ seconds: Double) async {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            await Task.yield()
        }
    }

    private func visibleCount(_ window: NSWindow) -> (items: Int, visible: Int) {
        (window.toolbar?.items.count ?? 0, window.toolbar?.visibleItems?.count ?? 0)
    }

    func testRowStaysInTheToolbarAfterALargeOneStepShrink() async throws {
        let state = AppState(picker: FixedFolderPicker(url: nil), events: StaticEventSource(access: .denied))
        state.attach(FakeVaultStore())
        let window = NSWindow(contentViewController: NSHostingController(rootView: MainWindow(state: state)))
        window.styleMask = [.titled, .closable, .resizable, .miniaturizable, .fullSizeContentView]
        window.setFrame(NSRect(x: 100, y: 100, width: 1280, height: 820), display: true)
        window.orderBack(nil)
        addTeardownBlock { window.orderOut(nil) }
        await spin(2.0)
        var count = visibleCount(window)
        XCTAssertGreaterThan(count.items, 0, "the window has no toolbar item")
        XCTAssertEqual(count.visible, count.items, "the row is in the toolbar at 1280 pt")

        for width: CGFloat in [760, 1280, 700] {
            window.setFrame(NSRect(x: 100, y: 100, width: width, height: 820), display: true)
            await spin(2.0)
            count = visibleCount(window)
            XCTAssertEqual(count.visible, count.items, "the row is in \"»\" after the window went to \(width) pt in one step")
        }
    }
}
