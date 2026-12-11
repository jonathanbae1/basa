import XCTest

/// The Tasks screen over a temporary vault: the checkbox of a task that is not checked yet takes a click in its middle
/// (the box is a stroke over a clear fill, so its middle used to pass the click through), and the page file follows.
final class TasksScreenTests: XCTestCase {
    func testClickingAnEmptyCheckboxChecksTheTaskInItsPageAndAgainUnchecksIt() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let state = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        try fm.createDirectory(at: state, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root); try? fm.removeItem(at: state) }
        let page = root.appendingPathComponent("Chores.md")
        try Data("---\nid: chores\n---\n- [ ] Water the plants\n- [ ] Pay the rent 📅 2026-12-20 09:30\n".utf8).write(to: page)

        let app = XCUIApplication()
        app.launchArguments = ["-vault", root.path, "-ApplePersistenceIgnoreState", "YES"]
        app.launchEnvironment["BASA_STATE_DIR"] = state.path
        app.launch()
        defer { app.terminate() }

        let any = app.descendants(matching: .any)
        let tasks = any["sidebar.tasks"]
        XCTAssertTrue(tasks.waitForExistence(timeout: 20), "sidebar.tasks did not appear")
        tasks.click()
        XCTAssertTrue(any["tasks.view"].waitForExistence(timeout: 15), "the Tasks screen did not open")

        func text() -> String { (try? String(contentsOf: page, encoding: .utf8)) ?? "" }
        func waitFor(_ fragment: String, present: Bool = true) -> Bool {
            let deadline = Date().addingTimeInterval(10)
            while Date() < deadline {
                if text().contains(fragment) == present { return true }
                usleep(100_000)
            }
            return false
        }

        let box = app.buttons.matching(NSPredicate(format: "label == 'Mark complete'")).firstMatch
        XCTAssertTrue(box.waitForExistence(timeout: 15), "no task checkbox on the Tasks screen")
        box.click()
        XCTAssertTrue(waitFor("- [x] Water the plants"), "the click did not check the task; the page is:\n\(text())")
        XCTAssertTrue(text().contains("- [ ] Pay the rent"), "only the clicked task changes")

        // a checked task leaves the Open list once it has settled; All keeps it to uncheck again
        any["tasks.filter"].radioButtons.element(boundBy: 3).click()
        let back = app.buttons.matching(NSPredicate(format: "label == 'Mark incomplete'")).firstMatch
        XCTAssertTrue(back.waitForExistence(timeout: 15), "the checked task is not listed under All")
        back.click()
        XCTAssertTrue(waitFor("- [ ] Water the plants"), "the second click did not uncheck the task; the page is:\n\(text())")
    }
}
