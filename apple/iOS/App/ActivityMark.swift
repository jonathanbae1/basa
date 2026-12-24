import SwiftUI

/// A compact status mark beside a label. Never animates a determinate value.
struct ActivityMark: View {
    enum Kind { case writing, checking, transfer, listening, waiting, thinking }
    let kind: Kind
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.scenePhase) private var phase
    @ScaledMetric private var side: CGFloat = 19

    init(_ kind: Kind) { self.kind = kind }

    var body: some View {
        let still = reduced || phase != .active
        TimelineView(.animation(minimumInterval: kind == .thinking ? 0.12 : 1.0 / 30, paused: still)) { clock in
            Canvas { context, bounds in
                let period = kind == .thinking ? 1.44 : 1.6
                let t = still ? 0.36 : (clock.date.timeIntervalSinceReferenceDate / period).truncatingRemainder(dividingBy: 1)
                if kind == .thinking {
                    Self.drawBubble(in: context, size: bounds, dots: Self.thinkingDots(still ? nil : t))
                    return
                }
                context.scaleBy(x: bounds.width / 20, y: bounds.height / 20)
                func pulse(_ p: Double) -> CGFloat { (1 - cos(p * 2 * .pi)) / 2 }
                func bar(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, alpha: Double = 1) {
                    context.fill(Path(roundedRect: CGRect(x: x, y: y, width: w, height: h), cornerRadius: min(w, h) / 2),
                                 with: .color(.primary.opacity(alpha)))
                }
                switch kind {
                case .thinking: break
                case .writing:
                    for i in 0..<3 {
                        let y = 3 + CGFloat(i) * 6
                        let split = 3 + 4 * pulse(t + Double(i) / 3)
                        let ink = i == 2 ? 1.0 : 0.55
                        bar(1, y, split, 2, alpha: ink)
                        bar(split + 3, y, 4.5, 2, alpha: ink)
                        if i == 2 { bar(split + 9, y - 1.5, 1.5, 5) }
                        else { bar(split + 9.5, y, 9.5 - split, 2, alpha: ink) }
                    }
                case .listening:
                    for i in 0..<5 {
                        let height = 3 + CGFloat(14 - 4 * abs(i - 2)) * pulse(t * 2 - Double(i) / 6)
                        bar(1 + 3.9 * CGFloat(i), 10 - height / 2, 2.2, height)
                    }
                case .waiting:
                    context.stroke(Path(ellipseIn: CGRect(x: 6, y: 6, width: 8, height: 8)), with: .foreground, lineWidth: 1.5)
                    let y = 16 * pulse(t)
                    bar(8, y, 4, 4)
                    bar(9, 17 - y, 2, 2, alpha: 0.6)
                case .checking, .transfer:
                    let track = Path(ellipseIn: CGRect(x: 3, y: 3, width: 14, height: 14))
                    context.stroke(track, with: .color(.primary.opacity(0.24)), lineWidth: 1.6)
                    bar(8, kind == .checking ? 8 : 4 + 8 * pulse(t), 4, 4)
                    var arc = Path()
                    arc.addArc(center: CGPoint(x: 10, y: 10), radius: 7, startAngle: .degrees(t * 360),
                               endAngle: .degrees((t + 0.42) * 360), clockwise: false)
                    context.stroke(arc, with: .foreground, style: StrokeStyle(lineWidth: 1.6, lineCap: .round))
                }
            }
        }
        .frame(width: side, height: side).accessibilityHidden(true)
    }

    /// The row and ink of each dot in the bubble. They hop one pixel up in turn, in six beats; nil is still.
    private static func thinkingDots(_ t: Double?) -> [(row: CGFloat, alpha: Double)] {
        guard let t else { return [(3, 0.85), (3, 0.85), (3, 0.85)] }
        switch Int(t * 6) {
        case 0: return [(2, 1), (3, 0.3), (3, 0.3)]
        case 1: return [(3, 0.55), (2, 1), (3, 0.3)]
        case 2: return [(3, 0.3), (3, 0.55), (2, 1)]
        case 3: return [(3, 0.3), (3, 0.3), (3, 0.55)]
        default: return [(3, 0.32), (3, 0.32), (3, 0.32)]
        }
    }

    /// A speech bubble of 9 by 9 pixels with a hollow tail, its edges on the screen's own pixels.
    private static func drawBubble(in context: GraphicsContext, size: CGSize, dots: [(row: CGFloat, alpha: Double)]) {
        let unit = size.width / 9, scale = context.environment.displayScale
        func snap(_ v: CGFloat) -> CGFloat { (v * unit * scale).rounded() / scale }
        func block(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat = 1, _ h: CGFloat = 1) -> Path {
            Path(CGRect(x: snap(x), y: snap(y), width: snap(x + w) - snap(x), height: snap(y + h) - snap(y)))
        }
        var outline = Path()
        for part in [block(1, 0, 7), block(0, 1, 1, 5), block(8, 1, 1, 5), block(1, 6), block(4, 6, 4),
                     block(1, 7), block(3, 7), block(1, 8, 2)] {
            outline.addPath(part)
        }
        context.fill(outline, with: .color(.primary.opacity(0.85)))
        for (index, dot) in dots.enumerated() {
            context.fill(block(2 + 2 * CGFloat(index), dot.row), with: .color(.primary.opacity(dot.alpha)))
        }
    }
}

/// A mark, with its label, that shows only once the work has taken a moment: a fast read never flashes it.
struct DelayedActivityMark: View {
    let kind: ActivityMark.Kind
    let label: LocalizedStringKey?
    let delay: Duration
    @State private var shown = false

    init(_ kind: ActivityMark.Kind = .waiting, label: LocalizedStringKey? = nil, delay: Duration = .milliseconds(150)) {
        self.kind = kind
        self.label = label
        self.delay = delay
    }

    var body: some View {
        HStack {
            ActivityMark(kind)
            if let label { Text(label) }
        }
        .opacity(shown ? 1 : 0)
        .accessibilityHidden(!shown)
        .task {
            do { try await Task.sleep(for: delay) } catch { return }
            withAnimation(.easeOut(duration: 0.2)) { shown = true }
        }
    }
}
