import Foundation

struct Starter: Identifiable {
    private struct Manifest: Decodable {
        let category: String
        let summary: String
        let order: Int
    }

    let folder: URL
    private let manifest: Manifest
    var id: String { folder.lastPathComponent }
    var category: String { manifest.category }
    var summary: String { manifest.summary }

    static func catalog() throws -> [Starter] {
        guard let root = Bundle.main.url(forResource: "Starters", withExtension: nil) else {
            throw CocoaError(.fileNoSuchFile)
        }
        let folders = try FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: [.isDirectoryKey], options: .skipsHiddenFiles)
        let decoder = JSONDecoder()
        return try folders.filter { try $0.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true }.map { folder in
            let manifest = try decoder.decode(Manifest.self, from: Data(contentsOf: folder.appendingPathComponent("starter.json")))
            return Starter(folder: folder, manifest: manifest)
        }.sorted { $0.manifest.order < $1.manifest.order }
    }

    private func files(in directory: URL, prefix: String = "") throws -> [[String: String]] {
        var result = [[String: String]]()
        let contents = try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: [.isDirectoryKey], options: .skipsHiddenFiles)
        for url in contents {
            let path = prefix + url.lastPathComponent
            if try url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true {
                result += try files(in: url, prefix: path + "/")
            } else if url.pathExtension == "md" {
                result.append(["path": path, "text": try String(contentsOf: url, encoding: .utf8)])
            }
        }
        return result
    }

    /// What `page.applyTemplate` takes to fill an empty page with this starter.
    func fields() throws -> [String: Any] { ["folderFiles": try files(in: folder)] }

    func create(in vault: VaultHandle, parentID: String? = nil) throws -> String {
        let id = newPageID()
        let now = Date.now
        try vault.apply([[
            "type": "page.createFromFolder", "id": id, "parentId": parentID as Any, "files": try files(in: folder),
            "now": Int64(now.timeIntervalSince1970 * 1000), "tzOffsetMinutes": TimeZone.current.secondsFromGMT(for: now) / 60,
        ]])
        return id
    }

    /// Materialize the same command as Create, including links, dates, filters and row templates.
    /// Only the resulting read-only bridge messages survive this temporary vault.
    func preview() throws -> StarterSnapshot {
        let manager = FileManager.default
        let scratch = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let vaultRoot = scratch.appendingPathComponent("pages", isDirectory: true)
        try manager.createDirectory(at: vaultRoot, withIntermediateDirectories: true)
        let result = Result { () throws -> StarterSnapshot in
            let vault = try VaultHandle.openIn(path: vaultRoot.path, stateRoot: scratch.appendingPathComponent("state").path)
            let root = try create(in: vault)
            let pages = vault.pageTree().filter { $0.hasFile && $0.kind != .templates }
            var messages = [String: String]()
            for page in pages { messages[page.id] = try vault.openPage(pageId: page.id).load() }
            return StarterSnapshot(root: root, pages: pages, mirror: vault.mirrorJson(), messages: messages)
        }
        try manager.removeItem(at: scratch)
        return try result.get()
    }
}

struct StarterSnapshot {
    let root: String
    let pages: [FfiPageNode]
    let mirror: String
    let messages: [String: String]
}

struct PersonalTemplate: Identifiable {
    let page: FfiPageNode
    let databaseID: String?
    var id: String { page.id }

    static func list(in vault: VaultHandle) throws -> [PersonalTemplate] {
        let pages = vault.pageTree()
        guard let root = pages.first(where: { $0.parentId == nil && $0.kind == .templates }) else { return [] }
        let templates = pages.filter { $0.parentId == root.id && $0.hasFile }
        guard !templates.isEmpty else { return [] }
        struct Record: Decodable {
            struct Extra: Decodable { let templateFor: String? }
            let id: String
            let extra: Extra?
        }
        let records = try JSONDecoder().decode([Record].self, from: Data(vault.mirrorJson().utf8))
        let targets = Dictionary(uniqueKeysWithValues: records.compactMap { record in
            record.extra?.templateFor.map { (record.id, $0) }
        })
        return templates.map { PersonalTemplate(page: $0, databaseID: targets[$0.id]) }
    }
}
