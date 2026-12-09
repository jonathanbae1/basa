import XCTest

/// Features driven through the real controls on a vault the runner copies: hiding a page's tasks and showing them
/// again from the Pages sheet of Tasks, previewing an HTML file over the window from its frame, then giving it a tab,
/// and setting a repeat on a template.
/// `FB_VAULT` names a writable copy of `spec/fixtures/vaults/n-feedback`, or of `n-repeat` for `testSetARepeatOnATemplate`,
/// which skips on any other vault (pass `TEST_RUNNER_FB_VAULT` to xcodebuild, a fresh copy per test); each test reads the
/// vault's files to check what the app wrote.
final class FeedbackTests: XCTestCase {
    private var vault = ""

    override func setUpWithError() throws {
        continueAfterFailure = false
        guard let path = ProcessInfo.processInfo.environment["FB_VAULT"] else { throw XCTSkip("FB_VAULT is not set") }
        vault = path
    }

    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-vault", vault, "-ApplePersistenceIgnoreState", "YES"]
        app.launch()
        return app
    }

    private func file(_ relative: String) throws -> String {
        try String(contentsOfFile: (vault as NSString).appendingPathComponent(relative), encoding: .utf8)
    }

    private func waitForFile(_ relative: String, _ condition: (String) -> Bool) -> Bool {
        for _ in 0..<40 {
            if let text = try? file(relative), condition(text) { return true }
            Thread.sleep(forTimeInterval: 0.25)
        }
        return false
    }

    func testHideAndShowAPagesTasks() throws {
        let app = launch()
        defer { app.terminate() }
        let any = app.descendants(matching: .any)
        let tasks = any["sidebar.tasks"]
        XCTAssertTrue(tasks.waitForExistence(timeout: 20))
        tasks.click()
        let oldChild = any["tasks.text.fbOldChild000001.0"]
        let live = any["tasks.text.fbLivePage000001.0"]
        XCTAssertTrue(oldChild.waitForExistence(timeout: 20), "the subpage's task is listed before hiding")
        // Old has no tasks of its own, so Tasks has no group for it: it is hidden from its sidebar row's menu
        let row = any.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label == %@", "sidebar.row.", "Old")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 20))
        row.rightClick()
        let hide = app.menuItems["Hide Tasks from Tasks"]
        XCTAssertTrue(hide.waitForExistence(timeout: 10))
        hide.click()

        XCTAssertTrue(waitForFile("Old.md") { $0.contains("hideTasks: true") }, "Old.md has no hideTasks key")
        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: oldChild)
        waitForExpectations(timeout: 15)
        XCTAssertTrue(live.exists, "another page's task stays listed")
        XCTAssertFalse(try file("Old/Child.md").contains("hideTasks"), "the subpage's file is not written")

        // the Pages sheet lists Old with its checkbox off; its subpage's tasks are not read while Old hides them, so the
        // subpage is not listed under it until Old is on again
        let pages = any["tasks.pages"]
        XCTAssertTrue(pages.waitForExistence(timeout: 10))
        pages.click()
        let oldToggle = any["tasks.pages.toggle.fbOldPage0000001"]
        XCTAssertTrue(oldToggle.waitForExistence(timeout: 10))
        XCTAssertEqual(oldToggle.value as? Int, 0, "Old is listed as hidden")
        oldToggle.click()
        XCTAssertTrue(waitForFile("Old.md") { !$0.contains("hideTasks") }, "turning Old on removes the key")
        any["tasks.pages.done"].click()
        XCTAssertTrue(oldChild.waitForExistence(timeout: 15), "the subpage's task is listed again")

        // the group menu of a listed page hides that page
        let groupMenu = any["tasks.hide.fbLivePage000001"]
        XCTAssertTrue(groupMenu.waitForExistence(timeout: 10))
        groupMenu.click()
        let hideGroup = app.menuItems["Hide This Page's Tasks"]
        XCTAssertTrue(hideGroup.waitForExistence(timeout: 10))
        hideGroup.click()
        XCTAssertTrue(waitForFile("Live.md") { $0.contains("hideTasks: true") }, "Live.md has no hideTasks key")
        expectation(for: gone, evaluatedWith: live)
        waitForExpectations(timeout: 15)
    }

    func testPreviewAnHtmlFileOverTheWindowAndOpenItInATab() throws {
        let app = launch()
        defer { app.terminate() }
        let any = app.descendants(matching: .any)
        let row = any.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label == %@", "sidebar.row.", "Dash")).firstMatch
        if !row.waitForExistence(timeout: 10) {
            let parent = any.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label == %@", "sidebar.toggle.", "Expand Work")).firstMatch
            XCTAssertTrue(parent.waitForExistence(timeout: 20))
            parent.click()
        }
        XCTAssertTrue(row.waitForExistence(timeout: 20))
        row.click()
        let web = app.webViews.firstMatch
        XCTAssertTrue(web.waitForExistence(timeout: 20))
        let open = web.buttons["Open"]
        XCTAssertTrue(open.waitForExistence(timeout: 20), "the HTML frame has no Open button")
        // the button sits under the 600-point frame, below the window's fold
        for _ in 0..<20 where !open.isHittable { web.scroll(byDeltaX: 0, deltaY: -200) }
        open.click()

        // a preview over the window, with the page's tab still the only tab
        let preview = any["htmlpreview.view"]
        XCTAssertTrue(preview.waitForExistence(timeout: 20), "the preview did not open")
        XCTAssertTrue(app.webViews.staticTexts["Wide dashboard marker"].waitForExistence(timeout: 20), "the file's text is not shown")
        XCTAssertFalse(any["tabs.tab.1"].exists, "the preview opened a tab")
        app.typeKey(.escape, modifierFlags: [])
        expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: preview)
        waitForExpectations(timeout: 10)

        // Open in Tab gives the file a tab of its own after the page's, which stays on the page
        for _ in 0..<20 where !open.isHittable { web.scroll(byDeltaX: 0, deltaY: -200) }
        open.click()
        let openInTab = any["htmlpreview.openTab"]
        XCTAssertTrue(openInTab.waitForExistence(timeout: 20))
        openInTab.click()
        let viewer = any["htmlfile.view"]
        XCTAssertTrue(viewer.waitForExistence(timeout: 20), "the viewer did not open in a tab")
        XCTAssertFalse(preview.exists, "the preview stayed over the tab")
        let pageTab = any["tabs.tab.0"], viewerTab = any["tabs.tab.1"]
        XCTAssertTrue(viewerTab.waitForExistence(timeout: 10), "the viewer did not open in a new tab")
        pageTab.click()
        XCTAssertTrue(web.buttons["Open"].waitForExistence(timeout: 20), "the page's tab no longer shows the page")
        XCTAssertTrue(viewerTab.exists, "the viewer's tab closed")
    }

    /// Setting a repeat on a template through its Repeat control, which is a menu the automation probe cannot drive. Runs on a
    /// copy of `spec/fixtures/vaults/n-repeat` (`FB_VAULT`, as the other tests).
    func testSetARepeatOnATemplate() throws {
        guard FileManager.default.fileExists(atPath: (vault as NSString).appendingPathComponent("Templates/Weekly review.md")) else {
            throw XCTSkip("FB_VAULT is not a copy of n-repeat")
        }
        let app = launch()
        defer { app.terminate() }
        let any = app.descendants(matching: .any)
        let row = any.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label == %@", "sidebar.row.", "Weekly review")).firstMatch
        if !row.waitForExistence(timeout: 10) {
            let parent = any.matching(NSPredicate(format: "identifier BEGINSWITH %@ AND label == %@", "sidebar.toggle.", "Expand Templates")).firstMatch
            XCTAssertTrue(parent.waitForExistence(timeout: 20))
            parent.click()
        }
        XCTAssertTrue(row.waitForExistence(timeout: 20))
        row.click()
        let web = app.webViews.firstMatch
        let control = web.descendants(matching: .any).matching(NSPredicate(format: "label == %@", "Repeat")).firstMatch
        XCTAssertTrue(control.waitForExistence(timeout: 20), "the template has no Repeat control")
        control.click()
        let weekly = web.descendants(matching: .any).matching(NSPredicate(format: "label == %@ OR title == %@ OR value == %@", "Every week", "Every week", "Every week")).firstMatch
        XCTAssertTrue(weekly.waitForExistence(timeout: 10), "the Repeat menu has no Every week")
        weekly.click()
        XCTAssertTrue(waitForFile("Templates/Weekly review.md") { $0.contains("repeat: weekly") }, "the template's file has no repeat key")
        XCTAssertTrue(waitForFile("Templates.md") { $0.contains("repeatScheduler:") }, "the first repeat names no device")
    }
}
