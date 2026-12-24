import Foundation
import WebKit

/// Constants of the web view hosting contract (local scheme `basa`).
enum Hosting {
    static let scheme = "basa"
    static let editorHost = "editor"
    static let filesHost = "files"
    static let embedHost = "embed"
    static let bridgeName = "basa"

    static let editorIndexURL = URL(string: "basa://editor/index.html")!

    @MainActor static func waitForEditor(in view: WKWebView) async throws {
        let reason = try await view.callAsyncJavaScript("""
            if (!window.basa && !window.basaStartup) {
                await new Promise(resolve => {
                    const timeout = setTimeout(resolve, 8000);
                    window.addEventListener('basa-started', () => { clearTimeout(timeout); resolve(); }, {once:true});
                });
            }
            await window.basaStartup;
            return window.basa ? '' : (document.getElementById('root')?.textContent || 'The editor did not load.');
            """, arguments: [:], in: nil, contentWorld: .page)
        if let message = reason as? String, !message.isEmpty { throw EditorError(message) }
    }
    /// The only origin that may read a `basa://files/` response (CORS); a sandboxed embed's origin is `null`.
    static let filesAllowedOrigin = "basa://editor"

    /// CSP header of every `basa://editor/...` response; the main frame document is the one it governs.
    /// `connect-src` names `basa://files` so that the main frame can read a vault file (the positive
    /// control of the embed isolation tests); the files responses allow only the editor origin (`filesAllowedOrigin`).
    static let mainFrameCSP = [
        "default-src 'self'",
        "script-src 'self' 'wasm-unsafe-eval'",
        "style-src 'self' 'unsafe-inline'",
        "img-src 'self' data: blob: https: basa://files",
        "media-src 'self' blob: basa://files",
        "frame-src basa://embed basa://files",
        "font-src 'self' data:",
        "connect-src 'self' basa://files",
        "object-src 'none'",
        "base-uri 'none'",
        "form-action 'none'",
    ].joined(separator: "; ")

    /// CSP header of every `basa://embed/<id>` response: https scripts and inline script allowed.
    static let embedCSP = [
        "default-src 'none'",
        "script-src 'unsafe-inline' https:",
        "style-src 'unsafe-inline' https:",
        "img-src https: data:",
        "font-src https: data:",
        "media-src https:",
        "connect-src https:",
        "base-uri 'none'",
        "form-action 'none'",
    ].joined(separator: "; ")
}
