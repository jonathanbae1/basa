import Foundation
import os

// The host side of the edit path for the hosted page view (spec/EDIT-PROTOCOL.md, section 7).
//
// `PageEditFlow` is the state machine of one opened page. It talks to the core through `PageEditing` and to the
// editor through `EditorLink`, so the unit tests drive it with scripted fakes and no web view. `EditCoordinator`
// is the page feature that owns the flow of the page on screen and answers the editor's `write`,
// `conflictState` and `resync` messages.
//
// Ordering (O1 to O5 of the protocol):
// - `chain` serialises the sections that call the page session: a write with its ack, the settle step (external
//   change, reload) and the conflict resolutions. A change event during such a section only sets a flag; the
//   settle step runs after it.
// - `lane` serialises everything sent to the editor. A message goes out only after the previous `receive`
//   returned, including the reply to a `patch` or `flush` (CP-13). A patch of an external change waits for its
//   reply outside `chain`, so a write that overtakes the reply is not held back (EP-SW-03).
// - Every call that blocks (the FFI) runs on a detached task, never on the main actor.

/// The ack gate of the probe (CP-12): holds the FFI `write` call so that its outcome is evaluated after
/// whatever the probe does meanwhile. Not held by default.
actor WriteGate {
    static let shared = WriteGate()
    private var held = false
    private var waiters: [CheckedContinuation<Void, Never>] = []
    func hold() { held = true }
    func release() { held = false; waiters.forEach { $0.resume() }; waiters = [] }
    func pass(pageID: String, requestId: String) async {
        if held { await withCheckedContinuation { waiters.append($0) } }
    }
}

/// What the flow needs from the editor's web view.
@MainActor
protocol EditorLink: AnyObject {
    /// Sends the first messages of a load once the bundle has installed `window.basa`.
    func deliver(_ messages: [HostMessage]) async throws
    /// Sends one message and returns what the editor's `receive` returned (the reply of `patch` and `flush`).
    func send(_ message: HostMessage) async throws -> Any?
}

/// The constants of the protocol (section 3.1) and the caps of the leave protocol.
struct EditTiming {
    /// `REPLY_CAP`: how long the reply to a `patch` or a `flush` may take.
    var replyCap: Duration = .seconds(5)
    /// How long a leave waits for the outcome of a write the editor named (the vault lock wait is 10 s).
    var writeWait: Duration = .seconds(30)
    /// How long a leave waits for the conflict copy to be rewritten.
    var copyWait: Duration = .seconds(5)
    /// `LEAVE_ROUNDS`: flush rounds before a leave is cancelled.
    var leaveRounds = 20
    /// Settle iterations for one trigger; each continues only after a patch was applied.
    var settleRounds = 8
}

private let editLog = Logger(subsystem: "dev.basa", category: "edit")

/// Fires a continuation once, from whichever of the event and its timer comes first.
@MainActor
private final class Once {
    private var fired = false
    var timer: Task<Void, Never>?
    func fire(_ body: () -> Void) {
        guard !fired else { return }
        fired = true
        timer?.cancel()
        body()
    }
}

@MainActor
final class PageEditFlow {
    enum State: String { case idle, writing, patchPending, conflicted }
    enum LeaveKind { case pageSwitch, windowClose, quit }
    enum LeaveResult: Equatable {
        case proceed
        /// The edits were dropped on the user's confirmation (CP-11).
        case discarded
        case cancelled(String)
        var allowsLeaving: Bool {
            if case .cancelled = self { return false }
            return true
        }
    }
    enum WriteOutcome: Equatable {
        case applied, merged, conflict
        case rejected(code: String?, message: String)
    }
    enum KeepMineResult: Equatable { case notConflicted, copyNotCurrent, reloaded, failed(String) }
    enum SendResult {
        case reply(Any?)
        case failed(String)
        case timedOut
    }
    private enum FlushReply {
        case clean
        case dirty(String?)
        case unknown
    }

    let pageID: String
    private let editing: any PageEditing
    private let link: any EditorLink
    var timing: EditTiming
    /// Shows the status of the page (`PageStatusBar.setState`).
    var setStatus: (PageStatusBar.State, [String]) -> Void = { _, _ in }
    /// The native "Discard unsaved edits?" confirmation (CP-11).
    var confirmDiscard: () async -> Bool = { false }
    /// Called with the page file's copy name once a conflict is known, and with nil when it is resolved.
    var onConflictChange: (String?) -> Void = { _ in }
    var onAck: (Bool) -> Void = { _ in }
    /// Passes the write on only once the probe's gate allows it.
    var gate: (String, String) async -> Void = { await WriteGate.shared.pass(pageID: $0, requestId: $1) }
    /// Waits for every queued and running command batch of the page host (`CommandBatchQueue.drain`), at most as long
    /// as the duration; a leave waits for them as it waits for a write. The default has none.
    var drainCommands: (Duration) async -> CommandDrain = { _ in CommandDrain() }

    // MARK: State

    private(set) var readOnly = false
    private var closed = false
    private var writing = false
    private var patchTo: String?
    private var conflicted = false
    private(set) var conflictCopy: String?
    private(set) var copyCurrent = false
    private var knownCopies: [String] = []
    private(set) var lastError: String?
    private var statusState: PageStatusBar.State = .saved
    private var recheckOwed = false
    /// The coming reload follows a template fill: its `loadPage` asks the editor to put the caret at the start of the body.
    private var focusAfterReload = false
    private var reloadOwed = false
    private var reloadWaitsForWrite = false
    private var settleActive = false
    /// A leave was cancelled because the page could not be saved (CP-11).
    private var saveFailed = false
    /// The error of the command batch whose refusal cancelled a leave; the next leave asks to discard while the
    /// refusal still stands (CP-11).
    private var commandRefusal: String?

    private var tail: Task<Void, Never>?
    private var laneTail: Task<Void, Never>?
    private var finished: [String: WriteOutcome] = [:]
    private var outcomeWaiters: [String: [(WriteOutcome?) -> Void]] = [:]
    private var idleWaiters: [() -> Void] = []
    private var copyWaiters: [(Bool) -> Void] = []
    private var leaveTask: (kind: LeaveKind, task: Task<LeaveResult, Never>)?

    // The record the probe reads.
    private var writeRecords: [[String: Any]] = []
    /// Where the reader was on the page at the last flush the editor answered; a leave hands it to the shell.
    private(set) var lastView: PageViewState?
    private var ackRecords: [[String: Any]] = []
    private var patchRecords: [[String: Any]] = []

    init(pageID: String, editing: any PageEditing, link: any EditorLink, timing: EditTiming = EditTiming()) {
        self.pageID = pageID
        self.editing = editing
        self.link = link
        self.timing = timing
    }

    var state: State {
        if conflicted { return .conflicted }
        if patchTo != nil { return .patchPending }
        if writing { return .writing }
        return .idle
    }

    // MARK: Opening

    /// Reads the page and delivers `leading` (the mirror, the probe switch), then `loadPage`; the first thing the
    /// flow does, and nothing else runs before it (EP-SW-OP-01). `restore` is where a Back or Forward returns the
    /// reader to; the page is read again from the core all the same, since the file may have changed.
    func start(leading: [HostMessage], restore: PageViewState? = nil, fresh: Bool = false) async throws {
        try await runThrowing { [self] in
            var message = try await loadMessage()
            PageSwitchTrace.mark("coreLoaded", page: pageID)
            apply(loaded: message)
            if let restore { message["restore"] = restore.message }
            if fresh { message["fresh"] = true }
            try await link.deliver(leading + [HostMessage.raw(message)])
            PageSwitchTrace.mark("delivered", page: pageID)
        }
    }

    func close() {
        closed = true
        tail = nil
        for waiter in idleWaiters { waiter() }
        idleWaiters = []
        for (_, waiters) in outcomeWaiters { for waiter in waiters { waiter(nil) } }
        outcomeWaiters = [:]
        for waiter in copyWaiters { waiter(false) }
        copyWaiters = []
    }

    // MARK: Messages of the editor

    /// The editor's `write`. Returns at once; the outcome goes back as `ack` (EP-SW-01, SW-02, SW-03, SW-04).
    func handleWrite(_ body: [String: Any]) {
        enqueue { [self] in await performWrite(body) }
    }

    /// The editor's `conflictState`: rewrites the copy from the whole current doc and answers `{ok, file}` (EP-SW-16, SW-17).
    func handleConflictState(_ body: [String: Any]) async -> [String: Any] {
        await run { [self] in
            guard conflicted, !closed else { return ["ok": false, "error": "not_conflicted"] }
            guard let copy = conflictCopy, let doc = body["doc"], let docJSON = Self.encode(doc) else {
                return ["ok": false, "file": NSNull()]
            }
            let editing = editing
            do {
                try await Self.offMain { try await editing.refreshConflictCopy(copy: copy, docJSON: docJSON) }
            } catch {
                editLog.error("refresh_conflict_copy failed: \(String(describing: error), privacy: .public)")
                show(.error(String(localized: "The copy could not be updated.")))
                return ["ok": false, "file": NSNull()]
            }
            copyCurrent = true
            show(.conflict)
            for waiter in copyWaiters { waiter(true) }
            copyWaiters = []
            return ["ok": true, "file": copy]
        }
    }

    /// The editor's `resync` (CP-5): the same as a change event (EP-SW-23, SW-24, SW-25).
    func handleResync() {
        guard !conflicted else { return }
        changeEvent()
    }

    /// A change event of the vault for this page, own or foreign: `external_change()` decides (EP-SW-18 to SW-22).
    func changeEvent() {
        guard !closed else { return }
        recheckOwed = true
        kick()
    }

    /// `page.applyTemplate` filled this page behind the editor's back: the file changed, and no watcher event follows (the
    /// vault ignores the writes of its own process), so the page is loaded again as an external change would load it, after the
    /// editor's own unsaved edits are saved. The load is not `fresh`, and the caret goes to the start of the body.
    func reloadAfterFill() {
        guard !closed, !conflicted else { return }
        reloadOwed = true
        reloadWaitsForWrite = false
        focusAfterReload = true
        kick()
    }

    /// Sends a message to the editor in order (the mirror).
    func sendOrdered(_ message: HostMessage) async {
        _ = await transmit(message)
    }

    // MARK: The write

    private func performWrite(_ body: [String: Any]) async {
        guard !closed else { return }
        var request = body
        request.removeValue(forKey: "_hostReceivedNs")
        let requestId = request["requestId"] as? String ?? ""
        writing = true
        patchTo = nil  // a write supersedes, or confirms, the pending patch (CP-7)
        show(.saving)

        var ack: [String: Any]
        var extra: [String: Any]?
        if readOnly {
            ack = Self.rejection(requestId, code: "read_only", error: String(localized: "This page is read-only."))
        } else if let json = Self.encode(request) {
            await gate(pageID, requestId)
            let editing = editing
            let results = await Self.offMain { await editing.write(json: json) }
            (ack, extra) = Self.decode(results, requestId: requestId)
        } else {
            ack = Self.rejection(requestId, code: "invalid", error: "The write is not valid JSON.")
        }
        ack["requestId"] = requestId
        let outcomeName = ack["outcome"] as? String ?? "rejected"
        var outcome: WriteOutcome
        switch outcomeName {
        case "applied": outcome = .applied
        case "merged": outcome = .merged
        case "conflict": outcome = .conflict
        default:
            outcome = .rejected(code: ack["code"] as? String, message: ack["error"] as? String ?? String(localized: "The page could not be saved."))
        }
        var record: [String: Any] = ["requestId": requestId, "outcome": outcomeName, "at": Date().timeIntervalSince1970]
        if let revision = ack["revision"] { record["revision"] = revision }
        if let code = ack["code"] { record["code"] = code }
        if let error = ack["error"] { record["error"] = error }
        writeRecords.append(record)

        switch outcome {
        case .applied:
            saved()
            await deliver(ack: ack)
        case .merged:
            saved()
            await deliver(ack: ack)
            if let extra {
                switch extra["type"] as? String {
                case "patch": await offerPatch(extra).value
                case "reload":
                    reloadOwed = true
                    reloadWaitsForWrite = false
                default: editLog.error("unknown message after a merged ack")
                }
            }
        case .conflict:
            let file = (ack["conflict"] as? [String: Any])?["file"] as? String
            conflicted = true
            conflictCopy = file
            copyCurrent = false
            show(.conflict)
            onConflictChange(file)
            await deliver(ack: ack)
        case let .rejected(_, message):
            lastError = message
            show(.error(message))
            await deliver(ack: ack)
        }
        finished[requestId] = outcome
        if finished.count > 64, let oldest = finished.keys.first { finished[oldest] = nil }
        if let waiters = outcomeWaiters.removeValue(forKey: requestId) { for waiter in waiters { waiter(outcome) } }
        reloadWaitsForWrite = false
        writing = false
        becomeIdle()
        kick()
    }

    private func saved() {
        lastError = nil
        saveFailed = false
        commandRefusal = nil
        show(.saved)
    }

    private func deliver(ack: [String: Any]) async {
        let result = await transmit(.raw(ack))
        if case .reply = result {
            var record = ack
            record["at"] = Date().timeIntervalSince1970
            ackRecords.append(record)
            onAck(ack["ok"] as? Bool == true)
        } else if case let .failed(error) = result {
            editLog.error("ack not delivered: \(error, privacy: .public)")
        }
    }

    /// Sends a recorded ack again (the probe's replay).
    func resendAck(requestId: String) async throws {
        guard var ack = ackRecords.last(where: { $0["requestId"] as? String == requestId }) else {
            throw VaultStoreError.internalFailure(message: "ack not found: \(requestId)")
        }
        ack.removeValue(forKey: "at")
        guard case .reply = await transmit(.raw(ack)) else {
            throw VaultStoreError.internalFailure(message: "ack replay failed")
        }
    }

    // MARK: The patch

    /// Hands the patch to the editor in order; the reply is handled by `finishPatch` (EP-SW-10 to SW-15).
    @discardableResult
    private func offerPatch(_ patch: [String: Any]) -> Task<Void, Never> {
        let to = patch["toRevision"] as? String ?? ""
        let from = patch["fromRevision"] as? String ?? ""
        patchTo = to
        return Task { @MainActor [self] in
            let result = await transmit(.raw(patch))
            await finishPatch(from: from, to: to, result: result)
        }
    }

    private func finishPatch(from: String, to: String, result: SendResult) async {
        guard patchTo == to, !closed else { return }  // superseded by a write or a load: ignored
        var applied = false
        var reason: String?
        if case let .reply(value) = result, let reply = value as? [String: Any], let flag = reply["applied"] as? Bool {
            applied = flag
            reason = reply["reason"] as? String
        } else {
            reason = "stale"  // no reply, a malformed one or a timeout
        }
        let editing = editing
        let wasApplied = applied
        await Self.offMain { await editing.patchResult(toRevision: to, applied: wasApplied) }
        guard patchTo == to else { return }
        patchTo = nil
        var record: [String: Any] = ["fromRevision": from, "toRevision": to, "applied": applied, "at": Date().timeIntervalSince1970]
        if let reason { record["reason"] = reason }
        patchRecords.append(record)
        if applied {
            recheckOwed = true
        } else if reason == "stale" || reason == nil {
            reloadOwed = true
            reloadWaitsForWrite = false
        }
        // inflight, composing and dirty_target: the write outcome or the editor's resync settles it
        becomeIdle()
        kick()
    }

    // MARK: Settling

    private func kick() {
        guard !closed, recheckOwed || (reloadOwed && !reloadWaitsForWrite) else { return }
        if conflicted {
            recheckOwed = false
            reloadOwed = false
            return
        }
        guard !writing, patchTo == nil, !settleActive else { return }
        settleActive = true
        enqueue { [self] in
            await settle()
            settleActive = false
            becomeIdle()
            kick()
        }
    }

    private func settle() async {
        var rounds = 0
        while rounds < timing.settleRounds, !closed, !conflicted, patchTo == nil {
            rounds += 1
            if reloadOwed && !reloadWaitsForWrite {
                switch await flushNow() {
                case .clean:
                    reloadOwed = false
                    recheckOwed = false
                    await reloadPage()
                case .dirty, .unknown:
                    reloadWaitsForWrite = true  // the editor's write settles it, then the reload is retried
                }
                return
            }
            guard recheckOwed else { return }
            recheckOwed = false
            let editing = editing
            guard let json = await Self.offMain({ await editing.externalChange() }),
                  let message = Self.parse(json) else { return }
            switch message["type"] as? String {
            case "conflictCopies":
                knownCopies = message["copies"] as? [String] ?? []
                show(statusState)
                return
            case "patch":
                offerPatch(message)
                return
            case "reload":
                reloadOwed = true
                reloadWaitsForWrite = false
            default:
                editLog.error("unknown external change message")
                return
            }
        }
    }

    // MARK: Loading

    private func loadMessage() async throws -> [String: Any] {
        let editing = editing
        let json = try await Self.offMain { try await editing.load() }
        guard let message = Self.parse(json), message["type"] as? String == "loadPage" else {
            throw VaultStoreError.internalFailure(message: "load() did not return a loadPage message")
        }
        return message
    }

    /// The page the editor is about to show: forgets the conflict, takes the read-only flag and the copies.
    private func apply(loaded message: [String: Any]) {
        readOnly = message["readOnly"] as? Bool ?? false
        knownCopies = message["conflictCopies"] as? [String] ?? []
        let wasConflicted = conflicted
        conflicted = false
        conflictCopy = nil
        copyCurrent = false
        patchTo = nil
        recheckOwed = false
        reloadOwed = false
        reloadWaitsForWrite = false
        lastError = nil
        if wasConflicted { onConflictChange(nil) }
        show(.saved)
    }

    /// Loads the file again and sends `loadPage` (new generation); only called inside `chain` (EP-SW-14, SW-20, SW-34).
    private func reloadPage() async {
        do {
            var message = try await loadMessage()
            apply(loaded: message)
            if focusAfterReload {
                focusAfterReload = false
                message["focus"] = "start"
            }
            _ = await transmit(.raw(message))
        } catch {
            editLog.error("reload failed: \(String(describing: error), privacy: .public)")
            show(.error(String(localized: "The page could not be reloaded.")))
        }
    }

    // MARK: Conflict resolution and retry

    /// Keep mine (EP-SW-32, SW-33).
    func keepMine() async -> KeepMineResult {
        guard conflicted, let copy = conflictCopy else { return .notConflicted }
        guard copyCurrent else {
            requestCopy()
            return .copyNotCurrent
        }
        return await run { [self] in
            guard conflicted else { return .notConflicted }
            let editing = editing
            do {
                let json = try await Self.offMain { try await editing.keepMine(copy: copy) }
                guard let message = Self.parse(json), message["type"] as? String == "loadPage" else {
                    throw VaultStoreError.internalFailure(message: "keep_mine did not return a loadPage message")
                }
                apply(loaded: message)
                _ = await transmit(.raw(message))
                return .reloaded
            } catch {
                let text = error.localizedDescription
                show(.error(text))
                return .failed(text)
            }
        }
    }

    /// Use the file's version (EP-SW-32, SW-34).
    func useFile() async -> KeepMineResult {
        guard conflicted else { return .notConflicted }
        guard copyCurrent else {
            requestCopy()
            return .copyNotCurrent
        }
        return await run { [self] in
            guard conflicted else { return .notConflicted }
            await reloadPage()
            return conflicted ? .failed("reload failed") : .reloaded
        }
    }

    /// Retry (EP-SW-35, SW-36, SW-37): the editor resends everything since its baseline.
    func retry() async {
        if conflicted {
            if case .error = statusState {
                if copyCurrent { show(.conflict) } else { requestCopy() }
            }
            return
        }
        guard lastError != nil, !writing, patchTo == nil else { return }
        if case .clean = await flushNow() { saved() }
    }

    /// Makes the editor send `conflictState` again if it owes it (CP-10).
    private func requestCopy() {
        Task { @MainActor [self] in _ = await flushNow() }
    }

    // MARK: Leaving

    /// The leave protocol for a page switch, a window close and a quit (EP-SW-27 to SW-31, CP-9, CP-11).
    func leave(_ kind: LeaveKind) async -> LeaveResult {
        if let running = leaveTask, running.kind == kind { return await running.task.value }
        let task = Task { @MainActor [self] in await leaveOnce(kind) }
        leaveTask = (kind, task)
        let result = await task.value
        if leaveTask?.task == task { leaveTask = nil }
        return result
    }

    /// Save the live draft without closing the editor or offering to discard it.
    func saveBeforeNativeEdit() async throws {
        guard !conflicted, await attemptLeave(.pageSwitch) == .proceed, !conflicted else {
            throw VaultStoreError.writeRefused(message: String(localized: "The parent page has edits that could not be saved."))
        }
    }

    private func leaveOnce(_ kind: LeaveKind) async -> LeaveResult {
        let attempt = await attemptLeave(kind)
        guard case let .cancelled(reason) = attempt else {
            saveFailed = false
            commandRefusal = nil
            return attempt
        }
        let cannotSave = !["conflict", "copy_not_current"].contains(reason)
        if cannotSave {
            if saveFailed, await confirmDiscard() {
                saveFailed = false
                commandRefusal = nil
                return .discarded
            }
            saveFailed = true
        }
        return attempt
    }

    private func attemptLeave(_ kind: LeaveKind) async -> LeaveResult {
        var round = 0
        while round < timing.leaveRounds {
            round += 1
            await untilIdle()
            if conflicted { return await leaveConflicted() }
            switch await flushNow() {
            case .unknown:
                show(.error(String(localized: "The editor did not answer.")))
                return .cancelled("flush_failed")
            case .clean:
                if writing || patchTo != nil || settleActive { continue }
                // The flush answered after every `execute` the editor had posted reached the host, so the queue holds
                // all of them now.
                if let result = await settleCommands() { return result }
            case let .dirty(id?):
                guard let outcome = await awaitOutcome(id) else { return unsettled() }
                switch outcome {
                case let .rejected(_, message): return .cancelled(message)
                case .conflict: return kind == .quit ? await leaveConflicted() : .cancelled("conflict")
                case .applied, .merged: continue
                }
            case .dirty(nil):
                if conflicted { return await leaveConflicted() }
                if writing || patchTo != nil || settleActive { continue }
                show(.error(String(localized: "The page cannot be saved.")))
                return .cancelled("flush_stuck")
            }
        }
        return unsettled()
    }

    /// Waits for the command batches. Nil when it had to wait, so that the caller flushes again; `.proceed` when no batch
    /// was pending and none stands refused; otherwise the leave is cancelled with the error shown in the status bar
    /// (a refused write does the same). A leave cancelled for a refusal is cancelled again while that refusal is the
    /// last batch result, so that the second request reaches the confirmation of CP-11.
    private func settleCommands() async -> LeaveResult? {
        let drain = await drainCommands(timing.writeWait)
        if drain.timedOut { return unsettled() }
        if let refusal = drain.refusal { return refuseLeave(refusal) }
        if drain.waited { return nil }
        if commandRefusal != nil, let standing = drain.standing { return refuseLeave(standing) }
        commandRefusal = nil
        return .proceed
    }

    private func refuseLeave(_ message: String) -> LeaveResult {
        commandRefusal = message
        lastError = message
        show(.error(message))
        return .cancelled(message)
    }

    private func unsettled() -> LeaveResult {
        show(.error(String(localized: "The page did not settle.")))
        return .cancelled("flush_unsettled")
    }

    /// The file holds the other version and the copy holds the user's: leaving loses nothing once the copy is current.
    private func leaveConflicted() async -> LeaveResult {
        if !copyCurrent {
            _ = await flushNow()
            guard await awaitCopyCurrent() else { return .cancelled("copy_not_current") }
        }
        while true { if let result = await settleCommands() { return result } }
    }

    private func awaitOutcome(_ id: String) async -> WriteOutcome? {
        if let outcome = finished[id] { return outcome }
        let wait = timing.writeWait
        return await withCheckedContinuation { continuation in
            let once = Once()
            outcomeWaiters[id, default: []].append { outcome in once.fire { continuation.resume(returning: outcome) } }
            once.timer = Task { @MainActor in
                try? await Task.sleep(for: wait)
                once.fire { continuation.resume(returning: nil) }
            }
        }
    }

    private func awaitCopyCurrent() async -> Bool {
        if copyCurrent { return true }
        let wait = timing.copyWait
        return await withCheckedContinuation { continuation in
            let once = Once()
            copyWaiters.append { ok in once.fire { continuation.resume(returning: ok) } }
            once.timer = Task { @MainActor in
                try? await Task.sleep(for: wait)
                once.fire { continuation.resume(returning: false) }
            }
        }
    }

    private func untilIdle() async {
        while !closed && (writing || patchTo != nil || settleActive) {
            await withCheckedContinuation { continuation in idleWaiters.append { continuation.resume() } }
        }
    }

    private func becomeIdle() {
        guard !writing, patchTo == nil, !settleActive else { return }
        let waiters = idleWaiters
        idleWaiters = []
        for waiter in waiters { waiter() }
    }

    // MARK: Editor channel

    private func flushNow() async -> FlushReply {
        let result = await transmit(.flush(pageId: pageID))
        guard case let .reply(value) = result, let reply = value as? [String: Any], let dirty = reply["dirty"] as? Bool else {
            return .unknown
        }
        if let view = PageViewState(reply: reply["view"]) { lastView = view }
        guard dirty else { return .clean }
        return .dirty(reply["requestId"] as? String)
    }

    /// Sends one message after the previous one returned, waiting at most `replyCap` for its reply.
    func transmit(_ message: HostMessage) async -> SendResult {
        let cap = timing.replyCap
        return await inLane { [self] in
            await withCheckedContinuation { continuation in
                let once = Once()
                Task { @MainActor in
                    do {
                        let value = try await link.send(message)
                        once.fire { continuation.resume(returning: .reply(value)) }
                    } catch {
                        once.fire { continuation.resume(returning: .failed(String(describing: error))) }
                    }
                }
                once.timer = Task { @MainActor in
                    try? await Task.sleep(for: cap)
                    once.fire { continuation.resume(returning: .timedOut) }
                }
            }
        }
    }

    // MARK: Queues

    private func enqueue(_ operation: @escaping @MainActor () async -> Void) {
        let previous = tail
        tail = Task { @MainActor in
            await previous?.value
            await operation()
        }
    }

    private func run<T>(_ operation: @escaping @MainActor () async -> T) async -> T {
        await withCheckedContinuation { continuation in
            enqueue { continuation.resume(returning: await operation()) }
        }
    }

    private func runThrowing(_ operation: @escaping @MainActor () async throws -> Void) async throws {
        let result: Result<Void, Error> = await run {
            do { try await operation(); return .success(()) } catch { return .failure(error) }
        }
        try result.get()
    }

    private func inLane<T>(_ operation: @escaping @MainActor () async -> T) async -> T {
        await withCheckedContinuation { continuation in
            let previous = laneTail
            laneTail = Task { @MainActor in
                await previous?.value
                continuation.resume(returning: await operation())
            }
        }
    }

    // MARK: Status and the probe record

    private func show(_ state: PageStatusBar.State) {
        statusState = state
        setStatus(state, (conflictCopy.map { [$0] } ?? []) + knownCopies)
    }

    /// What the probe reads: state, status, and the writes, acks and patches of this page.
    var probeRecord: [String: Any] {
        let status: String
        var message = ""
        switch statusState {
        case .saved: status = "saved"
        case .saving: status = "saving"
        case let .error(text): status = "error"; message = text
        case .conflict: status = "conflict"
        }
        return [
            "pageId": pageID, "state": state.rawValue, "status": status, "statusMessage": message,
            "conflictCopy": conflictCopy as Any? ?? NSNull(), "copyCurrent": copyCurrent,
            "writes": writeRecords, "acksSent": ackRecords, "patches": patchRecords,
        ]
    }

    // MARK: Helpers

    private static func offMain<T: Sendable>(_ operation: @escaping @Sendable () async -> T) async -> T {
        await Task.detached(priority: .userInitiated) { await operation() }.value
    }

    private static func offMain<T: Sendable>(_ operation: @escaping @Sendable () async throws -> T) async throws -> T {
        try await Task.detached(priority: .userInitiated) { try await operation() }.value
    }

    nonisolated static func parse(_ json: String) -> [String: Any]? {
        (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any]
    }

    nonisolated static func encode(_ value: Any) -> String? {
        guard JSONSerialization.isValidJSONObject(value),
              let data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys, .withoutEscapingSlashes])
        else { return nil }
        return String(decoding: data, as: UTF8.self)
    }

    private static func rejection(_ requestId: String, code: String, error: String) -> [String: Any] {
        ["type": "ack", "requestId": requestId, "ok": false, "outcome": "rejected", "code": code, "error": error]
    }

    /// The ack and the message that follows it (the patch of a merged write, or `reload`).
    private static func decode(_ results: [String], requestId: String) -> ([String: Any], [String: Any]?) {
        guard let first = results.first, let ack = parse(first), ack["type"] as? String == "ack" else {
            return (rejection(requestId, code: "internal", error: "The core returned no ack."), nil)
        }
        return (ack, results.count > 1 ? parse(results[1]) : nil)
    }
}

/// The page feature of the edit path: it owns the flow of the page on screen (the EP-SW rows of spec/EDIT-PROTOCOL.md).
@MainActor
final class EditCoordinator: BridgeFeature {
    /// The page view's host, which owns this feature. Weak: a tab unloaded or closed while a leave of its page is still
    /// running (a quit, a window close, an unload chosen again) lets the host go, and a coordinator that such a leave
    /// still holds must not reach the dead host. `leave` keeps the host for its whole duration, as a command batch does
    /// (`CommandRouter`); a coordinator whose host is gone has no editor left to save.
    private weak var host: PageHost?
    private(set) var flow: PageEditFlow?

    /// Set by the shell: called with the page whose leave for a page switch just succeeded (the page view's switch, a route
    /// without a page view, a closed or unloaded tab, a vault switch), before the page is shown anywhere else. The shell
    /// uses it to trash a page New page made that was never written to.
    static var onPageLeft: ((PageID) -> Void)?

    /// Set by the shell: whether a page is one New page just made and nothing was left with yet. The first `loadPage` of
    /// such a page carries `fresh: true`, and the editor offers its templates while its body is empty.
    static var isFreshPage: (PageID) -> Bool = { _ in false }

    /// Set by the shell: called with the reason when a quit or window close was cancelled because the shell's own page
    /// commands did not answer in time. The page's status bar is not always on screen for it (a Home tab has no page),
    /// so the shell shows the message itself.
    static var onNativeDrainTimeout: ((String) -> Void)?

    /// The control mode (`-m4-control` on the Mac, `-ios-control` on the iPhone): the editor's debug surface is switched on
    /// after the load.
    static let controlMode = ["-m4-control", "-m4-first-frame", "-ios-control"].contains {
        ProcessInfo.processInfo.arguments.contains($0)
    }

    private static var live: [WeakCoordinator] = []

    init(host: PageHost) {
        self.host = host
        Self.live.append(WeakCoordinator(self))
    }

    /// The pages `page.applyTemplate` filled in the core: every open tab that shows one loads it again
    /// (`PageEditFlow.reloadAfterFill`). A page no tab shows is read when it is opened.
    static func reloadFilledPages(_ ids: Set<PageID>) {
        live.removeAll { $0.value == nil }
        for coordinator in live.compactMap(\.value) {
            if let flow = coordinator.flow, ids.contains(flow.pageID) { flow.reloadAfterFill() }
        }
    }

    /// A native edit is an external file change to these editors. Save their drafts first, while they can still
    /// commit against the revision they opened.
    static func saveBeforeNativeEdit(of page: PageID, in store: any VaultStore) async throws {
        live.removeAll { $0.value == nil }
        for coordinator in live.compactMap(\.value) {
            guard let host = coordinator.host, (host.store as AnyObject) === (store as AnyObject),
                  let flow = coordinator.flow, flow.pageID == page else { continue }
            try await flow.saveBeforeNativeEdit()
        }
    }

    func register(with router: BridgeRouter) {
        router.register("write") { [weak self] body in
            guard let flow = self?.flow, body["pageId"] as? String == flow.pageID else {
                editLog.error("write for a page that is not open")
                return nil
            }
            flow.handleWrite(body)
            return nil
        }
        router.register("conflictState") { [weak self] body in
            guard let flow = self?.flow, body["pageId"] as? String == flow.pageID else {
                return ["ok": false, "error": "not_open"]
            }
            return await flow.handleConflictState(body)
        }
        router.register("resync") { [weak self] body in
            guard let flow = self?.flow, body["pageId"] as? String == flow.pageID else { return nil }
            flow.handleResync()
            return nil
        }
    }

    /// Opens `pageID` in the core and sends the editor the page (with the mirror when `includeMirror`), at `restore`
    /// when a Back or Forward returns to it.
    func open(_ pageID: PageID, includeMirror: Bool, restore: PageViewState? = nil) async throws {
        guard let host else { throw VaultStoreError.internalFailure(message: "the page view is gone") }
        flow?.close()
        flow = nil
        let editing = try await host.store.openPage(id: pageID)
        PageSwitchTrace.mark("coreOpened", page: pageID, view: host.viewNumber)
        let flow = PageEditFlow(pageID: pageID, editing: editing, link: host.editorLink)
        configure(flow, host: host)
        var leading: [HostMessage] = []
        if includeMirror { leading.append(try .mirror(json: try await host.store.mirrorJSON())) }
        if Self.controlMode { leading.append(.debugEnable) }
        self.flow = flow
        do {
            try await flow.start(leading: leading, restore: restore, fresh: Self.isFreshPage(pageID))
        } catch {
            if self.flow === flow { self.flow = nil }
            flow.close()
            throw error
        }
    }

    private func configure(_ flow: PageEditFlow, host: PageHost) {
        let bar = host.features.compactMap { $0 as? PageStatusBar }.first
        flow.setStatus = { [weak bar] state, copies in bar?.setState(state, conflictCopies: copies) }
        #if os(macOS)
        flow.onAck = { [weak host] ok in host?.firstFrameAck?(ok) }
        #endif
        flow.confirmDiscard = { [weak host] in await host?.confirmDiscardUnsaved() ?? false }
        flow.drainCommands = { [weak host] timeout in await host?.commandRouter?.drain(timeout: timeout) ?? CommandDrain() }
        bar?.onRetry = { [weak flow] in Task { await flow?.retry() } }
        bar?.onKeepMine = { [weak flow] in Task { _ = await flow?.keepMine() } }
        bar?.onUseFile = { [weak flow] in Task { _ = await flow?.useFile() } }
    }

    /// The store reported a change batch: the mirror is sent again and the open page is checked (EP-SW-18 to SW-22).
    func storeChanged() async {
        guard let flow, let host else { return }
        if let json = try? await host.store.mirrorJSON(), let mirror = try? HostMessage.mirror(json: json) {
            await flow.sendOrdered(mirror)
        }
        guard self.flow === flow else { return }
        flow.changeEvent()
    }

    /// Closes the open page's edit flow without the leave protocol, for a page view that is parked behind a route without
    /// one (`PageHost.park`). The navigation leaves the page before it shows such a route, so there is no flow left here,
    /// except for a page that is gone from the vault, whose edits have no file to go to.
    func closeWithoutLeaving() {
        guard let flow else { return }
        flow.close()
        self.flow = nil
    }

    /// Leaves the open page; `proceed` and `discarded` allow the caller to go on, `cancelled` keeps the page. A page still
    /// being opened (the core read, then `loadPage` to the editor) is opened first: a flush sent before the editor has
    /// the page goes unanswered, and the leave would be cancelled with "The editor did not answer" (seen when a tab was
    /// reopened and the app quit at once).
    func leave(_ kind: PageEditFlow.LeaveKind) async -> PageEditFlow.LeaveResult {
        guard let host else { return .proceed }
        defer { withExtendedLifetime(host) {} }
        await host.openingSettled()
        guard let flow else { return await leaveWithoutPage(host) }
        let result = await flow.leave(kind)
        if result.allowsLeaving, self.flow === flow {
            flow.close()
            self.flow = nil
            if kind == .pageSwitch {
                if let view = flow.lastView { host.onViewState?(flow.pageID, view) }
                Self.onPageLeft?(flow.pageID)
            }
        }
        return result
    }

    /// No page is open, but its command batches may still be running (a page is being opened): the leave waits for
    /// them and is cancelled by a refusal, as with an open page.
    private func leaveWithoutPage(_ host: PageHost) async -> PageEditFlow.LeaveResult {
        guard let router = host.commandRouter else { return .proceed }
        let drain = await router.drain(timeout: EditTiming().writeWait)
        let message: String
        if drain.timedOut { message = String(localized: "The page did not settle.") }
        else if let refusal = drain.refusal { message = refusal }
        else { return .proceed }
        showError(message, in: host)
        return .cancelled(message)
    }

    private func showError(_ message: String, in host: PageHost?) {
        host?.features.compactMap { $0 as? PageStatusBar }.first?.setState(.error(message), conflictCopies: [])
    }

    /// Whether any page of the app has an open flow or a command batch that has not finished, or the shell's own page
    /// commands (favorite, rename, trash, ...) are still running; those need no open page.
    static var hasOpenPages: Bool {
        NativeCommands.hasPending || live.contains { coordinator in
            guard let coordinator = coordinator.value else { return false }
            return coordinator.flow != nil || coordinator.host?.commandRouter?.hasPendingBatches == true
        }
    }

    /// Leaves every open page, for a window close or a quit, then waits for the shell's own page commands. False when
    /// one of them cancelled. A page command that does not answer within `nativeWait` cancels it like a command batch of
    /// the editor that does not finish.
    static func leaveAll(_ kind: PageEditFlow.LeaveKind, nativeWait: Duration = EditTiming().writeWait) async -> Bool {
        live.removeAll { $0.value == nil }
        for coordinator in live.compactMap(\.value) {
            guard await coordinator.leave(kind).allowsLeaving else { return false }
        }
        guard await NativeCommands.drain(timeout: nativeWait) else {
            for coordinator in live.compactMap(\.value) { coordinator.showError(String(localized: "The page did not settle."), in: coordinator.host) }
            onNativeDrainTimeout?(kind == .windowClose
                ? String(localized: "A change is still being saved, so Basa did not close. Try again when the vault is free.")
                : String(localized: "A change is still being saved, so Basa did not quit. Try again when the vault is free."))
            return false
        }
        return true
    }

    var probeRecord: [String: Any] {
        flow?.probeRecord ?? ["pageId": NSNull(), "state": "idle", "status": "saved", "writes": [], "acksSent": [], "patches": []]
    }

    func resendAck(requestId: String) async throws {
        guard let flow else { throw VaultStoreError.internalFailure(message: "no open page") }
        try await flow.resendAck(requestId: requestId)
    }
}

@MainActor
private final class WeakCoordinator {
    weak var value: EditCoordinator?
    init(_ value: EditCoordinator) { self.value = value }
}
