import CryptoKit
import Foundation

// What the apps store about a folder in `Basa Workspace/`: how its overview is laid out and what is connected to it.
// One layout file per folder and one file per connection, so that offline changes on two devices don't overwrite each
// other. The formats are the desktop app's; unknown entries of a newer version stay.

/// One folder's overview: a list of section ids in display order, `-` before a hidden one, and `<id>_<option>` for an
/// option. A folder nobody has customized has an empty list.
struct FolderLayout: Equatable {
    enum Section: String, CaseIterable, Identifiable {
        case pages, tasks, connections
        var id: String { rawValue }
    }

    struct Entry: Equatable {
        let section: Section
        var shown: Bool
    }

    enum Cover: Equatable {
        /// The page's own picture, or the drawn one that follows the folder's id.
        case automatic
        case drawn(FolderCoverArt)
        case hidden
    }

    private(set) var entries = Section.allCases.map { Entry(section: $0, shown: true) }
    var showsIcon = true
    private(set) var cover = Cover.automatic
    /// The cover runs across the top instead of standing beside the title on a wide screen.
    var wide = false
    /// Pages that hold other pages are cards with their own picture.
    var pageCards = false
    private var unknown: [String] = []

    /// The shown sections, in order.
    var sections: [Section] { entries.filter(\.shown).map(\.section) }

    init() {}

    init(_ stored: [String]) {
        var order: [Entry] = []
        for entry in stored {
            let shown = !entry.hasPrefix("-")
            let id = shown ? entry : String(entry.dropFirst())
            if let section = Section(rawValue: id) {
                if !order.contains(where: { $0.section == section }) { order.append(Entry(section: section, shown: shown)) }
                continue
            }
            switch id {
            case "icon": showsIcon = shown
            case "cover_none": cover = .hidden
            case "header_wide": wide = true
            case "pages_cards": pageCards = true
            default:
                if let art = FolderCoverArt.parse(id) { cover = .drawn(art) }
                else { unknown.append(entry) }
            }
        }
        for section in Section.allCases where !order.contains(where: { $0.section == section }) {
            order.append(Entry(section: section, shown: true))
        }
        entries = order
    }

    func stored() -> [String] {
        var list: [String] = []
        if entries != FolderLayout().entries { list += entries.map { $0.shown ? $0.section.id : "-\($0.section.id)" } }
        if !showsIcon { list.append("-icon") }
        switch cover {
        case .automatic: break
        case let .drawn(art): list.append("cover_\(art.encoded)")
        case .hidden: list.append("cover_none")
        }
        if wide { list.append("header_wide") }
        if pageCards { list.append("pages_cards") }
        return list + unknown
    }

    /// Choosing a cover also replaces one that only a newer version can read.
    mutating func setCover(_ cover: Cover) {
        self.cover = cover
        unknown.removeAll { $0.hasPrefix("cover_") }
    }

    mutating func show(_ section: Section, _ shown: Bool) {
        for index in entries.indices where entries[index].section == section { entries[index].shown = shown }
    }

    mutating func move(fromOffsets source: IndexSet, toOffset target: Int) {
        let moved = source.map { entries[$0] }
        let before = source.count { $0 < target }
        for index in source.sorted(by: >) { entries.remove(at: index) }
        entries.insert(contentsOf: moved, at: max(0, min(entries.count, target - before)))
    }

    var isDefault: Bool {
        var known = self
        known.unknown = []
        return known == FolderLayout()
    }

    mutating func reset() {
        let kept = unknown.filter { !$0.hasPrefix("cover_") }
        self = FolderLayout()
        unknown = kept
    }
}

struct FolderConnection: Identifiable, Equatable {
    enum Kind: String, Codable, CaseIterable { case web, repo, directory }

    let id: String
    let kind: Kind
    let name: String
    /// Only a website has one: local paths stay on the computer they belong to.
    let url: String?
    /// A link with `?` or `#` may carry a secret, so it stays on this iPhone.
    var local = false

    var link: URL? { url.flatMap(URL.init(string:)) }

    /// A web address made safe to open and store: `http` or `https` only, a host, and no embedded credentials. A bare
    /// `example.com/docs` becomes `https://example.com/docs`.
    static func webAddress(_ input: String) -> (url: String, name: String)? {
        let input = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !input.isEmpty,
              !input.unicodeScalars.contains(where: { $0.properties.isWhitespace || $0.properties.generalCategory == .control })
        else { return nil }
        let url = input.contains("://") ? input : "https://\(input)"
        guard let split = url.range(of: "://") else { return nil }
        let scheme = url[..<split.lowerBound].lowercased()
        guard scheme == "http" || scheme == "https" else { return nil }
        let authority = url[split.upperBound...].prefix { !"/?#".contains($0) }
        guard !authority.contains("@") else { return nil }
        var host = authority
        if let colon = authority.lastIndex(of: ":"), authority[authority.index(after: colon)...].allSatisfy({ $0.isASCII && $0.isNumber }) {
            host = authority[..<colon]
        }
        guard !host.isEmpty, host.allSatisfy({ $0.isLetter || $0.isNumber || "-._".contains($0) }) else { return nil }
        let name = host.hasPrefix("www.") ? host.dropFirst(4) : host
        return (url, String(name))
    }

    /// A new or edited connection from what the person typed: an address for a website, a name for a repository or a
    /// folder.
    static func make(id: String, kind: Kind, input: String) throws -> FolderConnection {
        if kind == .web {
            guard let address = webAddress(input) else {
                throw FolderRecordError(String(localized: "Enter an http or https address, such as https://example.com."))
            }
            return FolderConnection(id: id, kind: kind, name: address.name, url: address.url,
                                    local: address.url.contains("?") || address.url.contains("#"))
        }
        let name = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard validText(name), !name.contains("/"), !name.contains("\\") else {
            throw FolderRecordError(String(localized: "Enter a name without slashes."))
        }
        return FolderConnection(id: id, kind: kind, name: name, url: nil)
    }

    static func validText(_ text: String) -> Bool {
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !text.unicodeScalars.contains { $0.properties.generalCategory == .control }
    }
}

struct FolderRecordError: LocalizedError, Equatable {
    let errorDescription: String?
    init(_ description: String) { errorDescription = description }
}

/// Reads and writes the record files. All of it touches files: call it off the main thread.
enum FolderRecords {
    static let directory = "Basa Workspace"

    private struct LayoutRecord: Codable {
        let version: Int
        let folder: String
        let sections: [String]
    }

    private struct ConnectionRecord: Codable, Equatable {
        let version: Int
        let folder: String
        let id: String
        let kind: FolderConnection.Kind
        let name: String
        let url: String?
    }

    private static func key(_ bytes: Data) -> String {
        SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
    }

    static func layoutFile(folderID: String) -> String { "folder-\(key(Data(folderID.utf8))).json" }

    static func connectionFile(folderID: String, id: String) -> String {
        var bytes = Data(folderID.utf8)
        bytes.append(0)
        bytes.append(contentsOf: id.utf8)
        return "connection-\(key(bytes)).json"
    }

    private static func url(_ root: URL, _ name: String) -> URL {
        root.appending(path: directory, directoryHint: .isDirectory).appending(path: name)
    }

    private static func validID(_ id: String) -> Bool {
        (1...64).contains(id.utf8.count) && id.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "_" || $0 == "-") }
    }

    static func validSections(_ sections: [String]) -> Bool {
        var seen: Set<Substring> = []
        return sections.count <= 32 && sections.allSatisfy { section in
            let id = section.hasPrefix("-") ? section.dropFirst() : Substring(section)
            return !id.isEmpty && id.utf8.count <= 64 && id.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "_") }
                && seen.insert(id).inserted
        }
    }

    private static func read<Record: Decodable>(_ type: Record.Type, at file: URL) throws -> Record? {
        guard FileManager.default.fileExists(atPath: file.path) else { return nil }
        return try JSONDecoder().decode(type, from: Data(contentsOf: file))
    }

    private static func write(_ record: some Encodable, to file: URL) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        var data = try encoder.encode(record)
        data.append(10)
        try data.write(to: file, options: .atomic)
    }

    /// The stored list of a folder's overview; throws when the file is there and cannot be used.
    static func layout(root: URL, folderID: String) throws -> [String] {
        let name = layoutFile(folderID: folderID)
        guard let record = try read(LayoutRecord.self, at: url(root, name)) else { return [] }
        guard record.version == 1, record.folder == folderID, validSections(record.sections) else {
            throw FolderRecordError(String(localized: "This folder’s layout can’t be read."))
        }
        return record.sections
    }

    /// Replaces `before` with `sections`; refused when another device changed the file meanwhile.
    static func saveLayout(root: URL, folderID: String, before: [String], sections: [String]) throws {
        guard validID(folderID), validSections(sections) else {
            throw FolderRecordError(String(localized: "This folder’s layout can’t be saved."))
        }
        guard (try? layout(root: root, folderID: folderID)) == before else {
            throw FolderRecordError(String(localized: "This folder’s layout changed on another device. Review it and try again."))
        }
        try write(LayoutRecord(version: 1, folder: folderID, sections: sections),
                  to: url(root, layoutFile(folderID: folderID)))
    }

    /// The synced connections of a folder, by name. Conflict copies and renamed records are not settings.
    static func connections(root: URL, folderID: String) -> [FolderConnection] {
        let folder = root.appending(path: directory, directoryHint: .isDirectory)
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        return names.compactMap { name -> FolderConnection? in
            guard name.hasPrefix("connection-"), name.hasSuffix(".json"),
                  let record = try? read(ConnectionRecord.self, at: folder.appending(path: name)),
                  record.version == 1, record.folder == folderID, validID(record.id),
                  name == connectionFile(folderID: folderID, id: record.id), FolderConnection.validText(record.name)
            else { return nil }
            guard record.kind == .web else {
                return FolderConnection(id: record.id, kind: record.kind, name: record.name, url: nil)
            }
            guard let url = record.url, FolderConnection.webAddress(url) != nil else { return nil }
            return FolderConnection(id: record.id, kind: record.kind, name: record.name, url: url)
        }
        .sorted { ($0.name, $0.id) < ($1.name, $1.id) }
    }

    private static func record(_ connection: FolderConnection, folderID: String) -> ConnectionRecord {
        ConnectionRecord(version: 1, folder: folderID, id: connection.id, kind: connection.kind, name: connection.name,
                         url: connection.url)
    }

    private static func checkCurrent(_ connection: FolderConnection, folderID: String, file: URL) throws {
        guard try read(ConnectionRecord.self, at: file) == record(connection, folderID: folderID) else {
            throw FolderRecordError(String(localized: "This connection changed on another device. Reopen the folder."))
        }
    }

    /// Writes a new connection, or `connection` over `old` of the same id.
    static func save(root: URL, folderID: String, connection: FolderConnection, replacing old: FolderConnection? = nil) throws {
        guard validID(folderID), validID(connection.id), !connection.local else {
            throw FolderRecordError(String(localized: "This connection can’t be saved."))
        }
        let file = url(root, connectionFile(folderID: folderID, id: connection.id))
        if let old, !old.local {
            try checkCurrent(old, folderID: folderID, file: file)
        } else if FileManager.default.fileExists(atPath: file.path) {
            throw FolderRecordError(String(localized: "This connection already exists."))
        }
        try write(record(connection, folderID: folderID), to: file)
    }

    static func remove(root: URL, folderID: String, connection: FolderConnection) throws {
        let file = url(root, connectionFile(folderID: folderID, id: connection.id))
        try checkCurrent(connection, folderID: folderID, file: file)
        try FileManager.default.removeItem(at: file)
    }
}

/// The links of folders that stay on this iPhone (`FolderConnection.local`).
struct LocalConnections {
    let key: String
    let defaults: UserDefaults

    init(vaultKey: String, defaults: UserDefaults = .standard) {
        key = "folderConnections.\(vaultKey)"
        self.defaults = defaults
    }

    private struct Stored: Codable {
        let id: String
        let name: String
        let url: String
    }

    private func all() -> [String: [Stored]] {
        defaults.data(forKey: key).flatMap { try? JSONDecoder().decode([String: [Stored]].self, from: $0) } ?? [:]
    }

    func list(folderID: String) -> [FolderConnection] {
        (all()[folderID] ?? []).map { FolderConnection(id: $0.id, kind: .web, name: $0.name, url: $0.url, local: true) }
    }

    func save(_ connection: FolderConnection, folderID: String) {
        guard let url = connection.url else { return }
        var map = all()
        var list = (map[folderID] ?? []).filter { $0.id != connection.id }
        list.append(Stored(id: connection.id, name: connection.name, url: url))
        map[folderID] = list
        defaults.set(try? JSONEncoder().encode(map), forKey: key)
    }

    func remove(id: String, folderID: String) {
        var map = all()
        map[folderID]?.removeAll { $0.id == id }
        if map[folderID]?.isEmpty == true { map[folderID] = nil }
        defaults.set(try? JSONEncoder().encode(map), forKey: key)
    }
}

/// What the overview of a folder reads from its records.
struct FolderMetadata: Equatable {
    private(set) var layout = FolderLayout()
    /// The list the layout was read from, which a save replaces.
    private(set) var stored: [String] = []
    /// Why the layout cannot be read. It is not saved over then.
    private(set) var failure: String?
    private(set) var connections: [FolderConnection] = []
    /// The chosen drawings of the pages directly inside, by page id.
    private(set) var childCovers: [String: FolderCoverArt] = [:]

    var sections: [FolderLayout.Section] { layout.sections }
    var showsIcon: Bool { layout.showsIcon }
    var cover: FolderLayout.Cover { layout.cover }
    var pageCards: Bool { layout.pageCards }

    static func load(root: URL, folderID: String, children: [String]) -> FolderMetadata {
        var metadata = FolderMetadata()
        do {
            metadata.stored = try FolderRecords.layout(root: root, folderID: folderID)
            metadata.layout = FolderLayout(metadata.stored)
        } catch { metadata.failure = error.localizedDescription }
        for child in children {
            if let stored = try? FolderRecords.layout(root: root, folderID: child),
               case let .drawn(art) = FolderLayout(stored).cover {
                metadata.childCovers[child] = art
            }
        }
        metadata.connections = FolderRecords.connections(root: root, folderID: folderID)
        return metadata
    }

    mutating func add(local: [FolderConnection]) {
        connections = (connections + local).sorted { ($0.name, $0.id) < ($1.name, $1.id) }
    }
}
