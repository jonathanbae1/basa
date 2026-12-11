import Foundation
import Observation
import Security

// New in Basa: sync with the hub from the Mac app. `VaultSyncing` is what the shell needs
// of the core (the stored hub, one cycle, the sync hold); `FFIVaultStore` implements it over `VaultHandle`, and the tests
// use a fake. `SyncModel` owns the schedule (`SyncSchedule`): a cycle 30 s after the last one ended,
// or 2 s after the last local change when that is sooner (each change pushes it back), and never later than 30 s
// after the first change not yet synced, a change made during a cycle included; after a failed cycle 30 s doubling to
// 5 min, which changes do not shorten; at once when the app becomes active or on Sync now, which also end the backoff;
// never two at once. A batch of pages the cycle itself adopted schedules nothing.
// While an agent holds the device's sync no cycle runs; the hold file is read again every 30 s, and a cycle runs
// once it is gone. Releasing it is the person's choice (`releaseAndSync`). The hub address is stored by the core per
// vault (`sync/hub.json`); the token is in the Keychain (generic password, service `dev.basa.sync`, account
// `SyncTokenAccount`) and is read once per vault. Nothing runs while the vault has no hub or no token. A failure is kept as
// `errorMessage` and shown in the sidebar footer and in Settings → Sync; it is never dropped.

// MARK: - Values

struct SyncHub: Equatable, Sendable {
    var url: String
    var device: String
}

struct SyncCounts: Equatable, Sendable {
    var puts = 0
    var moves = 0
    var deletes = 0

    var total: Int { puts + moves + deletes }
}

struct SyncConflict: Equatable, Sendable {
    /// The item whose edits met: the hub's version stayed here.
    var path: String
    /// The copy that kept this device's version, as a vault-relative path.
    var copy: String?
}

struct SyncNote: Equatable, Sendable {
    var path: String
    var reason: String
}

/// A sync hold: an agent paused this device's sync for a job.
struct SyncHold: Equatable, Sendable {
    var holder: String
    var reason: String
    /// Milliseconds since 1970, exactly as the core has them: with `holder` it names this hold for a release.
    var takenMs: UInt64
    var expires: Date
    /// An expired hold stays until the person releases it.
    var expired: Bool

    var taken: Date { Date(timeIntervalSince1970: Double(takenMs) / 1000) }
}

/// What one cycle did, as the UI shows it.
struct SyncReport: Equatable, Sendable {
    var finished: Date
    var device: String
    var complete: Bool
    var pushed: SyncCounts
    var adopted: SyncCounts
    var conflicts: [SyncConflict]
    var rejected: [SyncNote]
    var deferred: [SyncNote]
    var excluded: [SyncNote]
    var incompleteLocal: [String]
    var incompleteHub: [String]
    var warnings: [String]
    var errors: [String]
    /// The hold that stopped the cycle before it walked or sent anything.
    var held: SyncHold?
}

/// When the next cycle runs. A value with no clock of its own, so the rules are tested as a table.
struct SyncSchedule: Equatable, Sendable {
    typealias Instant = ContinuousClock.Instant

    enum Next: Equatable {
        case cycle(Instant)
        /// Sync is held: read the hold file again then, and run a cycle once it is gone.
        case checkHold(Instant)
    }

    /// After a cycle, and the longest a change waits.
    var interval: Duration
    /// The quiet time after the last change.
    var changeDelay: Duration
    /// The longest wait after failed cycles.
    var maxBackoff: Duration

    /// The wait after `failures` failed cycles in a row: `interval`, doubled for each failure after the first, at most
    /// `maxBackoff`.
    func backoff(failures: Int) -> Duration {
        var wait = interval
        for _ in 1..<max(failures, 1) where wait < maxBackoff { wait *= 2 }
        return min(wait, maxBackoff)
    }

    /// `lastRun`: when the last cycle or hold check ended. `firstPending` and `lastChange`: the oldest and the newest
    /// local change since the last cycle started; a change made while a cycle ran is older than that cycle's end and
    /// was not in its walk. `requested`: a cycle asked for now (start, activation), which wins over everything else.
    func next(
        lastRun: Instant, firstPending: Instant?, lastChange: Instant?, failures: Int, held: Bool, requested: Instant?
    ) -> Next {
        if let requested { return .cycle(requested) }
        if held { return .checkHold(lastRun + interval) }
        if failures > 0 { return .cycle(lastRun + backoff(failures: failures)) }
        var due = lastRun + interval
        if let lastChange { due = min(due, lastChange + changeDelay) }
        if let firstPending { due = min(due, firstPending + interval) }
        return .cycle(due)
    }
}

// MARK: - Core and Keychain interfaces

protocol VaultSyncing: Sendable {
    /// The hub stored for the vault, or `nil` before the first `syncConfigure`.
    func syncConfig() async throws -> SyncHub?
    /// Stores the hub address and device name. Throws `invalidArgument` for an address the core refuses.
    func syncConfigure(url: String, device: String) async throws
    /// One cycle. A failure of the cycle is in the report's `errors`; a throw means the cycle could not start.
    func syncNow(token: String) async throws -> SyncReport
    /// The sync hold, read without a cycle or a request.
    func syncHold() async throws -> SyncHold?
    /// The person's release of `shown`, the hold they saw: removed only while it is still that hold (same holder and
    /// taken time, compared under the core's cycle lock). Throws when another hold took its place, which stays.
    func syncRelease(_ shown: SyncHold) async throws -> SyncHold?
}

protocol SyncTokenStoring: Sendable {
    func token(for vault: String) throws -> String?
    func setToken(_ token: String, for vault: String) throws
    func removeToken(for vault: String) throws
}

struct SyncKeychainError: LocalizedError {
    enum Action { case read, update, store, remove }

    var status: OSStatus
    var action: Action

    var errorDescription: String? {
        let text = SecCopyErrorMessageString(status, nil) as String? ?? "status \(status)"
        switch action {
        case .read: return String(localized: "The Keychain could not read the sync token: \(text)")
        case .update: return String(localized: "The Keychain could not update the sync token: \(text)")
        case .store: return String(localized: "The Keychain could not store the sync token: \(text)")
        case .remove: return String(localized: "The Keychain could not remove the sync token: \(text)")
        }
    }
}

/// The Keychain account of a vault's hub token: the vault's path on the Mac, and on the iPhone, whose
/// container path changes when the app is updated, `vault-state:` and the key of the vault's state directory (FORMAT
/// ST-1), which the core keeps the same across updates. Not `VaultIdentity`: the phone's token is already stored here.
enum SyncTokenAccount {
    static func of(_ store: any VaultStore) -> String {
        #if os(iOS)
        if let store = store as? FFIVaultStore { return "vault-state:" + store.stateKey }
        #endif
        return store.vaultRoot?.path ?? ""
    }
}

/// The token of each vault as a generic password: service `dev.basa.sync`, account `SyncTokenAccount`.
struct KeychainTokenStore: SyncTokenStoring {
    static let service = "dev.basa.sync"

    private func query(_ vault: String) -> [CFString: Any] {
        [kSecClass: kSecClassGenericPassword, kSecAttrService: Self.service, kSecAttrAccount: vault]
    }

    func token(for vault: String) throws -> String? {
        var request = query(vault)
        request[kSecReturnData] = true
        request[kSecMatchLimit] = kSecMatchLimitOne
        var found: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &found)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = found as? Data else { throw SyncKeychainError(status: status, action: .read) }
        return String(data: data, encoding: .utf8)
    }

    func setToken(_ token: String, for vault: String) throws {
        let data = Data(token.utf8)
        let updated = SecItemUpdate(query(vault) as CFDictionary, [kSecValueData: data] as CFDictionary)
        if updated == errSecSuccess { return }
        guard updated == errSecItemNotFound else { throw SyncKeychainError(status: updated, action: .update) }
        var item = query(vault)
        item[kSecValueData] = data
        let added = SecItemAdd(item as CFDictionary, nil)
        guard added == errSecSuccess else { throw SyncKeychainError(status: added, action: .store) }
    }

    func removeToken(for vault: String) throws {
        let status = SecItemDelete(query(vault) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw SyncKeychainError(status: status, action: .remove) }
    }
}

struct SyncSetupError: LocalizedError {
    var errorDescription: String? { String(localized: "Enter the hub's token.") }
}

// MARK: - Model

@MainActor @Observable
final class SyncModel {
    /// What the sidebar mark shows.
    enum Status: Equatable {
        /// Sync is not configured for this vault: nothing is shown.
        case off
        /// Configured; the first cycle has not finished.
        case waiting
        case syncing
        /// An agent holds this device's sync: no cycle runs until the hold is gone.
        case held(SyncHold)
        case synced(Date, conflicts: Int)
        case failed(String)
    }

    /// The hub stored for the vault, kept after a disconnect so the fields stay filled.
    private(set) var hub: SyncHub?
    private(set) var hasToken = false
    private(set) var isSyncing = false
    /// The last cycle that ran to a report; a cycle stopped by a hold leaves it as it was.
    private(set) var report: SyncReport?
    /// The hold the last cycle or hold check found.
    private(set) var hold: SyncHold?
    /// The last failure: a cycle that could not start, a cycle that stopped on an error, a Keychain failure.
    private(set) var errorMessage: String?
    /// Counts the cycles that have ended, with or without an error (probe and tests).
    @ObservationIgnored private(set) var cyclesEnded = 0

    /// Whether the vault is served by a core that can sync (a fake store cannot).
    var isAvailable: Bool { engine != nil }
    var isConfigured: Bool { engine != nil && hub != nil && hasToken }

    var status: Status {
        guard isConfigured else { return .off }
        if isSyncing { return .syncing }
        if let hold { return .held(hold) }
        if let errorMessage { return .failed(errorMessage) }
        if let report { return .synced(report.finished, conflicts: report.conflicts.count) }
        return .waiting
    }

    @ObservationIgnored private let engine: (any VaultSyncing)?
    @ObservationIgnored private let tokenAccount: String
    @ObservationIgnored private let tokens: any SyncTokenStoring
    @ObservationIgnored private let schedule: SyncSchedule
    @ObservationIgnored private let center: NotificationCenter
    @ObservationIgnored private let activation: Notification.Name
    @ObservationIgnored private var token: String?
    @ObservationIgnored private var started = false
    @ObservationIgnored private var observer: (any NSObjectProtocol)?
    @ObservationIgnored private var timer: Task<Void, Never>?
    /// When the last cycle or hold check ended.
    @ObservationIgnored private var lastRun = ContinuousClock.now
    /// The oldest and the newest local change since the last cycle started.
    @ObservationIgnored private var firstPending: ContinuousClock.Instant?
    @ObservationIgnored private var lastChange: ContinuousClock.Instant?
    /// Failed cycles in a row.
    @ObservationIgnored private var failures = 0
    /// A cycle asked for at once (start, activation); cleared when a cycle starts.
    @ObservationIgnored private var requested: ContinuousClock.Instant?
    /// Incremented by `stop` and `disconnect`, so a cycle that was running then does not record its result.
    @ObservationIgnored private var epoch = 0
    @ObservationIgnored private var waiters: [CheckedContinuation<Void, Never>] = []

    /// `engine` is `nil` when the open vault cannot sync; the model is then permanently off. The intervals are the
    /// schedule's (30 s, 2 s, 5 min); tests shorten them. Not default arguments for the notification names: they are read
    /// at the call.
    init(
        engine: (any VaultSyncing)?, tokenAccount: String, tokens: any SyncTokenStoring = KeychainTokenStore(),
        interval: Duration = .seconds(30), changeDelay: Duration = .seconds(2), maxBackoff: Duration = .seconds(300),
        center: NotificationCenter = .default, activation: Notification.Name = AppLifecycle.didBecomeActive
    ) {
        self.engine = engine
        self.tokenAccount = tokenAccount
        self.tokens = tokens
        self.schedule = SyncSchedule(interval: interval, changeDelay: changeDelay, maxBackoff: maxBackoff)
        self.center = center
        self.activation = activation
    }

    // MARK: Lifecycle

    /// Reads the stored hub and token, starts listening for the app becoming active, and runs the first cycle when
    /// both exist. Runs once.
    func start() {
        guard engine != nil, !started else { return }
        listen()
        Task {
            await load()
            requested = .now
            reschedule()
        }
    }

    /// Allows timers and starts listening for the app becoming active.
    private func listen() {
        guard !started else { return }
        started = true
        observer = center.addObserver(forName: activation, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.appBecameActive() }
        }
    }

    /// Stops the schedule: no timer, no listener, and the result of a cycle in flight is dropped. The stored hub and token stay.
    func stop() {
        epoch += 1
        timer?.cancel()
        timer = nil
        if let observer { center.removeObserver(observer) }
        observer = nil
        started = false
    }

    private func load() async {
        guard let engine else { return }
        let tokens = tokens, vault = tokenAccount
        do {
            hub = try await engine.syncConfig()
            token = try await Task.detached { try tokens.token(for: vault) }.value
            hasToken = token != nil
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    // MARK: Triggers

    /// A change batch of the open vault (the editor, the sidebar, a file, an agent). A batch of pages a cycle adopted
    /// (`.sync`) schedules nothing: it is that cycle's own echo.
    func vaultChanged(origin: VaultChange.Origin) {
        guard isConfigured, origin != .sync else { return }
        let now = ContinuousClock.now
        if firstPending == nil { firstPending = now }
        lastChange = now
        reschedule()
    }

    /// Syncs at once and ends a backoff.
    func appBecameActive() {
        failures = 0
        requested = .now
        reschedule()
    }

    /// Sets the timer to what the schedule says. A cycle in flight sets it when it ends.
    private func reschedule() {
        guard isConfigured, started, !isSyncing else { return }
        let next = schedule.next(
            lastRun: lastRun, firstPending: firstPending, lastChange: lastChange, failures: failures, held: hold != nil,
            requested: requested
        )
        timer?.cancel()
        timer = Task { [weak self] in
            let (fire, checksHold) = switch next {
            case let .cycle(at): (at, false)
            case let .checkHold(at): (at, true)
            }
            try? await Task.sleep(until: fire, clock: .continuous)
            guard !Task.isCancelled, let self else { return }
            self.timer = nil
            if checksHold { await self.checkHold() } else { await self.runCycle() }
        }
    }

    // MARK: Cycles

    /// Runs a cycle now, after the one in flight if there is one, and ends a backoff. Returns when it has ended. Does
    /// nothing while sync is not configured. While sync is held the cycle only reports the hold; the views ask the
    /// person before they call `releaseAndSync` instead.
    func syncNow() async {
        if isSyncing { await withCheckedContinuation { waiters.append($0) } }
        failures = 0
        await runCycle()
    }

    /// The person's override of the hold they were shown: releases `shown`, expired or not, then runs one
    /// cycle. When the core refuses (another writer took a new hold since `shown` was displayed, or a cycle kept
    /// running), the refusal is `errorMessage`, the hold is read again so the views show the current one, and nothing
    /// runs.
    func releaseAndSync(_ shown: SyncHold) async {
        guard let engine, isConfigured else { return }
        if isSyncing { await withCheckedContinuation { waiters.append($0) } }
        do {
            _ = try await engine.syncRelease(shown)
        } catch {
            errorMessage = error.localizedDescription
            await checkHold()
            return
        }
        hold = nil
        await syncNow()
    }

    private func runCycle() async {
        guard let engine, isConfigured, !isSyncing, let token else { return }
        isSyncing = true
        timer?.cancel()
        timer = nil
        requested = nil
        firstPending = nil
        lastChange = nil
        let ran = epoch
        let result: Result<SyncReport, Error>
        do { result = .success(try await engine.syncNow(token: token)) } catch { result = .failure(error) }
        isSyncing = false
        cyclesEnded += 1
        lastRun = .now
        if ran == epoch {
            switch result {
            case let .success(report) where report.held != nil:
                hold = report.held
                errorMessage = nil
            case let .success(report):
                hold = nil
                self.report = report
                errorMessage = report.errors.isEmpty ? nil : report.errors.joined(separator: "\n")
                failures = report.errors.isEmpty ? 0 : failures + 1
            case let .failure(error):
                errorMessage = error.localizedDescription
                failures += 1
            }
        }
        let release = waiters
        waiters = []
        for waiter in release { waiter.resume() }
        reschedule()
    }

    /// Reads the hold file while sync is held; once it is gone (the agent released it), a cycle runs.
    private func checkHold() async {
        guard let engine, isConfigured else { return }
        let ran = epoch
        do {
            let current = try await engine.syncHold()
            guard ran == epoch else { return }
            hold = current
            if current == nil { requested = .now }
        } catch {
            guard ran == epoch else { return }
            errorMessage = error.localizedDescription
        }
        lastRun = .now
        reschedule()
    }

    // MARK: Settings

    /// Stores the hub, saves `newToken` in the Keychain (an empty one keeps the stored token), and runs a cycle. A
    /// refused address or a Keychain failure is `errorMessage`, and nothing runs.
    func connect(url: String, device: String, token newToken: String) async {
        guard let engine else { return }
        let entered = newToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let tokens = tokens, vault = tokenAccount
        do {
            guard !entered.isEmpty || token != nil else { throw SyncSetupError() }
            try await engine.syncConfigure(url: url, device: device)
            hub = try await engine.syncConfig()
            if !entered.isEmpty {
                try await Task.detached { try tokens.setToken(entered, for: vault) }.value
                token = entered
                hasToken = true
            }
            errorMessage = nil
        } catch {
            errorMessage = error.localizedDescription
            return
        }
        listen()
        await syncNow()
    }

    /// Clears the token and stops syncing. The hub address stays, so the form stays filled; the device's sync
    /// state stays too, so connecting again resumes where it stopped. A Keychain failure leaves everything as it was.
    func disconnect() async {
        let tokens = tokens, vault = tokenAccount
        do {
            try await Task.detached { try tokens.removeToken(for: vault) }.value
        } catch {
            errorMessage = error.localizedDescription
            return
        }
        epoch += 1
        timer?.cancel()
        timer = nil
        token = nil
        hasToken = false
        report = nil
        hold = nil
        errorMessage = nil
        failures = 0
        firstPending = nil
        lastChange = nil
        requested = nil
    }
}
