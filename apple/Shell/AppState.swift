import Foundation
import Observation

// What the Mac window holds while the app runs. `OpenVaultModel` opens the vault
// (with an opener that constructs `FFIVaultStore`); every time a store opens, `AppState` builds the models
// of the views over it and starts listening to `VaultStore.changes()`. A change batch reloads the sidebar,
// the search results, the backlinks and the graph, and tells the page view that the store changed. The page view
// does not reload the open page for that: its `EditCoordinator` asks the core whether the file differs from what
// the editor holds, so the page's own writes never reload it. A page switch goes through the coordinator's leave
// protocol; when that is cancelled (a page that cannot be saved) the navigation goes back to the open page. Home and the
// graph remove the page view, so `Navigation` leaves the page before it shows them.

/// The launch arguments of the shell. On macOS, AppKit reads `-key value` pairs as defaults, so every flag
/// is written with a value: `-vault <path>` opens that vault at launch, `-fake-store YES` serves the views
/// from `FakeVaultStore` and opens no folder.
struct ShellLaunch {
    var vaultPath: String?
    var fakeStore: Bool
    var isolatesVaultRecents: Bool
    /// An automated probe run: it makes no repeating pages and schedules no reminders, so the vault it inspects is not touched.
    var automated: Bool

    init(arguments: [String] = ProcessInfo.processInfo.arguments) {
        func value(after flag: String) -> String? {
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else { return nil }
            return arguments[index + 1]
        }
        vaultPath = value(after: "-vault")
        fakeStore = value(after: "-fake-store").map { ["YES", "yes", "true", "1"].contains($0) } ?? false
        isolatesVaultRecents = ["-vault", "-m4-control", "-m3-probe"].contains { arguments.contains($0) }
        automated = ["-m4-control", "-m3-probe"].contains { arguments.contains($0) }
    }
}

/// The models of the views over one open store.
@MainActor
final class ShellModels {
    let store: any VaultStore
    let tabs: Tabs
    let sidebar: SidebarModel
    let search: SearchModel
    let backlinks: BacklinksModel
    let graph: GraphModel
    /// The page commands the shell sends itself (rename, icon, favorite, trash, move, duplicate, task check).
    let commands: PageCommands
    let favorites: FavoritesModel
    let tasks: TasksModel
    let tags: TagsModel
    let trash: TrashModel
    /// The files of the vault that are not pages (the Files route).
    let files: FilesModel
    /// What the page menus, the star and the Trash toast do to a page.
    let actions: PageActions
    /// The calendar route: a month or a week of notes, tasks and events.
    let calendar: CalendarModel
    /// What agents changed in the last seven days and what of it the person has read (the Inbox route and its sidebar badge).
    let inbox: InboxModel
    /// Sync with the hub: off until the vault has a hub and a token, and always off for a store that cannot sync.
    let sync: SyncModel
    /// The template gallery: the vault's templates and the starters of the app.
    let templates: TemplatesModel

    /// `calendars` is the app's, not the vault's, so it outlives the models and is passed in; `nil` (tests, previews) is an
    /// empty static source. Not a default argument: those are evaluated outside the main actor.
    init(store: any VaultStore, tabs: Tabs, calendars: CalendarsModel? = nil, starters: [TemplateStarter]? = nil) {
        let calendars = calendars ?? CalendarsModel(source: StaticEventSource())
        self.store = store
        self.tabs = tabs
        sidebar = SidebarModel(store: store, tabs: tabs)
        search = SearchModel(store: store, tabs: tabs)
        backlinks = BacklinksModel(store: store, tabs: tabs)
        graph = GraphModel(store: store, tabs: tabs, options: GraphModel.savedOptions)
        commands = PageCommands(store: store)
        favorites = FavoritesModel(store: store)
        tasks = TasksModel(store: store, commands: commands)
        tags = TagsModel(store: store)
        trash = TrashModel(store: store, commands: commands)
        files = FilesModel(store: store)
        actions = PageActions(store: store, commands: commands, tabs: tabs, sidebar: sidebar, favorites: favorites)
        calendar = CalendarModel(store: store, tabs: tabs, sidebar: sidebar, tasks: tasks, calendars: calendars)
        inbox = InboxModel(store: store)
        templates = TemplatesModel(store: store, commands: commands, starters: starters ?? StarterLibrary.bundled())
        sync = SyncModel(engine: store as? any VaultSyncing, tokenAccount: SyncTokenAccount.of(store))
    }
}

/// A request to show the ⌘P palette with a starting query (">" for the commands).
struct PaletteRequest: Equatable {
    var query: String
    /// Distinguishes two requests with the same query, so the palette takes the query again.
    var serial: Int
}

@MainActor @Observable
final class AppState {
    let openVault: OpenVaultModel
    /// The colors and emojis of the vaults in the vault switcher: settings of this device, never stored in a vault.
    let vaultAppearances: VaultAppearances
    /// The calendars of the Mac, shared by every vault. Nothing here asks for access: only a button calls `connect()`.
    let calendars: CalendarsModel
    /// The tabs of the open vault; one Home tab while none is open.
    private(set) var tabs = Tabs()
    /// The models over the open store, or `nil` while no vault is open.
    private(set) var models: ShellModels?
    /// Counts the change batches; the page view sends the mirror again and has the core check the open page when it changes.
    private(set) var pageRefresh = 0
    /// The last failure of an action that has no view of its own (the Today button).
    private(set) var errorMessage: String?
    /// What the last run of the repeating templates made or could not make (`RepeatReport.message`); it goes by itself.
    private(set) var repeatNotice: String?
    /// The palette while it is shown, `nil` while it is closed.
    var palette: PaletteRequest?
    /// The vault-relative path of the `.html` file previewed over the window (the Open button of its frame), `nil` while
    /// no preview is shown.
    var htmlPreview: String?
    /// Whether the backlinks popover of the page menu is open (also toggled by the View menu).
    var backlinksOpen = false
    /// The new page whose "Browse templates…" is open: the template picker over it, which fills that page.
    var applyRequest: TemplateApplyRequest?
    /// Whether the popover that sets the open vault's color and emoji is shown (Vault Appearance… of the vault menu).
    var vaultAppearanceShown = false
    /// Why a new vault could not be made while another vault is open, shown over the window; the welcome window shows the
    /// reason itself, in `OpenVaultModel.errorMessage`.
    var vaultProblem: String?
    #if os(macOS)
    /// Whether the Mac's new-vault import sheet is shown.
    var notionImportShown = false
    #endif
    /// The daily note the last finished Today action returned, `nil` when it failed (read by the model probe).
    @ObservationIgnored private(set) var lastDailyNote: DailyNote?
    /// Counts the Today actions that have finished, with or without an error (read by the model probe).
    @ObservationIgnored private(set) var todayFinished = 0

    @ObservationIgnored private let launch: ShellLaunch
    @ObservationIgnored private var started = false
    @ObservationIgnored private var listener: Task<Void, Never>?
    @ObservationIgnored private var repeatRunner: RepeatRunner?
    @ObservationIgnored private var repeatNoticeTimer: Task<Void, Never>?
    /// Markdown files the system asked the app to open (`openDocuments`), until the open vault can take them.
    @ObservationIgnored private var pendingDocuments: [URL] = []
    @ObservationIgnored private var openingDocuments = false
    /// `start()` has run to its end: a vault is open, or the welcome window is waiting for one.
    @ObservationIgnored private var startFinished = false

    init(
        picker: any VaultFolderPicking,
        launch: ShellLaunch = ShellLaunch(),
        opener: @escaping OpenVaultModel.Opener = { path in try await FFIVaultStore.open(path: path) },
        events: (any EventSource)? = nil
    ) {
        self.launch = launch
        calendars = CalendarsModel(source: events ?? EventSources.live(launch: launch))
        vaultAppearances = VaultAppearances(store: VaultAppearanceStore(launch: launch))
        // The opener runs inside `OpenVaultModel` and cannot name `self` before every property is set.
        let back = WeakAppState()
        openVault = OpenVaultModel(picker: picker, opener: { path in
            let store = try await opener(path)
            // Replacing the vault removes the open page without a page switch, so it is left first, as for one: the
            // editor is flushed (a typed title included) and the command batches are drained. A refused or unsettled
            // save keeps the vault and the page with its edits; the store just opened is dropped.
            guard await EditCoordinator.leaveAll(.pageSwitch) else { throw VaultSwitchCancelled() }
            back.state?.attach(store)
            return store
        }, recentVaults: RecentVaultsStore(launch: launch))
        back.state = self
        // a click on a reminder's notification opens its vault and page; set before the app finishes launching, which may be
        // the click that launched it
        ReminderNotificationDelegate.install()
        ReminderNotificationDelegate.onOpen = { [weak self] vault, page in await self?.openReminder(vaultPath: vault, pageID: page) }
    }

    /// The selected tab's navigation.
    var navigation: Navigation { tabs.navigation }

    /// Applies the launch arguments. Runs once.
    func start() async {
        guard !started else { return }
        started = true
        DeferredDefaults.pruneStale()
        #if os(macOS)
        if let probe = ModelProbeLaunch.fromLaunch() {
            await ModelProbe.run(probe, state: self)
        }
        #endif
        if launch.fakeStore {
            attach(FakeVaultStore())
        } else if let path = launch.vaultPath {
            if await openVault.open(path: path) {
                #if os(macOS)
                AppIdentity.writeIfRequested(vaultPath: path)
                #endif
            }
        } else if !launch.automated, openVault.lastPath != nil {
            // a plain launch opens the vault that was open last; the welcome window is left for a first run or a vault
            // that no longer opens (it shows why)
            await openVault.reopenLast()
        }
        startFinished = true
        await openPendingDocuments()
    }

    /// Markdown files Finder (Open With, or a double click once Basa is the default) or `open` handed to the app. A file inside
    /// the open vault opens its page in a tab; a file outside it is imported as a new top-level page, which opens. They wait
    /// for the launch to finish, so a file that started the app is handled once the last vault is open.
    func openDocuments(_ urls: [URL]) {
        pendingDocuments += MarkdownImport.markdownFiles(in: urls)
        guard startFinished, !pendingDocuments.isEmpty else { return }
        Task { await openPendingDocuments() }
    }

    private func openPendingDocuments() async {
        guard !openingDocuments else { return }
        openingDocuments = true
        defer { openingDocuments = false }
        while !pendingDocuments.isEmpty {
            let urls = pendingDocuments
            pendingDocuments = []
            await open(documents: urls)
        }
    }

    /// With no vault open, the open-vault flow (the folder picker) runs first, and the files follow once a vault is open; a
    /// cancelled picker drops them.
    private func open(documents urls: [URL]) async {
        if models == nil {
            guard await openVault.chooseAndOpen() else { return }
        }
        guard let models else { return }
        // the store's own answer: the sidebar's tree may be a read that a newer one replaced, or older than a page just made
        let tree: PageTree
        do {
            tree = PageTree(nodes: try await models.store.pageTree())
        } catch {
            models.actions.failure = PageActions.message(for: error)
            return
        }
        var pages: [PageID] = []
        var problems: [String] = []
        for url in urls {
            switch MarkdownImport.locate(url, vaultRoot: models.store.vaultRoot, tree: tree) {
            case .page(let id): pages.append(id)
            case .outside: pages += await models.actions.importMarkdown([url], under: nil)
            case .notAPage:
                let name = url.lastPathComponent
                problems.append(String(localized: "“\(name)” is inside the vault but is not one of its pages."))
            }
        }
        if !problems.isEmpty { models.actions.failure = problems.joined(separator: "\n") }
        let tabs = models.tabs
        for id in pages {
            if let tab = tabs.tabs.first(where: { $0.navigation.selectedID == id }) {
                tabs.select(tab.id)
            } else {
                tabs.newTab(.page(id))
            }
        }
    }

    /// Opens another vault from the vault menu: the vault at `path`, or a folder the person picks when it is `nil`.
    /// The open page is left first (see the opener in `init`).
    func switchVault(to path: String?) async {
        if let path { await openVault.open(path: path) } else { await openVault.chooseAndOpen() }
    }

    /// File ▸ New Vault…: asks where the new vault goes and what its folder is called, makes the folder and opens it.
    func newVault() async {
        guard let url = await openVault.pickNewVault() else { return }
        await createVault(at: url)
    }

    /// Makes the vault folder at `url` and opens it; a folder that is not new or empty is refused with its reason.
    @discardableResult
    func createVault(at url: URL) async -> Bool {
        let opened = await openVault.create(at: url)
        if opened {
            vaultProblem = nil
        } else if models != nil {
            vaultProblem = openVault.errorMessage
        }
        return opened
    }

    /// Makes `store` the open vault: new models, its stored tabs (else one Home tab), and a new change listener.
    func attach(_ store: any VaultStore) {
        listener?.cancel()
        pageRefresh = 0
        errorMessage = nil
        palette = nil
        htmlPreview = nil
        let built = WeakModels()
        let tabs = Tabs(root: store.vaultRoot, onPageShown: { built.models?.sidebar.recordOpened($0) },
                        restore: AppSettings.launchRoute == .lastTabs)
        let models = ShellModels(store: store, tabs: tabs, calendars: calendars)
        built.models = models
        models.sidebar.onToday = { [weak self] in self?.openToday() }
        // a page whose leave succeeded: New page's page that was never written to goes to the Trash
        EditCoordinator.onPageLeft = { [weak models] id in models?.actions.pageLeft(id) }
        // a quit or window close cancelled because a page command of the shell did not answer: Home has no page to show it
        EditCoordinator.onNativeDrainTimeout = { [weak self] message in self?.errorMessage = message }
        // the page view marks a page New page just made when it loads it, so the editor offers its templates (`loadPage.fresh`),
        // and answers the strip's choices that need the app: a starter of the bundle, and the template picker
        EditCoordinator.isFreshPage = { [weak models] id in models?.actions.isFresh(id) ?? false }
        TemplateStripFeature.hooks = TemplateStripFeature.Hooks(
            applyStarter: { [weak models] id, name in
                guard let templates = models?.templates else { return String(localized: "The vault is not open.") }
                return await templates.apply(.starter(name), to: id) ? nil : (templates.errorMessage ?? String(localized: "The template could not be applied."))
            },
            browse: { [weak self] id in self?.applyRequest = TemplateApplyRequest(pageID: id) }
        )
        backlinksOpen = false
        self.models?.sync.stop()
        self.tabs = tabs
        self.models = models
        models.sync.start()
        // reminders of the vault are scheduled with the system, and the templates that repeat make their pages, when a vault
        // opens (an automated probe run leaves its vault alone)
        repeatRunner?.stop()
        repeatRunner = nil
        repeatNoticeTimer?.cancel()
        repeatNotice = nil
        if !launch.automated, store.vaultRoot != nil {
            Task { await ReminderScheduler.shared.reconcile(store: store) }
            let runner = RepeatRunner(
                execute: { await store.execute(json: $0) }, isOn: { await RepeatSettings.isScheduler(mirror: { try await store.mirrorJSON() }) },
                onReport: { [weak self] in self?.showRepeatNotice($0) }
            )
            repeatRunner = runner
            runner.start()
        }
        EditorSettings.applyAppearance(of: VaultPreferences(root: store.vaultRoot))
        Task {
            // tabs restored with the vault may name pages deleted since; a tree that failed to read forgets nothing
            await models.sidebar.reload()
            guard models.sidebar.errorMessage == nil else { return }
            tabs.forgetMissing(keeping: Set(models.sidebar.tree.nodes.map(\.id)))
        }
        // Home shows the favorites and the open tasks, and the sidebar the favorites, so they are read with the vault
        Task {
            await models.favorites.reload()
            await models.tasks.reload()
            await models.inbox.reload()
        }
        listener = Task { [weak self] in
            for await change in store.changes() {
                guard let self, !Task.isCancelled else { return }
                await self.apply(change, to: models)
            }
        }
    }

    /// A click on a reminder's notification: the vault opens when it is not the open one, then the page.
    func openReminder(vaultPath: String, pageID: PageID) async {
        let open = models?.store.vaultRoot?.standardizedFileURL.resolvingSymlinksInPath().path
        if open != vaultPath {
            guard await openVault.open(path: vaultPath) else { return }
        }
        tabs.open(pageID)
    }

    /// Runs the repeating templates now: the Settings toggle was just turned on.
    func runRepeatingNow() {
        guard let runner = repeatRunner else { return }
        Task { await runner.run() }
    }

    private func showRepeatNotice(_ report: RepeatReport) {
        repeatNotice = report.message
        repeatNoticeTimer?.cancel()
        repeatNoticeTimer = Task { [weak self] in
            try? await Task.sleep(for: .seconds(15))
            guard !Task.isCancelled else { return }
            self?.repeatNotice = nil
        }
    }

    /// The Today button: finds or creates the daily note of the local date and selects its page.
    func openToday() {
        guard let store = models?.store else { return }
        Task {
            do {
                let note = try await store.today(on: Date())
                navigation.select(note.pageID)
                lastDailyNote = note
                errorMessage = nil
            } catch {
                lastDailyNote = nil
                errorMessage = error.localizedDescription
            }
            todayFinished += 1
        }
    }

    /// The daily note of `localDate` (`YYYY-MM-DD`), found or created, shown in the selected tab. A date mention in a page
    /// and the calendar both come here; a day the vault refuses (an invalid date, a locked vault) shows its reason.
    func openDay(_ localDate: String) {
        guard let calendar = models?.calendar else { return }
        Task {
            await calendar.openDay(localDate)
            errorMessage = calendar.errorMessage
        }
    }

    /// The New Page command: creates a page with the `page.create` command, through the same store call the editor's
    /// commands use, and shows it, in a new tab when `inNewTab`. Without `parent` the page is top-level; with one
    /// it is a subpage, and the sidebar expands the parent to show it.
    func createPage(under parent: PageID? = nil, title: String = "Untitled", inNewTab: Bool = false) {
        guard let store = models?.store else { return }
        let id = PageCommands.randomID()
        let create: [String: Any] = [
            "type": "page.create", "id": id, "parentId": parent.map { $0 as Any } ?? NSNull(),
            "now": (Date().timeIntervalSince1970 * 1000).rounded(), "title": title,
        ]
        let request: [String: Any] = [
            "type": "execute", "commandId": UUID().uuidString, "commands": [create], "bases": [id: NSNull()],
        ]
        // the page opens in the tab that asked for it, even when the reader switched tabs while the command ran
        let origin = navigation
        Task {
            do {
                let data = try JSONSerialization.data(withJSONObject: request)
                let result = await store.execute(json: String(decoding: data, as: UTF8.self))
                let object = try JSONSerialization.jsonObject(with: Data(result.utf8)) as? [String: Any]
                guard object?["ok"] as? Bool == true else {
                    throw VaultStoreError.writeRefused(message: object?["error"] as? String ?? String(localized: "The page could not be created."))
                }
                models?.actions.noteCreated(id)
                if inNewTab { tabs.newTab(.page(id)) } else { origin.select(id) }
                errorMessage = nil
            } catch {
                errorMessage = error.localizedDescription
            }
        }
    }

    /// The items of the New page menu of the sidebar (a blank page, today's note, a database, All Templates…) and the
    /// palette's matching commands. The menu lists the vault's first templates between the database and
    /// All Templates….
    enum NewItem: CaseIterable, Sendable {
        case page, today, database, fromTemplate

        var title: String {
            switch self {
            case .page: String(localized: "Blank Page")
            case .today: String(localized: "Today's Note")
            case .database: String(localized: "New Database")
            case .fromTemplate: String(localized: "All Templates…")
            }
        }

        var systemImage: String {
            switch self {
            case .page: "square.and.pencil"
            case .today: "sun.max"
            case .database: "tablecells"
            case .fromTemplate: Route.templates.systemImage
            }
        }

        var identifier: String {
            switch self {
            case .page: "sidebar.new.page"
            case .today: "sidebar.new.today"
            case .database: "sidebar.new.database"
            case .fromTemplate: "sidebar.new.template"
            }
        }
    }

    /// Does what an item of the New menu says: a page or a database at the top level (a subpage when `parent` is given),
    /// today's note, or the template gallery in the selected tab, whose Use then makes its page under `parent`, in a new
    /// tab when `inNewTab`.
    func perform(_ item: NewItem, under parent: PageID? = nil, inNewTab: Bool = false) {
        switch item {
        case .page: createPage(under: parent, inNewTab: inNewTab)
        case .today: openToday()
        case .database: createDatabase(under: parent, inNewTab: inNewTab)
        case .fromTemplate:
            // kept on the tab that shows the gallery until that tab leaves it
            navigation.templatesTarget = TemplatesTarget(parent: parent, inNewTab: inNewTab)
            navigation.show(.templates)
        }
    }

    /// New Database: a database page with a Table view, whose first column is the page title (Name), shown when made. The
    /// core makes it with the `page.create` command, as New Page does; it is not trashed when left empty, as a page is.
    func createDatabase(under parent: PageID? = nil, inNewTab: Bool = false) {
        guard let commands = models?.commands else { return }
        let origin = navigation
        Task {
            do {
                let id = try await commands.createDatabase(under: parent)
                if inNewTab { tabs.newTab(.page(id)) } else { origin.select(id) }
                errorMessage = nil
            } catch {
                errorMessage = PageActions.message(for: error)
            }
        }
    }

    /// Makes the page or database the gallery's choice describes, under `parent` (`nil`: the top level; a template of a
    /// database makes a row of it), and shows it in the selected tab, or in a new one when `inNewTab`.
    func useTemplate(_ choice: TemplateChoice, under parent: PageID? = nil, inNewTab: Bool = false) {
        guard let templates = models?.templates else { return }
        let gallery = navigation
        Task {
            guard let id = await templates.use(choice, under: parent) else { return }
            gallery.templatesTarget = TemplatesTarget()
            // in the tab that asked: the reader may have switched tabs while the command ran
            if inNewTab { tabs.newTab(.page(id)) } else { gallery.select(id) }
            errorMessage = nil
        }
    }

    /// The gallery's Use: `useTemplate` with the parent and tab "All Templates…" asked for in the tab that shows the gallery.
    func useGalleryChoice(_ choice: TemplateChoice) {
        let target = navigation.templatesTarget
        useTemplate(choice, under: target.parent, inNewTab: target.inNewTab)
    }

    /// Fills the empty page `page` with the choice of the template picker opened over it, and closes the picker. A refusal
    /// stays in the picker (`TemplatesModel.errorMessage`) and the page stays as it was.
    func applyTemplate(_ choice: TemplateChoice, to page: PageID) {
        guard let templates = models?.templates else { return }
        Task {
            guard await templates.apply(choice, to: page) else { return }
            applyRequest = nil
            errorMessage = nil
        }
    }

    /// The Search command (⌘P): the palette, with an empty query; `commands` starts it with ">" (⌘⇧P).
    func showPalette(commands: Bool = false, query: String? = nil) {
        palette = PaletteRequest(query: query ?? (commands ? ">" : ""), serial: (palette?.serial ?? 0) + 1)
    }

    private func apply(_ change: VaultChange, to models: ShellModels) async {
        guard self.models === models else { return }
        models.sync.vaultChanged(origin: change.origin)
        for id in change.removed { tabs.forget(id) }
        // a page adopted before the file it links shows that link as not synced yet; the file's arrival fills it in
        if !change.files.isEmpty {
            for session in tabs.tabs.compactMap({ $0.host?.session }) {
                _ = try? await session.send(.filesChanged(paths: change.files))
            }
        }
        await models.sidebar.reload()
        models.search.setQuery(models.search.query)
        await models.backlinks.reload()
        await models.graph.reload()
        await models.favorites.reload()
        await models.tasks.reload()
        await models.inbox.reload()
        // the tag and trash lists are read again by their views when they open; while one is shown it follows the vault
        let shown = Set(tabs.tabs.map(\.navigation.route))
        if shown.contains(.tags) || shown.contains(where: { if case .tag = $0 { true } else { false } }) {
            await models.tags.reload()
        }
        if shown.contains(.trash) { await models.trash.reload() }
        if shown.contains(.files) { await models.files.reload() }
        if shown.contains(.calendar) { await models.calendar.reload() }
        if shown.contains(.templates) { await models.templates.reload() }
        // a page trashed loses its reminders' requests, a page restored gets them back
        if !launch.automated { await ReminderScheduler.shared.reconcile(store: models.store) }
        pageRefresh += 1
    }
}

/// The open page could not be left (its save was refused or did not settle), so the other vault was not opened. The
/// page's status bar shows why.
struct VaultSwitchCancelled: LocalizedError {
    var errorDescription: String? { String(localized: "The open page could not be saved, so the vault was not switched.") }
}

@MainActor
private final class WeakAppState {
    weak var state: AppState?
}

@MainActor
private final class WeakModels {
    weak var models: ShellModels?
}
