import Foundation
import os

/// The editor preferences of one vault, kept in UserDefaults as one JSON object under a per-vault key. Only the keys
/// that were set are stored, never the defaults, so a changed default reaches every vault that never chose a value.
struct VaultPreferences {
    static let defaults: [String: Any] = [
        "theme": "system", "font": "sans", "width": "comfortable",
        "accent": "violet", "colorful": true, "readingMode": false, "codeLanguage": "",
        "spellcheck": true, "reminders": [], "lastColor": NSNull()
    ]

    let key: String

    init?(root: URL?) {
        guard let root else { return nil }
        key = "basa.preferences." + VaultIdentity.key(of: root)
    }

    /// The keys that were set, without the defaults. Throws when the stored data is not a JSON object.
    func stored() throws -> [String: Any] {
        guard let data = UserDefaults.standard.data(forKey: key) else { return [:] }
        guard let stored = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw CocoaError(.propertyListReadCorrupt)
        }
        return stored
    }

    /// The defaults with the stored keys on top: the whole `Preferences` object the editor reads.
    func values(stored: [String: Any]) -> [String: Any] {
        Self.defaults.merging(stored) { _, stored in stored }
    }

    /// Stores `stored` as the set of keys that were chosen.
    func write(_ stored: [String: Any]) throws {
        // JSONSerialization raises an Objective-C exception (a crash) on NaN or a non-JSON value
        guard JSONSerialization.isValidJSONObject(stored) else { throw CocoaError(.propertyListWriteInvalid) }
        UserDefaults.standard.set(try JSONSerialization.data(withJSONObject: stored), forKey: key)
    }

    /// Stores `patch` over the keys that were set and returns the whole preferences object.
    func update(_ patch: [String: Any]) throws -> [String: Any] {
        let merged = try stored().merging(patch) { _, new in new }
        try write(merged)
        return values(stored: merged)
    }
}

@MainActor
final class EditorPreferences: BridgeFeature {
    unowned let host: PageHost
    private let log = Logger(subsystem: "dev.basa", category: "preferences")
    private static var live: [WeakPreferences] = []

    init(host: PageHost) {
        self.host = host
        Self.live.append(WeakPreferences(self))
    }

    func register(with router: BridgeRouter) {
        router.register("preferences") { [weak self] body in try self?.preferences(body) }
        router.register("propertyTypes") { [weak self] body in try self?.propertyTypes(body) }
    }

    /// Sends the editor of every open page the whole preferences object (`preferencesChanged`, spec/BRIDGE.md).
    static func broadcast(_ values: [String: Any]) {
        live.removeAll { $0.value == nil }
        for preferences in live.compactMap(\.value) {
            Task { await preferences.push(values) }
        }
    }

    /// What the shell knows and the editor shows but never stores (not in the per-vault UserDefaults object): `notificationsAllowed`
    /// is false while macOS notifications are off for Basa, so the reminder menu says reminders will not appear; `deviceId` is this
    /// device's id, which the editor writes as the `repeatScheduler` of a vault (RepeatBar). `colorTheme` is the app-wide colour theme
    /// (`ThemeLibrary`, docs/themes.md): an app setting, so one for every vault, which is why it is sent here and not stored with a
    /// vault's preferences. It is null for the default look.
    static var hostStatus: [String: Any] {
        ["notificationsAllowed": ReminderScheduler.shared.authorization != .denied, "deviceId": RepeatSettings.deviceID(),
         "colorTheme": ThemeLibrary.selected()?.editorPayload ?? NSNull()]
    }

    /// The host status with this vault's `vaultKey`: the name the vault goes by on this device (`VaultIdentity.key`, the same on the iPhone
    /// for a vault inside the app's container), which the editor keys what it keeps for the vault in its own storage by (viewPrefs.ts).
    private var vaultStatus: [String: Any] {
        var status = Self.hostStatus
        status["canOpenPageInNewTab"] = host.session.onOpenPageInNewTab != nil
        if let root = host.store.vaultRoot { status["vaultKey"] = VaultIdentity.key(of: root) }
        return status
    }

    /// Sends every open editor its preferences again, with the host status as it is now.
    static func refreshAll() {
        live.removeAll { $0.value == nil }
        for preferences in live.compactMap(\.value) {
            guard let stored = VaultPreferences(root: preferences.host.store.vaultRoot) else { continue }
            let values = stored.values(stored: (try? stored.stored()) ?? [:])
            Task { await preferences.push(values) }
        }
    }

    private func push(_ values: [String: Any]) async {
        do {
            _ = try await host.session.send(.raw(["type": "preferencesChanged", "values": values.merging(vaultStatus) { _, status in status }]))
        } catch {
            log.error("Cannot send the editor preferences: \(error.localizedDescription, privacy: .public)")
        }
    }

    private var root: URL? { host.store.vaultRoot?.standardizedFileURL.resolvingSymlinksInPath() }
    /// `property-types.json` in the vault's own folder (`.basa`, or an older vault's folder that is read in place).
    private var typesURLToRead: URL? {
        root.map { URL(fileURLWithPath: vaultOwnFileToRead(root: $0.path, name: "property-types.json")) }
    }
    /// Always in `.basa`: Basa never writes into an older vault's folder that was kept in place.
    private var typesURLToWrite: URL? {
        root.map { URL(fileURLWithPath: vaultOwnFileToWrite(root: $0.path, name: "property-types.json")) }
    }

    private func preferences(_ body: [String: Any]) throws -> Any? {
        guard let preferences = VaultPreferences(root: host.store.vaultRoot), let operation = body["operation"] as? String else { return nil }
        let stored: [String: Any]
        do {
            stored = try preferences.stored()
        } catch {
            log.error("Cannot read editor preferences: \(error.localizedDescription, privacy: .public)")
            return nil
        }
        switch operation {
        case "get":
            return preferences.values(stored: stored).merging(vaultStatus) { _, status in status }
        case "set":
            guard let patch = body["patch"] as? [String: Any] else { return nil }
            do {
                try preferences.write(stored.merging(patch) { _, new in new })
                // a reminder was set or removed: the system's requests follow (and the permission is asked for the first one)
                if patch["reminders"] != nil { ReminderScheduler.shared.preferencesChanged(store: host.store) }
            } catch {
                log.error("Cannot save editor preferences: \(error.localizedDescription, privacy: .public)")
                throw error
            }
            return nil
        default:
            return nil
        }
    }

    private func propertyTypes(_ body: [String: Any]) throws -> Any? {
        guard let operation = body["operation"] as? String else { return nil }
        switch operation {
        case "read":
            guard let url = typesURLToRead else { return nil }
            guard FileManager.default.fileExists(atPath: url.path) else { return [String: String]() }
            do {
                let data = try Data(contentsOf: url)
                guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let types = object["types"] as? [String: String] else {
                    throw CocoaError(.propertyListReadCorrupt)
                }
                return types
            } catch {
                log.error("Cannot read property types: \(error.localizedDescription, privacy: .public)")
                return nil
            }
        case "write":
            guard let url = typesURLToWrite, let types = body["types"] as? [String: String] else { return nil }
            do {
                let data = try JSONSerialization.data(withJSONObject: ["types": types], options: [.prettyPrinted, .sortedKeys])
                try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                var content = data
                content.append(0x0a)
                try content.write(to: url, options: .atomic)
            } catch {
                log.error("Cannot save property types: \(error.localizedDescription, privacy: .public)")
                throw error
            }
            return nil
        default:
            return nil
        }
    }
}

@MainActor
private final class WeakPreferences {
    weak var value: EditorPreferences?
    init(_ value: EditorPreferences) { self.value = value }
}
