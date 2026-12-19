import Foundation
import Observation

enum Route: Hashable {
    case home, tasks, inbox, search, templates, settings, trash, files, tags
    case page(String), history(String), run(String), tag(String)
}

@MainActor @Observable
final class Workspace {
    let vault: VaultHandle
    let root: URL
    let sync: HubSync
    private(set) var pages: [FfiPageNode]
    private(set) var generation: UInt64
    private(set) var favorites: [String]
    private(set) var recent: [String]
    private(set) var route: Route = .home
    var errorMessage: String?
    var showCapture = false
    var revealTask: (pageID: String, index: Int)?
    @ObservationIgnored var flushEditor: (() async throws -> Void)?
    @ObservationIgnored private var subscription: UInt64?
    @ObservationIgnored private var history: [Route] = []
    @ObservationIgnored private var navigating = false
    @ObservationIgnored private var pendingSync: Task<Void, Never>?
    @ObservationIgnored private var refreshing = false
    @ObservationIgnored private var needsRefresh = false
    private let recentKey: String
    let reminders = TaskReminders()

    static func load(root: URL, state: URL) async throws -> Workspace {
        let (vault, snapshot) = try await Task.detached(priority: .userInitiated) {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            let vault = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
            return (vault, VaultSnapshot(vault))
        }.value
        let workspace = Workspace(vault: vault, root: root, snapshot: snapshot)
        let events = VaultEvents { [weak workspace] event in workspace?.changed(event) }
        workspace.subscription = await Task.detached {
            vault.subscribe(subscriber: events)
        }.value
        if vault.indexGeneration() != snapshot.generation { workspace.refresh() }
        return workspace
    }

    private init(vault: VaultHandle, root: URL, snapshot: VaultSnapshot) {
        self.root = root
        self.vault = vault
        sync = HubSync(vault: vault, root: root)
        pages = snapshot.pages
        generation = snapshot.generation
        favorites = snapshot.favorites
        let key = "recent.\(vault.stateKey())"
        recentKey = key
        recent = UserDefaults.standard.stringArray(forKey: key) ?? []
    }

    deinit {
        pendingSync?.cancel()
        if let subscription { vault.unsubscribe(token: subscription) }
    }

    func perform<T>(_ work: @escaping (VaultHandle) throws -> T) async throws -> T {
        try await Task.detached(priority: .userInitiated) { [vault] in try work(vault) }.value
    }

    func report(_ error: Error) {
        if error is CancellationError { return }
        switch error as? VaultError {
        case let .Io(_, message), let .InvalidArgument(_, message), let .WriteRefused(message):
            errorMessage = message
        case .PageNotFound:
            errorMessage = "This page no longer exists."
        case .NotADirectory:
            errorMessage = "The vault is not a folder."
        case .Internal:
            errorMessage = "Basa couldn’t complete the change. Reopen the page and try again."
        default:
            errorMessage = error.localizedDescription
        }
    }

    func refresh() {
        needsRefresh = true
        guard !refreshing else { return }
        refreshing = true
        Task {
            defer { refreshing = false }
            while needsRefresh {
                needsRefresh = false
                let next = await Task.detached(priority: .userInitiated) { [vault] in VaultSnapshot(vault) }.value
                pages = next.pages
                favorites = next.favorites
                generation = next.generation
            }
        }
    }

    private func changed(_ event: FfiChangeEvent) {
        if event.generation > generation { refresh() }
        if !event.removed.isEmpty {
            let removed = Set(event.removed)
            history.removeAll { route in
                switch route {
                case let .page(id), let .history(id): return removed.contains(id)
                default: return false
                }
            }
        }
        reminders.schedule(in: self)
        guard event.origin != .sync else { return }
        pendingSync?.cancel()
        pendingSync = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            await self?.sync.synchronize()
        }
    }

    func activate() async {
        do { try await importCaptures() } catch { report(error) }
        reminders.schedule(in: self)
        await sync.synchronize()
    }

    func open(_ id: String) { go(.page(id)) }

    func go(_ target: Route) {
        guard route != target else { return }
        navigate { target }
    }

    func back() {
        navigate(remember: false) {
            while let destination = self.history.popLast() {
                if case let .page(id) = destination, !self.pages.contains(where: { $0.id == id }) { continue }
                return destination
            }
            return .home
        }
    }

    func today() {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.dateFormat = "yyyy-MM-dd"
        let date = formatter.string(from: .now)
        navigate {
            let note = try await self.perform { try $0.today(localDate: date) }
            return .page(note.pageId)
        }
    }

    func newPage(parentID: String? = nil) {
        navigate {
            let id = try await self.perform { try $0.createBlankPage(parentID: parentID) }
            return .page(id)
        }
    }

    /// A failed or still-pending save must not unmount the editor or consume Back.
    private func navigate(remember: Bool = true, to destination: @escaping () async throws -> Route) {
        guard !navigating else { return }
        navigating = true
        Task {
            defer { navigating = false }
            do {
                try await flushEditor?()
                let next = try await destination()
                guard next != route else { return }
                if next == .home {
                    history.removeAll()
                } else if remember {
                    history.append(route)
                }
                route = next
                if case let .page(id) = next {
                    recent.removeAll { $0 == id }
                    recent.insert(id, at: 0)
                    recent = Array(recent.prefix(20))
                    UserDefaults.standard.set(recent, forKey: recentKey)
                }
            } catch { report(error) }
        }
    }

    func toggleFavorite(_ id: String) {
        let add = !favorites.contains(id)
        Task {
            do {
                try await flushEditor?()
                _ = try await perform { vault in
                    try vault.apply([["type": "page.setFavorite", "id": id, "favorite": add]])
                }
                Feedback.selection()
            } catch { report(error) }
        }
    }
}
