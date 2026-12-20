import XCTest
@testable import Basa

final class InboxTests: XCTestCase {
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
            XCTAssertTrue(try ReviewFeed(vault, route: nil).items.isEmpty)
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
        func items(_ route: String? = nil) throws -> [ReviewItem] { try ReviewFeed(vault, route: route).items }
        XCTAssertEqual(try items().filter(\.needsReview).count, 3)
        let page = try items(ReviewFilter.all.pageRoute(id))
        XCTAssertEqual(page.map(\.id), ["\(id)@\(edited)", "\(id)@\(original)"])
        let edit = try XCTUnwrap(page.first)
        XCTAssertEqual(edit.change.oldRevision, original)
        let time = Double(edit.change.tMs)
        XCTAssertTrue(try items(AgentRun.route(agent: agent, start: time, finish: time)).contains { $0.id == edit.id })
        XCTAssertTrue(try items(AgentRun.route(agent: agent, start: 0, finish: time - 1)).allSatisfy { $0.id != edit.id })
        XCTAssertTrue(try items(AgentRun.route(agent: "other", start: time, finish: time)).isEmpty)

        try vault.inboxMark(keys: page.map(\.id), state: .read)
        XCTAssertEqual(try items().filter(\.needsReview).count, 1)
        try vault.inboxMark(keys: [edit.id], state: .cleared)
        XCTAssertEqual(try items(ReviewFilter.cleared.pageRoute(id)).map(\.id), [edit.id])
        XCTAssertEqual(try items(ReviewFilter.all.pageRoute(id)).map(\.id), ["\(id)@\(original)"])
        try vault.inboxMark(keys: [edit.id], state: .unread)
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
        let result = try vault.revertChange(pageId: id, oldRevision: edit.change.oldRevision, newRevision: edited)
        XCTAssertEqual(result.against, edited)
        XCTAssertEqual(result.revision, original)
        XCTAssertTrue(vault.favorites().isEmpty)
        try vault.inboxMark(keys: [edit.id], state: .read)
        XCTAssertEqual(try vault.restoreVersion(pageId: id, revision: edited), edited)
        XCTAssertEqual(vault.favorites().map(\.id), [id])
        XCTAssertEqual(try vault.pageVersions(pageId: id).first?.writer, "app")
        XCTAssertEqual(try items().filter(\.needsReview).count, 1)
    }
}
