import Foundation
import WebKit

struct BridgeRejection: Codable {
    var reason: String
    var isMainFrame: Bool
    var origin: String
    var body: String
}

/// `window.webkit.messageHandlers.basa`. Rejects every message that does not come from the main
/// frame of `basa://editor`, so an embed or any other frame cannot reach the host.
@MainActor
final class BridgeHandler: NSObject, WKScriptMessageHandlerWithReply {
    /// Receives accepted messages (`body` is a JSON object with a string `type`, `receivedNs` the host
    /// monotonic clock when WebKit handed the message over); the result is the reply.
    var onMessage: (([String: Any], _ receivedNs: UInt64) async throws -> Any?)?
    /// Called for each rejected message.
    var onRejected: ((BridgeRejection) -> Void)?

    nonisolated static func isTrusted(isMainFrame: Bool, scheme: String, host: String) -> Bool {
        isMainFrame && scheme == Hosting.scheme && host == Hosting.editorHost
    }

    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage,
        replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void
    ) {
        let receivedNs = HostInfo.nowNs()
        let frame = message.frameInfo
        let origin = frame.securityOrigin
        let originText = "\(origin.protocol)://\(origin.host)"
        guard Self.isTrusted(isMainFrame: frame.isMainFrame, scheme: origin.protocol, host: origin.host) else {
            onRejected?(BridgeRejection(
                reason: frame.isMainFrame ? "wrong origin" : "not main frame",
                isMainFrame: frame.isMainFrame, origin: originText, body: String(describing: message.body)
            ))
            replyHandler(nil, "rejected: bridge accepts only the main frame of basa://editor")
            return
        }
        guard let body = message.body as? [String: Any], body["type"] is String else {
            onRejected?(BridgeRejection(reason: "malformed", isMainFrame: true, origin: originText, body: String(describing: message.body)))
            replyHandler(nil, "rejected: message must be an object with a string type")
            return
        }
        guard let onMessage else {
            replyHandler(nil, nil)
            return
        }
        // The reply handler is @Sendable; box the non-Sendable result for the hop back.
        Task { @MainActor in
            do {
                let result = try await onMessage(body, receivedNs)
                replyHandler(result, nil)
            } catch {
                replyHandler(nil, String(describing: error))
            }
        }
    }
}
