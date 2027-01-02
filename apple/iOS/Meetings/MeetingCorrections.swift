import Foundation

/// Edits use the same top-level block protocol as the page editor. Keep the original details
/// tree for undo, not a Markdown reconstruction of the meeting or a copy of its note items.
struct MeetingCorrection: Sendable {
    enum Change: Sendable {
        case rename(String, all: Bool)
        case split(after: Int)
        case mergeNext
    }

    let index: Int
    let change: Change

    struct Undo: Sendable {
        let revision: String
        fileprivate let blocks: [Int: String]
    }

    private static let changed = EditorError(String(localized: "The meeting changed. Review the latest transcript before editing again."))
    private static let unsupported = EditorError(String(localized: "This turn has formatting that can’t be changed here. Open the page to edit it."))

    func save(in vault: VaultHandle, pageID: String, revision: String) throws -> Undo {
        try Self.write(in: vault, pageID: pageID, revision: revision) { doc, blocks in
            guard let content = try MeetingContent(docJSON: editorJSON(doc)), content.turns.indices.contains(index) else {
                throw Self.changed
            }
            return try edited(blocks, content: content)
        }
    }

    static func undo(_ undo: Undo, in vault: VaultHandle, pageID: String) throws {
        _ = try write(in: vault, pageID: pageID, revision: undo.revision) { _, _ in
            try undo.blocks.mapValues(editorObject)
        }
    }

    private static func write(in vault: VaultHandle, pageID: String, revision: String,
                              edit: (EditorMessage, [EditorMessage]) throws -> [Int: EditorMessage]) throws -> Undo {
        let session = try vault.openPage(pageId: pageID)
        let page = try editorObject(session.load())
        guard page["revision"] as? String == revision, page["pageId"] as? String == pageID,
              let generation = page["generation"] as? Int, let doc = page["doc"] as? EditorMessage,
              let blocks = doc["content"] as? [EditorMessage] else { throw changed }
        guard page["readOnly"] as? Bool == false else { throw EditorError(String(localized: "This page is read-only.")) }
        let updates = try edit(doc, blocks)
        var originals = [Int: String]()
        var replacements = [EditorMessage]()
        for (offset, node) in updates {
            guard blocks.indices.contains(offset) else { throw changed }
            originals[offset] = try editorJSON(blocks[offset])
            replacements.append(["id": "b\(generation)-\(offset)", "node": node])
        }
        let request = UUID().uuidString
        let message = try editorJSON(["type": "write", "pageId": pageID, "requestId": request,
                                      "baseRevision": revision, "blocks": replacements])
        guard session.externalChange() == nil else { throw Self.changed }
        guard let reply = session.write(writeJson: message).first else { throw changed }
        let ack = try editorObject(reply)
        guard ack["type"] as? String == "ack", ack["requestId"] as? String == request,
              ack["outcome"] as? String == "applied", let saved = ack["revision"] as? String else {
            if ack["outcome"] as? String == "merged" {
                throw EditorError(String(localized: "Your edit was merged with another change. Review the latest transcript. Undo is unavailable."))
            }
            if ack["outcome"] as? String == "conflict" { throw changed }
            throw EditorError(ack["error"] as? String ?? String(localized: "The workspace didn’t accept the transcript edit."))
        }
        return Undo(revision: saved, blocks: originals)
    }

    func edited(_ blocks: [EditorMessage], content: MeetingContent) throws -> [Int: EditorMessage] {
        let selected = content.transcript[index]
        let indices: [Int]
        if case .rename(_, all: true) = change {
            indices = content.transcript.indices.filter { content.transcript[$0].speaker == selected.speaker }
        } else { indices = [index] }
        var result = [Int: EditorMessage]()
        for (block, matches) in Dictionary(grouping: indices, by: { content.turns[$0].block }) {
            var details = blocks[block]
            guard var children = details["content"] as? [EditorMessage] else { throw Self.changed }
            for (body, rows) in Dictionary(grouping: matches, by: { content.turns[$0].body }) {
                guard var paragraphs = children[body]["content"] as? [EditorMessage] else { throw Self.changed }
                for row in rows {
                    let offset = content.turns[row].paragraph
                    guard var nodes = paragraphs[offset]["content"] as? [EditorMessage] else { throw Self.changed }
                    switch change {
                    case let .rename(value, _):
                        let name = value.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !name.contains(where: \.isNewline) else {
                            throw EditorError(String(localized: "Use one line for the speaker name."))
                        }
                        nodes[0]["text"] = content.transcript[row].clock + (name.isEmpty ? "" : " " + name)
                    case let .split(after):
                        let (left, right) = try Self.split(nodes, line: selected, after: after)
                        nodes = left
                        paragraphs.insert(["type": "paragraph", "content": right], at: offset + 1)
                    case .mergeNext:
                        guard content.canMerge(row), var next = paragraphs[offset + 1]["content"] as? [EditorMessage] else {
                            throw Self.changed
                        }
                        next[0]["text"] = content.transcript[row + 1].clock
                        nodes.append(["type": "text", "text": " "])
                        nodes.append(contentsOf: next)
                        paragraphs.remove(at: offset + 1)
                    }
                    paragraphs[offset]["content"] = nodes
                }
                children[body]["content"] = paragraphs
            }
            details["content"] = children
            result[block] = details
        }
        return result
    }

    /// The picker counts graphemes, not bytes. Slice the actual text nodes so marks on both
    /// sides survive. Never duplicate a block ID or assign a new clock to the second half.
    private static func split(_ nodes: [EditorMessage], line: MeetingContent.Line, after: Int) throws
        -> ([EditorMessage], [EditorMessage]) {
        guard after > 0, after < line.text.count,
              nodes.dropFirst().allSatisfy({ $0["type"] as? String == "text" }) else { throw unsupported }
        let text = nodes.dropFirst().compactMap { $0["text"] as? String }.joined()
        guard let range = text.range(of: line.text, options: .literal) else { throw unsupported }
        let cut = text.index(range.lowerBound, offsetBy: after)
        var remaining = text[..<cut].utf8.count
        var left = [nodes[0]], right = [nodes[0]]
        for var node in nodes.dropFirst() {
            guard let part = node["text"] as? String else { throw unsupported }
            if remaining >= part.utf8.count {
                left.append(node)
                remaining -= part.utf8.count
            } else if remaining == 0 {
                right.append(node)
            } else {
                let boundary = part.utf8.index(part.startIndex, offsetBy: remaining)
                guard let mid = String.Index(boundary, within: part) else { throw unsupported }
                node["text"] = String(part[..<mid])
                left.append(node)
                node["text"] = String(part[mid...])
                right.append(node)
                remaining = 0
            }
        }
        if text[cut].isWhitespace == false { right.insert(["type": "text", "text": " "], at: 1) }
        return (left, right)
    }
}
