import AppKit
import XCTest
@testable import Basa

/// A template fills the page a tab has open (`page.applyTemplate`), with the real core and the real editor in a web view: the
/// file changes behind the editor, and the vault raises no change event for the writes of its own process, so the host loads the
/// page again. The editor then shows the body, holds the file's revision as its base, hides "Start with a template" and has the
/// caret in the body.
@MainActor
final class NewPageFillWebTests: XCTestCase {
    private let page = "Nw3_x9Lm-0aBcD2e"
    private var root: URL!
    private var store: FFIVaultStore!
    private var host: PageHost!
    private var window: NSWindow!

    override func setUp() async throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("fill-tests-\(UUID().uuidString)")
        root = base.appendingPathComponent("vault", isDirectory: true)
        try FileManager.default.createDirectory(at: root.appendingPathComponent("Templates"), withIntermediateDirectories: true)
        try "---\nid: \"Tp3_x9Lm-0aBcD2e\"\nkind: templates\n---\n".write(to: root.appendingPathComponent("Templates.md"), atomically: true, encoding: .utf8)
        try "---\nid: \"Mt3_x9Lm-0aBcD2e\"\nicon: \"📝\"\n---\n## Agenda\n\nFirst topic for {{title}}\n"
            .write(to: root.appendingPathComponent("Templates/Weekly.md"), atomically: true, encoding: .utf8)
        store = try await FFIVaultStore.open(path: root.path, stateRoot: base.appendingPathComponent("state").path)
        addTeardownBlock {
            EditCoordinator.isFreshPage = { _ in false }
            try? FileManager.default.removeItem(at: base)
        }
        // New page, as the shell makes it, then the page view over it
        let create = #"{"type":"execute","commandId":"c1","commands":[{"type":"page.create","id":"\#(page)","parentId":null,"now":1,"title":"Untitled"}],"bases":{"\#(page)":null}}"#
        let made = await store.execute(json: create)
        XCTAssertTrue(made.contains(#""ok":true"#), made)
        EditCoordinator.isFreshPage = { [page] in $0 == page }
        host = PageHost(store: store, pageID: page, onOpenPage: { _, _, _ in }, onOpenTag: { _ in }, onOpenToday: { _ in })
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
        await waitUntil(20) { self.host.renderedPageID == self.page }
        XCTAssertEqual(host.renderedPageID, page, "the editor drew the new page")
        try await host.session.send(.debugEnable)
    }

    private func waitUntil(_ seconds: Double, _ condition: @escaping () -> Bool) async {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end, !condition() { try? await Task.sleep(for: .milliseconds(20)) }
    }

    private func evaluate(_ script: String) async throws -> Any? {
        try await host.session.controller.webView.callAsyncJavaScript(script, contentWorld: .page)
    }

    private var stripShown: Bool {
        get async throws { try await evaluate("return document.querySelector('.template-strip') !== null") as? Bool ?? false }
    }

    /// The editor's state: the text of its body, its base revision and the caret.
    private func state() async throws -> [String: Any] {
        let found = await host.session.requestState()
        return try XCTUnwrap(found)
    }

    /// Polls `requestState` until its text has `word`, or the time is up; returns the last state.
    private func state(containing word: String, seconds: Double = 10) async throws -> [String: Any] {
        let end = Date().addingTimeInterval(seconds)
        var latest = try await state()
        while Date() < end, !(latest["text"] as? String ?? "").contains(word) {
            try await Task.sleep(for: .milliseconds(50))
            latest = try await state()
        }
        return latest
    }

    private func fileRevision() async throws -> String { try await store.readPage(id: page).revision }

    // MARK: Tests

    func testAStarterAppliedToTheOpenNewPageIsLoadedIntoItsEditor() async throws {
        let empty = try await state()
        XCTAssertFalse((empty["text"] as? String ?? "").contains("Agenda"))
        let emptyRevision = try XCTUnwrap(empty["revision"] as? String)
        let offered = try await stripShown
        XCTAssertTrue(offered, "control: the new page offers its templates before one is chosen")

        let folder = try XCTUnwrap(StarterLibrary.bundled().first { $0.id == "Meeting notes" }).folder
        let files = try StarterLibrary.files(in: folder, named: "Meeting notes")
        let commands = PageCommands(store: store)
        try await commands.applyFolder(files, to: page)

        let filled = try await state(containing: "Agenda")
        XCTAssertTrue((filled["text"] as? String ?? "").contains("Agenda"), "the body is in the editor: \(filled["text"] ?? "")")
        let revision = try await fileRevision()
        XCTAssertNotEqual(revision, emptyRevision, "the file changed")
        XCTAssertEqual(filled["revision"] as? String, revision, "the editor's base is the file's revision, so typing merges against the filled file")
        XCTAssertEqual(filled["dirty"] as? Bool, false)
        let text = try await evaluate("return document.body.innerText") as? String ?? ""
        XCTAssertTrue(text.contains("Agenda") && text.contains("First topic"), text)
        let strip = try await stripShown
        XCTAssertFalse(strip, "the reload is not the new page, so the strip stays hidden")
        // the caret is at the start of the body
        let from = try XCTUnwrap(filled["selectionFrom"] as? Int)
        XCTAssertLessThanOrEqual(from, 3, "caret at \(from)")
        XCTAssertTrue((filled["blockText"] as? String ?? "").contains("Date:"), "the caret is in the first block of the body: \(filled["blockText"] ?? "")")
    }

    func testATemplateOfTheVaultChosenInTheEditorIsLoadedIntoItsEditor() async throws {
        let mirror = try await store.mirrorJSON()
        let template = try XCTUnwrap((try JSONSerialization.jsonObject(with: Data(mirror.utf8)) as? [[String: Any]])?.first { $0["title"] as? String == "Weekly" }?["id"] as? String)
        let offered = try await stripShown
        XCTAssertTrue(offered, "control: the strip is there")
        // the strip's own choice: the editor sends `page.applyTemplate` with the template's id
        _ = try await host.session.send(.debugExecute(commands: [[
            "type": "page.applyTemplate", "id": page, "templateId": template, "now": 1_763_000_000_000, "tzOffsetMinutes": 0,
        ]]))
        let filled = try await state(containing: "First topic")
        XCTAssertTrue((filled["text"] as? String ?? "").contains("First topic for Weekly"), "\(filled["text"] ?? "")")
        let revision = try await fileRevision()
        XCTAssertEqual(filled["revision"] as? String, revision)
        let strip = try await stripShown
        XCTAssertFalse(strip)
        let title = try await evaluate("return document.querySelector('.page-title').value") as? String
        XCTAssertEqual(title, "Weekly")
    }

    func testNegativeControlAFillThatTheHostDoesNotReloadLeavesTheEditorOnTheEmptyRevision() async throws {
        // the same fill sent straight to the store: no `PageCommands`, no `CommandRouter`, so no reload. The vault raises no
        // change event for its own writes, which is why the host has to reload; without it the editor stays on the empty page
        let emptyRevision = try await fileRevision()
        let folder = try XCTUnwrap(StarterLibrary.bundled().first { $0.id == "Meeting notes" }).folder
        let files = try StarterLibrary.files(in: folder, named: "Meeting notes").map { ["path": $0.path, "text": $0.text] }
        let request: [String: Any] = ["type": "execute", "commandId": "c2", "bases": [:], "commands": [[
            "type": "page.applyTemplate", "id": page, "folderFiles": files, "now": 1_763_000_000_000, "tzOffsetMinutes": 0,
        ] as [String: Any]]]
        let reply = await store.execute(json: String(decoding: try JSONSerialization.data(withJSONObject: request), as: UTF8.self))
        XCTAssertTrue(reply.contains(#""ok":true"#), reply)
        let revision = try await fileRevision()
        XCTAssertNotEqual(revision, emptyRevision, "the file has the body")
        try await Task.sleep(for: .seconds(1.5))
        let state = try await state()
        XCTAssertFalse((state["text"] as? String ?? "").contains("Agenda"), "no reload, no body")
        XCTAssertEqual(state["revision"] as? String, emptyRevision, "the editor still holds the empty revision as its base")
        XCTAssertNotEqual(state["revision"] as? String, revision)
    }
}
