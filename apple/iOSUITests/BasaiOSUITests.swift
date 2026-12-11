import XCTest

/// Spike (a) in the simulator: the first screen shows values that only the Rust core can produce.
final class BasaiOSUITests: XCTestCase {
    func testFirstScreenShowsRustValues() throws {
        let app = XCUIApplication()
        app.launch()
        let version = app.staticTexts["ffi-version"]
        let lines = app.staticTexts["ffi-lines"]
        XCTAssertTrue(version.waitForExistence(timeout: 20))
        XCTAssertTrue(lines.waitForExistence(timeout: 20))
        XCTAssertEqual(version.label, "core_version: 0.1.1")
        XCTAssertEqual(lines.label, "fixture_page(1200): 1200 lines, 20399 bytes")
    }
}
