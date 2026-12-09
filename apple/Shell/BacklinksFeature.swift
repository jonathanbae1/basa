import Foundation

final class BacklinksFeature: BridgeFeature {
    unowned let host: PageHost
    init(host: PageHost) { self.host = host }

    func register(with router: BridgeRouter) {
        router.register("backlinks") { [weak self] body in
            guard let self, let pageID = body["pageId"] as? String else {
                throw NSError(domain: "BacklinksFeature", code: 1,
                              userInfo: [NSLocalizedDescriptionKey: "Invalid backlinks request"])
            }
            let backlinks = try await self.host.store.backlinks(of: pageID)
            return ["items": backlinks.map { link in
                ["pageId": link.sourceID, "title": link.title,
                 "icon": link.icon as Any? ?? NSNull(), "contexts": link.contexts] as [String: Any]
            }]
        }
    }
}
