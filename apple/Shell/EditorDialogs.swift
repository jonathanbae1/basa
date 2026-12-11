import Foundation

struct EditorDialog {
    enum Kind: String { case confirm, source, math, emoji }
    let kind: Kind
    let title: String
    let value: String
    let body: String
    let confirmLabel: String
    let danger: Bool

    init?(_ payload: [String: Any]) {
        guard let rawKind = payload["kind"] as? String, let kind = Kind(rawValue: rawKind) else { return nil }
        self.kind = kind
        switch kind {
        case .confirm:
            guard let title = payload["title"] as? String, let body = payload["body"] as? String,
                  let label = payload["confirmLabel"] as? String else { return nil }
            self.title = title
            self.body = body
            self.confirmLabel = label
            self.value = ""
        case .source:
            guard let title = payload["title"] as? String, let value = payload["value"] as? String,
                  let language = payload["language"] as? String, ["latex", "markdown"].contains(language) else { return nil }
            self.title = title
            self.value = value
            self.body = ""
            self.confirmLabel = String(localized: "Save")
        case .math:
            guard let value = payload["value"] as? String, payload["block"] is Bool else { return nil }
            self.title = String(localized: "Edit Math")
            self.value = value
            self.body = ""
            self.confirmLabel = String(localized: "Save")
        case .emoji:
            guard let title = payload["title"] as? String else { return nil }
            self.title = title
            self.value = payload["current"] as? String ?? ""
            self.body = ""
            self.confirmLabel = String(localized: "OK")
        }
        self.danger = payload["danger"] as? Bool ?? false
    }
}

// The editor's dialogs are presented by MacDialogs on the Mac; the iPhone has its own presenter.
#if os(macOS)
final class EditorDialogs: BridgeFeature {
    unowned let host: PageHost
    init(host: PageHost) { self.host = host }

    func register(with router: BridgeRouter) {
        router.register("dialog") { [weak self] message in
            guard let self, let payload = message["dialog"] as? [String: Any],
                  let dialog = EditorDialog(payload),
                  let window = self.host.session.controller.webView.window else { return nil }
            return await MacDialogs.present(dialog, in: window)
        }
    }
}
#endif
