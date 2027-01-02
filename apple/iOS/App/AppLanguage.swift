import Foundation

/// The language Basa is shown in: the iPhone's, or one chosen for this app. A choice is the per-app language override
/// that Settings of the iPhone writes too, so both show the same one. It takes effect the next time Basa opens.
enum AppLanguage: String, CaseIterable, Identifiable {
    case system
    case english = "en"
    case korean = "ko"

    var id: String { rawValue }

    private static let key = "AppleLanguages"

    /// Each language is named in itself.
    var name: String {
        switch self {
        case .system: String(localized: "System")
        case .english: "English"
        case .korean: "한국어"
        }
    }

    /// The choice kept for the app in `domain`. The global language list is not a choice of this app.
    static func stored(in defaults: UserDefaults = .standard, domain: String = Bundle.main.bundleIdentifier ?? "") -> AppLanguage {
        guard let first = (defaults.persistentDomain(forName: domain)?[key] as? [String])?.first else { return .system }
        if first.hasPrefix("ko") { return .korean }
        return first.hasPrefix("en") ? .english : .system
    }

    func store(in defaults: UserDefaults = .standard) {
        if self == .system { defaults.removeObject(forKey: Self.key) }
        else { defaults.set([rawValue], forKey: Self.key) }
    }

    /// The language the running app is shown in, which the editor follows: "ko" or "en".
    static var running: String { Bundle.main.preferredLocalizations.first?.hasPrefix("ko") == true ? "ko" : "en" }
}
