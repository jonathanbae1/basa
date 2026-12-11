import XCTest
@testable import Basa

final class AppSettingsTests: XCTestCase {
    func testLaunchRouteDefaultsAndStoredValues() throws {
        let suite = "AppSettingsTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        XCTAssertEqual(AppSettings.launchRoute(in: defaults), .lastTabs)
        defaults.set(LaunchRoute.home.rawValue, forKey: AppSettings.launchRouteKey)
        XCTAssertEqual(AppSettings.launchRoute(in: defaults), .home)
        defaults.set(LaunchRoute.lastTabs.rawValue, forKey: AppSettings.launchRouteKey)
        XCTAssertEqual(AppSettings.launchRoute(in: defaults), .lastTabs)
        defaults.set("unknown", forKey: AppSettings.launchRouteKey)
        XCTAssertEqual(AppSettings.launchRoute(in: defaults), .lastTabs)
    }

    func testSidebarDensityHeights() {
        XCTAssertEqual(SidebarDensity.compact.rowHeight, 26)
        XCTAssertEqual(SidebarDensity.comfortable.rowHeight, 32)
    }
}
