import SwiftUI

func assistantMessage(_ error: Error) -> String {
    switch error as? FfiAssistantError {
    case let .NotSetUp(message), let .Provider(message), let .Stale(message), let .Vault(message): return message
    case .EditNotFound: return String(localized: "This change is no longer available.")
    case .Cancelled: return String(localized: "Stopped.")
    default: return error.localizedDescription
    }
}

extension FfiAssistantConfig {
    var transmissionNotice: String {
        let warning = URL(string: baseUrl)?.scheme?.lowercased() == "http"
            ? " " + String(localized: "This connection is not encrypted.") : ""
        return String(localized: "Server: \(baseUrl)\nModel: \(model).") + warning
    }
}

@MainActor @Observable
final class AssistantActivity {
    private(set) var requestID: String?
    private(set) var stopping = false
    private(set) var progress = ""
    private(set) var preview = ""
    private(set) var steps: [AssistantTurnEvent] = []
    private(set) var sequence: UInt64 = 0
    var failure: String?
    var busy: Bool { requestID != nil }

    func start<Output>(in workspace: Workspace, config: FfiAssistantConfig, generation: UInt64,
                       id: String = UUID().uuidString, prepare: @escaping () async throws -> Void = {},
                       work: @escaping (VaultHandle, String, String?) throws -> Output,
                       finished: @escaping (Output?) async -> Void) {
        guard !busy else { return }
        let store = AssistantKeychain(root: workspace.root)
        requestID = id
        stopping = false
        failure = nil
        progress = String(localized: "Connecting…")
        sequence = 0
        preview = ""
        steps = []
        Task {
            var output: Output?
            do {
                try await workspace.flushEditor?()
                let account = try await workspace.perform { _ in try store.identity(for: config.baseUrl) }
                guard account.generation == generation else {
                    throw VaultError.WriteRefused(message: String(localized: "Account changed. Reopen Assistant."))
                }
                guard !stopping else { throw CancellationError() }
                try await prepare()
                guard !stopping else { throw CancellationError() }
                let observer = Task { await observe(id, in: workspace) }
                defer { observer.cancel() }
                output = try await workspace.perform { vault in try work(vault, id, account.key) }
            } catch { failure = stopping ? String(localized: "Stopped.") : assistantMessage(error) }
            await finished(output)
            requestID = nil
            stopping = false
            preview = ""
            workspace.refresh()
            await workspace.assistantSession.edits.load(in: workspace)
        }
    }

    private func observe(_ id: String, in workspace: Workspace) async {
        while !Task.isCancelled && requestID == id && !stopping {
            let after = sequence
            let batch = await Task.detached { [vault = workspace.vault] in
                vault.assistantEvents(requestId: id, afterSeq: after)
            }.value
            guard !Task.isCancelled, requestID == id, !stopping else { return }
            for event in batch where event.seq > sequence {
                sequence = event.seq
                switch event.kind {
                case .phase: progress = event.text
                case .toolStarted: progress = event.text
                case .toolFinished, .toolError: steps.append(event)
                case .delta: preview.append(event.text)
                case .reset: preview = event.text
                case .usage: break
                case .finished: return
                }
            }
            do { try await Task.sleep(for: .milliseconds(90)) } catch { return }
        }
    }

    func stop(in workspace: Workspace) {
        guard let id = requestID, !stopping else { return }
        stopping = true
        preview = ""
        Task {
            // The vault knows the request only once it has started there.
            while requestID == id {
                if await Task.detached(operation: { [vault = workspace.vault] in vault.assistantCancel(requestId: id) }).value { return }
                do { try await Task.sleep(for: .milliseconds(100)) } catch { return }
            }
        }
    }
}

struct AssistantProgress: View {
    let activity: AssistantActivity
    @Environment(Workspace.self) private var workspace

    var body: some View {
        HStack {
            ActivityMark(activity.stopping ? .waiting : .thinking)
            Text(verbatim: activity.stopping ? String(localized: "Stopping…") : activity.progress).font(.callout).lineLimit(2)
            Spacer(minLength: 4)
            Button("Stop", systemImage: "stop.fill") { activity.stop(in: workspace) }
                .fixedSize().frame(minHeight: 44).disabled(activity.stopping)
        }
    }
}
