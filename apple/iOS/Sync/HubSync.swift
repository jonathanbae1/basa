import Foundation
import Observation
import Security

private enum SyncFailure: String, LocalizedError {
    case address = "Enter a secure hub address without a username, password, query or fragment."
    case credentials = "Check the hub address, connection and device token. Use a device token, not an agent token."
    case keychain = "Basa couldn’t access the device token. Unlock this iPhone and try again."
    case changed = "The hub address changed. Reconnect with a token for this hub."
    case disconnected = "Connect to your hub in Settings to download this file."
    case configuration = "Basa couldn’t read or save the hub settings. Check available storage."
    case transfer = "The download didn’t finish. Check your connection, sync and open the file again."
    case exchange = "Inbox changes are saved locally. Sync again to exchange them with the hub."
    case sync = "Sync didn’t finish. Your local edits are saved. Check the connection and device token, then try again."

    var errorDescription: String? { String(localized: String.LocalizationValue(rawValue)) }
}

/// Never take an address from hub.json and send an unrelated Keychain token to it.
private struct Credential: Codable {
    let url: String
    let token: String
}

private struct DeviceKeychain {
    let account: String

    init(root: URL) {
        // Container UUIDs can change with each installation. Only the part in Documents is stable.
        let components = root.standardizedFileURL.pathComponents
        let start = components.lastIndex(of: "Documents").map { $0 + 1 } ?? components.count - 1
        account = components.dropFirst(start).joined(separator: "/")
    }

    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "dev.basa.sync",
         kSecAttrAccount as String: account,
         kSecAttrSynchronizable as String: false]
    }

    func read() throws -> Data? {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let bytes = result as? Data else { throw SyncFailure.keychain }
        return bytes
    }

    func store(_ bytes: Data?) throws {
        guard let bytes else {
            let status = SecItemDelete(query as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else { throw SyncFailure.keychain }
            return
        }
        let attributes: [String: Any] = [
            kSecValueData as String: bytes,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        ]
        var status = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(query.merging(attributes) { _, new in new } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw SyncFailure.keychain }
    }
}

/// Blocking FFI and Keychain calls run away from the UI and serially with each other.
private actor HubWorker {
    let vault: VaultHandle
    private let keychain: DeviceKeychain

    init(vault: VaultHandle, root: URL) {
        self.vault = vault
        keychain = DeviceKeychain(root: root)
    }

    func connect(address: String, device: String, token: String) throws -> FfiHubConfig {
        let url = address.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(
            of: "/+$", with: "", options: .regularExpression
        )
        guard let parts = URLComponents(string: url),
              parts.host?.isEmpty == false, parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil, !url.contains("\\"),
              !url.contains(where: \.isWhitespace) else { throw SyncFailure.address }
        #if targetEnvironment(simulator)
        guard parts.scheme == "https" || (parts.scheme == "http" && parts.host == "127.0.0.1")
        else { throw SyncFailure.address }
        #else
        guard parts.scheme == "https" else { throw SyncFailure.address }
        #endif
        let name = device.trimmingCharacters(in: .whitespacesAndNewlines)
        let secret = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !secret.isEmpty, !secret.contains(where: \.isWhitespace) else {
            throw SyncFailure.credentials
        }
        do { try vault.syncCheckDevice(url: url, token: secret) }
        catch { throw SyncFailure.credentials }
        let previous = try keychain.read()
        try keychain.store(JSONEncoder().encode(Credential(url: url, token: secret)))
        do { try vault.syncConfigure(hubUrl: url, deviceName: name) }
        catch {
            try keychain.store(previous)
            throw SyncFailure.configuration
        }
        return FfiHubConfig(url: url, device: name)
    }

    func disconnect() throws { try keychain.store(nil) }

    private func credential(for address: String) throws -> Credential? {
        guard let bytes = try keychain.read() else { return nil }
        // A legacy raw token is unbound. Never guess which hub is allowed to receive it.
        guard let value = try? JSONDecoder().decode(Credential.self, from: bytes),
              value.url == address else { throw SyncFailure.changed }
        #if !targetEnvironment(simulator)
        guard value.url.hasPrefix("https://") else { throw SyncFailure.address }
        #endif
        return value
    }

    struct Exchange {
        let report: FfiSyncReport
        let inboxChanged: Bool
        let error: SyncFailure?
    }

    func exchange(address: String) throws -> Exchange? {
        guard let value = try credential(for: address) else { return nil }
        let report: FfiSyncReport
        do { report = try vault.syncMobile(url: value.url, token: value.token) }
        catch { throw SyncFailure.sync }
        if !report.errors.isEmpty { return Exchange(report: report, inboxChanged: false, error: .sync) }
        do {
            let changed = try vault.inboxSyncFor(url: value.url, token: value.token)
            return Exchange(report: report, inboxChanged: changed, error: nil)
        } catch {
            return Exchange(report: report, inboxChanged: false, error: .exchange)
        }
    }

    func files() throws -> [FfiLargeFile] { try vault.syncLargeFiles() }

    func download(address: String, path: String) throws -> [FfiLargeFile] {
        guard let value = try credential(for: address) else { throw SyncFailure.disconnected }
        do { try vault.syncDownload(url: value.url, token: value.token, path: path) }
        catch { throw SyncFailure.transfer }
        return try files()
    }

    func evict(path: String) throws -> [FfiLargeFile] {
        try vault.syncEvict(path: path)
        return try files()
    }

    func release(_ hold: FfiSyncHold) throws {
        _ = try vault.syncRelease(holder: hold.holder, takenMs: hold.takenMs)
    }
}

@MainActor @Observable
final class HubSync {
    private let worker: HubWorker
    private(set) var configuration: FfiHubConfig?
    private(set) var connected = false
    private(set) var syncing = false
    private(set) var report: FfiSyncReport?
    private(set) var conflicts: [FfiSyncConflict] = []
    private(set) var largeFiles: [FfiLargeFile] = []
    private(set) var inboxGeneration: UInt64 = 0
    private(set) var errorMessage: String?
    private var requested = false

    init(vault: VaultHandle, root: URL) {
        worker = HubWorker(vault: vault, root: root)
        do { configuration = try vault.syncConfig() }
        catch { errorMessage = SyncFailure.configuration.errorDescription }
    }

    func connect(address: String, device: String, token: String) async throws {
        configuration = try await worker.connect(address: address, device: device, token: token)
        connected = true
        report = nil
        errorMessage = nil
        Task { await synchronize() }
    }

    func disconnect() async throws {
        try await worker.disconnect()
        connected = false
        report = nil
        errorMessage = nil
    }

    func synchronize() async {
        guard configuration != nil else { return }
        if syncing { requested = true; return }
        syncing = true
        defer { syncing = false }
        repeat {
            requested = false
            guard let configuration else { return }
            do {
                if report == nil { largeFiles = try await worker.files() }
                let exchange = try await worker.exchange(address: configuration.url)
                guard configuration == self.configuration else { continue }
                guard let result = exchange else {
                    connected = false
                    errorMessage = nil
                    continue
                }
                connected = true
                report = result.report
                for conflict in result.report.conflicts where !conflicts.contains(conflict) {
                    conflicts.append(conflict)
                }
                if result.inboxChanged { inboxGeneration &+= 1 }
                errorMessage = result.error?.errorDescription
                largeFiles = try await worker.files()
            } catch {
                errorMessage = (error as? SyncFailure ?? .configuration).errorDescription
            }
        } while requested && !Task.isCancelled
    }

    func release(_ hold: FfiSyncHold) async throws {
        try await worker.release(hold)
        await synchronize()
    }

    func download(path: String) async throws {
        guard let configuration else { throw SyncFailure.disconnected }
        largeFiles = try await worker.download(address: configuration.url, path: path)
    }

    func evict(path: String) async throws {
        largeFiles = try await worker.evict(path: path)
    }
}
