import SwiftUI

/// A compact status mark beside a label. Never animates a determinate value.
struct ActivityMark: View {
    enum Kind { case writing, checking, transfer, listening, waiting }
    let kind: Kind
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.scenePhase) private var phase
    @ScaledMetric private var side: CGFloat = 19

    init(_ kind: Kind) { self.kind = kind }

    var body: some View {
        let still = reduced || phase != .active
        TimelineView(.animation(minimumInterval: 1.0 / 30, paused: still)) { clock in
            Canvas { context, bounds in
                context.scaleBy(x: bounds.width / 20, y: bounds.height / 20)
                let t = still ? 0.36 : (clock.date.timeIntervalSinceReferenceDate / 1.6).truncatingRemainder(dividingBy: 1)
                func pulse(_ p: Double) -> CGFloat { (1 - cos(p * 2 * .pi)) / 2 }
                func bar(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, alpha: Double = 1) {
                    context.fill(Path(roundedRect: CGRect(x: x, y: y, width: w, height: h), cornerRadius: min(w, h) / 2),
                                 with: .color(.primary.opacity(alpha)))
                }
                switch kind {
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
}
