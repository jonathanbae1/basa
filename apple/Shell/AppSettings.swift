import Foundation
import CoreGraphics

enum LaunchRoute: String, CaseIterable, Sendable {
    case home, lastTabs
}

enum SidebarDensity: String, CaseIterable, Sendable {
    case compact, comfortable

    var rowHeight: CGFloat {
        switch self {
        case .compact: 26
        case .comfortable: 30
        }
    }
}

enum AppSettings {
    static let launchRouteKey = "basa.launchRoute"
    static let sidebarDensityKey = "basa.sidebar.density"
    /// The Settings category shown last (a `SettingsCategory` id: `general`, `editor`, `appearance`, `files`, `templates`, `calendar`, `sync`,
    /// `agents`, `hotkeys` or `about`; `calendars`, the id of the four-tab window, still opens Calendar); the window opens on it.
    static let settingsTabKey = "basa.settings.tab"
    /// Whether the sidebar lists a database's rows under it; off unless the person turns it on (Settings → Appearance).
    static let showDatabaseRowsKey = "basa.sidebar.databaseRows"

    static var showDatabaseRows: Bool { UserDefaults.standard.bool(forKey: showDatabaseRowsKey) }

    static var launchRoute: LaunchRoute { launchRoute(in: .standard) }

    static func launchRoute(in defaults: UserDefaults) -> LaunchRoute {
        defaults.string(forKey: launchRouteKey).flatMap(LaunchRoute.init(rawValue:)) ?? .lastTabs
    }
}
