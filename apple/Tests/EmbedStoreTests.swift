import Foundation
import XCTest
@testable import Basa

@MainActor
final class EmbedStoreTests: XCTestCase {
    func testRegistrationStoresPerHostAndReplacesContent() async throws {
        let store = EmbedStore()
        let other = EmbedStore()
        let router = BridgeRouter()
        store.register(with: router)
        let result = try await router.route(["type": "embedContent", "embedId": "one", "html": "<script>1</script>"]) as? [String: Bool]
        XCTAssertEqual(result?["ok"], true)
        XCTAssertEqual(store.html(for: "one"), Data("<script>1</script>".utf8))
        XCTAssertNil(other.html(for: "one"))
        _ = try await router.route(["type": "embedContent", "embedId": "one", "html": "updated"])
        XCTAssertEqual(store.html(for: "one"), Data("updated".utf8))
    }

    func testEmbedOriginRefusedIncludingRanges() {
        let url = URL(string: "basa://files/secret.txt")!
        let sources = SchemeSources(editorRoots: [], vaultRoot: nil, embed: { _ in nil })
        for header in ["Origin", "Referer"] {
            var request = URLRequest(url: url)
            request.setValue("basa://embed/test", forHTTPHeaderField: header)
            request.setValue("bytes=0-1", forHTTPHeaderField: "Range")
            XCTAssertTrue(BasaSchemeHandler.refusesFileRequest(request))
            let response = BasaSchemeHandler.serve(url: url, range: "bytes=0-1", method: "GET", sources: sources, request: request)
            XCTAssertEqual(response.status, 403)
            XCTAssertTrue(response.body.isEmpty)
        }
        var request = URLRequest(url: url)
        request.mainDocumentURL = URL(string: "basa://embed/test")
        XCTAssertTrue(BasaSchemeHandler.refusesFileRequest(request))
        request.mainDocumentURL = URL(string: "basa://editor/index.html")
        XCTAssertFalse(BasaSchemeHandler.refusesFileRequest(request))
        request.setValue("null", forHTTPHeaderField: "Origin")
        XCTAssertTrue(BasaSchemeHandler.refusesFileRequest(request))
    }

    func testEmbedCSPAndBody() {
        let url = URL(string: "basa://embed/test")!
        let sources = SchemeSources(editorRoots: [], vaultRoot: nil, embed: { _ in Data("hello".utf8) })
        let response = BasaSchemeHandler.serve(url: url, range: nil, method: "GET", sources: sources)
        // the page is standards mode, unchanged, and comes with the script that reports its height
        let body = String(decoding: response.body, as: UTF8.self)
        XCTAssertTrue(body.hasPrefix("<!doctype html>\nhello"), body)
        XCTAssertTrue(body.contains("embed-height"))
        XCTAssertTrue(response.headers["Content-Security-Policy"]?.contains("frame-ancestors basa://editor") == true)
        XCTAssertTrue(response.headers["Content-Security-Policy"]?.contains("script-src 'unsafe-inline' https:") == true)
    }

    // YouTube plays in a native view, so the editor frames only its own embeds
    func testMainFrameCSPFramesOnlyOwnEmbeds() throws {
        let directives = Hosting.mainFrameCSP.components(separatedBy: "; ")
        XCTAssertTrue(directives.contains("frame-src basa://embed"), Hosting.mainFrameCSP)
        XCTAssertFalse(Hosting.mainFrameCSP.contains("youtube"), Hosting.mainFrameCSP)
        XCTAssertTrue(directives.contains("connect-src 'self' basa://files"), Hosting.mainFrameCSP)
        let sources = SchemeSources(editorRoots: [], vaultRoot: nil, embed: { _ in nil })
        XCTAssertEqual(BasaSchemeHandler.serve(url: URL(string: "basa://embed/missing"), range: nil, method: "GET", sources: sources).status, 404)
    }

    func testFilesAreReadableByTheEditorOriginOnly() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("files-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try Data("0123456789".utf8).write(to: root.appendingPathComponent("secret.txt"))
        let sources = SchemeSources(editorRoots: [], vaultRoot: root, embed: { _ in nil })
        let url = URL(string: "basa://files/secret.txt")!
        let plain = BasaSchemeHandler.serve(url: url, range: nil, method: "GET", sources: sources)
        XCTAssertEqual(plain.status, 200)
        XCTAssertEqual(plain.headers["Access-Control-Allow-Origin"], "basa://editor")
        let ranged = BasaSchemeHandler.serve(url: url, range: "bytes=2-4", method: "GET", sources: sources)
        XCTAssertEqual(ranged.status, 206)
        XCTAssertEqual(ranged.body, Data("234".utf8))
        // an embed's request, with or without a range, gets nothing; so does a traversal out of the vault root
        var request = URLRequest(url: url)
        request.setValue("null", forHTTPHeaderField: "Origin")
        for header in [nil, "bytes=0-15"] {
            let refused = BasaSchemeHandler.serve(url: url, range: header, method: "GET", sources: sources, request: request)
            XCTAssertEqual(refused.status, 403)
            XCTAssertTrue(refused.body.isEmpty)
            XCTAssertNil(refused.headers["Access-Control-Allow-Origin"])
        }
        let traversal = URL(string: "basa://files/../secret.txt")!
        XCTAssertEqual(BasaSchemeHandler.serve(url: traversal, range: nil, method: "GET", sources: sources).status, 404)
    }
}
