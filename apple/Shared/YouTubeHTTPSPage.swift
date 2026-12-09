import SwiftUI
import WebKit

/// YouTube refuses to play (error 153) when the embedding document gives no https Referer, which is the case
/// for a page served from the `basa` scheme. The documented fix for local content is a document whose base
/// URL is https. This is that document in its own web view: it holds only the player iframe, has no bridge to
/// the editor, and reports the IFrame API state over a separate message handler.
@MainActor
final class YouTubeHTTPSPage: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    static let baseURL = URL(string: "https://basa.example/")!
    static let handlerName = "ytReport"

    let webView: WKWebView
    /// Called once with the probe result (`ok`, `detail`).
    var onResult: (([String: Any]) -> Void)?
    private(set) var isPlaying = false
    private var loaded = false

    override init() {
        let configuration = WKWebViewConfiguration()
        configuration.mediaTypesRequiringUserActionForPlayback = []
        #if os(iOS)
        configuration.allowsInlineMediaPlayback = true
        #endif
        webView = WKWebView(frame: .zero, configuration: configuration)
        super.init()
        configuration.userContentController.add(self, name: Self.handlerName)
        webView.navigationDelegate = self
        #if DEBUG
        webView.isInspectable = true
        #endif
    }

    func start(testContent: URL) {
        let page = try? String(contentsOf: testContent.appendingPathComponent("youtube-https.html"), encoding: .utf8)
        let probe = try? String(contentsOf: testContent.appendingPathComponent("youtube-probe.js"), encoding: .utf8)
        guard let page, let probe else {
            onResult?(["ok": false, "detail": ["error": "youtube-https.html or youtube-probe.js missing"]])
            return
        }
        webView.loadHTMLString(page.replacingOccurrences(of: "/*PROBE*/", with: probe), baseURL: Self.baseURL)
    }

    func start(videoId: String) {
        guard let data = try? JSONSerialization.data(withJSONObject: [videoId]),
              let encoded = String(data: data, encoding: .utf8) else { return }
        let page = """
        <!doctype html><html><head><meta charset="utf-8">
        <meta name="referrer" content="strict-origin-when-cross-origin">
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <style>html,body,iframe { margin:0; width:100%; height:100%; border:0; }</style>
        </head><body><iframe id="yt" allow="autoplay; encrypted-media" referrerpolicy="strict-origin-when-cross-origin"></iframe>
        <script>
        const videoId = \(encoded)[0];
        const frame = document.getElementById('yt');
        const query = new URLSearchParams({enablejsapi:'1', autoplay:'1', playsinline:'1', rel:'0', origin:location.origin});
        const send = payload => frame.contentWindow && frame.contentWindow.postMessage(JSON.stringify(payload), 'https://www.youtube-nocookie.com');
        setInterval(() => {
          send({event:'listening', id:'yt1', channel:'widget'});
          send({event:'command', func:'addEventListener', args:['onStateChange'], id:'yt1', channel:'widget'});
        }, 500);
        window.addEventListener('message', event => {
          if (event.source !== frame.contentWindow || event.origin !== 'https://www.youtube-nocookie.com') return;
          let data = event.data;
          if (typeof data === 'string') { try { data = JSON.parse(data); } catch (_) { return; } }
          if (!data || typeof data !== 'object') return;
          const state = data.event === 'onStateChange' ? data.info :
            (data.event === 'infoDelivery' || data.event === 'initialDelivery') && data.info ? data.info.playerState : undefined;
          if (typeof state === 'number') window.webkit.messageHandlers.ytReport.postMessage({playerState: state});
        });
        frame.src = 'https://www.youtube-nocookie.com/embed/' + encodeURIComponent(videoId) + '?' + query;
        </script></body></html>
        """
        webView.loadHTMLString(page, baseURL: Self.baseURL)
    }

    func stop() {
        webView.stopLoading()
        webView.configuration.userContentController.removeScriptMessageHandler(forName: Self.handlerName)
        webView.removeFromSuperview()
        isPlaying = false
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        let origin = message.frameInfo.securityOrigin
        guard message.frameInfo.isMainFrame, origin.protocol == "https", origin.host == Self.baseURL.host,
              let body = message.body as? [String: Any] else { return }
        if let state = body["playerState"] as? Int { isPlaying = state == 1 }
        onResult?(body)
    }

    /// Only the initial document load may happen in the main frame.
    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
    ) {
        if navigationAction.targetFrame?.isMainFrame == true {
            decisionHandler(loaded ? .cancel : .allow)
            loaded = true
        } else {
            decisionHandler(.allow)
        }
    }
}

#if os(macOS)
struct YouTubeHTTPSView: NSViewRepresentable {
    let page: YouTubeHTTPSPage
    func makeNSView(context: Context) -> WKWebView { page.webView }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
}
#else
struct YouTubeHTTPSView: UIViewRepresentable {
    let page: YouTubeHTTPSPage
    func makeUIView(context: Context) -> WKWebView { page.webView }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
}
#endif
