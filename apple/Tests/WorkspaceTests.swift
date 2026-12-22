import XCTest
@testable import Basa

@MainActor
final class WorkspaceTests: XCTestCase {
    private func paths() throws -> (root: URL, state: URL) {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let root = base.appendingPathComponent("Vault")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        addTeardownBlock { try FileManager.default.removeItem(at: base) }
        return (root, base.appendingPathComponent("State"))
    }

    func testCapturePersistsAndReplayDoesNotOverwrite() throws {
        let (root, state) = try paths()
        let id = newPageID()
        do {
            let vault = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
            XCTAssertTrue(try vault.capture(id: id, title: "Call", text: "서울에서 만나요", task: true, now: 123, parentId: nil))
            try vault.apply([["type": "page.setFavorite", "id": id, "favorite": true]])
            XCTAssertThrowsError(try vault.apply([["type": "page.rename", "id": id, "title": "Lost", "now": 124]], bases: [id: String(repeating: "0", count: 64)]))
        }
        let vault = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
        XCTAssertFalse(try vault.capture(id: id, title: "Changed", text: "Other", task: false, now: 124, parentId: nil))
        XCTAssertEqual(vault.tasks().map(\.text), ["서울에서 만나요"])
        XCTAssertEqual(vault.favorites().map(\.id), [id])
        XCTAssertEqual(vault.pageTree().map(\.title), ["Call"])
    }

    func testBundledStartersPreviewWithoutWritingThenCreateAndReopen() throws {
        let (root, state) = try paths()
        let starters = try Starter.catalog()
        let names: Set<String> = ["Daily journal", "Project brief", "Meeting notes", "Personal budget",
                                  "Habit tracker", "Reading list", "Recipe book", "Travel planner", "Job tracker", "CRM"]
        XCTAssertEqual(Set(starters.map(\.id)), names)
        var installed: [String: String] = [:]
        do {
            let vault = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
            for starter in starters {
                let before = vault.indexGeneration()
                let snapshot = try starter.preview()
                XCTAssertEqual(vault.indexGeneration(), before)
                XCTAssertEqual(snapshot.pages.first { $0.id == snapshot.root }?.title, starter.id)
                XCTAssertNotNil(snapshot.messages[snapshot.root])
                let id = try starter.create(in: vault)
                XCTAssertNotEqual(snapshot.root, id)
                installed[id] = starter.id
            }
        }
        let reopened = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
        let pages = reopened.pageTree()
        for (id, title) in installed {
            XCTAssertEqual(pages.first { $0.id == id }?.title, title)
            XCTAssertFalse(try reopened.pageMarkdown(pageId: id).contains("{{date"), title)
        }
        XCTAssertEqual(Set(installed.values), names)
    }

    func testFailedFlushPreservesPageAndBackDestination() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let page = try workspace.vault.createBlankPage(parentID: nil)
        let child = try workspace.vault.createBlankPage(parentID: page)
        XCTAssertEqual(workspace.vault.pageTree().first { $0.id == child }?.parentId, page)
        workspace.open(page)
        try await until { workspace.route == .page(page) && workspace.pages.count == 2 }
        workspace.flushEditor = { throw VaultError.WriteRefused(message: "Edit conflict") }
        workspace.back()
        try await until { workspace.errorMessage != nil }
        XCTAssertEqual(workspace.route, .page(page))
        XCTAssertEqual(workspace.errorMessage, "Edit conflict")
        workspace.flushEditor = nil
        workspace.back()
        try await until { workspace.route == .home }
    }

    func testForwardSurvivesRefusedSaveButNotANewVisit() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let page = try workspace.vault.createBlankPage(parentID: nil)
        workspace.open(page)
        try await until { workspace.route == .page(page) }
        workspace.go(.files)
        try await until { workspace.route == .files }
        workspace.back()
        try await until { workspace.route == .page(page) }
        workspace.flushEditor = { throw VaultError.WriteRefused(message: "Not saved") }
        workspace.forward()
        try await until { workspace.errorMessage == "Not saved" }
        XCTAssertEqual(workspace.route, .page(page))
        XCTAssertTrue(workspace.canGoForward)
        workspace.flushEditor = nil
        workspace.forward()
        try await until { workspace.route == .files }
        workspace.back()
        try await until { workspace.route == .page(page) }
        workspace.go(.tasks)
        try await until { workspace.route == .tasks }
        XCTAssertFalse(workspace.canGoForward)
    }

    func testReopeningAssistantKeepsPendingPageRequest() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let session = workspace.assistantSession
        session.adopt(FfiAssistantConfig(provider: .openAiCompatible, baseUrl: "http://localhost", model: "local"), in: workspace)
        workspace.flushEditor = { throw VaultError.WriteRefused(message: "Not saved") }
        session.open(pageID: "one", selection: nil, prompt: "Review the agenda")
        let first = session.current.id
        session.ask(in: workspace)
        XCTAssertTrue(session.chat.busy)
        session.open(pageID: "one", selection: nil, prompt: nil)
        XCTAssertEqual(session.current.id, first)
        session.open(pageID: "two", selection: nil, prompt: "Make a list")
        try await until { !session.chat.busy }
        session.showPrevious()
        XCTAssertEqual(session.current.id, first)
        XCTAssertEqual(session.current.draft, "Review the agenda")
        XCTAssertTrue(session.current.proposeOnly)
    }

    func testChromeReversesOnlyOnDeliberateScroll() {
        let chrome = ScrollChrome()
        chrome.scrolled(to: 90)
        XCTAssertTrue(chrome.compact)
        chrome.scrolled(to: 87)
        XCTAssertTrue(chrome.compact)
        chrome.scrolled(to: 70)
        XCTAssertFalse(chrome.compact)
        XCTAssertTrue(chrome.titleHidden)
        chrome.scrolled(to: -5)
        XCTAssertFalse(chrome.titleHidden)
        chrome.scrolled(to: 100)
        chrome.reset()
        XCTAssertFalse(chrome.compact)
        XCTAssertFalse(chrome.titleHidden)
    }

    private func until(_ condition: () -> Bool) async throws {
        let end = ContinuousClock.now + .seconds(3)
        while !condition() && ContinuousClock.now < end { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(condition())
    }
}
