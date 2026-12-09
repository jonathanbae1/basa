import SwiftUI

// Controls the shared views draw the Mac's way on the Mac and the nearest iPhone way on the iPhone.

extension View {
    /// A text button drawn as a link: the vault accent, an underline under the pointer, the keyboard's ring. It is not the
    /// system's `.link` style, whose color the shell's own foreground styles (`ShellThemeStyle`) override with the text color.
    func linkButtonStyle() -> some View {
        modifier(LinkButton())
    }

    /// The Mac's checkbox; a switch on the iPhone, which has no checkbox.
    @ViewBuilder func checkboxToggleStyle() -> some View {
        #if os(macOS)
        toggleStyle(.checkbox)
        #else
        toggleStyle(.switch)
        #endif
    }

    /// Runs `action` on Escape: the Mac's exit command, a hardware keyboard's Escape on the iPhone.
    @ViewBuilder func onEscape(_ action: @escaping () -> Void) -> some View {
        #if os(macOS)
        onExitCommand(perform: action)
        #else
        onKeyPress(.escape) {
            action()
            return .handled
        }
        #endif
    }

    /// A control a finger can hit: at least 44 by 44 points on the iPhone (Apple's minimum touch target), its own size on
    /// the Mac, where a pointer hits it.
    @ViewBuilder func touchTarget() -> some View {
        #if os(iOS)
        frame(minWidth: PlatformMetrics.touchTarget, minHeight: PlatformMetrics.touchTarget).contentShape(Rectangle())
        #else
        self
        #endif
    }
}

/// Sizes that differ between a pointer and a finger.
enum PlatformMetrics {
    /// The smallest side of a control a finger hits (Apple's Human Interface Guidelines).
    static let touchTarget: CGFloat = 44
    #if os(iOS)
    static let isTouch = true
    #else
    static let isTouch = false
    #endif
}

private struct LinkButton: ViewModifier {
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        content
            .buttonStyle(LinkButtonStyle(isFocused: focused))
            .focused($focused)
            .focusEffectDisabled()
    }
}

/// The look of `linkButtonStyle`.
struct LinkButtonStyle: ButtonStyle {
    var isFocused = false

    func makeBody(configuration: Configuration) -> some View {
        Link(configuration: configuration, isFocused: isFocused)
    }

    private struct Link: View {
        let configuration: ButtonStyleConfiguration
        let isFocused: Bool
        @Environment(\.vaultAccent) private var accent
        @Environment(\.isEnabled) private var isEnabled
        @State private var hovered = false

        var body: some View {
            configuration.label
                .foregroundStyle(accent)
                .underline(hovered && isEnabled)
                .opacity(configuration.isPressed ? 0.6 : isEnabled ? 1 : 0.4)
                .focusRing(isFocused, cornerRadius: 3)
                .onHover { hovered = $0 }
        }
    }
}
