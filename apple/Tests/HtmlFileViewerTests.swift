import AppKit
import WebKit
import XCTest
@testable import Basa

/// The viewer of an `.html` file (`Route.htmlFile`, spec/BRIDGE.md `openHtmlFile`): which paths it opens, what its web view
/// may navigate to, what the editor's Open reaches in the host, and, with the real web view and scheme handler, that the
/// page it shows runs its own scripts and reaches nothing else.
final class HtmlFileLocationTests: XCTestCase {
    func testOnlyHtmlFilesBelowTheVaultThatAreNotTheVaultsOwnAreOpenable() {
        for path in ["a.html", "a/b.htm", "Job Applications/Sankey 2026.HTML", "dir.with.dots/page.html"] {
            XCTAssertTrue(HtmlFileLocation.isOpenable(path), path)
        }
        for path in ["", "a", "a.md", "a.html.txt", "/abs.html", "a//b.html", "../a.html", "a/../b.html", "./a.html", "a/./b.html",
                     ".obsidian/a.html", "a/.hidden/b.html", "dir/", "a\0.html"] {
            XCTAssertFalse(HtmlFileLocation.isOpenable(path), path)
        }
    }

    func testNameAndFolder() {
        XCTAssertEqual(HtmlFileLocation.name(of: "attachments/my demo.html"), "my demo.html")
        XCTAssertEqual(HtmlFileLocation.folder(of: "attachments/my demo.html"), "attachments")
        XCTAssertEqual(HtmlFileLocation.name(of: "demo.html"), "demo.html")
        XCTAssertEqual(HtmlFileLocation.folder(of: "demo.html"), "")
        XCTAssertEqual(HtmlFileLocation.folder(of: "a/b/c.html"), "a/b")
    }

    func testResolveFindsTheFileAndRefusesAMissingOneOrOneThatLeavesTheVault() throws {
        let work = FileManager.default.temporaryDirectory.appendingPathComponent("html-location-\(UUID().uuidString)")
        let vault = work.appendingPathComponent("vault")
        defer { try? FileManager.default.removeItem(at: work) }
        try FileManager.default.createDirectory(at: vault.appendingPathComponent("a"), withIntermediateDirectories: true)
        try "<p>x</p>".write(to: vault.appendingPathComponent("a/page.html"), atomically: true, encoding: .utf8)
        try "<p>outside</p>".write(to: work.appendingPathComponent("outside.html"), atomically: true, encoding: .utf8)
        try FileManager.default.createSymbolicLink(at: vault.appendingPathComponent("a/link.html"), withDestinationURL: work.appendingPathComponent("outside.html"))

        XCTAssertNotNil(HtmlFileLocation.resolve("a/page.html", in: vault))
        XCTAssertNil(HtmlFileLocation.resolve("a/gone.html", in: vault))
        XCTAssertNil(HtmlFileLocation.resolve("a/link.html", in: vault), "a symlink that leaves the vault is not a file of it")
        XCTAssertNil(HtmlFileLocation.resolve("a/page.html", in: nil))
        XCTAssertNil(HtmlFileLocation.resolve("../outside.html", in: vault))
    }
}

final class HtmlFileNavigationPolicyTests: XCTestCase {
    private func verdict(_ url: String?, mainFrame: Bool = true) -> NavigationPolicy.Verdict {
        HtmlFileNavigationPolicy.verdict(for: url.flatMap(URL.init(string:)), targetIsMainFrame: mainFrame, embedID: "viewer")
    }

    func testThePageAndItsFolderLoadAndNothingElseOfTheAppDoes() {
        XCTAssertEqual(verdict("basa://embed/viewer/page.html"), .allow)
        XCTAssertEqual(verdict("basa://embed/viewer/other%20page.html#section"), .allow)
        XCTAssertEqual(verdict("basa://embed/viewer/app.js", mainFrame: false), .allow)
        for url in ["basa://files/secret.txt", "basa://editor/index.html", "basa://embed/other/page.html", "basa://embed", "file:///etc/hosts",
                    "x-apple.systempreferences:", "about:blank", "javascript:alert(1)"] {
            XCTAssertEqual(verdict(url), .cancel, url)
            XCTAssertEqual(verdict(url, mainFrame: false), .cancel, url)
        }
        XCTAssertEqual(verdict(nil), .cancel)
    }

    func testALinkToTheWebGoesToTheSystemFromThePageAndFromNoOtherFrame() {
        XCTAssertEqual(verdict("https://example.com/a"), .cancelAndOpen)
        XCTAssertEqual(verdict("http://example.com/a"), .cancelAndOpen)
        XCTAssertEqual(verdict("mailto:a@example.com"), .cancelAndOpen)
        XCTAssertEqual(verdict("https://example.com/a", mainFrame: false), .cancel)
    }
}

/// What the editor's Open reaches in the host: the answer of `openHtmlFile` is whether the host shows the file.
@MainActor
final class OpenHtmlFileBridgeTests: XCTestCase {
    func testTheReplyIsWhetherTheHostShowsTheFile() async throws {
        let session = EditorSession(opener: RecordingOpener(), vaultRoot: nil)
        var asked: [String] = []
        let withoutHost = try await session.router.route(["type": "openHtmlFile", "path": "a.html"]) as? [String: Bool]
        XCTAssertEqual(withoutHost, ["ok": false], "nothing shows the file without a host closure")

        session.onOpenHtmlFile = { asked.append($0); return $0 == "a/b.html" }
        let shown = try await session.router.route(["type": "openHtmlFile", "path": "a/b.html"]) as? [String: Bool]
        let refused = try await session.router.route(["type": "openHtmlFile", "path": "gone.html"]) as? [String: Bool]
        let malformed = try await session.router.route(["type": "openHtmlFile", "path": 3]) as? [String: Bool]
        XCTAssertEqual(shown, ["ok": true])
        XCTAssertEqual(refused, ["ok": false])
        XCTAssertEqual(malformed, ["ok": false])
        XCTAssertEqual(asked, ["a/b.html", "gone.html"])
    }
}

final class EmbedsOnlySchemeTests: XCTestCase {
    func testAViewerSchemeHandlerServesEmbedsAndNeitherTheEditorNorTheVaultsFiles() throws {
        let work = FileManager.default.temporaryDirectory.appendingPathComponent("embeds-only-\(UUID().uuidString)")
        let vault = work.appendingPathComponent("vault"), editor = work.appendingPathComponent("editor")
        defer { try? FileManager.default.removeItem(at: work) }
        try FileManager.default.createDirectory(at: vault.appendingPathComponent("dash"), withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: editor, withIntermediateDirectories: true)
        try "<p>page</p>".write(to: vault.appendingPathComponent("dash/page.html"), atomically: true, encoding: .utf8)
        try "secret".write(to: vault.appendingPathComponent("secret.txt"), atomically: true, encoding: .utf8)
        try "<p>editor</p>".write(to: editor.appendingPathComponent("index.html"), atomically: true, encoding: .utf8)
        let folder = Data("dash".utf8)
        func serve(_ url: String, embedsOnly: Bool) -> Int {
            let sources = SchemeSources(editorRoots: [editor], vaultRoot: vault, embed: { $0 == "folder:viewer" ? folder : nil }, embedsOnly: embedsOnly)
            return BasaSchemeHandler.serve(url: URL(string: url), range: nil, method: "GET", sources: sources).status
        }
        XCTAssertEqual(serve("basa://embed/viewer/page.html", embedsOnly: true), 200)
        XCTAssertEqual(serve("basa://files/secret.txt", embedsOnly: true), 404)
        XCTAssertEqual(serve("basa://editor/index.html", embedsOnly: true), 404)
        // the editor's own handler still serves all three
        XCTAssertEqual(serve("basa://files/secret.txt", embedsOnly: false), 200)
        XCTAssertEqual(serve("basa://editor/index.html", embedsOnly: false), 200)
    }

    func testAPageThatIsTheTopDocumentDoesNotReportItsHeightToItself() {
        let body = String(decoding: BasaSchemeHandler.embedDocument(Data("<p>x</p>".utf8), host: "embed", path: "/a", range: nil, method: "GET", headers: [:]).body, as: UTF8.self)
        XCTAssertTrue(body.contains("if (window.parent === window) return;"), body)
    }
}

/// The real viewer: its web view, its scheme handler and its navigation delegate, with a page that probes what it can reach.
@MainActor
final class HtmlFileViewerWebTests: XCTestCase {
    private var work: URL!
    private var vault: URL!
    private var window: NSWindow!
    private let opener = RecordingOpener()
    /// The viewer owns the scheme handler and the navigation delegate, which the web view holds weakly.
    private var viewer: HtmlFileViewer?

    override func setUp() async throws {
        work = FileManager.default.temporaryDirectory.appendingPathComponent("html-viewer-\(UUID().uuidString)")
        vault = work.appendingPathComponent("vault")
        try FileManager.default.createDirectory(at: vault.appendingPathComponent("dash"), withIntermediateDirectories: true)
        try "the vault's secret".write(to: vault.appendingPathComponent("secret.txt"), atomically: true, encoding: .utf8)
        try "window.leaked = true;".write(to: vault.appendingPathComponent("outside.js"), atomically: true, encoding: .utf8)
        try "# a note".write(to: vault.appendingPathComponent("dash/Note.md"), atomically: true, encoding: .utf8)
        try "h1 { color: rgb(10, 20, 30); }".write(to: vault.appendingPathComponent("dash/style.css"), atomically: true, encoding: .utf8)
        try "window.ownScriptRan = true;".write(to: vault.appendingPathComponent("dash/app.js"), atomically: true, encoding: .utf8)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        // the viewer is white in a dark window as well
        window.appearance = NSAppearance(named: .darkAqua)
    }

    override func tearDown() async throws {
        window?.close()
        window = nil
        viewer = nil
        try? FileManager.default.removeItem(at: work)
    }

    private func write(_ text: String, to relative: String) throws {
        try text.write(to: vault.appendingPathComponent(relative), atomically: true, encoding: .utf8)
    }

    private func show(_ path: String) throws -> EditorWKWebView {
        let viewer = HtmlFileViewer(path: path, vaultRoot: vault, opener: opener)
        self.viewer = viewer
        let web = try XCTUnwrap(viewer.webView, "the viewer did not make a web view for \(path)")
        window.contentView = web
        return web
    }

    private func evaluate(_ web: WKWebView, _ script: String) async throws -> Any? {
        try await web.callAsyncJavaScript(script, arguments: [:], contentWorld: .page)
    }

    /// Waits until the page of `web` has set `window.__probe`, which its script does once all its attempts have settled.
    private func probe(_ web: WKWebView) async throws -> [String: Any] {
        for _ in 0..<150 {
            if let result = try? await evaluate(web, "return window.__probe === undefined ? null : window.__probe;") as? [String: Any] { return result }
            try await Task.sleep(for: .milliseconds(100))
        }
        let state = try? await evaluate(web, "return document.readyState + ' ' + location.href + ' ' + document.documentElement.outerHTML.slice(0, 300);")
        XCTFail("the page did not report: \(String(describing: state)) loading=\(web.isLoading) url=\(String(describing: web.url))")
        return [:]
    }

    func testTheFileRunsItsOwnScriptsAndStyleFromItsFolder() async throws {
        try write("""
            <!doctype html><html><head><link rel="stylesheet" href="style.css"><script src="app.js"></script></head>
            <body><h1 id="t">dashboard</h1><script>
            window.__probe = { color: getComputedStyle(document.getElementById('t')).color, own: window.ownScriptRan === true, top: window.top === window, url: location.href };
            </script></body></html>
            """, to: "dash/page.html")
        let web = try show("dash/page.html")
        let result = try await probe(web)
        XCTAssertEqual(result["color"] as? String, "rgb(10, 20, 30)", "\(result)")
        XCTAssertEqual(result["own"] as? Bool, true, "\(result)")
        XCTAssertEqual(result["top"] as? Bool, true, "the viewer shows the page as the top document: \(result)")
        XCTAssertEqual(result["url"] as? String, "basa://embed/viewer/page.html")
    }

    func testThePageHasNoBridgeCannotReadAnotherVaultFileAndCannotNavigateTheApp() async throws {
        try write("""
            <!doctype html><html><body><p id="here">the page</p>
            <script src="../outside.js"></script>
            <script src="basa://files/outside.js"></script>
            <script>
            const status = (url) => fetch(url).then((r) => r.status, () => null);
            Promise.all([
              status('../secret.txt'), status('basa://files/secret.txt'), status('Note.md'), status('basa://editor/index.html'),
            ]).then((statuses) => {
              // the page tries to leave: the vault's file, the editor and the web, as a script or a link would
              location.href = 'basa://files/secret.txt';
              location.href = 'basa://editor/index.html';
              location.href = 'https://example.com/out';
              window.open('https://example.com/popup');
              setTimeout(() => {
                window.__probe = {
                  statuses, leaked: window.leaked === true,
                  bridge: typeof window.webkit === 'undefined' ? 'none' : String(Object.keys(window.webkit.messageHandlers || {})),
                  stillHere: document.getElementById('here') !== null, url: location.href,
                };
              }, 500);
            });
            </script></body></html>
            """, to: "dash/page.html")
        let web = try show("dash/page.html")
        let result = try await probe(web)
        XCTAssertEqual(result["leaked"] as? Bool, false, "a script outside the folder ran: \(result)")
        XCTAssertEqual(result["bridge"] as? String, "none", "the page can post to the host: \(result)")
        XCTAssertEqual(result["stillHere"] as? Bool, true, "the page was replaced by another document: \(result)")
        XCTAssertEqual(result["url"] as? String, "basa://embed/viewer/page.html", "the page left its own address: \(result)")
        for status in result["statuses"] as? [Any] ?? [] {
            XCTAssertFalse((status as? Int).map { (200..<300).contains($0) } ?? false, "the page read a file it must not: \(result)")
        }
        XCTAssertEqual(web.url?.absoluteString, "basa://embed/viewer/page.html")
        // a web link goes to the system opener, nothing else does
        XCTAssertEqual(Set(opener.opened.map(\.absoluteString)), ["https://example.com/out", "https://example.com/popup"])
    }

    func testThePageIsWhiteInADarkWindowAndTheBackAndForwardGesturesAreOff() async throws {
        try write("<!doctype html><html><body><p>plain text with no style of its own</p><script>window.__probe = { ready: true };</script></body></html>", to: "dash/page.html")
        let web = try show("dash/page.html")
        window.orderFrontRegardless()
        _ = try await probe(web)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertFalse(web.allowsBackForwardNavigationGestures)
        let snapshot = try await web.takeSnapshot(configuration: nil)
        let bitmap = try XCTUnwrap(NSBitmapImageRep(data: try XCTUnwrap(snapshot.tiffRepresentation)))
        // the corner of the canvas, away from the text
        let x = bitmap.pixelsWide - 10, y = bitmap.pixelsHigh - 10
        let color = try XCTUnwrap(bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB))
        XCTAssertGreaterThan(color.redComponent + color.greenComponent + color.blueComponent, 2.9, "the page is not white: \(color)")
    }

    func testAMissingOrUnopenableFileHasNoWebViewAndSoANoticeInsteadOfAPage() throws {
        XCTAssertNil(HtmlFileViewer(path: "dash/gone.html", vaultRoot: vault).webView)
        XCTAssertNil(HtmlFileViewer(path: "../secret.html", vaultRoot: vault).webView)
        XCTAssertNil(HtmlFileViewer(path: "dash/Note.md", vaultRoot: vault).webView)
        XCTAssertNil(HtmlFileViewer(path: "dash/page.html", vaultRoot: nil).webView)
    }
}
