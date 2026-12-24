import SwiftUI

func assistantMessage(_ error: Error) -> String {
    switch error as? FfiAssistantError {
    case let .NotSetUp(message), let .Provider(message), let .Stale(message), let .Vault(message): return message
    case .EditNotFound: return "This change is no longer available."
    case .Cancelled: return "Stopped."
    default: return error.localizedDescription
    }
}

extension FfiAssistantConfig {
    var transmissionNotice: String {
        let warning = URL(string: baseUrl)?.scheme?.lowercased() == "http" ? " This connection is not encrypted." : ""
        return "Server: \(baseUrl)\nModel: \(model).\(warning)"
    }
}

@MainActor @Observable
final class AssistantActivity {
    private(set) var requestID: String?
    private(set) var stopping = false
    private(set) var progress = ""
    var failure: String?
    var busy: Bool { requestID != nil }

    func start<Output>(in workspace: Workspace, config: FfiAssistantConfig, edits: AssistantEdits,
                       work: @escaping (VaultHandle, String, String?) throws -> Output,
                       finished: @escaping (Output) -> Void) {
        guard !busy else { return }
        let id = UUID().uuidString
        let store = AssistantKeychain(root: workspace.root)
        requestID = id
        stopping = false
        failure = nil
        progress = "Connecting…"
        Task {
            defer { requestID = nil; stopping = false }
            do {
                try await workspace.flushEditor?()
                let key = try await workspace.perform { _ in try store.read(for: config.baseUrl) }
                guard !stopping else { return }
                let result = try await workspace.perform { vault in try work(vault, id, key) }
                finished(result)
            } catch { failure = assistantMessage(error) }
            // A run that stopped or failed may have left edits before it ended.
            workspace.refresh()
            await edits.load(in: workspace)
        }
    }

    func observe(in workspace: Workspace) async {
        guard let id = requestID else { return }
        while !Task.isCancelled && requestID == id {
            do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
            guard requestID == id else { return }
            let line = await Task.detached { [vault = workspace.vault] in vault.assistantProgress(requestId: id) }.value
            if requestID == id, let line { progress = line }
        }
    }

    func stop(in workspace: Workspace) {
        guard let id = requestID, !stopping else { return }
        stopping = true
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
            Text(activity.stopping ? "Stopping…" : activity.progress).font(.callout)
            Spacer()
            Button("Stop", systemImage: "stop.fill") { activity.stop(in: workspace) }.disabled(activity.stopping)
        }
    }
}
