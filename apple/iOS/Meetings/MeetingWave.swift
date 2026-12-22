import SwiftUI

/// Three ribbons that are the microphone's low, middle and high sounds, newest at the trailing edge.
/// Silence is a flat line: nothing moves that was not heard.
struct MeetingWave: View {
    let meter: MeetingMeter?
    let paused: Bool
    var compact = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var scheme
    @State private var trace = WaveTrace()

    var body: some View {
        Group {
            if reduceMotion { still } else { moving }
        }
        .saturation(paused ? 0 : 1)
        .opacity(paused ? 0.45 : 1)
        .animation(.easeOut(duration: 0.25), value: paused)
        .accessibilityHidden(true)
    }

    private var moving: some View {
        TimelineView(.animation(minimumInterval: compact ? 1.0 / 30 : nil, paused: paused || meter == nil)) { timeline in
            Canvas { context, size in
                trace.advance(to: timeline.date, meter: meter)
                draw(in: context, size: size)
            }
        }
    }

    /// With Reduce Motion, a level that changes four times a second instead of moving curves.
    private var still: some View {
        TimelineView(.periodic(from: .now, by: 0.25)) { timeline in
            Canvas { context, size in
                if !paused { trace.advance(to: timeline.date, meter: meter) }
                let height = min(size.height, compact ? 4 : 8)
                let bar = CGRect(x: 0, y: (size.height - height) / 2, width: size.width, height: height)
                context.fill(Capsule().path(in: bar), with: .color(.secondary.opacity(0.2)))
                let level = paused ? 0 : CGFloat(trace.latest)
                if level > 0.02 {
                    let lit = CGRect(x: bar.minX, y: bar.minY, width: max(height, bar.width * level), height: height)
                    context.fill(Capsule().path(in: lit), with: .color(.indigo))
                }
            }
        }
    }

    private struct Ribbon {
        let band: Int, turn: Double, offset: Double, colors: [Color]
    }

    private static let ribbons = [
        Ribbon(band: 0, turn: 2 * .pi / 62, offset: 0, colors: [.indigo, .blue]),
        Ribbon(band: 1, turn: 2 * .pi / 44, offset: 1.9, colors: [.blue, .cyan]),
        Ribbon(band: 2, turn: 2 * .pi / 30, offset: 3.7, colors: [.teal, .mint]),
    ]

    private func draw(in context: GraphicsContext, size: CGSize) {
        guard size.width > 0, size.height > 0 else { return }
        var context = context
        context.blendMode = scheme == .dark ? .plusLighter : .normal
        let span = compact ? 44.0 : 170.0
        let columns = max(2, Int(size.width / (compact ? 1.5 : 3)))
        let middle = size.height / 2
        let line = compact ? 0.6 : 0.9
        let shading = { (colors: [Color], opacity: Double) in
            GraphicsContext.Shading.linearGradient(
                Gradient(colors: colors.map { $0.opacity(opacity) }),
                startPoint: .zero, endPoint: CGPoint(x: size.width, y: 0))
        }
        var upper = [CGPoint](repeating: .zero, count: columns + 1)
        var lower = upper
        for ribbon in Self.ribbons {
            var center = Path()
            for column in 0...columns {
                let along = Double(column) / Double(columns)
                let moment = trace.playhead - span * (1 - along)
                // Both ends run into the resting line.
                let taper = Self.ease(along / 0.3) * Self.ease((1 - along) / 0.14)
                let level = Double(trace.level(at: moment, band: ribbon.band)) * taper
                let angle = moment * ribbon.turn + ribbon.offset
                let x = size.width * along
                let y = middle + middle * 0.62 * level * sin(angle)
                let half = line + middle * 0.34 * level * (0.62 + 0.38 * cos(angle * 0.7))
                upper[column] = CGPoint(x: x, y: y - half)
                lower[columns - column] = CGPoint(x: x, y: y + half)
                let point = CGPoint(x: x, y: y)
                if column == 0 { center.move(to: point) } else { center.addLine(to: point) }
            }
            var body = Path()
            body.addLines(upper)
            for point in lower { body.addLine(to: point) }
            body.closeSubpath()
            context.fill(body, with: shading(ribbon.colors, scheme == .dark ? 0.5 : 0.42))
            if !compact { context.stroke(center, with: shading(ribbon.colors, 0.9), lineWidth: 1) }
        }
    }

    private static func ease(_ value: Double) -> Double {
        let t = min(1, max(0, value))
        return t * t * (3 - 2 * t)
    }
}

/// Sound arrives in bursts of about a tenth of a second. The playhead runs evenly a little behind it.
@MainActor
private final class WaveTrace {
    private(set) var playhead = 0.0
    private var values = [MeetingMeter.Bands](repeating: .zero, count: MeetingMeter.capacity)
    private var count = 0
    private var last: Date?

    var latest: Float { values.last?.max() ?? 0 }

    func advance(to date: Date, meter: MeetingMeter?) {
        guard let meter else { return }
        let elapsed = last.map { min(0.25, max(0, date.timeIntervalSince($0))) } ?? 0
        last = date
        count = meter.read(into: &values)
        // Rounds the corners of a sudden sound. It reaches three values, fewer than the playhead stays behind.
        for _ in 0..<3 {
            var before = values[0]
            for index in 1..<(values.count - 1) {
                let own = values[index]
                values[index] = (before + 2 * own + values[index + 1]) / 4
                before = own
            }
        }
        let target = Double(count) - 6
        playhead += elapsed * MeetingMeter.rate
        let behind = target - playhead
        playhead = abs(behind) > 25 ? target : playhead + behind * min(1, elapsed * 2)
        playhead = min(playhead, Double(count - 1))
    }

    func level(at moment: Double, band: Int) -> Float {
        let lower = moment.rounded(.down)
        let index = Int(lower) - (count - values.count)
        guard index >= 0, index < values.count else { return 0 }
        let next = min(index + 1, values.count - 1)
        let part = Float(moment - lower)
        return values[index][band] * (1 - part) + values[next][band] * part
    }
}
