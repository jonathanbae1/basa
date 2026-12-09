import Foundation

final class EditorFiles: BridgeFeature {
    unowned let host: PageHost
    init(host: PageHost) { self.host = host }

    func register(with router: BridgeRouter) {
        router.register("storeFiles") { [weak self] body in
            guard let self, let files = body["files"] as? [[String: Any]] else {
                return ["ok": false, "error": "Invalid files"]
            }
            do {
                var result: [[String: Any]] = []
                for file in files {
                    guard let name = file["name"] as? String, let encoded = file["data"] as? String,
                          let bytes = Data(base64Encoded: encoded) else {
                        return ["ok": false, "error": "Invalid file data"]
                    }
                    let json = try await self.host.store.storeFile(name: name, bytes: bytes)
                    guard let meta = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else {
                        return ["ok": false, "error": "Invalid file metadata"]
                    }
                    result.append(meta)
                }
                return ["ok": true, "value": result]
            } catch {
                return ["ok": false, "error": error.localizedDescription]
            }
        }
        router.register("getFile") { [weak self] body in
            guard let self, let id = body["fileId"] as? String,
                  let root = self.host.store.vaultRoot,
                  let url = BasaSchemeHandler.safeFileURL(root: root, relative: id),
                  let data = try? Data(contentsOf: url),
                  let attributes = try? FileManager.default.attributesOfItem(atPath: url.path) else { return nil }
            let created = (attributes[.creationDate] as? Date)?.timeIntervalSince1970 ?? 0
            return ["meta": ["id": id, "name": url.lastPathComponent,
                             "type": BasaSchemeHandler.mimeType(for: url), "size": data.count,
                             "createdAt": created * 1000], "data": data.base64EncodedString()]
        }
        // Whether the vault holds the file now. A page can reach this device before a file it links (sync adopts them
        // apart), and `basa://files/` and `basa://embed/` do not tell the editor which links are still empty.
        router.register("fileExists") { [weak self] body in
            guard let self, let path = body["path"] as? String, let root = self.host.store.vaultRoot else { return ["ok": false] }
            return ["ok": BasaSchemeHandler.safeFileURL(root: root, relative: path) != nil]
        }
        router.register("fetchImage") { [weak self] body in
            guard let self, let raw = body["url"] as? String, let url = URL(string: raw),
                  ["http", "https"].contains(url.scheme?.lowercased() ?? "") else { return nil }
            do {
                let (data, response) = try await URLSession.shared.data(from: url)
                guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode),
                      let finalScheme = http.url?.scheme?.lowercased(), ["http", "https"].contains(finalScheme),
                      let type = response.mimeType, type.hasPrefix("image/") else { return nil }
                let name = url.lastPathComponent.isEmpty ? "image" : url.lastPathComponent
                _ = try await self.host.store.storeFile(name: name, bytes: data)
                return ["type": type, "data": data.base64EncodedString()]
            } catch { return nil }
        }
    }
}
