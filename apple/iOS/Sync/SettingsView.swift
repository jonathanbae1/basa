import SwiftUI

/// Settings, presented as a sheet over the workspace: a searchable list of compact, icon-led groups. Each row and
/// group answers to the words that name it, so the search finds a control by what it does.
struct SettingsView: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @AppStorage("appearance") private var appearance = "system"
    @State private var query = ""
    @State private var setup = false
    @State private var forgetting = false
    @State private var releasing: FfiSyncHold?
    @State private var changingConnection = false

    private var sync: HubSync { workspace.sync }
    private var busy: Bool { sync.syncing || changingConnection }
    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack {
            let show = visible
            Form {
                if show.sync { syncSection }
                if show.conflicts { conflictsSection }
                if show.details, let report = sync.report { details(report) }
                if show.connection { connectionSection }
                if show.release || show.disconnect { sensitiveSection(show) }
                if show.pages || show.files || show.trash { vaultSection(show) }
                if show.workspace { workspaceSection }
                if show.appearance { appearanceSection }
                if show.editor { EditorSettings() }
                if show.reminders { TaskReminderSettings() }
                if show.calendar || show.assistant { connectedSection(show) }
                if show.version { versionSection }
            }
            .formStyle(.grouped)
            .listSectionSpacing(.compact)
            .environment(\.defaultMinListRowHeight, 40)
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
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("Search settings"))
        }
        .interactiveDismissDisabled(changingConnection)
        .sheet(isPresented: $setup) { HubSetup(sync: sync) }
        .confirmationDialog("Disconnect from this hub?", isPresented: $forgetting, titleVisibility: .visible) {
            Button("Remove device token", role: .destructive) {
                changeConnection { try await sync.disconnect() }
            }
        } message: {
            Text("Your pages and downloads stay on this iPhone. Sync stops until you reconnect.")
        }
        .confirmationDialog("Release sync hold?", isPresented: Binding(
            get: { releasing != nil }, set: { if !$0 { releasing = nil } }
        ), titleVisibility: .visible, presenting: releasing) { hold in
            Button("Release and sync", role: .destructive) {
                changeConnection { try await sync.release(hold) }
            }
        } message: { hold in
            Text("\(hold.holder) may still be working. Syncing now can publish unfinished changes.")
        }
    }

    /// The sheet sits over the workspace: a row that goes elsewhere closes it as it goes.
    private func leave(for destination: () -> Void) {
        dismiss()
        destination()
    }

    // MARK: - Search

    private struct Visible {
        var sync = true, conflicts = true, details = true, connection = true, release = true, disconnect = true
        var pages = true, files = true, trash = true, appearance = true, reminders = true, version = true
        var workspace = true, editor = true, calendar = true, assistant = true

        var any: Bool {
            sync || conflicts || details || connection || release || disconnect || pages || files || trash
                || appearance || reminders || version || workspace || editor || calendar || assistant
        }
    }

    private func matches(_ words: String...) -> Bool {
        term.isEmpty || words.contains { $0.localizedStandardContains(term) }
    }

    private func pendingPaths(_ report: FfiSyncReport) -> [String] {
        report.rejected.map(\.path) + report.deferred.map(\.path) + report.excluded.map(\.item)
            + report.incompleteLocal + report.incompleteHub
    }

    private var visible: Visible {
        let report = sync.report
        let hold = report?.held != nil && sync.errorMessage == nil
        var show = Visible()
        show.sync = matches(String(localized: "Sync"), String(localized: syncState.title), String(localized: "Sync now"),
                            String(localized: "Connect to a hub"), String(localized: "Hub"), "Status")
        show.conflicts = !sync.conflicts.isEmpty
            && (matches(String(localized: "Conflicts")) || sync.conflicts.contains { matches($0.path, $0.conflictFile ?? "") })
        show.details = report.map { !pendingPaths($0).isEmpty || !$0.warnings.isEmpty } == true
            && matches(String(localized: "Last sync"), String(localized: "Pending"), String(localized: "Warnings"))
        show.connection = sync.configuration != nil
            && matches(String(localized: "Connection"), String(localized: "Hub"), String(localized: "Device"),
                       String(localized: "Update connection"), "Keychain")
        show.release = hold
            && matches(String(localized: "Release sync hold"), String(localized: "Sync"))
        show.disconnect = sync.connected
            && matches(String(localized: "Disconnect"), String(localized: "Connection"), String(localized: "Device"), "Token")
        show.pages = matches(String(localized: "Pages"), String(localized: "Vault"))
        show.files = matches(String(localized: "Files"), String(localized: "Vault"), "Attachments", "Downloads")
        show.trash = matches(String(localized: "Trash"), String(localized: "Vault"), "Deleted")
        show.appearance = matches(String(localized: "Appearance"), String(localized: "System"), String(localized: "Light"),
                                  String(localized: "Dark"), "Theme", "Dark mode")
        show.reminders = matches(String(localized: "Task reminders"), "Notifications", "Reminders", "Tasks", "Due")
        show.workspace = matches(String(localized: "Workspace"), String(localized: "Home"), "Name", "Icon", "Color", "Sections")
        show.editor = matches(String(localized: "Editor"), "Font", "Accent", "Read-only", "Spelling", "Typography", "Colorful tags")
        show.calendar = matches(String(localized: "Calendars"), "Events", "Calendar")
        show.assistant = matches(String(localized: "Assistant"), "AI", "Model", "Agent")
        show.version = matches(String(localized: "Version"), versionText)
        return show
    }

    // MARK: - Sync

    private var syncSection: some View {
        let state = syncState
        return Section {
            HStack(spacing: 12) {
                if busy {
                    ProgressView().controlSize(.small).frame(width: 28, height: 28)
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
                manageConnection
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
                .disabled(busy)
                .accessibilityIdentifier("settings.sync")
            }
        } footer: {
            if sync.configuration != nil {
                Text("Files over 15 MB download when you open them.")
            } else {
                Text("Connect a hub to sync this vault across devices.")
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
                            Text(conflict.conflictFile ?? "Open original")
                                .font(.footnote).foregroundStyle(.secondary)
                        }
                        Spacer(minLength: 4)
                        Image(systemName: "chevron.forward").font(.caption).foregroundStyle(.tertiary)
                    }.contentShape(Rectangle())
                }
            }
        } header: {
            Text("Conflicts")
        } footer: {
            Text("The hub kept its version. Open the separate copy to review your changes.")
        }
    }

    private var manageConnection: some View {
        Button { setup = true } label: {
            Label {
                if sync.connected { Text("Update connection") } else { Text("Connect to a hub") }
            } icon: {
                SettingsIcon("link")
            }
        }
        .disabled(busy)
        .accessibilityIdentifier("settings.connection.manage")
    }

    private var connectionSection: some View {
        Section {
            if let config = sync.configuration {
                LabeledContent {
                    Text(config.url).privacySensitive()
                } label: {
                    Label { Text("Hub") } icon: { SettingsIcon("network") }
                }
                LabeledContent {
                    Text(config.device).privacySensitive()
                } label: {
                    Label { Text("Device") } icon: { SettingsIcon("iphone") }
                }
            }
            manageConnection
        } header: {
            Text("Connection")
        } footer: {
            Text("The device token is kept in Keychain, not in the vault.")
        }
    }

    /// Sensitive and destructive controls, separated from the actions above.
    private func sensitiveSection(_ show: Visible) -> some View {
        Section {
            if show.release, let hold = sync.report?.held {
                Button { releasing = hold } label: {
                    Label { Text("Release sync hold") } icon: { SettingsIcon("lock.open", tint: .orange) }
                }
                .disabled(busy)
                .accessibilityIdentifier("settings.connection.releaseHold")
            }
            if show.disconnect {
                Button(role: .destructive) { forgetting = true } label: {
                    Label { Text("Disconnect") } icon: { SettingsIcon("wifi.slash", tint: .red) }
                }
                .disabled(busy)
                .accessibilityIdentifier("settings.connection.disconnect")
            }
        } footer: {
            if show.disconnect {
                Text("Disconnecting removes this iPhone’s device token. Pages and downloads stay on this iPhone.")
            }
        }
    }

    // MARK: - Vault overview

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
                }.accessibilityIdentifier("settings.vault.files")
            }
            if show.trash {
                Button { leave { workspace.go(.trash) } } label: {
                    vaultLinkLabel("Trash", systemImage: "trash")
                }.accessibilityIdentifier("settings.vault.trash")
            }
        } header: {
            Text("Vault")
        }
    }

    private var workspaceSection: some View {
        Section {
            Button { leave { workspace.pageSheet = .appearance } } label: {
                vaultLinkLabel("Name, icon and color", systemImage: "paintpalette")
            }.accessibilityIdentifier("settings.workspace.appearance")
            Button { leave { workspace.pageSheet = .homeSections } } label: {
                vaultLinkLabel("Home sections", systemImage: "house")
            }.accessibilityIdentifier("settings.workspace.home")
        } header: { Text("Workspace") } footer: { Text("Shared with every device that syncs this vault.") }
    }

    private func connectedSection(_ show: Visible) -> some View {
        Section {
            if show.calendar {
                NavigationLink { CalendarSourceList() } label: { Label { Text("Calendars") } icon: { SettingsIcon("calendar") } }
                    .accessibilityIdentifier("settings.calendars")
            }
            if show.assistant {
                NavigationLink { AssistantSettings() } label: { Label { Text("Assistant") } icon: { SettingsIcon("sparkles") } }
                    .accessibilityIdentifier("settings.assistant")
            }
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

    private var appearanceSection: some View {
        Section {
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
        } header: {
            Text("Appearance")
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
                            .stroke(selected ? Color.accentColor : Color.secondary.opacity(0.25),
                                    lineWidth: selected ? 2 : 0.5)
                    }
                HStack(spacing: 4) {
                    Text(title)
                        .font(.footnote.weight(selected ? .semibold : .regular))
                        .foregroundStyle(selected ? .primary : .secondary)
                    if selected {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.footnote)
                            .foregroundStyle(Color.accentColor)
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

    /// A change that can fail reports to the workspace when it ends; the sheet stays up until then (`Done` and the
    /// swipe are off), so the report is never made to a screen that has gone.
    private func changeConnection(_ change: @escaping () async throws -> Void) {
        guard !changingConnection else { return }
        changingConnection = true
        Task {
            defer { changingConnection = false }
            do { try await change() }
            catch { workspace.report(error) }
        }
    }

    private var syncState: (title: LocalizedStringResource, symbol: String, color: Color) {
        if sync.syncing { return ("Syncing…", "arrow.triangle.2.circlepath", .secondary) }
        if changingConnection { return ("Updating connection…", "wifi", .secondary) }
        if sync.errorMessage != nil { return ("Sync needs attention", "exclamationmark.triangle.fill", .red) }
        if !sync.connected { return ("On this iPhone only", "iphone", .secondary) }
        if sync.report?.held != nil { return ("Sync paused", "pause.circle.fill", .orange) }
        guard let report = sync.report else { return ("Connected", "wifi", .green) }
        return report.complete ? ("Synced", "checkmark.circle.fill", .green)
            : ("Some changes are pending", "clock.fill", .orange)
    }

    @ViewBuilder private func details(_ report: FfiSyncReport) -> some View {
        let pending = pendingPaths(report)
        Section("Last sync") {
            ForEach(pending.indices, id: \.self) { index in
                Label(pending[index].isEmpty ? "Vault folder" : pending[index], systemImage: "clock")
            }
            if !report.warnings.isEmpty {
                Text("Some files need attention. Check storage and file permissions before syncing again.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
    }
}

/// A row's symbol on a soft tinted square: the one colour a row carries.
private struct SettingsIcon: View {
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 28
    let symbol: String
    var tint: Color

    init(_ symbol: String, tint: Color = .accentColor) {
        self.symbol = symbol
        self.tint = tint
    }

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 14, weight: .semibold))
            .foregroundStyle(tint)
            .frame(width: side, height: side)
            .background(tint.opacity(0.14), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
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
                    Circle().fill(Color.accentColor).frame(width: compact ? 6 : 9, height: compact ? 6 : 9)
                    Capsule().fill(lineColor).frame(width: compact ? 13 : 28, height: 4)
                }
            }.frame(height: contentHeight)
            Spacer(minLength: 0)
        }
        .padding(compact ? 5 : 8)
        .frame(maxWidth: .infinity)
        .background(dark ? Color.black : Color.white)
    }
}

/// How pages look and type on this iPhone. The defaults are the editor's own (`DEFAULT_PREFERENCES`).
private struct EditorSettings: View {
    @Environment(Workspace.self) private var workspace
    @State private var values: [String: Any] = [:]

    var body: some View {
        Section {
            Picker("Font", selection: value("font", "sans")) {
                Text("Sans serif").tag("sans")
                Text("Serif").tag("serif")
                Text("Monospaced").tag("mono")
            }
            Picker("Accent color", selection: value("accent", WorkspaceAccent.violet.rawValue)) {
                ForEach(WorkspaceAccent.allCases) { Text($0.rawValue.capitalized).tag($0.rawValue) }
            }
            Toggle("Colorful tags and options", isOn: value("colorful", true))
            Toggle("Check spelling", isOn: value("spellcheck", true))
            Toggle("Smart punctuation", isOn: value("typography", true))
            Toggle("Open pages read-only", isOn: value("readingMode", false))
        } header: { Text("Editor") } footer: { Text("For pages on this iPhone.") }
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

private struct HubSetup: View {
    @Environment(\.dismiss) private var dismiss
    let sync: HubSync
    @State private var address: String
    @State private var device: String
    @State private var token = ""
    @State private var errorMessage: String?
    @State private var connecting = false
    private enum Field: Hashable { case address, device, token }
    @FocusState private var focused: Field?

    private var canConnect: Bool {
        !connecting && !sync.syncing && address.contains { !$0.isWhitespace }
            && device.contains { !$0.isWhitespace } && token.contains { !$0.isWhitespace }
    }

    init(sync: HubSync) {
        self.sync = sync
        _address = State(initialValue: sync.configuration?.url ?? "")
        _device = State(initialValue: sync.configuration?.device ?? "iphone")
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Hub address", text: $address)
                        .accessibilityIdentifier("hub.address")
                        .keyboardType(.URL).textContentType(.URL)
                        .privacySensitive().focused($focused, equals: .address)
                        .submitLabel(.next).onSubmit { focused = .device }
                    TextField("Device name", text: $device)
                        .accessibilityIdentifier("hub.device")
                        .privacySensitive().focused($focused, equals: .device)
                        .submitLabel(.next).onSubmit { focused = .token }
                    SecureField("Device token", text: $token)
                        .accessibilityIdentifier("hub.token")
                        .privacySensitive().focused($focused, equals: .token)
                        .submitLabel(.done).onSubmit { focused = nil }
                } footer: {
                    Text("Use a separate device token for this iPhone. Basa stores it in Keychain, not in the vault.")
                }
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                Section {
                    if connecting {
                        ProgressView("Connecting…").frame(maxWidth: .infinity, minHeight: 44)
                    } else {
                        Button("Connect and sync", action: connect).disabled(!canConnect)
                    }
                } footer: {
                    Text("Connecting shares this vault with the hub and brings the hub’s pages to this iPhone.")
                }
            }
            .disabled(connecting)
            .scrollDismissesKeyboard(.interactively)
            .alert("Couldn’t connect", isPresented: Binding(
                get: { errorMessage != nil }, set: { if !$0 { errorMessage = nil } }
            )) {
                Button("OK") { focused = .token }
            } message: { Text(errorMessage ?? "") }
            .navigationTitle("Hub connection")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }.disabled(connecting)
                }
            }
        }
        .interactiveDismissDisabled(connecting)
        .holdsArrival(when: connecting || !token.isEmpty)
    }

    private func connect() {
        guard canConnect else { return }
        focused = nil
        let secret = token
        token = ""
        connecting = true
        Task {
            defer { connecting = false }
            do {
                try await sync.connect(address: address, device: device, token: secret)
                dismiss()
            } catch { errorMessage = error.localizedDescription }
        }
    }
}
