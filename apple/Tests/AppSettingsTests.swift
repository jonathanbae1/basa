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

    func testAppLanguageIsTheAppsOwnChoiceOrSystem() throws {
        let suite = "AppSettingsTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let languages = ["en", "ko"]

        XCTAssertEqual(AppSettings.appLanguage(in: defaults, domain: suite, among: languages), "", "no choice of its own: System")
        AppSettings.setAppLanguage("ko", in: defaults)
        XCTAssertEqual(defaults.persistentDomain(forName: suite)?[AppSettings.languagesKey] as? [String], ["ko"])
        XCTAssertEqual(AppSettings.appLanguage(in: defaults, domain: suite, among: languages), "ko")
        defaults.set(["ko-KR", "en-US"], forKey: AppSettings.languagesKey)
        XCTAssertEqual(AppSettings.appLanguage(in: defaults, domain: suite, among: languages), "ko", "a region tag System Settings writes")
        AppSettings.setAppLanguage("", in: defaults)
        XCTAssertNil(defaults.persistentDomain(forName: suite)?[AppSettings.languagesKey], "System removes the app's own list")
        XCTAssertEqual(AppSettings.appLanguage(in: defaults, domain: suite, among: languages), "")
    }

    func testSidebarDensityHeights() {
        XCTAssertEqual(SidebarDensity.compact.rowHeight, 26)
        XCTAssertEqual(SidebarDensity.comfortable.rowHeight, 32)
    }
}
