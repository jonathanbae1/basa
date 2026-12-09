import XCTest
@testable import Basa

/// The sync model over a fake core and an in-memory token store. The schedule runs on shortened intervals;
/// the fake counts how many cycles ran at once. Only `testTheKeychainStoreRoundTrips` touches the real Keychain, under
/// an account of its own.
@MainActor
final class SyncModelTests: XCTestCase {
    private let hub = SyncHub(url: "https://hub.example.com:8443", device: "mac")
    private let vault = "/tmp/basa-sync-tests/vault"

    private func report(errors: [String] = [], conflicts: [SyncConflict] = [], adopted: Int = 0) -> SyncReport {
        SyncReport(
            finished: Date(), device: "mac", complete: errors.isEmpty, pushed: SyncCounts(), adopted: SyncCounts(puts: adopted),
            conflicts: conflicts, rejected: [], deferred: [], excluded: [], incompleteLocal: [], incompleteHub: [],
            warnings: [], errors: errors, held: nil
        )
    }

    private func hold(_ holder: String = "bot", takenMs: UInt64 = 1_796_000_000_000, expired: Bool = false) -> SyncHold {
        SyncHold(holder: holder, reason: "bulk import", takenMs: takenMs, expires: Date().addingTimeInterval(900), expired: expired)
    }

    private func makeModel(
        _ engine: FakeSyncEngine?, tokens: MemoryTokens, interval: Duration = .seconds(60), changeDelay: Duration = .milliseconds(30),
        maxBackoff: Duration = .seconds(300),
        center: NotificationCenter = NotificationCenter(), activation: Notification.Name = Notification.Name("test.active")
    ) -> SyncModel {
        let model = SyncModel(
            engine: engine, tokenAccount: vault, tokens: tokens, interval: interval, changeDelay: changeDelay,
            maxBackoff: maxBackoff, center: center, activation: activation
        )
        addTeardownBlock { @MainActor in model.stop() }
        return model
    }

    /// Waits for what a timer or a cycle sets off on the main actor.
    private func until(_ what: String = "condition", _ condition: () async -> Bool, file: StaticString = #filePath, line: UInt = #line) async {
        for _ in 0..<400 {
            if await condition() { return }
            try? await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTFail("timed out waiting for \(what)", file: file, line: line)
    }

    private func quiet(_ milliseconds: UInt64 = 250) async {
        try? await Task.sleep(nanoseconds: milliseconds * 1_000_000)
    }

    // MARK: Off

    func testAStoreThatCannotSyncIsOffAndNeverTouchesTheTokenStore() async {
        let tokens = MemoryTokens(["a": "b"])
        let model = makeModel(nil, tokens: tokens)
        model.start()
        model.vaultChanged(origin: .coordinated)
        model.appBecameActive()
        await quiet()
        XCTAssertEqual(model.status, .off)
        XCTAssertFalse(model.isAvailable)
        XCTAssertEqual(tokens.reads, 0)
        XCTAssertEqual(model.cyclesEnded, 0)
    }

    func testAVaultWithoutAHubOrWithoutATokenRunsNothing() async {
        // negative controls: each half alone is "not configured"
        let noHub = FakeSyncEngine(hub: nil)
        let withToken = MemoryTokens([vault: "secret"])
        let first = makeModel(noHub, tokens: withToken)
        first.start()
        first.vaultChanged(origin: .coordinated)
        await quiet()
        XCTAssertEqual(first.status, .off)
        let calls = await noHub.calls
        XCTAssertEqual(calls, 0)

        let noToken = FakeSyncEngine(hub: hub)
        let second = makeModel(noToken, tokens: MemoryTokens())
        second.start()
        second.appBecameActive()
        await quiet()
        XCTAssertEqual(second.status, .off)
        XCTAssertEqual(second.hub, hub, "the stored hub is kept for the form")
        let secondCalls = await noToken.calls
        XCTAssertEqual(secondCalls, 0)
    }

    // MARK: Schedule

    func testAConfiguredVaultSyncsAtOnceWithTheStoredTokenAndKeepsTheReport() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report(adopted: 2))])
        let tokens = MemoryTokens([vault: "secret"])
        let model = makeModel(engine, tokens: tokens)
        model.start()
        await until("the first cycle") { model.cyclesEnded == 1 }
        let seen = await engine.tokensSeen
        XCTAssertEqual(seen, ["secret"])
        XCTAssertEqual(model.report?.adopted.puts, 2)
        XCTAssertNil(model.errorMessage)
        guard case .synced = model.status else { return XCTFail("\(model.status)") }
        XCTAssertEqual(tokens.reads, 1, "the token is read once, not for every cycle")
    }

    func testACycleFollowsTheLastOneAfterTheInterval() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report())])
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]), interval: .milliseconds(80))
        model.start()
        await until("three cycles") { model.cyclesEnded >= 3 }
        let maximum = await engine.maxRunning
        XCTAssertEqual(maximum, 1)
    }

    func testALocalChangeSyncsSoonerThanTheIntervalAndNothingElseDoes() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report())])
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]), interval: .seconds(60), changeDelay: .milliseconds(30))
        model.start()
        await until("the first cycle") { model.cyclesEnded == 1 }
        await quiet(300)
        XCTAssertEqual(model.cyclesEnded, 1, "control: with no change the next cycle is 60 s away")
        model.vaultChanged(origin: .coordinated)
        await until("the cycle after the change") { model.cyclesEnded == 2 }
    }

    func testBecomingActiveSyncsAtOnce() async {
        let center = NotificationCenter()
        let name = Notification.Name("test.becameActive")
        let engine = FakeSyncEngine(hub: hub, results: [.success(report())])
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]), center: center, activation: name)
        model.start()
        await until("the first cycle") { model.cyclesEnded == 1 }
        await quiet(100)
        XCTAssertEqual(model.cyclesEnded, 1)
        center.post(name: name, object: nil)
        await until("the cycle after activation") { model.cyclesEnded == 2 }
        // a stopped model no longer listens
        model.stop()
        center.post(name: name, object: nil)
        await quiet(150)
        XCTAssertEqual(model.cyclesEnded, 2)
    }

    func testOnlyOneCycleRunsAtATime() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report())], duration: .milliseconds(120))
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]), interval: .milliseconds(10), changeDelay: .milliseconds(5))
        model.start()
        await until("the first cycle to start") { await engine.running == 1 }
        // everything that asks for a cycle while one runs
        model.vaultChanged(origin: .coordinated)
        model.appBecameActive()
        async let manual: Void = model.syncNow()
        async let other: Void = model.syncNow()
        _ = await (manual, other)
        await until("more cycles") { model.cyclesEnded >= 3 }
        let maximum = await engine.maxRunning
        XCTAssertEqual(maximum, 1, "cycles overlapped")
    }

    func testAChangeDuringACycleSyncsAgainSoonInsteadOfAfterTheInterval() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report())], duration: .milliseconds(150))
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]), interval: .seconds(60), changeDelay: .milliseconds(20))
        model.start()
        await until("the cycle to start") { await engine.running == 1 }
        model.vaultChanged(origin: .coordinated)
        await until("the cycle that follows the change") { model.cyclesEnded == 2 }
    }

    func testThePagesACycleAdoptedScheduleNoCycleButOtherChangesDo() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report(adopted: 3))])
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]), interval: .seconds(60), changeDelay: .milliseconds(30))
        model.start()
        await until("the first cycle") { model.cyclesEnded == 1 }
        model.vaultChanged(origin: .sync)
        await quiet(300)
        XCTAssertEqual(model.cyclesEnded, 1, "the cycle's own adopts are not a reason for another cycle")
        model.vaultChanged(origin: .direct)
        await until("the cycle after a file changed") { model.cyclesEnded == 2 }
    }

    /// The schedule as a table: a change waits for quiet but never past the interval after the last cycle or after
    /// the first unsynced change, failures back off and ignore changes, a hold runs no cycle, and a request (start,
    /// activation) wins. `t0` is when the last cycle ended.
    func testTheScheduleRules() {
        let schedule = SyncSchedule(interval: .seconds(30), changeDelay: .seconds(2), maxBackoff: .seconds(300))
        let t0 = ContinuousClock.now
        func at(_ seconds: Double) -> ContinuousClock.Instant { t0 + .milliseconds(Int(seconds * 1000)) }
        typealias Case = (String, ContinuousClock.Instant?, ContinuousClock.Instant?, Int, Bool, ContinuousClock.Instant?, SyncSchedule.Next)
        let cases: [Case] = [
            ("no change: the interval after the last run", nil, nil, 0, false, nil, .cycle(at(30))),
            ("a change: 2 s of quiet", at(5), at(5), 0, false, nil, .cycle(at(7))),
            ("a later change pushes it back", at(5), at(10), 0, false, nil, .cycle(at(12))),
            ("a stream never waits past the interval", at(5), at(29.5), 0, false, nil, .cycle(at(30))),
            // a change 14 s into a cycle that ended at t0, then edits without a pause: 30 s from that change, not from t0
            ("a change made during the last cycle waits 30 s from itself", at(-14), at(14.5), 0, false, nil, .cycle(at(16))),
            ("one failure: the interval, a change does not shorten it", at(1), at(1), 1, false, nil, .cycle(at(30))),
            ("two failures: doubled", nil, nil, 2, false, nil, .cycle(at(60))),
            ("four failures: 240 s", nil, nil, 4, false, nil, .cycle(at(240))),
            ("many failures: at most 5 min", nil, nil, 9, false, nil, .cycle(at(300))),
            ("held: no cycle, the hold is read again", at(-14), at(1), 0, true, nil, .checkHold(at(30))),
            ("held and failing: still no cycle", nil, nil, 3, true, nil, .checkHold(at(30))),
            ("a request wins over a hold and a backoff", at(1), at(1), 3, true, at(0.5), .cycle(at(0.5))),
        ]
        for (what, firstPending, lastChange, failures, held, requested, expected) in cases {
            let next = schedule.next(
                lastRun: t0, firstPending: firstPending, lastChange: lastChange, failures: failures, held: held,
                requested: requested
            )
            XCTAssertEqual(next, expected, what)
        }
    }

    func testAFailedCycleBacksOffChangesWaitAndActivationEndsTheBackoff() async {
        let center = NotificationCenter()
        let name = Notification.Name("test.backoff.active")
        let engine = FakeSyncEngine(hub: hub, results: [.success(report(errors: ["cannot reach the hub"])), .success(report())])
        let model = makeModel(
            engine, tokens: MemoryTokens([vault: "t"]), interval: .seconds(60), changeDelay: .milliseconds(20),
            center: center, activation: name
        )
        model.start()
        await until("the failed cycle") { model.cyclesEnded == 1 }
        model.vaultChanged(origin: .coordinated)
        await quiet(300)
        XCTAssertEqual(model.cyclesEnded, 1, "a change does not retry a failing hub before the backoff ends")
        center.post(name: name, object: nil)
        await until("the cycle after activation") { model.cyclesEnded == 2 }
        XCTAssertNil(model.errorMessage)
    }

    // MARK: Hold

    func testAHeldDeviceRunsNoCycleUntilTheHoldIsGoneThenSyncsOnce() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report())], hold: hold())
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]), interval: .milliseconds(80), changeDelay: .milliseconds(10))
        model.start()
        await until("the held cycle") { model.cyclesEnded == 1 }
        guard case let .held(seen) = model.status else { return XCTFail("\(model.status)") }
        XCTAssertEqual(seen.holder, "bot")
        XCTAssertNil(model.report, "a held cycle is not a sync")
        model.vaultChanged(origin: .coordinated)
        await until("two hold checks") { await engine.holdReads >= 2 }
        XCTAssertEqual(model.cyclesEnded, 1, "no cycle while held, not even after a change")
        let calls = await engine.calls
        XCTAssertEqual(calls, 1)

        await engine.setHold(nil) // the agent released it
        await until("the cycle after the release") { model.cyclesEnded == 2 }
        XCTAssertNil(model.hold)
        guard case .synced = model.status else { return XCTFail("\(model.status)") }
        let releases = await engine.releases
        XCTAssertEqual(releases, 0, "the app did not release the agent's hold")
    }

    func testReleaseAndSyncReleasesAnExpiredHoldThenRunsOneCycle() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report(adopted: 1))], hold: hold(expired: true))
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]))
        model.start()
        await until("the held cycle") { model.cyclesEnded == 1 }
        guard case let .held(seen) = model.status else { return XCTFail("\(model.status)") }
        XCTAssertTrue(seen.expired)

        // Sync now alone keeps reporting the hold; the views ask before they release it
        await model.syncNow()
        XCTAssertNotNil(model.hold)
        XCTAssertEqual(model.cyclesEnded, 2)

        await model.releaseAndSync(seen)
        let releases = await engine.releases
        XCTAssertEqual(releases, 1)
        XCTAssertEqual(model.cyclesEnded, 3)
        XCTAssertNil(model.hold)
        XCTAssertEqual(model.report?.adopted.puts, 1)
    }

    /// The person confirms a release of the hold they were shown; meanwhile that agent released and another took a new
    /// hold. The new hold stays, the refusal is shown, the view shows the new hold, and nothing syncs.
    func testAStaleConfirmationLeavesTheNewHoldAndRunsNoCycle() async {
        let shown = hold("a", takenMs: 1)
        let engine = FakeSyncEngine(hub: hub, results: [.success(report())], hold: shown)
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]))
        model.start()
        await until("the held cycle") { model.cyclesEnded == 1 }
        XCTAssertEqual(model.hold, shown)

        let newer = hold("b", takenMs: 2)
        await engine.setHold(newer)
        await model.releaseAndSync(shown)
        XCTAssertEqual(model.errorMessage, "Write refused: sync is now held by b (bulk import); nothing was released")
        XCTAssertEqual(model.hold, newer, "the view shows the hold that is there now")
        let (current, releases) = (await engine.currentHold, await engine.releases)
        XCTAssertEqual(current, newer, "B's hold stays")
        XCTAssertEqual(releases, 0)
        XCTAssertEqual(model.cyclesEnded, 1)
    }

    // MARK: Errors

    func testAFailedCycleIsKeptAndShownUntilANewOneSucceeds() async {
        let engine = FakeSyncEngine(hub: hub, results: [.failure(VaultStoreError.invalidArgument(name: "token", message: "the token is empty")),
                                                          .success(report(errors: ["cannot reach the hub: refused"])),
                                                          .success(report())])
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]), interval: .milliseconds(150))
        model.start()
        await until("the first failure") { model.cyclesEnded == 1 }
        XCTAssertEqual(model.errorMessage, "Invalid token: the token is empty")
        XCTAssertEqual(model.status, .failed("Invalid token: the token is empty"))

        await until("the second failure") { model.cyclesEnded == 2 }
        XCTAssertEqual(model.status, .failed("cannot reach the hub: refused"), "an error of the cycle is not swallowed")
        XCTAssertEqual(model.report?.errors, ["cannot reach the hub: refused"])

        await until("the success") { model.cyclesEnded == 3 }
        XCTAssertNil(model.errorMessage)
        guard case .synced = model.status else { return XCTFail("\(model.status)") }
    }

    func testConflictsShowInTheStatusWithoutBeingAnError() async {
        let conflict = SyncConflict(path: "Plan.md", copy: "Plan (conflict mac).md")
        let engine = FakeSyncEngine(hub: hub, results: [.success(report(conflicts: [conflict]))])
        let model = makeModel(engine, tokens: MemoryTokens([vault: "t"]))
        model.start()
        await until("the cycle") { model.cyclesEnded == 1 }
        guard case let .synced(_, conflicts) = model.status else { return XCTFail("\(model.status)") }
        XCTAssertEqual(conflicts, 1)
        XCTAssertEqual(model.report?.conflicts, [conflict])
    }

    // MARK: Settings

    func testConnectStoresTheHubAndTheTokenThenSyncsAndAnEmptyTokenKeepsTheStoredOne() async {
        let engine = FakeSyncEngine(hub: nil, results: [.success(report())])
        let tokens = MemoryTokens()
        let model = makeModel(engine, tokens: tokens)
        model.start()
        await quiet(50)
        XCTAssertEqual(model.status, .off)

        await model.connect(url: hub.url, device: "mac", token: "  secret\n")
        XCTAssertEqual(tokens.stored[vault], "secret", "trimmed, under the vault's path")
        let configured = await engine.hub
        XCTAssertEqual(configured, hub)
        XCTAssertEqual(model.cyclesEnded, 1)
        let seen = await engine.tokensSeen
        XCTAssertEqual(seen, ["secret"])
        XCTAssertTrue(model.isConfigured)

        await model.connect(url: hub.url, device: "mac", token: "")
        XCTAssertEqual(tokens.stored[vault], "secret", "an empty field keeps the stored token")
        XCTAssertEqual(model.cyclesEnded, 2)
    }

    func testConnectRefusedStoresNoTokenAndSaysWhy() async {
        // a refused address
        let engine = FakeSyncEngine(hub: nil, refuseURL: true)
        let tokens = MemoryTokens()
        let model = makeModel(engine, tokens: tokens)
        await model.connect(url: "http://example.com", device: "mac", token: "secret")
        XCTAssertEqual(model.errorMessage, "Invalid hub_url: a token is sent over HTTPS only")
        XCTAssertTrue(tokens.stored.isEmpty, "a refused address must not leave a token behind")
        XCTAssertEqual(model.status, .off)
        XCTAssertEqual(model.cyclesEnded, 0)

        // no token at all
        let second = self.makeModel(FakeSyncEngine(hub: nil), tokens: MemoryTokens())
        await second.connect(url: hub.url, device: "mac", token: " ")
        XCTAssertEqual(second.errorMessage, "Enter the hub's token.")
        XCTAssertEqual(second.status, .off)
    }

    func testAKeychainFailureIsShownAndSyncStaysOff() async {
        let tokens = MemoryTokens()
        tokens.failWrites = true
        let model = makeModel(FakeSyncEngine(hub: nil), tokens: tokens)
        await model.connect(url: hub.url, device: "mac", token: "secret")
        XCTAssertTrue(model.errorMessage?.hasPrefix("The Keychain could not store the sync token:") == true, "\(String(describing: model.errorMessage))")
        XCTAssertFalse(model.isConfigured)
        XCTAssertEqual(model.cyclesEnded, 0)
    }

    func testDisconnectClearsTheTokenAndStopsEverythingButKeepsTheHubForTheForm() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report())])
        let tokens = MemoryTokens([vault: "secret"])
        let model = makeModel(engine, tokens: tokens, interval: .milliseconds(60))
        model.start()
        await until("the first cycle") { model.cyclesEnded >= 1 }

        await model.disconnect()
        XCTAssertNil(tokens.stored[vault])
        XCTAssertEqual(model.status, .off)
        XCTAssertNil(model.report)
        XCTAssertEqual(model.hub, hub)
        let ended = model.cyclesEnded
        model.vaultChanged(origin: .coordinated)
        model.appBecameActive()
        await quiet(300)
        XCTAssertEqual(model.cyclesEnded, ended, "nothing runs after a disconnect")
    }

    func testADisconnectThatTheKeychainRefusesChangesNothingAndSaysSo() async {
        let tokens = MemoryTokens([vault: "secret"])
        tokens.failRemoves = true
        let model = makeModel(FakeSyncEngine(hub: hub, results: [.success(report())]), tokens: tokens, interval: .seconds(60))
        model.start()
        await until("the first cycle") { model.cyclesEnded == 1 }
        await model.disconnect()
        XCTAssertTrue(model.errorMessage?.hasPrefix("The Keychain could not remove the sync token:") == true, "\(String(describing: model.errorMessage))")
        XCTAssertTrue(model.isConfigured, "the token is still stored, so sync stays on")
    }

    func testTheResultOfACycleThatWasRunningDuringADisconnectIsDropped() async {
        let engine = FakeSyncEngine(hub: hub, results: [.success(report(adopted: 9))], duration: .milliseconds(200))
        let model = makeModel(engine, tokens: MemoryTokens([vault: "secret"]))
        model.start()
        await until("the cycle to start") { await engine.running == 1 }
        await model.disconnect()
        await until("the cycle to end") { model.cyclesEnded == 1 }
        XCTAssertNil(model.report, "a disconnected vault shows no report")
        XCTAssertEqual(model.status, .off)
    }

    // MARK: Pieces

    func testTheShellModelsOfAFakeStoreHaveSyncOff() {
        let models = ShellModels(store: FakeVaultStore(), tabs: Tabs())
        XCTAssertEqual(models.sync.status, .off)
        XCTAssertFalse(models.sync.isAvailable)
    }

    func testTheTextOfTheMarkAndTheCounts() {
        XCTAssertNil(SyncText.summary(.off))
        XCTAssertEqual(SyncText.summary(.syncing), "Syncing…")
        XCTAssertEqual(SyncText.summary(.failed("no route")), "Sync failed: no route")
        XCTAssertTrue(SyncText.summary(.synced(Date(), conflicts: 2))!.hasSuffix("2 conflicts kept as copies."))
        XCTAssertFalse(SyncText.summary(.synced(Date(), conflicts: 0))!.contains("conflict"))
        XCTAssertEqual(SyncText.counts(SyncCounts()), "nothing")
        XCTAssertEqual(SyncText.counts(SyncCounts(puts: 2, moves: 1, deletes: 3)), "2 changed, 1 moved, 3 deleted")
        let held = hold()
        XCTAssertEqual(held.taken, Date(timeIntervalSince1970: 1_796_000_000), "takenMs is the time shown")
        XCTAssertTrue(SyncText.summary(.held(hold(expired: true)))!.hasSuffix("it stays until you release it."))
        XCTAssertTrue(SyncText.releaseQuestion(held).hasPrefix("Held by bot since "))
        XCTAssertTrue(SyncText.releaseQuestion(held).hasSuffix("for “bulk import”. Release and sync?"))
    }

    func testTheKeychainStoreRoundTrips() throws {
        let store = KeychainTokenStore()
        let account = "/tmp/basa-sync-tests/\(UUID().uuidString)"
        addTeardownBlock { try? store.removeToken(for: account) }
        XCTAssertNil(try store.token(for: account))
        try store.setToken("first", for: account)
        XCTAssertEqual(try store.token(for: account), "first")
        try store.setToken("second", for: account)
        XCTAssertEqual(try store.token(for: account), "second", "setting again replaces")
        try store.removeToken(for: account)
        XCTAssertNil(try store.token(for: account))
        XCTAssertNoThrow(try store.removeToken(for: account), "removing what is not there is not an error")
        XCTAssertEqual(KeychainTokenStore.service, "dev.basa.sync")
    }
}

// MARK: - Fakes

/// A core that counts calls and how many cycles ran at once. `results` are consumed in order and the last repeats.
private actor FakeSyncEngine: VaultSyncing {
    var hub: SyncHub?
    private var results: [Result<SyncReport, Error>]
    private let duration: Duration
    private let refuseURL: Bool
    private var hold: SyncHold?
    private(set) var tokensSeen: [String] = []
    private(set) var calls = 0
    private(set) var running = 0
    private(set) var maxRunning = 0
    private(set) var holdReads = 0
    private(set) var releases = 0

    init(
        hub: SyncHub?, results: [Result<SyncReport, Error>] = [], duration: Duration = .zero, refuseURL: Bool = false,
        hold: SyncHold? = nil
    ) {
        self.hub = hub
        self.results = results
        self.duration = duration
        self.refuseURL = refuseURL
        self.hold = hold
    }

    func setHold(_ hold: SyncHold?) { self.hold = hold }
    var currentHold: SyncHold? { hold }

    func syncConfig() async throws -> SyncHub? { hub }

    func syncConfigure(url: String, device: String) async throws {
        if refuseURL { throw VaultStoreError.invalidArgument(name: "hub_url", message: "a token is sent over HTTPS only") }
        hub = SyncHub(url: url, device: device)
    }

    /// A held cycle reports the hold and consumes no result, as the core's does.
    func syncNow(token: String) async throws -> SyncReport {
        calls += 1
        running += 1
        maxRunning = max(maxRunning, running)
        tokensSeen.append(token)
        if duration > .zero { try? await Task.sleep(for: duration) }
        running -= 1
        if let hold {
            return SyncReport(
                finished: Date(), device: "mac", complete: false, pushed: SyncCounts(), adopted: SyncCounts(), conflicts: [],
                rejected: [], deferred: [], excluded: [], incompleteLocal: [], incompleteHub: [], warnings: [], errors: [],
                held: hold
            )
        }
        let next = results.count > 1 ? results.removeFirst() : results.first
        return try (next ?? .failure(VaultStoreError.internalFailure(message: "no result set"))).get()
    }

    func syncHold() async throws -> SyncHold? {
        holdReads += 1
        return hold
    }

    /// As the core's `release_shown`: only the shown hold (same holder and `takenMs`) is released.
    func syncRelease(_ shown: SyncHold) async throws -> SyncHold? {
        if let hold, hold.holder != shown.holder || hold.takenMs != shown.takenMs {
            throw VaultStoreError.writeRefused(message: "sync is now held by \(hold.holder) (\(hold.reason)); nothing was released")
        }
        releases += 1
        defer { hold = nil }
        return hold
    }
}

private final class MemoryTokens: SyncTokenStoring, @unchecked Sendable {
    private let lock = NSLock()
    private var values: [String: String]
    private var readCount = 0
    var failWrites = false
    var failRemoves = false

    init(_ values: [String: String] = [:]) { self.values = values }

    var stored: [String: String] { lock.withLock { values } }
    var reads: Int { lock.withLock { readCount } }

    func token(for vault: String) throws -> String? {
        lock.withLock {
            readCount += 1
            return values[vault]
        }
    }

    func setToken(_ token: String, for vault: String) throws {
        if failWrites { throw SyncKeychainError(status: -25293, action: "store") }
        lock.withLock { values[vault] = token }
    }

    func removeToken(for vault: String) throws {
        if failRemoves { throw SyncKeychainError(status: -25293, action: "remove") }
        _ = lock.withLock { values.removeValue(forKey: vault) }
    }
}
