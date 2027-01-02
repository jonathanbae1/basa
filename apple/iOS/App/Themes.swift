import Observation
import SwiftUI

// Colour themes in the format of `docs/themes.md`: the bundled ones of `resources/Themes` and the ones imported on this
// iPhone. A theme is a setting of the app, never of a workspace.

struct ColorTheme: Codable, Equatable, Identifiable {
    struct Origin: Codable, Equatable {
        let name: String
        let url: String
        let license: String
        let copyright: String
    }

    let format: Int
    let id: String
    var name: String
    let appearance: String
    var origin: Origin?
    var shell: [String: String]
    let tokens: [String: String]

    var dark: Bool { appearance == "dark" }
    var family: String { origin?.name ?? "" }

    /// The shell's own colours. Anything else a file names is dropped.
    static let shellKeys = ["sidebar", "panel", "sidebar-selection", "primary-action", "secondary-action", "toolbar",
                            "chart-current", "chart-recent", "chart-upcoming"]

    /// What the editor reads (`ColorTheme` of the bridge).
    var editorValue: [String: Any] { ["id": id, "name": name, "appearance": appearance, "tokens": tokens] }

    func token(_ key: String) -> UInt32? { tokens[key].flatMap(Self.rgba) }
    func shellColor(_ key: String) -> UInt32? { shell[key].flatMap(Self.rgba) }

    /// `#rgb`, `#rrggbb` or `#rrggbbaa` as 0xRRGGBBAA.
    static func rgba(_ text: String) -> UInt32? {
        guard text.hasPrefix("#") else { return nil }
        let hex = text.dropFirst()
        guard hex.allSatisfy(\.isHexDigit), let value = UInt32(hex, radix: 16) else { return nil }
        switch hex.count {
        case 3:
            let red = (value >> 8) & 0xf, green = (value >> 4) & 0xf, blue = value & 0xf
            return (red * 17) << 24 | (green * 17) << 16 | (blue * 17) << 8 | 0xff
        case 6: return value << 8 | 0xff
        case 8: return value
        default: return nil
        }
    }
}

struct ThemeError: LocalizedError, Equatable {
    let errorDescription: String?
    init(_ description: String) { errorDescription = description }
}

extension ColorTheme {
    /// Reads and checks a theme file. `vocabulary` is the token names a bundled theme sets.
    static func read(_ data: Data, vocabulary: Set<String>, bundled: Set<String>) throws -> ColorTheme {
        guard data.count <= 1_048_576 else { throw ThemeError(String(localized: "This theme file is too large.")) }
        guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw ThemeError(String(localized: "This file is not a theme."))
        }
        guard (object["format"] as? NSNumber)?.intValue == 1 else {
            throw ThemeError(String(localized: "Unsupported theme format. Expected format 1."))
        }
        guard var theme = try? JSONDecoder().decode(ColorTheme.self, from: data) else {
            throw ThemeError(String(localized: "This theme is missing a name, appearance, sidebar color or tokens."))
        }
        theme.shell = theme.shell.filter { shellKeys.contains($0.key) }
        theme.name = theme.name.trimmingCharacters(in: .whitespacesAndNewlines)
        try theme.validate(vocabulary: vocabulary, bundled: bundled)
        return theme
    }

    func validate(vocabulary: Set<String>, bundled: Set<String>) throws {
        let allowed = Set("abcdefghijklmnopqrstuvwxyz0123456789-")
        guard !id.isEmpty, id.count <= 64, !id.hasPrefix("-"), id.allSatisfy(allowed.contains) else {
            throw ThemeError(String(localized: "Invalid theme id. Use 1–64 lowercase letters, digits or hyphens."))
        }
        guard !bundled.contains(id) else { throw ThemeError(String(localized: "A bundled theme already uses the id \(id).")) }
        guard !name.isEmpty else { throw ThemeError(String(localized: "No theme name.")) }
        guard appearance == "light" || appearance == "dark" else {
            throw ThemeError(String(localized: "Appearance must be light or dark."))
        }
        guard shell["sidebar"] != nil else { throw ThemeError(String(localized: "Invalid color for \("shell.sidebar").")) }
        for (key, value) in shell where Self.rgba(value) == nil {
            throw ThemeError(String(localized: "Invalid color for \("shell.\(key)")."))
        }
        if let missing = vocabulary.subtracting(tokens.keys).sorted().first {
            throw ThemeError(String(localized: "Missing token: \(missing)"))
        }
        if let unknown = Set(tokens.keys).subtracting(vocabulary).sorted().first {
            throw ThemeError(String(localized: "Unknown token: \(unknown)"))
        }
        let shadow = Set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,()%-")
        for (key, value) in tokens {
            let valid = key == "shadow-popover"
                ? (1...200).contains(value.utf8.count) && value.allSatisfy(shadow.contains)
                : Self.rgba(value) != nil
            guard valid else { throw ThemeError(String(localized: "Invalid color for \(key).")) }
        }
    }

    /// Where an imported theme falls short of the contrast rule of `docs/themes.md`; at most two.
    func contrastProblems() -> [String] {
        var problems: [String] = []
        func luminance(_ key: String) -> Double? {
            guard let value = Self.shellKeys.contains(key) ? shellColor(key) : token(key) else { return nil }
            func channel(_ shift: UInt32) -> Double {
                let x = Double((value >> shift) & 255) / 255
                return x <= 0.03928 ? x / 12.92 : pow((x + 0.055) / 1.055, 2.4)
            }
            return 0.2126 * channel(24) + 0.7152 * channel(16) + 0.0722 * channel(8)
        }
        func pair(_ text: String, _ ground: String) {
            guard problems.count < 2, let a = luminance(text), let b = luminance(ground) else { return }
            let ratio = (max(a, b) + 0.05) / (min(a, b) + 0.05)
            let minimum = text == "text-3" ? 3.0 : 4.5
            if ratio < minimum { problems.append(String(format: "%@ / %@: %.2f:1 < %.1f:1", text, ground, ratio, minimum)) }
        }
        for ground in ["surface-page", "surface-raised", "surface-control", "surface-code", "sidebar"] {
            for text in ["text", "text-2", "text-3"] { pair(text, ground) }
        }
        for key in ["accent-ink", "danger"] { pair(key, "surface-page") }
        for key in tokens.keys.sorted() {
            if key.hasPrefix("hl-") { pair(key, "surface-code") }
            if key.hasPrefix("c-"), key.hasSuffix("-text") {
                pair(key, key.hasSuffix("-chip-text") ? String(key.dropLast("-text".count)) : "surface-page")
            }
        }
        pair("on-fill", "accent")
        for (ground, inks) in [("panel", ["text", "text-2", "text-3", "accent-ink"]), ("toolbar", ["text", "text-2"]),
                               ("sidebar-selection", ["text", "text-2"]), ("primary-action", ["on-fill"]),
                               ("secondary-action", ["text"])] where shell[ground] != nil {
            for ink in inks { pair(ink, ground) }
        }
        return problems
    }
}

/// The themes of this iPhone and the chosen one. Views that read a themed colour redraw when the choice changes.
@Observable
final class ThemeStore {
    static let shared = ThemeStore(
        bundledFolder: Bundle.main.url(forResource: "Themes", withExtension: nil),
        file: URL.applicationSupportDirectory.appending(path: "Basa/themes.json"),
        defaults: .standard
    )

    private static let key = "colorTheme"

    let bundled: [ColorTheme]
    private(set) var imported: [ColorTheme] = []
    private(set) var selectedID: String?
    /// Why the imported themes could not be read. Nothing is written over them then.
    private(set) var failure: String?
    /// Counts the changes of the chosen palette, so that an editor knows it drew an older one.
    private(set) var revision = 0
    private let file: URL
    private let defaults: UserDefaults

    init(bundledFolder: URL?, file: URL, defaults: UserDefaults) {
        self.file = file
        self.defaults = defaults
        let files = bundledFolder.flatMap {
            try? FileManager.default.contentsOfDirectory(at: $0, includingPropertiesForKeys: nil)
        } ?? []
        let themes = files.filter { $0.pathExtension == "json" }.compactMap { url in
            (try? Data(contentsOf: url)).flatMap { try? JSONDecoder().decode(ColorTheme.self, from: $0) }
        }
        bundled = themes.sorted { a, b in
            if a.family != b.family { return a.family < b.family }
            if a.dark != b.dark { return !a.dark }
            return (a.token("surface-page") ?? 0) > (b.token("surface-page") ?? 0)
        }
        if FileManager.default.fileExists(atPath: file.path) {
            do { imported = try JSONDecoder().decode([ColorTheme].self, from: Data(contentsOf: file)) }
            catch { failure = error.localizedDescription }
        }
        selectedID = defaults.string(forKey: Self.key)
    }

    var all: [ColorTheme] { bundled + imported }

    /// Nil is Default: the appearance and accent color stay as chosen.
    var active: ColorTheme? {
        guard let selectedID else { return nil }
        return all.first { $0.id == selectedID }
    }

    private var vocabulary: Set<String> { Set(bundled.first?.tokens.keys.map(\.self) ?? []) }

    func select(_ id: String?) {
        guard id != selectedID else { return }
        selectedID = id
        defaults.set(id, forKey: Self.key)
        revision &+= 1
    }

    /// Adds a theme file and chooses it; the same id imported again replaces the earlier import. Returns where the theme
    /// is hard to read.
    @discardableResult
    func importTheme(_ data: Data) throws -> [String] {
        if let failure { throw ThemeError(failure) }
        let theme = try ColorTheme.read(data, vocabulary: vocabulary, bundled: Set(bundled.map(\.id)))
        var next = imported.filter { $0.id != theme.id }
        next.append(theme)
        try write(next)
        imported = next
        selectedID = theme.id
        defaults.set(theme.id, forKey: Self.key)
        revision &+= 1
        return theme.contrastProblems()
    }

    func remove(_ id: String) throws {
        if let failure { throw ThemeError(failure) }
        let next = imported.filter { $0.id != id }
        guard next.count != imported.count else { return }
        try write(next)
        imported = next
        if selectedID == id { select(nil) }
    }

    private func write(_ themes: [ColorTheme]) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONEncoder().encode(themes).write(to: file, options: .atomic)
    }
}

extension UIColor {
    convenience init(rgba: UInt32) {
        self.init(red: CGFloat(rgba >> 24 & 0xff) / 255, green: CGFloat(rgba >> 16 & 0xff) / 255,
                  blue: CGFloat(rgba >> 8 & 0xff) / 255, alpha: CGFloat(rgba & 0xff) / 255)
    }

    /// The page ground: the theme's, else the asset catalog's.
    static var basaCanvas: UIColor {
        ThemeStore.shared.active?.token("surface-page").map { UIColor(rgba: $0) } ?? UIColor(resource: .canvas)
    }

    /// A raised card or grouped row. A theme without a panel colour uses its sidebar's, as the desktop does.
    static var basaCard: UIColor {
        let theme = ThemeStore.shared.active
        return (theme?.shellColor("panel") ?? theme?.shellColor("sidebar")).map { UIColor(rgba: $0) }
            ?? UIColor(resource: .card)
    }

    static var basaSidebar: UIColor {
        ThemeStore.shared.active?.shellColor("sidebar").map { UIColor(rgba: $0) } ?? UIColor(resource: .sidebar)
    }
}
