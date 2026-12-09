import AppKit
import WebKit

final class YouTubeOverlay: BridgeFeature {
    unowned let host: PageHost
    private var players: [String: (videoId: String, page: YouTubeHTTPSPage)] = [:]

    init(host: PageHost) { self.host = host }

    func register(with router: BridgeRouter) {
        router.register("embedFrame") { [weak self] body in
            guard let self, let id = body["embedId"] as? String,
                  body["kind"] as? String == "youtube",
                  let playing = body["playing"] as? Bool else { return nil }
            guard playing, let rect = body["rect"] as? [String: Any] else {
                self.remove(id)
                return nil
            }
            guard let videoId = body["videoId"] as? String, !videoId.isEmpty,
                  videoId.unicodeScalars.allSatisfy({ CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-").contains($0) }),
                  let x = rect["x"] as? Double, let y = rect["y"] as? Double,
                  let width = rect["width"] as? Double, let height = rect["height"] as? Double,
                  x.isFinite, y.isFinite, width.isFinite, height.isFinite,
                  width > 0, height > 0 else { return nil }

            if let current = self.players[id], current.videoId != videoId { self.remove(id) }
            let editor = self.host.session.controller.webView
            let page: YouTubeHTTPSPage
            if let current = self.players[id] {
                page = current.page
            } else {
                page = YouTubeHTTPSPage()
                self.players[id] = (videoId, page)
                editor.addSubview(page.webView)
                page.start(videoId: videoId)
            }
            let originY = editor.isFlipped ? y : editor.bounds.height - y - height
            page.webView.frame = NSRect(x: x, y: originY, width: width, height: height)
            return nil
        }
    }

    func isPlaying(_ embedId: String) -> Bool {
        players[embedId]?.page.isPlaying ?? false
    }

    /// The embeds whose player reports the playing state (for the probe).
    var playingEmbedIds: [String] { players.keys.filter { isPlaying($0) }.sorted() }

    func removeAll() {
        for player in players.values { player.page.stop() }
        players.removeAll()
    }

    private func remove(_ id: String) {
        players.removeValue(forKey: id)?.page.stop()
    }
}
