import Foundation

struct MirrorPage {
    var id: String
    var path: String
    var title: String
    var icon: String?
    var parent: String?
}

/// Host -> JS messages of bridge v1 (spec/BRIDGE.md), delivered as `window.basa.receive(msg)`.
/// A revision is the SHA-256 hex string of the page file's bytes; a document is the decoded JSON block tree
/// `{"type":"doc","content":[...]}`, never Markdown and never a JSON-encoded string.
enum HostMessage {
    /// `generation` is required (CP-1): the editor rejects a `loadPage` without it and never mounts the page.
    case loadPage(pageId: String, revision: String, doc: [String: Any], readOnly: Bool, readOnlyReason: String?, generation: Int, conflictCopies: [String]? = nil)
    /// Mirror entries as JSON objects (mirror v2, spec/BRIDGE.md); build them with `mirror(_:)` or `mirror(json:)`.
    case mirror(pages: [Any])
    case ack(requestId: String, ok: Bool, revision: String?, error: String?, outcome: AckOutcome, code: String? = nil, conflict: Conflict? = nil)
    case patch(pageId: String, fromRevision: String, toRevision: String, ops: [PatchOp], docAttrs: [String: Any]? = nil)
    case flush(pageId: String)
    case commandResult(commandId: String, ok: Bool, failedIndex: Int? = nil, error: String? = nil, revisions: [String: String]? = nil)
    case pageHtmlChanged(pageIds: [String])
    /// Files other than pages arrived or changed (a sync cycle adopted them): an attachment shown as not synced yet
    /// looks its file up again when its path is named here.
    case filesChanged(paths: [String])
    case debugHold(commits: Bool)
    case debugExecute(commands: [[String: Any]])
    case getMetrics
    case resetMetrics
    case debugState
    /// Switches the editor's debug surface on; sent only when the app runs with `-m4-control`.
    case debugEnable
    /// A bridge message the core composed (`load`, `external_change`, `write`, `keep_mine` return them as JSON),
    /// passed on as it is.
    case raw([String: Any])

    /// JSON-compatible dictionary of the message.
    var json: [String: Any] {
        switch self {
        case let .loadPage(pageId, revision, doc, readOnly, readOnlyReason, generation, conflictCopies):
            var message: [String: Any] = [
                "type": "loadPage", "pageId": pageId, "revision": revision, "doc": doc, "readOnly": readOnly,
                "generation": generation,
            ]
            // the editor rejects a null reason, so the key is omitted rather than set to NSNull
            if let readOnlyReason { message["readOnlyReason"] = readOnlyReason }
            if let conflictCopies { message["conflictCopies"] = conflictCopies }
            return message
        case let .mirror(pages):
            return ["type": "mirror", "pages": pages]
        case let .ack(requestId, ok, revision, error, outcome, code, conflict):
            var message: [String: Any] = ["type": "ack", "requestId": requestId, "ok": ok]
            if let revision { message["revision"] = revision }
            if let error { message["error"] = error }
            message["outcome"] = outcome.rawValue
            if let code { message["code"] = code }
            if let conflict { message["conflict"] = ["file": conflict.file as Any? ?? NSNull()] }
            return message
        case let .patch(pageId, fromRevision, toRevision, ops, docAttrs):
            var message: [String: Any] = ["type": "patch", "pageId": pageId, "fromRevision": fromRevision, "toRevision": toRevision, "ops": ops.map(\.json)]
            if let docAttrs { message["docAttrs"] = docAttrs }
            return message
        case let .flush(pageId): return ["type": "flush", "pageId": pageId]
        case let .commandResult(commandId, ok, failedIndex, error, revisions):
            var message: [String: Any] = ["type": "commandResult", "commandId": commandId, "ok": ok]
            if let failedIndex { message["failedIndex"] = failedIndex }
            if let error { message["error"] = error }
            if let revisions { message["revisions"] = revisions }
            return message
        case let .pageHtmlChanged(pageIds): return ["type": "pageHtmlChanged", "pageIds": pageIds]
        case let .filesChanged(paths): return ["type": "filesChanged", "paths": paths]
        case let .debugHold(commits): return ["type": "debugHold", "commits": commits]
        case let .debugExecute(commands): return ["type": "debugExecute", "commands": commands]
        case .getMetrics: return ["type": "getMetrics"]
        case .resetMetrics: return ["type": "resetMetrics"]
        case .debugState: return ["type": "debugState"]
        case .debugEnable: return ["type": "debugEnable"]
        case let .raw(message): return message
        }
    }
}


enum AckOutcome: String { case applied, merged, conflict, rejected }
struct Conflict { let file: String? }
enum PatchOp {
    case replace(id: String, node: [String: Any])
    case insert(id: String, after: String?, node: [String: Any])
    case delete(id: String)
    var json: [String: Any] {
        switch self {
        case let .replace(id, node): return ["op": "replace", "id": id, "node": node]
        case let .insert(id, after, node): return ["op": "insert", "id": id, "after": after as Any? ?? NSNull(), "node": node]
        case let .delete(id): return ["op": "delete", "id": id]
        }
    }
}

extension HostMessage {
    /// A mirror of v1 entries (fixture mode and tests).
    static func mirror(_ pages: [MirrorPage]) -> HostMessage {
        .mirror(pages: pages.map { page -> Any in
            ["id": page.id, "path": page.path, "title": page.title,
             "icon": page.icon ?? NSNull(), "parent": page.parent ?? NSNull()] as [String: Any]
        })
    }

    /// The mirror as the core returns it (`VaultStore.mirrorJSON`, a JSON array), every field kept.
    static func mirror(json: String) throws -> HostMessage {
        guard let pages = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [Any] else {
            throw CocoaError(.coderReadCorrupt)
        }
        return .mirror(pages: pages)
    }
}
