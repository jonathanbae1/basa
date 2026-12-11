import SwiftUI

// New in Basa: Settings → Sync and the status mark in the sidebar footer. Both read `SyncModel`; neither
// runs a cycle but through it. While an agent holds the device's sync the mark is a pause sign, Settings has a
// line with Release, and Sync now asks before it releases the hold.
//
// Accessibility identifiers: `settings.tab.sync`, `settings.sync.url`, `settings.sync.device`, `settings.sync.token`,
// `settings.sync.connect`, `settings.sync.syncNow`, `settings.sync.disconnect`, `settings.sync.lastSync`,
// `settings.sync.held` (the hold's line), `settings.sync.release`,
// `settings.sync.sent`, `settings.sync.received`, `settings.sync.conflict.<n>`, `settings.sync.deferred`,
// `settings.sync.rejected`, `settings.sync.excluded`, `settings.sync.incomplete`, `settings.sync.warnings`,
// `settings.sync.error`, `settings.sync.empty`; `sidebar.sync` (the mark; its value is `syncing`, `synced`, `waiting`,
// `held: <holder>` or the error).

/// How a cycle's counts read in a sentence: "2 changed, 1 moved", or "nothing".
enum SyncText {
    static func counts(_ counts: SyncCounts) -> String {
        var parts: [String] = []
        if counts.puts > 0 { parts.append(String(localized: "\(counts.puts) changed")) }
        if counts.moves > 0 { parts.append(String(localized: "\(counts.moves) moved")) }
        if counts.deletes > 0 { parts.append(String(localized: "\(counts.deletes) deleted")) }
        return parts.isEmpty ? String(localized: "nothing") : parts.joined(separator: ", ")
    }

    static func time(_ date: Date) -> String {
        date.formatted(date: .abbreviated, time: .standard)
    }

    /// The tooltip and accessibility value of the sidebar mark.
    static func summary(_ status: SyncModel.Status) -> String? {
        switch status {
        case .off: nil
        case .waiting: String(localized: "Sync is on. The first sync has not finished.")
        case .syncing: String(localized: "Syncing…")
        case let .held(hold): String(localized: "Sync is paused by \(hold.holder): \(hold.reason). ") + expiry(hold)
        case let .synced(date, conflicts):
            String(localized: "Synced at \(date.formatted(date: .omitted, time: .shortened))")
                + (conflicts > 0 ? ". " + String(localized: "\(conflicts) conflicts kept as copies.") : "")
        case let .failed(message): String(localized: "Sync failed: \(message)")
        }
    }

    static func expiry(_ hold: SyncHold) -> String {
        let time = hold.expires.formatted(date: .omitted, time: .shortened)
        return hold.expired
            ? String(localized: "The hold expired at \(time); it stays until you release it.")
            : String(localized: "The hold expires at \(time).")
    }

    /// What Sync now asks while sync is held.
    static func releaseQuestion(_ hold: SyncHold) -> String {
        String(localized: "Held by \(hold.holder) since \(hold.taken.formatted(date: .omitted, time: .shortened)) for “\(hold.reason)”. ")
            + String(localized: "Release and sync?")
    }
}

/// The footer mark: a spinner while a cycle runs, a pause sign while sync is held, a check with the time in its tooltip,
/// a warning with the message. Nothing is shown when the vault does not sync. Clicking it syncs now; while held it asks
/// first.
struct SyncStatusMark: View {
    var model: SyncModel
    /// The hold the confirmation was opened for; the release names it, not whatever holds sync when it is confirmed.
    @State private var confirming: SyncHold?

    var body: some View {
        if let summary = SyncText.summary(model.status) {
            Group {
                switch model.status {
                case .syncing:
                    ProgressView()
                        .controlSize(.small)
                        .scaleEffect(0.6)
                        .frame(width: 20, height: 20)
                case .off:
                    EmptyView()
                default:
                    Button {
                        if let hold = model.hold { confirming = hold } else { Task { await model.syncNow() } }
                    } label: {
                        Image(systemName: symbol)
                            .foregroundStyle(tint)
                            .frame(width: 20, height: 20)
                            .contentShape(Rectangle())
                    }
                    .hoverRowButton()
                }
            }
            .help(summary)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Sync")
            .accessibilityValue(value)
            .accessibilityIdentifier("sidebar.sync")
            .modifier(ReleaseConfirmation(model: model, shown: $confirming))
        }
    }

    private var symbol: String {
        switch model.status {
        case .failed: "exclamationmark.triangle.fill"
        case .held: "pause.circle"
        case .synced: "checkmark.circle"
        default: "arrow.triangle.2.circlepath"
        }
    }

    private var tint: Color {
        switch model.status {
        case .failed: .orange
        case let .held(hold) where hold.expired: .orange
        default: .secondary
        }
    }

    private var value: String {
        switch model.status {
        case .off: ""
        case .waiting: "waiting"
        case .syncing: "syncing"
        case let .held(hold): "held: \(hold.holder)"
        case .synced: "synced"
        case let .failed(message): "error: \(message)"
        }
    }
}

/// Sync now while held asks first; confirming releases the hold shown in the question and syncs. A hold
/// another writer took after the question opened is not released.
private struct ReleaseConfirmation: ViewModifier {
    var model: SyncModel
    @Binding var shown: SyncHold?

    func body(content: Content) -> some View {
        content.confirmationDialog(
            shown.map(SyncText.releaseQuestion) ?? "", isPresented: Binding(get: { shown != nil }, set: { if !$0 { shown = nil } }),
            titleVisibility: .visible, presenting: shown
        ) { hold in
            Button("Release and Sync") { Task { await model.releaseAndSync(hold) } }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("The agent's job is published as it is now.")
        }
    }
}

/// How many rows of a list the tab shows before "and N more".
private let listLimit = 6

struct SyncSettings: View {
    var state: AppState

    var body: some View {
        if let model = state.models?.sync, model.isAvailable {
            SyncForm(state: state, model: model)
        } else {
            Text("Open a vault to sync it.")
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, minHeight: 120)
                .padding()
                .accessibilityIdentifier("settings.sync.empty")
        }
    }
}

private struct SyncForm: View {
    var state: AppState
    var model: SyncModel
    @State private var url = ""
    @State private var device = ""
    @State private var token = ""
    @State private var working = false
    @State private var confirming: SyncHold?

    var body: some View {
        Form {
            Section("Hub") {
                // verbatim, so the example address is plain placeholder text and not a string SwiftUI may read as a link
                TextField("Hub URL", text: $url, prompt: Text(verbatim: "https://hub.example.com:8443"))
                    #if os(iOS)
                    .textContentType(.URL)
                    #endif
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("settings.sync.url")
                TextField("Device name", text: $device)
                    .accessibilityIdentifier("settings.sync.device")
                SecureField("Token", text: $token, prompt: Text(model.hasToken ? "Saved in the Keychain" : "Paste the hub token"))
                    .accessibilityIdentifier("settings.sync.token")
                HStack {
                    Button(model.isConfigured ? "Save" : "Connect") { connect() }
                        .disabled(working || model.isSyncing || url.trimmingCharacters(in: .whitespaces).isEmpty
                            || device.trimmingCharacters(in: .whitespaces).isEmpty
                            || (token.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !model.hasToken))
                        .accessibilityIdentifier("settings.sync.connect")
                    Spacer()
                    Button("Sync now") {
                        if let hold = model.hold { confirming = hold } else { Task { await model.syncNow() } }
                    }
                    .disabled(!model.isConfigured || model.isSyncing)
                    .accessibilityIdentifier("settings.sync.syncNow")
                    Button("Disconnect", role: .destructive) { disconnect() }
                        .disabled(!model.hasToken || working)
                        .accessibilityIdentifier("settings.sync.disconnect")
                }
            }

            if model.isConfigured || model.report != nil || model.errorMessage != nil {
                status
            }
        }
        .formStyle(.grouped)
        .onChange(of: model.hub, initial: true) { _, hub in
            if url.isEmpty { url = hub?.url ?? "" }
            if device.isEmpty { device = hub?.device ?? PlatformDevice.name }
        }
        .modifier(ReleaseConfirmation(model: model, shown: $confirming))
    }

    private func connect() {
        working = true
        let entered = token
        Task {
            await model.connect(url: url, device: device, token: entered)
            if model.errorMessage == nil { token = "" }
            working = false
        }
    }

    private func disconnect() {
        working = true
        Task {
            await model.disconnect()
            working = false
        }
    }

    @ViewBuilder private var status: some View {
        Section("Status") {
            if model.isSyncing {
                LabeledContent("Last sync") {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.small)
                        Text("Syncing…")
                    }
                }
            } else {
                LabeledContent("Last sync", value: model.report.map { SyncText.time($0.finished) } ?? "Not yet")
                    .accessibilityIdentifier("settings.sync.lastSync")
            }
            if let hold = model.hold {
                LabeledContent("Paused by \(hold.holder)") {
                    HStack {
                        Text(hold.reason)
                            .lineLimit(2)
                            .truncationMode(.tail)
                        Button("Release") { Task { await model.releaseAndSync(hold) } }
                            .disabled(model.isSyncing)
                            .accessibilityIdentifier("settings.sync.release")
                    }
                }
                .help(SyncText.expiry(hold))
                .accessibilityIdentifier("settings.sync.held")
                Text(SyncText.expiry(hold))
                    .font(.caption)
                    .foregroundStyle(hold.expired ? .orange : .secondary)
            }
            if let report = model.report {
                LabeledContent("Sent", value: SyncText.counts(report.pushed))
                    .accessibilityIdentifier("settings.sync.sent")
                LabeledContent("Received", value: SyncText.counts(report.adopted))
                    .accessibilityIdentifier("settings.sync.received")
                conflicts(report)
                notes(String(localized: "Left for the next sync"), report.deferred, id: "deferred")
                notes(String(localized: "Refused by the hub"), report.rejected, id: "rejected")
                notes(String(localized: "Not synced"), report.excluded, id: "excluded")
                folders(report)
                if !report.warnings.isEmpty {
                    Text(report.warnings.joined(separator: "\n"))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("settings.sync.warnings")
                }
            }
            if let message = model.errorMessage {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .textSelection(.enabled)
                    .accessibilityIdentifier("settings.sync.error")
            }
        }
    }

    /// Each conflict opens the copy that kept this device's version, beside the hub's.
    @ViewBuilder private func conflicts(_ report: SyncReport) -> some View {
        if !report.conflicts.isEmpty {
            LabeledContent("Conflicts", value: "\(report.conflicts.count)")
            ForEach(Array(report.conflicts.prefix(listLimit).enumerated()), id: \.offset) { index, conflict in
                Button {
                    open(conflict)
                } label: {
                    Label("Open the copy of \(conflict.path)", systemImage: "arrow.up.right.square")
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                .linkButtonStyle()
                .help(conflict.copy ?? conflict.path)
                .accessibilityIdentifier("settings.sync.conflict.\(index)")
            }
            more(report.conflicts.count)
        }
    }

    @ViewBuilder private func notes(_ title: String, _ items: [SyncNote], id: String) -> some View {
        if !items.isEmpty {
            LabeledContent(title, value: "\(items.count)")
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(items.prefix(listLimit).enumerated()), id: \.offset) { _, item in
                    Text(item.reason.isEmpty ? item.path : "\(item.path): \(item.reason)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .truncationMode(.middle)
                }
                more(items.count)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("settings.sync.\(id)")
        }
    }

    @ViewBuilder private func folders(_ report: SyncReport) -> some View {
        let all = report.incompleteLocal.map { String(localized: "\($0) (this Mac)") } + report.incompleteHub.map { String(localized: "\($0) (hub)") }
        if !all.isEmpty {
            LabeledContent("Folders not read completely", value: "\(all.count)")
            VStack(alignment: .leading, spacing: 2) {
                ForEach(all.prefix(listLimit), id: \.self) { folder in
                    Text(folder)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                more(all.count)
            }
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("settings.sync.incomplete")
        }
    }

    @ViewBuilder private func more(_ count: Int) -> some View {
        if count > listLimit {
            Text("and \(count - listLimit) more")
                .font(.caption)
                .foregroundStyle(.tertiary)
        }
    }

    private func open(_ conflict: SyncConflict) {
        guard let models = state.models else { return }
        let target = conflict.copy ?? conflict.path
        if let node = models.sidebar.tree.nodes.first(where: { $0.path == target }) {
            models.sidebar.select(node.id)
            #if os(macOS)
            MainWindowReference.window?.makeKeyAndOrderFront(nil)
            #endif
            return
        }
        #if os(macOS)
        if let root = models.store.vaultRoot {
            NSWorkspace.shared.activateFileViewerSelecting([root.appendingPathComponent(target)])
        }
        #endif
    }
}
