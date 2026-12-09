import XCTest
@testable import Basa

/// The messages of the fixture host (`EditorSession`, `initialLoad == nil`) against what the editor requires
/// of them: `EditorBridge.loadPage` in `editor/src/bridge/bridge.ts` (a string `pageId` and `revision`, a `doc`
/// object of type `doc`, a boolean `readOnly`, an optional string `readOnlyReason`, and the integer `generation`
/// of the host, CP-1) and `AckMessage` in `editor/src/bridge/protocol.ts` (`outcome` always, a string `revision`
/// when `ok`). A `loadPage` the editor rejects is logged and never mounts, so `ready` never arrives and the
/// harness waits for ever; the editor side of the same sequence is `editor/src/bridge/fixtureHost.test.ts`.
@MainActor
final class FixtureHostProtocolTests: XCTestCase {
    private func json(_ message: HostMessage) throws -> [String: Any] {
        let object = message.json
        // `callAsyncJavaScript` serialises the arguments, so what is not valid JSON never reaches the editor
        XCTAssertTrue(JSONSerialization.isValidJSONObject(object), "not JSON: \(object)")
        let data = try JSONSerialization.data(withJSONObject: object)
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    func testFixtureSendsTheMirrorBeforeALoadPageThatTheEditorAccepts() throws {
        let messages = try EditorSession.fixtureMessages(generation: 3, revision: FixtureDoc.revision(1)).map(json)
        XCTAssertEqual(messages.map { $0["type"] as? String }, ["mirror", "loadPage"])

        let load = messages[1]
        XCTAssertEqual(load["pageId"] as? String, EditorSession.fixturePageId)
        XCTAssertEqual(load["revision"] as? String, FixtureDoc.revision(1))
        XCTAssertEqual(load["readOnly"] as? Bool, false)
        XCTAssertNil(load["readOnlyReason"], "the editor rejects a null reason")
        let doc = try XCTUnwrap(load["doc"] as? [String: Any])
        XCTAssertEqual(doc["type"] as? String, "doc")
        XCTAssertFalse((doc["content"] as? [Any] ?? []).isEmpty)
        let generation = try XCTUnwrap(load["generation"] as? Int, "the editor rejects a loadPage without the host's generation")
        XCTAssertEqual(generation, 3)
        XCTAssertGreaterThanOrEqual(generation, 0)

        let pages = try XCTUnwrap(messages[0]["pages"] as? [[String: Any]])
        XCTAssertEqual(pages.count, 4)
        for page in pages {
            for key in ["id", "path", "title"] { XCTAssertTrue(page[key] is String, key) }
            XCTAssertNotNil(page["icon"])
            XCTAssertNotNil(page["parent"])
        }
    }

    func testAckAnswersAWriteWithAnAppliedOutcomeAndARevision() throws {
        let revision = FixtureDoc.revision(2)
        let ack = try json(EditorSession.fixtureAck(requestId: "w1", revision: revision))
        XCTAssertEqual(ack["type"] as? String, "ack")
        XCTAssertEqual(ack["requestId"] as? String, "w1")
        XCTAssertEqual(ack["ok"] as? Bool, true)
        XCTAssertEqual(ack["revision"] as? String, revision)
        XCTAssertEqual(ack["outcome"] as? String, "applied")
        XCTAssertNil(ack["error"])
        XCTAssertNil(ack["code"])
    }

    func testEveryAckOutcomeIsOneOfTheEditorsFour() throws {
        for outcome in [AckOutcome.applied, .merged, .conflict, .rejected] {
            let ack = try json(.ack(requestId: "w1", ok: outcome == .applied, revision: nil, error: nil, outcome: outcome))
            XCTAssertTrue(["applied", "merged", "conflict", "rejected"].contains(ack["outcome"] as? String ?? ""))
        }
    }

    func testFilesChangedCarriesThePathsTheEditorReadsAsStrings() throws {
        let message = try json(.filesChanged(paths: ["attachments/d.html", "attachments/a b.png"]))
        XCTAssertEqual(message["type"] as? String, "filesChanged")
        XCTAssertEqual(message["paths"] as? [String], ["attachments/d.html", "attachments/a b.png"])
    }

    func testTheCoresChangeEventKeepsItsFilesAndTheSyncOrigin() {
        let event = FfiChangeEvent(
            generation: 4, changed: [], removed: [], files: ["attachments/d.html"], origin: .sync
        )
        let change = VaultChange(event)
        XCTAssertEqual(change.files, ["attachments/d.html"])
        XCTAssertEqual(change.origin, .sync)
        XCTAssertEqual(change.generation, 4)
    }

    func testRevisionsOfSuccessiveStatesDiffer() {
        XCTAssertNotEqual(FixtureDoc.revision(1), FixtureDoc.revision(2))
    }
}
