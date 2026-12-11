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
        case .comfortable: 32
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

    /// The languages chosen for Basa alone, most preferred first: the app's own `AppleLanguages`, the key that macOS's
    /// Language & Region settings write for one app. With none, Basa follows the system's languages. The system reads it
    /// when the app starts, so a change shows the next time Basa opens.
    static let languagesKey = "AppleLanguages"

    static var showDatabaseRows: Bool { UserDefaults.standard.bool(forKey: showDatabaseRowsKey) }

    static var launchRoute: LaunchRoute { launchRoute(in: .standard) }

    static func launchRoute(in defaults: UserDefaults) -> LaunchRoute {
        defaults.string(forKey: launchRouteKey).flatMap(LaunchRoute.init(rawValue:)) ?? .lastTabs
    }

    /// The one of `localizations` that the language chosen for the app alone (in `domain`, the app's own preferences) picks,
    /// or "" when none is chosen and the app follows the system. Only the app's domain is read: the same key in the global
    /// domain is the system's list, not a choice made for Basa.
    static func appLanguage(in defaults: UserDefaults, domain: String, among localizations: [String]) -> String {
        guard let first = (defaults.persistentDomain(forName: domain)?[languagesKey] as? [String])?.first else { return "" }
        return Bundle.preferredLocalizations(from: localizations, forPreferences: [first]).first ?? ""
    }

    /// Chooses `language` for the app alone, or "" to follow the system again.
    static func setAppLanguage(_ language: String, in defaults: UserDefaults) {
        if language.isEmpty {
            defaults.removeObject(forKey: languagesKey)
        } else {
            defaults.set([language], forKey: languagesKey)
        }
    }
}
