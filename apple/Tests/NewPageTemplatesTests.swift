import XCTest
@testable import Basa

/// "Start with a template" on a new page: New page marks the page it makes, the load of a marked page
/// says so, the strip's starter and Browse choices reach the app, the template picker over a new page fills that page
/// (`page.applyTemplate`), and "From Template…" keeps the parent and the tab it was asked for.
@MainActor
final class NewPageTemplatesTests: XCTestCase {
    private let moment = Date(timeIntervalSince1970: 1_763_000_000.5)
    private let nowMillis = 1_763_000_000_500
    private let refused = #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"page not found"}"#

    override func setUp() async throws {
        // the shell's hooks are the process's: a test that attaches a state leaves them for the next
        addTeardownBlock { @MainActor in
            EditCoordinator.isFreshPage = { _ in false }
            TemplateStripFeature.hooks = nil
        }
    }

    private func okStore() -> FakeVaultStore {
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#
        for id in ["P", "Q"] {
            store.editingSessions[id] = FakePageEditing(
                load: .success(TestJSON.loadPage()),
                writes: [[TestJSON.ack("write", "applied", revision: "next")]]
            )
        }
        return store
    }

    private func attachedState(_ store: FakeVaultStore) -> AppState {
        let state = AppState(picker: FixedFolderPicker(url: nil), events: StaticEventSource(access: .denied))
        state.attach(store)
        return state
    }

    private func commands(_ store: FakeVaultStore) -> PageCommands {
        PageCommands(store: store, now: { self.moment }, makeID: { "new-id_1" })
    }

    private func sent(_ store: FakeVaultStore, at index: Int = 0, file: StaticString = #filePath, line: UInt = #line) throws -> NSDictionary {
        let batch = try XCTUnwrap(
            store.executedRequests.indices.contains(index) ? store.executedRequests[index] : nil,
            "no batch \(index) was sent", file: file, line: line
        )
        let request = try XCTUnwrap(
            JSONSerialization.jsonObject(with: Data(batch.utf8)) as? NSDictionary,
            file: file, line: line
        )
        let commands = try XCTUnwrap(request["commands"] as? [NSDictionary], file: file, line: line)
        XCTAssertEqual(commands.count, 1, file: file, line: line)
        return try XCTUnwrap(commands.first, file: file, line: line)
    }

    private func settle(until done: () -> Bool) async {
        for _ in 0..<400 {
            if done() { return }
            await Task.yield()
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    private var zoneMinutes: Int { TimeZone.current.secondsFromGMT(for: moment) / 60 }

    // MARK: New page marks the page

    func testNewPageMarksThePageItMadeAndNoOther() async throws {
        let store = okStore()
        let state = attachedState(store)
        let actions = try XCTUnwrap(state.models?.actions)
        state.createPage()
        await settle { !store.executedRequests.isEmpty }
        let id = try XCTUnwrap(try sent(store)["id"] as? String)
        await settle { actions.isFresh(id) }
        XCTAssertTrue(actions.isFresh(id))
        // the page view asks through the coordinator's hook, which the shell set when the vault opened
        XCTAssertTrue(EditCoordinator.isFreshPage(id))
        // control: a page the vault already had is not marked
        XCTAssertFalse(actions.isFresh("old-page"))
        XCTAssertFalse(EditCoordinator.isFreshPage("old-page"))
    }

    func testAPageTheCoreRefusedIsNotMarked() async throws {
        let store = FakeVaultStore()
        store.commandResult = refused
        let state = attachedState(store)
        let actions = try XCTUnwrap(state.models?.actions)
        state.createPage()
        await settle { state.errorMessage != nil }
        let id = try XCTUnwrap(try sent(store)["id"] as? String)
        XCTAssertTrue(state.errorMessage?.contains("page not found") == true, "\(state.errorMessage ?? "nil")")
        XCTAssertFalse(actions.isFresh(id))
        XCTAssertEqual(state.navigation.route, .home)
    }

    func testNewSubpageInANewTabKeepsTheParentAndTheTabAndMarksThePage() async throws {
        let store = okStore()
        let state = attachedState(store)
        state.createPage(under: "P", inNewTab: true)
        await settle { state.tabs.tabs.count == 2 }
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.create")
        XCTAssertEqual(command["parentId"] as? String, "P")
        let id = try XCTUnwrap(command["id"] as? String)
        XCTAssertEqual(state.tabs.tabs.count, 2)
        XCTAssertEqual(state.navigation.route, .page(id))
        XCTAssertTrue(try XCTUnwrap(state.models?.actions).isFresh(id))
        // the blank page of the New menu and ⌘N is the same call
        state.perform(.page, under: "Q")
        await settle { store.executedRequests.count == 2 }
        XCTAssertEqual(try sent(store, at: 1)["parentId"] as? String, "Q")
    }

    func testTheLoadOfAFreshPageCarriesTheMarkAndAnotherLoadDoesNot() async throws {
        let marked = FakeLink()
        try await PageEditFlow(pageID: "p", editing: ScriptedEditing(), link: marked).start(leading: [], fresh: true)
        XCTAssertEqual(marked.delivered.last?["type"] as? String, "loadPage")
        XCTAssertEqual(marked.delivered.last?["fresh"] as? Bool, true)
        let plain = FakeLink()
        try await PageEditFlow(pageID: "p", editing: ScriptedEditing(), link: plain).start(leading: [])
        XCTAssertEqual(plain.delivered.last?["type"] as? String, "loadPage")
        XCTAssertNil(plain.delivered.last?["fresh"])
    }

    // MARK: The commands

    func testTheApplyCommandsSendTheCoreTheirJSON() async throws {
        var store = okStore()
        try await commands(store).applyTemplate("tpl", to: "draft")
        XCTAssertEqual(try sent(store), [
            "type": "page.applyTemplate", "id": "draft", "templateId": "tpl", "now": nowMillis, "tzOffsetMinutes": zoneMinutes,
        ])
        store = okStore()
        try await commands(store).applyFolder([StarterFile(path: "A.md", text: "x"), StarterFile(path: "A/B.md", text: "y")], to: "draft")
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.applyTemplate")
        XCTAssertEqual(command["id"] as? String, "draft")
        XCTAssertEqual(command["folderFiles"] as? [[String: String]], [["path": "A.md", "text": "x"], ["path": "A/B.md", "text": "y"]])
        XCTAssertNil(command["templateId"])
        XCTAssertNil(command["parentId"], "the page keeps its place: no parent is sent")
        // a refusal (the page was not empty) is the core's message
        store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":false,"failedIndex":0,"error":"a template fills an empty page"}"#
        do {
            try await commands(store).applyTemplate("tpl", to: "draft")
            XCTFail("a refusal throws")
        } catch {
            XCTAssertEqual(PageActions.message(for: error), "a template fills an empty page")
        }
    }

    // MARK: The strip's choices that need the app

    func testBrowseOpensThePickerForThatPage() throws {
        let state = attachedState(okStore())
        XCTAssertNil(state.applyRequest)
        let hooks = try XCTUnwrap(TemplateStripFeature.hooks)
        hooks.browse("draft")
        XCTAssertEqual(state.applyRequest, TemplateApplyRequest(pageID: "draft"))
    }

    func testAStarterOfTheStripFillsThePageFromTheAppsFolder() async throws {
        let store = okStore()
        let state = attachedState(store)
        let starters = try XCTUnwrap(state.models?.templates.starters)
        // the four the strip offers are in the app
        for name in ["Meeting notes", "Weekly planner", "Project brief", "Class notes"] {
            XCTAssertTrue(starters.contains { $0.id == name }, name)
        }
        let hooks = try XCTUnwrap(TemplateStripFeature.hooks)
        let message = await hooks.applyStarter("draft", "Meeting notes")
        XCTAssertNil(message)
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.applyTemplate")
        XCTAssertEqual(command["id"] as? String, "draft")
        let files = try XCTUnwrap(command["folderFiles"] as? [[String: String]])
        XCTAssertTrue(files.contains { $0["path"] == "Meeting notes.md" }, "\(files.map { $0["path"] ?? "" })")
        XCTAssertNil(command["templateId"])
    }

    func testAStarterThatIsNotThereOrIsRefusedAnswersWithAMessage() async throws {
        let store = okStore()
        let state = attachedState(store)
        let hooks = try XCTUnwrap(TemplateStripFeature.hooks)
        let unknown = await hooks.applyStarter("draft", "No such starter")
        XCTAssertTrue(try XCTUnwrap(unknown).contains("No such starter"))
        XCTAssertTrue(store.executedRequests.isEmpty, "an unknown starter sends nothing")
        // the core refuses: the message is the core's
        let refusing = FakeVaultStore()
        refusing.commandResult = refused
        _ = attachedState(refusing)
        let hooksOfRefusing = try XCTUnwrap(TemplateStripFeature.hooks)
        let message = await hooksOfRefusing.applyStarter("draft", "Meeting notes")
        XCTAssertEqual(message, "page not found")
        withExtendedLifetime(state) {}
    }

    // MARK: The picker over a new page

    private let mirror = """
    [
      {"id":"tpls","title":"Templates","parent":null,"kind":"templates","extra":{},"database":null,"trashedAt":null},
      {"id":"daily","title":"Daily note","icon":"📅","parent":"tpls","kind":"page","extra":{},"database":null,"trashedAt":null},
      {"id":"app","title":"Application","parent":"tpls","kind":"page","extra":{"templateFor":"db","Status":"Applied"},"database":null,"trashedAt":null},
      {"id":"db","title":"Tracker","icon":"💼","parent":null,"kind":"database","extra":{},"database":{"properties":[],"views":[]},"trashedAt":null}
    ]
    """

    private func templatesModel(_ store: FakeVaultStore) -> TemplatesModel {
        TemplatesModel(index: { self.mirror }, markdown: { _ in "" }, commands: commands(store), starters: [])
    }

    private func picker(_ templates: TemplatesModel, target: PageID?, onUse: @escaping (TemplateChoice) -> Void = { _ in }) -> TemplatePickerModel {
        TemplatePickerModel(
            templates: templates, store: FakeVaultStore(), target: target,
            openStarter: { _ in throw VaultStoreError.internalFailure(message: "no starter vault in this test") },
            makeHost: { fatalError("no web view in this test") }, onUse: onUse
        )
    }

    func testThePickerOverAPageListsWhatFillsAPageAndTheGalleryAlsoListsTheRowsOfDatabases() async {
        let templates = templatesModel(okStore())
        await templates.reload()
        let applying = picker(templates, target: "draft").groups.map(\.id)
        let gallery = picker(templates, target: nil).groups.map(\.id)
        XCTAssertEqual(applying, ["vault"])
        XCTAssertEqual(gallery, ["vault", "database:db"])
    }

    func testChoosingInThePickerOverAPageSendsApplyTemplateForThatPageAndClosesIt() async throws {
        let store = okStore()
        let state = attachedState(store)
        let models = try XCTUnwrap(state.models)
        let starter = try XCTUnwrap(models.templates.starters.first).id
        TemplateStripFeature.hooks?.browse("draft")
        let picker = TemplatePickerModel.applying(to: "draft", state: state, models: models)
        XCTAssertEqual(picker.target, "draft")
        XCTAssertNotNil(state.applyRequest)
        models.templates.selection = .starter(starter)
        picker.use()
        await settle { state.applyRequest == nil }
        XCTAssertNil(state.applyRequest, "the sheet closes once the page is filled")
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.applyTemplate")
        XCTAssertEqual(command["id"] as? String, "draft")
        XCTAssertGreaterThan((command["folderFiles"] as? [Any])?.count ?? 0, 0)
        XCTAssertEqual(store.executedRequests.count, 1)
        XCTAssertEqual(state.navigation.route, .home, "no other page was made or shown")
    }

    func testTheGalleryPickerMakesANewPageNotAFilledOne() async throws {
        // negative control of the test above: the same choice in the gallery's picker makes a page
        let store = okStore()
        let state = attachedState(store)
        let models = try XCTUnwrap(state.models)
        let starter = try XCTUnwrap(models.templates.starters.first).id
        let gallery = TemplatePickerModel(templates: models.templates, store: store, onUse: { [weak state] in state?.useGalleryChoice($0) })
        XCTAssertNil(gallery.target)
        models.templates.selection = .starter(starter)
        gallery.use()
        await settle { state.navigation.route != .home }
        XCTAssertEqual(try sent(store)["type"] as? String, "page.createFromFolder")
    }

    func testARefusedFillKeepsThePickerOpenWithTheCoresMessage() async throws {
        let store = FakeVaultStore()
        store.commandResult = refused
        let state = attachedState(store)
        let models = try XCTUnwrap(state.models)
        TemplateStripFeature.hooks?.browse("draft")
        let picker = TemplatePickerModel.applying(to: "draft", state: state, models: models)
        models.templates.selection = .starter(try XCTUnwrap(models.templates.starters.first).id)
        picker.use()
        await settle { models.templates.errorMessage != nil }
        XCTAssertEqual(models.templates.errorMessage, "page not found")
        XCTAssertNotNil(state.applyRequest)
        XCTAssertNotNil(models.templates.selection)
    }

    func testClosingThePickerOverAPageClosesItsSheetAndTheGalleryHasNoSheetToClose() async throws {
        let state = attachedState(okStore())
        let models = try XCTUnwrap(state.models)
        state.applyRequest = TemplateApplyRequest(pageID: "draft")
        let picker = TemplatePickerModel.applying(to: "draft", state: state, models: models)
        models.templates.selection = .starter(try XCTUnwrap(models.templates.starters.first).id)
        picker.handle(.close)
        XCTAssertNil(state.applyRequest)
        // control: closing the gallery's picker leaves an open sheet alone
        state.applyRequest = TemplateApplyRequest(pageID: "draft")
        let gallery = TemplatePickerModel(templates: models.templates, store: FakeVaultStore(), onUse: { _ in })
        gallery.select(nil)
        XCTAssertNotNil(state.applyRequest)
    }

    func testAVaultTemplateFillsThePageItIsChosenFor() async throws {
        let store = okStore()
        let templates = templatesModel(store)
        await templates.reload()
        templates.selection = .vault("daily")
        let done = await templates.apply(.vault("daily"), to: "draft")
        XCTAssertTrue(done)
        XCTAssertNil(templates.selection)
        XCTAssertEqual(try sent(store), [
            "type": "page.applyTemplate", "id": "draft", "templateId": "daily", "now": nowMillis, "tzOffsetMinutes": zoneMinutes,
        ])
        // a refusal leaves the choice selected
        let refusing = FakeVaultStore()
        refusing.commandResult = refused
        let other = templatesModel(refusing)
        await other.reload()
        other.selection = .vault("daily")
        let failed = await other.apply(.vault("daily"), to: "draft")
        XCTAssertFalse(failed)
        XCTAssertEqual(other.errorMessage, "page not found")
        XCTAssertEqual(other.selection, .vault("daily"))
        let missing = await other.apply(.starter("Nope"), to: "draft")
        XCTAssertFalse(missing)
        XCTAssertEqual(refusing.executedRequests.count, 1, "an unknown starter sends nothing")
    }


    // MARK: "From Template…" keeps the parent and the tab

    func testFromTemplateUnderAParentMakesAChildOfThatParent() async throws {
        let store = okStore()
        let state = attachedState(store)
        let starter = try XCTUnwrap(state.models?.templates.starters.first).id
        state.perform(.fromTemplate, under: "P")
        XCTAssertEqual(state.navigation.route, .templates)
        XCTAssertEqual(state.navigation.templatesTarget, TemplatesTarget(parent: "P", inNewTab: false))
        state.useGalleryChoice(.starter(starter))
        await settle { state.navigation.route != .templates }
        let command = try sent(store)
        XCTAssertEqual(command["type"] as? String, "page.createFromFolder")
        XCTAssertEqual(command["parentId"] as? String, "P", "the page is a child of the page New subpage was pressed on")
        XCTAssertEqual(state.navigation.route, .page(try XCTUnwrap(command["id"] as? String)))
        XCTAssertEqual(state.navigation.templatesTarget, TemplatesTarget(), "the target is for one use")
    }

    func testFromTemplateWithNoParentMakesATopLevelPage() async throws {
        // negative control of the test above
        let store = okStore()
        let state = attachedState(store)
        let starter = try XCTUnwrap(state.models?.templates.starters.first).id
        state.perform(.fromTemplate)
        XCTAssertEqual(state.navigation.templatesTarget, TemplatesTarget())
        state.useGalleryChoice(.starter(starter))
        await settle { state.navigation.route != .templates }
        XCTAssertEqual(try sent(store)["parentId"] as? NSNull, NSNull())
    }

    func testFromTemplateInANewTabShowsThePageInANewTab() async throws {
        let store = okStore()
        let state = attachedState(store)
        let starter = try XCTUnwrap(state.models?.templates.starters.first).id
        state.perform(.fromTemplate, under: "P", inNewTab: true)
        state.useGalleryChoice(.starter(starter))
        await settle { state.tabs.tabs.count == 2 }
        XCTAssertEqual(state.tabs.tabs.count, 2)
        let command = try sent(store)
        XCTAssertEqual(command["parentId"] as? String, "P")
        XCTAssertEqual(state.navigation.route, .page(try XCTUnwrap(command["id"] as? String)))
    }

    func testAVaultTemplateOfADatabaseStillMakesARowAndOtherTemplatesGoUnderTheParent() async throws {
        let store = okStore()
        let templates = templatesModel(store)
        await templates.reload()
        _ = await templates.use(.vault("daily"), under: "P")
        XCTAssertEqual(try sent(store, at: 0)["parentId"] as? String, "P")
        _ = await templates.use(.vault("app"), under: "P")
        XCTAssertEqual(try sent(store, at: 1)["parentId"] as? String, "db", "a row template makes a row of its database")
        _ = await templates.use(.vault("daily"))
        XCTAssertEqual(try sent(store, at: 2)["parentId"] as? NSNull, NSNull())
        XCTAssertEqual(templates.parent(for: .starter("Notes"), default: "P"), "P")
    }

    func testTheParentSurvivesAVisitToAnotherTabAndIsForgottenWhenTheGalleryIsLeft() async throws {
        let store = okStore()
        let state = attachedState(store)
        let starter = try XCTUnwrap(state.models?.templates.starters.first).id
        let galleryTab = state.tabs.selected
        state.perform(.fromTemplate, under: "P")
        await settle { galleryTab.navigation.route == .templates }
        // another tab, and back: the gallery's tab still asks for a child of P
        state.tabs.newTab()
        XCTAssertNotEqual(state.tabs.selected.id, galleryTab.id)
        XCTAssertEqual(state.navigation.templatesTarget, TemplatesTarget(), "the other tab has no target of its own")
        state.tabs.select(galleryTab.id)
        XCTAssertEqual(state.navigation.route, .templates)
        XCTAssertEqual(state.navigation.templatesTarget, TemplatesTarget(parent: "P", inNewTab: false))
        state.useGalleryChoice(.starter(starter))
        await settle { !store.executedRequests.isEmpty }
        XCTAssertEqual(try sent(store)["parentId"] as? String, "P", "the page is a child of P after the round trip")
    }

    func testNegativeControlLeavingTheGalleryForgetsTheParent() async throws {
        // the target is for one visit: a tab that left the gallery and came back through the plain route asks for the top level
        let store = okStore()
        let state = attachedState(store)
        let starter = try XCTUnwrap(state.models?.templates.starters.first).id
        state.perform(.fromTemplate, under: "P")
        await settle { state.navigation.route == .templates }
        state.navigation.show(.home)
        await settle { state.navigation.route == .home }
        XCTAssertEqual(state.navigation.templatesTarget, TemplatesTarget())
        state.navigation.show(.templates)
        await settle { state.navigation.route == .templates }
        state.useGalleryChoice(.starter(starter))
        await settle { !store.executedRequests.isEmpty }
        XCTAssertEqual(try sent(store)["parentId"] as? NSNull, NSNull())
    }

    func testASlowUseOpensItsPageInTheTabThatAskedNotTheOneShownWhenItEnds() async throws {
        let store = okStore()
        let state = attachedState(store)
        let starter = try XCTUnwrap(state.models?.templates.starters.first).id
        let galleryTab = state.tabs.selected
        state.perform(.fromTemplate)
        await settle { galleryTab.navigation.route == .templates }
        store.holdExecute()
        state.useGalleryChoice(.starter(starter))
        await settle { !store.executedRequests.isEmpty }
        // while the command runs the reader opens another tab, on Home
        state.tabs.newTab()
        let otherTab = state.tabs.selected
        XCTAssertNotEqual(otherTab.id, galleryTab.id)
        store.releaseExecute()
        await settle { galleryTab.navigation.route != .templates }
        XCTAssertEqual(galleryTab.navigation.route.pageID != nil, true, "the page opens in the tab that asked for it")
        XCTAssertEqual(otherTab.navigation.route, .home, "the tab shown when the command ended keeps its route")
    }

    func testASlowNewPageOpensInTheTabThatAskedNotTheOneShownWhenItEnds() async throws {
        let store = okStore()
        let state = attachedState(store)
        let askingTab = state.tabs.selected
        store.holdExecute()
        state.createPage()
        await settle { !store.executedRequests.isEmpty }
        state.tabs.newTab()
        let otherTab = state.tabs.selected
        store.releaseExecute()
        await settle { askingTab.navigation.route.pageID != nil }
        XCTAssertNotNil(askingTab.navigation.route.pageID, "the new page opens in the tab that asked for it")
        XCTAssertEqual(otherTab.navigation.route, .home, "the tab shown when the command ended keeps its route")
    }
}

