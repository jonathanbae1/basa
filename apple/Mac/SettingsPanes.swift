import SwiftUI
import UniformTypeIdentifiers

// The rows of the Settings window: one `SettingsRow` for every entry of `SettingsCatalog`, drawn by the entry's id. A category
// and a search result use the same code, so a row behaves the same where it is found. Controls keep the behaviour and the
// accessibility identifiers they had as tabs; rows of the categories that only state facts (Files & links, Agents, Hotkeys,
// About) read them from where they already are and change nothing.

struct SettingsRows: View {
    var state: AppState
    var vault: VaultSettingsModel
    let sections: [SettingsSection]

    @AppStorage(AppSettings.launchRouteKey) private var launchRoute = LaunchRoute.lastTabs.rawValue
    @AppStorage(AppSettings.sidebarDensityKey) private var density = SidebarDensity.comfortable.rawValue
    @AppStorage(AppSettings.showDatabaseRowsKey) private var showDatabaseRows = false
    @AppStorage(AppSettings.colorThemeKey) private var colorThemeID = ""
    // read so the pickers list a theme at once when it is imported or removed
    @AppStorage(AppSettings.themesRevisionKey) private var themesRevision = 0
    @Environment(\.colorScheme) private var colorScheme
    @State private var themeNote: ThemeNote?
    @State private var repeats = false
    @State private var repeatProblem: String?
    @State private var grants: Result<AgentGrants, Error>?
    @State private var language = Self.chosenLanguage

    /// The languages Basa is translated into, by their codes (`en`, `ko`).
    private static let languages = Bundle.main.localizations.filter { $0 != "Base" }
    private static var chosenLanguage: String {
        AppSettings.appLanguage(in: .standard, domain: Bundle.main.bundleIdentifier ?? "", among: languages)
    }
    /// The choice Basa runs with: read once, before this window can change it.
    private static let runningLanguage = chosenLanguage

    private var calendars: CalendarsModel { state.calendars }
    private var store: (any VaultStore)? { state.models?.store }
    private var vaultRoot: URL? { store?.vaultRoot }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            ForEach(sections) { section in
                SettingsGroup(title: section.title) {
                    ForEach(section.entries) { entry in
                        row(entry)
                    }
                }
            }
        }
        // what the rows show of the system and the disk is read when the rows change; none of it asks for a permission
        .task(id: sections.map(\.id)) {
            await ReminderScheduler.shared.refreshAuthorization()
            await calendars.refresh()
            grants = Result { try AgentGrants.read(from: AgentGrants.file()) }
        }
        .task(id: vaultRoot) {
            if let store { repeats = await RepeatSettings.isScheduler(mirror: { try await store.mirrorJSON() }) }
        }
    }

    @ViewBuilder private func row(_ entry: SettingsEntry) -> some View {
        switch entry.id {
        case "general.launchRoute":
            SettingsRow(String(localized: "Open with"), detail: entry.detail) {
                Picker("Open with", selection: $launchRoute) {
                    Text("Home").tag(LaunchRoute.home.rawValue)
                    Text("Last tabs").tag(LaunchRoute.lastTabs.rawValue)
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .fixedSize()
                .accessibilityIdentifier("settings.launchRoute")
            }
        case "general.language":
            SettingsRow(entry.label, detail: entry.detail) {
                Picker(entry.label, selection: Binding(get: { language }, set: {
                    language = $0
                    AppSettings.setAppLanguage($0, in: .standard)
                })) {
                    Text("System").tag("")
                    ForEach(Self.languages, id: \.self) { code in
                        // each language by its own name, so a person who cannot read the current one still finds theirs
                        Text(verbatim: Locale(identifier: code).localizedString(forLanguageCode: code) ?? code).tag(code)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .fixedSize()
                .accessibilityIdentifier("settings.language")
            } footer: {
                if language != Self.runningLanguage {
                    Text("Quit Basa and open it again to see the new language.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("settings.language.note")
                }
            }
        case "general.reminders": reminders(entry)

        case "editor.font":
            let serif = vault.text("font") == "serif"
            SettingsRow(String(localized: "Font"), detail: serif ? String(localized: "Libron for English, RIDI Batang for Korean.") : entry.detail,
                        detailIdentifier: serif ? "settings.font.serifNote" : nil) {
                popup(String(localized: "Font"), key: "font", identifier: "settings.font", options: [(String(localized: "Sans"), "sans"), (String(localized: "Serif"), "serif"), (String(localized: "Mono"), "mono")])
            }
        case "editor.width":
            SettingsRow(String(localized: "Page width"), detail: entry.detail) {
                popup(String(localized: "Page width"), key: "width", identifier: "settings.width",
                      options: [(String(localized: "Comfortable"), "comfortable"), (String(localized: "Wide"), "wide"), (String(localized: "Full"), "full")])
            }
        case "editor.colorful":
            SettingsRow(entry.label, detail: entry.detail) { toggle(entry.label, key: "colorful", identifier: "settings.colorful") }
        case "editor.spellcheck":
            SettingsRow(entry.label, detail: entry.detail) { toggle(entry.label, key: "spellcheck", identifier: "settings.spellcheck") }
        case "editor.readingMode":
            SettingsRow(entry.label, detail: entry.detail) { toggle(entry.label, key: "readingMode", identifier: "settings.readingMode") }

        case "appearance.colorTheme": colorThemeRow(entry)
        case "appearance.theme":
            let chosen = chosenTheme
            SettingsRow(String(localized: "Appearance"), detail: chosen.map {
                $0.appearance == .dark
                    ? String(localized: "\($0.name) is a dark theme and sets this.")
                    : String(localized: "\($0.name) is a light theme and sets this.")
            } ?? entry.detail) {
                popup(String(localized: "Appearance"), key: "theme", identifier: "settings.theme", options: [(String(localized: "System"), "system"), (String(localized: "Light"), "light"), (String(localized: "Dark"), "dark")])
                    .disabled(chosen != nil)
            }
        case "appearance.accent":
            let chosen = chosenTheme
            SettingsRow(String(localized: "Accent color"), detail: chosen.map { String(localized: "\($0.name) sets the accent.") } ?? entry.detail) {
                if let chosen {
                    // the theme's own accent, the one color there is while a theme is chosen
                    Circle()
                        .fill(ShellPalette(chosen).accent)
                        .frame(width: 20, height: 20)
                        .accessibilityLabel("\(chosen.name) accent")
                        .accessibilityIdentifier("settings.accent.theme")
                } else {
                    HStack(spacing: 8) {
                        ForEach(EditorSettings.accents, id: \.name) { accent in swatch(accent) }
                    }
                    .disabled(!vault.isAvailable)
                }
            }
        case "appearance.importTheme": importThemeRow(entry)
        case "appearance.density":
            SettingsRow(String(localized: "Sidebar density"), detail: entry.detail) {
                Picker("Sidebar density", selection: $density) {
                    Text("Compact").tag(SidebarDensity.compact.rawValue)
                    Text("Comfortable").tag(SidebarDensity.comfortable.rawValue)
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .fixedSize()
                .accessibilityIdentifier("settings.sidebarDensity")
            }
        case "appearance.databaseRows":
            SettingsRow(entry.label, detail: entry.detail) {
                Toggle(entry.label, isOn: $showDatabaseRows)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .accessibilityIdentifier("settings.databaseRows")
            }

        case "files.vault":
            SettingsRow(String(localized: "Vault folder"), detail: entry.detail) {
                HStack(spacing: 10) {
                    SettingsValue(vaultRoot?.path ?? String(localized: "No vault is open."))
                        .frame(maxWidth: 240, alignment: .trailing)
                    Button("Reveal in Finder") {
                        if let vaultRoot { NSWorkspace.shared.activateFileViewerSelecting([vaultRoot]) }
                    }
                    .disabled(vaultRoot == nil)
                    .accessibilityIdentifier("settings.files.reveal")
                }
            }
        case "files.attachments":
            SettingsRow(String(localized: "Attachments"), detail: entry.detail) { SettingsValue("attachments/", monospaced: true) }
        case "files.trash":
            SettingsRow(String(localized: "Trash"), detail: entry.detail) { SettingsValue(".trash/", monospaced: true) }
        case "files.links":
            SettingsRow(String(localized: "Links"), detail: entry.detail) { EmptyView() }

        case "templates.page":
            SettingsRow(String(localized: "Templates page"), detail: entry.detail) {
                Button("Open") {
                    state.navigation.show(.templates)
                    MainWindowReference.window?.makeKeyAndOrderFront(nil)
                }
                .disabled(state.models == nil)
                .accessibilityIdentifier("settings.templates.open")
            }
        case "templates.repeat": repeating(entry)

        case "calendar.access": calendarAccess(entry)
        case "calendar.visible": calendarList

        case "agents.file": grantsFile(entry)
        case "agents.writers": writers

        case "hotkeys.tabs":
            SettingsRow(entry.label, detail: entry.detail) { SettingsKeys(AppShortcut.tabNumbers) }
        case let id where id.hasPrefix("hotkeys."):
            if let shortcut = AppShortcut.all.first(where: { "hotkeys." + $0.id == id }) {
                SettingsRow(shortcut.title, detail: entry.detail) { SettingsKeys(shortcut.display) }
            }

        case "about.version":
            SettingsRow(String(localized: "Version"), detail: entry.detail) { SettingsValue(Self.version) }
        case "about.license":
            SettingsRow(String(localized: "License"), detail: entry.detail) { SettingsValue("Apache-2.0") }
        case "about.notice":
            SettingsRow(String(localized: "Notices"), detail: entry.detail) {
                if let url = Self.noticeURL {
                    Link("NOTICE", destination: url)
                        .accessibilityIdentifier("settings.about.notice")
                }
            }
        default:
            // Sync is drawn by its own form (SettingsDetail)
            EmptyView()
        }
    }

    // MARK: Editor preferences

    private func popup(_ label: String, key: String, identifier: String, options: [(String, String)]) -> some View {
        Picker(label, selection: Binding(get: { vault.text(key) }, set: { vault.change(key, $0) })) {
            ForEach(options, id: \.1) { Text($0.0).tag($0.1) }
        }
        .labelsHidden()
        .pickerStyle(.menu)
        .fixedSize()
        .disabled(!vault.isAvailable)
        .accessibilityIdentifier(identifier)
    }

    private func toggle(_ label: String, key: String, identifier: String) -> some View {
        Toggle(label, isOn: Binding(get: { vault.flag(key) }, set: { vault.change(key, $0) }))
            .labelsHidden()
            .toggleStyle(.switch)
            .disabled(!vault.isAvailable)
            .accessibilityIdentifier(identifier)
    }

    // MARK: Color themes

    private struct ThemeNote {
        let text: String
        let isError: Bool
    }

    private var chosenTheme: Theme? {
        _ = themesRevision
        return ThemeLibrary.theme(id: colorThemeID)
    }

    /// The themes of the picker in sections: one per palette's project, then the ones a person imported.
    private var themeSections: [(title: String, themes: [Theme])] {
        _ = themesRevision
        var sections: [(title: String, themes: [Theme])] = []
        for theme in ThemeLibrary.bundled {
            let title = theme.origin?.name ?? String(localized: "Other")
            if let index = sections.firstIndex(where: { $0.title == title }) {
                sections[index].themes.append(theme)
            } else {
                sections.append((title, [theme]))
            }
        }
        let imported = ThemeLibrary.imported()
        return imported.isEmpty ? sections : sections + [(String(localized: "Imported"), imported)]
    }

    private func colorThemeRow(_ entry: SettingsEntry) -> some View {
        let chosen = chosenTheme
        return SettingsRow(entry.label, detail: chosen.flatMap { $0.origin.map { String(localized: "\($0.name), \($0.license). Colors by their authors; see NOTICE.") } } ?? entry.detail) {
            Picker(entry.label, selection: Binding(
                get: { chosen?.id ?? "" },
                set: { ThemeLibrary.choose($0.isEmpty ? nil : $0, vaultRoot: vaultRoot) }
            )) {
                Text("Default").tag("")
                ForEach(themeSections, id: \.title) { section in
                    Section(section.title) {
                        ForEach(section.themes) { Text($0.name).tag($0.id) }
                    }
                }
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .fixedSize()
            .accessibilityIdentifier("settings.colorTheme")
        }
    }

    private func importThemeRow(_ entry: SettingsEntry) -> some View {
        let chosen = chosenTheme
        let removable = chosen.flatMap { theme in ThemeLibrary.imported().contains { $0.id == theme.id } ? theme : nil }
        return SettingsRow(entry.label, detail: entry.detail) {
            HStack(spacing: 10) {
                if let removable {
                    Button("Remove \(removable.name)") {
                        ThemeLibrary.removeImported(id: removable.id)
                        ThemeLibrary.choose(nil, vaultRoot: vaultRoot)
                        themeNote = ThemeNote(text: String(localized: "Removed \(removable.name)."), isError: false)
                    }
                    .accessibilityIdentifier("settings.theme.remove")
                }
                Button("Import…") { importTheme() }
                    .accessibilityIdentifier("settings.theme.import")
            }
        } footer: {
            if let themeNote {
                Text(themeNote.text)
                    .font(.caption)
                    .foregroundStyle(themeNote.isError ? Color.red : Color.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("settings.theme.note")
            }
        }
    }

    private func importTheme() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json]
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.title = String(localized: "Import a Theme")
        panel.message = String(localized: "Choose a theme file. Its format is described in docs/themes.md.")
        panel.prompt = String(localized: "Import")
        Task { @MainActor in
            guard await panel.begin() == .OK, let url = panel.url else { return }
            do {
                let imported = try ThemeLibrary.importTheme(from: url)
                ThemeLibrary.choose(imported.theme.id, vaultRoot: vaultRoot)
                if imported.contrastProblems.isEmpty {
                    themeNote = ThemeNote(text: String(localized: "Imported \(imported.theme.name)."), isError: false)
                } else {
                    themeNote = ThemeNote(text: String(localized: "Imported \(imported.theme.name). Some text is below the 4.5:1 contrast the bundled themes keep: ")
                                          + imported.contrastProblems.prefix(2).joined(separator: " "), isError: false)
                }
            } catch {
                themeNote = ThemeNote(text: String(localized: "Could not import the theme: \(error.localizedDescription)"), isError: true)
            }
        }
    }

    private func swatch(_ accent: (name: String, light: Color, dark: Color)) -> some View {
        let selected = vault.text("accent") == accent.name
        return Button {
            vault.change("accent", accent.name)
        } label: {
            Circle()
                .fill(colorScheme == .dark ? accent.dark : accent.light)
                .frame(width: 20, height: 20)
                .overlay(Circle().strokeBorder(.primary.opacity(selected ? 0.9 : 0), lineWidth: 2).padding(-3))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(accent.name.capitalized)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("settings.accent.\(accent.name)")
    }

    // MARK: General and Templates

    private func reminders(_ entry: SettingsEntry) -> some View {
        let scheduler = ReminderScheduler.shared
        return SettingsRow(entry.label, detail: Self.status(scheduler.authorization), detailIdentifier: "settings.reminders.status") {
            if scheduler.authorization == .denied {
                Button("Open Notification Settings") {
                    if let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension") {
                        NSWorkspace.shared.open(url)
                    }
                }
                .accessibilityIdentifier("settings.reminders.open")
            }
        }
    }

    private static func status(_ authorization: ReminderAuthorization) -> String {
        switch authorization {
        case .allowed: String(localized: "Reminders appear as notifications, also when Basa is closed. They are kept on this Mac and do not sync.")
        case .denied: String(localized: "Notifications are off for Basa, so no reminder is scheduled. Turn them on in System Settings.")
        case .notDetermined: String(localized: "Basa asks to send notifications when you set your first reminder.")
        }
    }

    private func repeating(_ entry: SettingsEntry) -> some View {
        SettingsRow(entry.label, detail: store == nil ? String(localized: "Open a vault to choose which device makes its repeating pages.") : entry.detail) {
            Toggle(entry.label, isOn: Binding(
                get: { repeats },
                set: { on in
                    guard let store else { return }
                    Task {
                        let done = await RepeatSettings.setScheduler(on, mirror: { try await store.mirrorJSON() }, execute: { await store.execute(json: $0) })
                        repeats = await RepeatSettings.isScheduler(mirror: { try await store.mirrorJSON() })
                        repeatProblem = done ? nil : String(localized: "This vault has no Templates page yet: make a template first.")
                        if on && done { state.runRepeatingNow() }
                    }
                }
            ))
            .labelsHidden()
            .toggleStyle(.switch)
            .disabled(vaultRoot == nil)
            .accessibilityIdentifier("settings.repeat")
        } footer: {
            if let repeatProblem {
                Text(repeatProblem).font(.caption).foregroundStyle(.red)
            }
        }
    }

    // MARK: Calendar

    @ViewBuilder private func calendarAccess(_ entry: SettingsEntry) -> some View {
        switch calendars.access {
        case .notDetermined:
            SettingsRow(entry.label, detail: entry.detail) {
                Button("Connect Calendars…") { Task { await calendars.connect() } }
                    .accessibilityIdentifier("settings.calendars.connect")
            }
        case .denied, .restricted, .writeOnly:
            SettingsRow(entry.label, detail: Self.accessReason(calendars.access)) {
                Button("Open System Settings") {
                    if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars") {
                        NSWorkspace.shared.open(url)
                    }
                }
            }
        case .granted:
            SettingsRow(entry.label, detail: entry.detail) { SettingsValue(String(localized: "Allowed")) }
        }
    }

    private static func accessReason(_ access: CalendarAccess) -> String {
        switch access {
        case .denied: String(localized: "Calendar access is denied. Allow full access in System Settings.")
        case .restricted: String(localized: "Calendar access is restricted on this Mac.")
        case .writeOnly: String(localized: "Basa needs full calendar access to show events.")
        case .notDetermined, .granted: ""
        }
    }

    @ViewBuilder private var calendarList: some View {
        if calendars.access == .granted {
            ForEach(calendars.accounts) { account in
                ForEach(calendars.calendars(of: account.id)) { calendar in
                    SettingsRow(calendar.title, detail: account.title) {
                        HStack(spacing: 10) {
                            Circle()
                                .fill(Color(hex: calendars.colorHex(of: calendar.id) ?? calendar.colorHex))
                                .frame(width: 10, height: 10)
                            Toggle(calendar.title, isOn: Binding(
                                get: { !calendars.hiddenIDs.contains(calendar.id) },
                                set: { calendars.setVisible(calendar.id, $0) }
                            ))
                            .labelsHidden()
                            .toggleStyle(.switch)
                            .accessibilityIdentifier("settings.calendar.\(calendar.id)")
                        }
                    }
                }
            }
        }
    }

    // MARK: Agents

    private func grantsFile(_ entry: SettingsEntry) -> some View {
        let file = AgentGrants.file()
        return SettingsRow(entry.label, detail: entry.detail) {
            HStack(spacing: 10) {
                SettingsValue(file.path)
                    .frame(maxWidth: 240, alignment: .trailing)
                Button("Reveal in Finder") {
                    // the file may not exist: the folder that would hold it is shown then
                    let target = FileManager.default.fileExists(atPath: file.path) ? file : file.deletingLastPathComponent()
                    if FileManager.default.fileExists(atPath: target.path) { NSWorkspace.shared.activateFileViewerSelecting([target]) }
                }
                .accessibilityIdentifier("settings.agents.reveal")
            }
        }
    }

    @ViewBuilder private var writers: some View {
        switch grants {
        case .success(let found) where found.writers.isEmpty:
            SettingsRow(String(localized: "No writer is listed"), detail: String(localized: "An agent with no entry may not change a database's schema. Add one by editing writers.json.")) {
                SettingsValue(String(localized: "Not granted"))
            }
        case .success(let found):
            ForEach(found.writers, id: \.name) { writer in
                SettingsRow(writer.name, detail: String(localized: "Schema changes: add and change a database's properties and views.")) {
                    SettingsValue(writer.schema ? String(localized: "Granted") : String(localized: "Not granted"))
                }
            }
        case .failure(let error):
            SettingsRow(String(localized: "writers.json cannot be used"), detail: error.localizedDescription) { SettingsValue(String(localized: "Nothing granted")) }
        case nil:
            EmptyView()
        }
    }

    // MARK: About

    private static var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "?"
        let build = info?["CFBundleVersion"] as? String
        return build.map { "\(short) (\($0))" } ?? short
    }

    private static let noticeURL = URL(string: "https://github.com/jonathanbae1/basa/blob/main/NOTICE")
}
