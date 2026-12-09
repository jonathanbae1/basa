import XCTest
@testable import Basa

/// The rules of the page actions: the pages New page made that are trashed when left, the
/// index of a dragged favorite, the pages Move To… offers, and the trash flow: a page is left first, a refused
/// leave trashes nothing, the tab goes to Back's page or Home, and Undo restores.
@MainActor
final class PageActionsTests: XCTestCase {
    // MARK: A page New page made

    private let bare = "---\nid: \"abc\"\n---\n"

    private func facts(
        kind: PageKind = .page, parentKind: PageKind? = nil, children: Int = 0, title: String = "Untitled", text: String? = nil
    ) -> UnusedNewPage.Facts {
        UnusedNewPage.Facts(kind: kind, parentKind: parentKind, childCount: children, title: title, fileText: text ?? bare)
    }

    func testAnUntouchedNewPageIsTrashed() {
        XCTAssertTrue(UnusedNewPage.shouldTrash(facts()))
        XCTAssertTrue(UnusedNewPage.shouldTrash(facts(text: "---\nid: \"abc\"\norder: \"i\"\n---\n")), "id and order only")
        XCTAssertTrue(UnusedNewPage.shouldTrash(facts(text: "---\nid: \"abc\"\n---\n\n  \n")), "a body of blank lines is empty")
        XCTAssertTrue(UnusedNewPage.shouldTrash(facts(text: "---\r\nid: \"abc\"\r\n---\r\n")), "CRLF files")
        XCTAssertTrue(UnusedNewPage.shouldTrash(facts(text: "")), "a page with no frontmatter and no body")
        XCTAssertTrue(
            UnusedNewPage.shouldTrash(facts(text: "---\ntitle: Untitled\nid: \"abc\"\n---\n")),
            "the title key page.create writes for `Untitled 2.md`"
        )
    }

    func testEachConditionFailingKeepsThePage() {
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(kind: .database)), "a database")
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(kind: .journal)), "a journal page")
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(kind: .templates)))
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(parentKind: .database)), "a row of a database")
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(children: 1)), "a page with a subpage")
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(title: "Meeting notes")), "a title that was changed")
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(title: "")))
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(text: "---\nid: \"abc\"\n---\nHello\n")), "a body")
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(text: "---\nid: \"abc\"\n---\n# \n")), "a heading marker is content")
        XCTAssertTrue(UnusedNewPage.shouldTrash(facts(parentKind: .page)), "a subpage of a plain page is a page")
    }

    func testAnyFrontmatterKeyBeyondIDOrderAndTheDefaultTitleKeepsThePage() {
        for key in [
            "icon: 🌱", "cover: gradient-1", "tags:\n  - a", "kind: journal", "favorite: \"i\"",
            "status: done", "\"icon\": x", "# a comment", "orphan line",
        ] {
            let text = "---\nid: \"abc\"\n\(key)\n---\n"
            XCTAssertFalse(UnusedNewPage.shouldTrash(facts(text: text)), key)
        }
    }

    func testAFrontmatterBlockThatNeverClosesKeepsThePage() {
        XCTAssertFalse(UnusedNewPage.shouldTrash(facts(text: "---\nid: \"abc\"\n")))
        XCTAssertNil(UnusedNewPage.split("---\nid: \"abc\"\n"))
    }

    func testSplitReadsTopLevelKeysOnly() throws {
        let parts = try XCTUnwrap(UnusedNewPage.split("---\nid: \"a\"\ntags:\n  - x\n  - y\n- z\n'order': \"i\"\n---\nbody\nmore"))
        XCTAssertEqual(parts.keys, ["id", "tags", "order"])
        XCTAssertEqual(parts.body, "body\nmore")
    }

    // MARK: Dragging a favorite

    func testDropIndexIsTheTargetsPosition() {
        let order = ["a", "b", "c", "d"]
        XCTAssertEqual(FavoriteOrder.dropIndex(moving: "a", onto: "c", in: order), 2, "dragged down: where the target was")
        XCTAssertEqual(FavoriteOrder.dropIndex(moving: "d", onto: "b", in: order), 1, "dragged up: before the target")
        XCTAssertEqual(FavoriteOrder.dropIndex(moving: "b", onto: "a", in: order), 0)
        XCTAssertNil(FavoriteOrder.dropIndex(moving: "a", onto: "a", in: order))
        XCTAssertNil(FavoriteOrder.dropIndex(moving: "x", onto: "a", in: order), "not a favorite")
        XCTAssertNil(FavoriteOrder.dropIndex(moving: "a", onto: "x", in: order))
    }

    // MARK: Move To…

    private func node(_ id: PageID, _ title: String, parent: PageID? = nil, depth: Int = 0, kind: PageKind = .page) -> PageNode {
        PageNode(id: id, parentID: parent, path: "\(id).md", title: title, icon: nil, kind: kind, depth: depth, hasFile: true)
    }

    private var tree: PageTree {
        PageTree(nodes: [
            node("a", "Alpha"),
            node("a1", "Alpha child", parent: "a", depth: 1),
            node("a2", "Deep", parent: "a1", depth: 2),
            node("b", "Café", parent: nil),
            node("b1", "Beta child", parent: "b", depth: 1),
            node("db", "Tasks", kind: .database),
        ])
    }

    func testMoveCandidatesExcludeThePageAndItsSubtree() {
        XCTAssertEqual(MoveTargets.candidates(in: tree, moving: "a", query: "").map(\.id), ["b", "b1", "db"])
        XCTAssertEqual(MoveTargets.candidates(in: tree, moving: "a1", query: "").map(\.id), ["a", "b", "b1", "db"])
        XCTAssertEqual(MoveTargets.candidates(in: tree, moving: "b1", query: "").map(\.id), ["a", "a1", "a2", "b", "db"])
        XCTAssertEqual(MoveTargets.subtree(of: "a", in: tree), ["a", "a1", "a2"])
    }

    func testMoveCandidatesFilterByTitleIgnoringCaseAndDiacritics() {
        XCTAssertEqual(MoveTargets.candidates(in: tree, moving: "db", query: "CHILD").map(\.id), ["a1", "b1"])
        XCTAssertEqual(MoveTargets.candidates(in: tree, moving: "db", query: " cafe ").map(\.id), ["b"])
        XCTAssertEqual(MoveTargets.candidates(in: tree, moving: "a", query: "alpha").map(\.id), [], "its own subtree stays out")
        XCTAssertTrue(MoveTargets.offersTopLevel(query: ""))
        XCTAssertTrue(MoveTargets.offersTopLevel(query: "TOP"))
        XCTAssertFalse(MoveTargets.offersTopLevel(query: "alpha"))
    }

    // MARK: Trash with Undo

    private let ok = #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#

    /// A window's models over the fake store, with a Tabs whose leave answers `allow`.
    private func make(allow: @escaping () -> Bool = { true }) async -> (ShellModels, FakeVaultStore) {
        let store = FakeVaultStore()
        store.commandResult = ok
        let tabs = Tabs(leave: { _ in allow() })
        let models = ShellModels(store: store, tabs: tabs)
        await models.sidebar.reload()
        return (models, store)
    }

    private func show(_ id: PageID, in models: ShellModels) {
        models.tabs.navigation.select(id)
        models.tabs.navigation.pageShown(id)
        models.tabs.routesChanged()
    }

    private func settle() async {
        for _ in 0..<40 { await Task.yield() }
    }

    private func sentTypes(_ store: FakeVaultStore) -> [String] {
        store.executedRequests.compactMap { request in
            let object = try? JSONSerialization.jsonObject(with: Data(request.utf8)) as? [String: Any]
            return (object?["commands"] as? [[String: Any]])?.first?["type"] as? String
        }
    }

    func testTrashingTheOpenPageLeavesItGoesBackAndOffersUndo() async {
        var left = 0
        let (models, store) = await make(allow: { left += 1; return true })
        show("projects", in: models)
        show("basa", in: models)

        await models.actions.trash("basa")

        XCTAssertEqual(left, 1, "the open page is left first")
        XCTAssertEqual(sentTypes(store), ["page.trash"])
        XCTAssertEqual(models.tabs.navigation.route, .page("projects"), "the tab goes to its Back page")
        XCTAssertEqual(models.actions.toast?.pageID, "basa")
        XCTAssertEqual(models.actions.toast?.title, "Basa")
    }

    func testARefusedLeaveTrashesNothing() async {
        let (models, store) = await make(allow: { false })
        show("basa", in: models)

        await models.actions.trash("basa")

        XCTAssertEqual(sentTypes(store), [])
        XCTAssertNil(models.actions.toast)
        XCTAssertEqual(models.tabs.navigation.route, .page("basa"))
    }

    func testTrashingAPageWithTheOpenPageBelowItGoesHomeAndLeavesEveryTabShowingIt() async {
        let (models, store) = await make()
        show("basa", in: models)
        models.tabs.newTab(.page("orchard"))
        models.tabs.newTab(.page("basa"))

        await models.actions.trash("projects")
        await settle()

        XCTAssertEqual(sentTypes(store), ["page.trash"])
        XCTAssertEqual(models.tabs.tabs.map(\.navigation.route), [.home, .home, .home],
                       "every tab that showed a page of the subtree is on Home")
    }

    func testUndoRestoresThePageAndClearsTheToast() async {
        let (models, store) = await make()
        show("ideas", in: models)
        await models.actions.trash("ideas")
        XCTAssertNotNil(models.actions.toast)

        models.actions.undoTrash()
        await settle()

        XCTAssertNil(models.actions.toast)
        XCTAssertEqual(sentTypes(store), ["page.trash", "page.restore"])
    }

    func testAPageTheCoreRefusesToTrashShowsItsMessage() async {
        let (models, store) = await make()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":false,"error":"the page is locked"}"#

        await models.actions.trash("ideas")

        XCTAssertNil(models.actions.toast)
        XCTAssertEqual(models.actions.failure, "the page is locked")
    }

    func testRenameCommitsOnceAndIgnoresEmptyAndUnchangedTitles() async {
        let (models, store) = await make()
        let actions = models.actions

        actions.beginRename("basa", in: .tree)
        XCTAssertTrue(actions.isRenaming("basa", in: .tree))
        XCTAssertFalse(actions.isRenaming("basa", in: .favorites))
        actions.commitRename("basa", "  ")
        actions.commitRename("basa", "Renamed")
        await settle()
        XCTAssertEqual(sentTypes(store), [], "an empty title renames nothing, and the rename had ended")

        actions.beginRename("basa", in: .tree)
        actions.commitRename("basa", "Basa")
        await settle()
        XCTAssertEqual(sentTypes(store), [], "an unchanged title renames nothing")

        actions.beginRename("basa", in: .favorites)
        actions.commitRename("basa", "Basa 2")
        actions.commitRename("basa", "Basa 3")
        await settle()
        XCTAssertEqual(sentTypes(store), ["page.rename"], "Return and the field losing the focus commit one rename")
        XCTAssertNil(actions.renaming)

        actions.beginRename("basa", in: .tree)
        actions.cancelRename()
        actions.commitRename("basa", "Escaped")
        await settle()
        XCTAssertEqual(sentTypes(store), ["page.rename"], "Escape cancels")
    }

    /// The unused check decides on one revision of the file; an edit that lands before the trash (another app, sync, an agent)
    /// must keep the page. Runs on the real core: the trash carries the inspected revision as its base, and a stale base is a conflict.
    func testAnUnusedPageEditedBeforeItsTrashIsKept() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let file = root.appendingPathComponent("Untitled.md")
        try Data("---\nid: \"newpage\"\n---\n".utf8).write(to: file)
        let store = try await FFIVaultStore.open(path: root.path)
        let models = ShellModels(store: store, tabs: Tabs(leave: { _ in true }))
        await models.sidebar.reload()
        let judged = try await store.readPage(id: "newpage").revision

        let edited = Data("---\nid: \"newpage\"\n---\nwritten elsewhere\n".utf8)
        try edited.write(to: file)
        await models.actions.trash("newpage", unusedAt: judged)

        XCTAssertEqual(try Data(contentsOf: file), edited, "the edited page stays where it was")
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appendingPathComponent(".trash/Untitled.md").path))
        XCTAssertNil(models.actions.toast)
        XCTAssertNil(models.actions.failure, "an automatic trash the core refuses shows no alert")

        // control: on the revision the file has, the same call trashes it
        let current = try await store.readPage(id: "newpage").revision
        await models.actions.trash("newpage", unusedAt: current)
        XCTAssertTrue(FileManager.default.fileExists(atPath: root.appendingPathComponent(".trash/Untitled.md").path))
        XCTAssertEqual(models.actions.toast?.pageID, "newpage")
    }
}
