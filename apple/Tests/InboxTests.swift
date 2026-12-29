import XCTest
@testable import Basa

final class InboxTests: XCTestCase {
    func testUnreadIncludesActionsWithoutRevisionsOrPages() {
        func row(_ id: String, page: String?, operation: FfiAssistantOperation, mark: FfiInboxState) -> FfiReviewItem {
            let action = FfiReviewAction(editId: id, operation: operation, origin: .conversation, state: .applied,
                                         summary: "Changed", destination: nil, createsPage: false, warnings: [], needsAttention: false)
            return FfiReviewItem(id: .assistantAction(id: id), tMs: 10, pageId: page, title: "Meeting", path: nil,
                                 writer: "basa-agent", mark: mark, change: nil, action: action)
        }
        let trash = row("a", page: "one", operation: .trash, mark: .unread)
        let task = row("b", page: nil, operation: .personalTask, mark: .unread)
        let cleared = row("c", page: "one", operation: .trash, mark: .cleared)
        let rows = [trash, task, cleared]
        XCTAssertEqual(ReviewFilter.unread.items(rows, route: nil).map(\.id), [trash.id, task.id])
        XCTAssertEqual(ReviewFilter.all.items(rows, route: ReviewFilter.unread.pageRoute("one")).map(\.id), [trash.id])
        XCTAssertEqual(ReviewFilter.cleared.items(rows, route: nil).map(\.id), [cleared.id])
    }

    func testAgentReviewAndVersionRecovery() throws {
        let files = FileManager.default
        let base = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let root = base.appendingPathComponent("Vault")
        let state = base.appendingPathComponent("State")
        try files.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? files.removeItem(at: base) }
        func open() throws -> VaultHandle { try VaultHandle.openIn(path: root.path, stateRoot: state.path) }

        let id = newPageID()
        let agent = "assistant:notes"
        let journal: URL
        let original: String
        let edited: String
        do {
            let vault = try open()
            XCTAssertTrue(try vault.capture(id: id, title: "Trip", text: "Seoul", task: false, now: 123, parentId: nil))
            original = try vault.readPage(pageId: id).revision
            try vault.apply([["type": "page.setFavorite", "id": id, "favorite": true]])
            edited = try vault.readPage(pageId: id).revision
            XCTAssertTrue(try vault.capture(id: newPageID(), title: "Other", text: "Busan", task: false, now: 124, parentId: nil))
            XCTAssertTrue(try vault.reviewFeed(sinceMs: 0).isEmpty)
            journal = state.appendingPathComponent("vaults/\(vault.stateKey())/journal")
        }
        // VaultHandle only writes as app. Retag the isolated journal while closed;
        // retain the core's actual commits, times, revision hashes and base store.
        for file in try files.contentsOfDirectory(at: journal, includingPropertiesForKeys: nil) where file.pathExtension == "jsonl" {
            let lines = try String(contentsOf: file, encoding: .utf8)
            try lines.replacingOccurrences(of: "\"writer\":\"app\"", with: "\"writer\":\"\(agent)\"")
                .write(to: file, atomically: true, encoding: .utf8)
        }

        let vault = try open()
        func items(_ route: String? = nil) throws -> [FfiReviewItem] {
            ReviewFilter.all.items(try vault.reviewFeed(sinceMs: 0), route: route)
        }
        func mark(_ ids: [FfiReviewId], _ state: FfiInboxState) throws {
            let results = try vault.reviewMark(ids: ids, state: state)
            XCTAssertEqual(Set(results.map(\.id)), Set(ids))
            XCTAssertTrue(results.compactMap(\.error).isEmpty)
        }
        XCTAssertEqual(try items().filter(\.needsReview).count, 3)
        let page = try items(ReviewFilter.all.pageRoute(id))
        XCTAssertEqual(page.map(\.id), [.journalChange(key: "\(id)@\(edited)"), .journalChange(key: "\(id)@\(original)")])
        let edit = try XCTUnwrap(page.first)
        XCTAssertEqual(edit.change?.oldRevision, original)
        let time = Double(edit.tMs)
        XCTAssertTrue(try items(AgentRun.route(agent: agent, start: time, finish: time)).contains { $0.id == edit.id })
        XCTAssertTrue(try items(AgentRun.route(agent: agent, start: 0, finish: time - 1)).allSatisfy { $0.id != edit.id })
        XCTAssertTrue(try items(AgentRun.route(agent: "other", start: time, finish: time)).isEmpty)

        try mark(page.map(\.id), .read)
        XCTAssertEqual(try items().filter(\.needsReview).count, 1)
        let cleared = try XCTUnwrap(vault.reviewMark(ids: [edit.id], state: .cleared).first)
        XCTAssertEqual(cleared.previous, .read)
        XCTAssertEqual(try items(ReviewFilter.cleared.pageRoute(id)).map(\.id), [edit.id])
        XCTAssertEqual(try items(ReviewFilter.all.pageRoute(id)).map(\.id), [.journalChange(key: "\(id)@\(original)")])
        try mark([cleared.id], cleared.previous)
        XCTAssertTrue(try items(ReviewFilter.unread.pageRoute(id)).isEmpty)
        try mark([edit.id], .unread)
        XCTAssertEqual(try items(ReviewFilter.unread.pageRoute(id)).map(\.id), [edit.id])

        let versions = try vault.pageVersions(pageId: id)
        XCTAssertEqual(versions.first?.source, .current)
        XCTAssertEqual(versions.first?.writer, agent)
        XCTAssertEqual(versions.map(\.revision), [edited, original])
        let snapshot = try vault.pageDiff(pageId: id, fromRevision: nil, toRevision: original)
        XCTAssertTrue(snapshot.hunks.flatMap(\.lines).contains { $0.text.contains("Seoul") })
        let diff = try vault.pageDiff(pageId: id, fromRevision: original, toRevision: edited)
        XCTAssertFalse(diff.identical)
        XCTAssertEqual(try vault.pageDiff(pageId: id, fromRevision: original, toRevision: nil), diff)
        let result = try vault.revertChange(pageId: id, oldRevision: edit.change?.oldRevision, newRevision: edited)
        XCTAssertEqual(result.against, edited)
        XCTAssertEqual(result.revision, original)
        XCTAssertTrue(vault.favorites().isEmpty)
        try mark([edit.id], .read)
        XCTAssertEqual(try vault.restoreVersion(pageId: id, revision: edited), edited)
        XCTAssertEqual(vault.favorites().map(\.id), [id])
        XCTAssertEqual(try vault.pageVersions(pageId: id).first?.writer, "app")
        XCTAssertEqual(try items().filter(\.needsReview).count, 1)
    }
}
