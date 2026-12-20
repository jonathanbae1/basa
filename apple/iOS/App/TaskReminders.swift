import SwiftUI
import UserNotifications

struct TaskReminderSettings: View {
    @Environment(Workspace.self) private var workspace
    @AppStorage(TaskReminders.key) private var enabled = false
    @State private var requesting = false
    @State private var denied = false

    var body: some View {
        Section {
            Toggle("Task reminders", isOn: Binding(get: { enabled }, set: setEnabled))
                .disabled(requesting)
            if denied {
                Link("Allow notifications in Settings", destination: URL(string: UIApplication.openNotificationSettingsURLString)!)
            }
        } footer: {
            Text("Get a notification for open tasks with a due date and time. Basa schedules the next 60 reminders on this iPhone.")
        }
    }

    private func setEnabled(_ value: Bool) {
        requesting = true
        Task {
            defer { requesting = false }
            do {
                if value {
                    enabled = try await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
                } else {
                    enabled = false
                }
                denied = value && !enabled
                workspace.reminders.schedule(in: workspace, force: true)
            } catch { workspace.report(error) }
        }
    }
}

@MainActor
final class TaskReminders {
    static let key = "taskReminders"
    private static let prefix = "task."
    private var update: Task<Void, Never>?

    func schedule(in workspace: Workspace, force: Bool = false) {
        let enabled = UserDefaults.standard.bool(forKey: Self.key)
        guard enabled || force else { return }
        update?.cancel()
        update = Task { [weak workspace] in
            do {
                if !force { try await Task.sleep(for: .milliseconds(500)) }
                guard let workspace else { return }
                let center = UNUserNotificationCenter.current()
                let pending = await center.pendingNotificationRequests().filter { $0.identifier.hasPrefix(Self.prefix) }
                let tasks = enabled ? try await workspace.perform { $0.reminders() } : []
                let requests = Self.requests(for: tasks, now: .now)
                try Task.checkCancellation()
                let desired = Set(requests.map(\.identifier))
                center.removePendingNotificationRequests(withIdentifiers: pending.map(\.identifier).filter { !desired.contains($0) })
                let existing = Dictionary(uniqueKeysWithValues: pending.map { ($0.identifier, $0) })
                for request in requests {
                    try Task.checkCancellation()
                    let old = existing[request.identifier]
                    if old?.content != request.content || old?.trigger != request.trigger {
                        try await center.add(request)
                    }
                }
            } catch is CancellationError {
                // A more recent index change superseded this schedule.
            } catch { workspace?.report(error) }
        }
    }

    static func requests(for tasks: [FfiTask], now: Date) -> [UNNotificationRequest] {
        let calendar = Calendar(identifier: .gregorian)
        let timed = tasks.compactMap { task -> (Date, FfiTask)? in
            guard let due = task.due, let time = task.remindAt else { return nil }
            let day = due.split(separator: "-").compactMap { Int($0) }
            let clock = time.split(separator: ":").compactMap { Int($0) }
            guard day.count == 3, clock.count == 2,
                  let date = calendar.date(from: DateComponents(year: day[0], month: day[1], day: day[2], hour: clock[0], minute: clock[1])),
                  date > now else { return nil }
            return (date, task)
        }
        return timed.sorted { $0.0 < $1.0 }.prefix(60).map { date, task in
            let content = UNMutableNotificationContent()
            content.title = task.pageTitle
            content.body = task.text
            content.sound = .default
            let parts = calendar.dateComponents([.year, .month, .day, .hour, .minute], from: date)
            return UNNotificationRequest(
                identifier: "\(prefix)\(task.pageId).\(task.index)", content: content,
                trigger: UNCalendarNotificationTrigger(dateMatching: parts, repeats: false)
            )
        }
    }
}
