import SwiftUI

struct SettingsView: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @AppStorage("appearance") private var appearance = "system"
    @State private var setup = false
    @State private var forgetting = false
    @State private var releasing: FfiSyncHold?
    @State private var changingConnection = false

    private var sync: HubSync { workspace.sync }
    private var busy: Bool { sync.syncing || changingConnection }

    var body: some View {
        Form {
            syncSection
            conflictsSection
            if let report = sync.report { details(report) }
            if sync.configuration != nil { connectionSection }
            sensitiveSection
            vaultSection
            appearanceSection
            TaskReminderSettings()
            versionSection
        }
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

    private var syncSection: some View {
        let state = syncState
        return Section {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 8) {
                    if busy {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: state.symbol).foregroundStyle(state.color)
                    }
                    Text(state.title).font(.headline)
                }
                if let error = sync.errorMessage {
                    Text(error).font(.callout).foregroundStyle(.red)
                } else if let hold = sync.report?.held {
                    Text("\(hold.holder): \(hold.reason)").font(.callout)
                } else if let report = sync.report, !sync.syncing {
                    let date = Date(timeIntervalSince1970: Double(report.finishedMs) / 1000)
                    Text("Last sync: \(date, format: .dateTime.month().day().hour().minute())")
                        .font(.subheadline).foregroundStyle(.secondary)
                }
            }.padding(.vertical, 4)
            if sync.configuration == nil {
                manageConnection
            } else if sync.connected || sync.errorMessage != nil {
                Button(sync.errorMessage == nil ? "Sync now" : "Try again", systemImage: "arrow.triangle.2.circlepath") {
                    Task { await sync.synchronize() }
                }
                .buttonStyle(.borderedProminent)
                .disabled(busy)
                .accessibilityIdentifier("settings.sync")
            }
        } header: {
            Text("Sync")
        } footer: {
            if sync.configuration != nil {
                Text("Files over 15 MB download when you open them. Removing a download keeps the original on the hub.")
            } else {
                Text("Connect a hub to sync this vault across devices.")
            }
        }
    }

    // MARK: - Conflicts (surfaced immediately after status)

    @ViewBuilder private var conflictsSection: some View {
        if !sync.conflicts.isEmpty {
            Section {
                ForEach(sync.conflicts, id: \.self) { conflict in
                    let path = conflict.conflictFile ?? conflict.path
                    Button {
                        if let page = workspace.pages.first(where: { $0.path == path }) {
                            workspace.open(page.id)
                        } else {
                            workspace.go(.files)
                        }
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(conflict.path).foregroundStyle(.primary)
                                Text(conflict.conflictFile ?? "Open original")
                                    .font(.callout).foregroundStyle(.secondary)
                            }
                            Spacer(minLength: 4)
                            Image(systemName: "chevron.forward").font(.caption).foregroundStyle(.secondary)
                        }.frame(minHeight: 44).contentShape(Rectangle())
                    }
                }
            } header: {
                Text("Conflicts")
            } footer: {
                Text("The hub kept its version at the original path. Open the separate copy to review your changes.")
            }
        }
    }

    private var manageConnection: some View {
        Button(sync.connected ? "Update connection" : "Connect to a hub") { setup = true }
            .disabled(busy)
            .accessibilityIdentifier("settings.connection.manage")
    }

    private var connectionSection: some View {
        Section {
            if let config = sync.configuration {
                LabeledContent("Hub", value: config.url).privacySensitive()
                LabeledContent("Device", value: config.device).privacySensitive()
            }
            manageConnection
        } header: {
            Text("Connection")
        } footer: {
            Text("Basa stores this iPhone’s device token in Keychain, not in the vault.")
        }
    }

    /// Sensitive and destructive controls, separated from the actions above.
    @ViewBuilder private var sensitiveSection: some View {
        if sync.connected || sync.report?.held != nil && sync.errorMessage == nil {
            Section {
                if let hold = sync.report?.held, sync.errorMessage == nil {
                    Button("Release sync hold") { releasing = hold }
                        .disabled(busy)
                        .accessibilityIdentifier("settings.connection.releaseHold")
                }
                if sync.connected {
                    Button("Disconnect", role: .destructive) { forgetting = true }
                        .disabled(busy)
                        .accessibilityIdentifier("settings.connection.disconnect")
                }
            } footer: {
                Text("Disconnecting removes this iPhone’s device token. Your pages and downloads stay on this iPhone.")
            }
        }
    }

    // MARK: - Vault overview

    private var vaultSection: some View {
        Section {
            LabeledContent("Pages", value: "\(workspace.pages.count)")
                .accessibilityIdentifier("settings.vault.pages")
            Button { workspace.go(.files) } label: {
                vaultLinkLabel("Files", systemImage: "folder")
            }.accessibilityIdentifier("settings.vault.files")
            Button { workspace.go(.trash) } label: {
                vaultLinkLabel("Trash", systemImage: "trash")
            }.accessibilityIdentifier("settings.vault.trash")
        } header: {
            Text("Vault")
        }
    }

    private func vaultLinkLabel(_ title: String, systemImage: String) -> some View {
        HStack(spacing: 10) {
            Image(systemName: systemImage).frame(width: 24).foregroundStyle(Color.accentColor)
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
                    HStack(alignment: .top, spacing: 12) {
                        appearanceOption(value: "system", title: "System")
                        appearanceOption(value: "light", title: "Light")
                        appearanceOption(value: "dark", title: "Dark")
                    }
                    appearancePicker
                }
            }
        } header: {
            Text("Appearance")
        } footer: {
            Text("System follows your iPhone’s appearance.")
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

    private func appearanceOption(value: String, title: String) -> some View {
        let selected = appearance == value
        return Button {
            guard appearance != value else { return }
            appearance = value
            Feedback.selection()
        } label: {
            VStack(spacing: 8) {
                AppearancePreview(mode: value)
                    .overlay(alignment: .topTrailing) {
                        if selected {
                            Image(systemName: "checkmark.circle.fill")
                                .symbolRenderingMode(.palette)
                                .foregroundStyle(.white, Color.accentColor)
                                .padding(6)
                        }
                    }
                    .overlay {
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .stroke(selected ? Color.accentColor : Color.secondary.opacity(0.25),
                                    lineWidth: selected ? 2 : 1)
                    }
                Text(title)
                    .font(.subheadline.weight(selected ? .semibold : .regular))
                    .foregroundStyle(selected ? .primary : .secondary)
            }
            .frame(minWidth: 96, maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("settings.appearance.\(value)")
        .accessibilityLabel("\(title) appearance")
        .accessibilityValue(selected ? "Selected" : "")
        .accessibilityAddTraits(selected ? [.isSelected] : [])
    }

    // MARK: - Version footer

    private var versionSection: some View {
        Section {
            Text(versionText)
                .font(.footnote).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .center)
                .padding(.vertical, 2)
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

    private func changeConnection(_ change: @escaping () async throws -> Void) {
        guard !changingConnection else { return }
        changingConnection = true
        Task {
            defer { changingConnection = false }
            do { try await change() }
            catch { workspace.report(error) }
        }
    }

    private var syncState: (title: String, symbol: String, color: Color) {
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
        let pending = report.rejected.map(\.path) + report.deferred.map(\.path) + report.excluded.map(\.item)
            + report.incompleteLocal + report.incompleteHub
        if !pending.isEmpty || !report.warnings.isEmpty {
            Section("Last sync") {
                ForEach(pending.indices, id: \.self) { index in
                    Label(pending[index].isEmpty ? "Vault folder" : pending[index], systemImage: "clock")
                }
                if !report.warnings.isEmpty {
                    Text("Some files need attention. Check storage and file permissions before syncing again.")
                }
            }
        }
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
        .frame(height: 64)
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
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
