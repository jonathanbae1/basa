#if os(macOS)
import AppKit
import CryptoKit
import Foundation
import WebKit

@MainActor
protocol FirstFrameProbeHost: AnyObject {
    func firstFrameSelectPage(path: String) async throws
    func firstFrameSession() async throws -> EditorSession
    // Install before typing; invoke for each coordinator acknowledgement, with its ok field.
    var firstFrameAck: ((Bool) -> Void)? { get set }
}

@MainActor
final class FirstFrameProbe {
    private let host: any FirstFrameProbeHost
    private let vault: URL
    private let page: String
    private let result: URL
    private var acknowledged = false
    private var rejected = false

    init(host: any FirstFrameProbeHost, vault: URL, page: String, result: URL) {
        self.host = host
        self.vault = vault
        self.page = page
        self.result = result
    }

    func run() async {
        var output: [String: Any] = ["editable": false, "saved": false, "ok_ack": false, "valid": false]
        do {
            let file = vault.appendingPathComponent(page)
            let before = SHA256.hash(data: try Data(contentsOf: file))
            try await host.firstFrameSelectPage(path: page)
            let session = try await host.firstFrameSession()
            var prepared = false
            for _ in 0..<400 {
                if !prepared, let window = session.controller.webView.window {
                    MacInput.prepareProbeWindow(window)
                    prepared = true
                }
                if session.readyNs != nil && session.controller.webView.window != nil { break }
                try await Task.sleep(for: .milliseconds(50))
            }
            guard let ready = session.readyNs, session.loadStartNs > 0, ready >= session.loadStartNs,
                  let window = session.controller.webView.window else {
                throw AutomationProbeError.message("page did not become ready")
            }
            output["first_editable_ms"] = Double(ready - session.loadStartNs) / 1_000_000
            let web = session.controller.webView
            _ = try await web.callAsyncJavaScript("return window.basa.receive({type:'debugEnable'});", contentWorld: .page)
            guard let state = await session.requestState(), state["editable"] as? Bool == true else {
                throw AutomationProbeError.message("editor is not editable")
            }
            output["editable"] = true
            guard let blocks = state["blocks"] as? [[String: Any]],
                  let paragraph = blocks.first(where: { $0["type"] as? String == "paragraph" }),
                  let x = (paragraph["x"] as? NSNumber)?.doubleValue,
                  let y = (paragraph["y"] as? NSNumber)?.doubleValue else {
                throw AutomationProbeError.message("no visible paragraph")
            }
            host.firstFrameAck = { [weak self] ok in
                if ok { self?.acknowledged = true } else { self?.rejected = true }
            }
            MacInput.prepare(window, webView: web)
            MacInput.click(at: CGPoint(x: x + 60, y: y + 12), in: web)
            guard await MacInput.type("a", into: window, intervalMs: 60) == 1 else {
                throw AutomationProbeError.message("could not type control character")
            }
            for _ in 0..<400 {
                if rejected { throw AutomationProbeError.message("write was rejected") }
                if acknowledged {
                    if try SHA256.hash(data: Data(contentsOf: file)) != before { break }
                }
                try await Task.sleep(for: .milliseconds(50))
            }
            let changed = try SHA256.hash(data: Data(contentsOf: file)) != before
            output["ok_ack"] = acknowledged
            output["saved"] = changed
            guard acknowledged && changed else { throw AutomationProbeError.message("no successful acknowledgement and changed file") }
            output["valid"] = true
        } catch {
            output["error"] = error.localizedDescription
        }
        host.firstFrameAck = nil
        do {
            let data = try JSONSerialization.data(withJSONObject: output, options: [.prettyPrinted, .sortedKeys])
            try data.write(to: result, options: .atomic)
        } catch { NSLog("First frame result publication failed: %@", error.localizedDescription) }
        NSApp.terminate(nil)
    }
}
#endif
