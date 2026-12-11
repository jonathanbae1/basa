import Foundation

// New in Basa: the rows of the Settings window as data. The window draws its rows from this list, and the search
// field filters it, so a row that is listed here is a row that can be found. `SettingsCatalog.search` is a pure function of
// the list and the query.

/// The categories of the Settings window, in the order the list shows them. The raw value is what `basa.settings.tab`
/// stores and what `settings.category.<id>` carries.
enum SettingsCategory: String, CaseIterable, Identifiable {
    case general, editor, appearance, files, templates, calendar, sync, agents, hotkeys, about

    var id: String { rawValue }

    var title: String {
        switch self {
        case .general: String(localized: "General")
        case .editor: String(localized: "Editor")
        case .appearance: String(localized: "Appearance")
        case .files: String(localized: "Files & links")
        case .templates: String(localized: "Templates")
        case .calendar: String(localized: "Calendar")
        case .sync: String(localized: "Sync")
        case .agents: String(localized: "Agents")
        case .hotkeys: String(localized: "Hotkeys")
        case .about: String(localized: "About")
        }
    }

    var symbol: String {
        switch self {
        case .general: "gearshape"
        case .editor: "square.and.pencil"
        case .appearance: "paintbrush"
        case .files: "folder"
        case .templates: "doc.on.doc"
        case .calendar: "calendar"
        case .sync: "arrow.triangle.2.circlepath"
        case .agents: "sparkles"
        case .hotkeys: "command"
        case .about: "info.circle"
        }
    }

    /// The category a stored `basa.settings.tab` value names. The window had four tabs before the categories; `calendars`
    /// became `calendar`, and the other three kept their names. An unknown value opens General.
    static func stored(_ value: String) -> SettingsCategory {
        SettingsCategory(rawValue: value) ?? (value == "calendars" ? .calendar : .general)
    }
}

/// One row of the window. `section` is the heading of the card it sits in; consecutive rows of one section share a card.
struct SettingsEntry: Identifiable, Equatable {
    let id: String
    let category: SettingsCategory
    let section: String
    let label: String
    /// The one-line grey text under the label. Search reads it as the row's description.
    let detail: String
    /// Words that find the row without being on it: the names of its controls.
    var keywords: [String] = []

    /// The text is written as literals in the catalog, which become the localized text of the current language here.
    init(id: String, category: SettingsCategory, section: LocalizedStringResource, label: LocalizedStringResource,
         detail: LocalizedStringResource, keywords: [String] = []) {
        self.init(id: id, category: category, resolvedSection: String(localized: section), resolvedLabel: String(localized: label),
                  resolvedDetail: String(localized: detail), keywords: keywords)
    }

    /// For text that is already in the current language.
    init(id: String, category: SettingsCategory, resolvedSection: String, resolvedLabel: String, resolvedDetail: String,
         keywords: [String] = []) {
        self.id = id
        self.category = category
        self.section = resolvedSection
        self.label = resolvedLabel
        self.detail = resolvedDetail
        self.keywords = keywords
    }

    /// Whether the row changes an editor preference of the open vault, which has nowhere to be kept while no vault is open.
    var needsVault: Bool { category == .editor || id == "appearance.theme" || id == "appearance.accent" }
}

/// The rows of one section of one category, in order.
struct SettingsSection: Identifiable, Equatable {
    let category: SettingsCategory
    let title: String
    let entries: [SettingsEntry]
    var id: String { category.rawValue + "/" + title }
}

enum SettingsCatalog {
    static let entries: [SettingsEntry] = general + editor + appearance + files + templates + calendar + sync + agents + hotkeys + about

    private static let general: [SettingsEntry] = [
        SettingsEntry(id: "general.language", category: .general, section: "Language", label: "Language",
                      detail: "The language of menus, settings and the editor. System follows the languages of macOS.",
                      keywords: ["english", "korean", "한국어", "locale"]),
        SettingsEntry(id: "general.launchRoute", category: .general, section: "Startup", label: "Open with",
                      detail: "Where Basa opens: on Home, or on the tabs you had open last."),
        SettingsEntry(id: "general.reminders", category: .general, section: "Notifications", label: "Reminder notifications",
                      detail: "Reminders you set on a date appear as notifications. They stay on this Mac and do not sync.",
                      keywords: ["notification settings"]),
    ]

    private static let editor: [SettingsEntry] = [
        SettingsEntry(id: "editor.font", category: .editor, section: "Text", label: "Font", detail: "The typeface of page text.",
                      keywords: ["sans", "serif", "mono"]),
        SettingsEntry(id: "editor.width", category: .editor, section: "Text", label: "Page width",
                      detail: "How wide the column of text is.", keywords: ["comfortable", "wide", "full"]),
        SettingsEntry(id: "editor.colorful", category: .editor, section: "Text", label: "Colorful headings, lists and tags",
                      detail: "Off draws them all in gray."),
        SettingsEntry(id: "editor.spellcheck", category: .editor, section: "Writing", label: "Check spelling while typing",
                      detail: "Marks words the system does not know."),
        SettingsEntry(id: "editor.readingMode", category: .editor, section: "Writing", label: "Open pages read-only",
                      detail: "Pages open for reading only; turn this off to edit.", keywords: ["reading mode"]),
    ]

    private static let appearance: [SettingsEntry] = [
        SettingsEntry(id: "appearance.colorTheme", category: .appearance, section: "Theme", label: "Color theme",
                      detail: "A palette for the page and the window, in every vault. Default keeps the choices below.",
                      keywords: ["palette", "default"] + ThemeLibrary.bundled.flatMap { [$0.name, $0.origin?.name ?? ""] }),
        SettingsEntry(id: "appearance.theme", category: .appearance, section: "Theme", label: "Appearance",
                      detail: "Light, dark, or the same as macOS.", keywords: ["theme", "system", "light", "dark"]),
        SettingsEntry(id: "appearance.accent", category: .appearance, section: "Theme", label: "Accent color",
                      detail: "The color of selection, buttons and links in this vault.", keywords: ["ember", "ocean", "aqua", "violet", "forest", "rose", "amber", "graphite"]),
        SettingsEntry(id: "appearance.importTheme", category: .appearance, section: "Theme", label: "Import a theme",
                      detail: "Adds a theme file. Imported themes stay in Basa's settings on this Mac, never in a vault.",
                      keywords: ["json", "file", "community", "contribute"]),
        SettingsEntry(id: "appearance.density", category: .appearance, section: "Sidebar", label: "Sidebar density",
                      detail: "How tall the rows of the sidebar are.", keywords: ["compact", "comfortable"]),
        SettingsEntry(id: "appearance.databaseRows", category: .appearance, section: "Sidebar", label: "Show database rows in the sidebar",
                      detail: "Lists a database's rows under it. Off keeps the sidebar short."),
    ]

    private static let files: [SettingsEntry] = [
        SettingsEntry(id: "files.vault", category: .files, section: "Vault", label: "Vault folder",
                      detail: "The folder that holds your pages as Markdown files.", keywords: ["reveal in finder"]),
        SettingsEntry(id: "files.attachments", category: .files, section: "Files", label: "Attachments",
                      detail: "Pictures and files you add to a page are saved in this folder at the top of the vault. A name already taken gets a number added.",
                      keywords: ["images", "pictures", "paste", "drop"]),
        SettingsEntry(id: "files.trash", category: .files, section: "Files", label: "Trash",
                      detail: "A deleted page moves to this folder with its text unchanged, so it can be restored.", keywords: ["delete"]),
        SettingsEntry(id: "files.links", category: .files, section: "Links", label: "Links",
                      detail: "Pages link to each other with Markdown links, and wiki links work too. Renaming or moving a page updates the links that point to it.",
                      keywords: ["wikilink", "rename"]),
    ]

    private static let templates: [SettingsEntry] = [
        SettingsEntry(id: "templates.page", category: .templates, section: "Templates", label: "Templates page",
                      detail: "Templates are pages under the vault's Templates page, so they sync and other apps read them.",
                      keywords: ["open"]),
        SettingsEntry(id: "templates.repeat", category: .templates, section: "Repeating pages", label: "Make repeating pages on this device",
                      detail: "A template with Repeat set makes its page once per period, on one device per vault: the one named on the vault's Templates page. Turning this on makes it this one.",
                      keywords: ["scheduler", "recurring"]),
    ]

    private static let calendar: [SettingsEntry] = [
        SettingsEntry(id: "calendar.access", category: .calendar, section: "Access", label: "Calendar access",
                      detail: "Basa shows the events of your Mac's calendars in Calendar and on Home.",
                      keywords: ["connect calendars", "system settings", "permission", "eventkit"]),
        SettingsEntry(id: "calendar.visible", category: .calendar, section: "Calendars", label: "Calendars shown",
                      detail: "Choose which calendars appear in Calendar and on Home.", keywords: ["hide", "account", "icloud"]),
    ]

    private static let sync: [SettingsEntry] = [
        SettingsEntry(id: "sync.hub", category: .sync, section: "Hub", label: "Hub",
                      detail: "The hub's address, this device's name and the token that lets it in.",
                      keywords: ["hub url", "device name", "token", "connect", "disconnect", "keychain"]),
        SettingsEntry(id: "sync.status", category: .sync, section: "Status", label: "Sync status",
                      detail: "When this vault last synced, what was sent and received, and conflicts.",
                      keywords: ["sync now", "last sync", "conflicts", "release"]),
    ]

    private static let agents: [SettingsEntry] = [
        SettingsEntry(id: "agents.file", category: .agents, section: "Grants", label: "writers.json",
                      detail: "The user's file of what each agent may do on this Mac. Edit it by hand: Basa never writes it.",
                      keywords: ["reveal in finder", "user"]),
        SettingsEntry(id: "agents.writers", category: .agents, section: "Writers", label: "Schema changes",
                      detail: "Whether an agent may add and change a database's properties and views. A writer that is not listed may not.",
                      keywords: ["granted", "claude", "mcp", "permission"]),
    ]

    private static let hotkeys: [SettingsEntry] =
        AppShortcut.all.map { shortcut in
            SettingsEntry(id: "hotkeys." + shortcut.id, category: .hotkeys,
                          resolvedSection: String(localized: "\(shortcut.menu) menu"), resolvedLabel: shortcut.title,
                          resolvedDetail: String(localized: "In the \(shortcut.menu) menu."), keywords: [shortcut.display])
        } + [
            SettingsEntry(id: "hotkeys.tabs", category: .hotkeys,
                          resolvedSection: String(localized: "\(String(localized: "Window")) menu"), resolvedLabel: String(localized: "Tab 1 to Tab 9"),
                          resolvedDetail: String(localized: "Selects a tab by its number; the ninth is the last tab."), keywords: [AppShortcut.tabNumbers]),
        ]

    private static let about: [SettingsEntry] = [
        SettingsEntry(id: "about.version", category: .about, section: "Basa", label: "Version", detail: "The version of this build.", keywords: ["build"]),
        SettingsEntry(id: "about.license", category: .about, section: "Basa", label: "License", detail: "Apache License 2.0.", keywords: ["apache"]),
        SettingsEntry(id: "about.notice", category: .about, section: "Basa", label: "Notices",
                      detail: "The copyright and the work Basa is derived from.", keywords: ["notice", "copyright", "licence", "license"]),
    ]

    // MARK: Search

    /// Whether `query` asks for anything: blank text is not a search, and the window shows the chosen category.
    static func isSearching(_ query: String) -> Bool {
        !fold(query).isEmpty
    }

    /// The entries of `entries` that match `query`, in their order. Every word of the query must be found, in any order, in the
    /// label, the description, the section, the category's name or a keyword, ignoring case and accents. A blank query matches
    /// everything.
    static func search(_ query: String, in entries: [SettingsEntry] = SettingsCatalog.entries) -> [SettingsEntry] {
        let words = fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return entries }
        return entries.filter { entry in
            let text = fold(([entry.label, entry.detail, entry.section, entry.category.title] + entry.keywords).joined(separator: " "))
            return words.allSatisfy(text.contains)
        }
    }

    /// `entries` cut into the sections of their categories: a new section starts where the category or the section title changes.
    static func sections(of entries: [SettingsEntry]) -> [SettingsSection] {
        var sections: [SettingsSection] = []
        for entry in entries {
            if let last = sections.last, last.category == entry.category, last.title == entry.section {
                sections[sections.count - 1] = SettingsSection(category: last.category, title: last.title, entries: last.entries + [entry])
            } else {
                sections.append(SettingsSection(category: entry.category, title: entry.section, entries: [entry]))
            }
        }
        return sections
    }

    /// The categories that have an entry in `entries`, in list order, with their entries.
    static func categories(of entries: [SettingsEntry]) -> [(category: SettingsCategory, entries: [SettingsEntry])] {
        SettingsCategory.allCases.compactMap { category in
            let own = entries.filter { $0.category == category }
            return own.isEmpty ? nil : (category, own)
        }
    }

    private static func fold(_ text: String) -> String {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil).trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
