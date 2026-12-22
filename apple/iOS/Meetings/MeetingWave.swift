import SwiftUI

/// The microphone's sound as the brand's pixels, newest at the trailing edge: solid cells as far as half its loudness,
/// then characters up to its peak. Silence is a row of dots: nothing moves that was not heard.
struct MeetingWave: View {
    let meter: MeetingMeter?
    let paused: Bool
    var compact = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @State private var trace = WaveTrace()

    var body: some View {
        Group {
            if reduceMotion { still } else { moving }
        }
        .saturation(paused ? 0 : 1)
        // Gray on the dark canvas needs more of itself to be seen.
        .opacity(paused ? (colorScheme == .dark ? 0.75 : 0.45) : 1)
        .animation(.easeOut(duration: 0.25), value: paused)
        .accessibilityHidden(true)
    }

    private var moving: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30, paused: paused || meter == nil)) { timeline in
            Canvas { context, size in
                trace.advance(to: timeline.date, meter: meter)
                draw(in: context, size: size)
            }
        }
    }

    /// With Reduce Motion, a level that changes four times a second instead of moving cells.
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
                    context.fill(Capsule().path(in: lit), with: .color(Color("AccentColor")))
                }
            }
        }
    }

    private func draw(in context: GraphicsContext, size: CGSize) {
        // Characters cannot be read at the compact size, so it has solid pixels only.
        let cell: CGFloat = compact ? 3 : 6
        let columns = Int(size.width / cell)
        let rows = Int((size.height / cell - 1) / 2)
        guard columns > 0, rows > 0 else { return }
        // The column that sounds now is a whole one, so cells keep their shape as they move.
        let points = 3
        let newest = Int(trace.playhead) / points
        let middle = ((size.height - cell) / 2).rounded()
        for back in 0..<columns {
            let moment = Double((newest - back) * points)
            let bands = (0..<3).map { Double(trace.level(at: moment, band: $0)) }
            let reach = Double(rows + 1)
            // The level falls without ever reaching zero: what is left next to the floor is silence.
            let heard = bands.max()! > 0.02
            let peak = heard ? bands.max()! * reach : 0, loud = heard ? bands.reduce(0, +) / 3 * reach : 0
            // Half the loudness is solid, which leaves room for the characters in steady speech.
            let core = loud / 2
            var lit = Path(), rest = Path()
            for row in -rows...rows {
                let distance = Double(abs(row))
                let level: Int
                if distance < core || (compact && distance < peak) {
                    level = PixelCell.solid
                } else if distance < peak {
                    level = 1 + Int(min(5, (peak - distance) / max(1, peak - core) * 5))
                } else if row == 0 {
                    level = compact ? PixelCell.solid : 1
                } else {
                    continue
                }
                let place = CGPoint(x: size.width - CGFloat(back + 1) * cell, y: middle + CGFloat(row) * cell)
                if distance < peak {
                    PixelCell.add(level, to: &lit, at: place, side: cell)
                } else {
                    PixelCell.add(level, to: &rest, at: place, side: cell)
                }
            }
            // History fades out towards the leading edge.
            let fade = 0.2 + 0.8 * min(1, (1 - Double(back) / Double(columns)) / 0.45)
            context.fill(lit, with: .color(Color("AccentColor").opacity(fade)))
            context.fill(rest, with: .color(.secondary.opacity(fade)))
        }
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
