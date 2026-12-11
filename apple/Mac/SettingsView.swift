import SwiftUI

// The Settings window (⌘,), after Obsidian's: a search field over a list of categories on the left, and the rows of the chosen
// category on the right. The window stays the `Settings` scene, so ⌘, the app menu's Settings and `openSettings()` keep working,
// and ⌘W closes it as it closes any window that is not the vault's. The rows are `SettingsRow`s in `SettingsGroup` cards; the
// list of them, which search filters, is `SettingsCatalog`.
//
// The categories are drawn here, as the vault sidebar draws its rows, not by a `List(selection:)`: a list draws its
// selection and its icons in the system accent, which showed beside controls in the vault's accent. The selected category
// has the vault accent's faint fill (`rowBackground`), and the arrow keys move it while the list has the focus. The list is a
// card with four rounded corners floating over the pane, which runs under it to the window's left edge; its shadow falls on
// the pane. The card is the theme's sidebar colour, or the under-page grey with no theme: no see-through material, which
// showed the desktop through it.
//
// The editor preferences it changes are the per-vault UserDefaults object the editor also reads and writes (`VaultPreferences`);
// the whole object goes to every open page after a change, so the open editor follows without a reload. The window keeps nothing
// in the vault: the one setting that is a page of it, `repeatScheduler`, is FORMAT REP-5's and unchanged.
//
// Accessibility identifiers: `settings.view`, `settings.search`, `settings.search.clear`, `settings.search.empty`,
// `settings.category.<id>`, `settings.tab.general|appearance|calendars|sync` (the panes that replaced the four tabs),
// `settings.empty`, `settings.error`, `settings.launchRoute`, `settings.reminders.status`, `settings.reminders.open`,
// `settings.font`, `settings.font.serifNote`, `settings.width`, `settings.colorful`, `settings.spellcheck`,
// `settings.readingMode`, `settings.theme`, `settings.accent.<name>`, `settings.sidebarDensity`, `settings.databaseRows`,
// `settings.files.reveal`, `settings.templates.open`, `settings.repeat`, `settings.calendars.connect`,
// `settings.calendar.<id>`, `settings.agents.reveal`, `settings.about.notice`. The Sync pane's are in SyncSettingsView.swift.

struct SettingsView: View {
    var state: AppState
    @AppStorage(AppSettings.settingsTabKey) private var storedCategory = SettingsCategory.general.rawValue
    @State private var query = ""
    @State private var vault = VaultSettingsModel(root: nil)
    @FocusState private var searchFocused: Bool

    private var root: URL? { state.models?.store.vaultRoot }
    private var searching: Bool { SettingsCatalog.isSearching(query) }

    var body: some View {
        ZStack(alignment: .topLeading) {
            SettingsDetail(state: state, vault: vault, category: SettingsCategory.stored(storedCategory), query: query) { category in
                choose(category)
            }
            .padding(.leading, Self.sidebarWidth + 2 * Self.inset)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .shellBackground(.window)
            sidebar
                .frame(width: Self.sidebarWidth)
                .frame(maxHeight: .infinity)
                .clipShape(Self.cardShape)
                .background { SettingsSidebarCard(shape: Self.cardShape) }
                .padding(Self.inset)
        }
        .frame(minWidth: 720, idealWidth: 800, minHeight: 480, idealHeight: 560)
        .onChange(of: root, initial: true) { _, root in vault = VaultSettingsModel(root: root) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("settings.view")
        .vaultAccent(root: root)
        // no title and no title bar backing, as in the vault window: the columns' colours run up to the window's top edge
        // (a system title bar stood as a grey band above a dark theme)
        .toolbar(removing: .title)
        .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
    }

    /// Shows `category` and ends a search: the list and the Open buttons of the results choose a place, not a filter.
    private func choose(_ category: SettingsCategory) {
        storedCategory = category.rawValue
        query = ""
    }

    private var sidebar: some View {
        VStack(spacing: 0) {
            searchField
            ScrollView {
                VStack(spacing: 1) {
                    ForEach(SettingsCategory.allCases) { category in
                        SettingsCategoryRow(category: category, isSelected: selected == category) { choose(category) }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
            }
            .focusable()
            .focusEffectDisabled()
            .onKeyPress(.upArrow) { step(-1) }
            .onKeyPress(.downArrow) { step(1) }
        }
    }

    private static let sidebarWidth: CGFloat = 220
    /// The gap around the list's card, as around the peeked sidebar (`SidebarPeekLayer`).
    private static let inset: CGFloat = 8
    private static let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)

    /// The category shown; none while a search shows its results.
    private var selected: SettingsCategory? { searching ? nil : SettingsCategory.stored(storedCategory) }

    /// Moves the selection `offset` categories, staying at the first and the last.
    private func step(_ offset: Int) -> KeyPress.Result {
        let all = SettingsCategory.allCases
        let index = selected.flatMap { all.firstIndex(of: $0) } ?? (offset > 0 ? -1 : all.count)
        choose(all[min(max(index + offset, 0), all.count - 1)])
        return .handled
    }

    private var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass")
                .foregroundStyle(.secondary)
            TextField("Search settings", text: $query)
                .textFieldStyle(.plain)
                .focused($searchFocused)
                .onExitCommand { query = "" }
                .accessibilityIdentifier("settings.search")
            if !query.isEmpty {
                Button {
                    query = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
                .accessibilityIdentifier("settings.search.clear")
            }
        }
        .padding(.horizontal, 8)
        .frame(height: 28)
        .background(RoundedRectangle(cornerRadius: 7).fill(Color.primary.opacity(0.06)))
        .padding(.horizontal, 12)
        .padding(.top, 12)
        .padding(.bottom, 6)
        // ⌘F: the window's own Find, which no menu declares
        .background {
            Button("Search Settings") { searchFocused = true }
                .keyboardShortcut("f")
                .opacity(0)
                .frame(width: 0, height: 0)
                .accessibilityHidden(true)
        }
    }
}

/// A category in the Settings window's list, drawn as a row of the vault sidebar.
private struct SettingsCategoryRow: View {
    let category: SettingsCategory
    let isSelected: Bool
    let action: () -> Void
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Button(action: action) {
            Label {
                Text(category.title)
                    .foregroundStyle(.primary)
            } icon: {
                Image(systemName: category.symbol)
                    .foregroundStyle(isSelected ? accent : .secondary)
                    .frame(width: 18)
            }
            .font(.system(size: 13, weight: isSelected ? .semibold : .regular))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 8)
            .frame(height: 28)
            .contentShape(Rectangle())
        }
        .hoverRowButton(isSelected: isSelected)
        .focusable(false)
        .accessibilityLabel(category.title)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityIdentifier("settings.category.\(category.id)")
    }
}

/// The list's card: its fill, a hairline edge and a shadow on the pane beside it. The shadow is the fill's alone, so it
/// does not blur the rows (`CardLook`).
private struct SettingsSidebarCard: View {
    let shape: RoundedRectangle
    @Environment(\.shellPalette) private var palette

    var body: some View {
        shape
            .fill(palette?.sidebar ?? Color(nsColor: .underPageBackgroundColor))
            .shadow(color: .black.opacity(0.28), radius: 16, x: 3, y: 0)
            .overlay(shape.strokeBorder(Color.primary.opacity(0.1)))
    }
}

/// The editor preferences of the open vault as the window shows them. With no vault open it holds the defaults, changes nothing
/// and says so (`isAvailable`).
@MainActor @Observable
final class VaultSettingsModel {
    let preferences: VaultPreferences?
    private(set) var values: [String: Any]
    var errorMessage: String?

    init(root: URL?) {
        let preferences = VaultPreferences(root: root)
        self.preferences = preferences
        values = preferences.map { $0.values(stored: (try? $0.stored()) ?? [:]) } ?? VaultPreferences.defaults
    }

    var isAvailable: Bool { preferences != nil }

    func text(_ key: String) -> String { values[key] as? String ?? "" }

    func flag(_ key: String) -> Bool { values[key] as? Bool ?? false }

    func change(_ key: String, _ value: Any) {
        guard let preferences else { return }
        do {
            let merged = try preferences.update([key: value])
            values = merged
            errorMessage = nil
            EditorPreferences.broadcast(merged)
            if key == "theme" { EditorSettings.applyAppearance(of: preferences) }
        } catch {
            errorMessage = String(localized: "Could not save the setting: \(error.localizedDescription)")
        }
    }
}

/// The right side: the chosen category, or the results of a search.
private struct SettingsDetail: View {
    var state: AppState
    var vault: VaultSettingsModel
    let category: SettingsCategory
    let query: String
    let show: (SettingsCategory) -> Void

    private var searching: Bool { SettingsCatalog.isSearching(query) }

    private var visible: [SettingsEntry] {
        searching ? SettingsCatalog.search(query) : SettingsCatalog.entries.filter { $0.category == category }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !vault.isAvailable && visible.contains(where: \.needsVault) {
                Text("Open a vault to change its editor settings.")
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 24)
                    .padding(.top, 16)
                    .accessibilityIdentifier("settings.empty")
            }
            if let message = vault.errorMessage {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(.horizontal, 24)
                    .padding(.top, 16)
                    .accessibilityIdentifier("settings.error")
            }
            if searching {
                results
            } else if category == .sync {
                syncPane
            } else {
                page
            }
        }
    }

    private func title(_ text: String, size: Font = .title2) -> some View {
        Text(text)
            .font(size.weight(.bold))
            .accessibilityAddTraits(.isHeader)
    }

    private var page: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                title(category.title)
                SettingsRows(state: state, vault: vault, sections: SettingsCatalog.sections(of: visible))
            }
            .padding(24)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(Self.legacyIdentifier(of: category))
    }

    /// The Sync form is the one iOS shares (SyncSettingsView.swift), a grouped `Form` that scrolls by itself.
    private var syncPane: some View {
        VStack(alignment: .leading, spacing: 0) {
            title(category.title)
                .padding([.horizontal, .top], 24)
            SyncSettings(state: state)
                .scrollContentBackground(.hidden)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(Self.legacyIdentifier(of: category))
    }

    /// The matching rows under the name of their category. The Sync form cannot be cut into rows, so a match there is one row
    /// that opens it.
    @ViewBuilder private var results: some View {
        let matches = visible
        if matches.isEmpty {
            Text("No settings match “\(query.trimmingCharacters(in: .whitespacesAndNewlines))”.")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityIdentifier("settings.search.empty")
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    ForEach(SettingsCatalog.categories(of: matches), id: \.category) { found in
                        VStack(alignment: .leading, spacing: 12) {
                            title(found.category.title, size: .title3)
                            if found.category == .sync {
                                SettingsGroup {
                                    SettingsRow(String(localized: "Sync"), detail: found.entries.map(\.detail).joined(separator: " ")) {
                                        Button("Open Sync") { show(.sync) }
                                            .accessibilityIdentifier("settings.search.openSync")
                                    }
                                }
                            } else {
                                SettingsRows(state: state, vault: vault, sections: SettingsCatalog.sections(of: found.entries))
                            }
                        }
                    }
                }
                .padding(24)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    /// The identifier the tab of this category had before the categories.
    private static func legacyIdentifier(of category: SettingsCategory) -> String {
        switch category {
        case .calendar: "settings.tab.calendars"
        default: "settings.tab.\(category.rawValue)"
        }
    }
}
