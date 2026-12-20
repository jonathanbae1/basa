import XCTest
@testable import Basa

final class AttachmentTests: XCTestCase {
    private var base: URL!
    private var vault: URL!
    private var dist: URL!
    private var outside: URL!

    override func setUpWithError() throws {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("basa-attachments-\(UUID().uuidString)", isDirectory: true)
        base = directory
        vault = directory.appendingPathComponent("vault", isDirectory: true)
        dist = directory.appendingPathComponent("dist", isDirectory: true)
        outside = directory.appendingPathComponent("outside", isDirectory: true)

        for folder: URL in [
            vault.appendingPathComponent("docs/sub", isDirectory: true),
            vault.appendingPathComponent("other", isDirectory: true),
            vault.appendingPathComponent(".obsidian", isDirectory: true),
            dist,
            outside,
        ] {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        }

        try write("asset", to: vault.appendingPathComponent("docs/asset.txt"))
        try write("body { color: red; }", to: vault.appendingPathComponent("docs/style.css"))
        try write("local { color: blue; }", to: vault.appendingPathComponent("docs/sub/local.css"))
        try write("nested", to: vault.appendingPathComponent("docs/sub/style.css"))
        try write("console.log('asset');", to: vault.appendingPathComponent("docs/app.js"))
        try write(Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A]), to: vault.appendingPathComponent("docs/image.png"))
        try write("font-bytes", to: vault.appendingPathComponent("docs/font.woff2"))
        try write("<!doctype html><h1>Page</h1><link rel=stylesheet href=style.css>", to: vault.appendingPathComponent("docs/page.html"))
        try write("<!doctype html><h1>Local</h1><link rel=stylesheet href=local.css>", to: vault.appendingPathComponent("docs/sub/page.html"))
        try write("private sibling", to: vault.appendingPathComponent("other/private.txt"))

        try write("note", to: vault.appendingPathComponent("Note.md"))
        try write("note in docs", to: vault.appendingPathComponent("docs/Note.md"))
        try write("note in sub", to: vault.appendingPathComponent("docs/sub/Note.md"))
        try write("upper note", to: vault.appendingPathComponent("docs/Upper.MD"))
        try write("canvas", to: vault.appendingPathComponent("board.canvas"))
        try write("hidden config", to: vault.appendingPathComponent(".obsidian/config.json"))
        try write("hidden child", to: vault.appendingPathComponent("docs/.hidden"))
        try write("hidden in sub", to: vault.appendingPathComponent("docs/sub/.hidden"))
        try write("temp", to: vault.appendingPathComponent("docs/Image.png.morrow-tmp-abc"))
        try write("temp", to: vault.appendingPathComponent("docs/sub/Image.png.morrow-tmp-abc"))
        try write("temp", to: vault.appendingPathComponent("docs/.basa-tmp-0123456789ab"))
        try write("outside secret", to: outside.appendingPathComponent("secret.txt"))

        try write("<!doctype html><div id=root></div>", to: dist.appendingPathComponent("index.html"))
        try write("console.log('editor');", to: dist.appendingPathComponent("app.js"))

        try link(vault.appendingPathComponent("docs/escape-folder.txt"), to: "../other/private.txt")
        try link(vault.appendingPathComponent("docs/escape-vault.txt"), to: outside.appendingPathComponent("secret.txt").path)
        try link(vault.appendingPathComponent("docs/leak-note.txt"), to: "Note.md")
        try link(vault.appendingPathComponent("docs/leak-hidden.txt"), to: ".hidden")
        try link(vault.appendingPathComponent("docs/sub/escape-folder.txt"), to: "../../other/private.txt")
        try link(vault.appendingPathComponent("docs/sub/leak-vault.txt"), to: outside.appendingPathComponent("secret.txt").path)
        try link(vault.appendingPathComponent("docs/sub/parent-link.css"), to: "../style.css")
        try link(vault.appendingPathComponent("note-link.txt"), to: "Note.md")
        try link(vault.appendingPathComponent("hidden-link.txt"), to: ".obsidian/config.json")
        try link(vault.appendingPathComponent("escape-link.txt"), to: outside.appendingPathComponent("secret.txt").path)
        try link(vault.appendingPathComponent("folder-escape"), to: outside.path)
    }

    override func tearDownWithError() throws {
        if let base { try FileManager.default.removeItem(at: base) }
    }

    private func write(_ string: String, to url: URL) throws {
        try Data(string.utf8).write(to: url)
    }

    private func write(_ data: Data, to url: URL) throws {
        try data.write(to: url)
    }

    private func link(_ url: URL, to target: String) throws {
        try FileManager.default.createSymbolicLink(atPath: url.path, withDestinationPath: target)
    }

    private func text(_ response: ServedResponse) -> String {
        String(decoding: response.body, as: UTF8.self)
    }

    private func call(
        _ urlString: String,
        method: String = "GET",
        range: String? = nil,
        sources: SchemeSources,
        headers: [String: String] = [:],
        mainDocumentURL: String? = nil
    ) -> ServedResponse {
        var request = URLRequest(url: URL(string: urlString)!)
        request.httpMethod = method
        for (name, value) in headers { request.setValue(value, forHTTPHeaderField: name) }
        if let range { request.setValue(range, forHTTPHeaderField: "Range") }
        if let mainDocumentURL { request.mainDocumentURL = URL(string: mainDocumentURL) }
        return BasaSchemeHandler.serve(
            url: request.url,
            range: request.value(forHTTPHeaderField: "Range"),
            method: request.httpMethod ?? "GET",
            sources: sources,
            request: request
        )
    }

    func testServesNormalFilesAndEditorResources() {
        let sources = SchemeSources(editorRoots: [dist], vaultRoot: vault, embed: { _ in nil })

        let asset = call("basa://files/docs/asset.txt", sources: sources)
        XCTAssertEqual(asset.status, 200)
        XCTAssertEqual(text(asset), "asset")
        XCTAssertEqual(asset.headers["Content-Length"], "5")
        XCTAssertEqual(asset.headers["Accept-Ranges"], "bytes")
        XCTAssertTrue(asset.headers["Content-Type"]?.hasPrefix("text/plain") == true)
        XCTAssertEqual(asset.headers["Access-Control-Allow-Origin"], Hosting.filesAllowedOrigin)
        XCTAssertEqual(asset.headers["Vary"], "Origin")
        XCTAssertEqual(asset.headers["X-Content-Type-Options"], "nosniff")

        let query = call("basa://files/docs/asset.txt?v=2", sources: sources)
        XCTAssertEqual(query.status, 200)
        XCTAssertEqual(text(query), "asset")

        let head = call("basa://files/docs/asset.txt", method: "HEAD", sources: sources)
        XCTAssertEqual(head.status, 200)
        XCTAssertEqual(head.headers["Content-Length"], "5")
        XCTAssertTrue(head.body.isEmpty)

        XCTAssertEqual(call("basa://files/docs/missing.txt", sources: sources).status, 404)
        XCTAssertEqual(call("basa://files/docs/asset.txt", method: "POST", sources: sources).status, 405)

        let index = call("basa://editor/", sources: sources)
        XCTAssertEqual(index.status, 200)
        XCTAssertEqual(index.headers["Content-Type"], "text/html; charset=utf-8")
        XCTAssertTrue(text(index).contains("<div id=root></div>"))
        XCTAssertTrue(index.headers["Content-Security-Policy"]?.contains("default-src 'self'") == true)
        XCTAssertTrue(index.headers["Content-Security-Policy"]?.contains("connect-src 'self' basa://files") == true)
        XCTAssertEqual(index.headers["Cache-Control"], "no-store")
        XCTAssertEqual(index.headers["X-Content-Type-Options"], "nosniff")
        XCTAssertNil(index.headers["Access-Control-Allow-Origin"])

        let script = call("basa://editor/app.js?v=1", sources: sources)
        XCTAssertEqual(script.status, 200)
        XCTAssertTrue(script.headers["Content-Type"]?.hasPrefix("text/javascript") == true)
        XCTAssertEqual(text(script), "console.log('editor');")

        XCTAssertEqual(call("basa://editor/missing.js", sources: sources).status, 404)
        XCTAssertEqual(call("basa://editor/%2e%2e/outside/secret.txt", sources: sources).status, 404)
        XCTAssertEqual(call("https://editor/index.html", sources: sources).status, 404)
        XCTAssertEqual(call("basa://other/index.html", sources: sources).status, 404)
    }

    func testRangeRequests() throws {
        try write("0123456789", to: vault.appendingPathComponent("docs/range.bin"))
        let sources = SchemeSources(editorRoots: [], vaultRoot: vault, embed: { _ in nil })

        let full = call("basa://files/docs/range.bin", sources: sources)
        XCTAssertEqual(full.status, 200)
        XCTAssertEqual(text(full), "0123456789")

        let partial = call("basa://files/docs/range.bin", range: "bytes=2-5", sources: sources)
        XCTAssertEqual(partial.status, 206)
        XCTAssertEqual(partial.headers["Content-Range"], "bytes 2-5/10")
        XCTAssertEqual(partial.headers["Content-Length"], "4")
        XCTAssertEqual(partial.headers["Accept-Ranges"], "bytes")
        XCTAssertEqual(partial.headers["Access-Control-Allow-Origin"], Hosting.filesAllowedOrigin)
        XCTAssertEqual(text(partial), "2345")

        let open = call("basa://files/docs/range.bin", range: "bytes=7-", sources: sources)
        XCTAssertEqual(open.status, 206)
        XCTAssertEqual(open.headers["Content-Range"], "bytes 7-9/10")
        XCTAssertEqual(text(open), "789")

        let suffix = call("basa://files/docs/range.bin", range: "bytes=-3", sources: sources)
        XCTAssertEqual(suffix.status, 206)
        XCTAssertEqual(suffix.headers["Content-Range"], "bytes 7-9/10")
        XCTAssertEqual(text(suffix), "789")

        let clipped = call("basa://files/docs/range.bin", range: "bytes=8-99", sources: sources)
        XCTAssertEqual(clipped.status, 206)
        XCTAssertEqual(clipped.headers["Content-Range"], "bytes 8-9/10")
        XCTAssertEqual(text(clipped), "89")

        let unsatisfiable = call("basa://files/docs/range.bin", range: "bytes=10-", sources: sources)
        XCTAssertEqual(unsatisfiable.status, 416)
        XCTAssertEqual(unsatisfiable.headers["Content-Range"], "bytes */10")
        XCTAssertEqual(unsatisfiable.headers["Content-Length"], "0")
        XCTAssertEqual(unsatisfiable.headers["Access-Control-Allow-Origin"], Hosting.filesAllowedOrigin)
        XCTAssertTrue(unsatisfiable.body.isEmpty)

        let reversed = call("basa://files/docs/range.bin", range: "bytes=5-2", sources: sources)
        XCTAssertEqual(reversed.status, 200)
        XCTAssertEqual(text(reversed), "0123456789")

        let multiple = call("basa://files/docs/range.bin", range: "bytes=0-1,4-5", sources: sources)
        XCTAssertEqual(multiple.status, 200)
        XCTAssertEqual(text(multiple), "0123456789")

        let headRange = call("basa://files/docs/range.bin", method: "HEAD", range: "bytes=2-5", sources: sources)
        XCTAssertEqual(headRange.status, 206)
        XCTAssertEqual(headRange.headers["Content-Range"], "bytes 2-5/10")
        XCTAssertEqual(headRange.headers["Content-Length"], "4")
        XCTAssertTrue(headRange.body.isEmpty)
    }

    func testEmbedFolderServesRelativeAssetsAndOnlyItsOwnFolder() {
        let embeds = EditorEmbeds()
        XCTAssertTrue(embeds.register(["embedId": "folder1", "folder": "docs"], root: vault))
        XCTAssertTrue(embeds.register(["embedId": "html1", "html": "<p>Hello</p><script>window.x=1</script>"], root: vault))
        let sources = SchemeSources(editorRoots: [dist], vaultRoot: vault, embed: { embeds.read($0) })

        let page = call("basa://embed/folder1/page.html", sources: sources)
        XCTAssertEqual(page.status, 200)
        XCTAssertTrue(text(page).hasPrefix("<!doctype html>\n"))
        XCTAssertTrue(text(page).contains("<h1>Page</h1>"))
        XCTAssertEqual(page.headers["Content-Type"], "text/html; charset=utf-8")
        let pageCSP = page.headers["Content-Security-Policy"] ?? ""
        XCTAssertTrue(pageCSP.contains("default-src 'none'"))
        XCTAssertTrue(pageCSP.contains("frame-ancestors basa://editor"))
        XCTAssertTrue(pageCSP.contains("script-src 'unsafe-inline' https: basa://embed"))
        XCTAssertFalse(pageCSP.contains("basa://files"))
        XCTAssertNil(page.headers["Access-Control-Allow-Origin"])
        XCTAssertEqual(page.headers["Cache-Control"], "no-store")
        XCTAssertEqual(page.headers["X-Content-Type-Options"], "nosniff")

        let style = call("basa://embed/folder1/style.css?v=1", sources: sources)
        XCTAssertEqual(style.status, 200)
        XCTAssertEqual(text(style), "body { color: red; }")
        XCTAssertTrue(style.headers["Content-Type"]?.hasPrefix("text/css") == true)
        let styleCSP = style.headers["Content-Security-Policy"] ?? ""
        XCTAssertTrue(styleCSP.contains("style-src 'unsafe-inline' https: basa://embed"))
        XCTAssertTrue(styleCSP.contains("img-src https: data: basa://embed"))
        XCTAssertFalse(styleCSP.contains("basa://files"))
        XCTAssertNil(style.headers["Access-Control-Allow-Origin"])

        let script = call("basa://embed/folder1/app.js", sources: sources)
        XCTAssertEqual(script.status, 200)
        XCTAssertTrue(script.headers["Content-Type"]?.hasPrefix("text/javascript") == true)
        XCTAssertTrue((script.headers["Content-Security-Policy"] ?? "").contains("script-src 'unsafe-inline' https: basa://embed"))

        let image = call("basa://embed/folder1/image.png", sources: sources)
        XCTAssertEqual(image.status, 200)
        XCTAssertEqual(image.headers["Content-Type"], "image/png")
        XCTAssertEqual(Array(image.body), [UInt8]([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A]))

        let imageRange = call("basa://embed/folder1/image.png", range: "bytes=0-1", sources: sources)
        XCTAssertEqual(imageRange.status, 206)
        XCTAssertEqual(Array(imageRange.body), [UInt8]([0x89, 0x50]))
        XCTAssertEqual(imageRange.headers["Content-Range"], "bytes 0-1/6")
        XCTAssertTrue((imageRange.headers["Content-Security-Policy"] ?? "").contains("basa://embed"))
        XCTAssertNil(imageRange.headers["Access-Control-Allow-Origin"])

        let font = call("basa://embed/folder1/font.woff2", sources: sources)
        XCTAssertEqual(font.status, 200)
        XCTAssertEqual(font.headers["Content-Type"], "font/woff2")
        XCTAssertTrue((font.headers["Content-Security-Policy"] ?? "").contains("font-src https: data: basa://embed"))

        let nested = call("basa://embed/folder1/sub/style.css", sources: sources)
        XCTAssertEqual(nested.status, 200)
        XCTAssertEqual(text(nested), "nested")

        let html = call("basa://embed/html1", sources: sources)
        XCTAssertEqual(html.status, 200)
        XCTAssertTrue(text(html).contains("<p>Hello</p>"))
        let htmlCSP = html.headers["Content-Security-Policy"] ?? ""
        XCTAssertTrue(htmlCSP.contains("default-src 'none'"))
        XCTAssertFalse(htmlCSP.contains("basa://files"))
        XCTAssertNil(html.headers["Access-Control-Allow-Origin"])

        XCTAssertEqual(call("basa://embed/html1/style.css", sources: sources).status, 404)
        XCTAssertEqual(call("basa://embed/folder1", sources: sources).status, 404)
        XCTAssertEqual(call("basa://embed/unknown/file.txt", sources: sources).status, 404)
        XCTAssertEqual(call("basa://embed/.hidden/file.txt", sources: sources).status, 404)
    }

    func testEmbedRegistrationRejectsInternalFilesAndEscapingFolders() {
        let embeds = EditorEmbeds()

        XCTAssertFalse(embeds.register(["embedId": "escape", "folder": "folder-escape"], root: vault))
        XCTAssertFalse(embeds.register(["embedId": "hidden", "folder": ".obsidian"], root: vault))
        XCTAssertFalse(embeds.register(["embedId": "note", "folder": "Note.md"], root: vault))
        XCTAssertFalse(embeds.register(["embedId": "traversal", "folder": "../outside"], root: vault))
        XCTAssertFalse(embeds.register(["embedId": "bad id", "folder": "docs"], root: vault))
        XCTAssertFalse(embeds.register(["embedId": "..", "html": "<p>x</p>"], root: vault))
        XCTAssertFalse(embeds.register(["embedId": "empty"], root: vault))
        XCTAssertTrue(embeds.register(["embedId": "ok", "folder": "docs"], root: vault))

        let sources = SchemeSources(editorRoots: [], vaultRoot: vault, embed: { embeds.read($0) })
        XCTAssertEqual(call("basa://embed/ok/style.css", sources: sources).status, 200)
        XCTAssertEqual(call("basa://embed/escape/anything.txt", sources: sources).status, 404)
        XCTAssertEqual(call("basa://embed/traversal/anything.txt", sources: sources).status, 404)
    }

    func testFilesHostRefusesEmbedOrigins() {
        let sources = SchemeSources(editorRoots: [], vaultRoot: vault, embed: { _ in nil })

        let editor = call(
            "basa://files/docs/asset.txt",
            sources: sources,
            headers: ["Origin": Hosting.filesAllowedOrigin],
            mainDocumentURL: "basa://editor/index.html"
        )
        XCTAssertEqual(editor.status, 200)
        XCTAssertEqual(editor.headers["Access-Control-Allow-Origin"], Hosting.filesAllowedOrigin)
        XCTAssertEqual(call("basa://files/docs/asset.txt", sources: sources).status, 200)

        for headers in [
            ["Origin": "null"],
            ["Origin": " NULL "],
            ["Origin": "basa://embed/folder1"],
            ["Origin": "basa://EMBED/folder1"],
            ["Referer": "basa://embed/folder1/page.html"],
        ] {
            let denied = call("basa://files/docs/asset.txt", sources: sources, headers: headers)
            XCTAssertEqual(denied.status, 403, "\(headers)")
            XCTAssertTrue(denied.body.isEmpty)
            XCTAssertNil(denied.headers["Access-Control-Allow-Origin"])
        }

        let mainDocument = call(
            "basa://files/docs/asset.txt",
            sources: sources,
            mainDocumentURL: "basa://embed/preview/page.html"
        )
        XCTAssertEqual(mainDocument.status, 403)

        let range = call(
            "basa://files/docs/asset.txt",
            range: "bytes=0-1",
            sources: sources,
            headers: ["Origin": "null"]
        )
        XCTAssertEqual(range.status, 403)
        XCTAssertTrue(range.body.isEmpty)

        let other = call("basa://files/docs/asset.txt", sources: sources, headers: ["Origin": "https://evil.example"])
        XCTAssertNotEqual(other.headers["Access-Control-Allow-Origin"], "https://evil.example")
    }

    func testDeniesVaultNotesHiddenFilesAndEscapingSymlinks() throws {
        let embeds = EditorEmbeds()
        XCTAssertTrue(embeds.register(["embedId": "f", "folder": "docs"], root: vault))
        let sources = SchemeSources(editorRoots: [dist], vaultRoot: vault, embed: { embeds.read($0) })

        let deniedFiles = [
            "basa://files/Note.md",
            "basa://files/docs/Note.md",
            "basa://files/docs/Upper.MD",
            "basa://files/board.canvas",
            "basa://files/.obsidian/config.json",
            "basa://files/docs/.hidden",
            "basa://files/docs/.basa-tmp-0123456789ab",
            "basa://files/docs/Image.png.morrow-tmp-abc",
            "basa://files/note-link.txt",
            "basa://files/hidden-link.txt",
            "basa://files/escape-link.txt",
            "basa://files/docs/leak-note.txt",
            "basa://files/docs/leak-hidden.txt",
            "basa://files/docs/escape-vault.txt",
            "basa://files/missing.txt",
            "basa://files/docs/%2e%2e/%2e%2e/outside/secret.txt",
        ]
        for url in deniedFiles {
            let response = call(url, sources: sources)
            XCTAssertEqual(response.status, 404, url)
            XCTAssertFalse(text(response).contains("outside secret"), url)
        }

        let deniedEmbed = [
            "basa://embed/f/Note.md",
            "basa://embed/f/.hidden",
            "basa://embed/f/.basa-tmp-0123456789ab",
            "basa://embed/f/Image.png.morrow-tmp-abc",
            "basa://embed/f/leak-note.txt",
            "basa://embed/f/leak-hidden.txt",
            "basa://embed/f/escape-folder.txt",
            "basa://embed/f/escape-vault.txt",
            "basa://embed/f/../other/private.txt",
            "basa://embed/f/..%2Fother%2Fprivate.txt",
            "basa://embed/f/sub/leak-vault.txt",
        ]
        for url in deniedEmbed {
            let response = call(url, sources: sources)
            XCTAssertEqual(response.status, 404, url)
            XCTAssertFalse(text(response).contains("private sibling"), url)
            XCTAssertFalse(text(response).contains("outside secret"), url)
        }

        let control = call("basa://embed/f/style.css", sources: sources)
        XCTAssertEqual(control.status, 200)
        XCTAssertEqual(text(control), "body { color: red; }")
        XCTAssertEqual(call("basa://files/docs/asset.txt", sources: sources).status, 200)
        XCTAssertEqual(call("basa://files/docs/style.css", sources: sources).status, 200)
    }

    func testPreviewIsolationDeniesEditorFilesAndOtherFolders() {
        let html = vault.appendingPathComponent("docs/sub/page.html")
        let sources = SchemeSources(
            editorRoots: [dist],
            vaultRoot: html.deletingLastPathComponent(),
            embed: { $0 == "folder:preview" ? Data() : nil },
            embedsOnly: true
        )

        let page = call("basa://embed/preview/page.html", sources: sources)
        XCTAssertEqual(page.status, 200)
        XCTAssertTrue(text(page).hasPrefix("<!doctype html>\n"))
        XCTAssertTrue(text(page).contains("<h1>Local</h1>"))
        let pageCSP = page.headers["Content-Security-Policy"] ?? ""
        XCTAssertTrue(pageCSP.contains("default-src 'none'"))
        XCTAssertTrue(pageCSP.contains("frame-ancestors basa://editor"))
        XCTAssertTrue(pageCSP.contains("basa://embed"))
        XCTAssertFalse(pageCSP.contains("basa://files"))
        XCTAssertNil(page.headers["Access-Control-Allow-Origin"])
        XCTAssertEqual(page.headers["Cache-Control"], "no-store")

        let local = call("basa://embed/preview/local.css", sources: sources)
        XCTAssertEqual(local.status, 200)
        XCTAssertEqual(text(local), "local { color: blue; }")
        XCTAssertTrue((local.headers["Content-Security-Policy"] ?? "").contains("style-src 'unsafe-inline' https: basa://embed"))

        let denied = [
            "basa://embed/preview/../style.css",
            "basa://embed/preview/..%2Fstyle.css",
            "basa://embed/preview/parent-link.css",
            "basa://embed/preview/Note.md",
            "basa://embed/preview/.hidden",
            "basa://embed/preview/Image.png.morrow-tmp-abc",
            "basa://embed/preview/escape-folder.txt",
            "basa://embed/preview/leak-vault.txt",
            "basa://embed/preview/",
            "basa://embed/preview",
            "basa://embed/other/private.txt",
            "basa://files/docs/style.css",
            "basa://files/docs/sub/local.css",
            "basa://editor/",
            "basa://editor/index.html",
            "basa://editor/app.js",
        ]
        for url in denied {
            let response = call(url, sources: sources)
            XCTAssertEqual(response.status, 404, url)
            XCTAssertTrue(response.body.isEmpty || !text(response).contains("color:"), url)
            XCTAssertFalse(text(response).contains("outside secret"), url)
        }
    }
}
