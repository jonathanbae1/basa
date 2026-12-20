import Observation
import SwiftUI
import UIKit

@MainActor @Observable
final class ShellKeyboard {
    fileprivate(set) var obscuresDock = false
}

/// Mount behind the full shell, outside keyboard avoidance. The layout guide belongs to
/// this window, so sheets and the editor share one measurement without tracking focus.
struct ShellKeyboardProbe: UIViewRepresentable {
    let keyboard: ShellKeyboard

    func makeUIView(context: Context) -> Probe { Probe(keyboard: keyboard) }
    func updateUIView(_ view: Probe, context: Context) {}

    final class Probe: UIView {
        private let keyboard: ShellKeyboard
        private var transitionTarget: Bool?
        private var reconciliation: Task<Void, Never>?

        init(keyboard: ShellKeyboard) {
            self.keyboard = keyboard
            super.init(frame: .zero)
            isUserInteractionEnabled = false
            keyboardLayoutGuide.usesBottomSafeArea = false
            // Keep the guide participating in layout during interactive dismissal.
            let edge = UILayoutGuide()
            addLayoutGuide(edge)
            NSLayoutConstraint.activate([
                edge.topAnchor.constraint(equalTo: keyboardLayoutGuide.topAnchor),
                edge.bottomAnchor.constraint(equalTo: bottomAnchor),
                edge.leadingAnchor.constraint(equalTo: leadingAnchor),
                edge.trailingAnchor.constraint(equalTo: trailingAnchor)
            ])
        }

        required init?(coder: NSCoder) { fatalError("Use init(keyboard:)") }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            let center = NotificationCenter.default
            center.removeObserver(self)
            reconciliation?.cancel()
            reconciliation = nil
            transitionTarget = nil
            guard window != nil else { return }
            for name in [UIResponder.keyboardWillShowNotification, UIResponder.keyboardWillHideNotification,
                         UIResponder.keyboardWillChangeFrameNotification] {
                center.addObserver(self, selector: #selector(willChange(_:)), name: name, object: nil)
            }
            for name in [UIResponder.keyboardDidShowNotification, UIResponder.keyboardDidHideNotification] {
                center.addObserver(self, selector: #selector(didChange(_:)), name: name, object: nil)
            }
            reconcile()
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            guard transitionTarget == nil, reconciliation == nil,
                  keyboard.obscuresDock != coversDock else { return }
            reconcile()
        }

        private var coversDock: Bool {
            keyboardLayoutGuide.layoutFrame.height > safeAreaInsets.bottom
        }

        private func applies(_ notification: Notification) -> Bool {
            guard let screen = window?.windowScene?.screen else { return false }
            if let source = notification.object as? UIScreen, source !== screen { return false }
            return notification.userInfo?[UIResponder.keyboardIsLocalUserInfoKey] as? Bool != false
        }

        @objc private func willChange(_ notification: Notification) {
            guard applies(notification), let screen = window?.windowScene?.screen else { return }
            let info = notification.userInfo
            let showing: Bool
            if notification.name == UIResponder.keyboardWillHideNotification {
                showing = false
            } else if let frame = info?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect {
                showing = bounds.intersection(convert(frame, from: screen.coordinateSpace)).height > safeAreaInsets.bottom
            } else {
                showing = notification.name == UIResponder.keyboardWillShowNotification
            }
            transitionTarget = showing
            if showing { keyboard.obscuresDock = true }
            // A cancelled interactive drag or a disappearing sheet may have no matching
            // didHide. Re-read the guide at UIKit's own deadline, never on willHide.
            let duration = info?[UIResponder.keyboardAnimationDurationUserInfoKey] as? TimeInterval ?? 0
            reconcile(after: duration)
        }

        @objc private func didChange(_ notification: Notification) {
            guard applies(notification),
                  transitionTarget == (notification.name == UIResponder.keyboardDidShowNotification) else { return }
            reconcile()
        }

        private func reconcile(after duration: TimeInterval = 0) {
            reconciliation?.cancel()
            reconciliation = Task { @MainActor [weak self] in
                if duration > 0 {
                    do { try await Task.sleep(for: .seconds(duration)) }
                    catch { return }
                }
                guard !Task.isCancelled, let self, window != nil else { return }
                transitionTarget = nil
                reconciliation = nil
                keyboard.obscuresDock = coversDock
            }
        }
    }
}
