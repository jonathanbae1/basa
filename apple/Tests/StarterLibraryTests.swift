import XCTest
@testable import Basa

/// The starters the app ships (`Resources/Starters/<name>/`): the library reads each folder, and using one
/// sends every page of it in one `page.createFromFolder`. The core has the same folders under test (`crates/core/tests/starters.rs`
/// checks what is in them, `crates/ffi/src/template_tests.rs` copies each into a vault); these tests check what the app does with
/// them.
@MainActor
final class StarterLibraryTests: XCTestCase {
    private let categories = ["Personal", "Work", "School", "Creative", "Home"]

    private func temporaryDirectory() throws -> URL {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("starters-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
        return directory
    }

    private func write(_ text: String, to url: URL) throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: url, atomically: true, encoding: .utf8)
    }

    private func orderOf(_ starter: TemplateStarter) throws -> Int {
        let data = try Data(contentsOf: starter.folder.appendingPathComponent("starter.json"))
        return try XCTUnwrap((try JSONSerialization.jsonObject(with: data) as? [String: Any])?["order"] as? Int)
    }

    // MARK: The starters of the app

    func testTheAppShipsEveryStarterFolderWithACategoryASummaryAndAnOrder() throws {
        let starters = StarterLibrary.bundled()
        XCTAssertGreaterThanOrEqual(starters.count, 20)
        XCTAssertEqual(Set(starters.map(\.id)).count, starters.count, "a starter is named once")
        // none of the folders in the bundle is dropped for lacking a root page or a starter.json
        let bundle = try XCTUnwrap(Bundle.main.url(forResource: "Starters", withExtension: nil))
        let folders = try FileManager.default.contentsOfDirectory(atPath: bundle.path).filter { !$0.hasPrefix(".") }
        XCTAssertEqual(starters.count, folders.count)
        for starter in starters {
            XCTAssertNotNil(starter.icon, starter.id)
            XCTAssertGreaterThan(starter.summary.count, 20, starter.id)
            XCTAssertTrue(categories.contains(starter.category), "\(starter.id): \(starter.category)")
            XCTAssertTrue(FileManager.default.fileExists(atPath: starter.folder.appendingPathComponent("\(starter.id).md").path), starter.id)
            XCTAssertTrue(starter.text.hasPrefix("---\n"), starter.id)
        }
        XCTAssertEqual(Set(starters.map(\.category)), Set(categories), "every category has a starter")
        // in the order starter.json gives, so a category's starters are together
        let orders = try starters.map(orderOf)
        XCTAssertEqual(orders, orders.sorted())
        XCTAssertEqual(Set(orders).count, orders.count)
        // the six of the first version are still offered
        let byID = Dictionary(uniqueKeysWithValues: starters.map { ($0.id, $0) })
        for (name, database) in [("Job tracker", true), ("Reading list", true), ("Habit tracker", true), ("Project tracker", true),
                                 ("Meeting notes", false), ("Weekly planner", false)] {
            XCTAssertEqual(byID[name]?.isDatabase, database, name)
        }
        XCTAssertTrue(byID["Job tracker"]?.summary.hasPrefix("Track roles") == true)
    }

    func testTheJobTrackerKeepsItsBlockStyleSchemaAndTheNewOnesAreReadInFlowStyle() throws {
        let starters = Dictionary(uniqueKeysWithValues: StarterLibrary.bundled().map { ($0.id, $0) })
        let tracker = try XCTUnwrap(starters["Job tracker"])
        XCTAssertEqual(tracker.properties.count, 28)
        XCTAssertEqual(tracker.views.count, 10)
        XCTAssertEqual(tracker.views.first, TemplateStarter.Entry(name: "Action queue", kind: "table"))
        XCTAssertTrue(tracker.properties.contains(.init(name: "Follow-up Due", kind: "formula")))
        let goals = try XCTUnwrap(starters["Goal tracker"])
        XCTAssertEqual(goals.properties.count, 6)
        XCTAssertTrue(goals.properties.contains(.init(name: "Days left", kind: "formula")))
        XCTAssertTrue(goals.properties.contains(.init(name: "Progress", kind: "number")))
        XCTAssertEqual(goals.views.map(\.name), ["By status", "All goals", "Active", "Calendar"])
        XCTAssertEqual(goals.views.map(\.kind), ["board", "table", "table", "calendar"])
        // nothing is dropped on the way in: every item of properties and views of every database starter is read
        for starter in starters.values where starter.isDatabase {
            let front = starter.text.components(separatedBy: "\n").dropFirst().prefix { $0 != "---" }
            let items = front.filter { $0.hasPrefix("    - ") }.count
            XCTAssertEqual(starter.properties.count + starter.views.count, items, starter.id)
            XCTAssertGreaterThanOrEqual(starter.views.count, 2, starter.id)
            XCTAssertTrue(starter.properties.allSatisfy { !$0.kind.isEmpty }, starter.id)
        }
        // a page starter has no database
        let notes = try XCTUnwrap(starters["Meeting notes"])
        XCTAssertTrue(notes.properties.isEmpty && notes.views.isEmpty)
    }

    func testAStartersFilesAreItsRootItsRowsAndItsTemplatesWithPathsInsideTheFolder() throws {
        let tracker = try XCTUnwrap(StarterLibrary.bundled().first { $0.id == "Job tracker" })
        let files = try StarterLibrary.files(in: tracker.folder, named: tracker.id)
        let paths = files.map(\.path)
        XCTAssertEqual(paths, paths.sorted())
        XCTAssertEqual(paths.filter { !$0.contains("/") }, ["Job tracker.md"])
        XCTAssertEqual(paths.filter { $0.hasPrefix("Job tracker/") }.count, 8, "sample rows")
        XCTAssertEqual(paths.filter { $0.hasPrefix("Templates/") }, ["Templates/Application.md", "Templates/Interview prep.md"])
        XCTAssertFalse(paths.contains { $0.hasSuffix("starter.json") || $0.hasPrefix("/") || $0.contains("..") })
        XCTAssertEqual(files.first { $0.path == "Job tracker.md" }?.text, tracker.text)
        XCTAssertTrue(files.allSatisfy { !$0.text.isEmpty })
        // a template names the root page that is its database
        let template = try XCTUnwrap(files.first { $0.path == "Templates/Application.md" })
        XCTAssertTrue(template.text.contains("templateFor: \"Job tracker.md\""))
        // every starter has exactly one root page
        for starter in StarterLibrary.bundled() {
            let all = try StarterLibrary.files(in: starter.folder, named: starter.id)
            XCTAssertEqual(all.filter { !$0.path.contains("/") }.map(\.path), ["\(starter.id).md"], starter.id)
        }
    }

    // MARK: Reading a folder

    func testAFolderThatIsNotAStarterIsRefusedAndTheFilesystemRootIsNeverWalked() throws {
        // the default folder of a starter made without one is "/": its files are not read
        XCTAssertThrowsError(try StarterLibrary.files(in: URL(fileURLWithPath: "/"), named: "Notes")) { error in
            XCTAssertTrue(PageActions.message(for: error).contains("Notes"), PageActions.message(for: error))
        }
        let directory = try temporaryDirectory()
        try write("x", to: directory.appendingPathComponent("Other.md"))
        XCTAssertThrowsError(try StarterLibrary.files(in: directory, named: "Notes"), "no root page named like the starter")
        XCTAssertThrowsError(try StarterLibrary.files(in: directory.appendingPathComponent("missing"), named: "Notes"))
        // with its root page it is read, and what is not a page is left out
        try write("---\ntitle: Notes\n---\n", to: directory.appendingPathComponent("Notes.md"))
        try write("row", to: directory.appendingPathComponent("Notes/Row.md"))
        try write("{}", to: directory.appendingPathComponent("starter.json"))
        try write("x", to: directory.appendingPathComponent("Notes/picture.png"))
        try write("hidden", to: directory.appendingPathComponent(".hidden.md"))
        XCTAssertEqual(try StarterLibrary.files(in: directory, named: "Notes").map(\.path), ["Notes.md", "Notes/Row.md", "Other.md"])
    }

    func testAFolderOfStartersIsReadInStarterJsonOrderThenByTitleAndSkipsWhatIsNotAStarter() throws {
        let directory = try temporaryDirectory()
        func starter(_ name: String, order: Int?, category: String = "Work", json: String? = nil) throws {
            try write("---\ntitle: \(name)\nicon: \"📄\"\n---\nText of \(name)\n", to: directory.appendingPathComponent("\(name)/\(name).md"))
            let meta = json ?? (order.map { "{\"category\": \"\(category)\", \"summary\": \"About \(name).\", \"order\": \($0)}" })
            if let meta { try write(meta, to: directory.appendingPathComponent("\(name)/starter.json")) }
        }
        try starter("Zebra", order: 5)
        try starter("Apple", order: 5, category: "Home")
        try starter("Job tracker", order: 1)
        try starter("Late", order: 9)
        try starter("No json", order: nil)
        try starter("Bad json", order: nil, json: "{\"category\": \"Work\"}")
        try write("---\ntitle: No root\n---\n", to: directory.appendingPathComponent("No root/Other.md"))
        try write("{\"category\": \"Work\", \"summary\": \"x\", \"order\": 0}", to: directory.appendingPathComponent("No root/starter.json"))
        try write("ignored", to: directory.appendingPathComponent("notes.txt"))
        let loaded = StarterLibrary.load(directory: directory)
        XCTAssertEqual(loaded.map(\.id), ["Job tracker", "Apple", "Zebra", "Late"])
        XCTAssertEqual(loaded.map(\.category), ["Work", "Home", "Work", "Work"])
        XCTAssertEqual(loaded.first?.summary, "About Job tracker.", "starter.json says the card's line")
        XCTAssertEqual(loaded.first?.folder.lastPathComponent, "Job tracker")
        XCTAssertEqual(StarterLibrary.load(directory: directory.appendingPathComponent("missing")), [])
    }

    func testFlowAndBlockItemsAreReadWithCommasColonsAndQuotesInsideValues() throws {
        let text = """
        ---
        title: "Plan"
        kind: database
        database:
          properties:
            - {id: a, name: "Cost, in euros: total", type: number}
            - {id: "b", name: 'It''s a {note}', type: select, options: [{id: x, name: "A, B", color: gray}], description: "a \\"quoted\\" word"}
            - id: c
              name: "Block"
              type: text
          views:
            - {id: v, name: "Table", type: table, filters: [{id: f1, prop: a, op: gte, value: 3}], sorts: [{prop: a, dir: desc}]}
        ---
        """
        let starter = try XCTUnwrap(StarterLibrary.parse(name: "Plan", text: text))
        XCTAssertEqual(starter.properties, [
            .init(name: "Cost, in euros: total", kind: "number"), .init(name: "It's a {note}", kind: "select"),
            .init(name: "Block", kind: "text"),
        ])
        XCTAssertEqual(starter.views, [.init(name: "Table", kind: "table")])
    }

    // MARK: Using a starter

    private func sentCommand(_ store: FakeVaultStore, at index: Int = 0) throws -> NSDictionary {
        let request = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(try XCTUnwrap(store.executedRequests[safe: index]).utf8)) as? NSDictionary)
        return try XCTUnwrap((request["commands"] as? [NSDictionary])?.first)
    }

    private func model(_ store: FakeVaultStore, starters: [TemplateStarter]) -> TemplatesModel {
        let commands = PageCommands(store: store, now: { Date(timeIntervalSince1970: 1_763_000_000) }, makeID: { "new-id_1" })
        return TemplatesModel(index: { "[]" }, markdown: { _ in "" }, commands: commands, starters: starters)
    }

    private func okStore() -> FakeVaultStore {
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#
        return store
    }

    func testUsingABundledStarterSendsEveryPageOfItsFolderInOneCommand() async throws {
        let starters = StarterLibrary.bundled()
        let tracker = try XCTUnwrap(starters.first { $0.id == "Job tracker" })
        let store = okStore()
        let made = await model(store, starters: starters).use(.starter("Job tracker"))
        XCTAssertEqual(made, "new-id_1")
        XCTAssertEqual(store.executedRequests.count, 1)
        let command = try sentCommand(store)
        XCTAssertEqual(command["type"] as? String, "page.createFromFolder")
        XCTAssertEqual(command["parentId"] as? NSNull, NSNull())
        XCTAssertNil(command["title"], "the starter's own title names the page")
        let files = try XCTUnwrap(command["files"] as? [[String: String]])
        XCTAssertEqual(files.count, 11)
        XCTAssertEqual(files.first { $0["path"] == "Job tracker.md" }?["text"], tracker.text)
        XCTAssertEqual(files.filter { $0["path"]?.hasPrefix("Templates/") == true }.count, 2)
        XCTAssertTrue(files.allSatisfy { !($0["text"] ?? "").isEmpty })
        // every starter of the app goes through the same command
        for starter in starters {
            let store = okStore()
            let page = await model(store, starters: starters).use(.starter(starter.id))
            XCTAssertNotNil(page, starter.id)
            let files = try XCTUnwrap(try sentCommand(store)["files"] as? [[String: String]], starter.id)
            XCTAssertTrue(files.contains { $0["path"] == "\(starter.id).md" }, starter.id)
        }
    }

    func testAStarterWhoseFolderIsGoneSendsNothingAndSaysWhich() async throws {
        let directory = try temporaryDirectory()
        let gone = TemplateStarter(
            id: "Gone", title: "Gone", icon: nil, isDatabase: false, folder: directory.appendingPathComponent("Gone"), category: "Work",
            summary: "x", body: "", text: ""
        )
        let store = okStore()
        let model = model(store, starters: [gone])
        model.selection = .starter("Gone")
        let made = await model.use(.starter("Gone"))
        XCTAssertNil(made)
        XCTAssertTrue(store.executedRequests.isEmpty, "nothing is sent for a folder that cannot be read")
        XCTAssertTrue(model.errorMessage?.contains("Gone") == true, model.errorMessage ?? "no message")
        XCTAssertEqual(model.selection, .starter("Gone"), "the preview stays open")
        // a starter made without a folder never reads the filesystem root
        let lost = TemplateStarter(id: "Lost", title: "Lost", icon: nil, isDatabase: false, summary: "x", body: "", text: "")
        let none = await self.model(store, starters: [lost]).use(.starter("Lost"))
        XCTAssertNil(none)
        XCTAssertTrue(store.executedRequests.isEmpty)
    }

    func testARefusedStarterShowsTheCoresMessageAndKeepsThePreview() async throws {
        let starters = StarterLibrary.bundled()
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"the vault lock stayed held"}"#
        let model = model(store, starters: starters)
        model.selection = .starter("Goal tracker")
        let made = await model.use(.starter("Goal tracker"))
        XCTAssertNil(made)
        XCTAssertEqual(model.errorMessage, "the vault lock stayed held")
        XCTAssertEqual(model.selection, .starter("Goal tracker"))
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? { indices.contains(index) ? self[index] : nil }
}
