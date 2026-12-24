import SwiftUI
import UIKit.UIGestureRecognizerSubclass

/// The pan that moves the drawer. Closed, it takes only touches that land near the leading edge, and only where
/// no navigation stack needs that edge. Open or moving, it takes a drag from anywhere.
struct ShellPan: UIGestureRecognizerRepresentable {
    /// Wide enough to reach around a phone case.
    private static let edge: CGFloat = 44

    let motion: DrawerMotion
    let canOpen: Bool
    let sign: CGFloat
    let began: () -> Void
    let ended: (_ open: Bool) -> Void

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var pan: ShellPan

        init(_ pan: ShellPan) { self.pan = pan }

        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            if pan.motion.presented { return true }
            guard pan.canOpen, let window = touch.window else { return false }
            let x = touch.location(in: window).x
            return (pan.sign > 0 ? x : window.bounds.width - x) <= ShellPan.edge
        }

        // Scrolling waits for the direction of the drag, which is known before a scroll view would start.
        func gestureRecognizer(_ recognizer: UIGestureRecognizer,
                               shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            other is UIPanGestureRecognizer
        }
    }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator(self) }

    func makeUIGestureRecognizer(context: Context) -> DrawerPanRecognizer {
        let recognizer = DrawerPanRecognizer(motion: motion)
        recognizer.maximumNumberOfTouches = 1
        recognizer.delegate = context.coordinator
        recognizer.sign = sign
        return recognizer
    }

    func updateUIGestureRecognizer(_ recognizer: DrawerPanRecognizer, context: Context) {
        context.coordinator.pan = self
        recognizer.sign = sign
    }

    func handleUIGestureRecognizerAction(_ recognizer: DrawerPanRecognizer, context: Context) {
        let travel = sign * recognizer.translation(in: recognizer.view).x
        switch recognizer.state {
        case .began:
            // Count from here, so the distance spent recognizing the drag does not become a jump.
            recognizer.setTranslation(.zero, in: recognizer.view)
            began()
            motion.beginDrag()
        case .changed:
            motion.drag(by: travel)
        case .ended:
            motion.drag(by: travel)
            if let open = motion.endDrag(velocity: sign * recognizer.velocity(in: recognizer.view).x) { ended(open) }
        case .cancelled, .failed:
            motion.cancelDrag()
        default: break
        }
    }
}

/// Decides on the distance covered instead of the first frame's velocity, so a diagonal thumb swipe is given
/// the time to show its direction.
final class DrawerPanRecognizer: UIPanGestureRecognizer {
    private static let hysteresis: CGFloat = 8
    private static let patience: CGFloat = 24
    private static let bias: CGFloat = 1.25

    var sign: CGFloat = 1
    private let motion: DrawerMotion
    private var finger: UITouch?
    private var start = CGPoint.zero
    private var startTime: TimeInterval = 0
    private var decided = false

    init(motion: DrawerMotion) {
        self.motion = motion
        super.init(target: nil, action: nil)
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        super.touchesBegan(touches, with: event)
        guard finger == nil, state == .possible, let touch = touches.first else { return }
        finger = touch
        start = touch.location(in: nil)
        startTime = touch.timestamp
        motion.hold()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        guard state == .possible, !decided else {
            super.touchesMoved(touches, with: event)
            return
        }
        guard let finger, touches.contains(finger) else { return }
        let point = finger.location(in: nil)
        let x = sign * (point.x - start.x), y = abs(point.y - start.y)
        let distance = hypot(x, y)
        guard distance >= Self.hysteresis else { return }
        // On a closed drawer a held touch belongs to text selection or to a lifted row.
        let refused = !motion.presented && (x <= 0 || finger.timestamp - startTime > 0.3)
        if refused || abs(x) <= y || distance > Self.patience && abs(x) <= y * Self.bias {
            state = .failed
            motion.letGo()
        } else if abs(x) > y * Self.bias {
            decided = true
            super.touchesMoved(touches, with: event)
        }
    }

    override func reset() {
        super.reset()
        finger = nil
        decided = false
        motion.letGo()
    }
}
