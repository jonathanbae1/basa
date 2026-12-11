import AppKit
import WebKit
import XCTest
@testable import Basa

// The template picker: the model's groups, keys, use and temporary-vault lifecycle, and the guarantee that
// a preview only reads. The real editor is in TemplatePreviewWebTests.

// MARK: - Doubles

/// A store whose every write path fails the test, and records the attempt. Reads go to a fake vault.
final class TripwireStore: VaultStore, @unchecked Sendable {
    let inner: FakeVaultStore
    private let lock = NSLock()
    private var recorded: [String] = []
    /// False for the negative control, which must be able to see a write without failing itself.
    let failsTests: Bool
    private(set) var readOnlyEditing: [TripwireEditing] = []
    /// Makes `mirrorJSON` slow, so that a second request can overtake the first.
    var mirrorDelay: Duration?

    init(inner: FakeVaultStore = FakeVaultStore(), failsTests: Bool = true) {
        self.inner = inner
        self.failsTests = failsTests
    }

    var violations: [String] { lock.withLock { recorded } }

    func violate(_ what: String, file: StaticString = #filePath, line: UInt = #line) {
        lock.withLock { recorded.append(what) }
        if failsTests { XCTFail("the preview wrote: \(what)", file: file, line: line) }
    }

    var vaultRoot: URL? { inner.vaultRoot }
    func openPage(id: PageID) async throws -> any PageEditing {
        let editing = TripwireEditing(inner: try await inner.openPage(id: id), store: self)
        lock.withLock { readOnlyEditing.append(editing) }
        return editing
    }
    func execute(json: String) async -> String { violate("execute \(json)"); return "{}" }
    func storeFile(name: String, bytes: Data) async throws -> String { violate("storeFile \(name)"); return "{}" }
    func reorder(pageID: PageID, newIndex: UInt32) async throws -> String { violate("reorder \(pageID)"); return "{}" }
    func today(localDate: String) async throws -> DailyNote { violate("today \(localDate)"); throw VaultStoreError.writeRefused(message: "tripwire") }
    func restore(_ id: PageID, to revision: Revision) async throws -> Revision { violate("restore \(id)"); return revision }
    func revert(_ id: PageID, old: Revision?, new: Revision) async throws -> RevertResult { violate("revert \(id)"); return RevertResult(written: new, against: new) }
    func embedHtml(pageID: PageID, anchor: String?) async -> String? { await inner.embedHtml(pageID: pageID, anchor: anchor) }
    func watching() async -> Bool { await inner.watching() }
    func pageTree() async throws -> [PageNode] { try await inner.pageTree() }
    func readPage(id: PageID) async throws -> PageContent { try await inner.readPage(id: id) }
    func mirrorJSON() async throws -> String {
        if let mirrorDelay { try await Task.sleep(for: mirrorDelay) }
        return try await inner.mirrorJSON()
    }
    func search(_ query: String, limit: Int) async throws -> [SearchHit] { try await inner.search(query, limit: limit) }
    func backlinks(of id: PageID) async throws -> [Backlink] { try await inner.backlinks(of: id) }
    func graph(options: GraphOptions) async throws -> GraphSnapshot { try await inner.graph(options: options) }
    func indexGeneration() async throws -> UInt64 { try await inner.indexGeneration() }
    func tags() async throws -> [TagSummary] { try await inner.tags() }
    func pages(withTag tag: String) async throws -> [PageRef] { try await inner.pages(withTag: tag) }
    func tasks() async throws -> [TaskItem] { try await inner.tasks() }
    func favorites() async throws -> [PageRef] { try await inner.favorites() }
    func trash() async throws -> [TrashedPage] { try await inner.trash() }
    func files() async throws -> [VaultFile] { try await inner.files() }
    func exportMarkdown(pageID: PageID, to directory: URL) async throws -> URL { try await inner.exportMarkdown(pageID: pageID, to: directory) }
    func pageMarkdown(pageID: PageID) async throws -> String { try await inner.pageMarkdown(pageID: pageID) }
    func versions(of id: PageID) async throws -> [PageVersion] { try await inner.versions(of: id) }
    func diff(of id: PageID, from: Revision?, to: Revision?) async throws -> PageDiff { try await inner.diff(of: id, from: from, to: to) }
    func agentChanges(since: Date) async -> [AgentChange] { await inner.agentChanges(since: since) }
    func changes() -> AsyncStream<VaultChange> { inner.changes() }
}

/// The page session of a tripwire store: `load` reads, everything else is a write path.
final class TripwireEditing: PageEditing, @unchecked Sendable {
    let inner: any PageEditing
    unowned let store: TripwireStore
    init(inner: any PageEditing, store: TripwireStore) {
        self.inner = inner
        self.store = store
    }
    func load() async throws -> String { try await inner.load() }
    func write(json: String) async -> [String] { store.violate("page write"); return [] }
    func externalChange() async -> String? { store.violate("externalChange"); return nil }
    func patchResult(toRevision: String, applied: Bool) async { store.violate("patchResult") }
    func refreshConflictCopy(copy: String, docJSON: String) async throws { store.violate("refreshConflictCopy") }
    func keepMine(copy: String) async throws -> String { store.violate("keepMine"); return "{}" }
}

/// What the opener of a temporary vault saw, from any thread.
final class OpenRecorder: @unchecked Sendable {
    private let lock = NSLock()
    private var entries: [(vault: URL, state: URL, vaultExisted: Bool, stateExisted: Bool, copiedFiles: [String])] = []

    func record(vault: URL, state: URL) {
        let files = FileManager.default
        let copied = ((try? files.subpathsOfDirectory(atPath: vault.path)) ?? []).sorted()
        lock.withLock { entries.append((vault, state, files.fileExists(atPath: vault.path), files.fileExists(atPath: state.path), copied)) }
    }

    var opened: [(vault: URL, state: URL, vaultExisted: Bool, stateExisted: Bool, copiedFiles: [String])] { lock.withLock { entries } }
}

// MARK: - Fixtures

@MainActor
class TemplatePickerTestCase: XCTestCase {
    /// Stands in for the app bundle's `Starters` folder.
    var bundle: URL!
    /// Where the previews put their temporary vaults.
    var scratch: URL!

    override func setUp() async throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent("picker-tests-\(UUID().uuidString)")
        bundle = base.appendingPathComponent("Starters", isDirectory: true)
        scratch = base.appendingPathComponent("scratch", isDirectory: true)
        try FileManager.default.createDirectory(at: bundle, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: bundle.deletingLastPathComponent())
    }

    /// A starter folder as the contract describes it: the root page, a row under the folder named like it, `starter.json`.
    @discardableResult
    func makeStarterFolder(_ name: String, category: String = "Personal") throws -> URL {
        let folder = bundle.appendingPathComponent(name, isDirectory: true)
        let rows = folder.appendingPathComponent(name, isDirectory: true)
        try FileManager.default.createDirectory(at: rows, withIntermediateDirectories: true)
        try """
        ---
        id: root-\(name.replacingOccurrences(of: " ", with: "-"))
        title: "\(name)"
        icon: "📚"
        kind: database
        database:
          description: "Books to read."
          properties:
            - id: author
              name: "Author"
              type: text
            - id: status
              name: "Status"
              type: select
              options:
                - {id: to-read, name: "To read", color: gray}
                - {id: reading, name: "Reading", color: blue}
          views:
            - id: all
              name: "All"
              type: table
              properties: [author, status]
            - id: shelf
              name: "By status"
              type: board
              groupBy: status
              properties: [author]
        ---
        """.write(to: folder.appendingPathComponent(name + ".md"), atomically: true, encoding: .utf8)
        try """
        ---
        id: row-dune
        "Author": "Frank Herbert"
        "Status": "Reading"
        ---
        A book about a desert planet.
        """.write(to: rows.appendingPathComponent("Dune.md"), atomically: true, encoding: .utf8)
        try """
        ---
        id: row-emma
        "Author": "Jane Austen"
        "Status": "To read"
        ---
        """.write(to: rows.appendingPathComponent("Emma.md"), atomically: true, encoding: .utf8)
        try #"{ "category": "\#(category)", "summary": "Books to read.", "order": 1 }"#
            .write(to: folder.appendingPathComponent("starter.json"), atomically: true, encoding: .utf8)
        return folder
    }

    /// A starter whose row and row template carry placeholders: the row's date is nine days ago, and the database has a view that
    /// keeps the last month and a calendar on that date.
    @discardableResult
    func makeDatedStarter(_ name: String) throws -> URL {
        let folder = bundle.appendingPathComponent(name, isDirectory: true)
        let rows = folder.appendingPathComponent(name, isDirectory: true)
        let templates = folder.appendingPathComponent("Templates", isDirectory: true)
        for directory in [rows, templates] { try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true) }
        try """
        ---
        title: "\(name)"
        icon: "💰"
        kind: database
        database:
          description: "Money in and out."
          properties:
            - {id: "amount", name: "Amount", type: "number"}
            - {id: "date", name: "Date", type: "date", dateFormat: "MMM D"}
          views:
            - {id: "month", name: "Last month", type: "table", filters: [{id: "f1", prop: "date", op: "gte", relative: "monthAgo"}], properties: ["amount", "date"]}
            - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "date"}
        ---
        """.write(to: folder.appendingPathComponent(name + ".md"), atomically: true, encoding: .utf8)
        try """
        ---
        Amount: 3200
        Date: "{{date-9}}"
        ---
        Monthly pay.
        """.write(to: rows.appendingPathComponent("Paycheck.md"), atomically: true, encoding: .utf8)
        try """
        ---
        templateFor: "\(name).md"
        Date: "{{date}}"
        ---
        - [ ] Check the amount
        """.write(to: templates.appendingPathComponent("Monthly bill.md"), atomically: true, encoding: .utf8)
        try #"{ "category": "Personal", "summary": "Money in and out.", "order": 1 }"#
            .write(to: folder.appendingPathComponent("starter.json"), atomically: true, encoding: .utf8)
        return folder
    }

    func realOpener() -> PreviewStoreOpener {
        { vault, state in try await FFIVaultStore.open(path: vault.path, stateRoot: state.path) }
    }

    /// Opens an empty vault the way the preview does, for the vault a starter is used in.
    func emptyVault(_ name: String) async throws -> (store: FFIVaultStore, root: URL) {
        let root = scratch.appendingPathComponent(name, isDirectory: true)
        try FileManager.default.createDirectory(at: root.appendingPathComponent("vault"), withIntermediateDirectories: true)
        let store = try await FFIVaultStore.open(path: root.appendingPathComponent("vault").path, stateRoot: root.appendingPathComponent("state").path)
        return (store, root.appendingPathComponent("vault"))
    }

    func entries(_ store: any VaultStore) async throws -> [[String: Any]] {
        let json = try await store.mirrorJSON()
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [[String: Any]])
    }

    /// The date `{{date-9}}` fills on `now`, in the local time zone.
    func nineDaysAgo(_ now: Date) -> String {
        let formatter = DateFormatter()
        formatter.dateFormat = "yyyy-MM-dd"
        formatter.locale = Locale(identifier: "en_US_POSIX")
        return formatter.string(from: Calendar.current.date(byAdding: .day, value: -9, to: now)!)
    }

    func starter(_ name: String, category: String = "Personal", folder: URL? = nil, isDatabase: Bool = true) -> TemplateStarter {
        TemplateStarter(
            id: name, title: name, icon: "📚", isDatabase: isDatabase, folder: folder ?? bundle.appendingPathComponent(name, isDirectory: true),
            category: category, summary: "", body: "", text: ""
        )
    }

    /// Every file under `root` with its size and modification time, to tell whether anything changed.
    func listing(_ root: URL) -> [String] {
        let files = FileManager.default
        return ((try? files.subpathsOfDirectory(atPath: root.path)) ?? []).sorted().map { path in
            let attributes = (try? files.attributesOfItem(atPath: root.appendingPathComponent(path).path)) ?? [:]
            return "\(path) \(attributes[.size] ?? 0) \((attributes[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0)"
        }
    }

    func previewDirectories() -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: scratch.path)) ?? []).filter { $0.hasPrefix(PreviewVault.directoryPrefix) }.sorted()
    }

    func waitUntil(_ seconds: Double = 5, _ condition: @escaping () -> Bool) async {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if condition() { return }
            try? await Task.sleep(for: .milliseconds(10))
        }
    }

    func templatesModel(starters: [TemplateStarter], mirror: String = "[]") -> TemplatesModel {
        TemplatesModel(
            index: { mirror }, markdown: { _ in "" },
            commands: PageCommands(store: FakeVaultStore(), now: { Date() }, makeID: { "id" }), starters: starters
        )
    }

    static let okResult = #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#

    /// The commands of a preview over a fake store: the root page the starter makes is `root-<name>`, which the fake has.
    func fakeCommands(_ name: String) -> (any VaultStore) -> PageCommands {
        { PageCommands(store: $0, now: { Date() }, makeID: { "root-" + name }) }
    }

    static func loadPage(_ id: String, readOnly: Bool = false) -> String {
        TestJSON.string([
            "type": "loadPage", "pageId": id, "revision": "r1", "doc": ["type": "doc", "content": [Any]()],
            "readOnly": readOnly, "generation": 7,
        ])
    }

    /// A fake vault with a root page named like the starter's file and one row under it, each openable.
    func fakeVault(root: String, rowTitle: String = "Dune") -> FakeVaultStore {
        let store = FakeVaultStore(pages: [
            .init(id: "root-" + root, parentID: nil, path: root + ".md", title: root, kind: .database),
            .init(id: "row-" + root, parentID: "root-" + root, path: root + "/" + rowTitle + ".md", title: rowTitle),
        ])
        store.commandResult = Self.okResult
        store.editingSessions["root-" + root] = FakePageEditing(load: .success(Self.loadPage("root-" + root)))
        store.editingSessions["row-" + root] = FakePageEditing(load: .success(Self.loadPage("row-" + root)))
        return store
    }

    func fakeHost(link: FakeLink, router: BridgeRouter? = nil, preferences: [String: Any] = ["font": "serif"]) -> TemplatePreviewHost {
        TemplatePreviewHost(link: link, router: router ?? BridgeRouter(), assets: { _ in }, preferences: { preferences })
    }
}

// MARK: - Model

@MainActor
final class TemplatePickerTests: TemplatePickerTestCase {
    private let mirror = """
    [
      {"id":"tpls","title":"Templates","parent":null,"kind":"templates","extra":{},"database":null,"trashedAt":null},
      {"id":"daily","title":"Daily","icon":"📅","parent":"tpls","kind":"page","extra":{},"database":null,"trashedAt":null},
      {"id":"db","title":"Tracker","icon":"💼","parent":null,"kind":"database","extra":{},"database":{"properties":[],"views":[],"defaultTemplate":"call"},"trashedAt":null},
      {"id":"app","title":"Application","parent":"tpls","kind":"page","extra":{"templateFor":"db"},"database":null,"trashedAt":null},
      {"id":"call","title":"Call","parent":"tpls","kind":"page","extra":{"templateFor":"db"},"database":null,"trashedAt":null}
    ]
    """

    private func picker(
        starters: [TemplateStarter] = [], mirror: String? = nil, store: (any VaultStore)? = nil, host: TemplatePreviewHost? = nil,
        onUse: @escaping (TemplateChoice) -> Void = { _ in }
    ) async -> TemplatePickerModel {
        let templates = templatesModel(starters: starters, mirror: mirror ?? self.mirror)
        await templates.reload()
        let link = FakeLink()
        let model = TemplatePickerModel(
            templates: templates, store: store ?? FakeVaultStore(),
            openStarter: { _ in throw VaultStoreError.internalFailure(message: "not used") },
            makeHost: { host ?? self.fakeHost(link: link) }, onUse: onUse
        )
        return model
    }

    // MARK: Groups

    func testTheListGroupsTheVaultThenEachDatabaseThenTheStartersByCategory() async {
        let starters = [
            starter("Meeting notes", category: "Work", isDatabase: false), starter("Habit tracker", category: "Personal"),
            starter("Job tracker", category: "Work"), starter("Syllabus", category: "School", isDatabase: false),
        ]
        let model = await picker(starters: starters)
        XCTAssertEqual(model.groups.map(\.title), ["In this vault", "Rows of Tracker", "Personal", "Work", "School"])
        XCTAssertEqual(model.groups[0].entries.map(\.choice), [.vault("daily")])
        XCTAssertEqual(model.groups[1].entries.map(\.title), ["Application", "Call"])
        XCTAssertEqual(model.groups[1].entries.map(\.badge), [nil, "Default"], "the template New uses is marked")
        XCTAssertEqual(model.groups[2].entries.map(\.choice), [.starter("Habit tracker")])
        XCTAssertEqual(model.groups[3].entries.map(\.choice), [.starter("Meeting notes"), .starter("Job tracker")], "a category keeps the starters' order")
        XCTAssertEqual(model.groups[3].entries.map(\.badge), [nil, "Database"])
        XCTAssertEqual(model.entries.count, 7)
    }

    func testCategoriesFollowTheFixedOrderThenOthersThenAStarterWithoutOne() {
        let groups = StarterCategories.groups([
            starter("a", category: ""), starter("b", category: "Zeta"), starter("c", category: "Home"), starter("d", category: "Work"),
            starter("e", category: "Personal"), starter("f", category: "Creative"), starter("g", category: "School"), starter("h", category: "Alpha"),
        ])
        XCTAssertEqual(groups.map(\.category), ["Personal", "Work", "School", "Creative", "Home", "Alpha", "Zeta", "Other"])
        // negative control: an alphabetical order, which a sort by name would give, is not this one
        XCTAssertNotEqual(groups.map(\.category), groups.map(\.category).sorted())
        XCTAssertEqual(groups.last?.starters.map(\.id), ["a"])
    }

    func testAVaultWithoutTemplatesListsOnlyTheStarters() async {
        let model = await picker(starters: [starter("Reading list")], mirror: "[]")
        XCTAssertEqual(model.groups.map(\.title), ["Personal"])
    }

    // MARK: Keys

    func testTheKeysAreUpDownReturnAndEscapeWithoutCommandControlOrOption() {
        XCTAssertEqual(TemplatePickerKey.command(keyCode: 126, modifiers: []), .previous)
        XCTAssertEqual(TemplatePickerKey.command(keyCode: 125, modifiers: []), .next)
        XCTAssertEqual(TemplatePickerKey.command(keyCode: 36, modifiers: []), .use)
        XCTAssertEqual(TemplatePickerKey.command(keyCode: 76, modifiers: []), .use)
        XCTAssertEqual(TemplatePickerKey.command(keyCode: 53, modifiers: []), .close)
        XCTAssertEqual(TemplatePickerKey.command(keyCode: 125, modifiers: [.shift]), .next)
        // negative controls: other keys and shortcuts belong to the system
        XCTAssertNil(TemplatePickerKey.command(keyCode: 0, modifiers: []))
        XCTAssertNil(TemplatePickerKey.command(keyCode: 36, modifiers: [.command]))
        XCTAssertNil(TemplatePickerKey.command(keyCode: 125, modifiers: [.option]))
        XCTAssertNil(TemplatePickerKey.command(keyCode: 53, modifiers: [.control]))
    }

    /// A view the list stands for: it can take the focus.
    private final class FocusableView: NSView {
        override var acceptsFirstResponder: Bool { true }
    }

    func testTheKeysAreThePagesWhileThePreviewHasTheFocusAndThePickersOtherwise() {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let content = NSView(frame: window.contentLayoutRect)
        let list = FocusableView(frame: NSRect(x: 0, y: 0, width: 200, height: 400))
        let web = WKWebView(frame: NSRect(x: 200, y: 0, width: 400, height: 400), configuration: WKWebViewConfiguration())
        let inner = FocusableView(frame: NSRect(x: 0, y: 0, width: 10, height: 10))
        web.addSubview(inner)
        content.addSubview(list)
        content.addSubview(web)
        window.contentView = content
        defer { window.close() }

        XCTAssertTrue(window.makeFirstResponder(list))
        for key in [TemplatePickerKey.previous, .next, .use, .close] {
            XCTAssertTrue(TemplatePickerKey.isTaken(firstResponder: window.firstResponder, webView: web), "\(key) with the list focused")
        }
        XCTAssertTrue(window.makeFirstResponder(web))
        XCTAssertFalse(TemplatePickerKey.isTaken(firstResponder: window.firstResponder, webView: web), "the web view has the focus: the keys are the page's")
        XCTAssertTrue(window.makeFirstResponder(inner))
        XCTAssertFalse(TemplatePickerKey.isTaken(firstResponder: window.firstResponder, webView: web), "a view inside the web view counts as the web view")
        // no web view yet, or nothing focused: the picker's
        XCTAssertTrue(TemplatePickerKey.isTaken(firstResponder: inner, webView: nil))
        XCTAssertTrue(TemplatePickerKey.isTaken(firstResponder: nil, webView: web))
    }

    func testTheArrowKeysMoveThroughTheListAndStopAtItsEnds() async {
        let model = await picker(starters: [starter("Reading list"), starter("Syllabus", category: "School")])
        let order = model.entries.map(\.choice)
        XCTAssertEqual(order, [.vault("daily"), .vault("app"), .vault("call"), .starter("Reading list"), .starter("Syllabus")])
        XCTAssertNil(model.selection)
        model.move(.next)
        XCTAssertEqual(model.selection, order[0], "the first Down selects the first entry")
        for expected in order.dropFirst() {
            model.move(.next)
            XCTAssertEqual(model.selection, expected)
        }
        model.move(.next)
        XCTAssertEqual(model.selection, order.last, "Down at the end stays")
        model.move(.previous)
        XCTAssertEqual(model.selection, order[3])
        for _ in 0..<10 { model.move(.previous) }
        XCTAssertEqual(model.selection, order[0], "Up at the top stays")
        await model.shutdown()
    }

    func testUpWithNothingSelectedSelectsTheLastEntryAndAnEmptyListMovesNowhere() async {
        let model = await picker(starters: [starter("Reading list")])
        model.move(.previous)
        XCTAssertEqual(model.selection, .starter("Reading list"))
        await model.shutdown()
        let empty = await picker(mirror: "[]")
        empty.move(.next)
        XCTAssertNil(empty.selection)
    }

    // MARK: Use and close

    func testReturnUsesTheSelectedTemplateAndNothingWithoutOne() async {
        var used: [TemplateChoice] = []
        let model = await picker(starters: [starter("Reading list")], onUse: { used.append($0) })
        XCTAssertTrue(model.handle(.use))
        XCTAssertEqual(used, [], "nothing selected, nothing used")
        model.select(.vault("app"))
        model.handle(.use)
        XCTAssertEqual(used, [.vault("app")])
        XCTAssertEqual(model.selection, .vault("app"), "the choice stays until the gallery has made the page")
        await model.shutdown()
    }

    func testEscapeClearsTheSelectionWhichClosesTheSheet() async {
        let model = await picker(starters: [starter("Reading list")])
        model.select(.vault("daily"))
        XCTAssertNotNil(model.selection)
        model.handle(.close)
        XCTAssertNil(model.selection)
        await model.shutdown()
    }

    func testTheDetailNamesTheTemplateAndWhatItMakes() async {
        let model = await picker(starters: [starter("Reading list")])
        XCTAssertNil(model.detail)
        model.select(.vault("app"))
        XCTAssertEqual(model.detail?.title, "Application")
        XCTAssertEqual(model.detail?.kind, "Makes a row of Tracker")
        model.select(.vault("daily"))
        XCTAssertEqual(model.detail?.kind, "Makes a page")
        model.select(.starter("Reading list"))
        XCTAssertEqual(model.detail?.kind, "Database with its views")
        await model.shutdown()
    }

    // MARK: Lifecycle of the temporary vault

    private func lifecyclePicker(
        _ names: [String], recorder: OpenRecorder, link: FakeLink? = nil, stores: [String: FakeVaultStore] = [:],
        fail: Set<String> = []
    ) async throws -> (TemplatePickerModel, FakeLink) {
        var starters: [TemplateStarter] = []
        var made: [String: FakeVaultStore] = [:]
        for name in names {
            try makeStarterFolder(name)
            starters.append(starter(name))
            made[name] = stores[name] ?? fakeVault(root: name)
        }
        let vaults = made
        let templates = templatesModel(starters: starters)
        let link = link ?? FakeLink()
        let host = fakeHost(link: link)
        let scratch = scratch!
        let model = TemplatePickerModel(
            templates: templates, store: FakeVaultStore(),
            openStarter: { starter in
                try await PreviewVault.open(folder: starter.folder, name: starter.id, in: scratch, commands: self.fakeCommands(starter.id)) { vault, state in
                    recorder.record(vault: vault, state: state)
                    if fail.contains(starter.id) { throw VaultStoreError.internalFailure(message: "cannot open") }
                    return vaults[starter.id] ?? FakeVaultStore()
                }
            },
            makeHost: { host }, onUse: { _ in }
        )
        return (model, link)
    }

    func testASelectedStarterIsCopiedOpenedAndDrawnAndTheBundleIsUntouched() async throws {
        let recorder = OpenRecorder()
        let store = fakeVault(root: "Reading list")
        let stores = ["Reading list": store]
        let (picker, link) = try await lifecyclePicker(["Reading list"], recorder: recorder, stores: stores)
        let before = listing(bundle)
        picker.select(.starter("Reading list"))
        await picker.settled()

        let opened = try XCTUnwrap(recorder.opened.first)
        XCTAssertTrue(opened.vaultExisted && opened.stateExisted, "both directories exist when the core opens the copy")
        XCTAssertEqual(opened.copiedFiles, [], "the core opens an empty vault: the starter is instantiated in it, not copied")
        let sent = try XCTUnwrap(stores["Reading list"]?.executedRequests.first)
        let command = try XCTUnwrap((JSONSerialization.jsonObject(with: Data(sent.utf8)) as? [String: Any])?["commands"] as? [[String: Any]])
        XCTAssertEqual(command.count, 1)
        XCTAssertEqual(command[0]["type"] as? String, "page.createFromFolder", "the same command Use sends")
        XCTAssertEqual((command[0]["files"] as? [[String: Any]])?.compactMap { $0["path"] as? String },
                       ["Reading list.md", "Reading list/Dune.md", "Reading list/Emma.md"], "the pages of the folder, not starter.json")
        XCTAssertNotNil(command[0]["tzOffsetMinutes"], "the placeholders are filled for the local day")
        XCTAssertEqual(opened.vault.deletingLastPathComponent(), opened.state.deletingLastPathComponent(), "one directory holds both")
        XCTAssertFalse(opened.state.path.hasPrefix(opened.vault.path), "the state is not inside the vault")
        XCTAssertTrue(opened.vault.path.hasPrefix(scratch.path))
        XCTAssertEqual(previewDirectories().count, 1)
        XCTAssertEqual(listing(bundle), before, "the bundle is never written to")
        XCTAssertEqual(link.delivered.compactMap { $0["type"] as? String }, ["mirror", "loadPage"])
        XCTAssertEqual(link.delivered.last?["pageId"] as? String, "root-Reading list")
        XCTAssertNotNil(picker.previewVault)
        await picker.shutdown()
    }

    func testTheCopyIsDeletedWhenTheSelectionChangesToAnotherStarter() async throws {
        let recorder = OpenRecorder()
        let (picker, _) = try await lifecyclePicker(["A", "B"], recorder: recorder)
        picker.select(.starter("A"))
        await picker.settled()
        let first = try XCTUnwrap(picker.previewVault).directory
        XCTAssertTrue(FileManager.default.fileExists(atPath: first.path))

        picker.select(.starter("B"))
        await picker.settled()
        XCTAssertFalse(FileManager.default.fileExists(atPath: first.path), "the first copy is gone")
        let second = try XCTUnwrap(picker.previewVault).directory
        XCTAssertNotEqual(first, second)
        XCTAssertEqual(previewDirectories(), [second.lastPathComponent], "exactly one temporary vault exists")
        await picker.shutdown()
    }

    func testTheCopyIsDeletedWhenTheSelectionMovesToATemplateOfTheVaultAndWhenThePickerCloses() async throws {
        let recorder = OpenRecorder()
        let (picker, _) = try await lifecyclePicker(["A"], recorder: recorder)
        picker.select(.starter("A"))
        await picker.settled()
        XCTAssertEqual(previewDirectories().count, 1)
        // a template of the vault is drawn from the open vault: no copy at all
        picker.select(.vault("nothing"))
        await picker.settled()
        XCTAssertEqual(previewDirectories(), [])
        XCTAssertNil(picker.previewVault)

        picker.select(.starter("A"))
        await picker.settled()
        XCTAssertEqual(previewDirectories().count, 1)
        picker.select(nil)
        await picker.settled()
        XCTAssertEqual(previewDirectories(), [], "closing the sheet deletes the copy")
        XCTAssertEqual(recorder.opened.count, 2)
    }

    func testShuttingTheGalleryDownDeletesTheCopyAndDropsTheWebHost() async throws {
        let recorder = OpenRecorder()
        let (picker, _) = try await lifecyclePicker(["A"], recorder: recorder)
        picker.prepare()
        XCTAssertNotNil(picker.host)
        picker.select(.starter("A"))
        await picker.settled()
        XCTAssertEqual(previewDirectories().count, 1)
        await picker.shutdown()
        XCTAssertEqual(previewDirectories(), [])
        XCTAssertNil(picker.host)
        XCTAssertNil(picker.templates.selection, "the sheet closes with the gallery")
    }

    func testChoosingFastLeavesOnlyTheLastCopy() async throws {
        let recorder = OpenRecorder()
        let (picker, _) = try await lifecyclePicker(["A", "B", "C", "D"], recorder: recorder)
        for name in ["A", "B", "C", "D"] { picker.select(.starter(name)) }
        await picker.settled()
        XCTAssertEqual(previewDirectories().count, 1)
        XCTAssertEqual(picker.previewVault?.directory.lastPathComponent, previewDirectories().first)
        XCTAssertEqual(recorder.opened.last.map { $0.vault.lastPathComponent }, "vault")
        XCTAssertEqual(picker.templates.selectedStarter?.id, "D")
        await picker.shutdown()
        XCTAssertEqual(previewDirectories(), [], "nothing leaks from the ones skipped")
    }

    func testAStarterThatCannotBeOpenedSaysSoAndLeavesNothingBehind() async throws {
        let recorder = OpenRecorder()
        let (picker, _) = try await lifecyclePicker(["A"], recorder: recorder, fail: ["A"])
        picker.select(.starter("A"))
        await picker.settled()
        XCTAssertEqual(recorder.opened.count, 1, "the core was asked")
        XCTAssertEqual(previewDirectories(), [], "the failed copy was deleted")
        XCTAssertNotNil(picker.failure)
        // and the next choice shows nothing of it
        picker.select(nil)
        await picker.settled()
        XCTAssertNil(picker.failure)
    }

    func testAStarterWithoutAFolderOnDiskSaysSoInsteadOfShowingNothing() async throws {
        let templates = templatesModel(starters: [starter("Ghost")])
        let scratch = scratch!
        let model = TemplatePickerModel(
            templates: templates, store: FakeVaultStore(),
            openStarter: { starter in
                try await PreviewVault.open(folder: starter.folder, name: starter.id, in: scratch) { _, _ in FakeVaultStore() }
            },
            makeHost: { self.fakeHost(link: FakeLink()) }, onUse: { _ in }
        )
        model.select(.starter("Ghost"))
        await model.settled()
        XCTAssertNotNil(model.failure)
        XCTAssertEqual(previewDirectories(), [])
        await model.shutdown()
    }

    func testAStarterTheCoreRefusesIsReportedAndDeleted() async throws {
        let recorder = OpenRecorder()
        let refusing = FakeVaultStore(pages: [])
        refusing.commandResult = #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"The starter is not valid."}"#
        let (picker, _) = try await lifecyclePicker(["A"], recorder: recorder, stores: ["A": refusing])
        picker.select(.starter("A"))
        await picker.settled()
        XCTAssertNotNil(picker.failure)
        XCTAssertEqual(previewDirectories(), [])
    }

    func testNegativeControlACopyThatIsNotClosedStaysOnDisk() async throws {
        // the leak checks above would pass vacuously if `previewDirectories` never saw a directory
        try makeStarterFolder("Leak")
        let leakStore = fakeVault(root: "Leak")
        let vault = try await PreviewVault.open(folder: bundle.appendingPathComponent("Leak"), name: "Leak", in: scratch, commands: fakeCommands("Leak")) { _, _ in
            leakStore
        }
        XCTAssertEqual(previewDirectories().count, 1)
        XCTAssertTrue(vault.isOpen)
        await vault.close()
        XCTAssertEqual(previewDirectories(), [])
        XCTAssertFalse(vault.isOpen)
        await vault.close()  // closing again is harmless
    }
}

// MARK: - Host

@MainActor
final class TemplatePreviewHostTests: TemplatePickerTestCase {
    private let root = "root-Reading list"
    private let row = "row-Reading list"

    private func content(_ store: any VaultStore, root: String? = nil, vaultRoot: URL? = nil) -> TemplatePreviewContent {
        TemplatePreviewContent(store: store, root: root ?? self.root, vaultRoot: vaultRoot)
    }

    private func route(_ router: BridgeRouter, _ type: String, _ fields: [String: Any] = [:]) async throws -> Any? {
        try await router.route(["type": type].merging(fields) { _, new in new })
    }

    // MARK: Read-only

    func testAPreviewSessionSendsNoWriteOrFlushToAnyStore() async throws {
        let store = TripwireStore(inner: fakeVault(root: "Reading list"))
        let link = FakeLink()
        let router = BridgeRouter()
        let host = fakeHost(link: link, router: router)

        await host.present(content(store))
        XCTAssertEqual(host.phase, .loading)
        // everything an editor can send while a page is shown
        _ = try await route(router, "write", ["requestId": "w1", "pageId": root, "baseRevision": "r1", "blocks": [Any]()])
        _ = try await route(router, "execute", ["commandId": "c1", "commands": [["type": "page.rename", "id": root, "title": "x"]], "bases": [String: String]()])
        _ = try await route(router, "storeFiles", ["files": [["name": "a.png", "data": "AA=="]]])
        _ = try await route(router, "fetchImage", ["url": "https://example.com/a.png"])
        _ = try await route(router, "titleDraft", ["pageId": root, "title": "draft"])
        _ = try await route(router, "conflictState", ["pageId": root, "doc": [String: Any]()])
        _ = try await route(router, "resync", ["pageId": root])
        _ = try await route(router, "dialog", ["kind": "confirm"])
        _ = try await route(router, "openToday", ["date": "2026-11-15"])
        _ = try await route(router, "openTag", ["tag": "x"])
        _ = try await route(router, "preferences", ["operation": "set", "patch": ["font": "mono"]])
        _ = try await route(router, "propertyTypes", ["operation": "write", "types": ["a": "b"]])
        _ = try await route(router, "openPage", ["pageId": row])
        await host.back()
        await host.open(row)
        await host.go(toTrail: 0)
        await waitUntil { link.count("ack") == 1 && link.count("commandResult") == 1 }
        host.unload()

        XCTAssertEqual(store.violations, [], "no write path of the store was used")
        XCTAssertEqual(link.count("flush"), 0, "a preview is never flushed")
        XCTAssertEqual(Set(link.types()), ["ack", "commandResult"], "the host sent the editor nothing but the answers to a write and a batch")
        XCTAssertEqual(Set(link.delivered.compactMap { $0["type"] as? String }), ["mirror", "loadPage"])
        XCTAssertTrue(link.delivered.filter { $0["type"] as? String == "loadPage" }.allSatisfy { $0["readOnly"] as? Bool == true })
        let ack = try XCTUnwrap(link.sent.first { $0["type"] as? String == "ack" })
        XCTAssertEqual(ack["requestId"] as? String, "w1")
        XCTAssertEqual(ack["ok"] as? Bool, false)
        XCTAssertEqual(ack["code"] as? String, "read_only")
        let result = try XCTUnwrap(link.sent.first { $0["type"] as? String == "commandResult" })
        XCTAssertEqual(result["commandId"] as? String, "c1")
        XCTAssertEqual(result["ok"] as? Bool, false)
    }

    func testNegativeControlTheTripwireSeesAHostThatForwardsAWrite() async throws {
        // the test above would pass vacuously if the tripwire could not fire; this host forwards what the editor sends
        let store = TripwireStore(inner: fakeVault(root: "Reading list"), failsTests: false)
        let link = FakeLink()
        let router = BridgeRouter()
        let host = fakeHost(link: link, router: router)
        await host.present(content(store))
        router.register("execute") { body in
            _ = await store.execute(json: "forwarded")
            return nil
        }
        router.register("storeFiles") { _ in
            _ = try await store.storeFile(name: "a.png", bytes: Data())
            return nil
        }
        _ = try await route(router, "execute", ["commandId": "c1"])
        _ = try await route(router, "storeFiles")
        let editing = try await store.openPage(id: root)
        _ = await editing.write(json: "{}")
        _ = await editing.externalChange()
        _ = try await store.reorder(pageID: root, newIndex: 0)
        XCTAssertEqual(store.violations, ["execute forwarded", "storeFile a.png", "page write", "externalChange", "reorder \(root)"])
    }

    func testALoadIsMarkedReadOnlyWhateverTheCoreSaysAndDropsConflictCopies() async throws {
        let store = fakeVault(root: "Reading list")
        store.editingSessions[root] = FakePageEditing(load: .success(TestJSON.string([
            "type": "loadPage", "pageId": root, "revision": "r1", "doc": ["type": "doc", "content": [Any]()],
            "readOnly": false, "generation": 9, "conflictCopies": ["Reading list (conflict).md"],
        ])))
        let link = FakeLink()
        let host = fakeHost(link: link)
        await host.present(content(store))
        let load = try XCTUnwrap(link.delivered.last)
        XCTAssertEqual(load["readOnly"] as? Bool, true)
        XCTAssertEqual(load["readOnlyReason"] as? String, TemplatePreviewHost.readOnlyMessage)
        XCTAssertNil(load["conflictCopies"])
        XCTAssertEqual(load["generation"] as? Int, 9, "the core's generation is kept")
        XCTAssertEqual(load["pageId"] as? String, root)
    }

    // MARK: Pages inside the preview

    func testARowOpensInsideThePreviewAndTheTrailGoesBack() async throws {
        let link = FakeLink()
        let router = BridgeRouter()
        let host = fakeHost(link: link, router: router)
        await host.present(content(fakeVault(root: "Reading list")))
        XCTAssertEqual(host.trail, [.init(id: root, title: "Reading list")])

        _ = try await route(router, "openPage", ["pageId": row])
        XCTAssertEqual(host.trail.map(\.id), [root, row])
        XCTAssertEqual(host.trail.last?.title, "Dune")
        XCTAssertEqual(link.delivered.last?["pageId"] as? String, row)

        await host.back()
        XCTAssertEqual(host.trail.map(\.id), [root])
        XCTAssertEqual(link.delivered.last?["pageId"] as? String, root)

        // opening a page of the trail goes back to it; negative controls: the open page, an unknown page and the template's
        // own page at the start of the trail change nothing
        _ = try await route(router, "openPage", ["pageId": row])
        let delivered = link.delivered.count
        _ = try await route(router, "openPage", ["pageId": row])
        _ = try await route(router, "openPage", ["pageId": "not-in-this-vault"])
        await host.back()
        await host.back()
        XCTAssertEqual(link.delivered.count, delivered + 1, "only the one back to the root was sent")
        XCTAssertEqual(host.trail.map(\.id), [root])
        _ = try await route(router, "openPage", ["pageId": row])
        await host.open(root)
        XCTAssertEqual(host.trail.map(\.id), [root])
    }

    func testAPageThatCannotBeReadShowsTheFailureAndKeepsTheTrail() async throws {
        let store = fakeVault(root: "Reading list")
        store.editingSessions[row] = nil
        let host = fakeHost(link: FakeLink())
        await host.present(content(store))
        await host.open(row)
        guard case .failed = host.phase else { return XCTFail("expected a failure, got \(host.phase)") }
        XCTAssertEqual(host.trail.map(\.id), [root], "the page on screen is still the root")
    }

    func testANewerRequestStopsAnOlderOneBeforeItReachesTheEditor() async throws {
        let slow = TripwireStore(inner: fakeVault(root: "A"))
        slow.mirrorDelay = .milliseconds(150)
        let quick = TripwireStore(inner: fakeVault(root: "B"))
        let link = FakeLink()
        let host = fakeHost(link: link)
        let older = Task { await host.present(content(slow, root: "root-A")) }
        try await Task.sleep(for: .milliseconds(30))
        await host.present(content(quick, root: "root-B"))
        await older.value
        XCTAssertEqual(link.delivered.compactMap { $0["pageId"] as? String }, ["root-B"], "the older request delivered nothing")
        XCTAssertEqual(host.trail.map(\.id), ["root-B"])
        host.unload()
        XCTAssertEqual(host.trail, [])
        XCTAssertEqual(host.phase, .idle)
    }

    func testPresentingTellsTheWebViewWhereTheFilesAre() async {
        var roots: [URL?] = []
        let host = TemplatePreviewHost(link: FakeLink(), router: BridgeRouter(), assets: { roots.append($0) }, preferences: { [:] })
        let folder = URL(fileURLWithPath: "/tmp/somewhere")
        await host.present(content(fakeVault(root: "Reading list"), vaultRoot: folder))
        XCTAssertEqual(roots, [folder])
    }

    // MARK: Timing

    func testTheEditorsPageRenderedEndsTheTimingOfTheRequestedPageOnly() async throws {
        let link = FakeLink()
        let router = BridgeRouter()
        let host = fakeHost(link: link, router: router)
        var frames: [PageID] = []
        host.onFrame = { page, _ in frames.append(page) }
        await host.present(content(fakeVault(root: "Reading list")))
        XCTAssertNil(host.lastFrame)

        _ = try await route(router, "pageRendered", ["pageId": "some-other-page"])
        XCTAssertNil(host.lastFrame, "a frame of another page is not ours")
        XCTAssertEqual(host.phase, .loading)

        _ = try await route(router, "pageRendered", ["pageId": root])
        let frame = try XCTUnwrap(host.lastFrame)
        XCTAssertGreaterThan(frame, .zero)
        XCTAssertEqual(host.phase, .shown)
        XCTAssertEqual(frames, [root])
        _ = try await route(router, "pageRendered", ["pageId": root])
        XCTAssertEqual(frames, [root], "a second frame of the same page is not a new first frame")
    }

    // MARK: What the editor asks for

    func testPreferencesPropertyTypesAndBacklinksAreAnsweredWithoutWriting() async throws {
        let vault = scratch.appendingPathComponent("vault-with-types")
        try FileManager.default.createDirectory(at: vault.appendingPathComponent(".basa"), withIntermediateDirectories: true)
        try #"{"types":{"Priority":"select"}}"#.write(to: vault.appendingPathComponent(".basa/property-types.json"), atomically: true, encoding: .utf8)
        let before = listing(vault)
        let router = BridgeRouter()
        let host = fakeHost(link: FakeLink(), router: router, preferences: ["font": "serif", "width": "wide"])
        await host.present(content(fakeVault(root: "Reading list"), vaultRoot: vault))

        let preferences = try await route(router, "preferences", ["operation": "get"]) as? [String: Any]
        XCTAssertEqual(preferences?["font"] as? String, "serif")
        let setReply = try await route(router, "preferences", ["operation": "set", "patch": ["font": "mono"]])
        XCTAssertNil(setReply)
        let again = try await route(router, "preferences", ["operation": "get"]) as? [String: Any]
        XCTAssertEqual(again?["font"] as? String, "serif", "a preference chosen in the preview is not kept")

        let types = try await route(router, "propertyTypes", ["operation": "read"]) as? [String: String]
        XCTAssertEqual(types, ["Priority": "select"])
        let writeReply = try await route(router, "propertyTypes", ["operation": "write", "types": ["Other": "text"]])
        XCTAssertNil(writeReply)
        XCTAssertEqual(listing(vault), before, "the property types file was not written")

        let backlinks = try await route(router, "backlinks", ["pageId": root]) as? [String: Any]
        XCTAssertEqual((backlinks?["items"] as? [Any])?.count, 0)

        // negative control: a vault without the file has no custom types, and no root has none either
        XCTAssertEqual(TemplatePreviewHost.propertyTypes(in: scratch), [:])
        XCTAssertEqual(TemplatePreviewHost.propertyTypes(in: nil), [:])
    }

    func testTitlesAreReadFromTheMirror() {
        XCTAssertEqual(TemplatePreviewHost.titles(inMirror: #"[{"id":"a","title":"A"},{"id":"b"},{"title":"no id"}]"#), ["a": "A", "b": ""])
        XCTAssertEqual(TemplatePreviewHost.titles(inMirror: "nonsense"), [:])
    }
}
