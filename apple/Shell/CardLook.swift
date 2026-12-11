import SwiftUI

// The look the Inbox cards and the Tasks rows share, ported from the agent-facing patterns of Beautiful UI (MIT, see
// NOTICE): tight radii (chip 6, control 8, card 10), solid hairline borders and tabular numerals.
// Colors come from the system so light, dark and the vault accent keep working; nothing here is stored or written.
//
// No shadow: a SwiftUI shadow blurs the whole card, text and controls included, and the image the window keeps of a
// route for a swipe back (`SwipeOverlayView.captureSnapshot`) draws on the CPU. With 171 Inbox cards one such image
// took 32 s on the main thread; without the shadow, 76 ms. The hairline border already separates a card from the page.

enum CardRadius {
    static let chip: CGFloat = 6
    static let control: CGFloat = 8
    static let card: CGFloat = 10
}

extension Color {
    /// The fill of a card: white in the light theme, the raised grey in the dark one.
    static var cardSurface: Color {
        #if os(macOS)
        Color(nsColor: .textBackgroundColor)
        #else
        Color(uiColor: .secondarySystemBackground)
        #endif
    }

    /// A one-point border that stays solid, not a translucent overlay.
    static var hairline: Color {
        #if os(macOS)
        Color(nsColor: .separatorColor)
        #else
        Color(uiColor: .separator)
        #endif
    }
}

extension View {
    /// A card: the surface and a hairline border. `tint` adds a faint wash of a color, which the Inbox uses for an
    /// unread change. A theme paints the card with its raised surface and its separator.
    func cardSurface(tint: Color? = nil) -> some View {
        modifier(CardSurface(tint: tint))
    }

    /// A chip: caption text on a faint fill inside a hairline border, numerals of one width. A `tone` colors the text
    /// and tints the fill; `mono` sets a path in the monospaced face.
    func cardChip(tone: Color? = nil, mono: Bool = false) -> some View {
        modifier(CardChip(tone: tone, mono: mono))
    }
}

/// Where one piece of a bordered block sits. A block that a lazy stack draws as several children (a header and its rows)
/// shares one outline: the first piece rounds its top corners, the last its bottom ones, and the pieces between draw only
/// the two sides.
enum BlockPosition: Sendable {
    case single, first, middle, last

    /// Whether the block ends here, so that whatever follows is a separate block.
    var endsBlock: Bool { self == .single || self == .last }

    fileprivate var radii: RectangleCornerRadii {
        let round = CardRadius.card
        return RectangleCornerRadii(topLeading: self == .single || self == .first ? round : 0,
                                    bottomLeading: self == .single || self == .last ? round : 0,
                                    bottomTrailing: self == .single || self == .last ? round : 0,
                                    topTrailing: self == .single || self == .first ? round : 0)
    }
}

extension View {
    /// The surface and hairline of one piece of a bordered block (`BlockPosition`). `tinted` washes the piece, which the
    /// header of a block uses.
    func cardBlockSurface(_ position: BlockPosition, tinted: Bool = false) -> some View {
        modifier(CardBlockSurface(position: position, tinted: tinted))
    }
}

private struct CardBlockSurface: ViewModifier {
    var position: BlockPosition
    var tinted: Bool
    @Environment(\.shellPalette) private var palette

    func body(content: Content) -> some View {
        let shape = UnevenRoundedRectangle(cornerRadii: position.radii)
        content
            .background(shape.fill(palette?.raised ?? Color.cardSurface))
            .background(shape.fill(tinted ? Color.primary.opacity(0.03) : .clear))
            .overlay(BlockOutline(position: position).stroke(palette?.separator ?? Color.hairline, lineWidth: 1))
    }
}

/// The border of a piece of a block, as an open path: the sides, and the top and bottom only where the block starts and ends.
private struct BlockOutline: Shape {
    var position: BlockPosition

    func path(in rect: CGRect) -> Path {
        let edge = rect.insetBy(dx: 0.5, dy: 0.5)
        let radius = CardRadius.card - 0.5
        var path = Path()
        switch position {
        case .single:
            path.addRoundedRect(in: edge, cornerSize: CGSize(width: radius, height: radius))
        case .first:
            path.move(to: CGPoint(x: edge.minX, y: edge.maxY))
            path.addArc(tangent1End: CGPoint(x: edge.minX, y: edge.minY), tangent2End: CGPoint(x: edge.maxX, y: edge.minY), radius: radius)
            path.addArc(tangent1End: CGPoint(x: edge.maxX, y: edge.minY), tangent2End: CGPoint(x: edge.maxX, y: edge.maxY), radius: radius)
            path.addLine(to: CGPoint(x: edge.maxX, y: edge.maxY))
        case .middle:
            path.move(to: CGPoint(x: edge.minX, y: edge.minY))
            path.addLine(to: CGPoint(x: edge.minX, y: edge.maxY))
            path.move(to: CGPoint(x: edge.maxX, y: edge.minY))
            path.addLine(to: CGPoint(x: edge.maxX, y: edge.maxY))
        case .last:
            path.move(to: CGPoint(x: edge.minX, y: edge.minY))
            path.addArc(tangent1End: CGPoint(x: edge.minX, y: edge.maxY), tangent2End: CGPoint(x: edge.maxX, y: edge.maxY), radius: radius)
            path.addArc(tangent1End: CGPoint(x: edge.maxX, y: edge.maxY), tangent2End: CGPoint(x: edge.maxX, y: edge.minY), radius: radius)
            path.addLine(to: CGPoint(x: edge.maxX, y: edge.minY))
        }
        return path
    }
}

private struct CardSurface: ViewModifier {
    var tint: Color?
    @Environment(\.shellPalette) private var palette

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: CardRadius.card)
        content
            .background(shape.fill(palette?.raised ?? Color.cardSurface))
            .background(shape.fill(tint?.opacity(0.04) ?? .clear))
            .overlay(shape.strokeBorder(palette?.separator ?? Color.hairline, lineWidth: 1))
    }
}

private struct CardChip: ViewModifier {
    var tone: Color?
    var mono: Bool
    @Environment(\.shellPalette) private var palette

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: CardRadius.chip)
        content
            .font(mono ? .system(.caption, design: .monospaced) : .caption.monospacedDigit())
            .foregroundStyle(tone ?? .secondary)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(shape.fill(tone?.opacity(0.10) ?? Color.primary.opacity(0.04)))
            .overlay(shape.strokeBorder(palette?.separator ?? Color.hairline, lineWidth: 1))
    }
}

/// A control of a card: control radius, hairline border. `prominent` fills it with the accent, `destructive` colors the
/// label red.
struct CardButtonStyle: ButtonStyle {
    enum Role { case normal, prominent, destructive }

    var role: Role = .normal
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.shellPalette) private var palette

    func makeBody(configuration: Configuration) -> some View {
        let shape = RoundedRectangle(cornerRadius: CardRadius.control)
        configuration.label
            .font(.callout.weight(.medium))
            .foregroundStyle(foreground)
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(shape.fill(fill.opacity(configuration.isPressed ? 0.8 : 1)))
            .overlay(shape.strokeBorder(role == .prominent ? Color.clear : palette?.separator ?? Color.hairline, lineWidth: 1))
            .opacity(isEnabled ? 1 : 0.5)
    }

    private var foreground: Color {
        switch role {
        case .normal: .primary
        case .prominent: .white
        case .destructive: .red
        }
    }

    private var fill: Color {
        role == .prominent ? .accentColor : Color.primary.opacity(0.03)
    }
}
