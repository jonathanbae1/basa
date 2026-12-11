import Foundation

// New in Basa: a colour theme as the shell and the editor share it. A theme is a JSON file (docs/themes.md):
// the appearance it was made for, the value of every variable of the editor's `tokens.css` that a theme sets, and the one
// colour only the shell has, the sidebar. The shell draws with the same values (`ShellTheme`), so a page and the window around
// it match. This file knows nothing of SwiftUI: it parses, checks and measures.

struct Theme: Identifiable, Equatable, Sendable {
    enum Appearance: String, Equatable, Sendable { case light, dark }

    /// Where the palette comes from. Required of a theme the app ships (its licence is in NOTICE), optional of one a person writes.
    struct Origin: Equatable, Sendable {
        let name: String
        let url: String
        let license: String
        let copyright: String
    }

    static let formatVersion = 1

    let id: String
    let name: String
    let appearance: Appearance
    let origin: Origin?
    /// The sidebar's background, the only colour that is the shell's alone.
    let sidebar: String
    /// The value of each variable of `tokens.css`, by name without the leading `--`.
    let tokens: [String: String]

    var isDark: Bool { appearance == .dark }

    /// What the editor is sent: `Preferences.colorTheme` (spec/BRIDGE.md).
    var editorPayload: [String: Any] {
        ["id": id, "name": name, "appearance": appearance.rawValue, "tokens": tokens]
    }
}

// MARK: The tokens

extension Theme {
    static let colorNames = ["gray", "brown", "orange", "yellow", "green", "blue", "purple", "pink", "red"]

    /// Every variable a theme sets, in the order a file lists them. Adding a variable here means adding it to every theme
    /// (`scripts/themes/build_themes.py` writes the bundled ones) and to the table in docs/themes.md.
    static let requiredTokens: [String] =
        ["surface-page", "surface-raised", "surface-control", "surface-code", "hover", "press", "text", "text-2", "text-3", "line",
         "line-strong", "on-fill", "danger", "tone-note", "tone-tip", "tone-warning", "tone-danger", "accent", "accent-ink"]
        + colorNames.flatMap { name in ["text", "mark", "chip", "chip-text"].map { "c-\(name)-\($0)" } }
        + ["hl-comment", "hl-keyword", "hl-string", "hl-function", "hl-params", "find-match", "shadow-popover"]

    /// The one token that is not a colour: a CSS box-shadow.
    static let shadowToken = "shadow-popover"
}

// MARK: Parsing

enum ThemeError: LocalizedError, Equatable {
    case notJSON
    case unsupportedFormat(Int?)
    case invalid([String])

    var errorDescription: String? {
        switch self {
        case .notJSON: String(localized: "The file is not a theme: it is not a JSON object.")
        case .unsupportedFormat(let version): String(localized: "The theme has format \(version.map(String.init) ?? "none"); this version of Basa reads format \(Theme.formatVersion).")
        case .invalid(let problems): problems.prefix(4).joined(separator: " ") + (problems.count > 4 ? " (and \(problems.count - 4) more)" : "")
        }
    }
}

extension Theme {
    /// The theme a file holds. Throws `ThemeError` naming what is wrong: the format, a missing or unknown token, a value that is
    /// not a colour. A theme that parses may still fail the contrast rule (`contrastProblems`).
    static func parse(_ data: Data) throws -> Theme {
        guard let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { throw ThemeError.notJSON }
        let version = object["format"] as? Int
        guard version == formatVersion else { throw ThemeError.unsupportedFormat(version) }

        var problems: [String] = []
        let id = object["id"] as? String ?? ""
        if id.range(of: #"^[a-z0-9][a-z0-9-]{0,63}$"#, options: .regularExpression) == nil {
            problems.append("\"id\" must be lowercase letters, digits and hyphens, up to 64 characters.")
        }
        let name = (object["name"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty { problems.append("\"name\" is missing.") }
        let appearance = (object["appearance"] as? String).flatMap(Appearance.init(rawValue:))
        if appearance == nil { problems.append("\"appearance\" must be \"light\" or \"dark\".") }

        var origin: Origin?
        if let raw = object["origin"] {
            if let fields = raw as? [String: String], let name = fields["name"], let url = fields["url"], let license = fields["license"], let copyright = fields["copyright"] {
                origin = Origin(name: name, url: url, license: license, copyright: copyright)
            } else {
                problems.append("\"origin\" needs \"name\", \"url\", \"license\" and \"copyright\", all text.")
            }
        }

        let sidebar = ((object["shell"] as? [String: Any])?["sidebar"] as? String) ?? ""
        if RGBA(hex: sidebar) == nil { problems.append("\"shell.sidebar\" must be a colour like #rrggbb.") }

        let raw = object["tokens"] as? [String: Any] ?? [:]
        var tokens: [String: String] = [:]
        for (key, value) in raw {
            guard let text = value as? String else { problems.append("Token \"\(key)\" is not text."); continue }
            tokens[key] = text
        }
        let missing = requiredTokens.filter { tokens[$0] == nil }
        if !missing.isEmpty { problems.append("Missing tokens: " + missing.joined(separator: ", ") + ".") }
        let unknown = tokens.keys.filter { !requiredTokens.contains($0) }.sorted()
        if !unknown.isEmpty { problems.append("Unknown tokens: " + unknown.joined(separator: ", ") + ".") }
        for token in requiredTokens {
            guard let value = tokens[token] else { continue }
            if token == shadowToken {
                if value.range(of: #"^[0-9a-zA-Z .,()%-]{1,200}$"#, options: .regularExpression) == nil {
                    problems.append("Token \"\(token)\" is not a box-shadow value.")
                }
            } else if RGBA(hex: value) == nil {
                problems.append("Token \"\(token)\" must be a colour like #rrggbb or #rrggbbaa, not \"\(value)\".")
            }
        }

        guard problems.isEmpty, let appearance else { throw ThemeError.invalid(problems) }
        return Theme(id: id, name: name, appearance: appearance, origin: origin, sidebar: sidebar, tokens: tokens)
    }
}

// MARK: Colours and contrast

/// A colour with its alpha, parsed from `#rgb`, `#rrggbb` or `#rrggbbaa`.
struct RGBA: Equatable, Sendable {
    var red: Double
    var green: Double
    var blue: Double
    var alpha: Double

    init(red: Double, green: Double, blue: Double, alpha: Double = 1) {
        (self.red, self.green, self.blue, self.alpha) = (red, green, blue, alpha)
    }

    init?(hex: String) {
        guard hex.hasPrefix("#") else { return nil }
        var digits = String(hex.dropFirst())
        if digits.count == 3 { digits = digits.map { "\($0)\($0)" }.joined() }
        guard digits.count == 6 || digits.count == 8, let value = UInt64(digits, radix: 16) else { return nil }
        if digits.count == 6 {
            self.init(red: Double((value >> 16) & 0xff) / 255, green: Double((value >> 8) & 0xff) / 255, blue: Double(value & 0xff) / 255)
        } else {
            self.init(red: Double((value >> 24) & 0xff) / 255, green: Double((value >> 16) & 0xff) / 255,
                      blue: Double((value >> 8) & 0xff) / 255, alpha: Double(value & 0xff) / 255)
        }
    }

    /// WCAG 2 relative luminance.
    var luminance: Double {
        func channel(_ value: Double) -> Double { value <= 0.03928 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4) }
        return 0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue)
    }

    /// The WCAG 2 contrast ratio of two opaque colours, from 1 to 21.
    static func contrast(_ a: RGBA, _ b: RGBA) -> Double {
        let (high, low) = (max(a.luminance, b.luminance), min(a.luminance, b.luminance))
        return (high + 0.05) / (low + 0.05)
    }
}

extension Theme {
    /// The ratio that body text, secondary text, links, the text colours of tags and code, and the text on a fill must reach,
    /// and the one for tertiary text (placeholders, hints): docs/themes.md, "The contrast rule".
    static let requiredContrast = 4.5
    static let requiredQuietContrast = 3.0

    /// The surfaces text is read on: the page, a raised part, a control, a code block (tokens) and the sidebar (shell).
    static let textSurfaces = ["surface-page", "surface-raised", "surface-control", "surface-code", "sidebar"]

    /// One measured pair of the rule: a text colour, what it is set on, the ratio it has and the one it needs.
    struct Pair: Equatable {
        let text: String
        let surface: String
        let ratio: Double
        let required: Double
        var passes: Bool { ratio >= required }
    }

    /// Every pair the rule names, measured.
    var contrastPairs: [Pair] {
        func color(_ token: String) -> RGBA? { token == "sidebar" ? RGBA(hex: sidebar) : tokens[token].flatMap { RGBA(hex: $0) } }
        var pairs: [Pair] = []
        func add(_ text: String, on surface: String, required: Double = Theme.requiredContrast) {
            guard let foreground = color(text), let background = color(surface) else { return }
            pairs.append(Pair(text: text, surface: surface, ratio: RGBA.contrast(foreground, background), required: required))
        }
        for surface in Theme.textSurfaces {
            add("text", on: surface)
            add("text-2", on: surface)
            add("text-3", on: surface, required: Theme.requiredQuietContrast)
        }
        for token in ["accent-ink", "danger"] + Theme.colorNames.map({ "c-\($0)-text" }) { add(token, on: "surface-page") }
        for token in ["hl-comment", "hl-keyword", "hl-string", "hl-function", "hl-params"] { add(token, on: "surface-code") }
        add("on-fill", on: "accent")
        for name in Theme.colorNames { add("c-\(name)-chip-text", on: "c-\(name)-chip") }
        return pairs
    }

    /// The pairs of `contrastPairs` that fall short, as sentences.
    var contrastProblems: [String] {
        contrastPairs.filter { !$0.passes }.map {
            "\($0.text) on \($0.surface) is \(String(format: "%.2f", $0.ratio)):1, below \(String(format: "%.1f", $0.required)):1."
        }
    }
}
