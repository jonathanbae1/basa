import AppKit
import WebKit
import XCTest
@testable import Basa

/// The swipe monitor asks the editor's web view whether the pointer is over something that scrolls sideways
/// (`EditorWKWebView.pointerIsOverHorizontalScroller`). The answer must follow the page under a pointer that does not move:
/// Back by keyboard or side button replaces the page, and a swipe then goes to whatever is under the pointer now.
@MainActor
final class HorizontalScrollProbeTests: XCTestCase {
    private var work: URL!
    private var controller: EditorWebController!
    private var window: NSWindow!

    override func setUp() async throws {
        work = FileManager.default.temporaryDirectory.appendingPathComponent("scroll-probe-\(UUID().uuidString)")
        let editor = work.appendingPathComponent("editor"), vault = work.appendingPathComponent("vault")
        try FileManager.default.createDirectory(at: editor, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: vault, withIntermediateDirectories: true)
        // styles from a file: the editor's CSP decides what inline styles may do, a stylesheet always applies
        try """
        <!doctype html><html><head><link rel="stylesheet" href="probe.css"></head><body></body></html>
        """.write(to: editor.appendingPathComponent("index.html"), atomically: true, encoding: .utf8)
        try """
        html, body { margin: 0; overflow: hidden; }
        .wide { width: 300px; height: 300px; overflow-x: auto; }
        .wide > div { width: 3000px; height: 280px; }
        .plain { width: 300px; height: 300px; }
        """.write(to: editor.appendingPathComponent("probe.css"), atomically: true, encoding: .utf8)
        let sources = SchemeSources(editorRoots: [editor], vaultRoot: vault, embed: { _ in nil })
        controller = EditorWebController(sources: sources, opener: RecordingOpener())
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        // Swift owns the window: AppKit's own release on close would free it a second time
        window.isReleasedWhenClosed = false
        window.contentView = controller.webView
        controller.load(Hosting.editorIndexURL)
        for _ in 0..<100 {
            // the editor page, not the about:blank a new web view starts with (it is complete and has a body too)
            if (try? await evaluate("return location.protocol === 'basa:' && document.readyState === 'complete' && document.styleSheets.length === 1;")) as? Bool == true { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        XCTFail("the test page did not load")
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

    private var overScroller: Bool {
        (controller.webView as? EditorWKWebView)?.pointerIsOverHorizontalScroller ?? false
    }

    private func show(_ kind: String) async throws {
        _ = try await evaluate(kind == "wide"
            ? "document.body.innerHTML = '<div class=\"wide\"><div>wide</div></div>';"
            : "document.body.innerHTML = '<div class=\"plain\">plain</div>';")
    }

    private func pointer(at x: Int, _ y: Int) async throws {
        _ = try await evaluate("window.dispatchEvent(new PointerEvent('pointermove', {clientX: \(x), clientY: \(y)}));")
    }

    private func settle(to expected: Bool, _ message: String) async throws {
        for _ in 0..<60 where overScroller != expected { try await Task.sleep(for: .milliseconds(50)) }
        let page = try? await evaluate("""
            const e = document.elementFromPoint(100, 100);
            return JSON.stringify({ tag: e && e.className, sw: e && e.scrollWidth, cw: e && e.clientWidth, html: document.body.innerHTML.slice(0, 80),
              rect: JSON.stringify(document.querySelector('.wide')?.getBoundingClientRect()), vis: document.visibilityState,
              ox: e && getComputedStyle(e).overflowX, w: innerWidth, h: innerHeight, sheets: document.styleSheets.length });
            """)
        XCTAssertEqual(overScroller, expected, "\(message); page: \(page ?? "nil")")
    }

    func testThePageChangingUnderAStillPointerChangesTheAnswer() async throws {
        try await show("wide")
        try await pointer(at: 100, 100)
        try await settle(to: true, "the pointer is over the wide block")

        // Back by keyboard or side button: another page, the pointer has not moved
        try await show("plain")
        try await settle(to: false, "a swipe over the plain page must go Back")

        // and the other way: a wide table appears under the still pointer, a swipe there is the table's
        try await show("wide")
        try await settle(to: true, "the wide block under the pointer takes the swipe")
    }

    func testAPointerThatLeftThePageIsOverNothingThatScrolls() async throws {
        try await show("wide")
        try await pointer(at: 100, 100)
        try await settle(to: true, "the pointer is over the wide block")
        _ = try await evaluate("document.documentElement.dispatchEvent(new PointerEvent('pointerleave'));")
        try await settle(to: false, "nothing is under a pointer that left")
    }
}
