import Observation
import SwiftUI

// New in Basa: Version History, a sheet over the window like Notion's. The left column lists the versions of one page whose
// bytes the vault can still read, newest first with the current file on top: when it was written, who wrote it ("You" for
// this app, the agent's name for another writer, "Snapshot" for a history snapshot) and what kind of write it was.
// The right column shows what the selected version changed against the version before it, or against the current file
// (the picker above it), and the "Restore this version" button, which asks first. A restore is this app's own coordinated
// write; the open editor learns of it through `VaultStore.changes()` like any other change, so the sheet only closes.
//
// Accessibility identifiers: `history.sheet`, `history.version.<revision>` (label: when and who; the selected row has the
// selected trait), `history.compare`, `history.restore`, `history.close`, `history.empty`, `history.error`,
// `history.restoreError`, and `diff.*` inside the diff.

/// The page whose Version History is shown; the sheet is presented while `PageActions.historyRequest` holds one.
struct HistoryRequest: Identifiable, Equatable {
    var pageID: PageID
    var title: String
    var id: PageID { pageID }
}

extension PageActions {
    func requestHistory(_ id: PageID) {
        historyRequest = HistoryRequest(pageID: id, title: title(of: id))
    }
}

/// The words the version list and the Inbox use for a write.
enum VersionLabels {
    /// "You" for this app's writes, "Snapshot" for a history snapshot, otherwise the writer's own name.
    static func writer(_ writer: String, snapshot: Bool = false) -> String {
        if snapshot { return String(localized: "Snapshot") }
        return writer == "app" ? String(localized: "You") : writer
    }

    /// The journal's kind of write in words.
    static func kind(_ kind: String) -> String {
        switch kind {
        case "applied": String(localized: "Edited")
        case "merged": String(localized: "Merged")
        case "created": String(localized: "Created")
        case "deleted": String(localized: "Deleted")
        case "conflict_copy": String(localized: "Conflict copy")
        case "snapshot": String(localized: "Snapshot")
        default: kind
        }
    }

    /// "2 hours ago", "yesterday", "now".
    static func relative(_ date: Date, now: Date = Date()) -> String {
        let formatter = RelativeDateTimeFormatter()
        formatter.unitsStyle = .full
        formatter.dateTimeStyle = .named
        formatter.locale = AppLocale.current
        return formatter.localizedString(for: date, relativeTo: now)
    }

    /// The date and the time to the minute, for the tooltip.
    static func absolute(_ date: Date) -> String {
        let formatter = DateFormatter()
        formatter.locale = AppLocale.current
        formatter.dateStyle = .medium
        formatter.timeStyle = .short
        return formatter.string(from: date)
    }
}

extension PageVersion {
    /// "You", the agent's name or "Snapshot".
    var writerLabel: String { VersionLabels.writer(writer, snapshot: source == .snapshot) }
    /// "Current version", "Edited", "Snapshot"…
    var kindLabel: String { source == .current ? String(localized: "Current version") : VersionLabels.kind(source == .snapshot ? "snapshot" : kind) }
}

// MARK: - Model

@MainActor @Observable
final class VersionHistoryModel {
    /// What the diff on the right compares the selected version with.
    enum Comparison: Hashable, Sendable {
        /// The version before it in the list: what the selected version changed.
        case previous
        /// The current file: what has changed since the selected version.
        case current
    }

    enum DiffState: Equatable {
        case loading
        case loaded(PageDiff)
        /// There is nothing to compare, and why.
        case unavailable(String)
        case failed(String)
    }

    @ObservationIgnored private let store: any VaultStore
    let pageID: PageID

    /// Newest first, the current file first, one entry per revision.
    private(set) var versions: [PageVersion] = []
    private(set) var isLoaded = false
    /// Why the list could not be read.
    private(set) var errorMessage: String?
    private(set) var selectedRevision: Revision?
    private(set) var comparison: Comparison = .previous
    private(set) var diffState: DiffState = .loading
    /// Asks "Restore this version?"; the sheet shows an alert while it is set.
    var confirmingRestore = false
    /// The core's reason for a refused restore, shown beside the button.
    private(set) var restoreError: String?
    private(set) var isRestoring = false
    /// Set once the restore was accepted; the sheet closes.
    private(set) var didRestore = false

    @ObservationIgnored private var loadGeneration = 0
    @ObservationIgnored private var diffGeneration = 0

    init(store: any VaultStore, pageID: PageID) {
        self.store = store
        self.pageID = pageID
    }

    /// True when there is a version besides the current file.
    var hasHistory: Bool { versions.count > 1 }

    var selectedVersion: PageVersion? { versions.first { $0.revision == selectedRevision } }

    /// The current file cannot be restored over itself.
    var canRestore: Bool {
        guard let selected = selectedVersion else { return false }
        return selected.source != .current && !isRestoring
    }

    func reload() async {
        loadGeneration += 1
        let generation = loadGeneration
        do {
            let read = try await store.versions(of: pageID)
            guard generation == loadGeneration else { return }
            var seen = Set<Revision>()
            // the current file comes first, so it keeps a revision that a journal entry or a snapshot repeats
            versions = read.filter { seen.insert($0.revision).inserted }
            errorMessage = nil
            isLoaded = true
            if selectedVersion == nil { selectedRevision = versions.first?.revision }
            await loadDiff()
        } catch {
            guard generation == loadGeneration else { return }
            errorMessage = PageActions.message(for: error)
            isLoaded = true
        }
    }

    func select(_ revision: Revision) async {
        guard versions.contains(where: { $0.revision == revision }) else { return }
        selectedRevision = revision
        restoreError = nil
        await loadDiff()
    }

    func setComparison(_ comparison: Comparison) async {
        self.comparison = comparison
        await loadDiff()
    }

    /// Asks before restoring; there is nothing to ask about for the current file.
    func requestRestore() {
        guard canRestore else { return }
        restoreError = nil
        confirmingRestore = true
    }

    /// Writes the selected version as the page's file. A refusal (a conflict, a read-only page, bytes that are gone) stays
    /// beside the button.
    func restore() async {
        confirmingRestore = false
        guard let selected = selectedVersion, canRestore else { return }
        isRestoring = true
        defer { isRestoring = false }
        do {
            _ = try await store.restore(pageID, to: selected.revision)
            restoreError = nil
            didRestore = true
            await reload()
        } catch {
            restoreError = PageActions.message(for: error)
        }
    }

    private func loadDiff() async {
        diffGeneration += 1
        let generation = diffGeneration
        guard let index = versions.firstIndex(where: { $0.revision == selectedRevision }) else {
            diffState = .unavailable("")
            return
        }
        let selected = versions[index]
        let from: Revision
        let to: Revision?
        switch comparison {
        case .previous:
            guard index + 1 < versions.count else {
                diffState = .unavailable(String(localized: "This is the earliest version that is still available."))
                return
            }
            from = versions[index + 1].revision
            to = selected.source == .current ? nil : selected.revision
        case .current:
            guard selected.source != .current else {
                diffState = .unavailable(String(localized: "This is the current version."))
                return
            }
            from = selected.revision
            to = nil
        }
        diffState = .loading
        do {
            let diff = try await store.diff(of: pageID, from: from, to: to)
            guard generation == diffGeneration else { return }
            diffState = .loaded(diff)
        } catch {
            guard generation == diffGeneration else { return }
            diffState = .failed(PageActions.message(for: error))
        }
    }
}

// MARK: - View

struct VersionHistorySheet: View {
    var store: any VaultStore
    var request: HistoryRequest

    @State private var model: VersionHistoryModel
    @Environment(\.dismiss) private var dismiss

    init(store: any VaultStore, request: HistoryRequest) {
        self.store = store
        self.request = request
        _model = State(initialValue: VersionHistoryModel(store: store, pageID: request.pageID))
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Version History")
                    .font(.headline)
                Text(request.title.isEmpty ? String(localized: "Untitled") : request.title)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer()
                Button { dismiss() } label: { Text("Done").touchTarget() }
                    .keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier("history.close")
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            Divider()
            content
        }
        #if os(macOS)
        .frame(width: 900, height: 600)
        #endif
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("history.sheet")
        .task {
            await model.reload()
            // an agent may write the page while the sheet is open
            for await change in store.changes() where change.changed.contains(request.pageID) {
                await model.reload()
            }
        }
        .onChange(of: model.didRestore) { _, restored in if restored { dismiss() } }
        .alert("Restore this version?", isPresented: $model.confirmingRestore) {
            Button("Restore") { Task { await model.restore() } }
            Button("Cancel", role: .cancel) {}
        } message: {
            if let selected = model.selectedVersion {
                Text("The page will be replaced with the version from \(VersionLabels.absolute(selected.date)). The text it has now stays in the history.")
            }
        }
    }

    @ViewBuilder private var content: some View {
        if let message = model.errorMessage {
            CollectionEmptyState(systemImage: "exclamationmark.triangle", message: message)
                .accessibilityIdentifier("history.error")
        } else if !model.isLoaded {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if !model.hasHistory {
            CollectionEmptyState(
                systemImage: "clock.arrow.circlepath",
                message: String(localized: "There are no earlier versions of this page yet. They appear here as the page is saved again.")
            )
            .frame(maxHeight: .infinity)
            .padding(.horizontal, PlatformMetrics.isTouch ? 20 : 60)
            .accessibilityIdentifier("history.empty")
        } else {
            #if os(macOS)
            HStack(spacing: 0) {
                versionList
                    .frame(width: 280)
                Divider()
                detail
            }
            #else
            // the list and the diff do not fit side by side on a phone: the list takes the top, the diff the rest
            VStack(spacing: 0) {
                versionList
                    .frame(maxHeight: 220)
                Divider()
                detail
            }
            #endif
        }
    }

    private var versionList: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 2) {
                ForEach(model.versions) { version in
                    VersionRow(version: version, isSelected: version.revision == model.selectedRevision) {
                        Task { await model.select(version.revision) }
                    }
                }
            }
            .padding(8)
        }
    }

    private var comparePicker: some View {
        Picker("Compare with", selection: Binding(
            get: { model.comparison },
            set: { new in Task { await model.setComparison(new) } }
        )) {
            Text("Changes in this version").tag(VersionHistoryModel.Comparison.previous)
            Text("Against current").tag(VersionHistoryModel.Comparison.current)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .accessibilityIdentifier("history.compare")
    }

    private var restoreButton: some View {
        Button { model.requestRestore() } label: { Text("Restore this version").touchTarget() }
            .disabled(!model.canRestore)
            .accessibilityIdentifier("history.restore")
    }

    private var detail: some View {
        VStack(alignment: .leading, spacing: 0) {
            #if os(macOS)
            HStack(spacing: 12) {
                comparePicker
                    .fixedSize()
                Spacer(minLength: 8)
                restoreButton
            }
            .padding(12)
            #else
            VStack(alignment: .leading, spacing: 8) {
                comparePicker
                    .controlSize(.large)
                restoreButton
            }
            .padding(12)
            #endif
            if let error = model.restoreError {
                Text(error)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(.horizontal, 12)
                    .padding(.bottom, 8)
                    .accessibilityIdentifier("history.restoreError")
            }
            Divider()
            ScrollView {
                diffBody
                    .padding(16)
            }
        }
    }

    @ViewBuilder private var diffBody: some View {
        switch model.diffState {
        case .loading:
            ProgressView().frame(maxWidth: .infinity)
        case .loaded(let diff):
            DiffView(diff: diff)
        case .unavailable(let reason):
            Text(reason).foregroundStyle(.secondary)
        case .failed(let message):
            Text(message).foregroundStyle(.red)
        }
    }
}

private struct VersionRow: View {
    var version: PageVersion
    var isSelected: Bool
    var onSelect: () -> Void

    var body: some View {
        let relative = version.source == .current ? String(localized: "Now") : VersionLabels.relative(version.date)
        Button(action: onSelect) {
            VStack(alignment: .leading, spacing: 2) {
                Text(relative)
                    .fontWeight(.medium)
                Text(version.source == .snapshot ? String(localized: "Snapshot") : "\(version.writerLabel) · \(version.kindLabel)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .touchTarget()
            .contentShape(Rectangle())
        }
        .hoverRowButton(isSelected: isSelected)
        .help(VersionLabels.absolute(version.date))
        .accessibilityLabel("\(relative), \(version.writerLabel)")
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityIdentifier("history.version.\(version.revision)")
    }
}
