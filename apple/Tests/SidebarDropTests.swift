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
}
