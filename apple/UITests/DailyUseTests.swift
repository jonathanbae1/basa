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
        screenshot("Vault drawer")
        tap("drawer.tasks")
        XCTAssertTrue(app.buttons["tab.tasks"].waitForExistence(timeout: 6))
        tap("tab.inbox")
        XCTAssertTrue(app.buttons["tab.inbox"].isSelected)
        screenshot("Inbox")
    }
}
