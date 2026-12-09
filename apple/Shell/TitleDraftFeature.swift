import Foundation

// New in Basa: the editor's `titleDraft` message (spec/BRIDGE.md). The editor sends it on every change of
// a page's title field, with the page id and the text as it stands. The host hands it to `PageHost.onTitleDraft`, which
// shows the draft in the sidebar and the window title; the rename itself is the `page.rename` command that the editor
// sends on Return, on blur and when the title unmounts, and it is not sent here.

final class TitleDraftFeature: BridgeFeature {
    unowned let host: PageHost
    init(host: PageHost) { self.host = host }

    func register(with router: BridgeRouter) {
        router.register("titleDraft") { [weak self] body in
            guard let pageID = body["pageId"] as? String, let title = body["title"] as? String else { return nil }
            self?.host.onTitleDraft?(pageID, title)
            return nil
        }
    }
}
