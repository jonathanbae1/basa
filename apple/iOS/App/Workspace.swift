import Foundation
import Observation

struct SavedCapture: Identifiable {
    let id: String
    let destination: String
}

enum Route: Hashable {
    case home, tasks, inbox, search, templates, trash, files, tags, calendar, meetings
    /// The graph of the whole vault, or around one page.
    case graph(String?)
    case page(String), history(String), run(String), tag(String)

    static let tabs: [(route: Route, icon: String, key: String)] = [
        (.home, "house", "home"),
        (.search, "magnifyingglass", "search"),
        (.tasks, "checkmark.circle", "tasks"),
        (.inbox, "tray", "inbox")
    ]
    var tabIndex: Int? { Self.tabs.firstIndex { $0.route == self } }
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
    private(set) var wentBack = false
    private(set) var navigating = false
    var searchQuery = ""
    let chrome = ScrollChrome()
    var canGoBack: Bool { !history.isEmpty }
    var canGoForward: Bool { !future.isEmpty }
    var errorMessage: String?
    var showCapture = false
    var showSettings = false
    /// The recorder covers the workspace. Closing it only minimizes: `meetings` owns the recording.
    var showMeeting = false
    var assistant: AssistantRequest?
    /// The conversation and its draft outlive the sheet.
    let assistantSession = AssistantSession()
    let meetings = MeetingSession()
    var pageSheet: PageSheet?
    var pagePrompt: PagePrompt?
    /// One page command runs at a time, wherever it was started.
    var working = false
    var savedCapture: SavedCapture?
    private(set) var settings = FfiWorkspaceSettings(name: nil, icon: nil, color: nil, home: [])
    private(set) var personal = FfiPersonalTasks(tasks: [], lists: [])
    /// Why the shared tasks or settings could not be read. Nothing is saved over what could not be read.
    private(set) var personalFailure: String?
    /// `personal` is what the vault holds, not what it held before a failed read or before the first one.
    private(set) var personalReady = false
    private(set) var settingsFailure: String?
    /// The folder the drawer and Search are narrowed to, on this iPhone only.
    private(set) var focusedFolder: String?
    let events = CalendarEvents()
    var revealTask: (pageID: String, index: Int)?
    /// A personal task to show in Tasks.
    var revealPersonal: String?
    /// What Tasks shows. The screen itself goes away while a page is open.
    var taskFilter = TaskFilter()
    /// The task being ticked or reopened. One at a time: two changes of one page would refuse each other.
    var changingTask: TaskItem.ID?
    /// The last tick, while it can be undone.
    var completedTask: CompletedTask?
    /// The open forms with unsaved text, and where to go once they are closed (`arrive`).
    @ObservationIgnored var drafts: Set<UUID> = []
    @ObservationIgnored var arrival: (() -> Void)?
    // Scroll and selection outlive the web view when a native destination replaces it.
    @ObservationIgnored var editorViews: [String: EditorMessage] = [:]
    @ObservationIgnored var flushEditor: (() async throws -> Void)?
    /// What is selected in the open page, and the open page as a PDF. Set while the editor is mounted.
    @ObservationIgnored var selectedText: (() async -> String?)?
    @ObservationIgnored var printPage: ((_ title: String) async throws -> URL)?
    /// Fills the open, empty page from a template or a starter.
    @ObservationIgnored var fillPage: ((_ id: String, _ fields: [String: Any]) async throws -> Void)?
    /// The open page draws again with the editor preferences of this iPhone.
    @ObservationIgnored var preferencesChanged: (() -> Void)?
    @ObservationIgnored private var subscription: UInt64?
    private var history: [Route] = []
    private var future: [Route] = []
    @ObservationIgnored private var pendingSync: Task<Void, Never>?
    @ObservationIgnored private var refreshing = false
    @ObservationIgnored private var needsRefresh = false
    private let recentKey: String
    private let focusKey: String
    private let meetingNotesKey: String
    /// Where new meeting notes go, as last chosen in the recorder. Kept on this iPhone for this workspace; nil is the
    /// top level.
    var meetingNotesParent: String? {
        didSet { UserDefaults.standard.set(meetingNotesParent, forKey: meetingNotesKey) }
    }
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
        await workspace.reloadShared()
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
        focusKey = "focus.\(vault.stateKey())"
        focusedFolder = UserDefaults.standard.string(forKey: focusKey)
        meetingNotesKey = "meetingNotesParent.\(vault.stateKey())"
        meetingNotesParent = UserDefaults.standard.string(forKey: meetingNotesKey)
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
        Feedback.error()
        errorMessage = Self.message(for: error)
    }

    static func message(for error: Error) -> String {
        switch error as? VaultError {
        case let .Io(_, message), let .InvalidArgument(_, message), let .WriteRefused(message): message
        case .PageNotFound: "This page no longer exists."
        case .NotADirectory: "The workspace is not a folder."
        case .Internal: "Basa couldn’t complete the change. Reopen the page and try again."
        default: error.localizedDescription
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
            for id in removed { editorViews.removeValue(forKey: id) }
            func deleted(_ route: Route) -> Bool {
                switch route {
                case let .page(id), let .history(id): return removed.contains(id)
                default: return false
                }
            }
            history.removeAll(where: deleted)
            future.removeAll(where: deleted)
        }
        reminders.schedule(in: self)
        guard event.origin != .sync else { return }
        scheduleSync()
    }

    /// Personal tasks and workspace settings are files without a page: no page event follows a change of them.
    func reloadShared() async {
        do {
            personal = try await perform { try $0.personalTasks() }
            personalFailure = nil
            personalReady = true
        } catch {
            personalFailure = Self.message(for: error)
            personalReady = false
        }
        do {
            settings = try await perform { try $0.workspaceSettings() }
            settingsFailure = nil
        } catch { settingsFailure = Self.message(for: error) }
        reminders.schedule(in: self)
    }

    func scheduleSync() {
        pendingSync?.cancel()
        pendingSync = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            await self?.sync.synchronize()
        }
    }

    func activate() async {
        do { try await importCaptures() } catch { report(error) }
        await reloadShared()
        await sync.synchronize()
    }

    func focus(on folder: String?) {
        focusedFolder = folder
        UserDefaults.standard.set(folder, forKey: focusKey)
    }

    func open(_ id: String) { go(.page(id)) }

    func go(_ target: Route) {
        guard route != target, !navigating else { return }
        // A horizontal tab switch has no document to flush. Commit it in the
        // gesture's own transaction so the content and selection settle together.
        if route.tabIndex != nil, target.tabIndex != nil {
            future.removeAll()
            history.removeAll()
            present(target, goingBack: false)
        } else {
            navigate { target }
        }
    }

    func back() {
        navigate(.back) { self.history.last ?? .home }
    }

    func forward() {
        guard canGoForward else { return }
        navigate(.forward) { self.future.last ?? self.route }
    }

    func today() { dailyNote(on: TaskDate.day(.now)) }

    func dailyNote(on date: String) {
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

    func newDatabase(parentID: String? = nil) {
        navigate {
            let id = try await self.perform { try $0.createDatabase(parentID: parentID) }
            return .page(id)
        }
    }

    private enum Direction { case visit, back, forward }

    /// Commit both stacks together only after the editor and destination succeed.
    private func navigate(_ direction: Direction = .visit, to destination: @escaping () async throws -> Route) {
        guard !navigating else { return }
        navigating = true
        Task {
            defer { navigating = false }
            do {
                try await flushEditor?()
                let next = try await destination()
                guard next != route else { return }
                switch direction {
                case .visit:
                    future.removeAll()
                    if next == .home { history.removeAll() } else { history.append(route) }
                case .back:
                    _ = history.popLast()
                    future.append(route)
                case .forward:
                    _ = future.popLast()
                    history.append(route)
                }
                present(next, goingBack: direction == .back)
                if case let .page(id) = next {
                    recent.removeAll { $0 == id }
                    recent.insert(id, at: 0)
                    recent = Array(recent.prefix(20))
                    UserDefaults.standard.set(recent, forKey: recentKey)
                }
            } catch { report(error) }
        }
    }

    private func present(_ target: Route, goingBack: Bool) {
        wentBack = goingBack
        chrome.reset()
        savedCapture = nil
        route = target
    }

    func toggleFavorite(_ id: String) { pin([id], !favorites.contains(id)) }
}
