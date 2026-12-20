import Foundation
import UniformTypeIdentifiers
import WebKit

/// What the scheme handler may serve. Immutable snapshot handed to the background reader.
struct SchemeSources {
    /// Directories searched in order for `basa://editor/<path>`.
    var editorRoots: [URL]
    /// Root of `basa://files/<path>`; nil serves 404.
    var vaultRoot: URL?
    /// What `basa://embed/` serves, by key. A key of letters, digits, `-`, `_` and `.` is the id of an embed's own
    /// HTML; `folder:<id>` is the vault-relative folder (UTF-8) that the embed `<id>` of an `.html` file may load
    /// its relative files from. One closure carries both, so that the store owns every embed registration.
    var embed: @Sendable (String) -> Data?
    /// Serves `basa://embed/` and nothing else: the viewer of an `.html` file is a web view of its own, so it has no use for
    /// the editor's files or for `basa://files/`, and a page that navigates to them must find nothing there.
    var embedsOnly = false
}

struct ServedResponse {
    var status: Int
    var headers: [String: String]
    var body: Data
}

/// Serves `basa://editor/`, `basa://files/` and `basa://embed/`.
final class BasaSchemeHandler: NSObject {
    /// Largest body of one 206 response. An open-ended range gets a shorter answer, which HTTP allows.
    static let maxRangeBytes = 8 * 1024 * 1024

    let sources: SchemeSources
    var download: (@MainActor (String) async throws -> Void)?

    private var active = Set<ObjectIdentifier>()

    init(sources: SchemeSources) {
        self.sources = sources
    }

    @MainActor
    func webView(_ webView: WKWebView, start urlSchemeTask: any WKURLSchemeTask) {
        let id = ObjectIdentifier(urlSchemeTask as AnyObject)
        active.insert(id)
        let request = urlSchemeTask.request
        let url = request.url
        let range = request.value(forHTTPHeaderField: "Range")
        let method = request.httpMethod ?? "GET"
        let snapshot = sources
        let read: @Sendable () -> ServedResponse = {
            Self.serve(url: url, range: range, method: method, sources: snapshot, request: request)
        }
        Task { @MainActor in
            var served = await Task.detached(priority: .userInitiated, operation: read).value
            if active.contains(id), served.status == 404, let url, url.host == Hosting.filesHost, let download {
                do {
                    try await download(String(url.path.dropFirst()))
                    guard active.contains(id) else { return }
                    served = await Task.detached(priority: .userInitiated, operation: read).value
                } catch {
                    guard active.remove(id) != nil else { return }
                    urlSchemeTask.didFailWithError(error)
                    return
                }
            }
            // WebKit forbids callbacks after stop, including while waiting for a deferred attachment.
            guard active.remove(id) != nil else { return }
            let response = HTTPURLResponse(url: url ?? Hosting.editorIndexURL, statusCode: served.status,
                                           httpVersion: "HTTP/1.1", headerFields: served.headers)!
            urlSchemeTask.didReceive(response)
            if !served.body.isEmpty { urlSchemeTask.didReceive(served.body) }
            urlSchemeTask.didFinish()
        }
    }

    @MainActor
    func webView(_ webView: WKWebView, stop urlSchemeTask: any WKURLSchemeTask) {
        active.remove(ObjectIdentifier(urlSchemeTask as AnyObject))
    }

    // MARK: - Resolution (runs off the main thread, no shared mutable state)

    static func serve(url: URL?, range: String?, method: String, sources: SchemeSources, request: URLRequest? = nil) -> ServedResponse {
        guard let url, url.scheme == Hosting.scheme, let host = url.host else {
            return plain(404, host: "", path: url?.path ?? "", range: range)
        }
        let path = url.path
        guard method == "GET" || method == "HEAD" else {
            return plain(405, host: host, path: path, range: range)
        }
        if sources.embedsOnly, host != Hosting.embedHost { return plain(404, host: host, path: path, range: range) }
        switch host {
        case Hosting.editorHost:
            let relative = path == "/" || path.isEmpty ? "index.html" : path
            for root in sources.editorRoots {
                if let file = safeFileURL(root: root, relative: relative) {
                    return serveFile(file, host: host, path: path, range: range, method: method, extra: [
                        "Content-Security-Policy": Hosting.mainFrameCSP,
                        "Cache-Control": "no-store",
                        "X-Content-Type-Options": "nosniff",
                    ])
                }
            }
            return plain(404, host: host, path: path, range: range)
        case Hosting.filesHost:
            if let request, refusesFileRequest(request) {
                return plain(403, host: host, path: path, range: range)
            }
            guard let root = sources.vaultRoot, let file = attachment(root: root, relative: path) else {
                return plain(404, host: host, path: path, range: range)
            }
            return serveFile(file, host: host, path: path, range: range, method: method, extra: [
                "X-Content-Type-Options": "nosniff",
                "Access-Control-Allow-Origin": Hosting.filesAllowedOrigin,
                "Vary": "Origin",
            ])
        case Hosting.embedHost:
            // `/<id>` is the HTML of an embed block; `/<id>/<path>` is a file of the folder registered for `<id>`
            let parts = path.dropFirst().split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false)
            let id = parts.first.map(String.init) ?? ""
            guard isValidEmbedID(id) else { return plain(404, host: host, path: path, range: range) }
            if parts.count == 2 {
                guard let root = sources.vaultRoot,
                      let folderBytes = sources.embed("folder:" + id),
                      let folder = String(data: folderBytes, encoding: .utf8),
                      let base = safeFolderURL(root: root, relative: folder),
                      let file = safeFileURL(root: base, relative: String(parts[1]))
                else { return plain(404, host: host, path: path, range: range) }
                // judged by the path asked for and by where a symlink inside the folder really leads
                let resolved = String(file.path.dropFirst(root.resolvingSymlinksInPath().path.count))
                guard !isVaultInternal(folder + "/" + parts[1]), !isVaultInternal(resolved) else {
                    return plain(404, host: host, path: path, range: range)
                }
                let allowed = embedHeaders(allowing: Hosting.embedHost)
                if ["html", "htm"].contains(file.pathExtension.lowercased()), let html = try? Data(contentsOf: file) {
                    return embedDocument(html, host: host, path: path, range: range, method: method, headers: allowed)
                }
                return serveFile(file, host: host, path: path, range: range, method: method, extra: allowed)
            }
            guard let html = sources.embed(id) else { return plain(404, host: host, path: path, range: range) }
            return embedDocument(html, host: host, path: path, range: range, method: method, headers: embedHeaders(allowing: nil))
        default:
            return plain(404, host: host, path: path, range: range)
        }
    }

    /// An embed's page with the script that tells the editor how tall the page is. The editor frames the page at
    /// a height it cannot know, and an author of HTML writes no code for a frame they do not know about. The page
    /// is shown in standards mode, as a page of a browser that has a doctype is: in quirks mode `html` fills the
    /// frame, so the height of the content could not be told from the height of the frame. A byte order mark is
    /// dropped, because after the doctype it would be a line of its own.
    static func embedDocument(
        _ html: Data, host: String, path: String, range: String?, method: String, headers: [String: String]
    ) -> ServedResponse {
        let content = html.starts(with: [0xEF, 0xBB, 0xBF]) ? html.dropFirst(3) : html[...]
        let body = Data("<!doctype html>\n".utf8) + content + Data(heightReporter.utf8)
        var headers = headers
        headers["Content-Type"] = "text/html; charset=utf-8"
        headers["Content-Length"] = String(body.count)
        return ServedResponse(
            status: 200, headers: headers, body: method == "HEAD" ? Data() : body
        )
    }

    /// The height of the page itself (`html` is as tall as its content, whatever the frame is), reported again
    /// whenever it changes. A page that has no end (an open comment or script) never reaches it, and the editor
    /// keeps its default height.
    private static let heightReporter = """

        <script>(function () {
          // the viewer of an .html file shows the page as the top document: nobody is above it to tell
          if (window.parent === window) return;
          var last = -1;
          function report() {
            var height = Math.ceil(document.documentElement.getBoundingClientRect().height);
            if (height !== last) { last = height; parent.postMessage({type: 'embed-height', height: height}, '*'); }
          }
          new ResizeObserver(report).observe(document.documentElement);
          addEventListener('load', report);
          report();
        })();</script>
        """

    /// Headers of every response of an embed. `allowing` names a host that the page may load scripts, styles,
    /// images, fonts and media from: the files of an embedded `.html` file's folder. An embedded block has no
    /// such host, and neither of them may read `basa://files/`.
    private static func embedHeaders(allowing host: String?) -> [String: String] {
        let policy = host.map { host in
            Hosting.embedCSP.components(separatedBy: "; ").map { directive in
                ["script-src", "style-src", "img-src", "font-src", "media-src"].contains { directive.hasPrefix($0 + " ") }
                    ? directive + " \(Hosting.scheme)://\(host)" : directive
            }.joined(separator: "; ")
        } ?? Hosting.embedCSP
        return [
            "Content-Security-Policy": policy + "; frame-ancestors basa://editor",
            "Cache-Control": "no-store",
            "X-Content-Type-Options": "nosniff",
        ]
    }

    // Opaque sandbox fetch/XHR sends Origin: null; identified embed requests are refused.
    // Unidentified no-cors loads cannot expose bytes or status to the embed: files responses
    // have no CORS allow headers, so cross-origin loads remain opaque (and images tainted).
    static func refusesFileRequest(_ request: URLRequest) -> Bool {
        guard request.url?.scheme?.lowercased() == Hosting.scheme,
              request.url?.host?.lowercased() == Hosting.filesHost else { return false }
        if request.value(forHTTPHeaderField: "Origin")?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() == "null" {
            return true
        }
        let origins = [request.mainDocumentURL?.absoluteString,
                       request.value(forHTTPHeaderField: "Origin"),
                       request.value(forHTTPHeaderField: "Referer")]
        return origins.compactMap { $0 }.contains {
            guard let url = URL(string: $0) else { return false }
            return url.scheme?.lowercased() == Hosting.scheme && url.host?.lowercased() == Hosting.embedHost
        }
    }

    static func isValidEmbedID(_ id: String) -> Bool {
        !id.isEmpty && id.utf8.count <= 128
            && id.unicodeScalars.allSatisfy { CharacterSet.alphanumerics.contains($0) || "-_.".unicodeScalars.contains($0) }
            && !id.hasPrefix(".")
    }

    /// The vault's own files, which an embedded page never gets as assets: notes and canvases (a conflict copy is
    /// a note), the temporary file of a note an older version was writing, and anything below a name that starts with
    /// a dot (`.trash`, `.obsidian`, `.basa`, Basa's own temporary files), whatever folder the page is in. `relative`
    /// is below the vault root.
    private static let olderTempMarker = legacyTempMarker()

    static func isVaultInternal(_ relative: String) -> Bool {
        let parts = relative.split(separator: "/", omittingEmptySubsequences: true)
        guard let name = parts.last?.lowercased() else { return false }
        return parts.contains { $0.hasPrefix(".") }
            || [".md", ".markdown", ".canvas"].contains { name.hasSuffix($0) }
            || name.contains(olderTempMarker)
    }

    static func attachment(root: URL, relative: String) -> URL? {
        guard !isVaultInternal(relative), let url = safeFileURL(root: root, relative: relative),
              !isVaultInternal(String(url.path.dropFirst(root.resolvingSymlinksInPath().path.count))) else { return nil }
        return url
    }

    /// Resolves `relative` below `root`, rejecting `..` components and symlinks that leave the root.
    static func safeFileURL(root: URL, relative: String) -> URL? {
        let parts = relative.split(separator: "/", omittingEmptySubsequences: true).map(String.init)
        if parts.isEmpty || parts.contains("..") || parts.contains(".") || parts.contains(where: { $0.contains("\0") }) {
            return nil
        }
        let resolvedRoot = root.resolvingSymlinksInPath()
        let candidate = parts.reduce(resolvedRoot) { $0.appendingPathComponent($1) }.resolvingSymlinksInPath()
        guard candidate.path.hasPrefix(resolvedRoot.path + "/") else { return nil }
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: candidate.path, isDirectory: &isDir), !isDir.boolValue else { return nil }
        return candidate
    }

    /// Resolves the directory `relative` below `root` as `safeFileURL` does a file; an empty `relative` is `root`.
    static func safeFolderURL(root: URL, relative: String) -> URL? {
        let parts = relative.split(separator: "/", omittingEmptySubsequences: true).map(String.init)
        if parts.contains("..") || parts.contains(".") || parts.contains(where: { $0.contains("\0") }) { return nil }
        let resolvedRoot = root.resolvingSymlinksInPath()
        let candidate = parts.reduce(resolvedRoot) { $0.appendingPathComponent($1) }.resolvingSymlinksInPath()
        guard candidate.path == resolvedRoot.path || candidate.path.hasPrefix(resolvedRoot.path + "/") else { return nil }
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: candidate.path, isDirectory: &isDir), isDir.boolValue else { return nil }
        return candidate
    }

    enum ByteRange: Equatable {
        case none
        case satisfiable(start: Int, end: Int)
        case unsatisfiable
    }

    /// Parses a single `bytes=a-b`, `bytes=a-` or `bytes=-n` range. Multi-range requests are treated as no range.
    static func parseRange(_ header: String?, size: Int) -> ByteRange {
        guard let header, header.hasPrefix("bytes="), !header.contains(",") else { return .none }
        let spec = header.dropFirst("bytes=".count).trimmingCharacters(in: .whitespaces)
        let bounds = spec.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false).map(String.init)
        guard bounds.count == 2 else { return .none }
        if bounds[0].isEmpty {
            guard let suffix = Int(bounds[1]), suffix > 0 else { return .unsatisfiable }
            if size == 0 { return .unsatisfiable }
            return .satisfiable(start: max(0, size - suffix), end: size - 1)
        }
        guard let start = Int(bounds[0]), start >= 0 else { return .none }
        let requestedEnd = bounds[1].isEmpty ? Int.max : (Int(bounds[1]) ?? Int.max)
        if requestedEnd < start { return .none }
        if start >= size { return .unsatisfiable }
        let end = min(requestedEnd, size - 1, start + maxRangeBytes - 1)
        return .satisfiable(start: start, end: end)
    }

    static func serveFile(
        _ file: URL, host: String, path: String, range: String?, method: String, extra: [String: String]
    ) -> ServedResponse {
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: file.path),
              let size = (attributes[.size] as? NSNumber)?.intValue
        else { return plain(404, host: host, path: path, range: range) }

        var headers = extra
        headers["Content-Type"] = mimeType(for: file)
        headers["Accept-Ranges"] = "bytes"

        let status: Int
        var contentRange: String?
        var body = Data()
        switch parseRange(range, size: size) {
        case .none:
            status = 200
            headers["Content-Length"] = String(size)
            if method == "GET" {
                guard let data = try? Data(contentsOf: file, options: .mappedIfSafe) else {
                    return plain(500, host: host, path: path, range: range)
                }
                body = data
            }
        case .unsatisfiable:
            status = 416
            contentRange = "bytes */\(size)"
            headers["Content-Range"] = contentRange
            headers["Content-Length"] = "0"
        case let .satisfiable(start, end):
            status = 206
            let length = end - start + 1
            contentRange = "bytes \(start)-\(end)/\(size)"
            headers["Content-Range"] = contentRange
            headers["Content-Length"] = String(length)
            if method == "GET" {
                guard let handle = try? FileHandle(forReadingFrom: file) else {
                    return plain(500, host: host, path: path, range: range)
                }
                defer { try? handle.close() }
                do {
                    try handle.seek(toOffset: UInt64(start))
                    guard let bytes = try handle.read(upToCount: length), bytes.count == length else {
                        return plain(500, host: host, path: path, range: range)
                    }
                    body = bytes
                } catch {
                    return plain(500, host: host, path: path, range: range)
                }
            }
        }
        return ServedResponse(
            status: status, headers: headers, body: body
        )
    }

    static func plain(_ status: Int, host: String, path: String, range: String?) -> ServedResponse {
        ServedResponse(
            status: status,
            headers: ["Content-Type": "text/plain; charset=utf-8", "Content-Length": "0", "X-Content-Type-Options": "nosniff"],
            body: Data()
        )
    }

    private static let mimeOverrides: [String: String] = [
        "html": "text/html; charset=utf-8", "htm": "text/html; charset=utf-8",
        "js": "text/javascript; charset=utf-8", "mjs": "text/javascript; charset=utf-8",
        "css": "text/css; charset=utf-8", "json": "application/json; charset=utf-8",
        "wasm": "application/wasm", "svg": "image/svg+xml", "m4a": "audio/mp4",
        "mp3": "audio/mpeg", "wav": "audio/wav", "png": "image/png", "jpg": "image/jpeg",
        "jpeg": "image/jpeg", "gif": "image/gif", "webp": "image/webp", "woff2": "font/woff2",
        "woff": "font/woff", "map": "application/json",
    ]

    static func mimeType(for file: URL) -> String {
        let ext = file.pathExtension.lowercased()
        if let mime = mimeOverrides[ext] { return mime }
        return UTType(filenameExtension: ext)?.preferredMIMEType ?? "application/octet-stream"
    }
}

extension BasaSchemeHandler: WKURLSchemeHandler {}
