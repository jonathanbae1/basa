import XCTest
@testable import Basa

/// Where a page dropped on the sidebar tree goes (`SidebarDrop`): the parent and the position among its new siblings that
/// `page.move` takes, and the drops the core would refuse.
final class SidebarDropTests: XCTestCase {
    // A (A1, A2), B, DB (a database with row R1), J (the journal), in tree order
    private var tree: PageTree {
        PageTree(nodes: [
            Self.node("A", nil, 0), Self.node("A1", "A", 1), Self.node("A2", "A", 1),
            Self.node("B", nil, 0),
            Self.node("DB", nil, 0, kind: .database), Self.node("R1", "DB", 1),
            Self.node("J", nil, 0, kind: .journal),
        ])
    }

    private static func node(_ id: PageID, _ parent: PageID?, _ depth: Int, kind: PageKind = .page) -> PageNode {
        PageNode(id: id, parentID: parent, path: "\(id).md", title: id, icon: nil, kind: kind, depth: depth, hasFile: true)
    }

    private func move(_ id: PageID, _ zone: SidebarDropZone, _ target: PageID, expanded: Set<PageID> = []) -> SidebarMove? {
        SidebarDrop.move(id, onto: target, zone: zone, tree: tree, expanded: expanded)
    }

    func testBesideARowTakesItsPlaceAmongItsSiblings() {
        XCTAssertEqual(move("A2", .before, "A1"), SidebarMove(pageID: "A2", parent: "A", index: 0))
        XCTAssertEqual(move("B", .before, "A"), SidebarMove(pageID: "B", parent: nil, index: 0))
        XCTAssertNil(move("B", .after, "A"), "B already follows A")
        XCTAssertEqual(move("A1", .before, "B"), SidebarMove(pageID: "A1", parent: nil, index: 1), "out of its parent")
    }

    func testInsideARowAppendsAndBelowAnOpenRowNests() {
        XCTAssertEqual(move("B", .inside, "A"), SidebarMove(pageID: "B", parent: "A", index: 2))
        XCTAssertEqual(move("B", .after, "A", expanded: ["A"]), SidebarMove(pageID: "B", parent: "A", index: 0))
        XCTAssertEqual(move("B", .after, "A"), nil, "below a closed A, B is already there")
    }

    func testRefusedDrops() {
        XCTAssertNil(move("A", .inside, "A1"), "into its own subpage")
        XCTAssertNil(move("A", .before, "A1"), "beside its own subpage")
        XCTAssertNil(move("B", .inside, "DB"), "a database takes no subpages")
        XCTAssertNil(move("B", .before, "R1"), "nor pages beside its rows")
        XCTAssertNil(move("J", .before, "A"), "the journal stays where it is")
        XCTAssertFalse(SidebarDrop.canContain("DB", moving: "B", in: tree))
        XCTAssertEqual(SidebarDrop.zone(y: 5, height: 28, canContain: false), .before)
        XCTAssertEqual(SidebarDrop.zone(y: 14, height: 28, canContain: true), .inside)
    }

    // A tree drag of A that was cancelled leaves its record behind (SwiftUI reports no end); what a later drop moves.

    @MainActor func testAnEditorDragAfterACancelledTreeDragMovesTheEditorsPage() {
        defer { PageDrag.clear() }
        PageDrag.began("A", from: .sidebar)
        PageDrag.began("B", from: .editor)
        XCTAssertEqual(PageDrag.current?.accepts(payload: "B's title, the text the editor drags"), "B")
        PageDrag.editorDragEnded()
        XCTAssertNil(PageDrag.current, "the cancelled tree drag does not come back")
    }

    @MainActor func testOtherTextDroppedAfterACancelledTreeDragMovesNothing() {
        defer { PageDrag.clear() }
        PageDrag.began("A", from: .sidebar)
        let record = PageDrag.current
        XCTAssertNil(record?.accepts(payload: "some text from another app"))
        XCTAssertNil(record?.accepts(payload: nil))
        XCTAssertEqual(record?.accepts(payload: "A"), "A", "the drag of A itself")
    }

    @MainActor func testAnEditorDragEndDoesNotClearANewerTreeDrag() {
        defer { PageDrag.clear() }
        PageDrag.began("B", from: .editor)
        PageDrag.began("A", from: .sidebar)
        PageDrag.editorDragEnded()
        XCTAssertEqual(PageDrag.pageID, "A")
    }

    /// WebKit reports the end of an editor drag (`pageDrag` with `null`) while the dropped item may still be loading; the
    /// drop judges by the record it copied, so the page still moves.
    @MainActor func testTheEditorsEndOfDragDuringASlowItemLoadKeepsTheDrop() async {
        defer { PageDrag.clear() }
        PageDrag.began("B", from: .editor)
        let record = try! XCTUnwrap(PageDrag.current)
        let loading = expectation(description: "the item started loading")
        let release = DispatchSemaphore(value: 0)
        let provider = NSItemProvider()
        provider.registerObject(ofClass: NSString.self, visibility: .all) { completion in
            loading.fulfill()
            DispatchQueue.global().async {
                release.wait()
                completion("B's title" as NSString, nil)
            }
            return nil
        }
        let dropped = Task { await SidebarDropDelegate.page(droppedBy: record, provider: provider) }
        await fulfillment(of: [loading], timeout: 5)
        PageDrag.editorDragEnded()
        XCTAssertNil(PageDrag.current, "the end of the drag reached the record")
        release.signal()
        let page = await dropped.value
        XCTAssertEqual(page, "B")
    }

    // MARK: Files dropped from Finder

    func testADropWithFileURLsIsAnImportAndATextDropStaysAPageMove() {
        let treeDrag = PageDrag.Record(pageID: "A", source: .sidebar)
        let editor = PageDrag.Record(pageID: "A", source: .editor)
        XCTAssertTrue(SidebarFileDrop.accepts(carriesFileURLs: true, dragged: nil))
        XCTAssertFalse(SidebarFileDrop.accepts(carriesFileURLs: false, dragged: treeDrag), "a page dragged inside the tree carries text only")
        XCTAssertFalse(SidebarFileDrop.accepts(carriesFileURLs: false, dragged: nil))
        XCTAssertTrue(SidebarFileDrop.accepts(carriesFileURLs: true, dragged: treeDrag), "the record of a cancelled tree drag does not hide Finder's files")
        XCTAssertFalse(SidebarFileDrop.accepts(carriesFileURLs: true, dragged: editor), "a page block of the editor can carry its page's file URL: it moves the page")
        // the reorder itself is untouched: the same plan as before for a text drop
        XCTAssertEqual(move("B", .inside, "A"), SidebarMove(pageID: "B", parent: "A", index: 2))
    }

    func testOnlyMarkdownFilesAreImportedEachOnce() {
        let urls = [
            URL(fileURLWithPath: "/tmp/drop/a.md"), URL(fileURLWithPath: "/tmp/drop/B.MARKDOWN"),
            URL(fileURLWithPath: "/tmp/drop/notes.txt"), URL(fileURLWithPath: "/tmp/drop/noextension"),
            URL(fileURLWithPath: "/tmp/drop/a.md"), URL(string: "https://example.com/web.md")!,
            URL(fileURLWithPath: "/tmp/drop/photo.png"),
        ]
        XCTAssertEqual(MarkdownImport.markdownFiles(in: urls).map(\.lastPathComponent), ["a.md", "B.MARKDOWN"])
        XCTAssertEqual(MarkdownImport.markdownFiles(in: [URL(fileURLWithPath: "/tmp/drop/notes.txt")]), [], "nothing to import")
    }

    func testAFolderNamedLikeAMarkdownFileIsNotImported() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("drop-\(UUID().uuidString).md")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        XCTAssertEqual(MarkdownImport.markdownFiles(in: [folder]), [])
    }

    func testARowTakesImportedPagesAsSubpagesUnlessItCannotHoldSubpages() {
        XCTAssertTrue(SidebarDrop.canTakeNewSubpage("A", in: tree))
        XCTAssertTrue(SidebarDrop.canTakeNewSubpage("A1", in: tree), "a subpage can have subpages")
        XCTAssertFalse(SidebarDrop.canTakeNewSubpage("DB", in: tree), "a database takes no subpages")
        XCTAssertFalse(SidebarDrop.canTakeNewSubpage("R1", in: tree), "nor does a row of one")
        XCTAssertFalse(SidebarDrop.canTakeNewSubpage("J", in: tree), "nor the journal")
        XCTAssertFalse(SidebarDrop.canTakeNewSubpage("gone", in: tree))
    }
}
