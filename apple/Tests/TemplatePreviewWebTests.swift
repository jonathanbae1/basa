import AppKit
import CryptoKit
import WebKit
import XCTest
@testable import Basa

// The preview with the real parts: a starter folder opened by the core as a temporary vault (`FFIVaultStore.open(path:stateRoot:)`)
// and drawn by the real editor in a web view that keeps nothing. The page host is checked against the editor's own output, so
// these tests check that the preview shows the title, the views, the rows, and offers no editing.

@MainActor
final class TemplatePreviewCoreTests: TemplatePickerTestCase {
    /// Where the core would put the index state of `vault` under `stateRoot`: `<root>/vaults/<first 32 hex of the SHA-256 of
    /// the canonical path>` (`base_store::state_dir_for`).
    private func stateDirectory(of vault: URL, under stateRoot: URL) -> URL {
        // `resolvingSymlinksInPath` drops `/private`, which the core's `canonicalize` keeps
        let canonical = realpath(vault.path, nil).map { pointer -> String in
            defer { free(pointer) }
            return String(cString: pointer)
        } ?? vault.path
        let key = SHA256.hash(data: Data(canonical.utf8)).map { String(format: "%02x", $0) }.joined().prefix(32)
        return stateRoot.appendingPathComponent("vaults").appendingPathComponent(String(key))
    }

    func testAStarterFolderIsOpenedByTheCoreInATemporaryVaultAndItsStateStaysInTheTemporaryDirectory() async throws {
        try makeStarterFolder("Reading list")
        let before = listing(bundle)
        let vault = try await PreviewVault.open(folder: bundle.appendingPathComponent("Reading list"), name: "Reading list", in: scratch, opener: realOpener())
        let appState = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/Basa")
        XCTAssertFalse(
            FileManager.default.fileExists(atPath: stateDirectory(of: vault.vaultRoot, under: appState).path),
            "the temporary vault left no state in the user's state directory"
        )

        let store = try XCTUnwrap(vault.store)
        let nodes = try await store.pageTree()
        XCTAssertEqual(nodes.filter { $0.parentID == nil }.map(\.title), ["Reading list"])
        XCTAssertEqual(Set(nodes.compactMap { $0.parentID == vault.rootPage ? $0.title : nil }), ["Dune", "Emma"], "the sample rows are in the vault")
        let copy = listing(vault.vaultRoot)

        let link = FakeLink()
        let host = fakeHost(link: link)
        await host.present(TemplatePreviewContent(store: store, root: vault.rootPage, vaultRoot: vault.vaultRoot))
        let row = try XCTUnwrap(nodes.first { $0.title == "Dune" })
        await host.open(row.id)

        let mirror = try XCTUnwrap(link.delivered.first { $0["type"] as? String == "mirror" }?["pages"] as? [[String: Any]])
        XCTAssertEqual(mirror.count, 3)
        let loads = link.delivered.filter { $0["type"] as? String == "loadPage" }
        XCTAssertEqual(loads.compactMap { $0["pageId"] as? String }, [vault.rootPage, row.id])
        XCTAssertTrue(loads.allSatisfy { $0["readOnly"] as? Bool == true })
        XCTAssertEqual((loads.first?["doc"] as? [String: Any])?["type"] as? String, "doc")
        XCTAssertEqual(host.trail.map(\.title), ["Reading list", "Dune"])

        XCTAssertEqual(listing(vault.vaultRoot), copy, "reading and showing the pages wrote nothing into the copy")
        XCTAssertTrue(
            FileManager.default.fileExists(atPath: stateDirectory(of: vault.vaultRoot, under: vault.stateRoot).path),
            "the index state is under the temporary state directory (control: the check above looks at the real thing)"
        )
        XCTAssertEqual(listing(bundle), before)
        host.unload()
        await vault.close()
        XCTAssertEqual(previewDirectories(), [])
    }

    func testTheGalleryModelOpensARealStarterAndClosesItWithTheSheet() async throws {
        try makeStarterFolder("Reading list")
        let templates = templatesModel(starters: [starter("Reading list")])
        let scratch = scratch!
        let link = FakeLink()
        let picker = TemplatePickerModel(
            templates: templates, store: FakeVaultStore(),
            openStarter: { starter in
                try await PreviewVault.open(folder: starter.folder, name: starter.folder.lastPathComponent, in: scratch) { vault, state in
                    try await FFIVaultStore.open(path: vault.path, stateRoot: state.path)
                }
            },
            makeHost: { self.fakeHost(link: link) }, onUse: { _ in }
        )
        picker.select(.starter("Reading list"))
        await picker.settled()
        XCTAssertNil(picker.failure)
        XCTAssertEqual(previewDirectories().count, 1)
        XCTAssertEqual(picker.host?.trail.map(\.title), ["Reading list"])
        picker.select(nil)
        await picker.settled()
        XCTAssertEqual(previewDirectories(), [])
        await picker.shutdown()
    }

    // MARK: Placeholders: the preview has what Use gives

    func testThePreviewFillsThePlaceholdersAsUseDoes() async throws {
        try makeDatedStarter("Budget")
        let now = Date()
        let preview = try await PreviewVault.open(
            folder: bundle.appendingPathComponent("Budget"), name: "Budget", in: scratch,
            commands: { PageCommands(store: $0, now: { now }, makeID: { "preview-root" }) }, opener: realOpener()
        )
        let (used, _) = try await emptyVault("used")
        let model = TemplatesModel(
            index: { "[]" }, markdown: { _ in "" },
            commands: PageCommands(store: used, now: { now }, makeID: { "used-root" }), starters: [starter("Budget")]
        )
        let made = await model.use(.starter("Budget"))
        XCTAssertEqual(made, "used-root", model.errorMessage ?? "")

        func paycheck(_ store: any VaultStore) async throws -> [String: Any] {
            let all = try await entries(store)
            return try XCTUnwrap(all.first { $0["title"] as? String == "Paycheck" })
        }
        let previewed = try await paycheck(try XCTUnwrap(preview.store))
        let usedRow = try await paycheck(used)
        let expected = nineDaysAgo(now)
        XCTAssertEqual((previewed["properties"] as? [String: Any])?["date"] as? String, expected, "the preview's row has the filled date")
        XCTAssertEqual((usedRow["properties"] as? [String: Any])?["date"] as? String, expected, "and so has the used copy's")
        XCTAssertEqual(previewed["parent"] as? String, "preview-root")
        XCTAssertEqual(usedRow["parent"] as? String, "used-root")

        // the row template keeps its placeholder in both, as Use keeps it
        for store in [try XCTUnwrap(preview.store), used] as [any VaultStore] {
            let all = try await entries(store)
            let template = all.first { $0["title"] as? String == "Monthly bill" }
            let text = String(decoding: try JSONSerialization.data(withJSONObject: try XCTUnwrap(template)), as: UTF8.self)
            XCTAssertTrue(text.contains("{{date}}"), "the template keeps its placeholder: \(text)")
        }
        await preview.close()
    }

    func testNegativeControlARawCopyOfTheFolderKeepsThePlaceholder() async throws {
        // what the preview did before: the bundle's files as they are. This is what the test above must be able to tell apart
        try makeDatedStarter("Budget")
        let raw = scratch.appendingPathComponent("raw", isDirectory: true)
        try FileManager.default.createDirectory(at: raw, withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: bundle.appendingPathComponent("Budget"), to: raw.appendingPathComponent("vault"))
        let store = try await FFIVaultStore.open(path: raw.appendingPathComponent("vault").path, stateRoot: raw.appendingPathComponent("state").path)
        let all = try await entries(store)
        let row = try XCTUnwrap(all.first { $0["title"] as? String == "Paycheck" })
        let date = (row["properties"] as? [String: Any])?["date"] as? String
        XCTAssertNotEqual(date, nineDaysAgo(Date()), "a raw copy has no filled date")
        XCTAssertTrue(date == nil || date?.contains("{{") == true, "it reads as \(String(describing: date))")
    }
}

@MainActor
final class TemplatePreviewWebTests: TemplatePickerTestCase {
    /// What a reader sees: the text of the page and the values of its read-only fields (the title, the cells).
    private func text(of host: TemplatePreviewHost) async throws -> String {
        let session = try XCTUnwrap(host.session)
        return try await session.controller.webView.callAsyncJavaScript(
            "return document.body.innerText + '\\n' + [...document.querySelectorAll('input,textarea')].map(e => e.value).join('\\n');",
            contentWorld: .page
        ) as? String ?? ""
    }

    private func evaluate(_ script: String, in host: TemplatePreviewHost) async throws -> Any? {
        let session = try XCTUnwrap(host.session)
        return try await session.controller.webView.callAsyncJavaScript(script, contentWorld: .page)
    }

    /// The editor reports a page drawn after the next animation frame, which a web view gets only while it is in a window the
    /// user could see (a transparent, hidden or off-screen window gets it late or never). So the window is shown: ordered front
    /// without becoming key or main, and ignoring the mouse. A window the system does not call visible (the machine is locked,
    /// the app is hidden) skips the test, since there is no frame to measure.
    private func showWindow(for host: TemplatePreviewHost) async throws -> NSWindow {
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1000, height: 700), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.ignoresMouseEvents = true
        window.contentView = try XCTUnwrap(host.session).controller.webView
        window.orderFrontRegardless()
        shownWindow = window
        await waitUntil(10) { window.occlusionState.contains(.visible) }
        guard window.occlusionState.contains(.visible) else {
            window.close()
            throw XCTSkip("the window is not visible, so the web view has no animation frames")
        }
        return window
    }

    private var shownWindow: NSWindow?

    private func waitForFrame(_ host: TemplatePreviewHost) async {
        for second in 0..<15 {
            await waitUntil(2) { host.phase == .shown }
            if host.phase == .shown { return }
            // no animation frame came: the system may not have counted the window visible yet; order it front again
            print("PREVIEW-TEST no frame after \((second + 1) * 2) s, window visible: \(shownWindow?.occlusionState.contains(.visible) ?? false)")
            shownWindow?.orderFrontRegardless()
        }
    }

    private func open(_ name: String) async throws -> PreviewVault {
        try makeStarterFolder(name)
        return try await PreviewVault.open(folder: bundle.appendingPathComponent(name), name: name, in: scratch) { vault, state in
            try await FFIVaultStore.open(path: vault.path, stateRoot: state.path)
        }
    }

    func testTheRealEditorDrawsAStarterReadOnlyWithItsViewsAndRows() async throws {
        let host = TemplatePreviewHost.makeWeb(preferences: { [:] })
        let window = try await showWindow(for: host)
        defer { window.close() }
        var rendered: [String] = []
        try XCTUnwrap(host.session).onBridgeMessage = { body in
            if body["type"] as? String == "pageRendered", let page = body["pageId"] as? String { rendered.append(page) }
        }
        let preview = try XCTUnwrap(host.session).controller.webView
        XCTAssertFalse(preview.configuration.websiteDataStore.isPersistent, "the preview's web view keeps nothing")
        XCTAssertTrue(WKWebsiteDataStore.default().isPersistent, "negative control: the app's own data store is persistent")
        let first = try await open("Reading list")
        let began = ContinuousClock.now
        await host.present(TemplatePreviewContent(store: try XCTUnwrap(first.store), root: first.rootPage, vaultRoot: first.vaultRoot))
        await waitForFrame(host)
        let cold = ContinuousClock.now - began
        XCTAssertEqual(host.phase, .shown, "the editor reported the page drawn")

        // the page as the editor draws it: its title, the views as tabs, the rows of the table with their values
        var body = try await text(of: host)
        for _ in 0..<100 where !body.contains("Frank Herbert") {
            try await Task.sleep(for: .milliseconds(50))
            body = try await text(of: host)
        }
        for expected in ["Reading list", "All", "By status", "Dune", "Emma", "Frank Herbert", "Jane Austen", "Books to read."] {
            XCTAssertTrue(body.contains(expected), "the preview does not show “\(expected)”:\n\(body)")
        }
        let tabs = try await evaluate("return [...document.querySelectorAll('[role=tab]')].map(t => t.textContent.trim());", in: host) as? [String]
        XCTAssertEqual(tabs, ["All", "By status"])
        let editable = try await evaluate("return [...document.querySelectorAll('[contenteditable=\"true\"]')].map(e => e.outerHTML.slice(0, 200));", in: host) as? [String]
        XCTAssertEqual(editable, [], "nothing in the preview can be edited")
        let inputs = try await evaluate("return [...document.querySelectorAll('textarea,input')].filter(e => !e.readOnly && !e.disabled).map(e => e.outerHTML.slice(0, 200));", in: host) as? [String]
        XCTAssertEqual(inputs, [], "no field of the preview takes input")

        // a view tab works, as in the editor: the board groups the rows by status
        _ = try await evaluate("[...document.querySelectorAll('[role=tab]')].find(t => t.textContent.includes('By status')).click(); return true;", in: host)
        var board = ""
        for _ in 0..<60 where !board.contains("To read") {
            try await Task.sleep(for: .milliseconds(50))
            board = try await text(of: host)
        }
        XCTAssertTrue(board.contains("To read") && board.contains("Reading"), "the board has its columns:\n\(board)")

        // a second starter goes into the same web view: this is the warm time
        let second = try await open("Syllabus")
        let begun = ContinuousClock.now
        await host.present(TemplatePreviewContent(store: try XCTUnwrap(second.store), root: second.rootPage, vaultRoot: second.vaultRoot))
        await waitForFrame(host)
        let warm = ContinuousClock.now - begun
        XCTAssertEqual(host.phase, .shown)
        XCTAssertEqual(host.trail.map(\.title), ["Syllabus"])
        let own = try XCTUnwrap(host.lastFrame)

        // a row opens inside the preview and the way back is the trail
        let secondTree = try await XCTUnwrap(second.store).pageTree()
        let rowID = try XCTUnwrap(secondTree.first { $0.title == "Dune" }?.id)
        let rowBegan = ContinuousClock.now
        await host.open(rowID)
        await waitForFrame(host)
        let rowTime = ContinuousClock.now - rowBegan
        XCTAssertEqual(host.trail.map(\.title), ["Syllabus", "Dune"])
        var rowText = ""
        for _ in 0..<60 where !rowText.contains("A book about a desert planet.") {
            try await Task.sleep(for: .milliseconds(50))
            rowText = try await text(of: host)
        }
        XCTAssertTrue(rowText.contains("A book about a desert planet."), "the row's body:\n\(rowText)")

        // negative control: the same page loaded as editable has fields that take input, so the check above can see one
        let firstStore = try XCTUnwrap(first.store)
        let editableLoad = try await firstStore.openPage(id: first.rootPage).load()
        var message = try XCTUnwrap(PageEditFlow.parse(editableLoad))
        XCTAssertEqual(message["readOnly"] as? Bool, false)
        message["generation"] = 10_000
        await host.present(TemplatePreviewContent(store: firstStore, root: first.rootPage, vaultRoot: first.vaultRoot))
        await waitForFrame(host)
        _ = try await XCTUnwrap(host.session).send(.raw(message))
        var openFields: [String] = []
        for _ in 0..<60 where openFields.isEmpty {
            try await Task.sleep(for: .milliseconds(50))
            openFields = try await evaluate("return [...document.querySelectorAll('textarea,input')].filter(e => !e.readOnly && !e.disabled).map(e => e.outerHTML.slice(0, 80));", in: host) as? [String] ?? []
        }
        XCTAssertFalse(openFields.isEmpty, "an editable page has fields that take input")

        // the editor was given the preview's pages and nothing else: a session that has no initial load sends the editor its
        // fixture page (`page-1`) once the bundle has loaded
        try await Task.sleep(for: .seconds(1))
        XCTAssertFalse(rendered.contains(EditorSession.fixturePageId), "the fixture page reached the preview: \(rendered)")
        XCTAssertTrue(rendered.contains(first.rootPage) && rendered.contains(second.rootPage), "\(rendered)")
        let report = String(
            format: "PREVIEW-TIMING cold(first starter, editor loading included)=%.0f ms, warm(second starter, same web view)=%.0f ms (host-reported %.0f ms), row=%.0f ms",
            TemplatePreviewHost.milliseconds(cold), TemplatePreviewHost.milliseconds(warm), TemplatePreviewHost.milliseconds(own),
            TemplatePreviewHost.milliseconds(rowTime)
        )
        print(report)
        add(XCTAttachment(string: report))
        host.unload()
        await first.close()
        await second.close()
    }

    /// The time the user waits: from choosing a template to the editor's first frame of it, the copy, the core's open and
    /// the render included.
    func testFromChoosingATemplateToTheFirstFrame() async throws {
        try makeStarterFolder("Reading list")
        try makeStarterFolder("Syllabus")
        let starters = [starter("Reading list"), starter("Syllabus")]
        let model = TemplatesModel(
            index: { "[]" }, markdown: { _ in "" },
            commands: PageCommands(store: FakeVaultStore(), now: { Date() }, makeID: { "id" }), starters: starters
        )
        let scratch = scratch!
        let appVault = try await PreviewVault.open(folder: bundle.appendingPathComponent("Reading list"), name: "Reading list", in: scratch) { vault, state in
            try await FFIVaultStore.open(path: vault.path, stateRoot: state.path)
        }
        let appStore = try XCTUnwrap(appVault.store)
        let appTree = try await appStore.pageTree()
        let rowID = try XCTUnwrap(appTree.first { $0.title == "Dune" }?.id)
        let picker = TemplatePickerModel(
            templates: model, store: appStore,
            openStarter: { starter in
                try await PreviewVault.open(folder: starter.folder, name: starter.folder.lastPathComponent, in: scratch) { vault, state in
                    try await FFIVaultStore.open(path: vault.path, stateRoot: state.path)
                }
            },
            makeHost: { TemplatePreviewHost.makeWeb(preferences: { [:] }) }, onUse: { _ in }
        )
        // as the gallery does while it is on screen: the host exists before a card is clicked
        picker.prepare()
        let host = try XCTUnwrap(picker.host)
        let window = try await showWindow(for: host)
        defer { window.close() }

        var frames: [PageID: ContinuousClock.Instant] = [:]
        host.onFrame = { page, _ in frames[page] = ContinuousClock.now }
        func measure(_ choice: TemplateChoice, root: @escaping () -> PageID?) async throws -> Double {
            frames = [:]
            let began = ContinuousClock.now
            picker.select(choice)
            await picker.settled()
            await waitUntil(30) { root().map { frames[$0] != nil } ?? false }
            let rootID = try XCTUnwrap(root(), "no page on screen for \(choice)")
            if frames[rootID] == nil {
                let seen = try await text(of: host)
                let hidden = try await evaluate("return document.visibilityState;", in: host)
                XCTFail("no frame for \(choice); visibility \(String(describing: hidden)); window visible \(window.occlusionState.contains(.visible)); text: \(seen.prefix(300))")
            }
            let drawn = try XCTUnwrap(frames[rootID], "no first frame for \(choice); phase \(host.phase), trail \(host.trail), session status \(host.session?.status ?? "-"), failure \(String(describing: picker.failure))")
            return TemplatePreviewHost.milliseconds(drawn - began)
        }
        let cold = try await measure(.starter("Reading list")) { picker.previewVault?.rootPage }
        let warm = try await measure(.starter("Syllabus")) { picker.previewVault?.rootPage }
        let warmAgain = try await measure(.starter("Reading list")) { picker.previewVault?.rootPage }
        let ofVault = try await measure(.vault(rowID)) { rowID }
        XCTAssertEqual(host.phase, .shown)
        let report = String(
            format: "PREVIEW-TIMING select-to-first-frame: first starter right after the web view was made=%.0f ms, next starters=%.0f / %.0f ms, template of the vault=%.0f ms",
            cold, warm, warmAgain, ofVault
        )
        print(report)
        add(XCTAttachment(string: report))
        XCTAssertLessThan(warm, 1000, "a template appears within a second in a web view that is already loaded")
        await picker.shutdown()
        await appVault.close()
        XCTAssertEqual(previewDirectories(), [])
    }

    func testNegativeControlASessionWithoutAnInitialLoadSendsItsFixturePage() async throws {
        // the check above (no `page-1` in the preview) is only worth something if a session left as it was made does show it
        let session = EditorSession(opener: RecordingOpener(), ephemeral: true)
        var rendered: [String] = []
        session.onBridgeMessage = { body in
            if body["type"] as? String == "pageRendered", let page = body["pageId"] as? String { rendered.append(page) }
        }
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1000, height: 700), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.ignoresMouseEvents = true
        window.contentView = session.controller.webView
        window.orderFrontRegardless()
        defer { window.close() }
        await waitUntil(10) { window.occlusionState.contains(.visible) }
        guard window.occlusionState.contains(.visible) else { throw XCTSkip("the window is not visible") }
        session.start()
        await waitUntil(30) { rendered.contains(EditorSession.fixturePageId) }
        XCTAssertTrue(rendered.contains(EditorSession.fixturePageId))
    }

    /// A calendar or a date filter gives the same rows in the preview as in a used copy, because the row's date is filled in both.
    func testTheLastMonthViewAndTheCalendarShowTheRowInThePreviewAsInUse() async throws {
        try makeDatedStarter("Budget")
        let now = Date()
        let preview = try await PreviewVault.open(
            folder: bundle.appendingPathComponent("Budget"), name: "Budget", in: scratch,
            commands: { PageCommands(store: $0, now: { now }, makeID: { "preview-root" }) }, opener: realOpener()
        )
        let (used, usedFolder) = try await emptyVault("used")
        let model = TemplatesModel(
            index: { "[]" }, markdown: { _ in "" },
            commands: PageCommands(store: used, now: { now }, makeID: { "used-root" }), starters: [starter("Budget")]
        )
        let made = await model.use(.starter("Budget"))
        XCTAssertEqual(made, "used-root", model.errorMessage ?? "")
        // what the preview did before: the bundle's files as they are
        let rawFolder = scratch.appendingPathComponent("raw", isDirectory: true)
        try FileManager.default.createDirectory(at: rawFolder, withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: bundle.appendingPathComponent("Budget"), to: rawFolder.appendingPathComponent("vault"))
        let raw = try await FFIVaultStore.open(path: rawFolder.appendingPathComponent("vault").path, stateRoot: rawFolder.appendingPathComponent("state").path)
        let rawTree = try await raw.pageTree()
        let rawRoot = try XCTUnwrap(rawTree.first { $0.parentID == nil && $0.title == "Budget" }).id

        let host = TemplatePreviewHost.makeWeb(preferences: { [:] })
        let window = try await showWindow(for: host)
        defer { window.close() }

        func snapshot(_ store: any VaultStore, root: PageID, folder: URL) async throws -> (rows: [String], calendar: String) {
            await host.present(TemplatePreviewContent(store: store, root: root, vaultRoot: folder))
            await waitForFrame(host)
            XCTAssertEqual(host.phase, .shown)
            let script = "return [...document.querySelectorAll('[data-database-row-id]')].map(r => (r.innerText + ' ' + [...r.querySelectorAll('input')].map(i => i.value).join(' ')).replace(/\\s+/g, ' ').trim());"
            var rows: [String] = []
            for _ in 0..<40 where rows.isEmpty {
                try await Task.sleep(for: .milliseconds(50))
                rows = try await evaluate(script, in: host) as? [String] ?? []
            }
            _ = try await evaluate("[...document.querySelectorAll('[role=tab]')].find(t => t.textContent.includes('Calendar')).click(); return true;", in: host)
            try await Task.sleep(for: .milliseconds(600))
            return (rows, try await text(of: host))
        }
        let previewed = try await snapshot(try XCTUnwrap(preview.store), root: preview.rootPage, folder: preview.vaultRoot)
        let usedView = try await snapshot(used, root: "used-root", folder: usedFolder)
        let rawView = try await snapshot(raw, root: rawRoot, folder: rawFolder.appendingPathComponent("vault"))

        XCTAssertEqual(previewed.rows.count, 1, "the Last month view has the row: \(previewed.rows)")
        XCTAssertTrue(previewed.rows.first?.contains("Paycheck") == true)
        XCTAssertEqual(previewed.rows, usedView.rows, "the same row, the same date")
        XCTAssertEqual(previewed.calendar, usedView.calendar, "the same calendar")
        let formatter = DateFormatter()
        formatter.dateFormat = "yyyy-MM"
        formatter.locale = Locale(identifier: "en_US_POSIX")
        if nineDaysAgo(now).hasPrefix(formatter.string(from: now)) {
            XCTAssertTrue(previewed.calendar.contains("Paycheck"), "the calendar shows the row on its date")
            XCTAssertTrue(usedView.calendar.contains("Paycheck"))
        }
        // negative control: the raw copy's date is the token, so the date filter and the calendar do not give the same
        XCTAssertTrue(rawView.rows != previewed.rows || rawView.calendar != previewed.calendar, "a raw copy looks the same: \(rawView.rows)")
        host.unload()
        await preview.close()
    }
}
