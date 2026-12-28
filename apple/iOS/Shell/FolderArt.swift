import CryptoKit
import SwiftUI

/// The color of a folder. It follows the folder's id, so it is the same on every device and survives a rename.
enum FolderColor {
    private static let palette: [UInt32] = [0x86b5ef, 0xe9b578, 0xa49af2, 0x80c8ad, 0xe497a4, 0x88c6d9]

    /// FNV-1a, 32 bits.
    fileprivate static func hash(_ id: String) -> UInt32 {
        id.utf8.reduce(UInt32(2_166_136_261)) { ($0 ^ UInt32($1)) &* 16_777_619 }
    }

    private static func rgb(for id: String) -> UInt32 { palette[Int(hash(id) % UInt32(palette.count))] }

    static func color(for id: String) -> Color { Color(uiColor: UIColor(rgb: rgb(for: id))) }

    /// The ink of every tone of a cover, in the order of `FolderCoverArt.Tone`.
    fileprivate static func tones(for id: String, dark: Bool) -> [Color] {
        var own = HSL(rgb: rgb(for: id))
        // Lights are amber, or rose where the folder itself is amber.
        var light = (0.05..<0.16).contains(own.hue)
            ? HSL(hue: 0.97, saturation: 0.62, lightness: 0.76)
            : HSL(hue: 0.115, saturation: 0.76, lightness: 0.74)
        if !dark {
            // The folder colors are pastels, too pale for a white page.
            own.lightness *= 0.68
            light.lightness *= 0.66
        }
        return [
            // The secondary label is already a reduced ink.
            .secondary,
            own.color.opacity(dark ? 0.3 : 0.4),
            own.color.opacity(dark ? 0.56 : 0.68),
            own.color,
            light.color,
        ]
    }

    private struct HSL {
        var hue: Double
        var saturation: Double
        var lightness: Double

        init(hue: Double, saturation: Double, lightness: Double) {
            self.hue = hue
            self.saturation = saturation
            self.lightness = lightness
        }

        init(rgb: UInt32) {
            let r = Double(rgb >> 16 & 0xff) / 255
            let g = Double(rgb >> 8 & 0xff) / 255
            let b = Double(rgb & 0xff) / 255
            let high = max(r, g, b), low = min(r, g, b)
            let range = high - low
            lightness = (high + low) / 2
            guard range > 0 else {
                hue = 0
                saturation = 0
                return
            }
            saturation = range / (1 - abs(2 * lightness - 1))
            let sixth: Double
            if high == r { sixth = (g - b) / range + (g < b ? 6 : 0) }
            else if high == g { sixth = (b - r) / range + 2 }
            else { sixth = (r - g) / range + 4 }
            hue = sixth / 6
        }

        var color: Color {
            let brightness = lightness + saturation * min(lightness, 1 - lightness)
            return Color(hue: hue, saturation: brightness == 0 ? 0 : 2 * (1 - lightness / brightness), brightness: brightness)
        }
    }
}

/// The drawn cover of a folder: a small scene made of cells matching the desktop app's drawn covers. A scene, an ink
/// and a seed describe it completely, so every device shows the same picture.
struct FolderCoverArt: Hashable {
    /// The raw values are the names in the stored entry, which other devices read.
    enum Scene: String, CaseIterable {
        case ridge, shore, orbit, skyline, meadow, contour, weave
    }

    enum Ink: String {
        /// Small solid squares; shading is dithered.
        case pixel
        /// The characters `· : - = + #`; shading picks the character.
        case character = "text"
    }

    /// What a cell shows. The folder and the appearance decide the color.
    enum Tone: Int, CaseIterable {
        /// Stars and other small marks.
        case dust
        case far, middle, near
        /// The sun, a lit window, a flower.
        case light
    }

    struct Cell: Equatable {
        /// 0 is empty, `PixelCell.solid` a solid pixel.
        let level: Int
        let tone: Tone
    }

    let scene: Scene
    let ink: Ink
    let seed: UInt32

    /// The cover of a folder nobody has chosen one for.
    static func automatic(folderID: String) -> FolderCoverArt {
        let seed = FolderColor.hash(folderID)
        return FolderCoverArt(scene: Scene.allCases[Int(mix(seed) % UInt32(Scene.allCases.count))], ink: .pixel, seed: seed)
    }

    /// Reads a stored layout entry such as `cover_ridge_pixel_0a1b2c3d`.
    static func parse(_ entry: String) -> FolderCoverArt? {
        let parts = entry.split(separator: "_", omittingEmptySubsequences: false).map(String.init)
        guard parts.count == 4, parts[0] == "cover", let scene = Scene(rawValue: parts[1]), let ink = Ink(rawValue: parts[2]),
              let seed = UInt32(parts[3], radix: 16) else { return nil }
        return FolderCoverArt(scene: scene, ink: ink, seed: seed)
    }

    /// The cells of the picture, row by row.
    func cells(cols: Int, rows: Int) -> [Cell] {
        let picture = FolderPicture(self, width: Float(cols), height: Float(rows))
        var cells: [Cell] = []
        cells.reserveCapacity(cols * rows)
        for row in 0..<rows {
            for col in 0..<cols {
                let drawn = picture.at(Float(col), Float(row))
                let shade = drawn.shade * picture.edge(Float(col))
                let level: Int = switch ink {
                case .pixel: shade > threshold(col, row) ? PixelCell.solid : 0
                case .character: Int(min(6, max(0, shade * 6.6)))
                }
                cells.append(Cell(level: level, tone: drawn.tone))
            }
        }
        return cells
    }
}

private func mix(_ value: UInt32) -> UInt32 {
    var x = value
    x = (x ^ (x >> 16)) &* 0x45d9_f3b5
    x = (x ^ (x >> 15)) &* 0x2c1b_3c6d
    return x ^ (x >> 16)
}

private func unit(_ x: UInt32) -> Float { Float(x >> 8) / 16_777_216 }

private let ditherTile: [Float] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]

/// Ordered dithering: how dark a cell must be to be drawn, by its place in a 4 by 4 tile.
private func threshold(_ col: Int, _ row: Int) -> Float {
    (ditherTile[row % 4 * 4 + col % 4] + 0.5) / 16
}

private func smooth(_ value: Float) -> Float {
    let v = min(1, max(0, value))
    return v * v * (3 - 2 * v)
}

/// The remainder that is never negative.
private func wrap(_ value: Float, _ size: Float) -> Float {
    let rest = value.truncatingRemainder(dividingBy: size)
    return rest < 0 ? rest + size : rest
}

/// Computes the cells of one picture.
private struct FolderPicture {
    typealias Tone = FolderCoverArt.Tone
    typealias Drawn = (shade: Float, tone: Tone)

    private static let empty: Drawn = (0, .dust)
    private static let ranges: [(layer: Float, tone: Tone)] = [(2, .near), (1, .middle), (0, .far)]
    private static let streets: [(layer: Float, tone: Tone)] = [(1, .near), (0, .far)]
    private static let neighbours: [Float] = [0, 1, -1]

    private let scene: FolderCoverArt.Scene
    private let seed: UInt32
    /// Cells across and down.
    private let w: Float
    private let h: Float
    /// Four numbers from 0 to 1 that place the parts of the scene.
    private let dice: [Float]

    init(_ art: FolderCoverArt, width: Float, height: Float) {
        scene = art.scene
        seed = art.seed
        w = width
        h = height
        dice = [UInt32(1), 2, 3, 4].map { unit(mix(art.seed ^ mix($0))) }
    }

    /// The picture dissolves at its left and right ends.
    func edge(_ x: Float) -> Float {
        smooth(min(x + 1, w - x) / (w * 0.14))
    }

    func at(_ x: Float, _ y: Float) -> Drawn {
        switch scene {
        case .ridge: ridge(x, y)
        case .shore: shore(x, y)
        case .orbit: orbit(x, y)
        case .skyline: skyline(x, y)
        case .meadow: meadow(x, y)
        case .contour: contour(x, y)
        case .weave: weave(x, y)
        }
    }

    // MARK: Parts

    /// A fixed random number for a pair of whole numbers.
    private func chance(_ a: Float, _ b: Float) -> Float {
        let a = UInt32(bitPattern: Int32(a)) &* 0x9e37_79b1
        let b = UInt32(bitPattern: Int32(b)) &* 0x85eb_ca77
        let turned = (b << 13) | (b >> 19)
        return unit(mix(seed ^ mix(a ^ turned)))
    }

    /// Smooth noise from 0 to 1.
    private func noise(_ x: Float, _ y: Float) -> Float {
        let i = x.rounded(.down), j = y.rounded(.down)
        let u = smooth(x - i), v = smooth(y - j)
        func lerp(_ a: Float, _ b: Float, _ t: Float) -> Float { a + (b - a) * t }
        let above = lerp(chance(i, j), chance(i + 1, j), u)
        let below = lerp(chance(i, j + 1), chance(i + 1, j + 1), u)
        return lerp(above, below, v)
    }

    /// Noise along a line with sharp summits, from 0 to 1.
    private func peaks(_ x: Float, _ row: Float) -> Float {
        let i = x.rounded(.down)
        // Valleys lie at whole numbers and a summit somewhere between each two.
        let summit = 0.3 + chance(i, row + 3) * 0.4
        let high = 0.45 + chance(i, row + 4) * 0.55
        let at = x - i
        if at < summit {
            let from = chance(i, row + 5) * 0.4
            return from + (high - from) * at / summit
        }
        let to = chance(i + 1, row + 5) * 0.4
        return high + (to - high) * (at - summit) / (1 - summit)
    }

    private func sky(_ x: Float, _ y: Float) -> Drawn {
        chance(x, y + 900) > 0.985 ? (0.45, .dust) : Self.empty
    }

    /// Distance to a point, in radii of `r`.
    private func distance(_ x: Float, _ y: Float, _ cx: Float, _ cy: Float, _ r: Float) -> Float {
        hypotf(x + 0.5 - cx, y + 0.5 - cy) / r
    }

    // MARK: Scenes

    /// Three ranges in front of a sun that sinks behind them.
    private func ridge(_ x: Float, _ y: Float) -> Drawn {
        for (layer, tone) in Self.ranges {
            let step: Float = h * (1.45 - layer * 0.2)
            let broad: Float = peaks(x / step + dice[1] * 9, layer * 40) * 0.8
            let fine: Float = peaks(x / step * 3.1, layer * 40 + 9) * 0.2
            let rise = broad + fine
            let base: Float = h * (0.02 + layer * 0.24)
            let top: Float = base + (1 - rise) * h * (0.78 - layer * 0.12)
            if y >= top {
                let depth = (y - top) / h
                return (0.95 - depth * (0.9 - layer * 0.35), tone)
            }
        }
        if distance(x, y, w * (0.3 + dice[0] * 0.45), h * 0.36, h * 0.25) < 1 { return (1, .light) }
        return sky(x, y)
    }

    /// A low sun over water, and its light broken up by the waves.
    private func shore(_ x: Float, _ y: Float) -> Drawn {
        let horizon = (h * 0.56).rounded()
        let cx: Float = w * (0.3 + dice[0] * 0.4)
        if y < horizon {
            // Nothing is drawn right above the water, so the sun and its light stay apart.
            if y == horizon - 1 { return Self.empty }
            let rise: Float = horizon - h * (0.06 + dice[1] * 0.14)
            if distance(x, y, cx, rise, h * 0.32) < 1 { return (1, .light) }
            // Long thin clouds.
            let cloud = noise(x / (h * 0.9), (y / 2).rounded(.down) * 3.1)
            return y > h * 0.08 && cloud > 0.74 ? (0.5, .far) : Self.empty
        }
        let down = (y - horizon) / (h - horizon)
        // Waves get longer towards the viewer.
        let long: Float = 2.5 + down * h * 0.55
        let wave = noise(x / long + y * 7.7, y * 1.3)
        // Short dashes on every other row, wide under the sun and scattered further down.
        let spread: Float = h * (0.24 - down * 0.14)
        let reach: Float = spread * (0.5 + chance(y, 60) * 0.8)
        let sway: Float = (chance(y, 61) - 0.5) * h * 0.3 * down
        let off = abs(x + 0.5 - cx - sway)
        if (y - horizon).truncatingRemainder(dividingBy: 2) == 1, off < reach { return (1, .light) }
        let tone: Tone = down < 0.3 ? .far : down < 0.65 ? .middle : .near
        return (wave > 0.42 ? 0.95 : 0.3, tone)
    }

    /// A shaded planet with a ring, and a small moon.
    private func orbit(_ x: Float, _ y: Float) -> Drawn {
        let cx: Float = w * (0.34 + dice[0] * 0.32)
        let cy: Float = h * 0.52
        let r: Float = h * (0.3 + dice[1] * 0.08)
        let dx = (x + 0.5 - cx) / r, dy = (y + 0.5 - cy) / r
        let tilt: Float = 0.18 + dice[2] * 0.2
        let rx = dx + dy * tilt, ry = dy - dx * tilt
        let ring = hypotf(rx, ry * 4.2)
        let distance = hypotf(dx, dy)
        if ring >= 1.55, ring < 2.15, ry > 0 || distance > 1 {
            return (ring > 1.78 && ring < 1.88 ? 0 : 0.9, .light)
        }
        if distance < 1 {
            let up = (1 - distance * distance).squareRoot()
            let facing: Float = -dx * 0.55 - dy * 0.5 + up * 0.62
            let lit = min(1, max(0, facing))
            let band: Float = noise(dx * 0.7 + 3, (dy - dx * tilt) * 4.5) * 0.35
            return lit > 0.62 ? (0.78 + band, .near) : (0.5 + lit * 0.6 + band * 0.5, .middle)
        }
        let side: Float = dice[0] < 0.5 ? 1 : -1
        let moonX: Float = cx + side * h * 1.35
        let moonY: Float = h * (0.2 + dice[3] * 0.2)
        if self.distance(x, y, moonX, moonY, h * 0.09) < 1 { return (1, .far) }
        return chance(x, y + 900) > 0.975 ? (0.55, .dust) : Self.empty
    }

    /// Two rows of buildings, some windows still lit.
    private func skyline(_ x: Float, _ y: Float) -> Drawn {
        for (layer, tone) in Self.streets {
            let plot = max(5, h * (0.34 - layer * 0.04)).rounded()
            let middle = (plot / 2).rounded(.down)
            let shifted: Float = x + layer * middle + (dice[1] * 9).rounded(.down)
            let lot = (shifted / plot).rounded(.down)
            let inside = wrap(shifted, plot)
            let tall = chance(lot, 70 + layer)
            let share: Float = 0.16 + layer * 0.3 + (1 - tall) * 0.4
            let top = (h * share).rounded()
            // A gap between some buildings, and a mast on the tallest.
            let gap = inside == 0 && chance(lot, 80 + layer) > 0.3
            if tall > 0.78, inside == middle, y >= top - h * 0.12, y < top { return (1, tone) }
            if y < top || gap { continue }
            let col = inside.truncatingRemainder(dividingBy: 2)
            let row = (y - top).truncatingRemainder(dividingBy: 3)
            if layer == 1, col == 0, row == 1, inside < plot - 1 {
                return chance(x, y) > 0.56 ? (1, .light) : Self.empty
            }
            return (layer == 1 ? 1 : 0.7, tone)
        }
        let moonX: Float = w * (0.25 + dice[0] * 0.5)
        let moonY: Float = h * 0.22, r: Float = h * 0.14
        if distance(x, y, moonX, moonY, r) < 1, distance(x, y, moonX + r * 0.6, moonY - r * 0.3, r) >= 1 {
            return (1, .light)
        }
        return sky(x, y)
    }

    /// Flowers on long stems over grass.
    private func meadow(_ x: Float, _ y: Float) -> Drawn {
        let plot = max(6, h * 0.42).rounded()
        for near in Self.neighbours {
            let lot = (x / plot).rounded(.down) + near
            let root: Float = lot * plot + (plot * (0.25 + chance(lot, 21) * 0.5)).rounded()
            // No flower stands where the picture dissolves.
            if chance(lot, 20) < 0.22 || edge(root - h * 0.1) < 0.9 || edge(root + h * 0.1) < 0.9 { continue }
            let bloom = (h * (0.2 + chance(lot, 22) * 0.36)).rounded()
            let dx = x - root, dy = y - bloom
            let r = max(1, h * (0.075 + chance(lot, 23) * 0.05))
            let reach = hypotf(dx, dy)
            if reach <= r * 0.5 { return (1, .near) }
            // Round heads, or tulips: a cup with a notched rim.
            let head: Bool
            if chance(lot, 24) > 0.55 {
                let rim = -(r * 1.1).rounded()
                head = abs(dx) <= r * 1.2 && dy >= rim && abs(dx) + dy <= r * 1.6 && (dy > rim || Int(dx) % 2 == 0)
            } else {
                head = reach <= r * 1.5
            }
            if head { return (1, .light) }
            if dx == 0, y > bloom { return (1, .middle) }
            // One leaf on each side, at different heights.
            let leaf: Float = dy - h * (0.24 + chance(lot, 25) * 0.12)
            if abs(abs(dx) - abs(leaf) - 1) < 0.6, abs(dx) < h * 0.1, leaf <= 0 { return (1, .middle) }
        }
        let blade: Float = chance(x, 30) * 0.6 + noise(x / 5, 31) * 0.4
        let top: Float = h * (1 - 0.12 - blade * 0.24)
        if y >= top { return (0.95, chance(x, 32) > 0.5 ? .near : .middle) }
        let hill: Float = h * (0.86 - noise(x / (h * 1.6), 33) * 0.34)
        return y >= hill ? (0.4, .far) : Self.empty
    }

    /// The height lines of a map.
    private func contour(_ x: Float, _ y: Float) -> Drawn {
        let scale = h * 0.95
        func band(_ x: Float, _ y: Float) -> Float {
            let broad: Float = noise(x / scale, y / scale * 1.2) * 0.88
            let fine: Float = noise(x / scale * 1.9, y / scale * 1.9 + 50) * 0.12
            return ((broad + fine) * 9).rounded(.down)
        }
        // A line runs where the next cell to the right or below lies in another band.
        let here = band(x, y), right = band(x + 1, y), under = band(x, y + 1)
        let ends = smooth(min(y + 1, h - y) / (h * 0.16))
        if right != here || under != here {
            let line = max(here, right, under)
            return (ends, line <= 3 ? .far : line <= 5 ? .middle : line <= 6 ? .near : .light)
        }
        return here >= 6 ? (0.22 * ends, .near) : Self.empty
    }

    /// A woven band: one motif, mirrored both ways, in alternating colors.
    private func weave(_ x: Float, _ y: Float) -> Drawn {
        let tile: Float = 12
        // Whole motifs, centered, with a border line above and below.
        let bands = max(1, ((h - 2) / tile).rounded(.down))
        let pad = ((h - bands * tile) / 2).rounded(.down)
        let inner = y - pad
        if inner < 0 || inner >= bands * tile {
            return inner == -2 || inner == bands * tile + 1 ? (1, .far) : Self.empty
        }
        let across = x - ((w - tile) / 2).rounded(.down)
        let tx = (across / tile).rounded(.down), ty = (inner / tile).rounded(.down)
        func fold(_ value: Float) -> Float {
            let v = wrap(value, tile)
            return min(v, tile - 1 - v)
        }
        let a = fold(across), b = fold(inner)
        // Also mirrored along the diagonal, which makes it read as cloth instead of noise.
        let lo = min(a, b), hi = max(a, b)
        let ring = wrap((lo + hi + dice[0] * 5).rounded(.down), 4)
        guard ring < 2 || chance(lo, hi) > 0.68 else { return Self.empty }
        let sum = lo + hi
        return (1, sum >= 9 ? .light : sum >= 6 ? .near : wrap(tx + ty, 2) == 0 ? .middle : .far)
    }
}

/// A picture as one path for every tone, kept so that scrolling and redraws never compute cells again.
private final class FolderDrawing {
    let paths: [Path]

    private static let kept: NSCache<NSString, FolderDrawing> = {
        let cache = NSCache<NSString, FolderDrawing>()
        cache.countLimit = 96
        return cache
    }()

    static func side(_ ink: FolderCoverArt.Ink) -> CGFloat { ink == .pixel ? 4 : 6 }

    static func of(_ art: FolderCoverArt, cols: Int, rows: Int) -> FolderDrawing {
        let key = "\(art.scene.rawValue)_\(art.ink.rawValue)_\(art.seed)_\(cols)_\(rows)" as NSString
        if let drawing = kept.object(forKey: key) { return drawing }
        let drawing = FolderDrawing(art, cols: cols, rows: rows)
        kept.setObject(drawing, forKey: key)
        return drawing
    }

    private init(_ art: FolderCoverArt, cols: Int, rows: Int) {
        let side = Self.side(art.ink)
        var paths = [Path](repeating: Path(), count: FolderCoverArt.Tone.allCases.count)
        for (index, cell) in art.cells(cols: cols, rows: rows).enumerated() where cell.level > 0 {
            let at = CGPoint(x: CGFloat(index % cols) * side, y: CGFloat(index / cols) * side)
            switch art.ink {
            // The last point of a pixel is the gap to the next one.
            case .pixel: paths[cell.tone.rawValue].addRect(CGRect(x: at.x, y: at.y, width: side - 1, height: side - 1))
            case .character: PixelCell.add(cell.level, to: &paths[cell.tone.rawValue], at: at, side: side)
            }
        }
        self.paths = paths
    }
}

/// The drawn cover, in the folder's color.
struct FolderCoverView: View {
    @Environment(\.colorScheme) private var colorScheme
    let folderID: String
    let art: FolderCoverArt
    let height: CGFloat

    var body: some View {
        let tones = FolderColor.tones(for: folderID, dark: colorScheme == .dark)
        let side = FolderDrawing.side(art.ink)
        Canvas { context, size in
            guard size.width >= side, size.height >= side else { return }
            let cols = Int(size.width / side), rows = Int(size.height / side)
            let drawing = FolderDrawing.of(art, cols: cols, rows: rows)
            // Whole points keep every square sharp.
            context.translateBy(x: ((size.width - CGFloat(cols) * side) / 2).rounded(),
                                y: (size.height - CGFloat(rows) * side).rounded())
            for (path, tone) in zip(drawing.paths, tones) { context.fill(path, with: .color(tone)) }
        }
        .frame(maxWidth: .infinity).frame(height: height)
        .accessibilityHidden(true)
    }
}

/// What the desktop stores about a folder in `Basa Workspace/`: how its overview is laid out and what is connected to
/// it. A record that is missing or cannot be read counts as not customized. This iPhone only reads them.
struct FolderMetadata: Equatable {
    enum Section: String, CaseIterable, Identifiable {
        case pages, tasks, connections
        var id: String { rawValue }
    }

    enum Cover: Equatable {
        /// The drawing that follows the folder's id.
        case automatic
        case drawn(FolderCoverArt)
        case hidden
    }

    struct Connection: Identifiable, Equatable {
        enum Kind: String, Decodable { case web, repo, directory }
        let id: String
        let kind: Kind
        let name: String
        /// Only a website has one: local paths stay on the computer they belong to.
        let url: URL?
    }

    /// The shown sections, in order.
    private(set) var sections = Section.allCases
    private(set) var showsIcon = true
    private(set) var cover = Cover.automatic
    /// Pages that hold other pages are cards, as subfolders always are here.
    private(set) var pageCards = false
    private(set) var connections: [Connection] = []
    /// The chosen drawings of the pages directly inside, by page id.
    private(set) var childCovers: [String: FolderCoverArt] = [:]

    /// Reads files: call it off the main thread.
    static func load(root: URL, folderID: String, children: [String]) -> FolderMetadata {
        let directory = root.appending(path: "Basa Workspace", directoryHint: .isDirectory)
        guard let names = try? FileManager.default.contentsOfDirectory(atPath: directory.path) else { return FolderMetadata() }
        let files = Set(names)
        var metadata = FolderMetadata(layout: layout(of: folderID, in: directory, files: files))
        for child in children {
            if case let .drawn(art) = FolderMetadata(layout: layout(of: child, in: directory, files: files)).cover {
                metadata.childCovers[child] = art
            }
        }
        metadata.connections = names
            .compactMap { name -> Connection? in
                guard name.hasPrefix("connection-"), name.hasSuffix(".json"),
                      let record = read(ConnectionRecord.self, at: directory.appending(path: name)),
                      let connection = record.connection(of: folderID),
                      name == connectionFile(folderID: folderID, id: connection.id) else { return nil }
                return connection
            }
            .sorted { ($0.name, $0.id) < ($1.name, $1.id) }
        return metadata
    }

    private init(layout entries: [String] = []) {
        var order: [(section: Section, shown: Bool)] = []
        for entry in entries {
            let shown = !entry.hasPrefix("-")
            let id = shown ? entry : String(entry.dropFirst())
            if let section = Section(rawValue: id) {
                if !order.contains(where: { $0.section == section }) { order.append((section, shown)) }
                continue
            }
            switch id {
            case "icon": showsIcon = shown
            case "cover_none": cover = .hidden
            case "pages_cards": pageCards = true
            // Entries of a newer version are left alone.
            default: if let art = FolderCoverArt.parse(id) { cover = .drawn(art) }
            }
        }
        for section in Section.allCases where !order.contains(where: { $0.section == section }) { order.append((section, true)) }
        sections = order.filter(\.shown).map(\.section)
    }

    private struct LayoutRecord: Decodable {
        let version: Int
        let folder: String
        let sections: [String]
    }

    private struct ConnectionRecord: Decodable {
        let version: Int
        let folder: String
        let id: String
        let kind: Connection.Kind
        let name: String
        let url: String?

        func connection(of folderID: String) -> Connection? {
            guard version == 1, folder == folderID, !name.isEmpty else { return nil }
            guard kind == .web else { return Connection(id: id, kind: kind, name: name, url: nil) }
            guard let url = url.flatMap(URL.init(string:)), let scheme = url.scheme?.lowercased(),
                  scheme == "https" || scheme == "http", url.host() != nil else { return nil }
            return Connection(id: id, kind: kind, name: name, url: url)
        }
    }

    /// The one file name a connection record may have; conflict copies and renamed records are not settings.
    private static func connectionFile(folderID: String, id: String) -> String {
        var bytes = Data(folderID.utf8)
        bytes.append(0)
        bytes.append(contentsOf: id.utf8)
        let key = SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
        return "connection-\(key).json"
    }

    private static func layout(of folderID: String, in directory: URL, files: Set<String>) -> [String] {
        let key = SHA256.hash(data: Data(folderID.utf8)).map { String(format: "%02x", $0) }.joined()
        let name = "folder-\(key).json"
        guard files.contains(name), let record = read(LayoutRecord.self, at: directory.appending(path: name)),
              record.version == 1, record.folder == folderID else { return [] }
        return record.sections
    }

    private static func read<Record: Decodable>(_ type: Record.Type, at file: URL) -> Record? {
        guard let data = try? Data(contentsOf: file) else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }
}
