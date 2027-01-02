import Foundation

/// A workspace this iPhone knows: a folder of Documents, or a folder chosen elsewhere that a bookmark reaches.
struct WorkspaceEntry: Codable, Identifiable, Equatable {
    let id: String
    /// The workspace's own name, else its folder's, as last seen.
    var name: String
    /// The folder inside Documents. A container moves between installations, so the path is kept relative.
    var folder: String?
    /// A security-scoped bookmark of a folder outside the app.
    var bookmark: Data?
    var lastOpened: Date
}

/// The workspaces of this iPhone and which one is open. The first is `Documents/Vault`, the one place Basa kept its
/// pages before there could be more.
struct WorkspaceRegistry: Codable, Equatable {
    static let defaultID = "default"
    static let defaultFolder = "Vault"

    private(set) var entries: [WorkspaceEntry]
    private(set) var current: String

    init() {
        entries = [WorkspaceEntry(id: Self.defaultID, name: "", folder: Self.defaultFolder, bookmark: nil, lastOpened: .distantPast)]
        current = Self.defaultID
    }

    var currentEntry: WorkspaceEntry { entries.first { $0.id == current } ?? entries[0] }

    /// Most recently opened first.
    var recent: [WorkspaceEntry] { entries.sorted { $0.lastOpened > $1.lastOpened } }

    mutating func open(_ id: String, at date: Date = .now) {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[index].lastOpened = date
        current = id
    }

    mutating func rename(_ id: String, to name: String) {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[index].name = name
    }

    mutating func updateBookmark(_ id: String, _ bookmark: Data) {
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[index].bookmark = bookmark
    }

    /// Forgets a workspace. Its files stay; the open one and the default stay listed.
    mutating func forget(_ id: String) {
        guard id != current, id != Self.defaultID else { return }
        entries.removeAll { $0.id == id }
    }

    mutating func add(_ entry: WorkspaceEntry) {
        entries.append(entry)
    }

    /// The entry of a folder in Documents, if one is listed.
    func entry(folder: String) -> WorkspaceEntry? { entries.first { $0.folder == folder } }

    /// A folder name for a new workspace that no listed or existing folder has.
    static func folderName(for name: String, taken: (String) -> Bool) -> String? {
        var base = name.trimmingCharacters(in: .whitespacesAndNewlines)
        base.unicodeScalars.removeAll { "/\\:".unicodeScalars.contains($0) || $0.properties.generalCategory == .control }
        base = String(base.drop { $0 == "." }.prefix(80)).trimmingCharacters(in: .whitespaces)
        guard !base.isEmpty else { return nil }
        var candidate = "Workspaces/\(base)"
        var number = 2
        while taken(candidate) {
            candidate = "Workspaces/\(base) \(number)"
            number += 1
        }
        return candidate
    }
}

/// Keeps the registry on disk and reaches the folders it lists.
struct WorkspaceLibrary {
    let file: URL
    let documents: URL

    static let standard = WorkspaceLibrary(
        file: URL.applicationSupportDirectory.appending(path: "Basa/workspaces.json"),
        documents: URL.documentsDirectory
    )

    /// A missing or unreadable list is the default workspace alone; nothing is lost by that, only forgotten.
    func load() -> WorkspaceRegistry {
        guard let data = try? Data(contentsOf: file),
              var registry = try? JSONDecoder().decode(WorkspaceRegistry.self, from: data) else { return WorkspaceRegistry() }
        if !registry.entries.contains(where: { $0.id == WorkspaceRegistry.defaultID }) {
            registry.add(WorkspaceRegistry().entries[0])
        }
        return registry
    }

    func save(_ registry: WorkspaceRegistry) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONEncoder().encode(registry).write(to: file, options: .atomic)
    }

    /// A new, empty workspace in Documents.
    func create(named name: String, in registry: inout WorkspaceRegistry) throws -> WorkspaceEntry {
        let known = registry
        guard let folder = WorkspaceRegistry.folderName(for: name, taken: { candidate in
            known.entry(folder: candidate) != nil
                || FileManager.default.fileExists(atPath: documents.appending(path: candidate).path)
        }) else { throw CocoaError(.fileWriteInvalidFileName) }
        try FileManager.default.createDirectory(at: documents.appending(path: folder), withIntermediateDirectories: true)
        let entry = WorkspaceEntry(id: UUID().uuidString, name: String(folder.dropFirst("Workspaces/".count)),
                                   folder: folder, bookmark: nil, lastOpened: .distantPast)
        registry.add(entry)
        return entry
    }

    /// The entry of a folder the person chose, added when it is new.
    func add(_ url: URL, to registry: inout WorkspaceRegistry) throws -> WorkspaceEntry {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let path = url.resolvingSymlinksInPath().standardizedFileURL.path
        let home = documents.resolvingSymlinksInPath().standardizedFileURL.path + "/"
        if path.hasPrefix(home) {
            let folder = String(path.dropFirst(home.count)).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            if let known = registry.entry(folder: folder) { return known }
            let entry = WorkspaceEntry(id: UUID().uuidString, name: url.lastPathComponent, folder: folder, bookmark: nil,
                                       lastOpened: .distantPast)
            registry.add(entry)
            return entry
        }
        if let known = registry.entries.first(where: { entry in
            entry.bookmark != nil && (try? resolve(entry))?.url.resolvingSymlinksInPath().standardizedFileURL.path == path
        }) { return known }
        let entry = WorkspaceEntry(id: UUID().uuidString, name: url.lastPathComponent, folder: nil,
                                   bookmark: try url.bookmarkData(), lastOpened: .distantPast)
        registry.add(entry)
        return entry
    }

    struct Place {
        let url: URL
        /// The bookmark was made again because the old one was stale.
        var renewed: Data?
    }

    func resolve(_ entry: WorkspaceEntry) throws -> Place {
        if let folder = entry.folder {
            return Place(url: documents.appending(path: folder, directoryHint: .isDirectory))
        }
        guard let bookmark = entry.bookmark else { throw CocoaError(.fileNoSuchFile) }
        var stale = false
        let url = try URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &stale)
        var place = Place(url: url)
        if stale {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            place.renewed = try url.bookmarkData()
        }
        return place
    }
}
