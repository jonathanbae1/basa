import Foundation
import os

/// How a command batch ended, once its result and the mirror behind it were delivered to the editor.
enum CommandBatchOutcome: Equatable {
    case applied
    /// The core refused the batch (or its result could not be read); nothing is known to be written.
    case refused(String)
}

/// What `CommandBatchQueue.drain` observed while it waited for the queue to empty.
struct CommandDrain: Equatable {
    /// A batch was queued or running when the drain began.
    var waited = false
    /// The error of the first batch that finished during the drain and was refused.
    var refusal: String?
    /// The error of the most recent finished batch, when it was refused; nil after a successful one.
    var standing: String?
    /// The queue did not empty within the cap.
    var timedOut = false
}

/// Enqueues work synchronously on the main actor, while each operation may suspend.
/// The next operation cannot start until the previous one has completed delivery.
@MainActor
final class CommandBatchQueue {
    private final class Watch {
        var refusal: String?
        var timedOut = false
        var waiter: CheckedContinuation<Void, Never>?
        func resume() {
            let current = waiter
            waiter = nil
            current?.resume()
        }
    }

    private var tail: Task<Void, Never>?
    private var watches: [Watch] = []
    private var pending = 0
    private var standing: String?

    /// A batch is queued or running.
    var hasPending: Bool { pending > 0 }

    func enqueue(_ operation: @escaping @MainActor () async -> CommandBatchOutcome) {
        pending += 1
        let previous = tail
        tail = Task {
            await previous?.value
            self.finish(await operation())
        }
    }

    private func finish(_ outcome: CommandBatchOutcome) {
        pending -= 1
        if case let .refused(message) = outcome {
            standing = message
            for watch in watches where watch.refusal == nil { watch.refusal = message }
        } else {
            standing = nil
        }
        if pending == 0 { watches.forEach { $0.resume() } }
    }

    /// Returns once every batch queued so far, and any queued meanwhile, has finished and been delivered, or after
    /// `timeout`. Reports the refusals that finished meanwhile.
    func drain(timeout: Duration) async -> CommandDrain {
        let watch = Watch()
        watches.append(watch)
        defer { watches.removeAll { $0 === watch } }
        let waited = pending > 0
        if waited {
            let timer = Task { @MainActor in
                try? await Task.sleep(for: timeout)
                guard !Task.isCancelled else { return }
                watch.timedOut = true
                watch.resume()
            }
            await withCheckedContinuation { watch.waiter = $0 }
            timer.cancel()
        }
        return CommandDrain(waited: waited, refusal: watch.refusal, standing: standing, timedOut: watch.timedOut)
    }
}

final class CommandRouter: BridgeFeature {
    unowned let host: PageHost
    let queue = CommandBatchQueue()
    private let log = Logger(subsystem: "dev.basa", category: "commands")

    init(host: PageHost) { self.host = host }

    /// A command batch is queued or running.
    var hasPendingBatches: Bool { queue.hasPending }

    /// Waits for every queued and running batch (see `CommandBatchQueue.drain`).
    func drain(timeout: Duration) async -> CommandDrain { await queue.drain(timeout: timeout) }

    func register(with router: BridgeRouter) {
        router.register("execute") { [weak self] body in
            guard let self else { return nil }
            var request = body
            request.removeValue(forKey: "_hostReceivedNs")
            guard JSONSerialization.isValidJSONObject(request),
                  let data = try? JSONSerialization.data(withJSONObject: request),
                  let json = String(data: data, encoding: .utf8) else {
                self.log.error("Invalid execute request")
                return nil
            }
            // The task holds the host, which keeps the session and the store alive until the batch is delivered.
            self.queue.enqueue { [self, host = self.host] in await self.execute(json: json, host: host) }
            return nil
        }
        router.register("pageHtml") { [weak self] body in
            guard let self, let pageID = body["pageId"] as? String else { return nil }
            let store = self.host.store
            let anchor = body["anchor"] as? String
            let html = await Task.detached { await store.embedHtml(pageID: pageID, anchor: anchor) }.value
            return ["html": html as Any? ?? NSNull()]
        }
    }

    private func execute(json: String, host: PageHost) async -> CommandBatchOutcome {
        let store = host.store
        let resultJSON = await Task.detached { await store.execute(json: json) }.value
        guard let data = resultJSON.data(using: .utf8),
              let result = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let commandID = result["commandId"] as? String,
              let ok = result["ok"] as? Bool else {
            log.error("Invalid command result from store")
            return .refused(String(localized: "The result of the change could not be read."))
        }
        #if os(macOS)
        if AutomationProbe.shared.enabled {
            AutomationProbe.shared.recordCommandResult(result)
        }
        #endif
        do {
            try await host.session.deliver([.commandResult(
                commandId: commandID, ok: ok, failedIndex: result["failedIndex"] as? Int,
                error: result["error"] as? String, revisions: result["revisions"] as? [String: String]
            )])
            let mirrorJSON = try await Task.detached { try await store.mirrorJSON() }.value
            try await host.session.deliver([try .mirror(json: mirrorJSON)])
        } catch {
            log.error("Command delivery failed: \(String(describing: error), privacy: .public)")
        }
        // a refused batch may still have filled the page before its refusal; loading it again is harmless when it did not
        Self.reloadFilledPages(in: json)
        return ok ? .applied : .refused(result["error"] as? String ?? String(localized: "The change was refused."))
    }

    /// The pages a delivered batch filled with `page.applyTemplate` are loaded again by the tabs that show them: the file was
    /// written behind the open editor, and the vault raises no change event for the writes of its own process.
    static func reloadFilledPages(in requestJSON: String) {
        guard let data = requestJSON.data(using: .utf8),
              let request = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let commands = request["commands"] as? [[String: Any]] else { return }
        let ids = Set(commands.compactMap { $0["type"] as? String == "page.applyTemplate" ? $0["id"] as? String : nil })
        if !ids.isEmpty { EditCoordinator.reloadFilledPages(ids) }
    }
}
