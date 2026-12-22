import SwiftUI

/// The brand's cells, as on basa.fyi and in basa-linux `pixels.rs`: the characters · : - = + # and a solid pixel, drawn
/// as squares in sixths of a cell, so they stay sharp and need no font. Level 0 is empty.
enum PixelCell {
    static let solid = 7

    private static let shapes: [[CGRect]] = [
        [],
        [(2, 2, 1, 1)],
        [(2, 1, 1, 1), (2, 3, 1, 1)],
        [(1, 2, 3, 1)],
        [(1, 1, 3, 1), (1, 3, 3, 1)],
        [(1, 2, 3, 1), (2, 1, 1, 1), (2, 3, 1, 1)],
        [(1, 0, 1, 5), (3, 0, 1, 5), (0, 1, 1, 1), (2, 1, 1, 1), (4, 1, 1, 1), (0, 3, 1, 1), (2, 3, 1, 1), (4, 3, 1, 1)],
        [(0, 0, 5, 5)],
    ].map { $0.map { CGRect(x: $0.0, y: $0.1, width: $0.2, height: $0.3) } }

    static func add(_ level: Int, to path: inout Path, at origin: CGPoint, side: CGFloat) {
        path.addRects(shapes[level], transform: CGAffineTransform(translationX: origin.x, y: origin.y)
            .scaledBy(x: side / 6, y: side / 6))
    }
}

/// The still current of characters across the screen: around a symbol that stands in a clearing in its middle, or
/// with the Basa mark built from the same cells. Each symbol has its own stretch of it.
struct PixelField: View {
    private let symbol: String?
    private let ink: Color

    init(around symbol: String, ink: Color = .primary) {
        self.symbol = symbol
        self.ink = ink
    }

    private init() {
        symbol = nil
        ink = .primary
    }

    static var mark: PixelField { PixelField() }

    var body: some View {
        // It takes the width it is offered and draws to the screen's edges, past the margins of what holds it.
        Color.clear
            .frame(height: CGFloat(Grid.rows) * Grid.side)
            .overlay { current.containerRelativeFrame(.horizontal) }
            .overlay {
                if let symbol { Image(systemName: symbol).font(.system(size: 30)).foregroundStyle(ink) }
            }
            .accessibilityHidden(true)
    }

    private var current: some View {
        // The first stream is the mark's.
        let stream = symbol.map { 1 + $0.utf8.reduce(0) { $0 + Int($1) } % (Grid.streams.count - 1) } ?? 0
        return Canvas { context, size in
            var sage = Path(), upper = Path(), bright = Path(), dim = Path()
            // Centered on the place, which is narrower than the grid.
            let left = ((size.width - CGFloat(Grid.cols) * Grid.side) / 2).rounded()
            for row in 0..<Grid.rows {
                for col in 0..<Grid.cols {
                    let at = CGPoint(x: left + CGFloat(col) * Grid.side, y: CGFloat(row) * Grid.side)
                    if symbol == nil, let isSage = Grid.slab(col, row) {
                        if isSage {
                            PixelCell.add(PixelCell.solid, to: &sage, at: at, side: Grid.side)
                        } else {
                            PixelCell.add(PixelCell.solid, to: &upper, at: at, side: Grid.side)
                        }
                    } else if symbol != nil || !Grid.besideSlab(col, row) {
                        let (level, isBright) = Grid.current(col, row, stream: stream)
                        if isBright {
                            PixelCell.add(level, to: &bright, at: at, side: Grid.side)
                        } else {
                            PixelCell.add(level, to: &dim, at: at, side: Grid.side)
                        }
                    }
                }
            }
            context.fill(sage, with: .color(Color("AccentColor")))
            context.fill(upper, with: .color(Color(.ink)))
            context.fill(bright, with: .color(Color("AccentColor").opacity(0.85)))
            // The secondary label is already a reduced ink.
            context.fill(dim, with: .color(.secondary))
        }
        .frame(maxWidth: CGFloat(Grid.cols) * Grid.side)
    }
}

/// An empty screen: the current around its symbol, over its title.
struct ArtworkUnavailableView: View {
    private let title: LocalizedStringKey
    private let systemImage: String
    private let description: Text?

    init(_ title: LocalizedStringKey, systemImage: String, description: Text? = nil) {
        self.title = title
        self.systemImage = systemImage
        self.description = description
    }

    var body: some View {
        ContentUnavailableView {
            VStack(spacing: 16) {
                PixelField(around: systemImage, ink: .secondary)
                Text(title).font(.title2.bold())
            }
        } description: {
            description
        }
    }
}

private enum Grid {
    static let side: CGFloat = 6
    static let cols = 100
    static let rows = 17
    /// Where in the noise a stream starts: places where it runs evenly to both sides.
    static let streams: [(Float, Float)] = [(4, 5), (32, 0), (24, 9), (18, 1), (18, 3), (34, 5), (22, 2)]

    /// The mark of brand/BRAND.md in 13 by 15 cells: whether the cell is in the sage slab, nil outside the mark.
    static func slab(_ col: Int, _ row: Int) -> Bool? {
        let x = col - (cols - 13) / 2, y = row - (rows - 15) / 2
        guard (0..<13).contains(x) else { return nil }
        // first row, row after the last, top-left cut, bottom-right cut
        return [(0, 5, 4, 0), (6, 9, 2, 0), (10, 15, 3, 3)]
            .firstIndex { top, end, cut, tail in
                (top..<end).contains(y) && x + y - top >= cut && 12 - x + end - 1 - y >= tail
            }
            .map { $0 == 2 }
    }

    /// Whether the cell is in the box of the mark or right beside it, where the current leaves it clear.
    static func besideSlab(_ col: Int, _ row: Int) -> Bool {
        (-1..<14).contains(col - (cols - 13) / 2) && (-1..<16).contains(row - (rows - 15) / 2)
    }

    /// The stream's character in a cell, and whether it is one of its bright ones. `Float`, so the hash
    /// gives the same cells as on the desktop.
    static func current(_ col: Int, _ row: Int, stream: Int) -> (level: Int, bright: Bool) {
        let (left, top) = streams[stream]
        let qx = Float(col) * 0.045 + left, qy = Float(row) * 0.12 + top
        let bend = noise(qx * 0.8, qy * 0.8)
        let n = noise(qx + bend * 2.2, qy + bend * 2.2) * 0.65 + noise(qx * 2.7 - bend, qy * 2.7 - bend) * 0.35
        // From the middle, in cells.
        let x = Float(col) + 0.5 - Float(cols) / 2, y = Float(row) + 0.5 - Float(rows) / 2
        let room = stream == 0 ? 1 : smooth((hypot(x / 5.5, y / 5.5) - 0.75) / 0.7)
        let fade = smooth((Float(cols) / 2 - abs(x)) / 30) * smooth((Float(rows) / 2 - abs(y)) / 5.5)
        let level = min(6, max(0, (n - 0.33) * 17 * room * fade))
        return (Int(level), n > 0.64)
    }

    private static func smooth(_ value: Float) -> Float {
        let v = min(1, max(0, value))
        return v * v * (3 - 2 * v)
    }

    private static func noise(_ x: Float, _ y: Float) -> Float {
        func fraction(_ v: Float) -> Float { v - v.rounded(.down) }
        func hash(_ cellX: Float, _ cellY: Float) -> Float {
            let a = fraction(cellX * 123.34), b = fraction(cellY * 456.21)
            let d = a * (a + 45.32) + b * (b + 45.32)
            return fraction((a + d) * (b + d))
        }
        func mix(_ a: Float, _ b: Float, _ t: Float) -> Float { a + (b - a) * t }
        let i = x.rounded(.down), j = y.rounded(.down)
        let u = smooth(x - i), v = smooth(y - j)
        return mix(mix(hash(i, j), hash(i + 1, j), u), mix(hash(i, j + 1), hash(i + 1, j + 1), u), v)
    }
}
