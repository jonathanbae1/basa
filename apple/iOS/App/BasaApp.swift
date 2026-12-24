import BackgroundTasks
import SwiftUI
import OSLog
import UserNotifications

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
                        Label("Couldn’t open the workspace", systemImage: "folder.badge.questionmark")
                    } description: {
                        Text(failure)
                    } actions: {
                        Button("Try again") { Task { await session.activate() } }
                    }
                } else {
                    DelayedActivityMark(.waiting, label: "Opening workspace…")
                }
            }
            .tint(Color.basaAccent)
            .preferredColorScheme(appearance == "dark" ? .dark : appearance == "light" ? .light : nil)
            .onOpenURL { session.open($0) }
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
            // Any sync cycle, whoever started it, may have brought personal tasks or workspace settings.
            .onChange(of: workspace.sync.syncing) {
                if !workspace.sync.syncing { Task { await workspace.reloadShared() } }
            }
            .overlay(alignment: .bottom) {
                VStack(spacing: 8) {
                    if let saved = workspace.savedCapture, !workspace.showCapture {
                        notice("Saved in \(saved.destination)", action: "Open", id: "capture.open") {
                            workspace.savedCapture = nil
                            workspace.open(saved.id)
                        }
                        .task(id: saved.id) {
                            do { try await Task.sleep(for: .seconds(UIAccessibility.isVoiceOverRunning ? 8 : 3)) }
                            catch { return }
                            if workspace.savedCapture?.id == saved.id { workspace.savedCapture = nil }
                        }
                    }
                    if let completed = workspace.completedTask {
                        notice(completed.message, action: "Undo", id: "tasks.undo") {
                            Task { await workspace.undoCompletion() }
                        }
                        .task(id: completed) {
                            do { try await Task.sleep(for: .seconds(UIAccessibility.isVoiceOverRunning ? 20 : 8)) }
                            catch { return }
                            if workspace.completedTask == completed { workspace.completedTask = nil }
                        }
                    }
                }
                .padding(.horizontal, 20)
                // Above the dock, and above the bar of a running meeting.
                .padding(.bottom, workspace.meetings.isActive ? 140 : 84)
            }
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

    private func notice(_ text: String, action: LocalizedStringKey, id: String, perform: @escaping () -> Void) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                .accessibilityHidden(true)
            Text(text)
                .lineLimit(2)
            Button(action, action: perform)
                .fontWeight(.semibold)
                .frame(minWidth: 44, minHeight: 44)
                .accessibilityIdentifier(id)
        }
        .font(.subheadline)
        .padding(.horizontal, 16)
        .padding(.vertical, 4)
        .glassEffect(.regular.interactive(), in: .capsule)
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
    private var pageOnOpen: String?
    private let responses = ReminderResponses()

    init() {
        // Set before launch ends, or a tap that starts the app is lost.
        UNUserNotificationCenter.current().delegate = responses
        TaskReminders.registerActions()
        responses.respond = { [weak self] response in await self?.respond(to: response) }
    }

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
            if let pageOnOpen { openPage(pageOnOpen) }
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

    /// `basa://capture`, and `basa://page/<id>`, the link that Copy Link and `basa link` give.
    func open(_ url: URL) {
        guard url.scheme == "basa" else { return }
        if url.host == "capture" { requestCapture() }
        if url.host == "page" {
            let id = url.lastPathComponent
            guard !id.isEmpty, id.count <= 64, id.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") })
            else { return }
            openPage(id)
        }
    }

    private func openPage(_ id: String) {
        guard let workspace else { pageOnOpen = id; return }
        pageOnOpen = nil
        workspace.arrive { workspace.open(id) }
    }

    /// A tap on a reminder, or its Complete button, which runs without opening the app.
    private func respond(to response: ReminderResponse) async {
        guard let workspace = await load() else { return }
        await workspace.reminders.respond(to: response, in: workspace)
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
            // An edit made just before leaving may still wait for its reminder.
            await workspace.reminders.settle(in: workspace)
        }
    }

    func backgroundRefresh() async {
        guard let workspace = await load() else { return }
        scheduleRefresh(workspace)
        await workspace.sync.synchronize()
        // Reminders follow what the cycle brought, also while the app stays in the background.
        await workspace.reloadShared()
        await workspace.reminders.settle(in: workspace)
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
