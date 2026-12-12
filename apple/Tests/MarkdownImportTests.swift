import XCTest
@testable import Basa

/// Markdown files from outside the vault become pages (`MarkdownImport`, `PageActions.importMarkdown`, `AppState.openDocuments`),
/// through the real core and a vault folder on disk: the text is written as it is, a taken name is numbered, and a file
/// inside the vault opens its own page instead of being copied.
@MainActor
final class MarkdownImportTests: XCTestCase {
    private var root: URL!
    private var vault: URL!
    private var outside: URL!

    override func setUp() async throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent("md-import-\(UUID().uuidString)")
        self.root = root
        vault = root.appendingPathComponent("vault")
        outside = root.appendingPathComponent("outside")
        try fm.createDirectory(at: vault, withIntermediateDirectories: true)
        try fm.createDirectory(at: outside, withIntermediateDirectories: true)
        try Data("---\nid: plain\n---\nA page.\n".utf8).write(to: vault.appendingPathComponent("Plain.md"))
        addTeardownBlock { @MainActor in
            // the shell's hooks are the process's: a test that attaches a state leaves them for the next
            EditCoordinator.isFreshPage = { _ in false }
            TemplateStripFeature.hooks = nil
            try? fm.removeItem(at: root)
        }
    }

    private func models() async throws -> ShellModels {
        let store = try await FFIVaultStore.open(path: vault.path, stateRoot: root.appendingPathComponent("state").path)
        let models = ShellModels(store: store, tabs: Tabs())
        await models.sidebar.reload()
        return models
    }

    private func write(_ name: String, _ text: String, in folder: URL? = nil) throws -> URL {
        let url = (folder ?? outside).appendingPathComponent(name)
        try Data(text.utf8).write(to: url)
        return url
    }

    private func vaultText(_ path: String) throws -> String {
        try String(contentsOf: vault.appendingPathComponent(path), encoding: .utf8)
    }

    private func settle(until done: () -> Bool) async {
        for _ in 0..<600 {
            if done() { return }
            await Task.yield()
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    // MARK: Writing the page

    func testAFileBecomesAPageWithItsTextAsWrittenAndATakenNameIsNumbered() async throws {
        let models = try await models()
        let text = "---\ntags: [work]\nid: \"old\"\n---\n# Notes\n\nHi {{title}} on {{date}}\n"
        let url = try write("Meeting notes.md", text)

        let first = await models.actions.importMarkdown([url], under: nil)
        let second = await models.actions.importMarkdown([url], under: nil)
        XCTAssertEqual(first.count, 1)
        XCTAssertEqual(second.count, 1)
        XCTAssertNil(models.actions.failure)

        let written = try vaultText("Meeting notes.md")
        XCTAssertTrue(written.contains("tags: [work]"), written)
        XCTAssertTrue(written.contains("id: \"\(try XCTUnwrap(first.first))\""), "the page has its own id: \(written)")
        XCTAssertFalse(written.contains("old"), written)
        XCTAssertTrue(written.hasSuffix("# Notes\n\nHi {{title}} on {{date}}\n"), "the body stays as written: \(written)")
        XCTAssertTrue(try vaultText("Meeting notes 2.md").contains("title: Meeting notes"), "the numbered file keeps the title")

        await models.sidebar.reload()
        XCTAssertEqual(models.sidebar.tree.node(try XCTUnwrap(second.first))?.title, "Meeting notes")
    }

    func testTheFilesOwnTitleNamesThePageAndADroppedRowTakesItAsASubpage() async throws {
        let models = try await models()
        let url = try write("draft.md", "---\ntitle: Quarterly plan\n---\nBody\n")
        await models.actions.importDropped([NSItemProvider(object: url as NSURL)], under: "plain")
        XCTAssertTrue(FileManager.default.fileExists(atPath: vault.appendingPathComponent("Plain/Quarterly plan.md").path))
        await models.sidebar.reload()
        let selected = try XCTUnwrap(models.tabs.navigation.selectedID)
        let node = try XCTUnwrap(models.sidebar.tree.node(selected))
        XCTAssertEqual(node.title, "Quarterly plan")
        XCTAssertEqual(node.parentID, "plain")
        let backlinks = try await models.store.backlinks(of: selected)
        XCTAssertEqual(backlinks.map(\.sourceID), ["plain"])
    }

    func testSubpageLinkKeepsTheParentsPendingEditAndTargetsTheNewChild() async throws {
        // Another page with the same display title must not capture the new link.
        try Data("---\nid: other\n---\n".utf8).write(to: vault.appendingPathComponent("Untitled.md"))
        let readOnlyText = "---\nid: readonly\n---\n" + String(repeating: "x", count: 4_000_000)
        _ = try write("Read only.md", readOnlyText, in: vault)
        let models = try await models()
        let editing = try await models.store.openPage(id: "plain")
        let link = FakeLink()
        let flow = PageEditFlow(pageID: "plain", editing: editing, link: link)
        try await flow.start(leading: [])
        let load = try XCTUnwrap(link.delivered.last)
        let revision = try XCTUnwrap(load["revision"] as? String)
        let generation = try XCTUnwrap(load["generation"] as? Int)
        let pendingEdit: [String: Any] = [
            "type": "write", "requestId": "pending", "pageId": "plain", "baseRevision": revision,
            "blocks": [["id": "b\(generation)-0", "node": ["type": "paragraph", "content": [
                ["type": "text", "text": "A page with a pending edit."],
            ]]]],
        ]
        var pending = true
        link.script = { [weak flow] message in
            guard message["type"] as? String == "flush", pending else { return nil }
            pending = false
            flow?.handleWrite(pendingEdit)
            return ["dirty": true, "requestId": "pending"]
        }
        try await flow.saveBeforeNativeEdit()
        let child = try await models.commands.createPage(under: "plain", title: "Untitled")
        let parent = try await models.store.readPage(id: "plain")
        let doc = try XCTUnwrap(PageEditFlow.parse(parent.docJSON))
        let blocks = try XCTUnwrap(doc["content"] as? [[String: Any]])
        let inlines = blocks.flatMap { $0["content"] as? [[String: Any]] ?? [] }
        let ids = inlines.filter { $0["type"] as? String == "pageLink" }
            .compactMap { ($0["attrs"] as? [String: Any])?["id"] as? String }
        XCTAssertEqual(ids, [child])
        XCTAssertTrue(inlines.contains { $0["text"] as? String == "A page with a pending edit." })

        do {
            _ = try await models.commands.createPage(under: "readonly", title: "Must not exist")
            XCTFail("expected the read-only parent to prevent creation")
        } catch {
            XCTAssertFalse(error is SavedSubpageWithoutLink, "the refusal must precede child creation")
        }
        let pages = try await models.store.pageTree()
        XCTAssertFalse(pages.contains { $0.parentID == "readonly" })
        XCTAssertEqual(try vaultText("Read only.md"), readOnlyText)
    }

    func testOtherFilesAreIgnoredAndAFileThatCannotBeReadDoesNotStopTheRest() async throws {
        let models = try await models()
        let notes = try write("notes.md", "Hello\n")
        let plain = try write("todo.txt", "not markdown\n")
        let binary = outside.appendingPathComponent("broken.markdown")
        try Data([0xff, 0xfe, 0x00, 0xd8]).write(to: binary)
        let ids = await models.actions.importMarkdown([plain, binary, notes], under: nil)
        XCTAssertEqual(ids.count, 1, "only notes.md was imported")
        XCTAssertTrue(models.actions.failure?.contains("broken.markdown") == true, "\(models.actions.failure ?? "nil")")
        XCTAssertFalse(FileManager.default.fileExists(atPath: vault.appendingPathComponent("todo.txt").path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: vault.appendingPathComponent("todo.md").path))

        let none = await models.actions.importMarkdown([plain], under: nil)
        XCTAssertEqual(none, [])
    }

    func testFilesDroppedFromFinderEachOpenInATab() async throws {
        let models = try await models()
        let first = try write("one.md", "One\n")
        let second = try write("two.markdown", "Two\n")
        let providers = [first, second].map { NSItemProvider(object: $0 as NSURL) }
        await models.actions.importDropped(providers, under: nil)
        await models.sidebar.reload()
        let titles = models.sidebar.tree.nodes.map(\.title)
        XCTAssertTrue(titles.contains("one") && titles.contains("two"), "\(titles)")
        let titlesInTabs = models.tabs.tabs.compactMap { tab in
            tab.navigation.selectedID.flatMap { models.sidebar.tree.node($0)?.title }
        }
        XCTAssertEqual(titlesInTabs, ["one", "two"])
        XCTAssertEqual(models.tabs.navigation.selectedID.flatMap { models.sidebar.tree.node($0)?.title }, "two")
    }

    // MARK: Opening from Finder

    private func state(launchWithVault: Bool = true) -> AppState {
        let stateRoot = root.appendingPathComponent("state").path
        return AppState(
            picker: FixedFolderPicker(url: vault),
            launch: ShellLaunch(arguments: ["-m4-control"] + (launchWithVault ? ["-vault", vault.path] : [])),
            opener: { try await FFIVaultStore.open(path: $0, stateRoot: stateRoot) },
            events: StaticEventSource(access: .denied)
        )
    }

    func testAFileOpenedBeforeTheLaunchFinishedIsHandledWhenTheVaultIsOpen() async throws {
        let state = state()
        let url = try write("From Finder.md", "Cold start\n")
        state.openDocuments([url])
        XCTAssertNil(state.models, "the launch has not opened the vault yet")
        await state.start()
        let models = try XCTUnwrap(state.models)
        XCTAssertTrue(FileManager.default.fileExists(atPath: vault.appendingPathComponent("From Finder.md").path))
        let shown = try XCTUnwrap(state.navigation.selectedID)
        await settle { models.sidebar.tree.node(shown) != nil }
        XCTAssertEqual(models.sidebar.tree.node(shown)?.title, "From Finder")
        XCTAssertEqual(state.tabs.tabs.count, 2, "the page opened in a tab of its own")
    }

    func testOpeningADocumentWithNoVaultUsesTheFolderPickerBeforeImporting() async throws {
        let state = state(launchWithVault: false)
        let url = try write("Picked.md", "# For the selected vault\n")
        state.openDocuments([url])
        XCTAssertNil(state.models)
        await state.start()
        let selected = try XCTUnwrap(state.navigation.selectedID)
        let models = try XCTUnwrap(state.models)
        let nodes = try await models.store.pageTree()
        XCTAssertEqual(nodes.first(where: { $0.id == selected })?.path, "Picked.md")
        XCTAssertTrue(try vaultText("Picked.md").hasSuffix("# For the selected vault\n"))
    }

    func testAFileInsideTheVaultOpensItsPageAndIsNotCopied() async throws {
        let state = state()
        await state.start()
        let models = try XCTUnwrap(state.models)
        state.openDocuments([vault.appendingPathComponent("Plain.md")])
        await settle { state.navigation.selectedID == "plain" }
        XCTAssertEqual(state.navigation.selectedID, "plain")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: vault.path).filter { $0.hasSuffix(".md") }, ["Plain.md"])

        // opened again, the tab that shows it is selected instead of a second one
        let tabs = state.tabs.tabs.count
        state.tabs.newTab()
        state.openDocuments([vault.appendingPathComponent("Plain.md")])
        await settle { state.navigation.selectedID == "plain" }
        XCTAssertEqual(state.tabs.tabs.count, tabs + 1, "no tab was added for the page")
        XCTAssertNotNil(models.sidebar.tree.node("plain"))
    }

    // MARK: What a path is

    func testALocationIsAPageOutsideOrAFileTheVaultDoesNotHold() throws {
        let tree = PageTree(nodes: [
            PageNode(id: "a", parentID: nil, path: "Notes/Alpha.md", title: "Alpha", icon: nil, kind: .page, depth: 0, hasFile: true),
            PageNode(id: "f", parentID: nil, path: "Folder", title: "Folder", icon: nil, kind: .page, depth: 0, hasFile: false),
        ])
        let base = URL(fileURLWithPath: "/tmp/some vault")
        func locate(_ path: String) -> MarkdownImport.Location {
            MarkdownImport.locate(URL(fileURLWithPath: path), vaultRoot: base, tree: tree)
        }
        XCTAssertEqual(locate("/tmp/some vault/Notes/Alpha.md"), .page("a"))
        XCTAssertEqual(locate("/tmp/some vault/notes/alpha.md"), .page("a"), "a case-insensitive volume")
        XCTAssertEqual(locate("/tmp/some vault/.basa/trash/Old.md"), .notAPage)
        XCTAssertEqual(locate("/tmp/some vault/Folder"), .notAPage, "a folder-only page has no file")
        XCTAssertEqual(locate("/tmp/some vault copy/Alpha.md"), .outside, "a sibling folder with the same prefix")
        XCTAssertEqual(locate("/tmp/elsewhere/Alpha.md"), .outside)
        XCTAssertEqual(MarkdownImport.locate(URL(fileURLWithPath: "/tmp/a.md"), vaultRoot: nil, tree: tree), .outside)
    }

    func testTheNameOfTheStarterFileIsOneTheCoreTakes() {
        XCTAssertEqual(MarkdownImport.starterPath(forStem: "Meeting notes"), "Meeting notes.md")
        XCTAssertEqual(MarkdownImport.starterPath(forStem: ".hidden"), "hidden.md")
        XCTAssertEqual(MarkdownImport.starterPath(forStem: "a\\b\nc"), "a-b-c.md")
        XCTAssertEqual(MarkdownImport.starterPath(forStem: "  "), "Untitled.md")
        XCTAssertEqual(MarkdownImport.starterPath(forStem: "..."), "Untitled.md")
    }
}
