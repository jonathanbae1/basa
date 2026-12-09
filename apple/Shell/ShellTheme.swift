import SwiftUI

// New in Basa: a theme as the SwiftUI shell draws it. The editor reads the tokens of the theme as CSS
// variables; the shell reads the same values here: window and sidebar background, text, secondary and tertiary text, the accent,
// the selection and the separators.

struct ShellPalette: Equatable {
    let id: String
    let appearance: ColorScheme
    let window: Color
    let sidebar: Color
    let raised: Color
    let text: Color
    let textSecondary: Color
    let textTertiary: Color
    let accent: Color
    let accentInk: Color
    /// The fill of a selected row or a selected piece of text: the accent at the strength `--accent-select` has.
    let selection: Color
    let separator: Color
    let danger: Color

    init(_ theme: Theme) {
        func color(_ token: String) -> Color { (RGBA(hex: theme.tokens[token] ?? "") ?? RGBA(red: 0, green: 0, blue: 0)).color }
        id = theme.id
        appearance = theme.isDark ? .dark : .light
        window = color("surface-page")
        sidebar = (RGBA(hex: theme.sidebar) ?? RGBA(red: 0, green: 0, blue: 0)).color
        raised = color("surface-raised")
        text = color("text")
        textSecondary = color("text-2")
        textTertiary = color("text-3")
        accent = color("accent")
        accentInk = color("accent-ink")
        let accentRGBA = RGBA(hex: theme.tokens["accent"] ?? "") ?? RGBA(red: 0, green: 0, blue: 0)
        selection = RGBA(red: accentRGBA.red, green: accentRGBA.green, blue: accentRGBA.blue, alpha: theme.isDark ? 0.28 : 0.18).color
        separator = color("line")
        danger = color("danger")
    }
}

extension RGBA {
    var color: Color { Color(.sRGB, red: red, green: green, blue: blue, opacity: alpha) }
}

extension EnvironmentValues {
    /// The palette of the chosen theme; nil for Default, where the shell keeps the system's colors.
    @Entry var shellPalette: ShellPalette? = nil
}

/// Makes the views below follow the palette: their text colors (so the `.primary`, `.secondary` and `.tertiary` styles are the
/// theme's) and the appearance the theme was made for. The accent is the vault accent's job (`VaultAccent`). The modifiers are
/// always applied, with the system's own values for Default, so a change of theme never changes the identity of the views below
/// (a page's editor would be made again).
struct ShellThemeStyle: ViewModifier {
    let palette: ShellPalette?

    func body(content: Content) -> some View {
        content
            .environment(\.shellPalette, palette)
            .foregroundStyle(palette.map { AnyShapeStyle($0.text) } ?? AnyShapeStyle(.primary),
                             palette.map { AnyShapeStyle($0.textSecondary) } ?? AnyShapeStyle(.secondary),
                             palette.map { AnyShapeStyle($0.textTertiary) } ?? AnyShapeStyle(.tertiary))
            .preferredColorScheme(palette?.appearance)
    }
}

/// What a window or a column is painted with: the theme's color for the role, nothing for Default, where the system draws its own.
/// It is drawn also under the toolbar and the title bar, and is always there, so choosing a theme does not change the identity of
/// the views above it (a page's editor would be made again).
struct ShellBackground: View {
    enum Role { case window, sidebar }

    let role: Role
    @Environment(\.shellPalette) private var palette

    var body: some View {
        (palette.map { role == .window ? $0.window : $0.sidebar } ?? .clear).ignoresSafeArea()
    }
}

extension View {
    func shellBackground(_ role: ShellBackground.Role) -> some View {
        background { ShellBackground(role: role) }
    }
}
