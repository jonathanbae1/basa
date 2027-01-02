import SwiftUI

// The grounds of brand/BRAND.md, from the asset catalog or from the chosen colour theme: Canvas is what the editor's
// page paints, Card is a raised card or grouped row on it, and Sidebar is the drawer.

extension Color {
    static var basaAccent: Color {
        ThemeStore.shared.active?.token("accent").map { Color(uiColor: UIColor(rgba: $0)) } ?? Color("AccentColor")
    }
    static var basaCanvas: Color { Color(uiColor: .basaCanvas) }
    static var basaCard: Color { Color(uiColor: .basaCard) }
    static var basaSidebar: Color { Color(uiColor: .basaSidebar) }
    /// Headings and titles: the theme's text colour.
    static var basaInk: Color {
        ThemeStore.shared.active?.token("text").map { Color(uiColor: UIColor(rgba: $0)) } ?? .primary
    }
}

extension View {
    /// A screen, list or form on the canvas.
    func canvasBackground() -> some View {
        scrollContentBackground(.hidden).background(Color.basaCanvas.ignoresSafeArea())
    }

    /// A raised card or panel on the canvas, matching the desktop section panel's ground and hairline edge.
    func surfaceCard(cornerRadius: CGFloat = 12) -> some View {
        modifier(SurfaceCard(cornerRadius: cornerRadius))
    }
}

private struct SurfaceCard: ViewModifier {
    @Environment(\.colorScheme) private var colorScheme
    let cornerRadius: CGFloat

    func body(content: Content) -> some View {
        content
            .background(Color.basaCard, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .strokeBorder(Color.primary.opacity(colorScheme == .dark ? 0.10 : 0.08), lineWidth: 0.5)
            }
    }
}

/// A button that flashes a soft ground under the finger; for custom controls that cannot use system glass.
struct PressHighlightButtonStyle: ButtonStyle {
    var cornerRadius: CGFloat = 10
    init(cornerRadius: CGFloat = 10) { self.cornerRadius = cornerRadius }
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(Color.primary.opacity(configuration.isPressed ? 0.08 : 0))
            )
            .animation(configuration.isPressed ? .easeOut(duration: 0.05) : .easeOut(duration: 0.16), value: configuration.isPressed)
    }
}

/// A grouped form on the canvas, with its rows as cards.
struct CanvasForm<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        Form { Group { content }.listRowBackground(RowGround(color: .basaCard)) }.canvasBackground()
    }
}

/// A list on the canvas. Grouped rows are cards; a plain list passes `.clear`.
struct CanvasList<Content: View>: View {
    var rows = UIColor.basaCard
    @ViewBuilder let content: Content

    var body: some View {
        List { Group { content }.listRowBackground(RowGround(color: rows)) }.canvasBackground()
    }
}

/// The ground of a row, gray under a finger as the system's own is: a row given a background loses that.
private struct RowGround: UIViewRepresentable {
    let color: UIColor

    func makeUIView(context: Context) -> Ground { Ground() }
    func updateUIView(_ view: Ground, context: Context) { view.color = color }

    final class Ground: UIView {
        var color = UIColor.clear { didSet { paint() } }
        private var watch: NSKeyValueObservation?

        private var cell: UICollectionViewCell? {
            sequence(first: self as UIView, next: \.superview).lazy.compactMap { $0 as? UICollectionViewCell }.first
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            isUserInteractionEnabled = false
            watch = cell?.observe(\.isHighlighted) { [weak self] _, _ in MainActor.assumeIsolated { self?.paint() } }
            paint()
        }

        private func paint() { backgroundColor = cell?.isHighlighted == true ? .systemGray4 : color }
    }
}
