import SwiftUI

/// Settings, presented as a sheet over the workspace: sync, then the assistant and meetings, then how the workspace
/// and this iPhone look. Each row answers to the words that name it or what it opens, so the search finds a control
/// by what it does.
struct SettingsView: View {
    @Environment(Workspace.self) private var workspace
    @Environment(AppSession.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("appearance") private var appearance = "system"
    @State private var query = ""
    @State private var setup = false
    @State private var changingConnection = false
    /// The model the assistant uses, once the vault has said; empty while the assistant is off.
    @State private var assistantModel: String?
    @State private var speechLanguages: Int?
    @State private var language = AppLanguage.stored()
    @State private var languageChanged = false

    private var sync: HubSync { workspace.sync }
    private var busy: Bool { sync.syncing || changingConnection }
    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack {
            let show = visible
            CanvasForm {
                if show.sync { syncSection }
                if show.conflicts { conflictsSection }
                if show.assistant || show.meetings { assistantSection(show) }
                if show.workspace || show.calendar || show.workspaces { workspaceSection(show) }
                if show.appearance || show.editor || show.theme { appearanceSection(show) }
                if show.language { languageSection }
                if show.reminders { TaskReminderSettings() }
                if show.pages || show.files || show.trash { vaultSection(show) }
                if show.version { versionSection }
            }
            .formStyle(.grouped)
            .listSectionSpacing(.compact)
            .environment(\.defaultMinListRowHeight, 44)
            .scrollDismissesKeyboard(.interactively)
            .overlay {
                if !show.any { ContentUnavailableView.search(text: term) }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    // A failed disconnect or release reports to the workspace when it finishes: stay until it has.
                    Button("Done") { dismiss() }
                        .disabled(changingConnection)
                        .accessibilityIdentifier("settings.done")
                }
            }
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .automatic), prompt: Text("Search settings"))
        }
        .interactiveDismissDisabled(changingConnection)
        .sheet(isPresented: $setup) { HubSetup(sync: sync) }
        .task {
            await workspace.assistantSession.load(in: workspace)
            assistantModel = workspace.assistantSession.provider?.model ?? ""
            speechLanguages = await MeetingSpeech.installed().count
        }
        // The pushed settings change both.
        .onChange(of: workspace.assistantSession.config) {
            assistantModel = workspace.assistantSession.provider?.model ?? ""
        }
    }

    /// The sheet sits over the workspace: a row that goes elsewhere closes it as it goes.
    private func leave(for destination: () -> Void) {
        dismiss()
        destination()
    }

    // MARK: - Search

    private struct Visible {
        var sync = true, conflicts = true, assistant = true, meetings = true, workspace = true, calendar = true
        var appearance = true, editor = true, reminders = true, pages = true, files = true, trash = true, version = true
        var theme = true, language = true, workspaces = true

        var any: Bool {
            sync || conflicts || assistant || meetings || workspace || calendar || appearance || editor || reminders
                || pages || files || trash || version || theme || language || workspaces
        }
    }

    private func matches(_ words: String...) -> Bool {
        term.isEmpty || words.contains { $0.localizedStandardContains(term) }
    }

    private var visible: Visible {
        var show = Visible()
        show.sync = matches(String(localized: "Sync"), String(localized: syncState.title), String(localized: "Sync now"),
                            String(localized: "Connect to a hub"), String(localized: "Connection"), String(localized: "Device"),
                            String(localized: "Pending"), String(localized: "Warnings"), String(localized: "Disconnect"),
                            String(localized: "Release sync hold"), "Status", "Token", "Keychain")
        show.conflicts = !sync.conflicts.isEmpty
            && (matches(String(localized: "Conflicts")) || sync.conflicts.contains { matches($0.path, $0.conflictFile ?? "") })
        show.pages = matches(String(localized: "Pages"), String(localized: "Workspace contents"))
        show.files = matches(String(localized: "Files"), String(localized: "Workspace contents"), "Attachments", "Downloads")
        show.trash = matches(String(localized: "Trash"), String(localized: "Workspace contents"), "Deleted")
        show.appearance = matches(String(localized: "Appearance"), String(localized: "System"), String(localized: "Light"),
                                  String(localized: "Dark"), "Theme", "Dark mode")
        show.reminders = matches(String(localized: "Task reminders"), "Notifications", "Reminders", "Tasks", "Due")
        show.workspace = matches(String(localized: "Workspace"), String(localized: "Home"), "Name", "Icon", "Color", "Sections")
        show.editor = matches(String(localized: "Editor"), "Font", "Accent", "Read-only", "Spelling", "Typography", "Colorful tags")
        show.calendar = matches(String(localized: "Calendars"), "Events", "Calendar")
        show.assistant = matches(String(localized: "Assistant"), "AI", "Model", "Agent", "API key", "Privacy")
            || AssistantService.allCases.contains { matches($0.title) }
        show.meetings = matches(String(localized: "Meetings"), "Speech", "Transcription", "Recording", "Languages",
                                "Summaries", "Apple Intelligence", "AI")
        show.version = matches(String(localized: "Version"), versionText)
        show.theme = matches(String(localized: "Color theme"), String(localized: "Appearance"), "Theme", "테마")
            || ThemeStore.shared.all.contains { matches($0.name) }
        show.language = matches(String(localized: "App language"), "Language", "언어", "English", "한국어")
        show.workspaces = matches(String(localized: "Workspaces"), String(localized: "Workspace"), "Vault")
        return show
    }

    // MARK: - Sync

    private var syncSection: some View {
        let state = syncState
        return Section {
            HStack(spacing: 12) {
                if busy {
                    ActivityMark(.transfer).frame(width: 28, height: 28)
                } else {
                    SettingsIcon(state.symbol, tint: state.color)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(state.title).font(.headline)
                    if let error = sync.errorMessage {
                        Text(error).font(.footnote).foregroundStyle(.red)
                    } else if let hold = sync.report?.held {
                        Text("\(hold.holder): \(hold.reason)").font(.footnote).foregroundStyle(.secondary)
                    } else if let report = sync.report, !sync.syncing {
                        let date = Date(timeIntervalSince1970: Double(report.finishedMs) / 1000)
                        Text("Last sync: \(date, format: .dateTime.month().day().hour().minute())")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
            if sync.configuration == nil {
                Button { setup = true } label: { settingsLabel("Connect to a hub", "link") }
                    .foregroundStyle(.primary)
                    .disabled(busy)
                    .accessibilityIdentifier("settings.connection.manage")
            } else if sync.connected || sync.errorMessage != nil {
                Button {
                    Task { await sync.synchronize() }
                } label: {
                    Label {
                        if sync.errorMessage == nil { Text("Sync now") } else { Text("Try again") }
                    } icon: {
                        SettingsIcon("arrow.triangle.2.circlepath")
                    }
                }
                .foregroundStyle(.primary)
                .disabled(busy)
                .accessibilityIdentifier("settings.sync")
            }
            if sync.configuration != nil {
                NavigationLink { SyncSettings(changing: $changingConnection) } label: { settingsLabel("Hub connection", "network") }
                    .accessibilityIdentifier("settings.connection")
            }
        } footer: {
            if sync.configuration != nil {
                Text("Files over 15 MB download when you open them.")
            } else {
                Text("Connect a hub to sync this workspace across devices.")
            }
        }
    }

    // MARK: - Conflicts (surfaced immediately after status)

    @ViewBuilder private var conflictsSection: some View {
        Section {
            ForEach(sync.conflicts, id: \.self) { conflict in
                let path = conflict.conflictFile ?? conflict.path
                Button {
                    leave {
                        if let page = workspace.pages.first(where: { $0.path == path }) {
                            workspace.open(page.id)
                        } else {
                            workspace.go(.files)
                        }
                    }
                } label: {
                    HStack(spacing: 12) {
                        SettingsIcon("exclamationmark.triangle.fill", tint: .orange)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(conflict.path).foregroundStyle(.primary)
                            Text(verbatim: conflict.conflictFile ?? String(localized: "Open original"))
                                .font(.footnote).foregroundStyle(.secondary)
                        }
                        Spacer(minLength: 4)
                        Image(systemName: "chevron.forward").font(.caption).foregroundStyle(.tertiary)
                    }.contentShape(Rectangle())
                }
                .foregroundStyle(.primary)
            }
        } header: {
            Text("Conflicts")
        } footer: {
            Text("The hub kept its version. Open the separate copy to review your changes.")
        }
    }

    // MARK: - Assistant and meetings

    private func assistantSection(_ show: Visible) -> some View {
        Section {
            if show.assistant {
                NavigationLink { AssistantSettings() } label: {
                    LabeledContent {
                        if let assistantModel {
                            if assistantModel.isEmpty { Text("Not set up") } else { Text(verbatim: assistantModel).lineLimit(1) }
                        }
                    } label: { settingsLabel("Assistant", "sparkles") }
                }
                .accessibilityIdentifier("settings.assistant")
            }
            if show.meetings {
                NavigationLink { MeetingSettingsView() } label: {
                    LabeledContent {
                        if let speechLanguages {
                            Text(speechLanguages == 0 ? "No languages yet" : speechLanguages == 1 ? "1 language" : "\(speechLanguages) languages")
                        }
                    } label: { settingsLabel("Meetings and speech", "waveform") }
                }
                .accessibilityIdentifier("settings.meetings")
            }
        } header: { Text("Assistant and meetings") } footer: {
            Text("The assistant uses the model service you choose. Meetings are transcribed and summarized on this iPhone.")
        }
    }

    private func settingsLabel(_ title: LocalizedStringKey, _ symbol: String) -> some View {
        Label { Text(title).foregroundStyle(.primary) } icon: { SettingsIcon(symbol) }
    }

    // MARK: - Workspace contents

    private func vaultSection(_ show: Visible) -> some View {
        Section {
            if show.pages {
                LabeledContent {
                    Text("\(workspace.pages.count)")
                } label: {
                    Label { Text("Pages") } icon: { SettingsIcon("doc.text") }
                }
                .accessibilityIdentifier("settings.vault.pages")
            }
            if show.files {
                Button { leave { workspace.go(.files) } } label: {
                    vaultLinkLabel("Files", systemImage: "folder")
                }
                .foregroundStyle(.primary)
                .accessibilityIdentifier("settings.vault.files")
            }
            if show.trash {
                Button { leave { workspace.go(.trash) } } label: {
                    vaultLinkLabel("Trash", systemImage: "trash")
                }
                .foregroundStyle(.primary)
                .accessibilityIdentifier("settings.vault.trash")
            }
        } header: {
            Text("Workspace contents")
        }
    }

    private func workspaceSection(_ show: Visible) -> some View {
        Section {
            if show.workspaces {
                NavigationLink { WorkspacesView() } label: {
                    LabeledContent {
                        Text(verbatim: WorkspacesView.name(of: app.registry.currentEntry)).lineLimit(1)
                    } label: { settingsLabel("Workspaces", "tray.2") }
                }
                .accessibilityIdentifier("settings.workspaces")
            }
            if show.workspace {
                Button { leave { workspace.pageSheet = .appearance } } label: {
                    vaultLinkLabel("Name, icon and color", systemImage: "paintpalette")
                }
                .foregroundStyle(.primary)
                .accessibilityIdentifier("settings.workspace.appearance")
                Button { leave { workspace.pageSheet = .homeSections } } label: {
                    vaultLinkLabel("Home sections", systemImage: "house")
                }
                .foregroundStyle(.primary)
                .accessibilityIdentifier("settings.workspace.home")
            }
            if show.calendar {
                NavigationLink { CalendarSourceList() } label: { settingsLabel("Calendars", "calendar") }
                    .accessibilityIdentifier("settings.calendars")
            }
        } header: { Text("Workspace") } footer: {
            if show.workspace { Text("The name, icon, color and Home sections are shared with every device that syncs this workspace.") }
        }
    }

    private func vaultLinkLabel(_ title: LocalizedStringKey, systemImage: String) -> some View {
        HStack(spacing: 12) {
            SettingsIcon(systemImage)
            Text(title).foregroundStyle(.primary)
            Spacer(minLength: 4)
            Image(systemName: "chevron.forward").font(.caption).foregroundStyle(.tertiary)
        }.contentShape(Rectangle())
    }

    // MARK: - Appearance (schematic previews, custom selection)

    private var languageSection: some View {
        Section {
            Picker(selection: Binding(get: { language }, set: { next in
                guard next != language else { return }
                language = next
                next.store()
                languageChanged = true
            })) {
                ForEach(AppLanguage.allCases) { Text(verbatim: $0.name).tag($0) }
            } label: { settingsLabel("App language", "globe") }
            .accessibilityIdentifier("settings.language")
        } footer: {
            if languageChanged { Text("Close Basa and open it again to use this language.") }
        }
    }

    private func appearanceSection(_ show: Visible) -> some View {
        Section {
            if show.appearance, ThemeStore.shared.active == nil {
                if dynamicTypeSize.isAccessibilitySize {
                    appearancePicker
                } else {
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .top, spacing: 10) {
                            appearanceOption(value: "system", title: "System")
                            appearanceOption(value: "light", title: "Light")
                            appearanceOption(value: "dark", title: "Dark")
                        }
                        appearancePicker
                    }
                    .listRowInsets(EdgeInsets(top: 12, leading: 16, bottom: 10, trailing: 16))
                }
            }
            if show.theme || show.appearance {
                NavigationLink { ThemeSettings() } label: {
                    LabeledContent {
                        if let theme = ThemeStore.shared.active { Text(verbatim: theme.name) } else { Text("Default") }
                    } label: { settingsLabel("Color theme", "swatchpalette") }
                }
                .accessibilityIdentifier("settings.theme")
            }
            if show.editor {
                NavigationLink { EditorSettings() } label: { settingsLabel("Editor", "textformat") }
                    .accessibilityIdentifier("settings.editor")
            }
        } header: {
            Text("Appearance")
        } footer: {
            if ThemeStore.shared.active != nil { Text("Appearance and accent color are set by the color theme.") }
        }
    }

    /// Native fallback used at accessibility sizes, and whenever the preview
    /// row cannot fit without clipping a caption (compact widths). A system
    /// control, so it gets no `Feedback.selection()` call.
    private var appearancePicker: some View {
        Picker("Appearance", selection: $appearance) {
            Text("System").tag("system")
            Text("Light").tag("light")
            Text("Dark").tag("dark")
        }.pickerStyle(.menu)
            .accessibilityIdentifier("settings.appearance.picker")
    }

    private func appearanceOption(value: String, title: LocalizedStringResource) -> some View {
        let selected = appearance == value
        return Button {
            guard appearance != value else { return }
            withAnimation(reduceMotion ? nil : .snappy(duration: 0.2)) { appearance = value }
            Feedback.selection()
        } label: {
            VStack(spacing: 6) {
                AppearancePreview(mode: value)
                    .overlay {
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .stroke(selected ? Color.basaAccent : Color.secondary.opacity(0.25),
                                    lineWidth: selected ? 2 : 0.5)
                    }
                HStack(spacing: 4) {
                    Text(title)
                        .font(.footnote.weight(selected ? .semibold : .regular))
                        .foregroundStyle(selected ? .primary : .secondary)
                    if selected {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.footnote)
                            .foregroundStyle(Color.basaAccent)
                            .transition(.scale.combined(with: .opacity))
                    }
                }
            }
            .frame(minWidth: 88, maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("settings.appearance.\(value)")
        .accessibilityLabel(Text("\(String(localized: title)) appearance"))
        .accessibilityValue(selected ? "Selected" : "")
        .accessibilityAddTraits(selected ? [.isSelected] : [])
    }

    // MARK: - Version footer

    private var versionSection: some View {
        Section {
            Text(versionText)
                .font(.footnote).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .center)
                .accessibilityIdentifier("settings.version")
        }
    }

    private var versionText: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String
        let build = info?["CFBundleVersion"] as? String
        switch (short, build) {
        case let (short?, build?) where short != build: return "Basa \(short) (\(build))"
        case let (short?, _): return "Basa \(short)"
        case let (_, build?): return "Basa \(build)"
        default: return "Basa"
        }
    }

    // MARK: - Connection state

    private var syncState: (title: LocalizedStringResource, symbol: String, color: Color) {
        !sync.syncing && changingConnection ? ("Updating connection…", "wifi", .secondary) : sync.status
    }
}

/// A row's symbol on a soft square, neutral unless its colour says something, such as a failure.
struct SettingsIcon: View {
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 28
    let symbol: String
    let tint: Color?

    init(_ symbol: String, tint: Color? = nil) {
        self.symbol = symbol
        self.tint = tint
    }

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 14, weight: .semibold))
            .foregroundStyle(tint ?? Color.primary.opacity(0.78))
            .frame(width: side, height: side)
            .background((tint ?? .primary).opacity(tint == nil ? 0.07 : 0.14), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// Decorative mini-window schematic for each appearance option. Meaning is
/// carried by the enclosing button's accessibility label, not this drawing.
private struct AppearancePreview: View {
    let mode: String

    var body: some View {
        Group {
            if mode == "system" {
                HStack(spacing: 0) {
                    schematic(dark: false, compact: true)
                    schematic(dark: true, compact: true)
                }
            } else {
                schematic(dark: mode == "dark")
            }
        }
        .frame(height: 60)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .accessibilityHidden(true)
    }

    private func schematic(dark: Bool, compact: Bool = false) -> some View {
        let lineColor = dark ? Color.white.opacity(0.45) : Color.black.opacity(0.35)
        let titleColor = dark ? Color.white.opacity(0.9) : Color.black.opacity(0.8)
        let contentHeight: CGFloat = compact ? 54 : 48
        return HStack(alignment: .top, spacing: compact ? 4 : 6) {
            RoundedRectangle(cornerRadius: 4, style: .continuous)
                .fill(dark ? Color.white.opacity(0.18) : Color.black.opacity(0.10))
                .frame(width: compact ? 8 : 14, height: contentHeight)
            VStack(alignment: .leading, spacing: compact ? 3 : 5) {
                Capsule().fill(titleColor).frame(width: compact ? 16 : 34, height: 5)
                Capsule().fill(lineColor).frame(width: compact ? 24 : 52, height: 4)
                Capsule().fill(lineColor).frame(width: compact ? 19 : 44, height: 4)
                Spacer(minLength: 0)
                HStack(spacing: 4) {
                    Circle().fill(Color.basaAccent).frame(width: compact ? 6 : 9, height: compact ? 6 : 9)
                    Capsule().fill(lineColor).frame(width: compact ? 13 : 28, height: 4)
                }
            }.frame(height: contentHeight)
            Spacer(minLength: 0)
        }
        .padding(compact ? 5 : 8)
        .frame(maxWidth: .infinity)
        .background(Color.basaCanvas)
        .environment(\.colorScheme, dark ? .dark : .light)
    }
}

/// How pages look and type on this iPhone. The defaults are the editor's own (`DEFAULT_PREFERENCES`).
private struct EditorSettings: View {
    @Environment(Workspace.self) private var workspace
    @State private var values: [String: Any] = [:]

    var body: some View {
        CanvasForm {
            Section("Look") {
                Picker("Font", selection: value("font", "sans")) {
                    Text("Sans serif").tag("sans")
                    Text("Serif").tag("serif")
                    Text("Monospaced").tag("mono")
                }
                Picker("Accent color", selection: value("accent", WorkspaceAccent.sage.rawValue)) {
                    ForEach(WorkspaceAccent.allCases) { Text(verbatim: $0.title).tag($0.rawValue) }
                }
                .disabled(ThemeStore.shared.active != nil)
                Toggle("Colorful tags and options", isOn: value("colorful", true))
            }
            Section {
                Toggle("Check spelling", isOn: value("spellcheck", true))
                Toggle("Smart punctuation", isOn: value("typography", true))
                Toggle("Open pages read-only", isOn: value("readingMode", false))
            } header: { Text("Typing") } footer: { Text("For pages on this iPhone.") }
        }
        .navigationTitle("Editor").navigationBarTitleDisplayMode(.inline)
        .onAppear {
            do { values = try workspace.editorPreferences() } catch { workspace.report(error) }
        }
    }

    private func value<Value: Hashable>(_ key: String, _ initial: Value) -> Binding<Value> {
        Binding(get: { values[key] as? Value ?? initial }, set: { next in
            do {
                values = try workspace.setEditorPreferences([key: next])
                workspace.preferencesChanged?()
            } catch { workspace.report(error) }
        })
    }
}
