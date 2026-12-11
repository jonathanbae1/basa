import Foundation
import Observation

// New in Basa: the model of the template picker, the large sheet a card of the gallery opens. Its left
// side lists every template, grouped as the gallery groups them (the vault's templates, the rows of each database, then the
// starters by category); its right side draws the selected template read-only (`TemplatePreviewHost`).
//
// A template of the vault is drawn from the open vault. A starter is drawn from a temporary vault: an empty vault is opened
// and the starter is instantiated in it as Use does (`PreviewVault`), and that vault is closed and deleted when the selection
// changes or the picker closes, so at most one temporary vault exists at a time and none outlives the picker. The model does not write to the
// vault; "Use" hands the choice to `onUse` (`AppState.useTemplate`), which is the gallery's own path.

/// The groups of starters, as the gallery and the picker list them.
enum StarterCategories {
    /// The categories the starters name, in the order they are listed; any other follows by name, and a starter without one
    /// is listed last as "Other".
    static let order = ["Personal", "Work", "School", "Creative", "Home"]
    static let fallback = "Other"

    /// The starters by category, each category in the order the starters came in.
    static func groups(_ starters: [TemplateStarter]) -> [(category: String, starters: [TemplateStarter])] {
        let named = Dictionary(grouping: starters) { $0.category.isEmpty ? fallback : $0.category }
        func rank(_ category: String) -> Int {
            if let at = order.firstIndex(of: category) { return at }
            return category == fallback ? order.count + 1 : order.count
        }
        return named.keys.sorted { a, b in
            rank(a) != rank(b) ? rank(a) < rank(b) : a.localizedStandardCompare(b) == .orderedAscending
        }.map { ($0, named[$0] ?? []) }
    }

    /// The heading of a category: the named categories are translated, any other is shown as the starter names it.
    static func title(of category: String) -> String {
        switch category {
        case "Personal": String(localized: "Personal")
        case "Work": String(localized: "Work")
        case "School": String(localized: "School")
        case "Creative": String(localized: "Creative")
        case "Home": String(localized: "Home")
        case fallback: String(localized: "Other")
        default: category
        }
    }
}

/// The keys the picker answers, whatever the web view does with the keys it is given. Which key press is which is the
/// Mac's (Mac/TemplatePickerView.swift).
enum TemplatePickerKey: Equatable {
    case previous, next, use, close
}

/// Where the gallery's Use puts its page (`AppState.perform(.fromTemplate, under:, inNewTab:)`): the top level of the vault and
/// the selected tab unless "From Template…" was asked from a parent's New subpage or for a new tab.
struct TemplatesTarget: Equatable {
    var parent: PageID?
    var inNewTab = false
}

/// The new page whose "Browse templates…" is open: the template picker over it fills this page.
struct TemplateApplyRequest: Identifiable, Equatable {
    var pageID: PageID
    var id: PageID { pageID }
}

@MainActor @Observable
final class TemplatePickerModel {
    struct Entry: Identifiable, Equatable {
        var choice: TemplateChoice
        var title: String
        var icon: String?
        var badge: String?

        var id: String { choice.id }
    }

    struct Group: Identifiable, Equatable {
        var id: String
        var title: String
        var entries: [Entry]
    }

    /// What the header of the preview says of the selected template.
    struct Detail: Equatable {
        var title: String
        var icon: String?
        var kind: String
        var summary: String
    }

    let templates: TemplatesModel
    /// The page the picker fills with the choice (`page.applyTemplate`), when it was opened from a new page's "Browse
    /// templates…"; `nil` in the gallery, which makes a new page. A picker that fills a page lists what can fill one: the
    /// templates of pages and the starters, not the rows of a database.
    let target: PageID?
    /// The web host of the picker: made by `prepare()` and dropped by `shutdown()`.
    private(set) var host: TemplatePreviewHost?
    /// Why the selected template cannot be drawn, when it cannot.
    private(set) var failure: String?

    @ObservationIgnored private let store: any VaultStore
    @ObservationIgnored private let openStarter: (TemplateStarter) async throws -> PreviewVault
    @ObservationIgnored private let makeHost: () -> TemplatePreviewHost
    @ObservationIgnored private let onUse: (TemplateChoice) -> Void
    /// Called when the picker is closed without a choice (the close button, Escape); the sheet of a filled page goes with it.
    @ObservationIgnored private let onClose: (() -> Void)?
    /// The temporary vault of the starter on screen.
    @ObservationIgnored private var vault: PreviewVault?
    /// What the last request asked to be on screen.
    @ObservationIgnored private var showing: TemplateChoice?
    /// The requests run one after another, so a vault is closed before the next is opened.
    @ObservationIgnored private var chain: Task<Void, Never>?

    /// - Parameters:
    ///   - store: the open vault, which the templates of the vault are drawn from.
    ///   - target: the page a choice fills; `nil` makes a new page.
    ///   - openStarter: opens a starter as a temporary vault.
    ///   - makeHost: makes the web host, once per picker session.
    ///   - onUse: makes the page, database or row of a choice and shows it, or fills the target.
    ///   - onClose: the picker was closed without a choice.
    init(
        templates: TemplatesModel, store: any VaultStore, target: PageID? = nil,
        openStarter: @escaping (TemplateStarter) async throws -> PreviewVault,
        makeHost: @escaping () -> TemplatePreviewHost, onUse: @escaping (TemplateChoice) -> Void,
        onClose: (() -> Void)? = nil
    ) {
        self.templates = templates
        self.store = store
        self.target = target
        self.openStarter = openStarter
        self.makeHost = makeHost
        self.onUse = onUse
        self.onClose = onClose
    }

    /// The picker of the app: starters opened by the core in a temporary vault, the editor in one web view that keeps nothing,
    /// the editor preferences of the open vault.
    convenience init(
        templates: TemplatesModel, store: any VaultStore, target: PageID? = nil, onUse: @escaping (TemplateChoice) -> Void,
        onClose: (() -> Void)? = nil
    ) {
        let root = store.vaultRoot
        self.init(
            templates: templates, store: store, target: target,
            openStarter: { starter in
                try await PreviewVault.open(folder: starter.folder, name: starter.folder.lastPathComponent) { vault, state in
                    try await FFIVaultStore.open(path: vault.path, stateRoot: state.path)
                }
            },
            makeHost: { TemplatePreviewHost.makeWeb(preferences: { Self.preferences(of: root) }) },
            onUse: onUse, onClose: onClose
        )
    }

    /// The preferences the user chose for the vault, or the defaults.
    static func preferences(of root: URL?) -> [String: Any] {
        guard let preferences = VaultPreferences(root: root) else { return VaultPreferences.defaults }
        return preferences.values(stored: (try? preferences.stored()) ?? [:])
    }

    // MARK: The list

    var groups: [Group] {
        var groups: [Group] = []
        let index = templates.index
        if !index.pageTemplates.isEmpty {
            groups.append(Group(id: "vault", title: String(localized: "In this vault"), entries: index.pageTemplates.map { entry($0, isDefault: false) }))
        }
        if target == nil {
            for database in index.databases {
                groups.append(Group(
                    id: "database:" + database.id,
                    title: String(localized: "Rows of \(database.title.isEmpty ? String(localized: "Untitled") : database.title)"),
                    entries: database.templates.map { entry($0, isDefault: $0.id == database.defaultTemplate) }
                ))
            }
        }
        for (category, starters) in StarterCategories.groups(templates.starters) {
            groups.append(Group(id: "category:" + category, title: StarterCategories.title(of: category), entries: starters.map { starter in
                Entry(choice: .starter(starter.id), title: starter.title, icon: starter.icon, badge: starter.isDatabase ? String(localized: "Database") : nil)
            }))
        }
        return groups
    }

    /// Every entry in the order the keys move through them.
    var entries: [Entry] { groups.flatMap(\.entries) }

    var selection: TemplateChoice? { templates.selection }

    var detail: Detail? {
        if let starter = templates.selectedStarter {
            return Detail(
                title: starter.title, icon: starter.icon, kind: starter.isDatabase ? String(localized: "Database with its views") : String(localized: "Page"),
                summary: starter.summary
            )
        }
        if let template = templates.selectedTemplate {
            let kind: String
            if let database = templates.index.database(of: template) {
                kind = String(localized: "Makes a row of \(database.title.isEmpty ? String(localized: "Untitled") : database.title)")
            } else {
                kind = template.isDatabase ? String(localized: "Makes a database") : String(localized: "Makes a page")
            }
            return Detail(title: template.displayTitle, icon: template.icon, kind: kind, summary: template.summary)
        }
        return nil
    }

    private func entry(_ template: VaultTemplate, isDefault: Bool) -> Entry {
        Entry(
            choice: .vault(template.id), title: template.displayTitle, icon: template.icon,
            badge: isDefault ? String(localized: "Default") : (template.isDatabase ? String(localized: "Database") : nil)
        )
    }

    // MARK: Selecting

    /// Makes the web host, which starts loading the editor; the gallery calls it while it is on screen so that the first
    /// preview does not wait for the editor to load.
    func prepare() {
        if host == nil { host = makeHost() }
    }

    /// Selects `choice` (or nothing, which closes the picker) and shows it.
    func select(_ choice: TemplateChoice?) {
        templates.selection = choice
        refresh()
        if choice == nil { onClose?() }
    }

    /// Moves the selection one entry up or down the list; the first move selects the first or the last entry. It stops at the
    /// ends.
    func move(_ key: TemplatePickerKey) {
        let entries = entries
        guard !entries.isEmpty, key == .previous || key == .next else { return }
        let current = entries.firstIndex { $0.choice == selection }
        let last = entries.count - 1
        let target: Int
        if let at = current {
            target = key == .next ? min(at + 1, last) : max(at - 1, 0)
        } else {
            target = key == .next ? 0 : last
        }
        select(entries[target].choice)
    }

    /// Does what a key asks. Whether the key was one of the picker's is the answer.
    @discardableResult
    func handle(_ key: TemplatePickerKey) -> Bool {
        switch key {
        case .previous, .next: move(key)
        case .use: use()
        case .close: select(nil)
        }
        return true
    }

    /// Hands the selected template to `onUse`; it stays selected until the gallery has made the page, so that a refusal is
    /// shown with the preview still open.
    func use() {
        guard let choice = selection, !templates.isUsing else { return }
        onUse(choice)
    }

    /// Brings what is on screen in line with the selection: loads the selected template, or closes the temporary vault when
    /// nothing is selected. The view calls it whenever the selection changed, whoever changed it (`TemplatesModel.use` and
    /// `reload` clear it too).
    func refresh() {
        let wanted = selection
        guard wanted != showing else { return }
        showing = wanted
        let previous = chain
        chain = Task { [weak self] in
            await previous?.value
            await self?.apply(wanted)
        }
    }

    /// Waits until every request so far has been applied.
    func settled() async {
        await chain?.value
    }

    /// The gallery is gone: closes the sheet and the temporary vault and drops the web view.
    func shutdown() async {
        templates.selection = nil
        showing = nil
        let previous = chain
        chain = Task { [weak self] in
            await previous?.value
            await self?.apply(nil)
            self?.host = nil
        }
        await chain?.value
    }

    private func apply(_ wanted: TemplateChoice?) async {
        // a later request replaced this one before it ran: that one does the work
        guard showing == wanted else { return }
        host?.unload()
        failure = nil
        if let old = vault {
            vault = nil
            await old.close()
        }
        guard let wanted else { return }
        prepare()
        guard let host else { return }
        switch wanted {
        case .vault(let id):
            await host.present(TemplatePreviewContent(store: store, root: id, vaultRoot: store.vaultRoot))
        case .starter(let name):
            guard let starter = templates.starters.first(where: { $0.id == name }) else {
                failure = String(localized: "The starter “\(name)” is not in the app.")
                return
            }
            do {
                let opened = try await openStarter(starter)
                // the selection changed while the vault was being made: it is deleted unseen
                guard showing == wanted, let openedStore = opened.store else {
                    await opened.close()
                    return
                }
                vault = opened
                await host.present(TemplatePreviewContent(store: openedStore, root: opened.rootPage, vaultRoot: opened.vaultRoot))
            } catch {
                failure = PageActions.message(for: error)
            }
        }
    }

    /// The temporary vault of the starter on screen, for tests.
    var previewVault: PreviewVault? { vault }
}

extension TemplatePickerModel {
    /// The picker over a new page: its choice fills `pageID` (`AppState.applyTemplate`), and closing it without a choice closes
    /// its sheet (`AppState.applyRequest`).
    static func applying(to pageID: PageID, state: AppState, models: ShellModels) -> TemplatePickerModel {
        TemplatePickerModel(
            templates: models.templates, store: models.store, target: pageID,
            onUse: { [weak state] in state?.applyTemplate($0, to: pageID) },
            onClose: { [weak state] in state?.applyRequest = nil }
        )
    }
}
