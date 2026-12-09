import SwiftUI

// Row pieces shared by the sidebar (Mac/SidebarView.swift), Home, the daily-note bar and the Settings window's categories.

let rowCorner: CGFloat = 6

/// The fill of the selected row: the accent, faint enough for the row's text to keep its normal color.
let selectedRowOpacity = 0.14

/// The one grey under the pointer, in every row and icon button of the shell, and the stronger one while it is pressed.
let hoverRowOpacity = 0.06
let pressedRowOpacity = 0.12

/// The width of the ring that marks the row or button the keyboard is on.
let focusRingWidth: CGFloat = 2

/// What every row of the shell is filled with, so that the sidebar, Home, Tags, Trash, the palette and the icon buttons agree:
/// the vault accent at `selectedRowOpacity` when selected (a hover adds nothing to it), the text color at `hoverRowOpacity`
/// under the pointer and at `pressedRowOpacity` while pressed, nothing otherwise.
enum RowFill {
    static func color(isSelected: Bool, hovered: Bool, pressed: Bool = false, accent: Color, ink: Color = .primary) -> Color {
        if isSelected { return accent.opacity(selectedRowOpacity) }
        if pressed { return ink.opacity(pressedRowOpacity) }
        return ink.opacity(hovered ? hoverRowOpacity : 0)
    }
}

/// The background of a row, in `RowFill`'s colors and `rowCorner`'s radius. Under a colour theme the grey is the theme's text.
struct RowBackground: View {
    var isSelected: Bool
    var hovered: Bool
    var pressed = false
    var accent: Color
    @Environment(\.shellPalette) private var palette

    var body: some View {
        RoundedRectangle(cornerRadius: rowCorner)
            .fill(RowFill.color(isSelected: isSelected, hovered: hovered, pressed: pressed, accent: accent, ink: palette?.text ?? .primary))
    }
}

func rowBackground(isSelected: Bool, hovered: Bool, pressed: Bool = false, accent: Color) -> some View {
    RowBackground(isSelected: isSelected, hovered: hovered, pressed: pressed, accent: accent)
}

#if os(macOS)
/// Whether the last thing the user did was press a key. Focus follows a click as well as the Tab key, and the ring that
/// marks it is for the keyboard only: a ring on a row the pointer just chose is noise. One monitor for the whole app.
@MainActor @Observable final class InputModality {
    static let shared = InputModality()
    private(set) var isKeyboard = false
    @ObservationIgnored private var monitor: Any?

    private init() {
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .rightMouseDown, .otherMouseDown]) { [weak self] event in
            let keyboard = event.type == .keyDown
            MainActor.assumeIsolated {
                if let self, self.isKeyboard != keyboard { self.isKeyboard = keyboard }
            }
            return event
        }
    }
}
#endif

/// The ring around a view the keyboard is on: the vault accent, `focusRingWidth` wide, inside the view's bounds, and only
/// when the focus came from the keyboard.
struct FocusRing: ViewModifier {
    var isFocused: Bool
    var cornerRadius: CGFloat = rowCorner
    @Environment(\.vaultAccent) private var accent

    private var isShown: Bool {
        #if os(macOS)
        isFocused && InputModality.shared.isKeyboard
        #else
        isFocused
        #endif
    }

    func body(content: Content) -> some View {
        content.overlay {
            if isShown {
                RoundedRectangle(cornerRadius: cornerRadius)
                    .strokeBorder(accent, lineWidth: focusRingWidth)
                    .allowsHitTesting(false)
            }
        }
    }
}

extension View {
    /// Draws the ring of the keyboard focus around the view while `isFocused`.
    func focusRing(_ isFocused: Bool, cornerRadius: CGFloat = rowCorner) -> some View {
        modifier(FocusRing(isFocused: isFocused, cornerRadius: cornerRadius))
    }

    /// A button whose label gets the row fill under the pointer (the accent one while `isSelected`) and the accent ring while
    /// the keyboard is on it. The system's own ring is off: this one replaces it.
    func hoverRowButton(isSelected: Bool = false) -> some View {
        modifier(HoverRowButton(isSelected: isSelected))
    }

    /// A button that draws its own hover and press states (a card) and only gets the keyboard's ring, at the card's corner.
    func ringButton(cornerRadius: CGFloat) -> some View {
        modifier(RingButton(cornerRadius: cornerRadius))
    }

    /// A flat icon button: `hoverRowButton` for a 26 pt square.
    func toolbarIconButton() -> some View {
        modifier(ToolbarIconButton())
    }
}

/// A button style whose label gets `RowFill`'s background and the keyboard's ring. Use it through `hoverRowButton`.
struct HoverRowButtonStyle: ButtonStyle {
    var isSelected = false
    var isFocused = false

    func makeBody(configuration: Configuration) -> some View {
        HoverRow(configuration: configuration, isSelected: isSelected, isFocused: isFocused)
    }

    private struct HoverRow: View {
        let configuration: ButtonStyleConfiguration
        let isSelected: Bool
        let isFocused: Bool
        @Environment(\.vaultAccent) private var accent
        @Environment(\.isEnabled) private var isEnabled
        @State private var hovered = false

        var body: some View {
            configuration.label
                .background(rowBackground(isSelected: isSelected, hovered: hovered && isEnabled, pressed: configuration.isPressed, accent: accent))
                .focusRing(isFocused)
                .onHover { hovered = $0 }
        }
    }
}


/// The rule for which page icons are drawn as the page's own. Every place that draws a page's icon asks it, so that the
/// sidebar, the tabs, the palette, Home, Tags and the rest agree (the editor has the same rule in
/// `editor/src/app/components/ownIcon.ts`).
enum PageIcon {
    /// The document emoji that Notion puts on every page it exports without an icon.
    static let importedDefault = "📄"

    /// The icon the page chose for itself, or nil when it has none and the line icon of its kind is drawn instead. An
    /// empty icon and the emoji of an imported page (`importedDefault`, with or without its emoji selector) count as none.
    /// This is a display rule only: the page's frontmatter keeps what it says.
    static func own(_ icon: String?) -> String? {
        guard let icon else { return nil }
        let bare = icon.replacingOccurrences(of: "\u{FE0F}", with: "").trimmingCharacters(in: .whitespacesAndNewlines)
        return bare.isEmpty || bare == importedDefault ? nil : icon
    }
}

/// The page's own icon when it has one, otherwise a symbol for its kind. Also used by Home.
struct PageNodeIcon: View {
    var node: PageNode
    /// The width the icon is centered in; Home's cards draw it larger.
    var width: CGFloat = 18

    var body: some View {
        Group {
            if let icon = PageIcon.own(node.icon) {
                Text(icon)
            } else {
                Image(systemName: symbolName)
                    .foregroundStyle(.secondary)
            }
        }
        .frame(width: width)
    }

    private var symbolName: String {
        switch node.kind {
        case .journal: "calendar"
        case .database: "tablecells"
        case .page, .templates, .canvas: "doc.text"
        }
    }
}

/// The plain button style with the keyboard's ring. Use it through `ringButton`.
struct RingButtonStyle: ButtonStyle {
    var cornerRadius: CGFloat
    var isFocused = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.focusRing(isFocused, cornerRadius: cornerRadius)
    }
}

// The three modifiers behind `hoverRowButton`, `ringButton` and `toolbarIconButton`. A button style cannot read whether its
// button has the focus (`isFocused` stays false inside it), so each modifier keeps the button's `FocusState` and hands it to
// the style; the system's own ring is off, as the style draws the accent one.
private struct HoverRowButton: ViewModifier {
    var isSelected: Bool
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        content
            .buttonStyle(HoverRowButtonStyle(isSelected: isSelected, isFocused: focused))
            .focused($focused)
            .focusEffectDisabled()
    }
}

private struct RingButton: ViewModifier {
    var cornerRadius: CGFloat
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        content
            .buttonStyle(RingButtonStyle(cornerRadius: cornerRadius, isFocused: focused))
            .focused($focused)
            .focusEffectDisabled()
    }
}

private struct ToolbarIconButton: ViewModifier {
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        content
            .buttonStyle(ToolbarIconButtonStyle(isFocused: focused))
            .focused($focused)
            .focusEffectDisabled()
    }
}
