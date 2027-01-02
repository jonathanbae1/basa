import SwiftUI

extension HubSync {
    /// Where this vault stands with its hub, in one line, for Settings and the drawer.
    var status: (title: LocalizedStringResource, symbol: String, color: Color) {
        if syncing { return ("Syncing…", "arrow.triangle.2.circlepath", .secondary) }
        if errorMessage != nil { return ("Sync needs attention", "exclamationmark.triangle.fill", .red) }
        if !connected { return ("On this iPhone only", "iphone", .secondary) }
        if report?.held != nil { return ("Sync paused", "pause.circle.fill", .orange) }
        guard let report else { return ("Connected", "wifi", .green) }
        return report.complete ? ("Synced", "checkmark.circle.fill", .green)
            : ("Some changes are pending", "clock.fill", .orange)
    }
}

/// The hub this vault syncs with: the connection, what the last sync left behind, and how to leave.
struct SyncSettings: View {
    @Environment(Workspace.self) private var workspace
    /// Settings stays up while a change runs, so its failure is never reported to a screen that has gone.
    @Binding var changing: Bool
    @State private var setup = false
    @State private var forgetting = false
    @State private var releasing: FfiSyncHold?

    private var sync: HubSync { workspace.sync }
    private var busy: Bool { sync.syncing || changing }

    var body: some View {
        CanvasForm {
            Section {
                if let config = sync.configuration {
                    LabeledContent("Hub") { Text(verbatim: config.url).privacySensitive() }
                    LabeledContent("Device") { Text(verbatim: config.device).privacySensitive() }
                }
                Button(sync.connected ? "Update connection" : "Connect to a hub") { setup = true }
                    .disabled(busy)
                    .accessibilityIdentifier("settings.connection.manage")
            } footer: {
                Text("The device token is kept in Keychain, not in the workspace.")
            }
            if let report = sync.report { details(report) }
            if sync.errorMessage == nil, let hold = sync.report?.held {
                Section {
                    Button("Release sync hold") { releasing = hold }
                        .disabled(busy)
                        .accessibilityIdentifier("settings.connection.releaseHold")
                } footer: { Text("\(hold.holder): \(hold.reason)") }
            }
            if sync.connected {
                Section {
                    Button("Disconnect", role: .destructive) { forgetting = true }
                        .disabled(busy)
                        .accessibilityIdentifier("settings.connection.disconnect")
                } footer: {
                    Text("Disconnecting removes this iPhone’s device token. Pages and downloads stay on this iPhone.")
                }
            }
        }
        .navigationTitle("Hub connection").navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(changing)
        .sheet(isPresented: $setup) { HubSetup(sync: sync) }
        .confirmationDialog("Disconnect from this hub?", isPresented: $forgetting, titleVisibility: .visible) {
            Button("Remove device token", role: .destructive) { change { try await sync.disconnect() } }
        } message: {
            Text("Your pages and downloads stay on this iPhone. Sync stops until you reconnect.")
        }
        .confirmationDialog("Release sync hold?", isPresented: Binding(
            get: { releasing != nil }, set: { if !$0 { releasing = nil } }
        ), titleVisibility: .visible, presenting: releasing) { hold in
            Button("Release and sync", role: .destructive) { change { try await sync.release(hold) } }
        } message: { hold in
            Text("\(hold.holder) may still be working. Syncing now can publish unfinished changes.")
        }
    }

    @ViewBuilder private func details(_ report: FfiSyncReport) -> some View {
        let pending = report.rejected.map(\.path) + report.deferred.map(\.path) + report.excluded.map(\.item)
            + report.incompleteLocal + report.incompleteHub
        if !pending.isEmpty || !report.warnings.isEmpty {
            Section("Last sync") {
                ForEach(pending.indices, id: \.self) { index in
                    Label(pending[index].isEmpty ? String(localized: "Workspace folder") : pending[index], systemImage: "clock")
                }
                if !report.warnings.isEmpty {
                    Text("Some files need attention. Check storage and file permissions before syncing again.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
        }
    }

    private func change(_ work: @escaping () async throws -> Void) {
        guard !changing else { return }
        changing = true
        Task {
            defer { changing = false }
            do { try await work() } catch { workspace.report(error) }
        }
    }
}

struct HubSetup: View {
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
            CanvasForm {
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
                    Text("Use a separate device token for this iPhone. Basa stores it in Keychain, not in the workspace.")
                }
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                Section {
                    if connecting {
                        HStack { ActivityMark(.checking); Text("Connecting…") }
                            .frame(maxWidth: .infinity, minHeight: 44)
                    } else {
                        Button("Connect and sync", action: connect).disabled(!canConnect)
                    }
                } footer: {
                    Text("Connecting shares this workspace with the hub and brings the hub’s pages to this iPhone.")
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
