import CryptoKit
import Foundation
import Observation
import os
import UserNotifications

// New in Basa: reminders that fire as macOS notifications. The editor keeps a reminder as a record
// `{id, pageId, date, at}` in its `reminders` preference (`editor/src/host/reminders.ts`), per vault and per device, in
// UserDefaults (`VaultPreferences`). This file makes the system hold one `UNNotificationRequest` for each future reminder of a
// live page, so it fires with Basa closed:
//  - `ReminderReconciler.plan` is the pure part: reminders, the live pages, what the system holds and whether scheduling is
//    allowed in, the requests to add and the identifiers to remove out;
//  - `ReminderScheduler.reconcile` reads the three, asks for the permission when there is a reminder to schedule, and applies
//    the plan. It runs at launch, at vault open, after every change of the `reminders` preference and after every change of the
//    vault (a trashed page loses its requests, a restored one gets them back);
//  - a click on a notification opens the vault and the page (`ReminderNotificationDelegate`).
// Reminders on a database date property are not scheduled.

/// One record of the `reminders` preference. `at` is the instant, in milliseconds in the preference.
struct Reminder: Equatable, Sendable {
    var id: String
    var pageID: String
    var date: String
    var at: Date

    init(id: String, pageID: String, date: String, at: Date) {
        self.id = id
        self.pageID = pageID
        self.date = date
        self.at = at
    }

    init?(json: Any) {
        guard let record = json as? [String: Any], let id = record["id"] as? String, !id.isEmpty,
              let pageID = record["pageId"] as? String, !pageID.isEmpty, let date = record["date"] as? String,
              let at = (record["at"] as? NSNumber)?.doubleValue, at.isFinite else { return nil }
        self.init(id: id, pageID: pageID, date: date, at: Date(timeIntervalSince1970: at / 1000))
    }

    /// The reminders of a preferences object (`VaultPreferences.values`); a record that is not one is skipped.
    static func list(in preferences: [String: Any]) -> [Reminder] {
        (preferences["reminders"] as? [Any] ?? []).compactMap(Reminder.init(json:))
    }
}

/// What the system will be asked to deliver, for one reminder.
struct ReminderRequest: Equatable, Sendable {
    var identifier: String
    var vaultPath: String
    var pageID: String
    var title: String
    var body: String
    var fire: Date
}

/// A request the system holds, as far as the plan needs to know it.
struct PendingReminder: Equatable, Sendable {
    var identifier: String
    var fire: Date?
    var title: String
    var body: String
}

struct ReminderPlan: Equatable, Sendable {
    var add: [ReminderRequest] = []
    var remove: [String] = []
}

enum ReminderReconciler {
    static let identifierPrefix = "basa.reminder."

    /// The part of an identifier that names the vault: the first 12 hex digits of the SHA-256 of its standardized path. A hash,
    /// not the path, so that the identifiers of one vault are never the prefix of another's (`/a/b` and `/a/b.c`).
    static func vaultKey(path: String) -> String {
        SHA256.hash(data: Data(path.utf8)).prefix(6).map { String(format: "%02x", $0) }.joined()
    }

    static func prefix(vaultKey: String) -> String { identifierPrefix + vaultKey + "." }

    static func identifier(vaultKey: String, reminderID: String) -> String { prefix(vaultKey: vaultKey) + reminderID }

    /// The requests to add and the identifiers to remove so that the system holds exactly one request for each reminder of
    /// this vault that is in the future and on a live page. A request that exists with another time or text is added again
    /// (the same identifier replaces it). With `canSchedule` false (notifications are off) nothing is added and every request
    /// of the vault is removed. `pending` holds only this vault's requests.
    static func plan(
        vaultKey: String,
        vaultPath: String,
        reminders: [Reminder],
        livePages: [String: String],
        pending: [PendingReminder],
        now: Date,
        canSchedule: Bool
    ) -> ReminderPlan {
        var wanted: [String: ReminderRequest] = [:]
        if canSchedule {
            for reminder in reminders where reminder.at > now {
                guard let title = livePages[reminder.pageID] else { continue }
                let identifier = identifier(vaultKey: vaultKey, reminderID: reminder.id)
                wanted[identifier] = ReminderRequest(
                    identifier: identifier, vaultPath: vaultPath, pageID: reminder.pageID,
                    title: title.isEmpty ? String(localized: "Untitled") : title, body: String(localized: "Reminder for \(reminder.date)"), fire: reminder.at
                )
            }
        }
        let held = Dictionary(pending.map { ($0.identifier, $0) }, uniquingKeysWith: { first, _ in first })
        let remove = pending.map(\.identifier).filter { wanted[$0] == nil }
        let add = wanted.values.filter { request in
            guard let have = held[request.identifier] else { return true }
            return have.fire.map { Int($0.timeIntervalSince1970) } != Int(request.fire.timeIntervalSince1970)
                || have.title != request.title || have.body != request.body
        }
        return ReminderPlan(
            add: add.sorted { ($0.fire, $0.identifier) < ($1.fire, $1.identifier) },
            remove: Array(Set(remove)).sorted()
        )
    }
}

enum ReminderAuthorization: Equatable, Sendable {
    case notDetermined, denied, allowed
}

/// The part of the system's notification center the scheduler uses, so that tests do not touch the real one.
protocol NotificationCentering: Sendable {
    func authorization() async -> ReminderAuthorization
    /// Asks the user; the answer is the status afterwards.
    func requestAuthorization() async -> ReminderAuthorization
    /// The requests of the vault `vaultKey` that the system holds.
    func pendingReminders(vaultKey: String) async -> [PendingReminder]
    func add(_ request: ReminderRequest) async throws
    func remove(identifiers: [String])
}

struct SystemNotificationCenter: NotificationCentering {
    private var center: UNUserNotificationCenter { .current() }

    func authorization() async -> ReminderAuthorization {
        Self.map(await center.notificationSettings().authorizationStatus)
    }

    func requestAuthorization() async -> ReminderAuthorization {
        _ = try? await center.requestAuthorization(options: [.alert, .sound])
        return await authorization()
    }

    func pendingReminders(vaultKey: String) async -> [PendingReminder] {
        let prefix = ReminderReconciler.prefix(vaultKey: vaultKey)
        return await center.pendingNotificationRequests().filter { $0.identifier.hasPrefix(prefix) }.map { request in
            PendingReminder(
                identifier: request.identifier,
                fire: (request.trigger as? UNCalendarNotificationTrigger)?.nextTriggerDate(),
                title: request.content.title, body: request.content.body
            )
        }
    }

    func add(_ request: ReminderRequest) async throws {
        let content = UNMutableNotificationContent()
        content.title = request.title
        content.body = request.body
        content.sound = .default
        content.userInfo = ["vault": request.vaultPath, "pageId": request.pageID]
        // the instant, not a wall-clock time that would move with the time zone
        var parts = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute, .second], from: request.fire)
        parts.timeZone = TimeZone.current
        try await center.add(UNNotificationRequest(
            identifier: request.identifier, content: content,
            trigger: UNCalendarNotificationTrigger(dateMatching: parts, repeats: false)
        ))
    }

    func remove(identifiers: [String]) {
        center.removePendingNotificationRequests(withIdentifiers: identifiers)
    }

    static func map(_ status: UNAuthorizationStatus) -> ReminderAuthorization {
        switch status {
        case .notDetermined: .notDetermined
        case .denied: .denied
        default: .allowed
        }
    }
}

@MainActor @Observable
final class ReminderScheduler {
    /// The scheduler of the app, over the system's notification center.
    static let shared = ReminderScheduler(center: SystemNotificationCenter())

    @ObservationIgnored private let center: any NotificationCentering
    @ObservationIgnored private let log = Logger(subsystem: "dev.basa", category: "reminders")
    @ObservationIgnored private var running = false
    @ObservationIgnored private var again = false
    /// The system's answer on the last run; `notDetermined` until a reminder needs it.
    private(set) var authorization: ReminderAuthorization = .notDetermined
    /// Set while the open vault has a reminder to schedule and notifications are off for Basa: the user sees why none fires.
    private(set) var notice: String?

    static let deniedNotice = String(localized: "Notifications are off for Basa, so reminders will not appear. Turn them on in System Settings > Notifications.")

    init(center: any NotificationCentering) { self.center = center }

    /// Brings the system's requests for the vault at `root` in line with its `reminders` preference and its live pages, which
    /// `pages` lists. Calls that arrive while one runs are folded into one more run after it.
    func reconcile(root: URL?, pages: @escaping () async throws -> [PageNode], now: @escaping () -> Date = Date.init) async {
        if running {
            again = true
            return
        }
        running = true
        defer { running = false }
        repeat {
            again = false
            await reconcileOnce(root: root, pages: pages, now: now())
        } while again
    }

    func reconcile(store: any VaultStore) async {
        await reconcile(root: store.vaultRoot, pages: { try await store.pageTree() })
    }

    private func reconcileOnce(root: URL?, pages: () async throws -> [PageNode], now: Date) async {
        guard let root = root?.standardizedFileURL.resolvingSymlinksInPath(),
              let preferences = VaultPreferences(root: root) else { return }
        let reminders: [Reminder]
        do {
            reminders = Reminder.list(in: preferences.values(stored: try preferences.stored()))
        } catch {
            log.error("Cannot read the reminders: \(error.localizedDescription, privacy: .public)")
            return
        }
        let key = ReminderReconciler.vaultKey(path: root.path)
        let pending = await center.pendingReminders(vaultKey: key)
        let toSchedule = reminders.contains { $0.at > now }
        if !toSchedule && pending.isEmpty {
            notice = nil
            return
        }
        var status = await center.authorization()
        // asked when the first reminder is set, and not before
        if toSchedule && status == .notDetermined { status = await center.requestAuthorization() }
        let changed = authorization != status
        authorization = status
        if changed { EditorPreferences.refreshAll() }
        notice = toSchedule && status == .denied ? Self.deniedNotice : nil
        let live: [String: String]
        do {
            live = Dictionary(try await pages().map { ($0.id, $0.title) }, uniquingKeysWith: { first, _ in first })
        } catch {
            // a tree that could not be read says nothing about which pages are gone: no request is removed for it
            log.error("Cannot read the pages to schedule reminders: \(error.localizedDescription, privacy: .public)")
            return
        }
        let plan = ReminderReconciler.plan(
            vaultKey: key, vaultPath: root.path, reminders: reminders, livePages: live, pending: pending, now: now,
            canSchedule: status == .allowed
        )
        if !plan.remove.isEmpty { center.remove(identifiers: plan.remove) }
        for request in plan.add {
            do {
                try await center.add(request)
            } catch {
                log.error("Cannot schedule reminder \(request.identifier, privacy: .public): \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Reads the system's answer again, for the Settings window.
    func refreshAuthorization() async {
        let status = await center.authorization()
        let changed = authorization != status
        authorization = status
        if changed { EditorPreferences.refreshAll() }
    }

    /// The editor wrote its `reminders` preference.
    func preferencesChanged(store: any VaultStore) {
        Task { await reconcile(store: store) }
    }
}

/// The click on a delivered notification: the vault and the page it names open through `onOpen`.
final class ReminderNotificationDelegate: NSObject, UNUserNotificationCenterDelegate {
    @MainActor static var onOpen: ((_ vaultPath: String, _ pageID: String) async -> Void)?

    /// Installs the delegate; it must be set before the app finishes launching to receive the click that launched it.
    static let shared = ReminderNotificationDelegate()

    static func install() {
        UNUserNotificationCenter.current().delegate = shared
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .sound])
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let info = response.notification.request.content.userInfo
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier,
              let vault = info["vault"] as? String, let page = info["pageId"] as? String else {
            completionHandler()
            return
        }
        Task { @MainActor in
            await Self.onOpen?(vault, page)
            completionHandler()
        }
    }
}
