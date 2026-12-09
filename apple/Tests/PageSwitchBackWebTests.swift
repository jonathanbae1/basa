import AppKit
import XCTest
@testable import Basa

/// A page asked for again while its own leave is under way: the route went to another page and back before the leave ended
/// (a click on page B, then on page A again; the app probe's first step did it to a New page made during launch). The leave of A for
/// B succeeds and closes A's edit flow, so the host must open A again; before, the earlier switch returned as overtaken and the
/// later request returned because A was still the host's page, which left the view showing A with no edit flow. Real core, real
/// editor in a web view.
@MainActor
final class PageSwitchBackWebTests: XCTestCase {
    private let pageA = "Aw3_x9Lm-0aBcD2e"
    private let pageB = "Bw3_x9Lm-0aBcD2e"
    private var store: FFIVaultStore!
    private var host: PageHost!
    private var window: NSWindow!
    private var switchBack: Task<Void, Never>?
    private var switchBackWhenShowing: PageID?
    private var ended: [(PageID, Bool)] = []

    override func setUp() async throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("switch-back-tests-\(UUID().uuidString)")
        let root = base.appendingPathComponent("vault", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: base) }
        store = try await FFIVaultStore.open(path: root.path, stateRoot: base.appendingPathComponent("state").path)
        for (id, title) in [(pageA, "Alpha"), (pageB, "Beta")] {
            let create = #"{"type":"execute","commandId":"c-\#(id)","commands":[{"type":"page.create","id":"\#(id)","parentId":null,"now":1,"title":"\#(title)"}],"bases":{"\#(id)":null}}"#
            let made = await store.execute(json: create)
            XCTAssertTrue(made.contains(#""ok":true"#), made)
        }
        host = PageHost(
            store: store, pageID: pageA, onOpenPage: { _, _, _ in }, onOpenTag: { _ in }, onOpenToday: { _ in },
            onSwitchEnded: { [unowned self] id, shown in ended.append((id, shown)) },
            // taken when a switch starts: the route goes back to A at once, as a second click would
            viewStateFor: { [unowned self] id in
                if id == switchBackWhenShowing, switchBack == nil { switchBack = Task { await host.show(pageA) } }
                return nil
            }
        )
        window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1000, height: 700), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.ignoresMouseEvents = true
        window.contentView = host.session.controller.webView
        window.orderFrontRegardless()
        addTeardownBlock { [window] in window?.close() }
        await waitUntil(10) { self.window.occlusionState.contains(.visible) }
        guard window.occlusionState.contains(.visible) else {
            throw XCTSkip("the window is not visible, so the web view has no animation frames")
        }
        host.start()
        await waitUntil(20) { self.host.renderedPageID == self.pageA }
        XCTAssertEqual(host.renderedPageID, pageA, "the editor drew page A")
        XCTAssertEqual(openPageID, pageA, "control: page A has an edit flow")
    }

    private func waitUntil(_ seconds: Double, _ condition: @escaping () -> Bool) async {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end, !condition() { try? await Task.sleep(for: .milliseconds(20)) }
    }

    /// The page the host's edit flow has open, `nil` without one.
    private var openPageID: String? { host.coordinator?.probeRecord["pageId"] as? String }

    func testAPageAskedForAgainWhileItsLeaveIsUnderWayIsOpenedAgain() async throws {
        switchBackWhenShowing = pageB
        await host.show(pageB)
        await switchBack?.value
        XCTAssertNotNil(switchBack, "control: the switch back was requested during the switch to B")
        XCTAssertEqual(host.pageID, pageA, "the host's page is the one asked for last")
        XCTAssertEqual(openPageID, pageA, "page A has an edit flow again, and B was never opened")
        XCTAssertEqual(ended.last?.0, pageA)
        XCTAssertEqual(ended.last?.1, true)
        XCTAssertFalse(ended.contains { $0.0 == pageB }, "B was never shown: \(ended)")
        // the editor holds A, and its flow works: a flush answers and the page leaves for B
        let state = await host.session.requestState()
        XCTAssertNotNil(state)
        switchBackWhenShowing = nil
        await host.show(pageB)
        XCTAssertEqual(host.pageID, pageB)
        XCTAssertEqual(openPageID, pageB, "an ordinary switch still opens the page")
    }

    /// A page view parked behind Home or the Inbox covers its web view; the next page it shows, which is not the page the
    /// view was made for, lifts the cover once drawn. Before, the cover stayed up for every page after it.
    func testAParkedViewUncoversTheNextPageItShows() async throws {
        await waitUntil(5) { !self.host.covered }
        XCTAssertFalse(host.covered, "control: page A, the view's first page, is uncovered")
        host.park()
        XCTAssertTrue(host.covered, "a parked view is covered")
        await host.show(pageB)
        await waitUntil(20) { self.host.renderedPageID == self.pageB }
        XCTAssertEqual(host.renderedPageID, pageB, "the editor drew page B")
        XCTAssertFalse(host.covered, "page B is uncovered")
        await host.show(pageA)
        await waitUntil(20) { self.host.renderedPageID == self.pageA }
        XCTAssertFalse(host.covered, "a plain switch afterwards keeps the page uncovered")
    }
}
