import UIKit

/// Let system controls handle their own feedback. Custom controls call these at
/// the change of state, never while a finger is moving between drop targets.
@MainActor
enum Feedback {
    private static let notification = UINotificationFeedbackGenerator()
    private static let tick = UISelectionFeedbackGenerator()
    private static let pickup = UIImpactFeedbackGenerator(style: .soft)
    private static let landing = UIImpactFeedbackGenerator(style: .light)

    static func success() { notification.notificationOccurred(.success) }
    static func warning() { notification.notificationOccurred(.warning) }
    static func error() { notification.notificationOccurred(.error) }
    static func snap() { landing.impactOccurred() }
    static func selection() { tick.selectionChanged() }
    static func lift() {
        pickup.impactOccurred()
        landing.prepare()
    }
    static func drop() { landing.impactOccurred() }
}
