import XCTest
@testable import Basa

final class MeetingCorrectionTests: XCTestCase {
    private let page = "meeting"
    private let speech = "안녕 team"
    private var id: String { MeetingSources.blockID(index: 8, text: speech) }

    private func turn(_ name: String, _ text: String, id: String? = nil, clock: String = "1:05") -> EditorMessage {
        var paragraph: EditorMessage = ["type": "paragraph", "content": [
            ["type": "text", "text": clock + name, "marks": [["type": "bold"]]],
            ["type": "text", "text": " " + text, "marks": [["type": "italic"]]],
        ]]
        if let id { paragraph["attrs"] = ["blockId": id] }
        return paragraph
    }

    private func document(_ turns: [EditorMessage]) throws -> [EditorMessage] {
        let doc = try editorObject("""
        {"type":"doc","content":[{"type":"taskList","content":[{"type":"taskItem","attrs":{"checked":true},
        "content":[{"type":"paragraph","content":[{"type":"text","text":"Keep me "},{"type":"text","text":"1:05",
        "marks":[{"type":"link","attrs":{"href":"basa://page/meeting#%5E\(id)"}}]}]}]}]},
        {"type":"details","attrs":{"open":true},"content":[
        {"type":"detailsSummary","content":[{"type":"text","text":"Transcript"}]},
        {"type":"detailsContent","content":\(try editorJSON(turns))}]}]}
        """)
        return try XCTUnwrap(doc["content"] as? [EditorMessage])
    }

    private func read(_ blocks: [EditorMessage]) throws -> MeetingContent {
        try XCTUnwrap(MeetingContent(docJSON: editorJSON(["type": "doc", "content": blocks])))
    }

    private func applying(_ change: MeetingCorrection.Change, to blocks: [EditorMessage], at index: Int = 0) throws -> [EditorMessage] {
        let patch = try MeetingCorrection(index: index, change: change).edited(blocks, content: read(blocks))
        XCTAssertEqual(Array(patch.keys), [1])
        var result = blocks
        result[1] = try XCTUnwrap(patch[1])
        return result
    }

    func testSourceRequiresExactUniqueTurn() throws {
        let original = turn(" A", speech, id: id)
        let other = turn(" A", "different")
        let content = try read(document([other, original]))
        let item = try XCTUnwrap(content.sections.first?.items.first)
        XCTAssertEqual(item.text, "Keep me")
        XCTAssertEqual(item.done, true)
        let source = try XCTUnwrap(item.sources.first)
        XCTAssertEqual(content.target(for: source, pageID: page), 1)
        XCTAssertEqual(content.target(for: .init(clock: "1:05", href: "basa://page/meeting#^\(id)"), pageID: page), 1)
        XCTAssertNil(content.target(for: source, pageID: "elsewhere"))
        XCTAssertNil(content.target(for: .init(clock: "0:00", href: source.href), pageID: page))
        XCTAssertNil(content.target(for: .init(clock: "1:05", href: source.href + "x"), pageID: page))
        var duplicate = try document([original])
        duplicate.append(turn(" A", "Outside the transcript", id: id))
        XCTAssertNil(try read(duplicate).target(for: source, pageID: page))
        for rows in [[original, original], [other], [turn(" A", "edited", id: id)],
                     [turn(" A", speech, id: id, clock: "1:06")], []] {
            XCTAssertNil(try read(document(rows)).target(for: source, pageID: page))
        }
    }

    func testLabelsChangeOnlyExactMatchesAndKeepSources() throws {
        let initial = try document([turn(" · A", speech, id: id), turn(" A", "two"), turn(" a", "three"), turn("", "four")])
        let all = try applying(.rename("Overlap", all: true), to: initial)
        let renamed = try read(all)
        XCTAssertEqual(renamed.transcript.map(\.speaker), ["Overlap", "Overlap", "a", nil])
        let single = try read(applying(.rename("", all: false), to: all))
        XCTAssertEqual(single.transcript.map(\.speaker), [nil, "Overlap", "a", nil])
        XCTAssertEqual(single.target(for: single.sections[0].items[0].sources[0], pageID: page), 0)
        XCTAssertEqual(single.sections, try read(initial).sections)
    }

    func testSplitAndMergePreserveWordsTimesAndMarks() throws {
        let initial = try document([turn(" A", speech, id: id), turn(" B", "next", clock: "1:12")])
        let split = try applying(.split(after: 2), to: initial)
        let halves = try read(split)
        XCTAssertEqual(halves.transcript.map(\.text), ["안녕", "team", "next"])
        XCTAssertEqual(halves.transcript.map(\.clock), ["1:05", "1:05", "1:12"])
        XCTAssertEqual(halves.turns.map(\.id), [id, nil, nil])
        let source = halves.sections[0].items[0].sources[0]
        XCTAssertNil(halves.target(for: source, pageID: page))
        let children = try XCTUnwrap(split[1]["content"] as? [EditorMessage])
        let paragraphs = try XCTUnwrap(children[1]["content"] as? [EditorMessage])
        for paragraph in paragraphs.prefix(2) {
            let nodes = try XCTUnwrap(paragraph["content"] as? [EditorMessage])
            XCTAssertEqual((nodes.last?["marks"] as? [[String: String]])?.first?["type"], "italic")
        }
        let merged = try read(applying(.mergeNext, to: initial))
        XCTAssertEqual(merged.transcript, [.init(clock: "1:05", speaker: "A", text: "안녕 team 1:12 next")])
        XCTAssertNil(merged.target(for: source, pageID: page))
        XCTAssertThrowsError(try applying(.mergeNext, to: initial, at: 1))
        XCTAssertThrowsError(try applying(.split(after: 0), to: initial))
    }
}

final class SavedMeetingCorrectionTests: XCTestCase {
    func testLegacyAndModernPagesRejectStaleEditsAndUndo() throws {
        let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
        let root = folder.appending(path: "Vault")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let vault = try VaultHandle.openIn(path: root.path, stateRoot: folder.appending(path: "State").path)
        for modern in [false, true] {
            let pageID = newPageID()
            let id = MeetingSources.blockID(index: 6, text: "안녕 team")
            let suffix = modern ? " ^\(id)" : ""
            let link = modern ? " [1:05](basa://page/\(pageID)#%5E\(id))" : ""
            let markdown = """
            ## Actions

            - [x] **Keep** this note\(link)

            <details>
            <summary>Transcript</summary>

            **1:05 A** 안녕 team\(suffix)

            **1:08 B** next

            </details>
            """
            try vault.apply([VaultHandle.command("page.createFromFolder", [
                "id": pageID, "parentId": NSNull(), "title": pageID, "literal": true,
                "files": [["path": "Meeting.md", "text": markdown]],
            ])])
            let before = try vault.readPage(pageId: pageID)
            let edit = MeetingCorrection(index: 0, change: .rename("Speaker A", all: false))
            let undo = try edit.save(in: vault, pageID: pageID, revision: before.revision)
            let current = try vault.readPage(pageId: pageID)
            let meeting = try XCTUnwrap(MeetingContent(docJSON: current.docJson))
            XCTAssertEqual(meeting.transcript.first?.speaker, "Speaker A")
            XCTAssertEqual(meeting.sections.first?.items.first?.done, true)
            if modern {
                let source = try XCTUnwrap(meeting.sections.first?.items.first?.sources.first)
                XCTAssertEqual(meeting.target(for: source, pageID: pageID), 0)
            }
            XCTAssertThrowsError(try edit.save(in: vault, pageID: pageID, revision: before.revision))
            let split = MeetingCorrection(index: 0, change: .split(after: 2))
            let undoSplit = try split.save(in: vault, pageID: pageID, revision: current.revision)
            XCTAssertThrowsError(try MeetingCorrection.undo(undo, in: vault, pageID: pageID))
            try MeetingCorrection.undo(undoSplit, in: vault, pageID: pageID)
            let restored = try vault.readPage(pageId: pageID)
            XCTAssertEqual(try editorObject(restored.docJson) as NSDictionary, try editorObject(current.docJson) as NSDictionary)
        }
    }
}
