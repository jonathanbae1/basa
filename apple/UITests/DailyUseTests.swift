import XCTest

@MainActor
final class DailyUseTests: XCTestCase {
    private let app = XCUIApplication()

    override func setUpWithError() throws {
        #if !targetEnvironment(simulator)
        throw XCTSkip("Run these write tests only in a disposable iPhone Simulator.")
        #else
        continueAfterFailure = false
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        #endif
    }

    private func screenshot(_ name: String) {
        let image = XCTAttachment(screenshot: app.screenshot())
        image.name = name
        image.lifetime = .keepAlways
        add(image)
    }

    private func tap(_ id: String) {
        let button = app.buttons[id].firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 8), "No button \(id)")
        button.tap()
    }

    func testAssistantSettingsRequireAnAddressForMyOwnServer() {
        app.launch()
        tap("shell.menu")
        tap("drawer.settings")
        tap("settings.assistant")
        screenshot("Services")
        tap("assistant.service.ollama")
        let endpoint = app.textFields["assistant.address"]
        XCTAssertTrue(endpoint.waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["assistant.check"].isEnabled)
        XCTAssertFalse(app.buttons["assistant.save"].isEnabled)
        screenshot("Connect a model")
    }

    func testMeetingRequiresConsentAndAssistantStartsDisconnected() {
        app.launch()
        tap("shell.menu")
        tap("drawer.meetings")
        XCTAssertTrue(app.buttons["meetings.record"].waitForExistence(timeout: 8))
        screenshot("Meeting history")
        tap("meetings.record")
        let record = app.buttons["meeting.record"]
        XCTAssertTrue(record.waitForExistence(timeout: 8))
        XCTAssertFalse(record.isEnabled)
        let consent = app.switches["meeting.consent"].firstMatch
        XCTAssertTrue(consent.waitForExistence(timeout: 4))
        XCTAssertEqual(consent.value as? String, "0")
        screenshot("Meeting setup")
        tap("meeting.close")
        tap("shell.menu")
        tap("drawer.assistant")
        XCTAssertTrue(app.buttons["Choose a model"].waitForExistence(timeout: 8))
        screenshot("Assistant setup")
        tap("assistant.close")
    }

    func testPersonalTaskSurvivesRelaunchAndOpensFromCalendar() {
        app.launch()
        tap("tab.tasks")
        let quick = app.textFields["todos.quick"]
        XCTAssertTrue(quick.waitForExistence(timeout: 6))
        let title = "Check draft \(UUID().uuidString.prefix(6))"
        quick.tap()
        quick.typeText("\(title) today\n")
        let task = app.buttons.matching(NSPredicate(
            format: "identifier BEGINSWITH 'tasks.open.' AND label CONTAINS %@", title
        )).firstMatch
        XCTAssertTrue(task.waitForExistence(timeout: 6))
        screenshot("Personal task")
        app.terminate()
        app.launch()
        tap("shell.menu")
        tap("drawer.calendar")
        let dated = app.buttons[title].firstMatch
        XCTAssertTrue(dated.waitForExistence(timeout: 8))
        screenshot("Calendar with personal task")
        tap("Complete \(title)")
        XCTAssertTrue(dated.waitForNonExistence(timeout: 6))
        tap("tasks.undo")
        XCTAssertTrue(dated.waitForExistence(timeout: 6))
        dated.tap()
        let field = app.descendants(matching: .any)["todo.title"].firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 6))
        XCTAssertEqual(field.value as? String, title)
    }

    func testBrowseAndCreateStarter() {
        app.launch()
        XCTAssertTrue(app.buttons["shell.menu"].waitForExistence(timeout: 10))
        screenshot("Home")
        // XCTest can report a scrolled-off row as hittable behind the dock.
        // The drawer shortcut stays in the same place even in a populated vault.
        tap("shell.menu")
        tap("drawer.templates")
        let project = app.buttons["starter.Project brief"]
        XCTAssertTrue(project.waitForExistence(timeout: 8))
        screenshot("Starters")
        project.tap()
        let create = app.buttons["starter.create"]
        let canCreate = XCTNSPredicateExpectation(predicate: NSPredicate(format: "isEnabled == true"), object: create)
        XCTAssertEqual(XCTWaiter.wait(for: [canCreate], timeout: 15), .completed)
        screenshot("Starter preview")
        create.tap()
        XCTAssertTrue(create.waitForNonExistence(timeout: 6))
        XCTAssertTrue(app.buttons["shell.pageMenu"].waitForExistence(timeout: 10))
        let body = app.webViews.textViews["Page content"].firstMatch
        XCTAssertTrue(body.waitForExistence(timeout: 15))
        XCTAssertFalse((body.value as? String ?? "").isEmpty)
        screenshot("Project brief")
        tap("shell.back")
        XCTAssertTrue(project.waitForExistence(timeout: 6))
    }

    func testShortEdgeDragCancelsWithoutActivatingARow() {
        app.launch()
        XCTAssertTrue(app.buttons["home.today"].waitForExistence(timeout: 8))
        func drag(from start: CGFloat, to end: CGFloat) {
            let origin = app.coordinate(withNormalizedOffset: CGVector(dx: start, dy: 0.49))
            let destination = app.coordinate(withNormalizedOffset: CGVector(dx: end, dy: 0.49))
            origin.press(forDuration: 0.04, thenDragTo: destination, withVelocity: .slow, thenHoldForDuration: 0.3)
        }
        drag(from: 0.03, to: 0.17)
        XCTAssertFalse(app.buttons["drawer.settings"].exists)
        XCTAssertTrue(app.buttons["home.today"].exists)
        drag(from: 0.03, to: 0.72)
        XCTAssertTrue(app.buttons["drawer.settings"].waitForExistence(timeout: 4))
        drag(from: 0.79, to: 0.19)
        XCTAssertTrue(app.buttons["drawer.settings"].waitForNonExistence(timeout: 4))
        XCTAssertTrue(app.buttons["home.today"].exists)
    }

    func testRescheduledTaskCanBeCompletedAndUndoneFromItsNewSection() {
        app.launch()
        tap("shell.capture")
        tap("Task")
        let name = "Bring map \(UUID().uuidString.prefix(6))"
        let field = app.textViews["capture.text"]
        field.tap()
        field.typeText(name)
        tap("capture.save")
        tap("tab.tasks")
        // Other tasks can put the new, undated row far outside the visible list.
        tap("Search tasks")
        let query = app.textFields["tasks.query"]
        query.tap()
        query.typeText(name + "\n")
        let schedule = app.buttons.matching(NSPredicate(
            format: "identifier BEGINSWITH 'tasks.schedule.' AND label CONTAINS %@", name
        )).firstMatch
        XCTAssertTrue(schedule.waitForExistence(timeout: 6))
        let toggleID = schedule.identifier.replacingOccurrences(of: "tasks.schedule.", with: "tasks.toggle.")
        // Paging across a task must not apply a row action to it.
        let row = app.buttons[toggleID]
        XCTAssertTrue(row.waitForExistence(timeout: 6))
        let start = row.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5))
        start.press(forDuration: 0.05, thenDragTo: schedule.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)))
        XCTAssertTrue(app.buttons["tab.search"].wait(for: \.isSelected, toEqual: true, timeout: 5))
        tap("tab.tasks")
        XCTAssertTrue(row.waitForExistence(timeout: 6))
        XCTAssertEqual(row.label, "Complete \(name)")
        schedule.tap()
        tap("schedule.save")
        XCTAssertTrue(app.buttons["schedule.save"].waitForNonExistence(timeout: 6))
        tap(toggleID)
        XCTAssertTrue(app.buttons[toggleID].waitForNonExistence(timeout: 6))
        tap("tasks.undo")
        XCTAssertTrue(row.waitForExistence(timeout: 6))
        XCTAssertEqual(row.label, "Complete \(name)")
        tap(toggleID)
        XCTAssertTrue(row.waitForNonExistence(timeout: 6))
        tap("tasks.show")
        tap("Completed")
        let completed = app.buttons[toggleID]
        XCTAssertTrue(completed.waitForExistence(timeout: 6))
        XCTAssertEqual(completed.label, "Reopen \(name)")
    }

    func testCaptureSurvivesRelaunchAndOpensInEditor() {
        let text = "Blue heron " + UUID().uuidString.prefix(8)
        app.launch()
        tap("shell.capture")
        let field = app.textViews["capture.text"]
        XCTAssertTrue(field.waitForExistence(timeout: 6))
        XCTAssertFalse(app.buttons["capture.save"].isEnabled)
        field.tap()
        field.typeText(String(text))
        screenshot("Capture")
        tap("capture.save")
        XCTAssertTrue(field.waitForNonExistence(timeout: 6))
        app.launch()
        tap("tab.search")
        let search = app.textFields["search.field"]
        XCTAssertTrue(search.waitForExistence(timeout: 6))
        search.tap()
        search.typeText(String(text))
        let match = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'search.result.' AND label CONTAINS %@", String(text))).firstMatch
        XCTAssertTrue(match.waitForExistence(timeout: 8))
        screenshot("Search")
        match.tap()
        let page = app.webViews.firstMatch
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        let body = page.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", String(text), String(text))).firstMatch
        XCTAssertTrue(body.waitForExistence(timeout: 15))
        XCTAssertFalse(app.keyboards.firstMatch.exists, "Opening a saved note should not start editing")
        screenshot("Reopened note")
        tap("shell.location")
        XCTAssertTrue(app.buttons["drawer.settings"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["drawer.home"].exists)
        XCTAssertFalse(app.buttons["drawer.search"].exists)
        XCTAssertFalse(app.buttons["drawer.tasks"].exists)
        XCTAssertFalse(app.buttons["drawer.inbox"].exists)
        XCTAssertFalse(app.buttons["drawer.newPage"].exists)
        screenshot("Vault drawer")
        tap("shell.closeMenu")
        XCTAssertTrue(app.buttons["drawer.settings"].waitForNonExistence(timeout: 4))
        tap("shell.back")
        XCTAssertTrue(app.buttons["tab.search"].waitForExistence(timeout: 6))
        tap("tab.tasks")
        XCTAssertTrue(app.buttons["tab.tasks"].isSelected)
        tap("tab.inbox")
        XCTAssertTrue(app.buttons["tab.inbox"].isSelected)
        XCTAssertTrue(app.buttons["Cleared"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Cleared"].isHittable)
        screenshot("Inbox")
    }

    func testCaptureDestinationChildPageAndCollapsedDrawer() {
        let token = UUID().uuidString.prefix(6)
        let parentTitle = "Folder \(token)"
        let childTitle = "Nested \(token)"

        app.launch()
        let editor = app.webViews.firstMatch
        tap("shell.capture")
        let textField = app.textViews["capture.text"]
        XCTAssertTrue(textField.waitForExistence(timeout: 6))
        textField.tap()
        textField.typeText(parentTitle)
        tap("capture.save")
        XCTAssertTrue(textField.waitForNonExistence(timeout: 6))

        // Select that parent page as destination and create a child note inside it.
        tap("shell.capture")
        tap("capture.destination")
        let pickerSearch = app.searchFields.firstMatch
        XCTAssertTrue(pickerSearch.waitForExistence(timeout: 6))
        pickerSearch.tap()
        pickerSearch.typeText(parentTitle)
        let targetParent = app.buttons.matching(NSPredicate(
            format: "identifier BEGINSWITH 'capture.destination.page.' AND label CONTAINS %@", parentTitle
        )).firstMatch
        XCTAssertTrue(targetParent.waitForExistence(timeout: 6))
        let parentID = targetParent.identifier.replacingOccurrences(of: "capture.destination.page.", with: "")
        targetParent.tap()

        let destinationButton = app.buttons["capture.destination"]
        XCTAssertTrue(destinationButton.waitForExistence(timeout: 6))
        XCTAssertTrue((destinationButton.value as? String ?? "").contains(parentTitle))
        let childField = app.textViews["capture.text"]
        XCTAssertTrue(childField.waitForExistence(timeout: 6))
        childField.tap()
        childField.typeText(childTitle)
        tap("capture.save")

        tap("capture.open")
        XCTAssertTrue(editor.waitForExistence(timeout: 10))
        // Drawer must NOT auto-expand the parent branch when opened on a nested page.
        tap("shell.location")
        let expandButton = app.buttons["drawer.expand.\(parentID)"]
        XCTAssertTrue(expandButton.waitForExistence(timeout: 6))
        XCTAssertEqual(expandButton.value as? String, "Collapsed")
        XCTAssertTrue(expandButton.wait(for: \.isHittable, toEqual: true, timeout: 5))
        let childRow = app.buttons.matching(NSPredicate(
            format: "identifier BEGINSWITH 'drawer.page.' AND label CONTAINS %@", childTitle
        )).firstMatch
        XCTAssertFalse(childRow.exists, "Drawer should stay collapsed until explicitly expanded")
        expandButton.tap()
        XCTAssertTrue(childRow.waitForExistence(timeout: 4))
        XCTAssertEqual(expandButton.value as? String, "Expanded")
        // Collapsing manually and reopening the drawer keeps it collapsed.
        expandButton.tap()
        XCTAssertTrue(childRow.waitForNonExistence(timeout: 4))
        XCTAssertEqual(expandButton.value as? String, "Collapsed")
        tap("shell.closeMenu")
        XCTAssertTrue(expandButton.waitForNonExistence(timeout: 4))
        tap("shell.location")
        XCTAssertTrue(expandButton.waitForExistence(timeout: 6))
        XCTAssertEqual(expandButton.value as? String, "Collapsed")
        XCTAssertFalse(childRow.exists)
    }

    func testBackForwardEdgeSwipeAndRetainedSearchQuery() {
        let query = "Compass " + UUID().uuidString.prefix(6)
        app.launch()
        tap("shell.capture")
        let captureField = app.textViews["capture.text"]
        XCTAssertTrue(captureField.waitForExistence(timeout: 6))
        captureField.tap()
        captureField.typeText(query)
        tap("capture.save")
        XCTAssertTrue(captureField.waitForNonExistence(timeout: 6))

        tap("tab.search")
        let search = app.textFields["search.field"]
        XCTAssertTrue(search.waitForExistence(timeout: 6))
        search.tap()
        search.typeText(query)
        let match = app.buttons.matching(NSPredicate(
            format: "identifier BEGINSWITH 'search.result.' AND label CONTAINS %@", query
        )).firstMatch
        XCTAssertTrue(match.waitForExistence(timeout: 8))
        match.tap()

        let page = app.webViews.firstMatch
        XCTAssertTrue(page.waitForExistence(timeout: 10))

        func edgeSwipe(from startX: CGFloat, to endX: CGFloat) {
            let start = app.coordinate(withNormalizedOffset: CGVector(dx: startX, dy: 0.45))
            let end = app.coordinate(withNormalizedOffset: CGVector(dx: endX, dy: 0.45))
            start.press(forDuration: 0.04, thenDragTo: end, withVelocity: .fast, thenHoldForDuration: 0)
        }

        // Swipe from left edge on a detail page to go back to Search.
        edgeSwipe(from: 0.02, to: 0.78)
        XCTAssertTrue(search.waitForExistence(timeout: 6))
        XCTAssertEqual(search.value as? String, query, "Search query should survive back navigation")

        // Swipe from right edge to go forward back to the page.
        edgeSwipe(from: 0.98, to: 0.22)
        XCTAssertTrue(page.waitForExistence(timeout: 6))
        XCTAssertTrue(app.buttons["shell.pageMenu"].waitForExistence(timeout: 6))
    }

    func testStatusBarTapScrollsLongPageToTop() {
        let text = "River walk\n" + String(repeating: "Path\n", count: 45) + "Last line"

        app.launch()
        tap("shell.capture")
        let field = app.textViews["capture.text"]
        XCTAssertTrue(field.waitForExistence(timeout: 6))
        field.tap()
        field.typeText(text)
        tap("capture.save")

        tap("capture.open")
        let webView = app.webViews.firstMatch
        let title = webView.descendants(matching: .any)["Page title"].firstMatch
        XCTAssertTrue(title.waitForExistence(timeout: 12))
        XCTAssertTrue(title.isHittable)
        webView.swipeUp()
        XCTAssertTrue(title.wait(for: \.isHittable, toEqual: false, timeout: 5))
        screenshot("Reading")
        // Aim at the clock, not the Dynamic Island.
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.15, dy: 0.03)).tap()
        XCTAssertTrue(title.wait(for: \.isHittable, toEqual: true, timeout: 5))
        screenshot("Returned to top")
    }

    func testHorizontalTabPagingAndPartialSwipeCancel() {
        app.launch()
        XCTAssertTrue(app.buttons["tab.home"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["tab.home"].isSelected)

        func midDrag(from startX: CGFloat, to endX: CGFloat, velocity: XCUIGestureVelocity = .fast) {
            let start = app.coordinate(withNormalizedOffset: CGVector(dx: startX, dy: 0.5))
            let end = app.coordinate(withNormalizedOffset: CGVector(dx: endX, dy: 0.5))
            start.press(forDuration: 0.04, thenDragTo: end, withVelocity: velocity, thenHoldForDuration: 0)
        }

        // Partial swipe from Home toward Search cancels without switching tabs.
        midDrag(from: 0.72, to: 0.58, velocity: .slow)
        XCTAssertTrue(app.buttons["tab.home"].isSelected)
        XCTAssertTrue(app.buttons["home.today"].isHittable)
        XCTAssertFalse(app.buttons["tab.search"].isSelected)

        // Home -> Search
        midDrag(from: 0.85, to: 0.15)
        XCTAssertTrue(app.buttons["tab.search"].waitForExistence(timeout: 6))
        XCTAssertTrue(app.buttons["tab.search"].isSelected)
        XCTAssertTrue(app.textFields["search.field"].waitForExistence(timeout: 6))
        XCTAssertFalse(app.keyboards.firstMatch.exists, "Swiping into Search should not raise the keyboard")

        // Search -> Tasks
        midDrag(from: 0.85, to: 0.15)
        XCTAssertTrue(app.buttons["tab.tasks"].waitForExistence(timeout: 6))
        XCTAssertTrue(app.buttons["tab.tasks"].isSelected)
        XCTAssertTrue(app.segmentedControls.firstMatch.waitForExistence(timeout: 6))

        // Partial swipe back from Tasks toward Search cancels.
        midDrag(from: 0.28, to: 0.42, velocity: .slow)
        XCTAssertTrue(app.buttons["tab.tasks"].isSelected)

        // Tasks -> Search
        midDrag(from: 0.15, to: 0.85)
        XCTAssertTrue(app.buttons["tab.search"].waitForExistence(timeout: 6))
        XCTAssertTrue(app.buttons["tab.search"].isSelected)
        XCTAssertTrue(app.textFields["search.field"].waitForExistence(timeout: 6))
        XCTAssertFalse(app.keyboards.firstMatch.exists, "Returning to Search should not raise the keyboard")
    }

    func testDockScrubMovesAcrossSeveralTabsInBothDirections() {
        app.launch()
        let home = app.buttons["tab.home"]
        let inbox = app.buttons["tab.inbox"]
        XCTAssertTrue(home.waitForExistence(timeout: 10))
        home.press(forDuration: 0.08, thenDragTo: inbox)
        XCTAssertTrue(inbox.wait(for: \.isSelected, toEqual: true, timeout: 5))
        XCTAssertTrue(app.buttons["Cleared"].isHittable)
        inbox.press(forDuration: 0.08, thenDragTo: home)
        XCTAssertTrue(home.wait(for: \.isSelected, toEqual: true, timeout: 5))
        XCTAssertTrue(app.buttons["home.today"].isHittable)
    }

    func testSearchFocusDoneRestoresDockAndSettingsSheetReturns() {
        app.launch()
        tap("tab.search")
        let search = app.textFields["search.field"]
        XCTAssertTrue(search.waitForExistence(timeout: 6))
        XCTAssertFalse(app.keyboards.firstMatch.exists, "Opening Search should not auto-focus the field")

        // Explicit field tap opens the keyboard; Done dismisses it and restores a usable dock.
        search.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 6))
        tap("Done")
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 6))
        XCTAssertTrue(app.buttons["tab.tasks"].waitForExistence(timeout: 6))
        XCTAssertTrue(app.buttons["tab.tasks"].isHittable)
        XCTAssertTrue(app.buttons["shell.capture"].isHittable)

        // Open Settings sheet from the drawer while on Search, then Done returns to Search.
        tap("shell.menu")
        tap("drawer.settings")
        let done = app.buttons["settings.done"]
        XCTAssertTrue(done.waitForExistence(timeout: 6))
        let filter = app.searchFields.firstMatch
        XCTAssertTrue(filter.waitForExistence(timeout: 6))
        screenshot("Settings sheet")
        filter.tap()
        filter.typeText("Trash")
        XCTAssertTrue(app.buttons["settings.vault.trash"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["settings.vault.files"].waitForNonExistence(timeout: 5))
        tap("Close")
        XCTAssertTrue(done.waitForExistence(timeout: 6))
        done.tap()
        XCTAssertTrue(done.waitForNonExistence(timeout: 6))
        XCTAssertTrue(app.buttons["tab.search"].waitForExistence(timeout: 6))
        XCTAssertTrue(app.buttons["tab.search"].isSelected)
        XCTAssertTrue(search.waitForExistence(timeout: 6))
        XCTAssertFalse(app.keyboards.firstMatch.exists)
    }
}
