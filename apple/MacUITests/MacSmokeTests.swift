import XCTest

/// Launches the Mac shell over fake data or a temporary writable vault.
final class MacSmokeTests: XCTestCase {
    func testLaunchShowsWindowAndSearchField() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-store", "YES"]
        app.launch()
        defer { app.terminate() }

        XCTAssertTrue(app.windows.firstMatch.waitForExistence(timeout: 15), "the main window did not appear")
        // the search field is in the ⌘P palette, which the sidebar's Search row opens
        let opener = app.descendants(matching: .any)["sidebar.search"]
        XCTAssertTrue(opener.waitForExistence(timeout: 15), "sidebar.search did not appear")
        opener.click()
        let search = app.textFields["search.field"]
        XCTAssertTrue(search.waitForExistence(timeout: 15), "search.field did not appear")
    }

    /// Home's Today button asks the store for the daily note and shows its page.
    func testTodayButtonOpensAPage() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-store", "YES"]
        app.launch()
        defer { app.terminate() }

        let today = app.buttons["home.today"]
        XCTAssertTrue(today.waitForExistence(timeout: 15), "home.today did not appear")
        XCTAssertFalse(app.descendants(matching: .any)["page.view"].exists)
        today.click()
        XCTAssertTrue(app.descendants(matching: .any)["page.view"].waitForExistence(timeout: 15), "no page opened")
    }

    func testTagRouteOpensASpecificPage() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-store", "YES"]
        app.launch()
        defer { app.terminate() }

        let any = app.descendants(matching: .any)
        let tags = any["sidebar.tags"]
        XCTAssertTrue(tags.waitForExistence(timeout: 15))
        tags.click()
        let chip = any["tags.chip.project"]
        XCTAssertTrue(chip.waitForExistence(timeout: 15))
        chip.click()
        let result = any["tags.page.basa"]
        XCTAssertTrue(result.waitForExistence(timeout: 15))
        result.click()
        XCTAssertTrue(any["page.view"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.descendants(matching: .any)
            .matching(NSPredicate(format: "identifier BEGINSWITH 'tabs.tab.' AND label == 'Basa'")).firstMatch.exists)
    }

    func testDailyBarSkipsMissingNotesButItsMonthCanCreateOne() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let journal = root.appendingPathComponent("Journal")
        try fm.createDirectory(at: journal, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        try Data("---\nid: journal\nkind: journal\n---\n".utf8).write(to: root.appendingPathComponent("Journal.md"))
        for (day, id, title) in [("02", "before", "Before"), ("05", "middle", "Middle"), ("09", "after", "After")] {
            let bytes = "---\nid: \(id)\ntitle: \(title)\ntags: [daily-route]\n---\nExisting note.\n"
            try Data(bytes.utf8).write(to: journal.appendingPathComponent("2026-11-\(day).md"))
        }
        let app = XCUIApplication()
        app.launchArguments = ["-vault", root.path, "-ApplePersistenceIgnoreState", "YES"]
        app.launch()
        defer { app.terminate() }

        let any = app.descendants(matching: .any)
        let tags = any["sidebar.tags"]
        XCTAssertTrue(tags.waitForExistence(timeout: 15))
        tags.click()
        let chip = any["tags.chip.daily-route"]
        XCTAssertTrue(chip.waitForExistence(timeout: 15))
        chip.click()
        let middle = any["tags.page.middle"]
        XCTAssertTrue(middle.waitForExistence(timeout: 15))
        middle.click()

        let previous = app.buttons["Previous daily note"]
        XCTAssertTrue(previous.waitForExistence(timeout: 15))
        previous.click()
        let before = any.matching(NSPredicate(format: "identifier BEGINSWITH 'tabs.tab.' AND label == 'Before'")).firstMatch
        XCTAssertTrue(before.waitForExistence(timeout: 15))
        let missing = journal.appendingPathComponent("2026-11-04.md")
        XCTAssertFalse(fm.fileExists(atPath: missing.path))

        any["daily.date"].click()
        let day = any["daily.day.2026-11-04"]
        XCTAssertTrue(day.waitForExistence(timeout: 15))
        day.click()
        let created = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in fm.fileExists(atPath: missing.path) }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [created], timeout: 15), .completed)
    }

    func testSidebarRowActionsRenameHoveredPageWithoutOpeningIt() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-store", "YES", "-basa.sidebar.pagesExpanded", "YES"]
        app.launch()
        defer { app.terminate() }

        let any = app.descendants(matching: .any)
        let target = any["sidebar.row.projects"]
        XCTAssertTrue(target.waitForExistence(timeout: 15))
        let current = any["sidebar.row.lonely"]
        XCTAssertTrue(current.waitForExistence(timeout: 10))
        current.click()

        func tab(_ title: String) -> XCUIElement {
            any.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label == %@", "tabs.tab.", title)).firstMatch
        }
        XCTAssertTrue(tab("Lonely page").waitForExistence(timeout: 10))

        target.hover()
        let actions = any["sidebar.actions.tree.projects"]
        XCTAssertTrue(actions.waitForExistence(timeout: 5))
        actions.click()

        let rename = app.menuItems["Rename"]
        XCTAssertTrue(rename.waitForExistence(timeout: 5))
        rename.click()
        XCTAssertTrue(any["sidebar.rename.projects"].waitForExistence(timeout: 5))
        XCTAssertTrue(tab("Lonely page").exists)
        XCTAssertFalse(tab("Projects").exists)
        app.typeKey(.escape, modifierFlags: [])
    }

    func testTrashCancelLeavesThePageAvailableToRestore() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        let page = root.appendingPathComponent("Report.md")
        let original = Data("---\nid: a14report\n---\nQuarterly report.\n".utf8)
        try original.write(to: page)
        let app = XCUIApplication()
        app.launchArguments = ["-vault", root.path, "-ApplePersistenceIgnoreState", "YES"]
        app.launch()
        defer { app.terminate() }

        let any = app.descendants(matching: .any)
        let row = any["sidebar.row.a14report"]
        XCTAssertTrue(row.waitForExistence(timeout: 15))
        row.rightClick()
        let move = app.menuItems["Move to Trash"]
        XCTAssertTrue(move.waitForExistence(timeout: 10))
        move.click()
        any["sidebar.trash"].click()

        let delete = app.buttons["Delete Forever"]
        XCTAssertTrue(delete.waitForExistence(timeout: 15))
        XCTAssertFalse(fm.fileExists(atPath: page.path))
        delete.click()
        let cancel = app.buttons["Cancel"]
        XCTAssertTrue(cancel.waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Delete “Report” forever?"].exists)
        cancel.click()

        let restore = app.buttons["Restore"]
        XCTAssertTrue(restore.waitForExistence(timeout: 10))
        restore.click()
        let restored = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in fm.fileExists(atPath: page.path) }, object: nil)
        XCTAssertEqual(XCTWaiter.wait(for: [restored], timeout: 15), .completed)
        XCTAssertEqual(try Data(contentsOf: page), original)
    }
}
