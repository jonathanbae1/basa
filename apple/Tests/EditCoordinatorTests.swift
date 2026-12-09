import XCTest
@testable import Basa

// The rows EP-SW-* of spec/EDIT-PROTOCOL.md section 7, against a scripted `PageEditing` and a fake
// editor link. Row names are the test names; the impossible rows assert the guard the row names.

// MARK: - Fakes

/// A latch: `wait()` returns once `open()` was called, also when that was before.
final class Gate: @unchecked Sendable {
    private let lock = NSLock()
    private var isOpen = false
    private var waiter: CheckedContinuation<Void, Never>?
    func wait() async {
        await withCheckedContinuation { continuation in
            lock.lock()
            if isOpen { lock.unlock(); continuation.resume() } else { waiter = continuation; lock.unlock() }
        }
    }
    func open() {
        lock.lock()
        isOpen = true
        let current = waiter
        waiter = nil
        lock.unlock()
        current?.resume()
    }
}

actor ScriptedEditing: PageEditing {
    var loads: [String] = []
    var writes: [[String]] = []
    var externalChanges: [String?] = []
    var refresh: Result<Void, VaultStoreError> = .success(())
    var keepMineResults: [Result<String, VaultStoreError>] = []
    var writeGate: Gate?
    private(set) var log: [String] = []
    private(set) var patchResults: [(String, Bool)] = []
    private(set) var refreshed: [(String, String)] = []

    func setLoads(_ values: [String]) { loads = values }
    func setWrites(_ values: [[String]]) { writes = values }
    func setExternalChanges(_ values: [String?]) { externalChanges = values }
    func setWriteGate(_ gate: Gate?) { writeGate = gate }
    func setRefresh(_ value: Result<Void, VaultStoreError>) { refresh = value }
    func setKeepMine(_ values: [Result<String, VaultStoreError>]) { keepMineResults = values }

    func load() async throws -> String {
        log.append("load")
        return loads.count > 1 ? loads.removeFirst() : (loads.first ?? TestJSON.loadPage())
    }
    func write(json: String) async -> [String] {
        log.append("write")
        if let writeGate { await writeGate.wait() }
        return writes.isEmpty ? [TestJSON.ack("w?", "rejected", error: "not scripted")] : writes.removeFirst()
    }
    func externalChange() async -> String? {
        log.append("externalChange")
        return externalChanges.isEmpty ? nil : externalChanges.removeFirst()
    }
    func patchResult(toRevision: String, applied: Bool) async {
        log.append("patchResult")
        patchResults.append((toRevision, applied))
    }
    func refreshConflictCopy(copy: String, docJSON: String) async throws {
        log.append("refresh")
        refreshed.append((copy, docJSON))
        try refresh.get()
    }
    func keepMine(copy: String) async throws -> String {
        log.append("keepMine")
        guard !keepMineResults.isEmpty else { throw VaultStoreError.internalFailure(message: "not scripted") }
        return try keepMineResults.removeFirst().get()
    }
}

enum TestJSON {
    static func string(_ value: [String: Any]) -> String { PageEditFlow.encode(value)! }
    static func loadPage(generation: Int = 1, copies: [String]? = nil, readOnly: Bool = false) -> String {
        var message: [String: Any] = ["type": "loadPage", "pageId": "p", "revision": "r0", "readOnly": readOnly,
                                      "generation": generation, "doc": ["type": "doc", "content": []]]
        if let copies { message["conflictCopies"] = copies }
        return string(message)
    }
    static func ack(_ id: String, _ outcome: String, revision: String? = nil, error: String? = nil, code: String? = nil, file: String? = nil) -> String {
        var message: [String: Any] = ["type": "ack", "requestId": id, "ok": outcome == "applied" || outcome == "merged", "outcome": outcome]
        if let revision { message["revision"] = revision }
        if let error { message["error"] = error }
        if let code { message["code"] = code }
        if let file { message["conflict"] = ["file": file] }
        return string(message)
    }
    static func patch(_ from: String, _ to: String) -> String {
        string(["type": "patch", "pageId": "p", "fromRevision": from, "toRevision": to, "ops": []])
    }
    static func reload() -> String { string(["type": "reload", "reason": "unreadable"]) }
    static func write(_ id: String, base: String = "r0") -> [String: Any] {
        ["type": "write", "requestId": id, "pageId": "p", "baseRevision": base, "blocks": [], "_hostReceivedNs": 1]
    }
}

@MainActor
final class FakeLink: EditorLink {
    private(set) var sent: [[String: Any]] = []
    private(set) var delivered: [[String: Any]] = []
    /// The reply to a message of a type; the default answers a flush with clean and a patch with applied.
    var script: (([String: Any]) async -> Any?)?
    var events: [String] = []

    func deliver(_ messages: [HostMessage]) async throws {
        for message in messages { delivered.append(message.json) }
    }
    func send(_ message: HostMessage) async throws -> Any? {
        let json = message.json
        let type = json["type"] as? String ?? ""
        sent.append(json)
        events.append("send \(type)")
        if let script, let reply = await script(json) { return reply }
        switch type {
        case "flush": return ["requestId": NSNull(), "dirty": false] as [String: Any]
        case "patch": return ["applied": true] as [String: Any]
        default: return nil
        }
    }
    func types() -> [String] { sent.compactMap { $0["type"] as? String } }
    func count(_ type: String) -> Int { types().filter { $0 == type }.count }
}

// MARK: - Tests

@MainActor
final class EditCoordinatorTests: XCTestCase {
    var editing: ScriptedEditing!
    var link: FakeLink!
    var flow: PageEditFlow!
    var statuses: [PageStatusBar.State] = []
    var copies: [[String]] = []
    var confirmations = 0
    var confirmAnswer = false

    override func setUp() async throws {
        editing = ScriptedEditing()
        link = FakeLink()
        statuses = []
        copies = []
        confirmations = 0
        confirmAnswer = false
        var timing = EditTiming()
        timing.replyCap = .milliseconds(400)
        timing.writeWait = .milliseconds(600)
        timing.copyWait = .milliseconds(300)
        flow = PageEditFlow(pageID: "p", editing: editing, link: link, timing: timing)
        flow.setStatus = { [unowned self] state, list in statuses.append(state); copies.append(list) }
        flow.confirmDiscard = { [unowned self] in confirmations += 1; return confirmAnswer }
        try await flow.start(leading: [.mirror(pages: [])])
    }

    func waitFor(_ description: String, timeout: Double = 2, _ condition: @MainActor () async -> Bool) async {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if await condition() { return }
            try? await Task.sleep(for: .milliseconds(5))
        }
        XCTFail("timed out: \(description)")
    }

    func log() async -> [String] { await editing.log }

    /// Drives the flow into the conflicted state with the copy "p (conflict).md".
    func makeConflicted(copyCurrent: Bool) async {
        await editing.setWrites([[TestJSON.ack("w1", "conflict", file: "p (conflict).md")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("conflicted") { self.flow.state == .conflicted }
        await waitFor("conflict ack") { self.link.count("ack") == 1 }
        if copyCurrent {
            let reply = await flow.handleConflictState(["doc": ["type": "doc", "content": []]])
            XCTAssertEqual(reply["ok"] as? Bool, true)
        }
    }

    // EP-SW-OP-01 open page calls load(), sends the mirror, then loadPage and starts idle
    func testSWOP01OpenPageLoadsThenSendsMirrorThenLoadPage() async {
        XCTAssertEqual(link.delivered.compactMap { $0["type"] as? String }, ["mirror", "loadPage"])
        XCTAssertEqual(link.delivered.last?["generation"] as? Int, 1)
        let log = await log()
        XCTAssertEqual(log, ["load"])
        XCTAssertEqual(flow.state, .idle)
        XCTAssertEqual(statuses.last, .saved)
    }

    // EP-SW-01 idle+write message starts the write call
    func testSW01WriteMessageStartsTheWriteCall() async {
        let gate = Gate()
        await editing.setWriteGate(gate)
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("write call") { await self.log().contains("write") }
        XCTAssertEqual(flow.state, .writing)
        XCTAssertEqual(statuses.last, .saving)
        XCTAssertEqual(link.count("ack"), 0)
        gate.open()
        await waitFor("ack") { self.link.count("ack") == 1 }
    }

    // EP-SW-02 writing+write message is impossible: one write in flight (queued FIFO behind the running call)
    func testSW02SecondWriteIsQueuedBehindTheRunningCall() async {
        let gate = Gate()
        await editing.setWriteGate(gate)
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")], [TestJSON.ack("w2", "applied", revision: "r2")]])
        flow.handleWrite(TestJSON.write("w1"))
        flow.handleWrite(TestJSON.write("w2", base: "r1"))
        await waitFor("first call") { await self.log().filter { $0 == "write" }.count == 1 }
        try? await Task.sleep(for: .milliseconds(50))
        let writeCalls = await log().filter { $0 == "write" }.count
        XCTAssertEqual(writeCalls, 1)
        gate.open()
        await waitFor("both acks") { self.link.count("ack") == 2 }
        XCTAssertEqual(link.sent.compactMap { $0["requestId"] as? String }, ["w1", "w2"])
    }

    // EP-SW-03 patch-pending+write message a write supersedes or confirms the pending patch
    func testSW03WriteWhilePatchPendingIsCalledAndTheLateReplyIsIgnored() async {
        let release = Gate()
        link.script = { json in
            if json["type"] as? String == "patch" { await release.wait(); return ["applied": true] }
            return nil
        }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1")])
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r2")]])
        flow.changeEvent()
        await waitFor("patch sent") { self.link.count("patch") == 1 }
        XCTAssertEqual(flow.state, .patchPending)
        flow.handleWrite(TestJSON.write("w1", base: "r1"))
        await waitFor("write called while the patch reply is pending") { await self.log().contains("write") }
        XCTAssertEqual(flow.state, .writing)
        XCTAssertEqual(link.count("ack"), 0, "the ack waits for the patch receive to return")
        release.open()
        await waitFor("ack") { self.link.count("ack") == 1 }
        await waitFor("idle") { self.flow.state == .idle }
        let results = await editing.patchResults
        XCTAssertTrue(results.isEmpty, "the late reply is ignored")
        XCTAssertEqual(link.types().suffix(2), ["patch", "ack"])
    }

    // EP-SW-04 conflicted+write message is impossible: the call is made and the session refuses it
    func testSW04WriteWhileConflictedIsStillCalledAndAckedRejected() async {
        await makeConflicted(copyCurrent: true)
        await editing.setWrites([[TestJSON.ack("w2", "rejected", error: "conflicted", code: "invalid")]])
        flow.handleWrite(TestJSON.write("w2"))
        await waitFor("rejected ack") { self.link.count("ack") == 2 }
        XCTAssertEqual(link.sent.last?["outcome"] as? String, "rejected")
        XCTAssertEqual(flow.state, .conflicted)
    }

    // EP-SW-05 no call outstanding: nothing is sent without a write call
    func testSW05NothingIsSentWithoutACall() async {
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertTrue(link.sent.isEmpty)
        XCTAssertEqual(flow.state, .idle)
    }

    // EP-SW-06 writing+write returns applied delivers the applied ack and settles
    func testSW06AppliedDeliversTheAckAndSettlesOnce() async {
        let gate = Gate()
        await editing.setWriteGate(gate)
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("write call") { await self.log().contains("write") }
        flow.changeEvent()
        flow.changeEvent()
        let early = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(early, 0, "a change event during the write is held")
        gate.open()
        await waitFor("settled") { await self.log().filter { $0 == "externalChange" }.count == 1 }
        XCTAssertEqual(link.sent.first?["outcome"] as? String, "applied")
        XCTAssertEqual(link.sent.first?["revision"] as? String, "r1")
        XCTAssertEqual(statuses.last, .saved)
        XCTAssertEqual(flow.state, .idle)
        let log = await log()
        XCTAssertEqual(log.suffix(2), ["write", "externalChange"])
    }

    // EP-SW-07 writing+write returns merged delivers the merged ack and then the patch
    func testSW07MergedDeliversTheAckThenThePatch() async {
        let ackReceive = Gate()
        link.script = { json in
            if json["type"] as? String == "ack" { await ackReceive.wait() }
            return nil
        }
        await editing.setWrites([[TestJSON.ack("w1", "merged", revision: "rin"), TestJSON.patch("rin", "rm")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("ack sent") { self.link.count("ack") == 1 }
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(link.count("patch"), 0, "the patch waits for the ack's receive to return")
        ackReceive.open()
        await waitFor("patch sent") { self.link.count("patch") == 1 }
        await waitFor("patch confirmed") { await self.editing.patchResults.count == 1 }
        let results = await editing.patchResults
        XCTAssertEqual(results.first?.0, "rm")
        XCTAssertEqual(results.first?.1, true)
        XCTAssertEqual(link.types().filter { $0 == "ack" || $0 == "patch" }, ["ack", "patch"])
        await waitFor("idle") { self.flow.state == .idle }
    }

    // EP-SW-07 (second message is reload) goes through the flush-then-load path
    func testSW07MergedThenReloadFlushesAndLoads() async {
        await editing.setLoads([TestJSON.loadPage(generation: 2)])
        await editing.setWrites([[TestJSON.ack("w1", "merged", revision: "rin"), TestJSON.reload()]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("reload loaded") { self.link.count("loadPage") == 1 }
        XCTAssertEqual(link.types().filter { $0 != "mirror" }, ["ack", "flush", "loadPage"])
        XCTAssertEqual(link.sent.last?["generation"] as? Int, 2)
    }

    // EP-SW-08 writing+write returns conflict delivers the conflict ack and shows the banner
    func testSW08ConflictShowsTheBannerAndSendsNoLoadPage() async {
        await makeConflicted(copyCurrent: false)
        XCTAssertEqual(link.sent.first?["outcome"] as? String, "conflict")
        XCTAssertEqual(statuses.last, .conflict)
        XCTAssertEqual(copies.last, ["p (conflict).md"])
        XCTAssertEqual(link.count("loadPage"), 0)
        XCTAssertFalse(flow.copyCurrent)
    }

    // EP-SW-09 writing+write returns rejected delivers the rejected ack, shows the error and cancels a pending leave
    func testSW09RejectedShowsTheErrorAndCancelsTheLeave() async {
        link.script = { json in
            json["type"] as? String == "flush" ? ["requestId": "w1", "dirty": true] as [String: Any] : nil
        }
        await editing.setWrites([[TestJSON.ack("w1", "rejected", error: "lock timed out", code: "lock_timeout")]])
        let leave = Task { await self.flow.leave(.pageSwitch) }
        await waitFor("flush") { self.link.count("flush") == 1 }
        flow.handleWrite(TestJSON.write("w1"))
        let result = await leave.value
        XCTAssertEqual(result, .cancelled("lock timed out"))
        XCTAssertEqual(statuses.last, .error("lock timed out"))
        XCTAssertEqual(link.sent.first(where: { $0["type"] as? String == "ack" })?["code"] as? String, "lock_timeout")
        XCTAssertEqual(flow.state, .idle)
    }

    // EP-SW-10 late patch reply is ignored (idle, writing, conflicted)
    func testSW10LatePatchReplyIsIgnoredWhileConflicted() async {
        let release = Gate()
        link.script = { json in
            if json["type"] as? String == "patch" { await release.wait(); return ["applied": false, "reason": "stale"] }
            return nil
        }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1")])
        flow.changeEvent()
        await waitFor("patch sent") { self.link.count("patch") == 1 }
        await editing.setWrites([[TestJSON.ack("w1", "conflict", file: "c.md")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("conflicted") { self.flow.state == .conflicted }
        release.open()
        try? await Task.sleep(for: .milliseconds(80))
        let results = await editing.patchResults
        XCTAssertTrue(results.isEmpty)
        XCTAssertEqual(link.count("flush"), 0, "the stale reason is not acted on")
        XCTAssertEqual(flow.state, .conflicted)
    }

    // EP-SW-11 patch-pending+patch reply(applied) confirms the patch and settles
    func testSW11AppliedConfirmsAndSettles() async {
        await editing.setExternalChanges([TestJSON.patch("r0", "r1"), TestJSON.patch("r1", "r2"), nil])
        flow.changeEvent()
        await waitFor("both patches") { self.link.count("patch") == 2 }
        await waitFor("settled") { await self.editing.patchResults.count == 2 }
        let results = await editing.patchResults
        XCTAssertEqual(results.map { $0.0 }, ["r1", "r2"])
        XCTAssertEqual(results.map { $0.1 }, [true, true])
        let calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 3)
        XCTAssertEqual(flow.state, .idle)
    }

    // EP-SW-12 patch-pending+patch reply(inflight) does not retry
    func testSW12InflightDoesNotRetry() async {
        link.script = { json in json["type"] as? String == "patch" ? ["applied": false, "reason": "inflight"] as [String: Any] : nil }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1")])
        flow.changeEvent()
        await waitFor("refused") { await self.editing.patchResults.count == 1 }
        try? await Task.sleep(for: .milliseconds(50))
        let results = await editing.patchResults
        XCTAssertEqual(results.first?.1, false)
        let calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 1)
        XCTAssertEqual(link.count("flush"), 0)
        XCTAssertEqual(flow.state, .idle)
    }

    // EP-SW-13 patch-pending+patch reply(composing) waits for the resync; EP-SW-23 the resync retries
    func testSW13ComposingWaitsAndSW23ResyncRetries() async {
        link.script = { json in json["type"] as? String == "patch" ? ["applied": false, "reason": "composing"] as [String: Any] : nil }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1"), TestJSON.patch("r0", "r1")])
        flow.changeEvent()
        await waitFor("refused") { await self.editing.patchResults.count == 1 }
        try? await Task.sleep(for: .milliseconds(50))
        var calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 1, "nothing is retried by timer")
        XCTAssertEqual(flow.state, .idle)
        flow.handleResync()
        await waitFor("second patch") { self.link.count("patch") == 2 }
        calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 2)
    }

    // EP-SW-14 patch-pending+patch reply(stale) flushes and reloads a clean editor
    func testSW14StaleFlushesAndReloadsWhenClean() async {
        link.script = { json in json["type"] as? String == "patch" ? ["applied": false, "reason": "stale"] as [String: Any] : nil }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1")])
        await editing.setLoads([TestJSON.loadPage(generation: 3)])
        flow.changeEvent()
        await waitFor("reloaded") { self.link.count("loadPage") == 1 }
        XCTAssertEqual(link.types().filter { $0 != "mirror" }, ["patch", "flush", "loadPage"])
        XCTAssertEqual(link.sent.last?["generation"] as? Int, 3)
        let results = await editing.patchResults
        XCTAssertEqual(results.first?.1, false)
    }

    func testSW14StaleWithDirtyEditorWaitsForTheWriteThenReloads() async {
        link.script = { json in
            switch json["type"] as? String {
            case "patch": return ["applied": false, "reason": "stale"] as [String: Any]
            case "flush": return ["requestId": "w1", "dirty": true] as [String: Any]
            default: return nil
            }
        }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1")])
        flow.changeEvent()
        await waitFor("flush") { self.link.count("flush") == 1 }
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(link.count("loadPage"), 0, "a dirty editor is not reloaded")
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        link.script = nil
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("reloaded after the outcome") { self.link.count("loadPage") == 1 }
    }

    // EP-SW-15 patch-pending+patch reply(dirty_target) waits for the editor's commit
    func testSW15DirtyTargetWaitsForTheCommit() async {
        link.script = { json in json["type"] as? String == "patch" ? ["applied": false, "reason": "dirty_target"] as [String: Any] : nil }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1")])
        flow.changeEvent()
        await waitFor("refused") { await self.editing.patchResults.count == 1 }
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(link.count("flush"), 0)
        XCTAssertEqual(flow.state, .idle)
        await editing.setWrites([[TestJSON.ack("w1", "merged", revision: "rin"), TestJSON.patch("rin", "rm")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("merged patch") { self.link.count("patch") == 2 }
    }

    // EP-SW-16 not conflicted+conflictState is impossible: not_conflicted, no vault call
    func testSW16ConflictStateWithoutConflictIsRefused() async {
        let reply = await flow.handleConflictState(["doc": ["type": "doc", "content": []]])
        XCTAssertEqual(reply["ok"] as? Bool, false)
        XCTAssertEqual(reply["error"] as? String, "not_conflicted")
        let log = await log()
        XCTAssertFalse(log.contains("refresh"))
    }

    // EP-SW-17 conflicted+conflictState rewrites the copy from the whole doc and enables the resolutions
    func testSW17ConflictStateRewritesTheCopy() async {
        await makeConflicted(copyCurrent: false)
        let doc: [String: Any] = ["type": "doc", "content": [["type": "paragraph"]]]
        let reply = await flow.handleConflictState(["doc": doc])
        XCTAssertEqual(reply["ok"] as? Bool, true)
        XCTAssertEqual(reply["file"] as? String, "p (conflict).md")
        let refreshed = await editing.refreshed
        XCTAssertEqual(refreshed.first?.0, "p (conflict).md")
        XCTAssertEqual(refreshed.first?.1, PageEditFlow.encode(doc))
        XCTAssertTrue(flow.copyCurrent)
        XCTAssertEqual(flow.state, .conflicted)
    }

    func testSW17FailedRewriteKeepsTheResolutionsDisabled() async {
        await makeConflicted(copyCurrent: false)
        await editing.setRefresh(.failure(.io(path: "p (conflict).md", message: "disk")))
        let reply = await flow.handleConflictState(["doc": ["type": "doc", "content": []]])
        XCTAssertEqual(reply["ok"] as? Bool, false)
        XCTAssertFalse(flow.copyCurrent)
        XCTAssertEqual(statuses.last, .error("The copy could not be updated."))
        let result = await flow.keepMine()
        XCTAssertEqual(result, .copyNotCurrent)
        let log = await log()
        XCTAssertFalse(log.contains("keepMine"))
    }

    // EP-SW-18 idle+own change event own change does not reload
    func testSW18OwnChangeSendsNothing() async {
        await editing.setExternalChanges([nil])
        let before = link.sent.count
        flow.changeEvent()
        await waitFor("external_change called") { await self.log().contains("externalChange") }
        try? await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(link.sent.count, before)
        XCTAssertEqual(link.count("loadPage"), 0)
        XCTAssertEqual(flow.state, .idle)
    }

    // EP-SW-19 / SW-22 conflicted+own or external change event is ignored
    func testSW19AndSW22ChangeEventsAreSuppressedWhileConflicted() async {
        await makeConflicted(copyCurrent: true)
        await editing.setExternalChanges([TestJSON.patch("r0", "r1")])
        flow.changeEvent()
        try? await Task.sleep(for: .milliseconds(50))
        let calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 0)
        XCTAssertEqual(link.count("patch"), 0)
        XCTAssertEqual(flow.state, .conflicted)
    }

    // EP-SW-20 idle+external change event external change becomes a patch; a reload flushes first
    func testSW20ExternalChangeBecomesAPatch() async {
        await editing.setExternalChanges([TestJSON.patch("r0", "r1"), nil])
        flow.changeEvent()
        await waitFor("patch") { self.link.count("patch") == 1 }
        XCTAssertEqual(link.sent.last?["toRevision"] as? String, "r1")
    }

    func testSW20ReloadMessageFlushesThenLoadsWhenClean() async {
        await editing.setExternalChanges([TestJSON.reload()])
        await editing.setLoads([TestJSON.loadPage(generation: 1), TestJSON.loadPage(generation: 2)])
        flow.changeEvent()
        await waitFor("loadPage") { self.link.count("loadPage") == 1 }
        XCTAssertEqual(link.types().filter { $0 != "mirror" }, ["flush", "loadPage"])
    }

    func testSW20ReloadMessageWaitsForADirtyEditorsWrite() async {
        link.script = { json in json["type"] as? String == "flush" ? ["requestId": "w1", "dirty": true] as [String: Any] : nil }
        await editing.setExternalChanges([TestJSON.reload()])
        await editing.setLoads([TestJSON.loadPage(generation: 1), TestJSON.loadPage(generation: 2)])
        flow.changeEvent()
        await waitFor("flush") { self.link.count("flush") == 1 }
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(link.count("loadPage"), 0)
        link.script = nil
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("reload after the outcome") { self.link.count("loadPage") == 1 }
    }

    // EP-SW-21 writing/patch-pending+external change event held until the call or patch completes
    func testSW21ChangeEventWhilePatchPendingIsHeld() async {
        let release = Gate()
        link.script = { json in
            if json["type"] as? String == "patch" { await release.wait(); return ["applied": true] }
            return nil
        }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1"), nil])
        flow.changeEvent()
        await waitFor("patch sent") { self.link.count("patch") == 1 }
        flow.changeEvent()
        try? await Task.sleep(for: .milliseconds(50))
        var calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 1)
        release.open()
        await waitFor("settled") { await self.log().filter { $0 == "externalChange" }.count == 2 }
        calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 2)
        XCTAssertEqual(link.count("patch"), 1, "a single patch is ever outstanding")
    }

    // EP-SW-24 writing+resync held; EP-SW-25 conflicted+resync ignored
    func testSW24ResyncWhileWritingIsHeld() async {
        let gate = Gate()
        await editing.setWriteGate(gate)
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("write call") { await self.log().contains("write") }
        flow.handleResync()
        try? await Task.sleep(for: .milliseconds(30))
        var calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 0)
        gate.open()
        await waitFor("settled") { await self.log().contains("externalChange") }
        calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 1)
    }

    func testSW25ResyncWhileConflictedIsIgnored() async {
        await makeConflicted(copyCurrent: true)
        flow.handleResync()
        try? await Task.sleep(for: .milliseconds(50))
        let calls = await log().filter { $0 == "externalChange" }.count
        XCTAssertEqual(calls, 0)
    }

    // EP-SW-26 open page is impossible: a new flow serves the open request and the old one is left by the leave protocol
    func testSW26AnotherFlowServesAnotherPage() async throws {
        let other = PageEditFlow(pageID: "q", editing: ScriptedEditing(), link: FakeLink())
        try await other.start(leading: [])
        XCTAssertEqual(other.state, .idle)
        XCTAssertEqual(flow.state, .idle)
    }

    // EP-SW-27 idle+page switch / window close flushes and leaves only when clean
    func testSW27CleanPageLeavesAfterOneFlush() async {
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(link.count("flush"), 1)
    }

    func testSW27DirtyPageWaitsForTheWriteThenFlushesAgain() async {
        var flushes = 0
        link.script = { [unowned self] json in
            guard json["type"] as? String == "flush" else { return nil }
            flushes += 1
            if flushes == 1 {
                // the editor commits at once: the write follows the reply
                Task { @MainActor in self.flow.handleWrite(TestJSON.write("w1")) }
                return ["requestId": "w1", "dirty": true] as [String: Any]
            }
            return ["requestId": NSNull(), "dirty": false] as [String: Any]
        }
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        let result = await flow.leave(.windowClose)
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(link.types().filter { $0 != "mirror" }, ["flush", "ack", "flush"])
    }

    func testSW27ConflictOutcomeCancelsAPageSwitchAndShowsTheBanner() async {
        link.script = { [unowned self] json in
            guard json["type"] as? String == "flush" else { return nil }
            Task { @MainActor in self.flow.handleWrite(TestJSON.write("w1")) }
            return ["requestId": "w1", "dirty": true] as [String: Any]
        }
        await editing.setWrites([[TestJSON.ack("w1", "conflict", file: "p (conflict).md")]])
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .cancelled("conflict"))
        XCTAssertEqual(statuses.last, .conflict)
    }

    // EP-SW-28 writing+page switch / window close / quit waits for the write, then flushes
    func testSW28LeaveWaitsForTheRunningWrite() async {
        let gate = Gate()
        await editing.setWriteGate(gate)
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("write call") { await self.log().contains("write") }
        let leave = Task { await self.flow.leave(.quit) }
        try? await Task.sleep(for: .milliseconds(60))
        XCTAssertEqual(link.count("flush"), 0)
        gate.open()
        let result = await leave.value
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(link.types().filter { $0 != "mirror" }, ["ack", "flush"])
    }

    func testSW28MergedOutcomeDeliversItsPatchBeforeTheNextFlush() async {
        let gate = Gate()
        await editing.setWriteGate(gate)
        await editing.setWrites([[TestJSON.ack("w1", "merged", revision: "rin"), TestJSON.patch("rin", "rm")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("write call") { await self.log().contains("write") }
        let leave = Task { await self.flow.leave(.windowClose) }
        gate.open()
        let result = await leave.value
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(link.types().filter { $0 != "mirror" }, ["ack", "patch", "flush"])
    }

    // EP-SW-29 patch-pending+page switch / window close / quit waits for the patch reply, then flushes
    func testSW29LeaveWaitsForThePatchReply() async {
        let release = Gate()
        link.script = { json in
            if json["type"] as? String == "patch" { await release.wait(); return ["applied": true] }
            return nil
        }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1"), nil])
        flow.changeEvent()
        await waitFor("patch sent") { self.link.count("patch") == 1 }
        let leave = Task { await self.flow.leave(.pageSwitch) }
        try? await Task.sleep(for: .milliseconds(60))
        XCTAssertEqual(link.count("flush"), 0)
        release.open()
        let result = await leave.value
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(link.types().filter { $0 != "mirror" }, ["patch", "flush"])
    }

    func testSW29MissingPatchReplyCountsAsStale() async {
        let never = Gate()
        link.script = { json in
            if json["type"] as? String == "patch" { await never.wait() }
            return nil
        }
        await editing.setExternalChanges([TestJSON.patch("r0", "r1")])
        flow.changeEvent()
        await waitFor("patch sent") { self.link.count("patch") == 1 }
        await waitFor("capped") { await self.editing.patchResults.count == 1 }
        let results = await editing.patchResults
        XCTAssertEqual(results.first?.1, false)
        never.open()
    }

    // EP-SW-30 conflicted+page switch / window close / quit leaves once the copy is current
    func testSW30ConflictedLeavesWithoutAFlushWhenTheCopyIsCurrent() async {
        await makeConflicted(copyCurrent: true)
        let flushes = link.count("flush")
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(link.count("flush"), flushes)
    }

    func testSW30ConflictedWaitsForTheOwedCopy() async {
        await makeConflicted(copyCurrent: false)
        link.script = { [unowned self] json in
            guard json["type"] as? String == "flush" else { return nil }
            // the editor sends the owed conflictState when it is flushed
            Task { @MainActor in _ = await self.flow.handleConflictState(["doc": ["type": "doc", "content": []]]) }
            return ["requestId": NSNull(), "dirty": true] as [String: Any]
        }
        let result = await flow.leave(.windowClose)
        XCTAssertEqual(result, .proceed)
        XCTAssertTrue(flow.copyCurrent)
    }

    func testSW30ConflictedCancelsWhenTheCopyCannotBeRefreshed() async {
        await makeConflicted(copyCurrent: false)
        link.script = { [unowned self] json in
            guard json["type"] as? String == "flush" else { return nil }
            Task { @MainActor in _ = await self.flow.handleConflictState(["doc": ["type": "doc", "content": []]]) }
            return ["requestId": NSNull(), "dirty": true] as [String: Any]
        }
        await editing.setRefresh(.failure(.io(path: "c", message: "disk")))
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .cancelled("copy_not_current"))
    }

    // EP-SW-31 idle+quit proceeds on a conflict once the copy is written, and a rejection cancels it
    func testSW31QuitProceedsOnAConflictOnceTheCopyIsCurrent() async {
        link.script = { [unowned self] json in
            switch json["type"] as? String {
            case "flush" where self.link.count("ack") == 0:
                Task { @MainActor in self.flow.handleWrite(TestJSON.write("w1")) }
                return ["requestId": "w1", "dirty": true] as [String: Any]
            case "flush":
                return ["requestId": NSNull(), "dirty": true] as [String: Any]
            case "ack":
                // the editor answers the conflict ack with conflictState
                Task { @MainActor in _ = await self.flow.handleConflictState(["doc": ["type": "doc", "content": []]]) }
                return nil
            default: return nil
            }
        }
        await editing.setWrites([[TestJSON.ack("w1", "conflict", file: "p (conflict).md")]])
        let result = await flow.leave(.quit)
        XCTAssertEqual(result, .proceed)
        XCTAssertTrue(flow.copyCurrent)
    }

    func testSW31QuitIsCancelledByARejection() async {
        link.script = { [unowned self] json in
            guard json["type"] as? String == "flush" else { return nil }
            Task { @MainActor in self.flow.handleWrite(TestJSON.write("w1")) }
            return ["requestId": "w1", "dirty": true] as [String: Any]
        }
        await editing.setWrites([[TestJSON.ack("w1", "rejected", error: "read only", code: "read_only")]])
        let result = await flow.leave(.quit)
        XCTAssertEqual(result, .cancelled("read only"))
    }

    // CP-9 a flush that keeps saying dirty with no id and no outstanding work cannot be settled
    func testLeaveStuckFlushCancels() async {
        link.script = { json in json["type"] as? String == "flush" ? ["requestId": NSNull(), "dirty": true] as [String: Any] : nil }
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .cancelled("flush_stuck"))
    }

    func testLeaveRoundsAreCapped() async {
        var n = 0
        link.script = { [unowned self] json in
            guard json["type"] as? String == "flush" else { return nil }
            n += 1
            let id = "w\(n)"
            Task { @MainActor in self.flow.handleWrite(TestJSON.write(id)) }
            return ["requestId": id, "dirty": true] as [String: Any]
        }
        await editing.setWrites((1 ... 30).map { [TestJSON.ack("w\($0)", "applied", revision: "r\($0)")] })
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .cancelled("flush_unsettled"))
        XCTAssertEqual(n, 20)
    }

    // CP-11 the second leave of a page that cannot be saved offers to discard the edits
    func testSecondLeaveOfAnUnsavablePageAsksToDiscard() async {
        link.script = { [unowned self] json in
            guard json["type"] as? String == "flush" else { return nil }
            Task { @MainActor in self.flow.handleWrite(TestJSON.write("w\(self.link.count("flush"))")) }
            return ["requestId": "w\(self.link.count("flush"))", "dirty": true] as [String: Any]
        }
        await editing.setWrites((1 ... 4).map { [TestJSON.ack("w\($0)", "rejected", error: "invalid", code: "invalid")] })
        let first = await flow.leave(.pageSwitch)
        XCTAssertEqual(first, .cancelled("invalid"))
        XCTAssertEqual(confirmations, 0, "the first request is always cancelled")
        confirmAnswer = false
        let second = await flow.leave(.pageSwitch)
        XCTAssertEqual(second, .cancelled("invalid"))
        XCTAssertEqual(confirmations, 1)
        confirmAnswer = true
        let third = await flow.leave(.pageSwitch)
        XCTAssertEqual(third, .discarded)
        XCTAssertEqual(confirmations, 2)
    }

    // Leaving with a command pending: the leave also waits for the command batches of the page host

    /// A drain that answers with `answers` in turn and counts its calls.
    private func scriptDrain(_ answers: [CommandDrain], gate: Gate? = nil) -> () -> Int {
        var calls = 0
        flow.drainCommands = { _ in
            calls += 1
            if calls == 1, let gate { await gate.wait() }
            return answers[min(calls, answers.count) - 1]
        }
        return { calls }
    }

    func testPendingCommandBatchDelaysTheLeaveAndTheEditorIsFlushedAgain() async {
        let gate = Gate()
        let calls = scriptDrain([CommandDrain(waited: true, standing: nil), CommandDrain()], gate: gate)
        var result: PageEditFlow.LeaveResult?
        let leave = Task { @MainActor in result = await self.flow.leave(.quit) }
        await waitFor("the drain started") { calls() == 1 }
        try? await Task.sleep(for: .milliseconds(60))
        XCTAssertNil(result, "the leave completed while a command batch was pending")
        gate.open()
        await leave.value
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(calls(), 2)
        XCTAssertEqual(link.count("flush"), 2, "the editor is flushed again after the wait")
    }

    func testRefusedCommandBatchCancelsTheLeaveWithTheErrorInTheStatusBar() async {
        _ = scriptDrain([CommandDrain(waited: true, refusal: "The vault is locked.", standing: "The vault is locked.")])
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .cancelled("The vault is locked."))
        XCTAssertEqual(statuses.last, .error("The vault is locked."))
        XCTAssertEqual(confirmations, 0, "the first request is always cancelled")
    }

    func testSecondLeaveWhileTheRefusalStandsAsksToDiscard() async {
        let refused = CommandDrain(waited: true, refusal: "Refused.", standing: "Refused.")
        let standing = CommandDrain(waited: false, refusal: nil, standing: "Refused.")
        _ = scriptDrain([refused, standing, standing, CommandDrain()])
        let first = await flow.leave(.windowClose)
        XCTAssertEqual(first, .cancelled("Refused."))
        confirmAnswer = false
        let second = await flow.leave(.windowClose)
        XCTAssertEqual(second, .cancelled("Refused."))
        XCTAssertEqual(confirmations, 1)
        confirmAnswer = true
        let third = await flow.leave(.windowClose)
        XCTAssertEqual(third, .discarded)
        XCTAssertEqual(confirmations, 2)
        let fourth = await flow.leave(.windowClose)
        XCTAssertEqual(fourth, .proceed)
        XCTAssertEqual(confirmations, 2, "a discarded refusal is not asked again")
    }

    func testALaterSuccessfulBatchEndsTheStandingRefusal() async {
        let refused = CommandDrain(waited: true, refusal: "Refused.", standing: "Refused.")
        _ = scriptDrain([refused, CommandDrain()])
        let first = await flow.leave(.pageSwitch)
        XCTAssertEqual(first, .cancelled("Refused."))
        let second = await flow.leave(.pageSwitch)
        XCTAssertEqual(second, .proceed)
        XCTAssertEqual(confirmations, 0)
    }

    func testCleanLeaveWithNoPendingBatchProceedsAfterOneFlushAndOneDrain() async {
        let calls = scriptDrain([CommandDrain()])
        let result = await flow.leave(.quit)
        XCTAssertEqual(result, .proceed)
        XCTAssertEqual(calls(), 1)
        XCTAssertEqual(link.count("flush"), 1)
    }

    func testCommandBatchThatDoesNotFinishCancelsTheLeaveAsUnsettled() async {
        _ = scriptDrain([CommandDrain(waited: true, timedOut: true)])
        let result = await flow.leave(.pageSwitch)
        XCTAssertEqual(result, .cancelled("flush_unsettled"))
    }

    func testConflictedPageLeavesOnlyAfterItsCommandBatchesFinished() async {
        await makeConflicted(copyCurrent: true)
        let gate = Gate()
        let calls = scriptDrain([CommandDrain(waited: true), CommandDrain()], gate: gate)
        var result: PageEditFlow.LeaveResult?
        let leave = Task { @MainActor in result = await self.flow.leave(.quit) }
        await waitFor("the drain started") { calls() == 1 }
        try? await Task.sleep(for: .milliseconds(60))
        XCTAssertNil(result)
        gate.open()
        await leave.value
        XCTAssertEqual(result, .proceed)
    }

    // EP-SW-32 idle/writing/patch-pending+Keep mine / Use the file's version is impossible: NotConflicted
    func testSW32ResolutionsWithoutConflictAreRefused() async {
        let keep = await flow.keepMine()
        let use = await flow.useFile()
        XCTAssertEqual(keep, .notConflicted)
        XCTAssertEqual(use, .notConflicted)
        XCTAssertTrue(link.sent.isEmpty)
        let log = await log()
        XCTAssertEqual(log, ["load"])
    }

    // EP-SW-33 conflicted+Keep mine writes the copy and reloads the editor
    func testSW33KeepMineReloadsTheEditor() async {
        await makeConflicted(copyCurrent: true)
        await editing.setKeepMine([.success(TestJSON.loadPage(generation: 4, copies: []))])
        let result = await flow.keepMine()
        XCTAssertEqual(result, .reloaded)
        XCTAssertEqual(link.sent.last?["type"] as? String, "loadPage")
        XCTAssertEqual(link.sent.last?["generation"] as? Int, 4)
        XCTAssertEqual(flow.state, .idle)
        XCTAssertEqual(statuses.last, .saved)
    }

    func testSW33KeepMineThatFailsStaysConflicted() async {
        await makeConflicted(copyCurrent: true)
        await editing.setKeepMine([.failure(.writeRefused(message: "conflict again"))])
        let result = await flow.keepMine()
        guard case .failed = result else { return XCTFail("expected failure, got \(result)") }
        XCTAssertEqual(flow.state, .conflicted)
        XCTAssertEqual(link.count("loadPage"), 0)
    }

    // EP-SW-34 conflicted+Use the file's version reloads the file and keeps the copy
    func testSW34UseFileLoadsAndListsTheCopy() async {
        await makeConflicted(copyCurrent: true)
        await editing.setLoads([TestJSON.loadPage(generation: 5, copies: ["p (conflict).md"])])
        let result = await flow.useFile()
        XCTAssertEqual(result, .reloaded)
        XCTAssertEqual(link.sent.last?["conflictCopies"] as? [String], ["p (conflict).md"])
        XCTAssertEqual(copies.last, ["p (conflict).md"])
        XCTAssertEqual(flow.state, .idle)
    }

    func testSW34UseFileBeforeTheCopyIsCurrentOnlyAsksTheEditorToResend() async {
        await makeConflicted(copyCurrent: false)
        let result = await flow.useFile()
        XCTAssertEqual(result, .copyNotCurrent)
        let log = await log()
        XCTAssertEqual(log.filter { $0 == "load" }.count, 1, "no reload before the copy is rewritten")
    }

    // EP-SW-35 idle+Retry resends through flush
    func testSW35RetryFlushesAfterARejection() async {
        await editing.setWrites([[TestJSON.ack("w1", "rejected", error: "lock timed out", code: "lock_timeout")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("error") { self.statuses.last == .error("lock timed out") }
        await flow.retry()
        XCTAssertEqual(link.count("flush"), 1)
        XCTAssertEqual(statuses.last, .saved, "a clean editor means nothing is left to save")
    }

    func testSW35RetryWithoutAnErrorIsANoOp() async {
        await flow.retry()
        XCTAssertEqual(link.count("flush"), 0)
    }

    // EP-SW-36 writing/patch-pending+Retry ignored while busy
    func testSW36RetryWhileWritingIsIgnored() async {
        await editing.setWrites([[TestJSON.ack("w1", "rejected", error: "io", code: "io")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("error") { self.statuses.last == .error("io") }
        let gate = Gate()
        await editing.setWriteGate(gate)
        await editing.setWrites([[TestJSON.ack("w2", "applied", revision: "r1")]])
        flow.handleWrite(TestJSON.write("w2"))
        await waitFor("second write call") { await self.log().filter { $0 == "write" }.count == 2 }
        await flow.retry()
        XCTAssertEqual(link.count("flush"), 0)
        gate.open()
        await waitFor("done") { self.flow.state == .idle }
    }

    // EP-SW-37 conflicted+Retry is impossible: ignored
    func testSW37RetryWhileConflictedIsIgnored() async {
        await makeConflicted(copyCurrent: true)
        let sent = link.sent.count
        await flow.retry()
        XCTAssertEqual(link.sent.count, sent)
        XCTAssertEqual(flow.state, .conflicted)
    }

    // A page the core reports read-only is loaded read-only and never written.
    func testReadOnlyPageNeverWrites() async throws {
        let editing = ScriptedEditing()
        await editing.setLoads([TestJSON.loadPage(readOnly: true)])
        let link = FakeLink()
        let readOnly = PageEditFlow(pageID: "p", editing: editing, link: link)
        try await readOnly.start(leading: [])
        XCTAssertEqual(link.delivered.last?["readOnly"] as? Bool, true)
        XCTAssertTrue(readOnly.readOnly)
        readOnly.handleWrite(TestJSON.write("w1"))
        await waitFor("rejected ack") { link.count("ack") == 1 }
        XCTAssertEqual(link.sent.first?["code"] as? String, "read_only")
        let log = await editing.log
        XCTAssertFalse(log.contains("write"))
    }

    // The probe record keeps writes, the exact acks sent, and the patches.
    func testProbeRecordAndAckReplay() async {
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        flow.handleWrite(TestJSON.write("w1"))
        await waitFor("ack") { self.link.count("ack") == 1 }
        await waitFor("idle") { self.flow.state == .idle }
        let record = flow.probeRecord
        XCTAssertEqual((record["writes"] as? [[String: Any]])?.first?["outcome"] as? String, "applied")
        XCTAssertEqual((record["acksSent"] as? [[String: Any]])?.count, 1)
        try? await flow.resendAck(requestId: "w1")
        XCTAssertEqual(link.count("ack"), 2)
        XCTAssertEqual(link.sent[0]["revision"] as? String, link.sent[1]["revision"] as? String)
    }

    // The gate holds the write call and leaves the rest untouched.
    func testWriteGateHoldsTheCall() async {
        await WriteGate.shared.hold()
        await editing.setWrites([[TestJSON.ack("w1", "applied", revision: "r1")]])
        flow.handleWrite(TestJSON.write("w1"))
        try? await Task.sleep(for: .milliseconds(60))
        var log = await log()
        XCTAssertFalse(log.contains("write"))
        await WriteGate.shared.release()
        await waitFor("write after release") { await self.log().contains("write") }
        log = await self.log()
        XCTAssertTrue(log.contains("write"))
    }
}
