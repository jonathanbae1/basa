import Foundation

// New in Basa: the themes the app can draw with and the one that is chosen. The bundled themes are the JSON
// files of `Resources/Themes`; the ones a person imports are kept as text in the app's settings (UserDefaults), never in a vault.
// The choice is one app-wide setting, not a vault's preference: a vault that is opened on a Mac with a theme chosen looks the
// way that Mac's person set it. No chosen theme is "Default", the light, dark and accent choices of the vault as they were.

extension AppSettings {
    /// The id of the chosen theme; absent for the default look.
    static let colorThemeKey = "basa.colorTheme"
    /// The themes a person imported: an array of each theme file's text.
    static let importedThemesKey = "basa.themes.imported"
    /// Counts the imports, so a window that draws with the chosen theme draws again when the file of that theme was imported anew.
    static let themesRevisionKey = "basa.themes.revision"
}

enum ThemeLibrary {
    /// The themes of `Resources/Themes`, by family (the palette's project) and, inside one, light before dark and then from the
    /// lighter page to the darker. A file that does not parse is logged and left out, so one bad file cannot take the others down;
    /// `ThemeTests` fails on it.
    static let bundled: [Theme] = loadBundled(in: .main)

    static func loadBundled(in bundle: Bundle) -> [Theme] {
        guard let directory = bundle.url(forResource: "Themes", withExtension: nil),
              let files = try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil) else { return [] }
        let themes = files.filter { $0.pathExtension == "json" }.compactMap { file -> Theme? in
            do {
                return try Theme.parse(Data(contentsOf: file))
            } catch {
                NSLog("Basa: the bundled theme %@ does not load: %@", file.lastPathComponent, error.localizedDescription)
                return nil
            }
        }
        return themes.sorted { lhs, rhs in
            let (a, b) = (lhs.origin?.name ?? "", rhs.origin?.name ?? "")
            if a != b { return a.localizedStandardCompare(b) == .orderedAscending }
            if lhs.isDark != rhs.isDark { return !lhs.isDark }
            return (RGBA(hex: lhs.tokens["surface-page"] ?? "")?.luminance ?? 0) > (RGBA(hex: rhs.tokens["surface-page"] ?? "")?.luminance ?? 0)
        }
    }

    /// The themes a person imported, in the order they were added. A stored text that no longer parses is left out.
    static func imported(defaults: UserDefaults = .standard) -> [Theme] {
        (defaults.stringArray(forKey: AppSettings.importedThemesKey) ?? []).compactMap { try? Theme.parse(Data($0.utf8)) }
    }

    static func all(defaults: UserDefaults = .standard, bundled: [Theme] = ThemeLibrary.bundled) -> [Theme] {
        bundled + imported(defaults: defaults)
    }

    static func theme(id: String?, defaults: UserDefaults = .standard, bundled: [Theme] = ThemeLibrary.bundled) -> Theme? {
        guard let id, !id.isEmpty else { return nil }
        return all(defaults: defaults, bundled: bundled).first { $0.id == id }
    }

    /// The chosen theme; nil for Default, also when the chosen id names a theme that is gone.
    static func selected(defaults: UserDefaults = .standard, bundled: [Theme] = ThemeLibrary.bundled) -> Theme? {
        theme(id: defaults.string(forKey: AppSettings.colorThemeKey), defaults: defaults, bundled: bundled)
    }

    /// What importing a theme file did: the theme as it is kept and the places it falls below the contrast rule.
    struct Imported: Equatable {
        let theme: Theme
        let contrastProblems: [String]
    }

    /// Adds the theme the file at `url` holds, or replaces the imported theme with the same id. Throws `ThemeError` when the file
    /// is not a theme, and when a theme that ships with the app has the id: an imported theme never hides a bundled one.
    @discardableResult
    static func importTheme(from url: URL, defaults: UserDefaults = .standard, bundled: [Theme] = ThemeLibrary.bundled) throws -> Imported {
        let data = try Data(contentsOf: url)
        let theme = try Theme.parse(data)
        if bundled.contains(where: { $0.id == theme.id }) {
            throw ThemeError.invalid([String(localized: "A theme that ships with Basa already has the id \"\(theme.id)\"; give yours another \"id\".")])
        }
        guard let text = String(data: data, encoding: .utf8) else { throw ThemeError.notJSON }
        var stored = defaults.stringArray(forKey: AppSettings.importedThemesKey) ?? []
        stored.removeAll { (try? Theme.parse(Data($0.utf8)))?.id == theme.id }
        stored.append(text)
        defaults.set(stored, forKey: AppSettings.importedThemesKey)
        defaults.set(defaults.integer(forKey: AppSettings.themesRevisionKey) + 1, forKey: AppSettings.themesRevisionKey)
        return Imported(theme: theme, contrastProblems: theme.contrastProblems)
    }

    /// Forgets an imported theme; when it was the chosen one the choice goes back to Default.
    static func removeImported(id: String, defaults: UserDefaults = .standard) {
        let stored = (defaults.stringArray(forKey: AppSettings.importedThemesKey) ?? []).filter { (try? Theme.parse(Data($0.utf8)))?.id != id }
        defaults.set(stored, forKey: AppSettings.importedThemesKey)
        defaults.set(defaults.integer(forKey: AppSettings.themesRevisionKey) + 1, forKey: AppSettings.themesRevisionKey)
        if defaults.string(forKey: AppSettings.colorThemeKey) == id { defaults.removeObject(forKey: AppSettings.colorThemeKey) }
    }

    /// Chooses the theme `id`, or Default for nil, and makes the open editors and the shell's appearance follow.
    @MainActor
    static func choose(_ id: String?, vaultRoot: URL?, defaults: UserDefaults = .standard) {
        if let id, theme(id: id, defaults: defaults) != nil {
            defaults.set(id, forKey: AppSettings.colorThemeKey)
        } else {
            defaults.removeObject(forKey: AppSettings.colorThemeKey)
        }
        EditorSettings.applyAppearance(of: VaultPreferences(root: vaultRoot))
        EditorPreferences.refreshAll()
    }
}
