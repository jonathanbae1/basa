import SwiftUI

/// Claim only a deliberate horizontal swipe, cancelling the row under the finger.
/// A held touch in the editor belongs to text selection or the block handle.
struct ShellPan: UIGestureRecognizerRepresentable {
    enum Action { case open, close, back, forward }

    let drawerOpen: Bool
    let sign: CGFloat
    let width: CGFloat
    let route: Route
    let canGoBack: Bool
    let canGoForward: Bool
    let navigating: Bool
    let update: (Action, CGFloat, CGFloat, UIGestureRecognizer.State) -> Void

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var pan: ShellPan
        let converter: CoordinateSpaceConverter
        var action: Action?
        private var began: TimeInterval = 0

        init(_ pan: ShellPan, _ converter: CoordinateSpaceConverter) {
            self.pan = pan
            self.converter = converter
        }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            began = touch.timestamp
            return !pan.navigating
        }

        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard !pan.navigating, let velocity = converter.localVelocity,
                  abs(velocity.x) > abs(velocity.y) * 1.45,
                  let delta = converter.localTranslation else { return false }
            let leadingSwipe = velocity.x * pan.sign > 0
            if pan.drawerOpen {
                action = .close
                return !leadingSwipe
            }
            // Fail before WebKit's 500 ms pickup, even if the subsequent drag is fast.
            if case .page = pan.route, ProcessInfo.processInfo.systemUptime - began > 0.3 { return false }
            let x = converter.localLocation.x - delta.x
            let leading = pan.sign > 0 ? x : pan.width - x
            if leadingSwipe, leading <= 24 {
                action = pan.route.isDetail && pan.canGoBack ? .back : .open
            } else if !leadingSwipe, pan.width - leading <= 24, pan.canGoForward {
                action = .forward
            } else {
                return false
            }
            return true
        }
    }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator(self, converter) }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let recognizer = UIPanGestureRecognizer()
        recognizer.maximumNumberOfTouches = 1
        recognizer.delegate = context.coordinator
        return recognizer
    }

    func updateUIGestureRecognizer(_ recognizer: UIPanGestureRecognizer, context: Context) {
        context.coordinator.pan = self
    }

    func handleUIGestureRecognizerAction(_ recognizer: UIPanGestureRecognizer, context: Context) {
        guard let action = context.coordinator.action else { return }
        update(action, sign * recognizer.translation(in: recognizer.view).x,
               sign * recognizer.velocity(in: recognizer.view).x, recognizer.state)
    }
}
