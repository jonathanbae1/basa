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

/// A drawing in quiet, stepped ticks. It gets the seconds since the first one was drawn, or nil for its exact still
/// frame: under Reduce Motion, and while the app is not in front.
private struct AmbientCanvas: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    let draw: (inout GraphicsContext, CGSize, TimeInterval?) -> Void

    /// All drawings share it. It starts with the app because seconds since a distant date leave a `Float` phase
    /// without a fraction.
    private static let start = Date.now

    var body: some View {
        if reduceMotion || scenePhase != .active {
            Canvas { context, size in draw(&context, size, nil) }
        } else {
            TimelineView(.periodic(from: Self.start, by: 0.15)) { timeline in
                let elapsed = max(0, timeline.date.timeIntervalSince(Self.start))
                Canvas { context, size in draw(&context, size, elapsed) }
            }
        }
    }
}

/// From 0 to 1 and back over a period, in seconds.
private func breath(_ elapsed: TimeInterval, period: Double, offset: Double = 0) -> Double {
    (1 - cos((elapsed / period + offset) * 2 * .pi)) / 2
}

/// The current of characters across the screen: around a symbol that stands in a clearing in its middle, or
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
        let ripples = symbol == "waveform"
        return AmbientCanvas { context, size, elapsed in
            let drift = elapsed.map(Grid.Drift.init(at:))
            var sage = Path(), upper = Path(), bright = Path(), dim = Path()
            // Centered on the place, which is narrower than the grid.
            let left = ((size.width - CGFloat(Grid.cols) * Grid.side) / 2).rounded()
            // The columns past the screen's edges are not worth their noise.
            let first = max(0, Int(-left / Grid.side))
            let last = min(Grid.cols, Int(((size.width - left) / Grid.side).rounded(.up)))
            for row in 0..<Grid.rows {
                for col in first..<max(first, last) {
                    let at = CGPoint(x: left + CGFloat(col) * Grid.side, y: CGFloat(row) * Grid.side)
                    if symbol == nil, let isSage = Grid.slab(col, row) {
                        if isSage {
                            PixelCell.add(PixelCell.solid, to: &sage, at: at, side: Grid.side)
                        } else {
                            PixelCell.add(PixelCell.solid, to: &upper, at: at, side: Grid.side)
                        }
                    } else if symbol != nil || !Grid.besideSlab(col, row) {
                        let (level, isBright) = Grid.current(col, row, stream: stream, drift: drift, ripples: ripples)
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
        .clipped()
    }
}

/// The sky at this hour in the brand's pixels: a low sun, a high one or the moon. It is decoration; the greeting
/// beside it says the same.
struct HomeSkyStamp: View {
    private let sky: Sky

    init(date: Date = .now) {
        sky = Sky(hour: Calendar.current.component(.hour, from: date))
    }

    var body: some View {
        AmbientCanvas { context, _, elapsed in
            for (y, line) in sky.art.enumerated() {
                for (x, mark) in line.utf8.enumerated() {
                    guard let (level, ink) = sky.cell(x, y, mark, elapsed) else { continue }
                    var path = Path()
                    PixelCell.add(level, to: &path, at: CGPoint(x: x * 6, y: y * 6), side: 6)
                    context.fill(path, with: .color(ink))
                }
            }
        }
        .frame(width: 54, height: 54)
        .accessibilityHidden(true)
    }

    private enum Sky {
        case morning, afternoon, night

        init(hour: Int) {
            switch hour {
            case 5..<12: self = .morning
            case 12..<18: self = .afternoon
            default: self = .night
            }
        }

        var art: [String] {
            switch self {
            case .morning: [
                "....#....",
                ".#.....#.",
                ".........",
                "#..###..#",
                "..#####..",
                ".#######.",
                "+++++++++",
                ".+++++++.",
                "...+++...",
            ]
            case .afternoon: [
                "....#....",
                ".#.....#.",
                "...###...",
                "..#####..",
                "#.#####.#",
                "..#####..",
                "...###...",
                ".#.....#.",
                "....#....",
            ]
            case .night: [
                "...##..+.",
                "..##.....",
                ".###...+.",
                ".###.....",
                ".####....",
                ".#####..#",
                "..######.",
                "...####..",
                ".........",
            ]
            }
        }

        /// The level and ink of a cell, nil where the sky is empty.
        func cell(_ x: Int, _ y: Int, _ mark: UInt8, _ elapsed: TimeInterval?) -> (Int, Color)? {
            let accent = Color("AccentColor")
            // The secondary label already is the desktop's muted ink at 0.6.
            func muted(_ alpha: Double) -> Color { .secondary.opacity(min(1, alpha / 0.6)) }
            let isLit = mark == UInt8(ascii: "#")
            guard isLit || mark == UInt8(ascii: "+") else { return nil }
            guard let elapsed else { return isLit ? (PixelCell.solid, accent) : (5, muted(0.6)) }
            switch (self, isLit) {
            case (.night, true):
                return (PixelCell.solid, accent)
            case (.night, false):
                // The two stars twinkle out of step.
                let glow = y == 0 ? breath(elapsed, period: 4.2) : breath(elapsed, period: 5.4, offset: 0.42)
                if glow < 0.14 { return (1, muted(0.45)) }
                return (5, glow < 0.58 ? muted(0.62) : accent.opacity(0.78))
            case (.morning, true):
                guard y <= 1 || x == 0 || x == 8 else { return (PixelCell.solid, accent) }
                let glow = breath(elapsed, period: 4.4, offset: y == 1 ? 0.5 : 0)
                return (PixelCell.solid, accent.opacity(0.68 + 0.32 * glow))
            case (.morning, false):
                // The light on the water.
                let glow = (sin(Double(x) * 0.7 + Double(y) * 1.1 - elapsed * 1.15) + 1) / 2
                return (glow < 0.32 ? 3 : glow < 0.66 ? 4 : 5, muted(0.45 + 0.25 * glow))
            case (.afternoon, _):
                let isCardinal = (x == 4 && (y == 0 || y == 8)) || (y == 4 && (x == 0 || x == 8))
                let isDiagonal = (x == 1 || x == 7) && (y == 1 || y == 7)
                guard isCardinal || isDiagonal else { return (PixelCell.solid, accent) }
                let glow = breath(elapsed, period: 4.8, offset: isDiagonal ? 0.5 : 0)
                return (PixelCell.solid, accent.opacity(0.62 + 0.38 * glow))
            }
        }
    }
}

/// The assistant's pocket notebook with a bookmark. It blinks now and then, and its sparkle breathes.
struct AssistantNotebookMascot: View {
    @Environment(\.colorScheme) private var colorScheme

    private static let stamp = [
        "                 +  ",
        "   ##########   +++ ",
        "  #..........#   +  ",
        " #.###########      ",
        " #:#+++++++##+#     ",
        " #:#+++++++##+#     ",
        " #:#++++++++++#     ",
        " #:#++#++++#++#     ",
        " #:#++#++++#++#     ",
        " #:#++++++++++#     ",
        " #:#++++##++++#     ",
        " #:#++++++++++#     ",
        "  ############      ",
        "     #     #        ",
        "    ##     ##       ",
        "                    ",
    ]

    init() {}

    var body: some View {
        let coverAlpha = colorScheme == .dark ? 0.42 : 0.25
        AmbientCanvas { context, _, elapsed in
            let blinks = elapsed.map { (4.75..<4.93).contains($0.truncatingRemainder(dividingBy: 5.1)) } ?? false
            let sparkWave = elapsed.map { breath($0, period: 3.6) }
            let hasArms = sparkWave.map { $0 >= 0.08 } ?? true
            let sparkScale = sparkWave.map { hasArms ? 0.72 + 0.68 * $0 : 0.65 } ?? 1

            var ink = Path(), cover = Path(), bookmark = Path(), sparkle = Path()
            for (y, line) in Self.stamp.enumerated() {
                for (x, mark) in line.utf8.enumerated() {
                    let pixel = CGRect(x: x * 3, y: y * 3, width: 3, height: 3)
                    if blinks && y == 7 && (x == 6 || x == 11) {
                        // The upper half of an eye closes to the cover.
                        cover.addRect(pixel)
                    } else if y <= 2 && x >= 16 {
                        if mark == UInt8(ascii: "+") && (hasArms || (x == 17 && y == 1)) { sparkle.addRect(pixel) }
                    } else {
                        switch mark {
                        case UInt8(ascii: "#"): ink.addRect(pixel)
                        case UInt8(ascii: "+"): cover.addRect(pixel)
                        case UInt8(ascii: ":"): bookmark.addRect(pixel)
                        default: break
                        }
                    }
                }
            }
            let accent = Color("AccentColor")
            context.fill(ink, with: .color(Color(.ink)))
            context.fill(cover, with: .color(accent.opacity(coverAlpha)))
            context.fill(bookmark, with: .color(accent))
            context.fill(sparkle, with: .color(accent.opacity(min(0.85, coverAlpha * sparkScale))))
        }
        .frame(width: 60, height: 48)
        .accessibilityHidden(true)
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

    /// How far the current has moved, the same for every cell of a frame.
    struct Drift {
        let x, y, phase: Float

        init(at elapsed: TimeInterval) {
            x = Float((elapsed * 0.11).truncatingRemainder(dividingBy: 1024))
            y = Float(sin(elapsed * 0.32) * 0.06)
            phase = Float(elapsed * 1.4)
        }
    }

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
    static func current(_ col: Int, _ row: Int, stream: Int, drift: Drift?, ripples: Bool) -> (level: Int, bright: Bool) {
        let (left, top) = streams[stream]
        let qx = Float(col) * 0.045 + left - (drift?.x ?? 0), qy = Float(row) * 0.12 + top + (drift?.y ?? 0)
        let bend = noise(qx * 0.8, qy * 0.8)
        var n = noise(qx + bend * 2.2, qy + bend * 2.2) * 0.65 + noise(qx * 2.7 - bend, qy * 2.7 - bend) * 0.35
        // From the middle, in cells.
        let x = Float(col) + 0.5 - Float(cols) / 2, y = Float(row) + 0.5 - Float(rows) / 2
        let distance = hypot(x / 5.5, y / 5.5)
        let room = stream == 0 ? 1 : smooth((distance - 0.75) / 0.7)
        if ripples, let drift {
            n = min(1, max(0, n + sin(distance * 3.2 - drift.phase) * 0.032 * room))
        }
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
