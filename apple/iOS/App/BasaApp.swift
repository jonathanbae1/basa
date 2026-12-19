import BackgroundTasks
import SwiftUI
import OSLog

@main
struct BasaApp: App {
    @State private var session = AppSession()
    @Environment(\.scenePhase) private var phase
    @AppStorage("appearance") private var appearance = "system"

    var body: some Scene {
        WindowGroup {
            Group {
                if let workspace = session.workspace {
                    WorkspaceRoot(workspace: workspace)
                } else if let failure = session.failure {
                    ContentUnavailableView {
                        Label("Couldn’t open the vault", systemImage: "folder.badge.questionmark")
                    } description: {
                        Text(failure)
                    } actions: {
                        Button("Try again") { Task { await session.activate() } }
                    }
                } else {
                    ProgressView("Opening vault…")
                }
            }
            .tint(Color("AccentColor"))
            .preferredColorScheme(appearance == "dark" ? .dark : appearance == "light" ? .light : nil)
            .onOpenURL { url in
                if url.scheme == "basa", url.host == "capture" { session.requestCapture() }
            }
            .onChange(of: phase, initial: true) { _, next in
                switch next {
                case .active: Task { await session.activate() }
                case .background: session.enterBackground()
                default: break
                }
            }
        }
        .backgroundTask(.appRefresh(AppSession.refreshID)) {
            await session.backgroundRefresh()
        }
    }
}

private struct WorkspaceRoot: View {
    @Bindable var workspace: Workspace

    var body: some View {
        BasaShell()
            .environment(workspace)
            .onReceive(NotificationCenter.default.publisher(for: .basaCaptureQueued)) { _ in
                Task {
                    do { try await workspace.importCaptures() } catch { workspace.report(error) }
                }
            }
            .alert("Basa", isPresented: Binding(
                get: { workspace.errorMessage != nil },
                set: { if !$0 { workspace.errorMessage = nil } }
            )) {
                Button("OK") { workspace.errorMessage = nil }
            } message: {
                Text(workspace.errorMessage ?? "")
            }
    }
}

/// A background launch and an activation may overlap. They must use the same vault lock.
@MainActor @Observable
private final class AppSession {
    static let refreshID = "dev.basa.ios.refresh"
    private(set) var workspace: Workspace?
    private(set) var failure: String?
    private var opening: Task<Workspace, Error>?
    private var captureOnOpen = false

    private func load() async -> Workspace? {
        if let workspace { return workspace }
        failure = nil
        let task = opening ?? Task {
            try await Workspace.load(
                root: URL.documentsDirectory.appending(path: "Vault", directoryHint: .isDirectory),
                state: URL.applicationSupportDirectory.appending(path: "Basa", directoryHint: .isDirectory)
            )
        }
        opening = task
        defer { opening = nil }
        do {
            let loaded = try await task.value
            workspace = loaded
            if captureOnOpen { requestCapture() }
            return loaded
        } catch {
            failure = error.localizedDescription
            return nil
        }
    }

    func requestCapture() {
        captureOnOpen = workspace == nil
        workspace?.showCapture = true
    }

    func activate() async {
        guard let workspace = await load() else { return }
        await workspace.activate()
    }

    func enterBackground() {
        guard let workspace else { return }
        scheduleRefresh(workspace)
        let app = UIApplication.shared
        let token = app.beginBackgroundTask(withName: "Save page")
        Task {
            defer { if token != .invalid { app.endBackgroundTask(token) } }
            do { try await workspace.flushEditor?() } catch { workspace.report(error) }
        }
    }

    func backgroundRefresh() async {
        guard let workspace = await load() else { return }
        scheduleRefresh(workspace)
        await workspace.sync.synchronize()
    }

    private func scheduleRefresh(_ workspace: Workspace) {
        do {
            guard try workspace.vault.syncConfig() != nil else { return }
            let request = BGAppRefreshTaskRequest(identifier: Self.refreshID)
            request.earliestBeginDate = .now.addingTimeInterval(15 * 60)
            try BGTaskScheduler.shared.submit(request)
        } catch {
            Logger(subsystem: "dev.basa.ios", category: "sync").notice("Background refresh unavailable: \(error.localizedDescription)")
        }
    }
}
