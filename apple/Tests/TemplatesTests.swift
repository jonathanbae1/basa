import AppKit
import SwiftUI
import XCTest
@testable import Basa

/// Templates: the route, the commands the shell sends, the starters of the app, the index of the vault's
/// templates, the gallery model, the New menu and the palette commands, Save as Template, and Home's button.
@MainActor
final class TemplatesTests: XCTestCase {
    private let moment = Date(timeIntervalSince1970: 1_763_000_000.5)
    private let nowMillis = 1_763_000_000_500

    private func okStore() -> FakeVaultStore {
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#
        return store
    }

    private func commands(_ store: FakeVaultStore) -> PageCommands {
        PageCommands(store: store, now: { self.moment }, makeID: { "new-id_1" })
    }

    private func sent(_ store: FakeVaultStore, at index: Int = 0, file: StaticString = #filePath, line: UInt = #line) throws -> NSDictionary {
        let request = try XCTUnwrap(
            JSONSerialization.jsonObject(with: Data(try XCTUnwrap(store.executedRequests[safe: index], file: file, line: line).utf8)) as? NSDictionary,
            file: file, line: line
        )
        XCTAssertEqual(request["type"] as? String, "execute", file: file, line: line)
        let commands = try XCTUnwrap(request["commands"] as? [NSDictionary], file: file, line: line)
        XCTAssertEqual(commands.count, 1, file: file, line: line)
        return try XCTUnwrap(commands.first, file: file, line: line)
    }

    private func settle(until done: () -> Bool = { false }) async {
        for _ in 0..<200 {
            if done() { return }
            await Task.yield()
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    private var zoneMinutes: Int { TimeZone.current.secondsFromGMT(for: moment) / 60 }

    // MARK: Route

    func testTheTemplatesRouteHasAKeyATitleAndASymbol() {
        XCTAssertEqual(Route(key: Route.templates.key), .templates)
        XCTAssertEqual(Route.templates.key, "templates")
        XCTAssertEqual(Route.templates.title, "Templates")
        XCTAssertNil(Route.templates.pageID)
        XCTAssertFalse(Route.templates.systemImage.isEmpty)
        XCTAssertNotEqual(Route.templates.key, Route.inbox.key)
    }

    func testTheGalleryGoesThroughNavigationAndTabsLikeTheOtherRoutes() async {
        let navigation = Navigation()
        navigation.show(.templates)
        for _ in 0..<20 { await Task.yield() }
        XCTAssertEqual(navigation.route, .templates)
        XCTAssertEqual(navigation.backStack, [.home])
        navigation.goBack()
        XCTAssertEqual(navigation.route, .home)
        let tabs = Tabs()
        tabs.open(route: .templates)
        XCTAssertEqual(tabs.navigation.route, .templates)
        XCTAssertEqual(Route(key: tabs.navigation.route.key), .templates)
        XCTAssertEqual(TabPath.make(route: .templates, lookup: { _ in nil }), TabPath(parents: [], title: "Templates"))
    }

    // MARK: Commands

    func testEachTemplateCommandSendsItsJSON() async throws {
        var store = okStore()
        let from = try await commands(store).createFromTemplate("tpl", under: "db", title: "Acme")
        XCTAssertEqual(from, "new-id_1")
        XCTAssertEqual(try sent(store), [
            "type": "page.createFromTemplate", "id": "new-id_1", "templateId": "tpl", "parentId": "db", "now": nowMillis,
            "tzOffsetMinutes": zoneMinutes, "title": "Acme",
        ])

        store = okStore()
        try await commands(store).createFromTemplate("tpl", under: nil)
        XCTAssertEqual(try sent(store), [
            "type": "page.createFromTemplate", "id": "new-id_1", "templateId": "tpl", "parentId": NSNull(), "now": nowMillis,
            "tzOffsetMinutes": zoneMinutes,
        ])

        store = okStore()
        try await commands(store).saveAsTemplate("page")
        XCTAssertEqual(try sent(store), ["type": "page.saveAsTemplate", "pageId": "page", "id": "new-id_1", "now": nowMillis])

        store = okStore()
        try await commands(store).saveAsTemplate("page", templateFor: "db")
        XCTAssertEqual(try sent(store), ["type": "page.saveAsTemplate", "pageId": "page", "id": "new-id_1", "now": nowMillis, "templateFor": "db"])

        store = okStore()
        let files = [StarterFile(path: "T.md", text: "---\ntitle: T\n---\nBody\n"), StarterFile(path: "T/Row.md", text: "---\nStatus: Open\n---\n")]
        try await commands(store).createFromFolder(files, under: nil)
        XCTAssertEqual(try sent(store), [
            "type": "page.createFromFolder", "id": "new-id_1", "parentId": NSNull(), "now": nowMillis,
            "files": [["path": "T.md", "text": "---\ntitle: T\n---\nBody\n"], ["path": "T/Row.md", "text": "---\nStatus: Open\n---\n"]],
            "tzOffsetMinutes": zoneMinutes,
        ])
    }

    func testANewDatabaseHasOneTableViewAndNoPropertiesBecauseTheTitleIsItsFirstColumn() async throws {
        let store = okStore()
        let id = try await commands(store).createDatabase(under: "parent")
        XCTAssertEqual(id, "new-id_1")
        XCTAssertEqual(try sent(store), [
            "type": "page.create", "id": "new-id_1", "parentId": "parent", "now": nowMillis, "title": "Untitled database",
            "kind": "database",
            "database": ["properties": [Any](), "views": [["id": "new-id_1", "name": "Table", "type": "table"]]],
        ])
    }

    func testARefusedTemplateCommandThrowsTheCoresMessage() async {
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"the page is a template already"}"#
        do {
            _ = try await commands(store).saveAsTemplate("page")
            XCTFail("expected a refusal")
        } catch {
            XCTAssertEqual(PageActions.message(for: error), "the page is a template already")
        }
    }

    // MARK: Starters

    func testAStarterIsReadFromItsFrontmatterAndBody() throws {
        let text = """
        ---
        title: "Week of {{date:MMM D}}"
        icon: "🗓️"
        kind: database
        database:
          description: 'It''s a plan'
          properties:
            - id: a
              name: "Status"
              type: select
              options:
                - {id: x, name: "Not a property", color: gray}
          views:
            - id: v
              name: "Board"
              type: board
        ---
        Body line.
        """
        let starter = try XCTUnwrap(StarterLibrary.parse(name: "Week", text: text))
        // a title with a placeholder is the page's, the card is named after the file
        XCTAssertEqual(starter.title, "Week")
        XCTAssertEqual(starter.icon, "🗓️")
        XCTAssertTrue(starter.isDatabase)
        XCTAssertEqual(starter.summary, "It's a plan")
        XCTAssertEqual(starter.properties, [.init(name: "Status", kind: "select")])
        XCTAssertEqual(starter.views, [.init(name: "Board", kind: "board")])
        XCTAssertEqual(starter.body, "Body line.")
        XCTAssertEqual(starter.text, text)
        let bare = try XCTUnwrap(StarterLibrary.parse(name: "Notes", text: "## Heading\n\nFirst **real** line.\n"))
        XCTAssertEqual(bare.title, "Notes")
        XCTAssertEqual(bare.summary, "First real line.")
        XCTAssertFalse(bare.isDatabase)
    }

    // MARK: Text of a card and a preview

    func testTheSummaryIsTheFirstLineThatSaysSomething() {
        XCTAssertEqual(TemplateText.summary(of: "# Title\n\n- [ ] \n\n**Date:** today\nmore"), "Date: today")
        XCTAssertEqual(TemplateText.summary(of: "- first item"), "• first item")
        XCTAssertEqual(TemplateText.summary(of: "- [ ] Send the notes"), "☐ Send the notes")
        XCTAssertEqual(TemplateText.summary(of: "# Only a heading\n\n"), "")
        XCTAssertEqual(TemplateText.summary(of: String(repeating: "a", count: 200)).count, 120)
        XCTAssertTrue(TemplateText.summary(of: String(repeating: "a", count: 200)).hasSuffix("…"))
    }

    func testAPreviewKeepsHeadingsAndDropsEmptyLines() {
        let lines = TemplateText.previewLines(of: "Intro\n\n## Agenda\n\n- \n- Item\n- [x] Done\n- [ ] Todo\n", limit: 10)
        XCTAssertEqual(lines.map(\.text), ["Intro", "Agenda", "• Item", "☑ Done", "☐ Todo"])
        XCTAssertEqual(lines.map(\.isHeading), [false, true, false, false, false])
        XCTAssertEqual(TemplateText.previewLines(of: "a\nb\nc\nd", limit: 2).map(\.text), ["a", "b"])
    }

    // MARK: Index of the vault's templates

    private let mirror = """
    [
      {"id":"tpls","title":"Templates","parent":null,"kind":"templates","extra":{},"database":null,"trashedAt":null},
      {"id":"daily","title":"Daily note","icon":"📅","parent":"tpls","kind":"page","extra":{},"database":null,"trashedAt":null},
      {"id":"app","title":"Application","parent":"tpls","kind":"page","extra":{"templateFor":"db","Status":"Applied"},"database":null,"trashedAt":null},
      {"id":"call","title":"Phone screen","parent":"tpls","kind":"page","extra":{"templateFor":"db"},"database":null,"trashedAt":null},
      {"id":"orphan","title":"Orphan","parent":"tpls","kind":"page","extra":{"templateFor":"gone"},"database":null,"trashedAt":null},
      {"id":"old","title":"Old","parent":"tpls","kind":"page","extra":{},"database":null,"trashedAt":1763000000000},
      {"id":"copy","title":"A database","parent":"tpls","kind":"database","extra":{},"database":{"properties":[],"views":[]},"trashedAt":null},
      {"id":"db","title":"Tracker","icon":"💼","parent":null,"kind":"database","extra":{},"database":{"properties":[],"views":[],"defaultTemplate":"call"},"trashedAt":null},
      {"id":"plain","title":"Plain","parent":null,"kind":"page","extra":{"templateFor":"db"},"database":null,"trashedAt":null}
    ]
    """

    func testTheIndexGroupsTemplatesByDatabaseAndKeepsTheOrderOfTheTemplatesPage() throws {
        let index = try TemplateIndex.parse(mirrorJSON: mirror)
        XCTAssertEqual(index.templatesPage, "tpls")
        // a template of a database that is gone is a template of a page; one in the trash is not listed; a page outside the
        // Templates page is not a template whatever it carries
        XCTAssertEqual(index.pageTemplates.map(\.id), ["daily", "orphan", "copy"])
        XCTAssertEqual(index.pageTemplates.first?.icon, "📅")
        XCTAssertEqual(index.pageTemplates.last?.isDatabase, true)
        XCTAssertEqual(index.databases.count, 1)
        let group = try XCTUnwrap(index.databases.first)
        XCTAssertEqual([group.id, group.title, group.icon, group.defaultTemplate], ["db", "Tracker", "💼", "call"])
        XCTAssertEqual(group.templates.map(\.id), ["app", "call"])
        XCTAssertEqual(index.template("call")?.templateFor, "db")
        XCTAssertEqual(index.database(of: try XCTUnwrap(index.template("app")))?.id, "db")
        XCTAssertNil(index.database(of: try XCTUnwrap(index.template("orphan"))))
        XCTAssertEqual(index.all.map(\.id), ["daily", "orphan", "copy", "app", "call"])
    }

    func testAVaultWithoutATemplatesPageHasNoTemplates() throws {
        XCTAssertEqual(try TemplateIndex.parse(mirrorJSON: "[]"), TemplateIndex())
        XCTAssertEqual(try TemplateIndex.parse(mirrorJSON: #"[{"id":"a","title":"A","parent":null,"kind":"page","extra":{}}]"#).all, [])
        // a Templates page in the trash is none, and a nested one is not the vault's
        let trashed = #"[{"id":"t","parent":null,"kind":"templates","trashedAt":1}]"#
        XCTAssertNil(try TemplateIndex.parse(mirrorJSON: trashed).templatesPage)
        let nested = #"[{"id":"p","parent":null,"kind":"page"},{"id":"t","parent":"p","kind":"templates"}]"#
        XCTAssertNil(try TemplateIndex.parse(mirrorJSON: nested).templatesPage)
        XCTAssertThrowsError(try TemplateIndex.parse(mirrorJSON: "{}"))
    }

    // MARK: Gallery model

    /// A starter whose folder is on disk, as the app's own are: a root page and one subpage.
    private lazy var starter: TemplateStarter = {
        let parent = FileManager.default.temporaryDirectory.appendingPathComponent("starter-\(UUID().uuidString)")
        let folder = parent.appendingPathComponent("Notes")
        try! FileManager.default.createDirectory(at: folder.appendingPathComponent("Notes"), withIntermediateDirectories: true)
        try! "---\ntitle: Notes\n---\nTake notes\n".write(to: folder.appendingPathComponent("Notes.md"), atomically: true, encoding: .utf8)
        try! "A subpage\n".write(to: folder.appendingPathComponent("Notes/Page.md"), atomically: true, encoding: .utf8)
        addTeardownBlock { try? FileManager.default.removeItem(at: parent) }
        return TemplateStarter(
            id: "Notes", title: "Notes", icon: "📝", isDatabase: false, folder: folder, category: "Personal", summary: "Take notes",
            body: "Take notes", text: "---\ntitle: Notes\n---\nTake notes\n"
        )
    }()

    private func model(_ store: FakeVaultStore, markdown: [PageID: String] = [:], mirror json: String? = nil) -> TemplatesModel {
        let source = json ?? mirror
        return TemplatesModel(
            index: { source }, markdown: { id in markdown[id] ?? "" }, commands: commands(store), starters: [starter]
        )
    }

    func testReloadReadsTheTemplatesAndTheFirstLineOfEach() async throws {
        let model = model(okStore(), markdown: ["daily": "# Daily\n\nWhat did you do today?", "app": "- [ ] Tailor the resume"])
        XCTAssertFalse(model.isLoaded)
        await model.reload()
        XCTAssertTrue(model.isLoaded)
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(model.index.pageTemplates.first?.summary, "What did you do today?")
        XCTAssertEqual(model.index.databases.first?.templates.first?.summary, "☐ Tailor the resume")
        XCTAssertEqual(model.index.template("call")?.summary, "")
        XCTAssertEqual(model.bodies["app"], "- [ ] Tailor the resume")
    }

    func testAReadThatFailsSaysSoAndStillEndsTheLoading() async {
        let model = TemplatesModel(
            index: { throw VaultStoreError.internalFailure(message: "no index") }, markdown: { _ in "" },
            commands: commands(okStore()), starters: []
        )
        await model.reload()
        XCTAssertTrue(model.isLoaded)
        XCTAssertNotNil(model.errorMessage)
    }

    func testUsingATemplateOfADatabaseMakesARowAndOtherChoicesMakeATopLevelPage() async throws {
        let store = okStore()
        let model = model(store)
        await model.reload()
        XCTAssertEqual(model.parent(for: .vault("app")), "db")
        XCTAssertNil(model.parent(for: .vault("daily")))
        XCTAssertNil(model.parent(for: .vault("orphan")))
        XCTAssertNil(model.parent(for: .starter("Notes")))

        model.selection = .vault("app")
        XCTAssertEqual(model.selectedTemplate?.id, "app")
        XCTAssertEqual(model.selectedTitle, "Application")
        let row = await model.use(.vault("app"))
        XCTAssertEqual(row, "new-id_1")
        XCTAssertNil(model.selection, "using a card closes its preview")
        let rowCommand = try sent(store, at: 0)
        XCTAssertEqual(rowCommand["type"] as? String, "page.createFromTemplate")
        XCTAssertEqual(rowCommand["templateId"] as? String, "app")
        XCTAssertEqual(rowCommand["parentId"] as? String, "db")

        _ = await model.use(.vault("daily"))
        XCTAssertEqual(try sent(store, at: 1)["parentId"] as? NSNull, NSNull())

        model.selection = .starter("Notes")
        XCTAssertEqual(model.selectedStarter?.id, "Notes")
        XCTAssertEqual(model.selectedTitle, "Notes")
        let page = await model.use(.starter("Notes"))
        XCTAssertEqual(page, "new-id_1")
        let fileCommand = try sent(store, at: 2)
        XCTAssertEqual(fileCommand["type"] as? String, "page.createFromFolder")
        XCTAssertEqual(fileCommand["files"] as? [[String: String]], [
            ["path": "Notes.md", "text": starter.text], ["path": "Notes/Page.md", "text": "A subpage\n"],
        ])
        XCTAssertEqual(fileCommand["parentId"] as? NSNull, NSNull())
    }

    func testARefusedUseKeepsThePreviewAndShowsTheCoresMessage() async {
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"page not found"}"#
        let model = model(store)
        await model.reload()
        model.selection = .vault("daily")
        let made = await model.use(.vault("daily"))
        XCTAssertNil(made)
        XCTAssertEqual(model.errorMessage, "page not found")
        XCTAssertEqual(model.selection, .vault("daily"))
        let missing = await model.use(.starter("Nope"))
        XCTAssertNil(missing)
        XCTAssertEqual(store.executedRequests.count, 1, "an unknown starter sends nothing")
        XCTAssertTrue(model.errorMessage?.contains("Nope") == true)
    }

    func testAPreviewOfATemplateThatWentAwayCloses() async {
        let model = model(okStore(), mirror: mirror)
        await model.reload()
        model.selection = .vault("app")
        let without = mirror.replacingOccurrences(of: "\"id\":\"app\"", with: "\"id\":\"app2\"")
        let next = TemplatesModel(index: { without }, markdown: { _ in "" }, commands: commands(okStore()), starters: [])
        next.selection = .vault("app")
        await next.reload()
        XCTAssertNil(next.selection)
        XCTAssertEqual(model.selection, .vault("app"))
    }

    // MARK: New menu, palette, Save as Template, Home

    private func attachedState(_ store: FakeVaultStore) -> AppState {
        let state = AppState(picker: FixedFolderPicker(url: nil), events: StaticEventSource(access: .denied))
        state.attach(store)
        return state
    }

    func testTheNewMenuOffersAPageTodaysNoteADatabaseAndTheGallery() {
        XCTAssertEqual(AppState.NewItem.allCases.map(\.title), ["Blank Page", "Today's Note", "New Database", "All Templates…"])
        XCTAssertEqual(Set(AppState.NewItem.allCases.map(\.identifier)).count, 4)
        XCTAssertEqual(AppState.NewItem.fromTemplate.systemImage, Route.templates.systemImage)
    }

    func testNewPageMakesAPageThroughPageCreate() async throws {
        let store = okStore()
        let state = attachedState(store)
        state.perform(.page)
        await settle { !store.executedRequests.isEmpty }
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.create")
        XCTAssertNil(command["kind"])
        XCTAssertEqual(command["title"] as? String, "Untitled")
    }

    func testNewDatabaseMakesADatabasePageWithATableViewAndShowsIt() async throws {
        let store = okStore()
        let state = attachedState(store)
        XCTAssertEqual(state.navigation.route, .home)
        state.perform(.database)
        await settle { state.navigation.route != .home }
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.create")
        XCTAssertEqual(command["kind"] as? String, "database")
        XCTAssertEqual(command["parentId"] as? NSNull, NSNull())
        let database = try XCTUnwrap(command["database"] as? NSDictionary)
        XCTAssertEqual((database["properties"] as? [Any])?.count, 0)
        let views = try XCTUnwrap(database["views"] as? [NSDictionary])
        XCTAssertEqual(views.count, 1)
        XCTAssertEqual(views.first?["type"] as? String, "table")
        XCTAssertEqual(views.first?["name"] as? String, "Table")
        let id = try XCTUnwrap(command["id"] as? String)
        XCTAssertEqual(state.navigation.route, .page(id))
        XCTAssertNil(state.errorMessage)
    }

    func testNewDatabaseThatTheCoreRefusesShowsItsMessageAndNavigatesNowhere() async {
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"no room"}"#
        let state = attachedState(store)
        state.perform(.database)
        await settle { state.errorMessage != nil }
        XCTAssertEqual(state.errorMessage, "no room")
        XCTAssertEqual(state.navigation.route, .home)
    }

    func testFromTemplateOpensTheGalleryInTheSelectedTab() async {
        let state = attachedState(okStore())
        state.perform(.fromTemplate)
        await settle { state.navigation.route == .templates }
        XCTAssertEqual(state.navigation.route, .templates)
    }

    func testUsingAChoiceShowsTheNewPage() async throws {
        let store = okStore()
        let state = attachedState(store)
        let models = try XCTUnwrap(state.models)
        XCTAssertFalse(models.templates.starters.isEmpty, "the app's starters are in the gallery model")
        state.useTemplate(.starter(models.templates.starters[0].id))
        await settle { state.navigation.route != .home }
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.createFromFolder")
        XCTAssertGreaterThan((command["files"] as? [Any])?.count ?? 0, 0)
        XCTAssertEqual(state.navigation.route, .page(try XCTUnwrap(command["id"] as? String)))
    }

    func testThePaletteHasNewDatabaseAndNewPageFromTemplate() async throws {
        let state = attachedState(okStore())
        let commands = TemplatePaletteCommands.make(state: state)
        XCTAssertEqual(commands.map(\.title), ["New Database", "New Page from Template"])
        XCTAssertEqual(Set(commands.map(\.id)).count, 2)
        try XCTUnwrap(commands.first { $0.id == "newFromTemplate" }).run()
        await settle { state.navigation.route == .templates }
        XCTAssertEqual(state.navigation.route, .templates)
    }

    func testSaveAsTemplateSendsTheCommandAndTellsTheUser() async throws {
        let store = okStore()
        let state = attachedState(store)
        let actions = try XCTUnwrap(state.models).actions
        actions.saveAsTemplate("page-1")
        await settle { actions.templateNotice != nil }
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.saveAsTemplate")
        XCTAssertEqual(command["pageId"] as? String, "page-1")
        let notice = try XCTUnwrap(actions.templateNotice)
        XCTAssertNil(actions.failure)
        actions.openTemplates()
        XCTAssertNil(actions.templateNotice)
        await settle { state.navigation.route == .templates }
        XCTAssertEqual(state.navigation.route, .templates)
        actions.dismissNotice(notice.id)
    }

    func testSaveAsTemplateThatTheCoreRefusesIsAFailureNotANotice() async throws {
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"the page is a template already"}"#
        let state = attachedState(store)
        let actions = try XCTUnwrap(state.models).actions
        actions.saveAsTemplate("page-1")
        await settle { actions.failure != nil }
        XCTAssertEqual(actions.failure, "the page is a template already")
        XCTAssertNil(actions.templateNotice)
    }

    private func elements(in element: Any, identifier: String) -> [NSObject] {
        guard let object = element as? NSObject else { return [] }
        var found: [NSObject] = []
        let id = object.responds(to: NSSelectorFromString("accessibilityIdentifier"))
            ? object.value(forKey: "accessibilityIdentifier") as? String : nil
        if id == identifier { found.append(object) }
        let children = object.responds(to: NSSelectorFromString("accessibilityChildren"))
            ? object.value(forKey: "accessibilityChildren") as? [Any] : nil
        for child in children ?? [] { found += elements(in: child, identifier: identifier) }
        return found
    }

    func testHomeHasATemplatesButtonBesideOpenGraph() async throws {
        let state = attachedState(FakeVaultStore())
        let models = try XCTUnwrap(state.models)
        let host = NSHostingView(rootView: HomeView(state: state, models: models).frame(width: 700, height: 600))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = host
        window.orderBack(nil)
        addTeardownBlock { window.orderOut(nil) }
        NSApp.accessibilitySetValue(true as NSNumber, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
        let end = Date().addingTimeInterval(1.0)
        while Date() < end {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            await Task.yield()
        }
        XCTAssertEqual(elements(in: host, identifier: "home.graph").count, 1)
        let button = try XCTUnwrap(elements(in: host, identifier: "home.templates").first, "Home has no Templates button")
        _ = button.perform(NSSelectorFromString("accessibilityPerformPress"))
        XCTAssertEqual(state.navigation.route, .templates)
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? { indices.contains(index) ? self[index] : nil }
}

final class TemplateDisplayTitleTests: XCTestCase {
    func testAnUntitledTemplateReadsAsUntitledTemplate() {
        func named(_ title: String) -> String {
            VaultTemplate(id: "t", title: title, icon: nil, isDatabase: false, templateFor: "db").displayTitle
        }
        XCTAssertEqual(named(""), "Untitled template")
        XCTAssertEqual(named("Untitled"), "Untitled template")
        XCTAssertEqual(named("Untitled 2"), "Untitled template")
        XCTAssertEqual(named("Interview prep"), "Interview prep")
        XCTAssertEqual(named("Untitled draft"), "Untitled draft")
    }
}
