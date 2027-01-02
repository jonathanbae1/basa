import Foundation

extension VaultHandle {
    /// Native actions use the same batch and revision rules as editor commands.
    @discardableResult
    func apply(_ commands: [[String: Any]], bases: [String: String] = [:]) throws -> [String: Any] {
        let batch: [String: Any] = [
            "type": "execute", "commandId": UUID().uuidString, "commands": commands, "bases": bases,
        ]
        let request = try JSONSerialization.data(withJSONObject: batch)
        let reply = execute(requestJson: String(decoding: request, as: UTF8.self))
        guard let result = try JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any],
              let success = result["ok"] as? Bool else {
            throw VaultError.Internal(message: String(localized: "Unexpected response from the workspace."))
        }
        guard success else {
            throw VaultError.WriteRefused(message: result["error"] as? String ?? String(localized: "The workspace refused the change."))
        }
        return result
    }

    /// A command with its time, as every command that changes a page takes it.
    static func command(_ type: String, _ fields: [String: Any] = [:]) -> [String: Any] {
        var command = fields
        command["type"] = type
        command["now"] = Int64(Date.now.timeIntervalSince1970 * 1_000)
        return command
    }

    func createDatabase(parentID: String?) throws -> String {
        let id = newPageID()
        try apply([Self.command("page.create", [
            "id": id, "parentId": parentID as Any, "title": String(localized: "Untitled database"), "kind": "database",
            "database": ["properties": [[String: Any]](),
                         "views": [["id": newPageID(), "name": String(localized: "Table"), "type": "table"]]],
        ])])
        return id
    }

    func createFolder(title: String, parentID: String?) throws -> String {
        let id = newPageID()
        try apply([
            Self.command("page.create", ["id": id, "parentId": parentID as Any, "title": title]),
            Self.command("page.setFolder", ["id": id, "folder": true]),
        ])
        return id
    }

    func createBlankPage(parentID: String?) throws -> String {
        let id = newPageID()
        try apply([[
            "type": "page.create", "id": id, "parentId": parentID as Any,
            "now": Int64(Date.now.timeIntervalSince1970 * 1_000),
        ]])
        return id
    }
}

/// Take the generation first: a write during either read must still cause another refresh.
struct VaultSnapshot {
    let generation: UInt64
    let pages: [FfiPageNode]
    let favorites: [String]

    init(_ vault: VaultHandle) {
        generation = vault.indexGeneration()
        pages = vault.pageTree()
        favorites = vault.favorites().map(\.id)
    }
}

final class VaultEvents: VaultSubscriber {
    let receive: @MainActor @Sendable (FfiChangeEvent) -> Void

    init(_ receive: @escaping @MainActor @Sendable (FfiChangeEvent) -> Void) {
        self.receive = receive
    }

    func onEvent(event: FfiChangeEvent) {
        Task { @MainActor in receive(event) }
    }
}
