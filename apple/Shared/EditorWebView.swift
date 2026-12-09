import SwiftUI
import WebKit

/// Owns the `WKWebView` and everything the hosting contract puts around it: the `basa` scheme
/// handler, the navigation policy and the `basa` bridge.
@MainActor
final class EditorWebController: NSObject {
    let webView: WKWebView
    let schemeHandler: BasaSchemeHandler
    let navigationPolicy: NavigationPolicy
    let bridge: BridgeHandler

    /// - Parameter ephemeral: the web view keeps nothing (local storage, cookies, caches) beyond its own lifetime, as the
    ///   template preview needs, so that what the editor remembers of a page it shows is not the user's.
    init(sources: SchemeSources, opener: ExternalOpener, ephemeral: Bool = false) {
        schemeHandler = BasaSchemeHandler(sources: sources)
        navigationPolicy = NavigationPolicy(opener: opener)
        bridge = BridgeHandler()

        let configuration = WKWebViewConfiguration()
        if ephemeral { configuration.websiteDataStore = .nonPersistent() }
        configuration.setURLSchemeHandler(schemeHandler, forURLScheme: Hosting.scheme)
        configuration.userContentController.addScriptMessageHandler(bridge, contentWorld: .page, name: Hosting.bridgeName)
        configuration.mediaTypesRequiringUserActionForPlayback = []
        #if os(iOS)
        configuration.allowsInlineMediaPlayback = true
        #endif

        #if os(macOS)
        // The probe tells the swipe monitor whether the pointer is over something that scrolls sideways. It lives in
        // its own content world, so the page cannot call it.
        let pointerProbe = HorizontalScrollProbe()
        pointerProbe.install(in: configuration.userContentController)
        let editorView = EditorWKWebView(frame: .zero, configuration: configuration)
        pointerProbe.webView = editorView
        webView = editorView
        #else
        webView = EditorWKWebView(frame: .zero, configuration: configuration)
        #endif
        webView.navigationDelegate = navigationPolicy
        webView.uiDelegate = navigationPolicy
        #if os(macOS)
        // Back and Forward belong to Basa's own history (side buttons and swipes go through `NavigationInputMonitor`);
        // the web view's history holds the one editor page and must not answer a swipe.
        webView.allowsBackForwardNavigationGestures = false
        // Before the page paints, a web view draws a white default background: a flash in dark mode. The editor paints
        // its own background, so the view draws none and the window's shows until then. The setting is private: on
        // macOS 26 the view answers only `_setDrawsBackground:`, which key-value coding finds for `drawsBackground`, so
        // the guard must not ask for the public spelling (it did, skipped the setting, and every page opened white).
        if webView.responds(to: NSSelectorFromString("_setDrawsBackground:"))
            || webView.responds(to: NSSelectorFromString("setDrawsBackground:")) {
            webView.setValue(false, forKey: "drawsBackground")
        }
        #endif
        #if DEBUG
        webView.isInspectable = true
        #endif
        super.init()
    }

    func load(_ url: URL) {
        webView.load(URLRequest(url: url))
    }

    /// Delivers `message` to `window.basa.receive(...)` in the main frame and returns what `receive`
    /// returned (the reply of `patch` and `flush`).
    @discardableResult
    func send(_ message: HostMessage) async throws -> Any? {
        try await webView.callAsyncJavaScript(
            "return window.basa.receive(message);",
            arguments: ["message": message.json],
            in: nil,
            contentWorld: .page
        )
    }
}

#if os(macOS)
struct EditorWebView: NSViewRepresentable {
    let controller: EditorWebController
    func makeNSView(context: Context) -> WKWebView { controller.webView }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
}

/// The editor's web view, which the viewer of an HTML file uses as well. ⌘[ and ⌘] reach the main menu's Go ▸ Back and
/// Forward first, and the view knows whether the pointer is over something that scrolls sideways (a swipe there belongs to
/// the content; only the editor's page reports it, `HorizontalScrollProbe`).
@MainActor
final class EditorWKWebView: WKWebView {
    /// Set by `HorizontalScrollProbe` from the page's pointer events; false until the page has reported.
    fileprivate(set) var pointerIsOverHorizontalScroller = false

    /// False while the view is not the page on show (a tab on Home, or another tab): the window keeps it, invisible, and Tab
    /// must not take the keyboard into it from the sidebar or a screen.
    var takesKeyboardFocus = true

    override var acceptsFirstResponder: Bool { takesKeyboardFocus && super.acceptsFirstResponder }

    /// A web view takes key equivalents before the main menu does and answers YES for every one it sends on to the
    /// page, so what the page or WebKit does with ⌘[ would decide whether Go ▸ Back runs. The menu is asked first; a
    /// disabled item (nothing to go back to) lets the event take its usual way.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if NavigationInput.direction(forKeyEquivalent: event.charactersIgnoringModifiers, modifierFlags: event.modifierFlags) != nil,
           NSApp.mainMenu?.performKeyEquivalent(with: event) == true {
            return true
        }
        return super.performKeyEquivalent(with: event)
    }
}

/// Reports from the editor page whether the element under the pointer, or the page itself, scrolls horizontally. The
/// scroll events that start a swipe must be judged at once, so the answer is kept ready here, not asked for per event.
/// A frame (an embed, an HTML file) counts as scrolling: its content is not visible from here.
///
/// The answer belongs to a point, not to an element: the page can change under a pointer that does not move (Back by
/// keyboard or side button loads another page, a table grows while typing, the page scrolls). So the script keeps the
/// pointer's coordinates and judges again what is at that point (`elementFromPoint`) after a pointer move, a change of
/// the document, a resize or a scroll. A pointer that left the page is over nothing that scrolls.
///
/// A pointer inside a frame is the exception: the frame's document receives its moves and this document receives none,
/// so the last point this document heard is outside the frame, and the answer would stay what that point gave (no
/// scrolling) while the fingers scroll the frame sideways. What this document does hear is the pointer entering and
/// leaving the frame's element (`pointerover` and `pointerout`), so the script remembers which frame the pointer is in
/// as that element, not as a point: the frame moves under a pointer that does not (the page scrolls vertically over the
/// frame), and the remembered point would then be somewhere else.
@MainActor
final class HorizontalScrollProbe: NSObject, WKScriptMessageHandler {
    private static let handlerName = "basaPointerScroll"
    private static let world = WKContentWorld.world(name: "basa.navigationInput")
    private static let source = """
    (() => {
      let reported = false;
      let pending = false;
      let point = null;
      // the frame element the pointer is in; the frame's own document hears the pointer there, this one does not
      let frame = null;
      const scrollsSideways = (element) => {
        for (let node = element; node && node !== document.documentElement; node = node.parentElement) {
          if (node.tagName === 'IFRAME') return true;
          if (node.scrollWidth > node.clientWidth + 1) {
            const overflow = getComputedStyle(node).overflowX;
            if (overflow === 'auto' || overflow === 'scroll') return true;
          }
        }
        const root = document.scrollingElement;
        return !!root && root.scrollWidth > root.clientWidth + 1;
      };
      const report = (now) => {
        if (now === reported) return;
        reported = now;
        window.webkit.messageHandlers.\(HorizontalScrollProbe.handlerName).postMessage(now);
      };
      // judged at most once per 16 ms, from the point, whatever asked for it; a timer, not requestAnimationFrame, so a
      // change made while the window is hidden or occluded is judged too
      const judge = () => {
        if (pending) return;
        pending = true;
        setTimeout(() => {
          pending = false;
          if (frame !== null && !frame.isConnected) frame = null;
          report(frame !== null || (point !== null && scrollsSideways(document.elementFromPoint(point.x, point.y))));
        }, 16);
      };
      addEventListener('pointermove', (event) => {
        point = { x: event.clientX, y: event.clientY };
        judge();
      }, { capture: true, passive: true });
      // entering a frame is the last thing this document hears of the pointer until it comes out again
      addEventListener('pointerover', (event) => {
        point = { x: event.clientX, y: event.clientY };
        if (event.target instanceof HTMLIFrameElement) frame = event.target;
        judge();
      }, { capture: true, passive: true });
      addEventListener('pointerout', (event) => {
        if (event.target === frame) { frame = null; judge(); }
      }, { capture: true, passive: true });
      document.documentElement.addEventListener('pointerleave', () => { point = null; frame = null; judge(); }, { passive: true });
      addEventListener('resize', judge, { passive: true });
      addEventListener('scroll', judge, { capture: true, passive: true });
      new MutationObserver(judge).observe(document.documentElement,
        { childList: true, subtree: true, attributes: true, characterData: true });
    })();
    """

    weak var webView: EditorWKWebView?

    func install(in controller: WKUserContentController) {
        controller.addUserScript(WKUserScript(source: Self.source, injectionTime: .atDocumentStart, forMainFrameOnly: true, in: Self.world))
        controller.add(self, contentWorld: Self.world, name: Self.handlerName)
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, let value = message.body as? Bool else { return }
        webView?.pointerIsOverHorizontalScroller = value
    }
}
#else
struct EditorWebView: UIViewRepresentable {
    let controller: EditorWebController
    func makeUIView(context: Context) -> WKWebView { controller.webView }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
}

/// The editor's web view on the iPhone. The bar above the keyboard is the shell's formatting bar (`keyboardBar`, set by
/// the page's `FormatBarFeature`) in place of WebKit's form assistant (previous, next, done), which has nothing to do on
/// a page; WebKit asks the web view for it. Without a bar (the template preview) the form assistant stays.
@MainActor
final class EditorWKWebView: WKWebView {
    var keyboardBar: UIView?
    override var inputAccessoryView: UIView? { keyboardBar ?? super.inputAccessoryView }
}
#endif
