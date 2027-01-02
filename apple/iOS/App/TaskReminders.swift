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
            Text("Get a notification for open tasks with a due date and time, and for the reminders of your own tasks. Basa schedules the next 60 on this iPhone.")
        }
        // Notifications can be turned off in the system's Settings after they were allowed here.
        .task {
            guard enabled else { return }
            denied = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus == .denied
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

/// What the person did with a reminder.
struct ReminderResponse: Sendable {
    let info: [String: String]
    let complete: Bool
}

final class ReminderResponses: NSObject, UNUserNotificationCenterDelegate {
    @MainActor var respond: ((ReminderResponse) async -> Void)?

    // The app is open: the task is due all the same.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        guard response.actionIdentifier != UNNotificationDismissActionIdentifier else { return }
        let answer = ReminderResponse(info: TaskReminders.info(of: response.notification.request),
                                      complete: response.actionIdentifier == TaskReminders.completeAction)
        await respond?(answer)
    }
}

@MainActor
final class TaskReminders {
    static let key = "taskReminders"
    nonisolated static let completeAction = "task.complete"
    private static let category = "task"
    private static let prefix = "task."
    private static let personalPrefix = "task.todo."
    private var update: Task<Void, Never>?
    private var enabled: Bool { UserDefaults.standard.bool(forKey: Self.key) }

    nonisolated static func info(of request: UNNotificationRequest) -> [String: String] {
        request.content.userInfo.reduce(into: [String: String]()) { result, item in
            if let key = item.key as? String, let value = item.value as? String { result[key] = value }
        }
    }

    static func registerActions() {
        let complete = UNNotificationAction(identifier: completeAction, title: String(localized: "Complete"))
        UNUserNotificationCenter.current().setNotificationCategories([
            UNNotificationCategory(identifier: category, actions: [complete], intentIdentifiers: []),
        ])
    }

    /// Soon: a run of changes makes one update.
    func schedule(in workspace: Workspace, force: Bool = false) {
        guard enabled || force else { return }
        start(in: workspace, delay: !force)
    }

    /// Now, and returns when the system has the reminders: background work must not end before that.
    func settle(in workspace: Workspace) async {
        guard enabled else { return }
        start(in: workspace, delay: false)
        // A change that arrives meanwhile starts a newer update, which then is the one to wait for.
        while let current = update {
            await current.value
            if current == update { return }
        }
    }

    private func start(in workspace: Workspace, delay: Bool) {
        let previous = update
        previous?.cancel()
        update = Task { [weak workspace] in
            // Two updates at once could undo each other's requests.
            await previous?.value
            do {
                if delay { try await Task.sleep(for: .milliseconds(500)) }
                guard let workspace else { return }
                try await apply(in: workspace)
            } catch is CancellationError {
                // A more recent index change superseded this schedule.
            } catch { workspace?.report(error) }
        }
    }

    private func apply(in workspace: Workspace) async throws {
        let center = UNUserNotificationCenter.current()
        let pending = await center.pendingNotificationRequests().filter { $0.identifier.hasPrefix(Self.prefix) }
        let delivered = await center.deliveredNotifications().map(\.request).filter { $0.identifier.hasPrefix(Self.prefix) }
        let enabled = enabled
        let tasks = enabled ? try await workspace.perform { $0.reminders() } : []
        // Personal tasks that could not be read are not gone: their reminders stay as they are.
        let unread = enabled && !workspace.personalReady
        let entries = Self.entries(for: tasks, personal: enabled && !unread ? workspace.personal.tasks : [])
        let requests = Self.requests(for: entries, now: .now)
        try Task.checkCancellation()
        func kept(_ request: UNNotificationRequest) -> Bool { unread && request.identifier.hasPrefix(Self.personalPrefix) }

        let desired = Set(requests.map(\.identifier))
        center.removePendingNotificationRequests(
            withIdentifiers: pending.filter { !desired.contains($0.identifier) && !kept($0) }.map(\.identifier))
        // A shown reminder whose task was completed or moved would act on the wrong occurrence.
        let current = Set(entries.map { Self.subject($0.info) })
        center.removeDeliveredNotifications(
            withIdentifiers: delivered.filter { !current.contains(Self.subject(Self.info(of: $0))) && !kept($0) }.map(\.identifier))
        let existing = Dictionary(uniqueKeysWithValues: pending.map { ($0.identifier, $0) })
        for request in requests {
            try Task.checkCancellation()
            let old = existing[request.identifier]
            if old?.content != request.content || old?.trigger != request.trigger {
                try await center.add(request)
            }
        }
    }

    /// Opens what a tapped reminder names, or completes it.
    func respond(to response: ReminderResponse, in workspace: Workspace) async {
        let info = response.info
        if let id = info["todo"] {
            await workspace.reloadShared()
            if response.complete {
                await complete(id, info: info, in: workspace)
                await settle(in: workspace)
            } else {
                workspace.arrive {
                    workspace.revealPersonal = id
                    workspace.go(.tasks)
                }
            }
            return
        }
        guard let page = info["page"], let index = info["index"].flatMap(Int.init) else { return }
        guard response.complete else {
            workspace.arrive {
                workspace.revealTask = (pageID: page, index: index)
                workspace.open(page)
            }
            return
        }
        do {
            try await workspace.flushEditor?()
            try await workspace.perform { try Self.complete(info, page: page, index: index, in: $0) }
            workspace.refresh()
        } catch { workspace.report(error) }
        await settle(in: workspace)
    }

    /// A repeating task stays open when it is completed. Only the occurrence the reminder was for may be ticked.
    private func complete(_ id: String, info: [String: String], in workspace: Workspace) async {
        if let failure = workspace.personalFailure {
            workspace.errorMessage = failure
            return
        }
        guard let task = workspace.personal.tasks.first(where: { $0.id == id }), !task.done,
              Self.info(of: task) == info else { return }
        await workspace.savePersonal(task, as: personalToggled(task: task))
    }

    nonisolated private static func complete(_ info: [String: String], page: String, index: Int, in vault: VaultHandle) throws {
        let revision = try vault.readPage(pageId: page).revision
        // `reminders()` has the open tasks of pages hidden from Tasks too, as the reminders themselves do.
        let same = vault.reminders().filter { subject(Self.info(of: $0)) == subject(info) }
        // Another to-do added above it moves the task: then the one with its words, day and time is it.
        guard let task = same.first(where: { $0.index == UInt32(index) }) ?? (same.count == 1 ? same.first : nil) else {
            let done = vault.tasks().contains { $0.checked && subject(Self.info(of: $0)) == subject(info) }
            if done { return }
            throw VaultError.WriteRefused(message: String(localized: "This task is already done or has changed since its reminder. Open its page to check."))
        }
        try vault.apply([VaultHandle.command("task.setChecked", ["pageId": page, "index": task.index, "checked": true])],
                        bases: [page: revision])
    }

    // MARK: - What a reminder names

    struct Entry {
        let date: Date
        let id: String
        let title: String
        let body: String
        let info: [String: String]
    }

    nonisolated private static func info(of task: FfiTask) -> [String: String] {
        ["page": task.pageId, "index": String(task.index), "text": task.text, "due": task.due ?? "", "time": task.remindAt ?? ""]
    }

    nonisolated static func info(of task: FfiTodo) -> [String: String] {
        ["todo": task.id, "due": task.due ?? "", "reminder": task.reminder.map { String($0) } ?? ""]
    }

    /// Without the position, which changes when another to-do is added above.
    nonisolated private static func subject(_ info: [String: String]) -> [String: String] { info.filter { $0.key != "index" } }

    /// Every reminder of an open task, the past ones too.
    static func entries(for tasks: [FfiTask], personal: [FfiTodo] = []) -> [Entry] {
        let calendar = Calendar(identifier: .gregorian)
        return tasks.compactMap { task -> Entry? in
            guard let due = task.due, let time = task.remindAt else { return nil }
            let day = due.split(separator: "-").compactMap { Int($0) }
            let clock = time.split(separator: ":").compactMap { Int($0) }
            guard day.count == 3, clock.count == 2,
                  let date = calendar.date(from: DateComponents(year: day[0], month: day[1], day: day[2], hour: clock[0], minute: clock[1]))
            else { return nil }
            return Entry(date: date, id: "\(task.pageId).\(task.index)", title: task.pageTitle, body: task.text, info: info(of: task))
        } + personal.compactMap { task -> Entry? in
            guard !task.done, let stamp = task.reminder else { return nil }
            let due = task.due.map { TaskDate.label(day: $0, time: task.time) }
            return Entry(date: Date(timeIntervalSince1970: Double(stamp) / 1_000), id: "todo.\(task.id)", title: task.title,
                         body: [due, task.list.isEmpty ? nil : task.list].compactMap(\.self).joined(separator: " · "), info: info(of: task))
        }
    }

    static func requests(for entries: [Entry], now: Date) -> [UNNotificationRequest] {
        let calendar = Calendar(identifier: .gregorian)
        return entries.filter { $0.date > now }.sorted { $0.date < $1.date }.prefix(60).map { item in
            let content = UNMutableNotificationContent()
            content.title = item.title
            content.body = item.body
            content.sound = .default
            content.categoryIdentifier = category
            content.userInfo = item.info
            let parts = calendar.dateComponents([.year, .month, .day, .hour, .minute], from: item.date)
            return UNNotificationRequest(
                identifier: "\(prefix)\(item.id)", content: content,
                trigger: UNCalendarNotificationTrigger(dateMatching: parts, repeats: false)
            )
        }
    }
}
