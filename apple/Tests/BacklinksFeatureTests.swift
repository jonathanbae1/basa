import XCTest
@testable import Basa

@MainActor
final class BacklinksFeatureTests: XCTestCase {
    func testReturnsStoreBacklinks() async throws {
        let store = FakeVaultStore(pages: [
            .init(id: "target", parentID: nil, path: "Target.md", title: "Target"),
            .init(id: "source", parentID: nil, path: "Source.md", title: "Source", icon: "📘"),
            .init(id: "other", parentID: nil, path: "Other.md", title: "Other")
        ], links: [
            .init(source: "source", target: "target", context: "first"),
            .init(source: "source", target: "target", context: "second"),
            .init(source: "other", target: "target", context: "third")
        ])
        let host = PageHost(store: store, pageID: "target", onOpenPage: { _, _, _ in }, onOpenTag: { _ in }, onOpenToday: { _ in })
        let expected = try await store.backlinks(of: "target")
        let reply = try await host.session.router.route(["type": "backlinks", "pageId": "target"]) as? [String: Any]
        let items = try XCTUnwrap(reply?["items"] as? [[String: Any]])
        XCTAssertEqual(items.count, expected.count)
        for (item, link) in zip(items, expected) {
            XCTAssertEqual(item["pageId"] as? String, link.sourceID)
            XCTAssertEqual(item["title"] as? String, link.title)
            XCTAssertEqual(item["icon"] as? String, link.icon)
            if link.icon == nil { XCTAssertTrue(item["icon"] is NSNull) }
            XCTAssertEqual(item["contexts"] as? [String], link.contexts)
        }
    }

    func testStoreErrorsRejectRequest() async throws {
        let host = PageHost(store: FakeVaultStore(), pageID: "missing", onOpenPage: { _, _, _ in }, onOpenTag: { _ in }, onOpenToday: { _ in })
        do {
            _ = try await host.session.router.route(["type": "backlinks", "pageId": "missing"])
            XCTFail("Missing page must reject")
        } catch { }
    }
}
