import AppKit
import WebKit
import XCTest
@testable import Basa

/// A page that shows an HTML dashboard (an embed frame whose content is wider than the frame) must keep the trackpad swipe
/// that navigates Back and Forward away from the pointer while it is over the frame: the swipe scrolls the dashboard.
///
/// The pointer is moved with real `NSEvent`s sent to the web view, the way the window delivers them. A synthetic DOM
/// `PointerEvent` dispatched in the main frame (as `HorizontalScrollProbeTests` does) would not show the defect: a real
/// pointer that is over a frame sends its events to the frame's document, and the main frame hears nothing from it.
@MainActor
final class HorizontalScrollProbeFrameTests: XCTestCase {
    private var work: URL!
    private var controller: EditorWebController!
    private var window: NSWindow!
    private var webView: EditorWKWebView { controller.webView as! EditorWKWebView }

    /// The frame of the test page, in the web view's own coordinates (the page is laid out from `probe.css`).
    private let frame = CGRect(x: 100, y: 100, width: 400, height: 200)

    override func setUp() async throws {
        work = FileManager.default.temporaryDirectory.appendingPathComponent("scroll-probe-frame-\(UUID().uuidString)")
        let editor = work.appendingPathComponent("editor"), vault = work.appendingPathComponent("vault")
        try FileManager.default.createDirectory(at: editor, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: vault, withIntermediateDirectories: true)
        try """
        <!doctype html><html><head><link rel="stylesheet" href="probe.css"><script src="listener.js"></script></head>
        <body><p>text of the page</p><iframe sandbox="allow-scripts" src="basa://embed/wide"></iframe>
        <div class="table"><div>a table that scrolls sideways</div></div></body></html>
        """.write(to: editor.appendingPathComponent("index.html"), atomically: true, encoding: .utf8)
        try """
        html, body { margin: 0; overflow: hidden; }
        p { position: absolute; left: 0; top: 0; width: 80px; height: 80px; margin: 0; }
        iframe { position: absolute; left: 100px; top: 100px; width: 400px; height: 200px; border: 0; }
        .table { position: absolute; left: 100px; top: 340px; width: 400px; height: 80px; overflow-x: auto; }
        .table > div { width: 3000px; height: 60px; }
        """.write(to: editor.appendingPathComponent("probe.css"), atomically: true, encoding: .utf8)
        try """
            window.__loaded = false; window.__lastMove = null;
            window.addEventListener('message', (e) => { if (e.data && e.data.type === 'wide-loaded') window.__loaded = true; });
            window.addEventListener('pointermove', (e) => { window.__lastMove = { x: e.clientX, y: e.clientY }; }, true);
            """
            .write(to: editor.appendingPathComponent("listener.js"), atomically: true, encoding: .utf8)
        // the dashboard: a chart far wider than its frame
        let dashboard = Data("""
            <style>html, body { margin: 0; } .chart { width: 1740px; height: 180px; background: #eee; }</style>
            <div class="chart">sankey</div>
            <script>parent.postMessage({type: 'wide-loaded'}, '*');</script>
            """.utf8)
        let sources = SchemeSources(editorRoots: [editor], vaultRoot: vault, embed: { $0 == "wide" ? dashboard : nil })
        controller = EditorWebController(sources: sources, opener: RecordingOpener())
        window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        // Swift owns the window: AppKit's own release on close would free it a second time
        window.isReleasedWhenClosed = false
        window.contentView = controller.webView
        window.orderFrontRegardless()
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: window)
        controller.load(Hosting.editorIndexURL)
        for _ in 0..<200 {
            // WebKit gives the page mouse moves only once the page has the focus of an active window
            if (try? await evaluate("return location.protocol === 'basa:' && window.__loaded === true && document.hasFocus();")) as? Bool == true { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        XCTFail("the test page or its frame did not load, or its window is not active")
    }

    override func tearDown() async throws {
        window?.close()
        window = nil
        controller = nil
        try? FileManager.default.removeItem(at: work)
    }

    private func evaluate(_ script: String) async throws -> Any? {
        try await controller.webView.callAsyncJavaScript(script, arguments: [:], contentWorld: .page)
    }

    /// Moves the pointer to `point` (the web view's coordinates, y down) with a real mouse-moved event. AppKit hands a
    /// mouse-moved event to the owners of the view's tracking areas; the web view has no `mouseMoved:` of its own, its
    /// tracking areas are owned by WebKit's observer, so the event is given to them as the window would give it.
    private func movePointer(to point: CGPoint) throws {
        let event = try XCTUnwrap(NSEvent.mouseEvent(
            with: .mouseMoved, location: webView.convert(point, to: nil), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: 0, pressure: 0
        ))
        let owners = webView.trackingAreas.filter { $0.options.contains(.mouseMoved) }.compactMap { $0.owner as? NSObject }
        let selector = Selector(("mouseMoved:"))
        XCTAssertFalse(owners.isEmpty, "the web view has no tracking area for mouse moves")
        for owner in owners where owner.responds(to: selector) { owner.perform(selector, with: event) }
    }

    /// Moves in steps, as a hand does, and gives the page the time it takes to report.
    private func glide(from start: CGPoint, to end: CGPoint, steps: Int = 8) async throws {
        for step in 1...steps {
            let t = CGFloat(step) / CGFloat(steps)
            try movePointer(to: CGPoint(x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t))
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    private func settle(to expected: Bool, _ message: String) async throws {
        for _ in 0..<60 where webView.pointerIsOverHorizontalScroller != expected { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertEqual(webView.pointerIsOverHorizontalScroller, expected, message)
    }

    func testAPointerThatEntersAWideFrameIsOverSomethingThatScrolls() async throws {
        // positive control: the real events reach the page and the probe, so a wrong answer below is not a dead input path
        try await glide(from: CGPoint(x: 10, y: 10), to: CGPoint(x: 300, y: 380))
        try await settle(to: true, "a table of the page itself scrolls sideways under the pointer")

        // over the text of the page, which does not scroll: a swipe here navigates
        try await glide(from: CGPoint(x: 300, y: 380), to: CGPoint(x: 40, y: 40))
        try await settle(to: false, "the page's own text scrolls nothing sideways")

        // into the frame whose content is 1740 points wide
        try await glide(from: CGPoint(x: 40, y: 40), to: CGPoint(x: 300, y: 200))
        // the mechanism: once the pointer is inside the frame, the page's own document hears no more of it
        let last = try await evaluate("return window.__lastMove;") as? [String: Double]
        XCTAssertFalse(frame.contains(CGPoint(x: last?["x"] ?? 0, y: last?["y"] ?? 0)), "the main document heard the pointer inside the frame: \(String(describing: last))")
        try await settle(to: true, "a swipe over the dashboard must scroll it, not go Back")

        // and out again onto the text
        try await glide(from: CGPoint(x: 300, y: 200), to: CGPoint(x: 40, y: 40))
        try await settle(to: false, "a swipe over the page's text goes Back again")
    }

    /// The frame goes away under a pointer that does not move (Back by keyboard loads another page): what is under the
    /// pointer now is the page's text, and a swipe there goes Back.
    func testAFrameThatGoesAwayUnderAStillPointerIsNoLongerUnderIt() async throws {
        try await glide(from: CGPoint(x: 10, y: 10), to: CGPoint(x: 300, y: 200))
        try await settle(to: true, "the pointer is in the dashboard")
        _ = try await evaluate("document.querySelector('iframe').remove();")
        try await settle(to: false, "nothing that scrolls is under the pointer once the frame is gone")
    }
}

/// A window that is the key window as far as WebKit can tell. The test host is not the active application, so a real window
/// never becomes key, and WebKit hands mouse moves to the page only while its window is active.
final class KeyWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var canBecomeKey: Bool { true }
}
