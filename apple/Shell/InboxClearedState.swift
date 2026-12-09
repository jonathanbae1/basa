import Foundation

// New in Basa: what the Inbox's "Clear Inbox" removed from the list, kept in the vault's local state
// folder (FORMAT ST-1, ST-2) as `inbox-cleared.json`, so it survives a relaunch and never enters the vault or a page.
//
//   { "cleared": [ { "id": "<pageId>@<newRevision>", "changeMs": 1700000000000, "clearedMs": 1700000100000 } ] }
//
// `id` is `AgentChange.id`; `changeMs` is the change's time, which lets an entry go once its change is older than the
// Inbox's window, because the Inbox no longer lists it; `clearedMs` is when it was cleared. Clearing only hides a change
// from the list: it never reverts or changes a page, and the change stays in the page's version history.

struct InboxClearedState: Sendable {
    static let fileName = "inbox-cleared.json"

    struct Entry: Codable, Hashable, Sendable {
        var id: String
        var changeMs: UInt64
        var clearedMs: UInt64
    }

    private struct Document: Codable {
        var cleared: [Entry]
    }

    /// `nil` for a store without a state folder (the fake store): such a state reads nothing and keeps nothing.
    let file: URL?

    init(directory: URL?) {
        file = directory?.appendingPathComponent(Self.fileName, isDirectory: false)
    }

    /// The entries in the file. A missing file is no entries; a file that cannot be read or is not in this format throws,
    /// so the Inbox can say so rather than list every cleared change again without a word.
    func load() throws -> [Entry] {
        guard let file else { return [] }
        let data: Data
        do {
            data = try Data(contentsOf: file)
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
            return []
        }
        return try JSONDecoder().decode(Document.self, from: data).cleared
    }

    /// Replaces the file's entries, creating the state folder if the core has not yet.
    func save(_ entries: [Entry]) throws {
        guard let file else { return }
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try encoder.encode(Document(cleared: entries)).write(to: file, options: .atomic)
    }
}
