import Foundation

// New in Basa: the editor's "Start with a template" on a page New page just made (spec/BRIDGE.md,
// `loadPage.fresh`). A template of the vault is a `page.applyTemplate` command the editor sends itself; the two choices that
// need the app come here: `applyStarter`, a starter of the app (its folder is in the bundle, which the editor cannot read),
// and `browseTemplates`, the template picker over the page. The shell sets `hooks` when a vault opens.

@MainActor
final class TemplateStripFeature: BridgeFeature {
    /// What the shell does for the strip.
    struct Hooks {
        /// Fills the page from the starter named like its folder; the refusal's text, or `nil` when it was done.
        var applyStarter: (_ pageID: PageID, _ starter: String) async -> String?
        /// Opens the template picker for the page.
        var browse: (_ pageID: PageID) -> Void
    }

    static var hooks: Hooks?

    unowned let host: PageHost
    init(host: PageHost) { self.host = host }

    func register(with router: BridgeRouter) {
        router.register("applyStarter") { body in
            guard let pageID = body["pageId"] as? String, let starter = body["starter"] as? String else {
                throw VaultStoreError.invalidArgument(name: "applyStarter", message: "An applyStarter request names a page and a starter.")
            }
            if let message = await Self.hooks?.applyStarter(pageID, starter) { return ["ok": false, "error": message] }
            return ["ok": true]
        }
        router.register("browseTemplates") { body in
            guard let pageID = body["pageId"] as? String else {
                throw VaultStoreError.invalidArgument(name: "browseTemplates", message: "A browseTemplates request names a page.")
            }
            Self.hooks?.browse(pageID)
            return nil
        }
    }
}
