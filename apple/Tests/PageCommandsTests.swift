import XCTest
@testable import Basa

/// `PageCommands`: each call sends one `execute` batch with the command JSON the core takes
/// (`spec/BRIDGE.md`), and a refused batch throws `writeRefused` with the core's message.
@MainActor
final class PageCommandsTests: XCTestCase {
    private let moment = Date(timeIntervalSince1970: 1_763_000_000.5)
    private let nowMillis = 1_763_000_000_500

    private func make(reply: String? = nil) -> (FakeVaultStore, PageCommands) {
        let store = FakeVaultStore()
        store.commandResult = reply ?? #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#
        return (store, PageCommands(store: store, now: { self.moment }, makeID: { "new-id_1" }))
    }

    /// The one command of the only batch the store received, with the envelope checked.
    private func sentCommand(_ store: FakeVaultStore, file: StaticString = #filePath, line: UInt = #line) throws -> NSDictionary {
        XCTAssertEqual(store.executedRequests.count, 1, file: file, line: line)
        let request = try XCTUnwrap(
            JSONSerialization.jsonObject(with: Data(try XCTUnwrap(store.executedRequests.first).utf8)) as? NSDictionary,
            file: file, line: line
        )
        XCTAssertEqual(request["type"] as? String, "execute", file: file, line: line)
        XCTAssertNotNil(UUID(uuidString: request["commandId"] as? String ?? ""), file: file, line: line)
        XCTAssertEqual(request["bases"] as? NSDictionary, [:], file: file, line: line)
        let commands = try XCTUnwrap(request["commands"] as? [NSDictionary], file: file, line: line)
        XCTAssertEqual(commands.count, 1, file: file, line: line)
        return try XCTUnwrap(commands.first, file: file, line: line)
    }

    func testEachCallSendsItsCommandJSON() async throws {
        var (store, commands) = make()
        try await commands.rename("p1", to: "New title")
        XCTAssertEqual(try sentCommand(store), ["type": "page.rename", "id": "p1", "title": "New title", "now": nowMillis])

        (store, commands) = make()
        try await commands.setIcon("p1", "🌱")
        XCTAssertEqual(try sentCommand(store), ["type": "page.setIcon", "id": "p1", "icon": "🌱", "now": nowMillis])

        (store, commands) = make()
        try await commands.setIcon("p1", nil)
        XCTAssertEqual(try sentCommand(store), ["type": "page.setIcon", "id": "p1", "icon": NSNull(), "now": nowMillis])

        (store, commands) = make()
        try await commands.setFavorite("p1", true)
        XCTAssertEqual(try sentCommand(store), ["type": "page.setFavorite", "id": "p1", "favorite": true])

        (store, commands) = make()
        try await commands.setHideTasks("p1", true)
        XCTAssertEqual(try sentCommand(store), ["type": "page.setHideTasks", "id": "p1", "hide": true, "now": nowMillis])

        (store, commands) = make()
        try await commands.setFavorite("p1", true, index: 2)
        XCTAssertEqual(try sentCommand(store), ["type": "page.setFavorite", "id": "p1", "favorite": true, "index": 2])

        (store, commands) = make()
        try await commands.setTaskChecked(pageID: "p1", index: 3, checked: true)
        XCTAssertEqual(
            try sentCommand(store),
            ["type": "task.setChecked", "pageId": "p1", "index": 3, "checked": true, "now": nowMillis]
        )

        (store, commands) = make()
        try await commands.trash("p1")
        XCTAssertEqual(try sentCommand(store), ["type": "page.trash", "id": "p1", "now": nowMillis])

        (store, commands) = make()
        try await commands.restore("p1")
        XCTAssertEqual(try sentCommand(store), ["type": "page.restore", "id": "p1"])

        (store, commands) = make()
        try await commands.deleteForever("p1")
        XCTAssertEqual(try sentCommand(store), ["type": "page.deleteForever", "id": "p1"])

        (store, commands) = make()
        try await commands.emptyTrash()
        XCTAssertEqual(try sentCommand(store), ["type": "trash.empty"])

        (store, commands) = make()
        try await commands.move("p1", to: nil)
        XCTAssertEqual(try sentCommand(store), ["type": "page.move", "id": "p1", "parentId": NSNull()])

        (store, commands) = make()
        try await commands.move("p1", to: "p2", index: 0)
        XCTAssertEqual(try sentCommand(store), ["type": "page.move", "id": "p1", "parentId": "p2", "index": 0])

        (store, commands) = make()
        let copy = try await commands.duplicate("p1")
        XCTAssertEqual(copy, "new-id_1")
        XCTAssertEqual(try sentCommand(store), ["type": "page.duplicate", "id": "p1", "newId": "new-id_1", "now": nowMillis])
    }

    func testARefusedBatchThrowsTheCoresMessage() async {
        let (_, commands) = make(reply: #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"page is not in the trash"}"#)
        do {
            try await commands.restore("p1")
            XCTFail("a refused batch must throw")
        } catch {
            XCTAssertEqual(error as? VaultStoreError, .writeRefused(message: "page is not in the trash"))
        }
    }

    func testARefusedDuplicateReturnsNoID() async {
        let (_, commands) = make(reply: #"{"type":"commandResult","commandId":"x","ok":false,"error":"nope"}"#)
        do {
            _ = try await commands.duplicate("p1")
            XCTFail("a refused batch must throw")
        } catch {
            XCTAssertEqual(error as? VaultStoreError, .writeRefused(message: "nope"))
        }
    }

    func testAReplyThatIsNotACommandResultIsAnInternalFailure() async {
        let (_, commands) = make(reply: "not json")
        do {
            try await commands.trash("p1")
            XCTFail("an unreadable reply must throw")
        } catch let error as VaultStoreError {
            guard case .internalFailure = error else { return XCTFail("got \(error)") }
        } catch {
            XCTFail("got \(error)")
        }
    }

    func testRandomIDsFitTheCoresAlphabet() {
        let pattern = try! NSRegularExpression(pattern: "^[A-Za-z0-9_-]{1,64}$")
        for _ in 0..<50 {
            let id = PageCommands.randomID()
            XCTAssertEqual(pattern.numberOfMatches(in: id, range: NSRange(id.startIndex..., in: id)), 1, id)
        }
    }
}

/// A store whose `execute` suspends until `release` is opened, as a core call waiting for the vault lock does; the rest
/// of the store is the fake's.
private final class GatedStore: VaultStore, @unchecked Sendable {
    let inner = FakeVaultStore()
    /// Opened when `execute` has been entered.
    let started = Gate()
    let release = Gate()

    init(reply: String) { inner.commandResult = reply }

    func execute(json: String) async -> String {
        started.open()
        await release.wait()
        return await inner.execute(json: json)
    }

    var vaultRoot: URL? { inner.vaultRoot }
    func openPage(id: PageID) async throws -> any PageEditing { try await inner.openPage(id: id) }
    func storeFile(name: String, bytes: Data) async throws -> String { try await inner.storeFile(name: name, bytes: bytes) }
    func embedHtml(pageID: PageID, anchor: String?) async -> String? { await inner.embedHtml(pageID: pageID, anchor: anchor) }
    func reorder(pageID: PageID, newIndex: UInt32) async throws -> String { try await inner.reorder(pageID: pageID, newIndex: newIndex) }
    func watching() async -> Bool { await inner.watching() }
    func pageTree() async throws -> [PageNode] { try await inner.pageTree() }
    func readPage(id: PageID) async throws -> PageContent { try await inner.readPage(id: id) }
    func mirrorJSON() async throws -> String { try await inner.mirrorJSON() }
    func search(_ query: String, limit: Int) async throws -> [SearchHit] { try await inner.search(query, limit: limit) }
    func backlinks(of id: PageID) async throws -> [Backlink] { try await inner.backlinks(of: id) }
    func graph(options: GraphOptions) async throws -> GraphSnapshot { try await inner.graph(options: options) }
    func today(localDate: String) async throws -> DailyNote { try await inner.today(localDate: localDate) }
    func indexGeneration() async throws -> UInt64 { try await inner.indexGeneration() }
    func tags() async throws -> [TagSummary] { try await inner.tags() }
    func pages(withTag tag: String) async throws -> [PageRef] { try await inner.pages(withTag: tag) }
    func tasks() async throws -> [TaskItem] { try await inner.tasks() }
    func favorites() async throws -> [PageRef] { try await inner.favorites() }
    func trash() async throws -> [TrashedPage] { try await inner.trash() }
    func files() async throws -> [VaultFile] { try await inner.files() }
    func exportMarkdown(pageID: PageID, to directory: URL) async throws -> URL { try await inner.exportMarkdown(pageID: pageID, to: directory) }
    func pageMarkdown(pageID: PageID) async throws -> String { try await inner.pageMarkdown(pageID: pageID) }
    func versions(of id: PageID) async throws -> [PageVersion] { try await inner.versions(of: id) }
    func diff(of id: PageID, from: Revision?, to: Revision?) async throws -> PageDiff { try await inner.diff(of: id, from: from, to: to) }
    func restore(_ id: PageID, to revision: Revision) async throws -> Revision { try await inner.restore(id, to: revision) }
    func revert(_ id: PageID, old: Revision?, new: Revision) async throws -> RevertResult { try await inner.revert(id, old: old, new: new) }
    func agentChanges(since: Date) async -> [AgentChange] { await inner.agentChanges(since: since) }
    func changes() -> AsyncStream<VaultChange> { inner.changes() }
}

/// `NativeCommands`: quit and window close wait for the page commands the shell sent itself, also with no page open.
@MainActor
final class NativeCommandsTests: XCTestCase {
    private let accepted = #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#

    func testADrainWaitsForACommandInFlightAndReturnsTrueAfterItsReply() async throws {
        let store = GatedStore(reply: accepted)
        let commands = PageCommands(store: store)
        XCTAssertFalse(NativeCommands.hasPending)

        let command = Task { @MainActor in try await commands.setFavorite("p1", true) }
        await store.started.wait()
        XCTAssertTrue(NativeCommands.hasPending)

        var drained: Bool?
        let drain = Task { @MainActor in
            drained = await NativeCommands.drain(timeout: .seconds(30))
        }
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertNil(drained, "the drain must wait while the core has not answered")

        store.release.open()
        await drain.value
        XCTAssertEqual(drained, true)
        XCTAssertFalse(NativeCommands.hasPending)
        try await command.value
    }

    func testADrainOfACommandThatNeverAnswersReturnsFalseAtTheTimeout() async throws {
        let store = GatedStore(reply: accepted)
        let commands = PageCommands(store: store)
        let command = Task { @MainActor in try await commands.setFavorite("p1", true) }
        await store.started.wait()

        let started = ContinuousClock.now
        let drained = await NativeCommands.drain(timeout: .milliseconds(100))
        XCTAssertFalse(drained)
        XCTAssertGreaterThanOrEqual(ContinuousClock.now - started, .milliseconds(100))
        XCTAssertTrue(NativeCommands.hasPending, "a command that timed out the drain is still running")

        store.release.open()
        try await command.value
        XCTAssertFalse(NativeCommands.hasPending)
        let later = await NativeCommands.drain(timeout: .seconds(30))
        XCTAssertTrue(later)
    }

    func testADrainWithNothingInFlightReturnsAtOnce() async {
        let drained = await NativeCommands.drain(timeout: .seconds(30))
        XCTAssertTrue(drained)
    }

    func testALeaveThatTimesOnAPageCommandIsCancelledAndSaysWhy() async throws {
        let previous = EditCoordinator.onNativeDrainTimeout
        defer { EditCoordinator.onNativeDrainTimeout = previous }
        var messages: [String] = []
        EditCoordinator.onNativeDrainTimeout = { messages.append($0) }

        let store = GatedStore(reply: accepted)
        let commands = PageCommands(store: store)
        let command = Task { @MainActor in try await commands.setFavorite("p1", true) }
        await store.started.wait()

        let quit = await EditCoordinator.leaveAll(.quit, nativeWait: .milliseconds(50))
        XCTAssertFalse(quit)
        let close = await EditCoordinator.leaveAll(.windowClose, nativeWait: .milliseconds(50))
        XCTAssertFalse(close)
        XCTAssertEqual(messages, [
            "A change is still being saved, so Basa did not quit. Try again when the vault is free.",
            "A change is still being saved, so Basa did not close. Try again when the vault is free.",
        ])

        store.release.open()
        try await command.value
        let later = await EditCoordinator.leaveAll(.quit, nativeWait: .seconds(30))
        XCTAssertTrue(later)
        XCTAssertEqual(messages.count, 2, "a leave that finds nothing pending reports nothing")
    }

    func testARefusedAndAnUnreadableCommandStillLeaveTheRegistry() async {
        for reply in [#"{"type":"commandResult","commandId":"x","ok":false,"error":"the vault is locked"}"#, "not json"] {
            let store = GatedStore(reply: reply)
            store.release.open()
            let commands = PageCommands(store: store)
            do {
                try await commands.setFavorite("p1", true)
                XCTFail("a refused or unreadable batch must throw")
            } catch {}
            XCTAssertFalse(NativeCommands.hasPending, reply)
        }
    }
}
