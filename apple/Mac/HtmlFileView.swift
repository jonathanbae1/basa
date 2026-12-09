import SwiftUI
import WebKit

// New in Basa: the viewer of an `.html` file of the vault. A page shows such a file as a frame inside the editor; the Open
// button of that frame (spec/BRIDGE.md `openHtmlFile`) shows the file by itself in a preview over the window
// (`HtmlFilePreview`, as large as the window allows, for a dashboard wider than a page column), and the preview's Open in
// Tab gives it a tab of its own filling the column (`Route.htmlFile`, `HtmlFileView`).
//
// The file runs in a web view of its own with the isolation it has in the editor's frame, and for the same reasons: scripts
// run (the dashboards draw their charts with them), and nothing else is reachable. The web view has no `basa` bridge handler
// and no user script, keeps no data beyond its lifetime, is served `basa://embed/` only (`SchemeSources.embedsOnly`, so neither
// `basa://files/` nor the editor's files exist for it), reads the files of the file's own folder alone under the embed policy
// (`BasaSchemeHandler.serve`), and its navigation delegate lets the page load nothing but its own folder: a link to the web
// goes to the system opener, every other navigation is cancelled. The page is white as in a browser window.
//
// Accessibility identifiers: `htmlfile.view` (the web view) and `htmlfile.missing` (the text shown when the file is gone);
// the preview is `htmlpreview.view`, with `htmlpreview.openTab` and `htmlpreview.close`.

/// What the viewer's web view may navigate to: the files of its own folder, nothing else, and nothing outside the viewer.
@MainActor
final class HtmlFileNavigationPolicy: NSObject, WKNavigationDelegate, WKUIDelegate {
    private let embedID: String
    var opener: ExternalOpener

    init(embedID: String, opener: ExternalOpener) {
        self.embedID = embedID
        self.opener = opener
    }

    /// The page and what it links to inside its folder load. A link to the web or a mail address of the main frame goes to the
    /// system; everything else is cancelled: the editor, the vault's files, other schemes, and any frame that is not the page's.
    nonisolated static func verdict(for url: URL?, targetIsMainFrame: Bool, embedID: String) -> NavigationPolicy.Verdict {
        guard let url else { return .cancel }
        if url.scheme == Hosting.scheme, url.host == Hosting.embedHost, url.pathComponents.dropFirst().first == embedID { return .allow }
        guard targetIsMainFrame else { return .cancel }
        switch url.scheme?.lowercased() {
        case "http", "https", "mailto": return .cancelAndOpen
        default: return .cancel
        }
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
    ) {
        let url = navigationAction.request.url
        let verdict = Self.verdict(for: url, targetIsMainFrame: navigationAction.targetFrame?.isMainFrame ?? false, embedID: embedID)
        if verdict == .cancelAndOpen, let url { opener.open(url) }
        decisionHandler(verdict == .allow ? .allow : .cancel)
    }

    /// `window.open` and `target=_blank` never make a web view; a web link goes to the system.
    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        let url = navigationAction.request.url
        if Self.verdict(for: url, targetIsMainFrame: true, embedID: embedID) == .cancelAndOpen, let url { opener.open(url) }
        return nil
    }
}

/// The web view of one `.html` file, or nothing when the file is not there.
@MainActor
final class HtmlFileViewer: ObservableObject {
    /// The id the file's folder is registered under; the viewer serves one folder, so one id is enough.
    static let embedID = "viewer"

    let path: String
    /// `nil` when the path cannot be opened or the file is missing from the vault.
    let webView: EditorWKWebView?
    private let policy: HtmlFileNavigationPolicy
    /// The web view does not keep its scheme handler alive.
    private let schemeHandler: BasaSchemeHandler?

    init(path: String, vaultRoot: URL?, opener: ExternalOpener = SystemOpener()) {
        self.path = path
        policy = HtmlFileNavigationPolicy(embedID: Self.embedID, opener: opener)
        guard let vaultRoot, HtmlFileLocation.resolve(path, in: vaultRoot) != nil else {
            webView = nil
            schemeHandler = nil
            return
        }
        let folder = Data(HtmlFileLocation.folder(of: path).utf8)
        let key = "folder:" + Self.embedID
        let sources = SchemeSources(editorRoots: [], vaultRoot: vaultRoot, embed: { $0 == key ? folder : nil }, embedsOnly: true)
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        let handler = BasaSchemeHandler(sources: sources)
        schemeHandler = handler
        configuration.setURLSchemeHandler(handler, forURLScheme: Hosting.scheme)
        let web = EditorWKWebView(frame: .zero, configuration: configuration)
        web.navigationDelegate = policy
        web.uiDelegate = policy
        // The history belongs to Basa (⌘[ ⌘], the side buttons); a swipe on this page never navigates (`Route.ownsSidewaysScroll`).
        web.allowsBackForwardNavigationGestures = false
        // a page is written for a white browser window, whatever the app's appearance
        web.appearance = NSAppearance(named: .aqua)
        web.underPageBackgroundColor = .white
        #if DEBUG
        web.isInspectable = true
        #endif
        webView = web
        let name = HtmlFileLocation.name(of: path).addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? ""
        if let url = URL(string: "\(Hosting.scheme)://\(Hosting.embedHost)/\(Self.embedID)/\(name)") {
            web.load(URLRequest(url: url))
        }
    }
}

/// The detail column of `Route.htmlFile`: the file filling the column, or a plain message when it is gone.
struct HtmlFileView: View {
    private let path: String
    @StateObject private var viewer: HtmlFileViewer

    init(path: String, vaultRoot: URL?) {
        self.path = path
        _viewer = StateObject(wrappedValue: HtmlFileViewer(path: path, vaultRoot: vaultRoot))
    }

    var body: some View {
        if let webView = viewer.webView {
            HtmlFileWebView(webView: webView)
                // a colour background fills the safe area by default, and white under the translucent toolbar hid the
                // tab strip's titles; the page stays below the toolbar like every other route
                .background(Color.white, ignoresSafeAreaEdges: [])
                .accessibilityIdentifier("htmlfile.view")
        } else {
            Text("“\(HtmlFileLocation.name(of: path))” is missing from the vault.")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityIdentifier("htmlfile.missing")
        }
    }
}

/// The preview over the window of an `.html` file: its name, Open in Tab and Close above the file. Esc closes it too
/// (`NavigationInput`, which sees the key before the web views do).
struct HtmlFilePreview: View {
    let path: String
    let vaultRoot: URL?
    var onOpenInTab: () -> Void
    var onClose: () -> Void

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "globe")
                    .foregroundStyle(.secondary)
                Text(HtmlFileLocation.name(of: path))
                    .font(.system(size: 13, weight: .semibold))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
                Button("Open in Tab", action: onOpenInTab)
                    .accessibilityIdentifier("htmlpreview.openTab")
                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .semibold))
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Close (Esc)")
                .accessibilityLabel("Close")
                .accessibilityIdentifier("htmlpreview.close")
            }
            .padding(.horizontal, 14)
            .frame(height: 40)
            Divider()
            HtmlFileView(path: path, vaultRoot: vaultRoot)
                .id(path)
        }
        .background(.background, in: shape)
        .clipShape(shape)
        .overlay(shape.strokeBorder(Color.primary.opacity(0.12)))
        .shadow(color: .black.opacity(0.22), radius: 28, y: 10)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("htmlpreview.view")
    }
}

private struct HtmlFileWebView: NSViewRepresentable {
    let webView: WKWebView
    func makeNSView(context: Context) -> WKWebView { webView }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
}
