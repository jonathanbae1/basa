import UIKit

/// Let system controls handle their own feedback. Custom controls call these at
/// the change of state, never while a finger is moving between drop targets.
@MainActor
enum Feedback {
    private static let notification = UINotificationFeedbackGenerator()
    private static let tick = UISelectionFeedbackGenerator()
    private static let pickup = UIImpactFeedbackGenerator(style: .soft)
    private static let landing = UIImpactFeedbackGenerator(style: .light)
    private static let detent = UIImpactFeedbackGenerator(style: .rigid)

    static func success() { notification.notificationOccurred(.success); notification.prepare() }
    static func warning() { notification.notificationOccurred(.warning); notification.prepare() }
    static func error() { notification.notificationOccurred(.error); notification.prepare() }
    static func snap() { landing.impactOccurred(); landing.prepare() }
    static func selection() { tick.selectionChanged(); tick.prepare() }
    static func threshold() {
        detent.impactOccurred(intensity: 0.65)
        detent.prepare()
    }
    static func prepare() {
        tick.prepare()
        landing.prepare()
    }
    static func lift() {
        pickup.impactOccurred()
        pickup.prepare()
        landing.prepare()
    }
    static func drop() { landing.impactOccurred(); landing.prepare() }
}
