import SwiftUI

// The editor settings of the open vault the shell reads on both platforms (accents, theme); the Settings window that
// changes them is Mac/SettingsView.swift.

enum EditorSettings {
    /// The accents of `editor/src/host/preferences.ts` with their swatch colors in the light and dark theme
    /// (`editor/src/app/styles/tokens.css`).
    static let accents: [(name: String, light: Color, dark: Color)] = [
        ("ember", Color(hex: 0xc0582f), Color(hex: 0xe27d50)),
        ("ocean", Color(hex: 0x1e88d8), Color(hex: 0x4aa8f0)),
        ("aqua", Color(hex: 0x0a9bc4), Color(hex: 0x2ec4e8)),
        ("violet", Color(hex: 0x6b5cf0), Color(hex: 0x9d90ff)),
        ("forest", Color(hex: 0x2f8f5b), Color(hex: 0x4fbf82)),
        ("rose", Color(hex: 0xd63f6e), Color(hex: 0xf06a94)),
        ("amber", Color(hex: 0xc97a0a), Color(hex: 0xf0a830)),
        ("graphite", Color(hex: 0x4b5563), Color(hex: 0xb4bcc8)),
    ]

    /// Makes the shell follow the theme of `preferences`: `System` leaves the appearance to the system. A chosen colour theme
    /// (`ThemeLibrary`) sets the appearance it was made for instead.
    static func applyAppearance(of preferences: VaultPreferences?, colorTheme: Theme? = ThemeLibrary.selected()) {
        let theme = colorTheme?.appearance.rawValue ?? (try? preferences?.stored())?["theme"] as? String
        #if os(macOS)
        switch theme {
        case "light": NSApplication.shared.appearance = NSAppearance(named: .aqua)
        case "dark": NSApplication.shared.appearance = NSAppearance(named: .darkAqua)
        default: NSApplication.shared.appearance = nil
        }
        #else
        let style: UIUserInterfaceStyle = switch theme {
        case "light": .light
        case "dark": .dark
        default: .unspecified
        }
        for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
            for window in scene.windows { window.overrideUserInterfaceStyle = style }
        }
        #endif
    }
}

extension Color {
    init(hex: UInt32) {
        self.init(
            red: Double((hex >> 16) & 0xff) / 255,
            green: Double((hex >> 8) & 0xff) / 255,
            blue: Double(hex & 0xff) / 255
        )
    }
}

extension EditorSettings {
    /// The color of the accent called `name` in the light or dark theme; an unknown name gives the default accent.
    static func accentColor(named name: String?, dark: Bool) -> Color {
        let fallback = VaultPreferences.defaults["accent"] as? String
        let accent = accents.first { $0.name == name } ?? accents.first { $0.name == fallback } ?? accents[0]
        return dark ? accent.dark : accent.light
    }
}

extension EnvironmentValues {
    /// The accent the Settings window chose for the open vault, as a color for drawing that `tint` cannot reach (the
    /// selected sidebar row, the graph). `VaultAccent` sets it together with the tint.
    @Entry var vaultAccent = Color.accentColor
}

/// Makes a window follow the accent chosen in Settings for the vault at `root`: it tints the controls and sets
/// `vaultAccent`. The accent is read from the same UserDefaults object the editor and the Settings window write, so a
/// change from either shows at once. While a colour theme is chosen (`ThemeLibrary`, an app-wide setting) the theme's accent is
/// the accent, and the palette of the theme is set for the views below (`ShellThemeStyle`, `shellPalette`).
private struct VaultAccent: ViewModifier {
    @AppStorage private var stored: Data?
    @AppStorage(AppSettings.colorThemeKey) private var colorThemeID = ""
    // read so that importing a theme again under the id that is chosen draws the new colors
    @AppStorage(AppSettings.themesRevisionKey) private var themesRevision = 0
    @Environment(\.colorScheme) private var colorScheme

    init(root: URL?) {
        _stored = AppStorage(VaultPreferences(root: root)?.key ?? "basa.preferences")
    }

    private var palette: ShellPalette? {
        _ = themesRevision
        return ThemeLibrary.theme(id: colorThemeID).map(ShellPalette.init)
    }

    private func color(palette: ShellPalette?) -> Color {
        if let palette { return palette.accent }
        let name = stored
            .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["accent"] as? String
        return EditorSettings.accentColor(named: name, dark: colorScheme == .dark)
    }

    func body(content: Content) -> some View {
        let palette = palette
        let accent = color(palette: palette)
        return content
            .tint(accent)
            .environment(\.vaultAccent, accent)
            .modifier(ShellThemeStyle(palette: palette))
    }
}

extension View {
    func vaultAccent(root: URL?) -> some View {
        modifier(VaultAccent(root: root))
    }
}
