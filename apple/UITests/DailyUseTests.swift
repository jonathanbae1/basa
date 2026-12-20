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

    func testRescheduledTaskCanBeCompletedFromItsNewSection() {
        app.launch()
        tap("shell.capture")
        tap("Task")
        let name = "Bring map \(UUID().uuidString.prefix(6))"
        let field = app.textViews["capture.text"]
        field.tap()
        field.typeText(name)
        tap("capture.save")
        tap("tab.tasks")
        let schedule = app.buttons.matching(NSPredicate(
            format: "identifier BEGINSWITH 'tasks.schedule.' AND label CONTAINS %@", name
        )).firstMatch
        XCTAssertTrue(schedule.waitForExistence(timeout: 6))
        let toggleID = schedule.identifier.replacingOccurrences(of: "tasks.schedule.", with: "tasks.toggle.")
        schedule.tap()
        tap("schedule.save")
        XCTAssertTrue(app.buttons["schedule.save"].waitForNonExistence(timeout: 6))
        tap(toggleID)
        XCTAssertTrue(app.buttons[toggleID].waitForNonExistence(timeout: 6))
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
        let childRow = app.buttons.matching(NSPredicate(
            format: "identifier BEGINSWITH 'drawer.page.' AND label CONTAINS %@", childTitle
        )).firstMatch
        XCTAssertFalse(childRow.exists, "Drawer should stay collapsed until explicitly expanded")
        expandButton.tap()
        XCTAssertEqual(expandButton.value as? String, "Expanded")
        XCTAssertTrue(childRow.waitForExistence(timeout: 4))
        // Collapsing manually and reopening the drawer keeps it collapsed.
        expandButton.tap()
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
}
