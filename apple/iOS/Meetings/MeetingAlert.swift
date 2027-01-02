import UserNotifications

/// Tells the person, with the phone locked on the table, that the meeting is no longer being recorded.
/// Never asks for permission: without it, the recording screen says to check there instead.
@MainActor
final class MeetingAlert {
    private static let id = "meeting.recording"
    /// One change at a time, so a late "paused" can't outlive the "resumed" that followed it.
    private var last: Task<Void, Never>?

    static func allowed() async -> Bool {
        switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
        case .authorized, .provisional, .ephemeral: true
        default: false
        }
    }

    /// Waits a few seconds: most interruptions, such as an alarm, end by themselves. iOS delivers it even if
    /// the app is suspended meanwhile.
    func paused() {
        send(String(localized: "Meeting recording paused"), String(localized: "Open Basa to continue recording."),
             after: UNTimeIntervalNotificationTrigger(timeInterval: 5, repeats: false))
    }

    func stopped() {
        send(String(localized: "Meeting recording stopped"), String(localized: "What was recorded is kept. Open Basa to see why."),
             after: nil)
    }

    func clear() {
        enqueue {
            let center = UNUserNotificationCenter.current()
            center.removePendingNotificationRequests(withIdentifiers: [Self.id])
            center.removeDeliveredNotifications(withIdentifiers: [Self.id])
        }
    }

    private func send(_ title: String, _ body: String, after trigger: UNNotificationTrigger?) {
        enqueue {
            guard await Self.allowed() else { return }
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            content.sound = .default
            // The recording screen shows the same thing, so a refusal here has nothing more to report.
            try? await UNUserNotificationCenter.current().add(
                UNNotificationRequest(identifier: Self.id, content: content, trigger: trigger))
        }
    }

    private func enqueue(_ work: @escaping @MainActor () async -> Void) {
        last = Task { [last] in
            await last?.value
            await work()
        }
    }
}
