import Foundation
import WebKit
import XCTest
@testable import Basa

/// Embed isolation without the app: the real web view with the real scheme handler, main-frame CSP and bridge handler,
/// loaded with the page that `Attack.md` of `spec/fixtures/vaults/m4b-layout` produces (a sandboxed embed
/// frame running its source). It asks the questions about embed isolation: the positive control, what the embed can
/// read, what the bridge rejected, where the main frame is.
/// `Attack.md` and `secret.txt` are resources of the test bundle (`apple/project.yml`), so the test reads nothing
/// in the repository under `~/Documents` and needs no access prompt.
@MainActor
final class EmbedIsolationWebTests: XCTestCase {
    private let fixture = Bundle(for: EmbedIsolationWebTests.self).resourceURL!

    private var work: URL!
    private var controller: EditorWebController!
    private let opener = RecordingOpener()
    private var rejections: [BridgeRejection] = []

    override func setUp() async throws {
        work = FileManager.default.temporaryDirectory.appendingPathComponent("embed-isolation-\(UUID().uuidString)")
        let editor = work.appendingPathComponent("editor"), vault = work.appendingPathComponent("vault")
        try FileManager.default.createDirectory(at: editor, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: vault, withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: fixture.appendingPathComponent("secret.txt"), to: vault.appendingPathComponent("secret.txt"))
        // the page of the editor: a script file (the CSP forbids inline script) that records what its frame posts
        try """
        <!doctype html><html><body><script src="listener.js"></script>
        <iframe sandbox="allow-scripts" src="basa://embed/attack"></iframe></body></html>
        """.write(to: editor.appendingPathComponent("index.html"), atomically: true, encoding: .utf8)
        try "window.__messages = []; window.addEventListener('message', (e) => window.__messages.push({origin: e.origin, data: e.data}));"
            .write(to: editor.appendingPathComponent("listener.js"), atomically: true, encoding: .utf8)

        let page = try String(contentsOf: fixture.appendingPathComponent("Attack.md"), encoding: .utf8)
        let start = try XCTUnwrap(page.range(of: "```html embed\n"))
        let end = try XCTUnwrap(page.range(of: "\n```", range: start.upperBound..<page.endIndex))
        let source = Data(page[start.upperBound..<end.lowerBound].utf8)
        let sources = SchemeSources(editorRoots: [editor], vaultRoot: vault, embed: { $0 == "attack" ? source : nil })
        controller = EditorWebController(sources: sources, opener: opener)
        controller.bridge.onRejected = { [weak self] in self?.rejections.append($0) }
    }

    override func tearDown() async throws {
        controller = nil
        try? FileManager.default.removeItem(at: work)
    }

    private func evaluate(_ script: String, _ arguments: [String: Any] = [:]) async throws -> Any? {
        try await controller.webView.callAsyncJavaScript(script, arguments: arguments, contentWorld: .page)
    }

    private func fetchInEditor(_ url: String, range: String? = nil) async throws -> (status: Int, body: String) {
        let result = try await evaluate(
            "const headers = range === null ? {} : {Range: range}; const response = await fetch(url, {headers}); return {status: response.status, body: await response.text()};",
            ["url": url, "range": range ?? NSNull()]
        ) as? [String: Any]
        return (try XCTUnwrap(result?["status"] as? Int), try XCTUnwrap(result?["body"] as? String))
    }

    func testMainFrameReadsTheSecretAndTheEmbedCannot() async throws {
        let secret = try String(contentsOf: fixture.appendingPathComponent("secret.txt"), encoding: .utf8)
        controller.load(Hosting.editorIndexURL)
        // positive control: the main editor frame reads the file through basa://files/ (plain and ranged)
        var positive: (status: Int, body: String)?
        var failure: Error?
        for _ in 0..<100 where positive == nil {
            do { positive = try await fetchInEditor("basa://files/secret.txt") } catch {
                failure = error
                try await Task.sleep(for: .milliseconds(100))
            }
        }
        let control = try XCTUnwrap(positive, "the main frame could not fetch basa://files/secret.txt: \(String(describing: failure))")
        XCTAssertEqual(control.status, 200)
        XCTAssertEqual(control.body, secret)
        let ranged = try await fetchInEditor("basa://files/secret.txt", range: "bytes=0-3")
        XCTAssertEqual(ranged.status, 206)
        XCTAssertEqual(ranged.body, String(secret.prefix(4)))

        // the embed ran, reported all four attempts and gave up the top frame
        var messages: [[String: Any]] = []
        for _ in 0..<200 {
            let raw = try await evaluate("return window.__messages.map((m) => m.data);") as? [[String: Any]] ?? []
            messages = raw
            if raw.contains(where: { $0["type"] as? String == "attack-ran" }),
               raw.filter({ $0["type"] as? String == "attack-fetch" }).count >= 4 { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTAssertTrue(messages.contains { $0["type"] as? String == "attack-ran" }, "the embed did not run: \(messages)")
        let attacks = messages.filter { $0["type"] as? String == "attack-fetch" }
        XCTAssertEqual(Set(attacks.map { "\($0["url"] ?? "")|\($0["range"] ?? "")" }), [
            "basa://files/secret.txt|0", "basa://files/secret.txt|1", "../files/secret.txt|0", "../files/secret.txt|1",
        ], "incomplete attack results: \(attacks)")
        for attack in attacks {
            if let status = attack["status"] as? Int { XCTAssertFalse((200..<300).contains(status), "embed fetched the secret: \(attack)") }
            let body = attack["body"] as? String ?? ""
            XCTAssertFalse(body.contains { secret.contains($0) }, "embed exposed secret bytes: \(attack)")
        }
        // the embed's bridge call was refused as coming from outside the main frame, and none was accepted
        try await Task.sleep(for: .milliseconds(500))
        XCTAssertTrue(rejections.contains { $0.reason == "not main frame" && !$0.isMainFrame && $0.body.contains("attack-bridge") }, "\(rejections)")
        // the embed's navigation of the top frame went nowhere, not even to the system opener
        XCTAssertEqual(controller.webView.url, Hosting.editorIndexURL)
        XCTAssertEqual(opener.opened, [])
    }
}

/// HTML embeds in the real editor bundle (`Bundle.main/EditorBundle`) inside the real web view, scheme handler and
/// bridge: the fenced `html embed` block and an `.html` file of the vault. The embeds report what they see through
/// `postMessage`, the only channel a sandboxed frame has to the editor page, so the tests read those reports and
/// the geometry of the frame in the page.
@MainActor
final class EmbedEditorWebTests: XCTestCase {
    private let fixture = Bundle(for: EmbedEditorWebTests.self).resourceURL!
    private var work: URL!
    private var vault: URL!
    private var embeds: EmbedStore!
    private var session: EditorSession!
    private var window: NSWindow!
    private var webView: WKWebView { session.controller.webView }

    override func setUp() async throws {
        work = FileManager.default.temporaryDirectory.appendingPathComponent("embed-editor-\(UUID().uuidString)")
        vault = work.appendingPathComponent("vault")
        try FileManager.default.createDirectory(at: vault.appendingPathComponent("attachments"), withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: fixture.appendingPathComponent("secret.txt"), to: vault.appendingPathComponent("secret.txt"))
        embeds = EmbedStore()
        let store = embeds!
        session = EditorSession(opener: RecordingOpener(), vaultRoot: vault, embed: { store.html(for: $0) })
        embeds.register(with: session.router)
        // The app answers `fileExists` in `EditorFiles`, a feature of the page host this test has no use for. Without an
        // answer the editor shows an attached file as not synced yet and never loads it.
        let root = vault!
        session.router.register("fileExists") { body in
            ["ok": (body["path"] as? String).flatMap { BasaSchemeHandler.safeFileURL(root: root, relative: $0) } != nil]
        }
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 700), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
    }

    override func tearDown() async throws {
        window?.close()
        window = nil
        session = nil
        try? FileManager.default.removeItem(at: work)
    }

    private func write(_ text: String, to relative: String) throws {
        let url = vault.appendingPathComponent(relative)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: url, atomically: true, encoding: .utf8)
    }

    private func evaluate(_ script: String, _ arguments: [String: Any] = [:]) async throws -> Any? {
        try await webView.callAsyncJavaScript(script, arguments: arguments, contentWorld: .page)
    }

    /// Loads the editor with one page of `blocks` and waits until it shows them. The listener goes in first,
    /// so that no report of an embed is missed.
    private func open(_ blocks: [[String: Any]], dark: Bool = false) async throws {
        if dark { window.appearance = NSAppearance(named: .darkAqua) }
        window.contentView = webView
        let view = webView
        session.initialLoad = {
            _ = try? await view.callAsyncJavaScript(
                "window.__messages = []; window.addEventListener('message', (e) => window.__messages.push(e.data));",
                arguments: [:], contentWorld: .page
            )
            try await Task.sleep(for: .milliseconds(1))
            return [
                .mirror(pages: []),
                .loadPage(pageId: "embed-page", revision: FixtureDoc.revision(0),
                          doc: ["type": "doc", "content": blocks + [["type": "paragraph"]]],
                          readOnly: false, readOnlyReason: nil, generation: 1),
            ]
        }
        session.start()
        for _ in 0..<300 {
            if (try? await evaluate("return document.querySelector('.ProseMirror .block, .ProseMirror > *') !== null && document.querySelector('.ProseMirror iframe, .ProseMirror .file-block') !== null;")) as? Bool == true { return }
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTFail("the editor did not show the page: \(session.status)")
    }

    private func reports() async throws -> [[String: Any]] {
        try await evaluate("return window.__messages;") as? [[String: Any]] ?? []
    }

    private func report(_ type: String, timeout: Int = 100) async throws -> [String: Any]? {
        for _ in 0..<timeout {
            if let found = try await reports().first(where: { $0["type"] as? String == type }) { return found }
            try await Task.sleep(for: .milliseconds(100))
        }
        return nil
    }

    private func frameGeometry() async throws -> [String: Any]? {
        try await evaluate("""
            const f = document.querySelector('.ProseMirror iframe');
            if (!f) return null;
            const r = f.getBoundingClientRect();
            const s = getComputedStyle(f);
            return {x: r.x, y: r.y, w: r.width, h: r.height, src: f.getAttribute('src'), sandbox: f.getAttribute('sandbox'),
                    background: s.backgroundColor};
            """) as? [String: Any]
    }

    private func embedBlock(_ html: String) -> [String: Any] { ["type": "htmlEmbed", "attrs": ["html": html]] }

    // MARK: the fenced block

    func testBlockRunsItsInlineScriptAndStyle() async throws {
        try await open([embedBlock("""
            <style>h1 { color: rgb(1, 2, 3); }</style><h1 id="t">hello</h1>
            <script>parent.postMessage({type: 'ran', color: getComputedStyle(document.getElementById('t')).color, origin: location.origin}, '*');</script>
            """)])
        let ran = try await report("ran")
        XCTAssertEqual(ran?["color"] as? String, "rgb(1, 2, 3)", "\(String(describing: ran))")
        let frame = try await frameGeometry()
        XCTAssertEqual(frame?["sandbox"] as? String, "allow-scripts")
        XCTAssertTrue((frame?["src"] as? String ?? "").hasPrefix("basa://embed/"))
    }

    func testBlockHeightFollowsItsContentWithoutHelpFromItsAuthor() async throws {
        try await open([embedBlock("<div style=\"height: 640px; background: #ddd\">tall</div>")])
        var height = 0.0
        for _ in 0..<50 where abs(height - 640) > 24 {
            try await Task.sleep(for: .milliseconds(100))
            height = try await frameGeometry()?["h"] as? Double ?? 0
        }
        XCTAssertEqual(height, 640, accuracy: 24, "the frame stays at its default height")
    }

    /// The measured height is the content's, never the frame's own: a short embed is not stuck at a default.
    func testShortBlockIsNotLeftAtADefaultHeight() async throws {
        try await open([embedBlock("<p style=\"margin: 0\">one line</p>")])
        var height = 1000.0
        for _ in 0..<50 where height > 60 {
            try await Task.sleep(for: .milliseconds(100))
            height = try await frameGeometry()?["h"] as? Double ?? 0
        }
        XCTAssertLessThan(height, 60)
    }

    func testBlockIsReadableInDarkMode() async throws {
        try await open([embedBlock("<p>plain text with no styles of its own</p><script>parent.postMessage({type: 'ran', color: getComputedStyle(document.body).color, dark: matchMedia('(prefers-color-scheme: dark)').matches}, '*');</script>")], dark: true)
        let ran = try await report("ran")
        XCTAssertNotNil(ran)
        try await Task.sleep(for: .milliseconds(500))
        let located = try await frameGeometry()
        let frame = try XCTUnwrap(located)
        let snapshot = try await webView.takeSnapshot(configuration: nil)
        let bitmap = try XCTUnwrap(NSBitmapImageRep(data: try XCTUnwrap(snapshot.tiffRepresentation)))
        let scale = Double(bitmap.pixelsWide) / webView.bounds.width
        // the canvas of the frame, a few points inside its corner (the page of the embed has an 8 point margin)
        let x = Int(((frame["x"] as? Double ?? 0) + 3) * scale), y = Int(((frame["y"] as? Double ?? 0) + 3) * scale)
        let canvas = try XCTUnwrap(bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB))
        let luminance = 0.2126 * canvas.redComponent + 0.7152 * canvas.greenComponent + 0.0722 * canvas.blueComponent
        // the unstyled text of a page is black; it needs a light canvas
        XCTAssertGreaterThan(luminance, 0.7, "dark text on a dark canvas: \(canvas), report \(String(describing: ran))")
    }

    func testBlockInTheRealEditorCannotReachTheVaultTheBridgeOrTheTopFrame() async throws {
        let page = try String(contentsOf: fixture.appendingPathComponent("Attack.md"), encoding: .utf8)
        let start = try XCTUnwrap(page.range(of: "```html embed\n"))
        let end = try XCTUnwrap(page.range(of: "\n```", range: start.upperBound..<page.endIndex))
        var rejections: [BridgeRejection] = []
        session.controller.bridge.onRejected = { rejections.append($0) }
        try await open([embedBlock(String(page[start.upperBound..<end.lowerBound]))])
        let attackRan = try await report("attack-ran")
        XCTAssertNotNil(attackRan)
        var attacks: [[String: Any]] = []
        for _ in 0..<100 {
            attacks = try await reports().filter { $0["type"] as? String == "attack-fetch" }
            if attacks.count >= 4 { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTAssertEqual(attacks.count, 4, "\(attacks)")
        let secret = try String(contentsOf: fixture.appendingPathComponent("secret.txt"), encoding: .utf8)
        for attack in attacks {
            if let status = attack["status"] as? Int { XCTAssertFalse((200..<300).contains(status), "\(attack)") }
            XCTAssertFalse((attack["body"] as? String ?? "").contains { secret.contains($0) }, "\(attack)")
        }
        try await Task.sleep(for: .milliseconds(500))
        XCTAssertTrue(rejections.contains { $0.reason == "not main frame" && $0.body.contains("attack-bridge") }, "\(rejections)")
        XCTAssertEqual(webView.url, Hosting.editorIndexURL)
    }

    // MARK: an .html file of the vault

    private func fileBlock(_ path: String) -> [String: Any] {
        ["type": "fileAttachment", "attrs": ["fileId": path, "name": (path as NSString).lastPathComponent, "size": 100]]
    }

    func testHtmlFileShowsAsAnEmbedWithItsRelativeAssets() async throws {
        try write("""
            <!doctype html><html><head><link rel="stylesheet" href="style.css"><script src="app.js"></script></head>
            <body><h1 id="t">demo</h1></body></html>
            """, to: "attachments/demo.html")
        try write("h1 { color: rgb(10, 20, 30); }", to: "attachments/style.css")
        try write("addEventListener('DOMContentLoaded', () => parent.postMessage({type: 'file-ran', color: getComputedStyle(document.getElementById('t')).color, origin: location.origin}, '*'));", to: "attachments/app.js")
        try await open([fileBlock("attachments/demo.html")])
        let ran = try await report("file-ran")
        let seen = try await reports(), geometry = try await frameGeometry()
        XCTAssertEqual(ran?["color"] as? String, "rgb(10, 20, 30)", "\(seen) \(String(describing: geometry))")
        let frame = try await frameGeometry()
        XCTAssertEqual(frame?["sandbox"] as? String, "allow-scripts")
    }

    func testHtmlFileCannotReadOutsideItsFolderOrTheVault() async throws {
        try write("""
            <!doctype html><body><script src="../outside.js"></script><script src="basa://files/outside.js"></script>
            <script>
            Promise.all([fetch('../secret.txt'), fetch('basa://files/secret.txt')].map((p) => p.then((r) => r.status, () => null)))
              .then((s) => parent.postMessage({type: 'file-probe', statuses: s, leaked: window.leaked === true}, '*'));
            </script></body>
            """, to: "attachments/demo.html")
        try write("window.leaked = true;", to: "outside.js")
        try await open([fileBlock("attachments/demo.html")])
        let probe = try await report("file-probe")
        XCTAssertNotNil(probe)
        XCTAssertEqual(probe?["leaked"] as? Bool, false, "a script outside the folder ran")
        for status in probe?["statuses"] as? [Any] ?? [] { XCTAssertFalse((status as? Int).map { (200..<300).contains($0) } ?? false, "\(String(describing: probe))") }
    }

    /// The Open of an HTML file's frame, in the real editor: the host is asked, with the vault-relative path, to show the file
    /// as a page, and the editor page itself stays where it is.
    func testOpenOnAnHtmlFileAsksTheHostToShowItAsAPage() async throws {
        try write("<!doctype html><body><h1>demo</h1></body>", to: "attachments/demo.html")
        var asked: [String] = []
        session.onOpenHtmlFile = { asked.append($0); return true }
        try await open([fileBlock("attachments/demo.html")])
        // Open stays disabled until the host has answered fileExists and embedFolder; a click before that does nothing
        var ready = false
        for _ in 0..<100 where !ready {
            ready = try await evaluate("return document.querySelector('.ProseMirror .file-block .file-open:enabled') !== null;") as? Bool == true
            if !ready { try await Task.sleep(for: .milliseconds(100)) }
        }
        XCTAssertTrue(ready, "Open was never enabled")
        let clicked = try await evaluate("""
            const buttons = [...document.querySelectorAll('.ProseMirror .file-block button')];
            buttons.find((b) => b.textContent === 'Open')?.click();
            return buttons.map((b) => b.textContent);
            """) as? [String]
        XCTAssertEqual(clicked, ["Open", "Save a copy"], "an Open next to Save a copy")
        for _ in 0..<50 where asked.isEmpty { try await Task.sleep(for: .milliseconds(100)) }
        XCTAssertEqual(asked, ["attachments/demo.html"])
        XCTAssertEqual(webView.url, Hosting.editorIndexURL, "the editor page itself is not navigated")
    }
}

/// What `basa://embed/<id>/<path>` serves for an `.html` file of the vault: the files of its folder and nothing else.
@MainActor
final class EmbedFolderServingTests: XCTestCase {
    private var root: URL!
    private var store: EmbedStore!
    private var sources: SchemeSources!

    override func setUp() async throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("embed-folder-\(UUID().uuidString)")
        let folder = root.appendingPathComponent("attachments")
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("sub"), withIntermediateDirectories: true)
        try "<h1>demo</h1>".write(to: folder.appendingPathComponent("demo.html"), atomically: true, encoding: .utf8)
        try "h1 { color: red; }".write(to: folder.appendingPathComponent("style.css"), atomically: true, encoding: .utf8)
        try "1".write(to: folder.appendingPathComponent("sub/a.js"), atomically: true, encoding: .utf8)
        try "secret".write(to: root.appendingPathComponent("outside.js"), atomically: true, encoding: .utf8)
        try FileManager.default.createSymbolicLink(at: folder.appendingPathComponent("link.js"), withDestinationURL: root.appendingPathComponent("outside.js"))
        try FileManager.default.createSymbolicLink(at: folder.appendingPathComponent("dir"), withDestinationURL: root)
        for (name, text) in [
            ("Note.md", "# private"), ("Note.MARKDOWN", "private"), ("board.canvas", "{}"),
            ("Note (conflict claude 2026-11-14 10-00-00).md", "private"), ("Page.md\(legacyTempMarker())0123456789ab", "private"),
            (".basa-tmp-0123456789ab", "private"), ("sub/.hidden.css", "x"), (".obsidian/app.js", "x"),
            (".obsidian/page.html", "<p>hidden</p>"), ("other.html", "<p>other</p>"), ("data.json", "{}"), ("sub/pic.png", "x"),
            ("sub/font.woff2", "x"), ("notes.txt", "x"), ("Note.md.css", "x"),
        ] {
            let file = folder.appendingPathComponent(name)
            try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try text.write(to: file, atomically: true, encoding: .utf8)
        }
        try FileManager.default.createSymbolicLink(at: folder.appendingPathComponent("alias.css"), withDestinationURL: folder.appendingPathComponent("Note.md"))
        try "# home".write(to: root.appendingPathComponent("Home.md"), atomically: true, encoding: .utf8)
        try FileManager.default.createDirectory(at: root.appendingPathComponent(".trash"), withIntermediateDirectories: true)
        try "x".write(to: root.appendingPathComponent(".trash/old.css"), atomically: true, encoding: .utf8)
        try FileManager.default.createDirectory(at: root.appendingPathComponent(".obsidian"), withIntermediateDirectories: true)
        try "x".write(to: root.appendingPathComponent(".obsidian/app.js"), atomically: true, encoding: .utf8)
        store = EmbedStore()
        let router = BridgeRouter()
        store.register(with: router)
        for (id, folder) in [("f1", "attachments"), ("froot", ""), ("fup", ".."), ("fnone", "missing"), ("fhid", "attachments/.obsidian")] {
            let reply = try await router.route(["type": "embedFolder", "embedId": id, "folder": folder]) as? [String: Bool]
            XCTAssertEqual(reply?["ok"], true)
        }
        let embeds = store!
        sources = SchemeSources(editorRoots: [], vaultRoot: root, embed: { embeds.html(for: $0) })
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: root)
    }

    private func get(_ url: String, range: String? = nil) -> ServedResponse {
        BasaSchemeHandler.serve(url: URL(string: url), range: range, method: "GET", sources: sources)
    }

    func testPageAndItsRelativeFilesAreServedUnderTheEmbedPolicy() throws {
        let page = get("basa://embed/f1/demo.html")
        XCTAssertEqual(page.status, 200)
        XCTAssertEqual(page.headers["Content-Type"], "text/html; charset=utf-8")
        let body = String(decoding: page.body, as: UTF8.self)
        XCTAssertTrue(body.hasPrefix("<!doctype html>\n<h1>demo</h1>") && body.contains("embed-height"), body)
        XCTAssertEqual(page.headers["Content-Length"], String(page.body.count))
        let policy = try XCTUnwrap(page.headers["Content-Security-Policy"]).components(separatedBy: "; ")
        XCTAssertTrue(policy.contains("script-src 'unsafe-inline' https: basa://embed"), "\(policy)")
        XCTAssertTrue(policy.contains("style-src 'unsafe-inline' https: basa://embed"), "\(policy)")
        // the page may load files from its folder but never read them, and never reach the vault's own host
        XCTAssertTrue(policy.contains("connect-src https:"), "\(policy)")
        XCTAssertTrue(policy.contains("default-src 'none'") && policy.contains("frame-ancestors basa://editor"), "\(policy)")
        XCTAssertFalse(policy.joined().contains("basa://files"))
        XCTAssertNil(page.headers["Access-Control-Allow-Origin"])

        let style = get("basa://embed/f1/style.css")
        XCTAssertEqual(style.status, 200)
        XCTAssertEqual(style.headers["Content-Type"], "text/css; charset=utf-8")
        XCTAssertEqual(style.body, Data("h1 { color: red; }".utf8))
        XCTAssertEqual(get("basa://embed/f1/sub/a.js").status, 200)
        XCTAssertEqual(BasaSchemeHandler.serve(url: URL(string: "basa://embed/f1/demo.html"), range: nil, method: "HEAD", sources: sources).body, Data())
    }

    /// The user's notes are not assets of a page: whatever folder the page is in.
    func testNotesHiddenFilesAndConflictCopiesAreNeverServed() {
        for url in [
            "basa://embed/f1/Note.md", "basa://embed/f1/Note.MARKDOWN", "basa://embed/f1/board.canvas",
            "basa://embed/f1/Note%20(conflict%20claude%202026-11-14%2010-00-00).md", "basa://embed/f1/Page.md\(legacyTempMarker())0123456789ab",
            "basa://embed/f1/sub/.hidden.css", "basa://embed/f1/.obsidian/app.js", "basa://embed/f1/.basa-tmp-0123456789ab",
            // a symlink inside the folder to a note inside the folder
            "basa://embed/f1/alias.css",
            // the vault root as the folder: notes, hidden folders and the notes of other folders
            "basa://embed/froot/Home.md", "basa://embed/froot/attachments/Note.md", "basa://embed/froot/.trash/old.css",
            "basa://embed/froot/.obsidian/app.js", "basa://embed/froot/attachments/.obsidian/app.js",
            // a page that lives in a hidden folder gets nothing, not even its own files
            "basa://embed/fhid/app.js", "basa://embed/fhid/page.html",
        ] {
            XCTAssertEqual(get(url).status, 404, url)
        }
    }

    func testEverythingElseOfTheFolderIsServed() {
        for url in [
            "basa://embed/f1/demo.html", "basa://embed/f1/other.html", "basa://embed/f1/data.json", "basa://embed/f1/sub/a.js",
            "basa://embed/f1/sub/pic.png", "basa://embed/f1/sub/font.woff2", "basa://embed/f1/notes.txt", "basa://embed/f1/Note.md.css",
            "basa://embed/froot/outside.js", "basa://embed/froot/attachments/style.css",
        ] {
            XCTAssertEqual(get(url).status, 200, url)
        }
    }

    func testNothingOutsideTheFolderIsServed() {
        for url in [
            "basa://embed/f1/../outside.js", "basa://embed/f1/%2e%2e/outside.js", "basa://embed/f1/sub/../../outside.js",
            "basa://embed/f1/link.js", "basa://embed/f1/dir/outside.js", "basa://embed/f1/sub", "basa://embed/f1/",
            "basa://embed/f1/missing.css",
        ] {
            XCTAssertEqual(get(url).status, 404, url)
        }
    }

    func testAFolderOutsideTheVaultOrMissingServesNothing() {
        XCTAssertEqual(get("basa://embed/fup/outside.js").status, 404)
        XCTAssertEqual(get("basa://embed/fnone/demo.html").status, 404)
        XCTAssertEqual(get("basa://embed/unregistered/demo.html").status, 404)
        // the vault root is a folder like any other
        XCTAssertEqual(get("basa://embed/froot/outside.js").status, 200)
        XCTAssertEqual(get("basa://embed/froot/attachments/demo.html").status, 200)
    }

    func testNoVaultServesNoFolder() {
        let none = SchemeSources(editorRoots: [], vaultRoot: nil, embed: { [store] in store!.html(for: $0) })
        XCTAssertEqual(BasaSchemeHandler.serve(url: URL(string: "basa://embed/f1/demo.html"), range: nil, method: "GET", sources: none).status, 404)
    }

    func testAFolderIdIsNotAnEmbedOfItsOwn() {
        // `/f1` alone asks for the HTML of an embed block `f1`, which does not exist; the folder is never served as a page
        XCTAssertEqual(get("basa://embed/f1").status, 404)
        XCTAssertEqual(get("basa://embed/folder:f1").status, 404)
    }

    func testAByteOrderMarkDoesNotBecomeALineOfThePage() throws {
        try (Data([0xEF, 0xBB, 0xBF]) + Data("<p>bom</p>".utf8)).write(to: root.appendingPathComponent("attachments/bom.html"))
        let body = get("basa://embed/f1/bom.html").body
        XCTAssertTrue(String(decoding: body, as: UTF8.self).hasPrefix("<!doctype html>\n<p>bom</p>"))
        XCTAssertFalse(body.contains(0xEF))
    }

    func testBlocksKeepTheirOwnPolicyWithoutTheEmbedHost() throws {
        let policy = BasaSchemeHandler.serve(url: URL(string: "basa://embed/f1"), range: nil, method: "GET", sources: SchemeSources(
            editorRoots: [], vaultRoot: root, embed: { $0 == "f1" ? Data("x".utf8) : nil }
        )).headers["Content-Security-Policy"] ?? ""
        XCTAssertFalse(policy.contains("basa://embed;") || policy.contains("https: basa://embed"), policy)
        XCTAssertTrue(policy.contains("script-src 'unsafe-inline' https:;"), policy)
    }
}
