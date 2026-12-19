import QuickLook
import SwiftUI
import WebKit

struct DocumentPreview: View {
    let url: URL
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if ["html", "htm"].contains(url.pathExtension.lowercased()) {
                    HTMLPreview(url: url)
                } else {
                    FilePreview(url: url)
                }
            }
            .navigationTitle(url.lastPathComponent)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .primaryAction) { ShareLink(item: url) }
            }
        }
    }
}

private struct FilePreview: UIViewControllerRepresentable {
    let url: URL
    final class Coordinator: NSObject, QLPreviewControllerDataSource {
        let url: URL
        init(_ url: URL) { self.url = url }
        func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }
        func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> any QLPreviewItem { url as NSURL }
    }
    func makeCoordinator() -> Coordinator { Coordinator(url) }
    func makeUIViewController(context: Context) -> QLPreviewController {
        let controller = QLPreviewController()
        controller.dataSource = context.coordinator
        return controller
    }
    func updateUIViewController(_ uiViewController: QLPreviewController, context: Context) {}
}

private struct HTMLPreview: UIViewRepresentable {
    let url: URL
    final class Coordinator: NSObject, WKNavigationDelegate {
        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
            let url = action.request.url
            let allowed = url?.scheme == Hosting.scheme && url?.host == Hosting.embedHost && url?.path.hasPrefix("/preview/") == true
            decisionHandler(allowed ? .allow : .cancel)
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator() }
    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        let sources = SchemeSources(editorRoots: [], vaultRoot: url.deletingLastPathComponent(),
                                    embed: { $0 == "folder:preview" ? Data() : nil }, embedsOnly: true)
        config.setURLSchemeHandler(BasaSchemeHandler(sources: sources), forURLScheme: Hosting.scheme)
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        let request = URL(string: "basa://embed/preview/")!.appendingPathComponent(url.lastPathComponent)
        view.load(URLRequest(url: request))
        return view
    }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
}

final class EditorEmbeds: @unchecked Sendable {
    private let lock = NSLock()
    private var entries: [String: Data] = [:]

    func read(_ key: String) -> Data? { lock.withLock { entries[key] } }
    func clear() { lock.withLock { entries.removeAll() } }
    func register(_ body: EditorMessage, root: URL) -> Bool {
        guard let id = body["embedId"] as? String, BasaSchemeHandler.isValidEmbedID(id) else { return false }
        if let html = body["html"] as? String {
            lock.withLock { entries[id] = Data(html.utf8) }
        } else if let folder = body["folder"] as? String, !BasaSchemeHandler.isVaultInternal(folder),
                  BasaSchemeHandler.safeFolderURL(root: root, relative: folder) != nil {
            lock.withLock { entries["folder:" + id] = Data(folder.utf8) }
        } else { return false }
        return true
    }
}

extension EditorHost {
    func removePlayers() {
        for player in players.values { player.removeFromSuperview() }
        players.removeAll()
    }

    func positionPlayer(_ body: EditorMessage) {
        guard let webView, let id = body["embedId"] as? String else { return }
        guard body["playing"] as? Bool == true, let rect = body["rect"] as? [String: Double],
              let x = rect["x"], let y = rect["y"], let width = rect["width"], let height = rect["height"],
              let video = body["videoId"] as? String, video.range(of: "^[a-zA-Z0-9_-]{11}$", options: .regularExpression) != nil else {
            players.removeValue(forKey: id)?.removeFromSuperview()
            return
        }
        let frame = CGRect(x: x, y: y, width: width, height: height)
        if let player = players[id] { player.frame = frame; return }
        // YouTube requires an HTTPS referrer. This web view has no editor bridge or vault scheme.
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.allowsInlineMediaPlayback = true
        config.mediaTypesRequiringUserActionForPlayback = []
        let player = WKWebView(frame: frame, configuration: config)
        player.loadHTMLString("""
            <!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
            <style>html,body,iframe{border:0;margin:0;width:100%;height:100%}</style>
            <iframe allow="autoplay;encrypted-media;fullscreen" referrerpolicy="strict-origin-when-cross-origin"
              src="https://www.youtube-nocookie.com/embed/\(video)?playsinline=1&autoplay=1"></iframe>
            """, baseURL: URL(string: "https://basa.example/"))
        webView.addSubview(player)
        players[id] = player
    }
}
