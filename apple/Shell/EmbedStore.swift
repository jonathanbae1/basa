import Foundation

final class EmbedStore: BridgeFeature, @unchecked Sendable {
    private let lock = NSLock()
    nonisolated(unsafe) private var content: [String: Data] = [:]
    nonisolated(unsafe) private var folders: [String: String] = [:]

    init() {}
    convenience init(host: PageHost) { self.init() }

    func register(with router: BridgeRouter) {
        router.register("embedContent") { [weak self] body in
            guard let self, let id = body["embedId"] as? String,
                  BasaSchemeHandler.isValidEmbedID(id), let html = body["html"] as? String else {
                return ["ok": false]
            }
            self.set(html: html, for: id)
            return ["ok": true]
        }
        // An `.html` file of the vault is shown from `basa://embed/<id>/<name>`: the id stands for the file's
        // folder, so that its relative files load from there and from nowhere else. The folder is checked against
        // the vault when a file is requested (`BasaSchemeHandler.safeFolderURL`), where the vault root is known.
        router.register("embedFolder") { [weak self] body in
            guard let self, let id = body["embedId"] as? String, BasaSchemeHandler.isValidEmbedID(id),
                  let folder = body["folder"] as? String else {
                return ["ok": false]
            }
            self.set(folder: folder, for: id)
            return ["ok": true]
        }
    }

    private func set(html: String, for id: String) {
        lock.lock()
        defer { lock.unlock() }
        content[id] = Data(html.utf8)
    }

    private func set(folder: String, for id: String) {
        lock.lock()
        defer { lock.unlock() }
        folders[id] = folder
    }

    /// What `SchemeSources.embed` asks for: the HTML of the embed `<key>`, or for `folder:<id>` the vault-relative
    /// folder registered for an `.html` file's embed.
    nonisolated func html(for key: String) -> Data? {
        lock.lock()
        defer { lock.unlock() }
        if key.hasPrefix("folder:") { return folders[String(key.dropFirst("folder:".count))].map { Data($0.utf8) } }
        return content[key]
    }
}
