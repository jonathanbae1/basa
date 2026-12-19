import UIKit
import WebKit

extension EditorHost {
    func attachment(_ path: String) async throws -> URL {
        let root = workspace.root
        guard !path.isEmpty, !path.hasPrefix("/"), !path.contains("\0"), !BasaSchemeHandler.isVaultInternal(path) else {
            throw CocoaError(.fileReadInvalidFileName)
        }
        if let url = BasaSchemeHandler.attachment(root: root, relative: path) { return url }
        if let pending = downloads[path] { return try await pending.value }
        let task = Task { [workspace] in
            try await workspace.sync.download(path: path)
            guard let url = BasaSchemeHandler.attachment(root: root, relative: path) else { throw CocoaError(.fileNoSuchFile) }
            return url
        }
        downloads[path] = task
        defer { downloads[path] = nil }
        return try await task.value
    }

    func fileRequest(_ type: String, _ body: EditorMessage) async throws -> Any? {
        let path = body["path"] as? String ?? body["fileId"] as? String ?? ""
        switch type {
        case "fileExists", "openHtmlFile":
            do {
                let url = try await attachment(path)
                if type == "openHtmlFile" {
                    guard ["html", "htm"].contains(url.pathExtension.lowercased()) else { return ["ok": false] }
                    presentation = EditorPresentation(content: .document(url))
                }
                return ["ok": true]
            } catch { return ["ok": false] }
        case "getFile", "copyImage":
            do {
                let url = try await attachment(path)
                let data = try await Task.detached { try Data(contentsOf: url, options: .mappedIfSafe) }.value
                if type == "copyImage" {
                    guard let image = UIImage(data: data) else { return false }
                    UIPasteboard.general.image = image
                    return true
                }
                let created = try url.resourceValues(forKeys: [.creationDateKey]).creationDate?.timeIntervalSince1970 ?? 0
                let meta: EditorMessage = ["id": path, "name": url.lastPathComponent, "type": BasaSchemeHandler.mimeType(for: url),
                                           "size": data.count, "createdAt": created * 1000]
                return ["meta": meta, "data": data.base64EncodedString()] as EditorMessage
            } catch {
                showNotice(error.localizedDescription)
                if type == "copyImage" { return false }
                return NSNull()
            }
        case "storeFiles":
            guard let files = body["files"] as? [EditorMessage] else { throw CocoaError(.coderReadCorrupt) }
            do {
                let metas = try await workspace.perform { vault in
                    try files.map { file -> EditorMessage in
                        guard let name = file["name"] as? String, let encoded = file["data"] as? String,
                              let bytes = Data(base64Encoded: encoded) else { throw CocoaError(.coderReadCorrupt) }
                        return try editorObject(vault.storeFile(name: name, bytes: bytes))
                    }
                }
                return ["ok": true, "value": metas] as EditorMessage
            } catch { return ["ok": false, "error": error.localizedDescription] as EditorMessage }
        case "saveFile":
            guard let name = body["name"] as? String, !name.isEmpty, name != ".", name != "..", !name.contains("/"), !name.contains("\0"),
                  let encoded = body["data"] as? String, let data = Data(base64Encoded: encoded) else { throw CocoaError(.coderReadCorrupt) }
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
            let url = folder.appendingPathComponent(name)
            do {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
                exportFolder = folder
                try await Task.detached { try data.write(to: url, options: .atomic) }.value
                presentation = EditorPresentation(content: .export(url))
            } catch { dismissPresentation(); workspace.report(error); throw error }
            return nil
        case "openVaultLink":
            guard let href = body["href"] as? String, let relative = href.removingPercentEncoding,
                  !relative.contains("\0"), !relative.contains(":") else { return false }
            let page = body["pagePath"] as? String ?? ""
            let base = relative.hasPrefix("/") ? workspace.root : workspace.root.appendingPathComponent(page).deletingLastPathComponent()
            let target = base.appendingPathComponent(relative).standardizedFileURL
            let prefix = workspace.root.standardizedFileURL.path + "/"
            guard target.path.hasPrefix(prefix) else { return false }
            let key = String(target.path.dropFirst(prefix.count))
            if let linked = workspace.pages.first(where: { $0.path == key }) {
                workspace.open(linked.id)
                return true
            }
            do {
                presentation = EditorPresentation(content: .document(try await attachment(key)))
                return true
            } catch { return false }
        case "fetchImage", "fetchLinkPreview":
            guard let raw = body["url"] as? String, let url = URL(string: raw), EditorFetch.allowed(url) else { return NSNull() }
            do {
                let image = type == "fetchImage"
                let (bytes, mime) = try await EditorFetch.load(url, image: image)
                if image { return ["type": mime, "data": bytes.base64EncodedString()] }
                guard let webView else { return NSNull() }
                // A template's contents are inert. Never insert fetched markup into the editor document.
                return try await webView.callAsyncJavaScript("""
                    const template = document.createElement('template');
                    template.innerHTML = source;
                    const root = template.content;
                    const meta = key => root.querySelector(`meta[property="${key}" i],meta[name="${key}" i]`)?.content;
                    const clean = value => value?.trim().replace(/\\s+/g, ' ').slice(0, 300) || null;
                    return {title: clean(meta('og:title')) || clean(root.querySelector('title')?.textContent),
                            description: clean(meta('og:description')) || clean(meta('description'))};
                    """, arguments: ["source": String(decoding: bytes, as: UTF8.self)], in: nil, contentWorld: .defaultClient)
            } catch { return NSNull() }
        default: throw EditorError("Unknown editor request: \(type)")
        }
    }
}

private final class EditorFetch: NSObject, URLSessionTaskDelegate {
    static func allowed(_ url: URL) -> Bool {
        ["https", "http"].contains(url.scheme?.lowercased()) && url.host != nil && url.user == nil && url.password == nil
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(request.url.map(Self.allowed) == true ? request : nil)
    }

    static func load(_ url: URL, image: Bool) async throws -> (Data, String) {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForResource = image ? 30 : 5
        let session = URLSession(configuration: config, delegate: EditorFetch(), delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        let (stream, response) = try await session.bytes(from: url)
        guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode), let mime = response.mimeType,
              image ? mime.hasPrefix("image/") : mime == "text/html" else { throw URLError(.badServerResponse) }
        let limit = image ? 100 * 1024 * 1024 : 512 * 1024
        var data = Data()
        for try await byte in stream {
            data.append(byte)
            if data.count == limit {
                if image { throw URLError(.dataLengthExceedsMaximum) }
                break
            }
        }
        return (data, mime)
    }
}
