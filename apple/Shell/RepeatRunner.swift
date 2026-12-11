import Foundation
import os

// New in Basa: the shell side of repeating templates. The core decides what is due and makes the
// pages (`templates.runDue`, crates/core/src/template_commands.rs); this file sends the command with the local day, at vault
// open, on wake and at local midnight while the app runs, and only on the device that is the scheduler of the vault.
//
// The scheduler is the frontmatter key `repeatScheduler: <device id>` on the vault's Templates page (`kind: templates`). It is a
// page of the vault, so it syncs; each device has a stable id in UserDefaults. The key is written only on a person's action:
// when a template's repeat is first set in the editor's RepeatBar (when the key is absent), and when "Make repeating pages on
// this device" is turned on in Settings, which takes over. Opening a vault writes nothing. In hub mode the hub is the
// scheduler. Two devices that make pages offline at once can make two pages for one period.

/// What one `templates.runDue` did, read from the `repeat` member of the command result (`crates/ffi/src/repeat.rs`).
struct RepeatReport: Equatable, Sendable {
    struct Page: Equatable, Sendable {
        var templateID: String
        var pageID: String
        var period: String
        var title: String
    }

    struct Skipped: Equatable, Sendable {
        var templateID: String
        var reason: String
    }

    struct Failed: Equatable, Sendable {
        var templateID: String
        var error: String
    }

    struct Orphan: Equatable, Sendable {
        var templateID: String
        var id: String
        var path: String
        var title: String
    }

    var made: [Page] = []
    var recorded: [Page] = []
    var skipped: [Skipped] = []
    var failed: [Failed] = []
    var orphans: [Orphan] = []
    /// The refusal of the whole command (`ok` false with no step to blame).
    var error: String?

    /// Reads a `commandResult` JSON. `nil` when it is not one.
    static func parse(_ json: String) -> RepeatReport? {
        guard let data = json.data(using: .utf8), let result = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let ok = result["ok"] as? Bool else { return nil }
        var report = RepeatReport()
        let repeated = result["repeat"] as? [String: Any] ?? [:]
        func list(_ key: String) -> [[String: Any]] { repeated[key] as? [[String: Any]] ?? [] }
        func text(_ item: [String: Any], _ key: String) -> String { item[key] as? String ?? "" }
        let page = { (item: [String: Any]) in
            Page(templateID: text(item, "templateId"), pageID: text(item, "pageId"), period: text(item, "period"), title: text(item, "title"))
        }
        report.made = list("made").map(page)
        report.recorded = list("recorded").map(page)
        report.skipped = list("skipped").map { Skipped(templateID: text($0, "templateId"), reason: text($0, "reason")) }
        report.failed = list("failed").map { Failed(templateID: text($0, "templateId"), error: text($0, "error")) }
        report.orphans = list("repeatOrphans").map {
            Orphan(templateID: text($0, "templateId"), id: text($0, "id"), path: text($0, "path"), title: text($0, "title"))
        }
        if !ok && report.failed.isEmpty { report.error = result["error"] as? String ?? String(localized: "The repeating pages could not be made.") }
        return report
    }

    /// The sentence the user reads, or `nil` when the run had nothing to say.
    var message: String? {
        var lines: [String] = []
        if made.count == 1, let one = made.first {
            lines.append(String(localized: "Made “\(one.title)” from its repeating template."))
        } else if made.count > 1 {
            lines.append(String(localized: "Made \(made.count) pages from repeating templates."))
        }
        for item in failed { lines.append(String(localized: "A repeating template could not make its page: \(item.error)")) }
        for item in skipped { lines.append(String(localized: "A repeating template was skipped: \(Self.reasonText(item.reason)).")) }
        if !orphans.isEmpty {
            let paths = orphans.map(\.path).joined(separator: ", ")
            lines.append(orphans.count == 1
                ? String(localized: "An interrupted repeating page left a folder with no page: \(paths).")
                : String(localized: "An interrupted repeating page left \(orphans.count) folders with no page: \(paths)."))
        }
        if let error { lines.append(error) }
        return lines.isEmpty ? nil : lines.joined(separator: " ")
    }

    private static func reasonText(_ reason: String) -> String {
        switch reason {
        case "repeat_into_missing": String(localized: "the page it repeats into is not in the vault")
        case "template_for_missing": String(localized: "its database is not in the vault")
        case "no_file": String(localized: "it has no page file")
        case "in_trash": String(localized: "it is in the Trash")
        default: reason
        }
    }
}

/// Which device makes the repeating pages of a vault: the `repeatScheduler` key of its Templates page.
enum RepeatSettings {
    static let deviceKey = "basa.deviceID"
    static let schedulerKey = "repeatScheduler"

    /// This device's id: made at the first call and kept in UserDefaults.
    static func deviceID(defaults: UserDefaults = .standard) -> String {
        if let id = defaults.string(forKey: deviceKey) { return id }
        let id = UUID().uuidString
        defaults.set(id, forKey: deviceKey)
        return id
    }

    /// The Templates page of a mirror (`VaultStore.mirrorJSON()`): its id and its frontmatter keys. `nil` when the vault has none.
    static func templatesPage(inMirror json: String) -> (id: String, extra: [String: Any])? {
        guard let entries = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [[String: Any]],
              let page = entries.first(where: { $0["kind"] as? String == "templates" && ($0["parent"] == nil || $0["parent"] is NSNull) }),
              let id = page["id"] as? String else { return nil }
        return (id, page["extra"] as? [String: Any] ?? [:])
    }

    /// The device id the vault names as its scheduler; `nil` when none does. Reads only.
    static func scheduler(mirror: () async throws -> String) async -> String? {
        guard let json = try? await mirror(), let page = templatesPage(inMirror: json) else { return nil }
        return page.extra[schedulerKey] as? String
    }

    /// Whether this device makes the pages: the key equals its id. Reads only.
    static func isScheduler(mirror: () async throws -> String, defaults: UserDefaults = .standard) async -> Bool {
        await scheduler(mirror: mirror) == deviceID(defaults: defaults)
    }

    /// Turns this device on as the scheduler (it takes over from another) or off (only when it is the scheduler): one coordinated
    /// `page.setFields` on the Templates page. `false` when the vault has no Templates page or the write was refused.
    @discardableResult
    static func setScheduler(
        _ on: Bool, mirror: () async throws -> String, execute: (String) async -> String,
        defaults: UserDefaults = .standard, now: Date = Date()
    ) async -> Bool {
        guard let json = try? await mirror(), let page = templatesPage(inMirror: json) else { return false }
        var extra = page.extra
        let device = deviceID(defaults: defaults)
        if on {
            extra[schedulerKey] = device
        } else if extra[schedulerKey] as? String == device {
            extra[schedulerKey] = nil
        } else {
            return true
        }
        let command: [String: Any] = ["type": "page.setFields", "id": page.id, "extra": extra, "now": (now.timeIntervalSince1970 * 1000).rounded()]
        let request: [String: Any] = ["type": "execute", "commandId": UUID().uuidString, "commands": [command], "bases": [String: Any]()]
        guard let data = try? JSONSerialization.data(withJSONObject: request) else { return false }
        let result = await execute(String(decoding: data, as: UTF8.self))
        return (try? JSONSerialization.jsonObject(with: Data(result.utf8)) as? [String: Any])?["ok"] as? Bool == true
    }
}

/// Sends `templates.runDue` for one open vault when it opens, when the Mac wakes and when the local day changes.
@MainActor
final class RepeatRunner {
    private let log = Logger(subsystem: "dev.basa", category: "repeat")
    private let execute: (String) async -> String
    private let isOn: () async -> Bool
    private let onReport: (RepeatReport) -> Void
    private var observers: [(center: NotificationCenter, token: NSObjectProtocol)] = []
    private var running = false
    private var again = false

    /// `execute` runs a command batch (`VaultStore.execute`); `isOn` says whether this device is the scheduler, asked at every
    /// run so that a change of the key takes effect at once; `onReport` hears a run that has something to say.
    init(execute: @escaping (String) async -> String, isOn: @escaping () async -> Bool, onReport: @escaping (RepeatReport) -> Void) {
        self.execute = execute
        self.isOn = isOn
        self.onReport = onReport
    }

    /// Runs once now (the vault just opened) and again on every wake and every change of the local day.
    func start() {
        guard observers.isEmpty else { return }
        let center = NotificationCenter.default
        for (source, name) in [(AppLifecycle.wakeCenter, AppLifecycle.didWake), (center, Notification.Name.NSCalendarDayChanged)] {
            observers.append((source, source.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in await self?.run() }
            }))
        }
        Task { await run() }
    }

    func stop() {
        for observer in observers { observer.center.removeObserver(observer.token) }
        observers = []
    }

    /// The `execute` request of a run on the local day of `now`: the day (DB-2) and the offset of the zone in minutes.
    nonisolated static func request(now: Date, calendar: Calendar = .current) -> String {
        let command: [String: Any] = [
            "type": "templates.runDue", "today": LocalDateKey.string(for: now, calendar: calendar),
            "now": (now.timeIntervalSince1970 * 1000).rounded(), "tzOffsetMinutes": calendar.timeZone.secondsFromGMT(for: now) / 60,
        ]
        let request: [String: Any] = ["type": "execute", "commandId": UUID().uuidString, "commands": [command], "bases": [String: Any]()]
        // a dictionary of strings and numbers always serializes
        return String(decoding: (try? JSONSerialization.data(withJSONObject: request)) ?? Data(), as: UTF8.self)
    }

    /// One run, when this device is the scheduler. Runs that arrive during one are folded into one more run after it, so a wake
    /// and a day change that come together make the pages once.
    @discardableResult
    func run(now: @escaping () -> Date = Date.init) async -> RepeatReport? {
        if running {
            again = true
            return nil
        }
        running = true
        defer { running = false }
        var last: RepeatReport?
        repeat {
            again = false
            guard await isOn() else { continue }
            let result = await execute(Self.request(now: now()))
            guard let report = RepeatReport.parse(result) else {
                log.error("Cannot read the result of templates.runDue")
                continue
            }
            last = report
            if let message = report.message {
                log.info("\(message, privacy: .public)")
                onReport(report)
            }
        } while again
        return last
    }
}
