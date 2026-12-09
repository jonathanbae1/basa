import Foundation
import WebKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Hands URLs that the web view must not load to the system.
protocol ExternalOpener: AnyObject {
    func open(_ url: URL)
}

final class SystemOpener: ExternalOpener {
    func open(_ url: URL) {
        #if os(macOS)
        NSWorkspace.shared.open(url)
        #else
        UIApplication.shared.open(url)
        #endif
    }
}

/// Test-mode opener: remembers URLs instead of launching a browser.
final class RecordingOpener: ExternalOpener {
    private(set) var opened: [URL] = []
    func open(_ url: URL) { opened.append(url) }
}

struct NavigationDecision: Codable {
    var url: String
    var type: String
    var targetIsMainFrame: Bool
    var hasTargetFrame: Bool
    var sourceIsMainFrame: Bool
    var sourceOrigin: String
    var allowed: Bool
    var openedExternally: Bool
}

/// Navigation policy of the hosting contract: the main frame may only load `basa://editor/`.
/// Any other main-frame navigation, and any request for a new window, is cancelled and opened with the system.
/// Subframe navigations are allowed; which frames may exist is decided by the main-frame CSP `frame-src`.
final class NavigationPolicy: NSObject, WKNavigationDelegate, WKUIDelegate {
    enum Verdict: Equatable {
        case allow
        case cancelAndOpen
        case cancel
    }

    #if os(macOS)
    var onOpenPanel: ((WKOpenPanelParameters, WKFrameInfo, @escaping ([URL]?) -> Void) -> Void)?

    func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
                 initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor @Sendable ([URL]?) -> Void) {
        guard let onOpenPanel else { completionHandler(nil); return }
        onOpenPanel(parameters, frame, completionHandler)
    }
    #endif

    var opener: ExternalOpener
    /// Called for each decision, on the main thread.
    var onDecision: ((NavigationDecision) -> Void)?
    /// Called when the main frame finished loading, on the main thread.
    var onDidFinish: (() -> Void)?
    /// Called when the main frame failed to load, with the error text.
    var onDidFail: ((String) -> Void)?

    init(opener: ExternalOpener) {
        self.opener = opener
    }

    static func verdict(for url: URL?, targetIsMainFrame: Bool, hasTargetFrame: Bool) -> Verdict {
        if hasTargetFrame && !targetIsMainFrame { return .allow }
        guard let url else { return .cancel }
        if hasTargetFrame, url.scheme == Hosting.scheme, url.host == Hosting.editorHost { return .allow }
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
        let target = navigationAction.targetFrame
        let verdict = Self.verdict(for: url, targetIsMainFrame: target?.isMainFrame ?? false, hasTargetFrame: target != nil)
        record(navigationAction, verdict: verdict)
        if verdict == .cancelAndOpen, let url { opener.open(url) }
        decisionHandler(verdict == .allow ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        onDidFinish?()
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        onDidFail?(String(describing: error))
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        onDidFail?(String(describing: error))
    }

    /// `window.open` and `target=_blank`: never create a web view, hand web links to the system.
    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        let url = navigationAction.request.url
        let verdict = Self.verdict(for: url, targetIsMainFrame: false, hasTargetFrame: false)
        record(navigationAction, verdict: verdict)
        if verdict == .cancelAndOpen, let url { opener.open(url) }
        return nil
    }

    private func record(_ action: WKNavigationAction, verdict: Verdict) {
        let origin = action.sourceFrame.securityOrigin
        onDecision?(NavigationDecision(
            url: action.request.url?.absoluteString ?? "",
            type: String(describing: action.navigationType.rawValue),
            targetIsMainFrame: action.targetFrame?.isMainFrame ?? false,
            hasTargetFrame: action.targetFrame != nil,
            sourceIsMainFrame: action.sourceFrame.isMainFrame,
            sourceOrigin: "\(origin.protocol)://\(origin.host)",
            allowed: verdict == .allow,
            openedExternally: verdict == .cancelAndOpen
        ))
    }
}
