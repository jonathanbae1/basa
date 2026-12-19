import SwiftUI

struct SettingsView: View {
    @Environment(Workspace.self) private var workspace
    @AppStorage("appearance") private var appearance = "system"
    @State private var setup = false
    @State private var forgetting = false
    @State private var releasing: FfiSyncHold?
    @State private var changingConnection = false

    private var sync: HubSync { workspace.sync }

    var body: some View {
        Form {
            Section {
                Picker("Appearance", selection: $appearance) {
                    Text("System").tag("system")
                    Text("Light").tag("light")
                    Text("Dark").tag("dark")
                }.pickerStyle(.menu)
            }
            TaskReminderSettings()
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        if sync.syncing || changingConnection { ProgressView().controlSize(.small) }
                        Text(status).font(.headline)
                    }
                    if let error = sync.errorMessage {
                        Text(error).font(.callout).foregroundStyle(.secondary)
                    } else if let hold = sync.report?.held {
                        Text("\(hold.holder): \(hold.reason)").font(.callout)
                    } else if let report = sync.report, !sync.syncing {
                        let date = Date(timeIntervalSince1970: Double(report.finishedMs) / 1000)
                        Text("Last sync: \(date, format: .dateTime.month().day().hour().minute())")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                }.padding(.vertical, 4)
                if let config = sync.configuration {
                    LabeledContent("Hub", value: config.url).privacySensitive()
                    LabeledContent("Device", value: config.device).privacySensitive()
                }
                Group {
                    if sync.connected || sync.errorMessage != nil && sync.configuration != nil {
                        Button(sync.errorMessage == nil ? "Sync now" : "Try again", systemImage: "arrow.triangle.2.circlepath") {
                            Task { await sync.synchronize() }
                        }
                    }
                    if let hold = sync.report?.held, sync.errorMessage == nil {
                        Button("Release sync hold") { releasing = hold }
                    }
                    Button(sync.connected ? "Update connection" : "Connect to a hub") { setup = true }
                    if sync.connected {
                        Button("Disconnect", role: .destructive) { forgetting = true }
                    }
                }.disabled(sync.syncing || changingConnection)
            } header: {
                Text("Sync")
            } footer: {
                Text("Pages stay on this iPhone. Files over 15 MB download when you open them. Remove a download in Files without deleting the original on the hub.")
            }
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
                            HStack {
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
            if let report = sync.report { details(report) }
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

    private func changeConnection(_ change: @escaping () async throws -> Void) {
        guard !changingConnection else { return }
        changingConnection = true
        Task {
            defer { changingConnection = false }
            do { try await change() }
            catch { workspace.report(error) }
        }
    }

    private var status: String {
        if sync.syncing { return "Syncing…" }
        if changingConnection { return "Updating connection…" }
        if sync.errorMessage != nil { return "Sync needs attention" }
        if !sync.connected { return "On this iPhone only" }
        if sync.report?.held != nil { return "Sync paused" }
        guard let report = sync.report else { return "Connected" }
        return report.complete ? "Synced" : "Some changes are pending"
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
