import Observation
import SwiftUI

// New in Basa: the Inbox route. It lists what agents (every writer but this app) changed in the last seven days, read from
// the journal of coordinated writes, grouped by day, the newest first. A change is a row: its page, its writer, the
// time, chips for the writer, the kind of write, the lines added and removed and the page's path, and the change itself as
// a diff (`DiffView`) from the revision before to the revision it produced, the first lines of it until it is unfolded. The
// user can keep a change (mark it read) or revert it (a three-way merge that undoes it on the file as it is now; a
// conflict is refused and the reason shown beside the change); either can be undone at once. The header marks every change
// read or clears the Inbox. The sidebar's Inbox row shows the number of unread changes; `AppState` reloads the model on
// every change batch, so an agent's write appears at once. The chips show only what the journal and the diff record: nothing
// records an agent's reasoning or tool calls.
//
// Read state is kept per vault in UserDefaults: the keys (`pageId@newRevision`) of the changes marked read one by one and
// a high-water mark. A change is unread when it is newer than the mark and not among the keys. Marking all read moves the
// mark to the newest change listed, which makes the keys redundant.
//
// Clear Inbox removes from the list every change that was reviewed (read, kept or reverted) and, when the
// user says so, the unreviewed ones too. It asks when there are unreviewed changes, offers Undo for six seconds, and
// records the ids it removed in the vault's local state folder (`InboxClearedState`). It never reverts or changes a page.
//
// Accessibility identifiers: `inbox.view`, `inbox.header`, `inbox.count`, `inbox.empty`, `inbox.readAll`, `inbox.clear`,
// `inbox.clear.reviewed`, `inbox.clear.all`, `inbox.day.<yyyy-MM-dd>`, `inbox.page.<pageID>`,
// `inbox.change.<pageID>.<rev>` (the row, with its unread state in the label), `inbox.toggle.<pageID>.<rev>` (full diff),
// `inbox.read.<pageID>.<rev>` (Keep), `inbox.revert.<pageID>.<rev>`, `inbox.undo.<pageID>.<rev>`, `inbox.error.<pageID>.<rev>`,
// `inbox.toast`, `inbox.toast.undo`, `inbox.clearError`.

/// What the Inbox has read, in one vault. A store without a root path (the fake store) keeps nothing.
struct InboxReadState {
    let key: String?
    let defaults: UserDefaults

    init(root: URL?, defaults: UserDefaults = .standard) {
        key = root.map { "basa.inbox." + VaultIdentity.key(of: $0) }
        self.defaults = defaults
    }

    func load() -> (mark: UInt64, read: Set<String>) {
        guard let key, let stored = defaults.dictionary(forKey: key) else { return (0, []) }
        let mark = (stored["mark"] as? Int).map { UInt64(max($0, 0)) } ?? 0
        return (mark, Set(stored["read"] as? [String] ?? []))
    }

    func save(mark: UInt64, read: Set<String>) {
        guard let key else { return }
        let stored: [String: Any] = ["mark": Int(clamping: mark), "read": read.sorted()]
        defaults.set(stored, forKey: key)
    }
}

/// The changes of one calendar day, newest first.
struct InboxDay: Identifiable, Hashable, Sendable {
    /// The start of the day.
    var start: Date
    var changes: [AgentChange]

    /// `YYYY-MM-DD`.
    var id: String { LocalDateKey.string(for: start) }

    /// "Today", "Yesterday", or the weekday and date.
    func title(now: Date = Date(), calendar: Calendar = .current) -> String {
        if calendar.isDate(start, inSameDayAs: now) { return "Today" }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(start, inSameDayAs: yesterday) {
            return "Yesterday"
        }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US")
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.setLocalizedDateFormatFromTemplate("EEEEMMMd")
        return formatter.string(from: start)
    }
}

/// What a Clear Inbox removed, for the toast that offers Undo.
struct InboxClearToast: Identifiable, Equatable {
    let id = UUID()
    /// The changes the clear removed (`AgentChange.id`).
    var changeIDs: [String]
    var count: Int { changeIDs.count }
}

@MainActor @Observable
final class InboxModel {
    /// How far back the Inbox lists changes.
    static let window: TimeInterval = 7 * 24 * 60 * 60
    /// How long the toast of a clear offers Undo.
    static let toastDuration: Duration = .seconds(6)

    @ObservationIgnored private let store: any VaultStore
    @ObservationIgnored private let readState: InboxReadState
    @ObservationIgnored private let clearedState: InboxClearedState
    @ObservationIgnored private let now: () -> Date
    @ObservationIgnored private var loadGeneration = 0
    @ObservationIgnored private var toastTimer: Task<Void, Never>?

    /// Everything the journal lists for the window, newest first, cleared or not.
    private(set) var fetched: [AgentChange] = []
    private(set) var isLoaded = false
    /// Changes at or before this time (ms since 1970) count as read.
    private(set) var readMark: UInt64
    /// The ids of the changes marked read one by one.
    private(set) var readKeys: Set<String>
    /// The changes whose full diff is unfolded, by `AgentChange.id`.
    private(set) var expanded: Set<String> = []
    private(set) var diffStates: [String: VersionHistoryModel.DiffState] = [:]
    /// The core's reason for each refused revert.
    private(set) var revertErrors: [String: String] = [:]
    /// The changes this session reverted.
    private(set) var reverted: Set<String> = []
    /// The changes this session kept with the Keep button.
    private(set) var kept: Set<String> = []
    /// What a revert needs to be undone, as the core reported it: the revision of the file the revert was built on and the one
    /// it wrote. Never a revision this model read itself: an edit may land between that read and the revert.
    private var revertUndos: [String: (against: Revision, written: Revision)] = [:]
    /// The change a revert is being confirmed for; the view shows an alert while it is set.
    var pendingRevert: AgentChange?

    /// The changes Clear Inbox removed from the list, by `AgentChange.id`.
    private(set) var cleared: [String: InboxClearedState.Entry] = [:]
    /// Set after a clear until its Undo runs out.
    private(set) var clearToast: InboxClearToast?
    /// Whether the dialog that asks about the unreviewed changes is shown.
    var confirmingClear = false
    /// Why the cleared ids could not be read or written; the Inbox shows it instead of failing silently.
    private(set) var clearError: String?

    init(store: any VaultStore, readState: InboxReadState? = nil, clearedState: InboxClearedState? = nil,
         now: @escaping () -> Date = { Date() }) {
        let readState = readState ?? InboxReadState(root: store.vaultRoot)
        let clearedState = clearedState ?? InboxClearedState(directory: store.stateDirectory)
        self.store = store
        self.readState = readState
        self.clearedState = clearedState
        self.now = now
        let stored = readState.load()
        readMark = stored.mark
        readKeys = stored.read
        do {
            let floor = UInt64(max(now().addingTimeInterval(-Self.window).timeIntervalSince1970, 0) * 1000)
            // an entry whose change is older than the window is not listed any more, so it has nothing to hide
            cleared = Dictionary(try clearedState.load().filter { $0.changeMs >= floor }.map { ($0.id, $0) }) { first, _ in first }
        } catch {
            self.clearError = "The list of cleared changes (\(InboxClearedState.fileName)) could not be read: "
                + error.localizedDescription
        }
    }

    // MARK: Reading

    func reload() async {
        loadGeneration += 1
        let generation = loadGeneration
        let since = now().addingTimeInterval(-Self.window)
        let read = await store.agentChanges(since: since)
        guard generation == loadGeneration else { return }
        var seen = Set<String>()
        fetched = read
            .filter { seen.insert($0.id).inserted }
            .sorted { ($0.timeMs, $0.id) > ($1.timeMs, $1.id) }
        isLoaded = true
        let listed = Set(fetched.map(\.id))
        expanded.formIntersection(listed)
    }

    /// The changes the Inbox lists: the journal's, newest first, without the ones a clear removed.
    var changes: [AgentChange] { fetched.filter { cleared[$0.id] == nil } }

    /// The changes by day, the newest day first, each day's changes newest first.
    var days: [InboxDay] {
        Self.byDay(changes, calendar: .current)
    }

    static func byDay(_ changes: [AgentChange], calendar: Calendar = .current) -> [InboxDay] {
        let newestFirst = changes.sorted { ($0.timeMs, $0.id) > ($1.timeMs, $1.id) }
        var days: [InboxDay] = []
        for change in newestFirst {
            let start = calendar.startOfDay(for: change.date)
            if let last = days.indices.last, days[last].start == start {
                days[last].changes.append(change)
            } else {
                days.append(InboxDay(start: start, changes: [change]))
            }
        }
        return days
    }

    // MARK: Read state

    func isRead(_ change: AgentChange) -> Bool {
        change.timeMs <= readMark || readKeys.contains(change.id)
    }

    var unreadCount: Int { changes.filter { !isRead($0) }.count }

    func markRead(_ change: AgentChange) {
        guard !isRead(change) else { return }
        readKeys.insert(change.id)
        saveReadState()
    }

    /// Keep: marks the change read, and remembers that this session kept it so that Undo is offered.
    func keep(_ change: AgentChange) {
        guard !isRead(change) else { return }
        kept.insert(change.id)
        markRead(change)
    }

    /// Undo after Keep: the change is unread again.
    func undoKeep(_ change: AgentChange) {
        guard kept.remove(change.id) != nil else { return }
        if readKeys.remove(change.id) != nil { saveReadState() }
    }

    func markAllRead() {
        guard let newest = changes.map(\.timeMs).max() else { return }
        readMark = max(readMark, newest)
        // every change listed is now at or before the mark, so the keys say nothing more
        readKeys.removeAll()
        saveReadState()
    }

    private func saveReadState() {
        readState.save(mark: readMark, read: readKeys)
    }

    // MARK: Diffs

    /// Unfolds or folds a change's full diff; unfolding reads it once if the row has not.
    func toggleExpanded(_ change: AgentChange) async {
        if expanded.remove(change.id) != nil { return }
        expanded.insert(change.id)
        await loadDiff(change)
    }

    /// Reads a change's diff once. A failed read is tried again the next time.
    func loadDiff(_ change: AgentChange) async {
        switch diffStates[change.id] {
        case .loaded, .loading: return
        default: break
        }
        // a change that created the page has no old revision: the core reads it as the empty file, so the whole page is added
        guard let new = change.newRevision else {
            diffStates[change.id] = .unavailable("This change deleted the page.")
            return
        }
        let old = change.oldRevision
        diffStates[change.id] = .loading
        do {
            diffStates[change.id] = .loaded(try await store.diff(of: change.pageID, from: old, to: new))
        } catch {
            diffStates[change.id] = .failed(PageActions.message(for: error))
        }
    }

    // MARK: Revert

    /// A deleted page has no revision to undo; a change already reverted needs no second revert.
    func canRevert(_ change: AgentChange) -> Bool {
        change.newRevision != nil && !reverted.contains(change.id)
    }

    func canUndoRevert(_ change: AgentChange) -> Bool {
        revertUndos[change.id] != nil
    }

    /// Asks before reverting.
    func requestRevert(_ change: AgentChange) {
        guard canRevert(change) else { return }
        revertErrors[change.id] = nil
        pendingRevert = change
    }

    func cancelRevert() {
        pendingRevert = nil
    }

    /// Undoes the change on the page's current file. A refusal (the merge conflicts, the page is read-only, the revision's
    /// bytes are gone) is kept beside the change.
    func revert(_ change: AgentChange) async {
        pendingRevert = nil
        guard canRevert(change), let new = change.newRevision else { return }
        do {
            let result = try await store.revert(change.pageID, old: change.oldRevision, new: new)
            revertErrors[change.id] = nil
            reverted.insert(change.id)
            revertUndos[change.id] = (result.against, result.written)
            markRead(change)
        } catch {
            revertErrors[change.id] = PageActions.message(for: error)
        }
    }

    /// Undo after Revert: the agent's change is put back on the page's current file (the revert undone by a merge) and
    /// the change is unread again.
    func undoRevert(_ change: AgentChange) async {
        guard let undo = revertUndos[change.id] else { return }
        do {
            _ = try await store.revert(change.pageID, old: undo.against, new: undo.written)
            revertErrors[change.id] = nil
            revertUndos[change.id] = nil
            reverted.remove(change.id)
            if readKeys.remove(change.id) != nil { saveReadState() }
        } catch {
            revertErrors[change.id] = PageActions.message(for: error)
        }
    }

    // MARK: Clear Inbox

    /// The listed changes that were reviewed: read, kept or reverted.
    var reviewedChanges: [AgentChange] { changes.filter { isRead($0) || reverted.contains($0.id) } }
    var unreviewedChanges: [AgentChange] { changes.filter { !isRead($0) && !reverted.contains($0.id) } }

    /// Clear Inbox: clears at once when every listed change was reviewed, and asks whether the unreviewed ones go too
    /// when there are any.
    func requestClear() {
        if !unreviewedChanges.isEmpty {
            confirmingClear = true
        } else if !reviewedChanges.isEmpty {
            clear(includingUnreviewed: false)
        }
    }

    /// Removes the reviewed changes from the list, and the unreviewed ones too when `includingUnreviewed`. The ids are
    /// written to the state folder first: when the write fails nothing leaves the list and the reason is shown. A page is
    /// never touched.
    func clear(includingUnreviewed: Bool) {
        confirmingClear = false
        let targets = includingUnreviewed ? changes : reviewedChanges
        guard !targets.isEmpty else { return }
        let clearedMs = UInt64(max(now().timeIntervalSince1970, 0) * 1000)
        var next = cleared
        for change in targets { next[change.id] = .init(id: change.id, changeMs: change.timeMs, clearedMs: clearedMs) }
        guard writeCleared(next) else { return }
        cleared = next
        showClearToast(InboxClearToast(changeIDs: targets.map(\.id)))
    }

    /// The toast's Undo: the cleared changes are listed again.
    func undoClear() {
        guard let toast = clearToast else { return }
        dismissClearToast()
        var next = cleared
        for id in toast.changeIDs { next[id] = nil }
        guard writeCleared(next) else { return }
        cleared = next
    }

    func dismissClearToast() {
        toastTimer?.cancel()
        clearToast = nil
    }

    private func showClearToast(_ toast: InboxClearToast) {
        clearToast = toast
        toastTimer?.cancel()
        toastTimer = Task { [weak self] in
            try? await Task.sleep(for: Self.toastDuration)
            guard !Task.isCancelled else { return }
            if self?.clearToast?.id == toast.id { self?.clearToast = nil }
        }
    }

    /// Writes the entries, the ones whose change is older than the window dropped; false after saying why it failed.
    private func writeCleared(_ entries: [String: InboxClearedState.Entry]) -> Bool {
        let floor = UInt64(max(now().addingTimeInterval(-Self.window).timeIntervalSince1970, 0) * 1000)
        let listed = entries.values.filter { $0.changeMs >= floor }.sorted { ($0.clearedMs, $0.id) < ($1.clearedMs, $1.id) }
        do {
            try clearedState.save(listed)
            clearError = nil
            return true
        } catch {
            clearError = "The cleared changes could not be saved, so they stay in the Inbox: " + error.localizedDescription
            return false
        }
    }
}

extension AgentChange {
    /// "claude · Edited".
    var summary: String { VersionLabels.writer(writer) + " · " + VersionLabels.kind(kind) }
}

extension PageDiff {
    /// The diff cut after `maxLines` lines (a changed frontmatter key counts as one line) and how many lines were left out.
    func limited(to maxLines: Int) -> (diff: PageDiff, omitted: Int) {
        var room = maxLines
        var cutFrontmatter: [FrontmatterChange] = []
        var omitted = 0
        for change in frontmatter {
            if room > 0 { cutFrontmatter.append(change); room -= 1 } else { omitted += 1 }
        }
        var cutHunks: [DiffHunk] = []
        for hunk in hunks {
            if room >= hunk.lines.count {
                cutHunks.append(hunk)
                room -= hunk.lines.count
            } else if room > 0 {
                var part = hunk
                part.lines = Array(hunk.lines.prefix(room))
                cutHunks.append(part)
                omitted += hunk.lines.count - room
                room = 0
            } else {
                omitted += hunk.lines.count
            }
        }
        return (PageDiff(frontmatter: cutFrontmatter, hunks: cutHunks, identical: identical), omitted)
    }
}
/// One chip on a change's card. Every chip comes from a field the journal records or from the diff of the change.
struct InboxChip: Hashable, Sendable {
    enum Role: Hashable, Sendable { case writer, kind, lines, path }

    var role: Role
    var text: String
    /// Only a `lines` chip counts lines.
    var added = 0
    var removed = 0

    /// The writer, the kind of write ("edited", "merged", "created"), the lines added and removed when `diff` is loaded
    /// and changes any, and the page's path, in that order.
    static func chips(for change: AgentChange, diff: PageDiff?) -> [InboxChip] {
        var chips = [
            InboxChip(role: .writer, text: VersionLabels.writer(change.writer)),
            InboxChip(role: .kind, text: kindWord(change.kind)),
        ]
        if let diff {
            let counts = lineCounts(diff)
            if counts.added > 0 || counts.removed > 0 {
                chips.append(InboxChip(role: .lines, text: "+\(counts.added) −\(counts.removed)",
                                       added: counts.added, removed: counts.removed))
            }
        }
        chips.append(InboxChip(role: .path, text: change.path))
        return chips
    }

    static func kindWord(_ kind: String) -> String {
        kind == "applied" ? "edited" : VersionLabels.kind(kind).lowercased()
    }

    /// The lines of the body the diff adds and removes; frontmatter keys are not lines.
    static func lineCounts(_ diff: PageDiff) -> (added: Int, removed: Int) {
        var added = 0
        var removed = 0
        for line in diff.hunks.lazy.flatMap(\.lines) {
            switch line.kind {
            case .added: added += 1
            case .removed: removed += 1
            case .context: break
            }
        }
        return (added, removed)
    }
}

// MARK: - View

struct InboxView: View {
    var state: AppState
    var models: ShellModels

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let model = models.inbox
        let days = model.days
        ScreenPage(
            title: "Inbox", systemImage: Route.inbox.systemImage, count: model.unreadCount > 0 ? model.unreadCount : nil,
            identifier: "inbox", isLoaded: model.isLoaded
        ) {
            ScreenIconButton(title: "Mark all as read", systemImage: "checkmark.circle", identifier: "inbox.readAll") {
                model.markAllRead()
            }
            .disabled(model.unreadCount == 0)
            ScreenIconButton(title: "Clear Inbox…", systemImage: "xmark.bin", identifier: "inbox.clear") {
                model.requestClear()
            }
            .disabled(model.changes.isEmpty)
        } content: {
            if let message = model.clearError {
                Label(message, systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .accessibilityIdentifier("inbox.clearError")
            }
            if days.isEmpty {
                CollectionEmptyState(
                    systemImage: "tray",
                    message: model.fetched.isEmpty
                        ? "No agent has changed a page in the last 7 days." : "The Inbox is clear. Cleared changes stay in each page's version history."
                )
                .accessibilityIdentifier("inbox.empty")
            } else {
                // lazy by day: a week of agent changes can be hundreds of rows, and a row (with its diff) is built when it
                // comes on screen
                LazyVStack(alignment: .leading, spacing: 22) {
                    ForEach(days) { day in
                        InboxDayView(state: state, models: models, day: day)
                    }
                }
            }
        }
        .overlay(alignment: .bottom) {
            if let toast = model.clearToast {
                InboxClearToastView(toast: toast, onUndo: model.undoClear, onDismiss: model.dismissClearToast)
                    .padding(.bottom, 24)
                    .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                    .id(toast.id)
            }
        }
        .animation(reduceMotion ? nil : .snappy(duration: 0.25), value: model.clearToast)
        .task { await model.reload() }
        .alert(
            "Revert this change?",
            isPresented: Binding(get: { model.pendingRevert != nil }, set: { if !$0 { model.cancelRevert() } }),
            presenting: model.pendingRevert
        ) { change in
            Button("Revert", role: .destructive) { Task { await model.revert(change) } }
            Button("Cancel", role: .cancel) {}
        } message: { change in
            Text("The page goes back to how it was before this change by \(VersionLabels.writer(change.writer)). Edits made to the page since then stay unless they overlap it; if they do, nothing is changed.")
        }
        .confirmationDialog(
            "Clear the Inbox?", isPresented: Binding(get: { model.confirmingClear }, set: { model.confirmingClear = $0 })
        ) {
            let reviewed = model.reviewedChanges.count
            let unreviewed = model.unreviewedChanges.count
            if reviewed > 0 {
                Button("Clear \(reviewed) reviewed") { model.clear(includingUnreviewed: false) }
                    .accessibilityIdentifier("inbox.clear.reviewed")
            }
            Button(reviewed > 0 ? "Clear all \(reviewed + unreviewed)" : "Clear \(unreviewed) unreviewed", role: .destructive) {
                model.clear(includingUnreviewed: true)
            }
            .accessibilityIdentifier("inbox.clear.all")
            Button("Cancel", role: .cancel) {}
        } message: {
            let unreviewed = model.unreviewedChanges.count
            Text("\(unreviewed) \(unreviewed == 1 ? "change has" : "changes have") not been reviewed. Clearing only empties this list: no page is changed, and every change stays in the page's version history.")
        }
    }
}

/// The undo toast of a clear, in the look of the Trash toast.
private struct InboxClearToastView: View {
    var toast: InboxClearToast
    var onUndo: () -> Void
    var onDismiss: () -> Void

    var body: some View {
        let text = "Cleared \(toast.count) \(toast.count == 1 ? "change" : "changes") from the Inbox"
        HStack(spacing: 14) {
            Image(systemName: "xmark.bin")
                .foregroundStyle(.secondary)
            Text(text)
                .lineLimit(1)
            Button("Undo", action: onUndo)
                .ringButton(cornerRadius: 4)
                .fontWeight(.semibold)
                .foregroundStyle(.tint)
                .accessibilityIdentifier("inbox.toast.undo")
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(.secondary)
            }
            .ringButton(cornerRadius: 4)
            .accessibilityLabel("Dismiss")
        }
        .font(.system(size: 13))
        .padding(.horizontal, 16)
        .frame(height: 38)
        .frame(maxWidth: 520)
        .background(.regularMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(.separator))
        .shadow(color: .black.opacity(0.18), radius: 10, y: 3)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(text)
        .accessibilityIdentifier("inbox.toast")
    }
}

private struct InboxDayView: View {
    var state: AppState
    var models: ShellModels
    var day: InboxDay

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text(day.title()).font(.system(size: 13, weight: .semibold)).foregroundStyle(.secondary)
                Text("\(day.changes.count)").font(.caption.monospacedDigit()).foregroundStyle(.tertiary)
            }
            .padding(.horizontal, 2)
            .accessibilityAddTraits(.isHeader)
            ForEach(day.changes) { change in
                InboxChangeRow(state: state, models: models, change: change)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("inbox.day.\(day.id)")
    }
}

private struct InboxChangeRow: View {
    var state: AppState
    var models: ShellModels
    var change: AgentChange

    /// Lines of the diff a row shows before it is unfolded.
    static let collapsedLines = 8

    @Environment(\.vaultAccent) private var accent

    var body: some View {
        let model = models.inbox
        let node = models.sidebar.tree.node(change.pageID)
        let title = node.map { models.sidebar.displayTitle(of: $0) } ?? change.title
        let unread = !model.isRead(change)
        let suffix = "\(change.pageID).\(change.revisionKey)"
        let diffState = model.diffStates[change.id]
        let loadedDiff: PageDiff? = if case .loaded(let diff)? = diffState { diff } else { nil }
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Circle()
                    .fill(unread ? accent : Color.clear)
                    .frame(width: 7, height: 7)
                    .accessibilityHidden(true)
                pageButton(node: node, title: title)
                Spacer(minLength: 8)
                Text(change.date.formatted(date: .omitted, time: .shortened))
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .help("\(VersionLabels.absolute(change.date)) · \(VersionLabels.relative(change.date))")
            }
            HStack(spacing: 8) {
                chipRow(InboxChip.chips(for: change, diff: loadedDiff))
                actions(unread: unread, suffix: suffix)
            }
            .padding(.leading, 15)
            if let error = model.revertErrors[change.id] {
                Text(error)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(.leading, 15)
                    .accessibilityIdentifier("inbox.error.\(suffix)")
            }
            diffBody(diffState, suffix: suffix)
                .padding(.leading, 15)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface(tint: unread ? accent : nil)
        .contextMenu {
            if node != nil { Button("Open Page") { state.tabs.open(change.pageID) } }
            Button("Clear Inbox…") { model.requestClear() }
        }
        .task { await model.loadDiff(change) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(change.summary), \(title), \(VersionLabels.relative(change.date)), \(unread ? "unread" : "read")")
        .accessibilityIdentifier("inbox.change.\(suffix)")
    }

    @ViewBuilder private func pageButton(node: PageNode?, title: String) -> some View {
        let shown = title.isEmpty ? "Untitled" : title
        if node != nil {
            // ⌘-click opens the page in a new tab, as every list of pages does
            Button { state.tabs.open(change.pageID) } label: {
                HStack(spacing: 6) {
                    PageRefIcon(icon: node?.icon)
                    Text(shown).fontWeight(.semibold).lineLimit(1)
                }
                .touchTarget()
            }
            .ringButton(cornerRadius: 4)
            .accessibilityIdentifier("inbox.page.\(change.pageID)")
        } else {
            HStack(spacing: 6) {
                PageRefIcon(icon: nil)
                Text(shown).fontWeight(.semibold).foregroundStyle(.secondary).lineLimit(1)
            }
        }
    }

    private func chipRow(_ chips: [InboxChip]) -> some View {
        HStack(spacing: 6) {
            ForEach(chips, id: \.role) { chip in
                switch chip.role {
                case .writer:
                    Label(chip.text, systemImage: "sparkles").cardChip().fixedSize()
                case .kind:
                    Text(chip.text).cardChip(tone: Self.kindTone(chip.text)).fixedSize()
                case .lines:
                    HStack(spacing: 4) {
                        Text("+\(chip.added)").foregroundStyle(.green)
                        Text("−\(chip.removed)").foregroundStyle(.red)
                    }
                    .cardChip()
                    .fixedSize()
                case .path:
                    Text(chip.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .cardChip(mono: true)
                }
            }
            Spacer(minLength: 0)
        }
    }

    /// A created page is green and a merge uses the accent; an edit stays neutral.
    private static func kindTone(_ word: String) -> Color? {
        switch word {
        case "created": .green
        case "merged": .accentColor
        default: nil
        }
    }

    /// Keep and Revert while the change is unreviewed; after either, what was done and Undo.
    @ViewBuilder private func actions(unread: Bool, suffix: String) -> some View {
        let model = models.inbox
        HStack(spacing: 8) {
            if model.reverted.contains(change.id) {
                Text("Reverted").font(.callout).foregroundStyle(.secondary)
                if model.canUndoRevert(change) {
                    undoButton(suffix: suffix) { Task { await model.undoRevert(change) } }
                }
            } else if model.kept.contains(change.id) {
                Text("Kept").font(.callout).foregroundStyle(.secondary)
                undoButton(suffix: suffix) { model.undoKeep(change) }
            } else {
                if unread {
                    Button { model.keep(change) } label: { Text("Keep").touchTarget() }
                        .buttonStyle(CardButtonStyle(role: .prominent))
                        .help("Mark this change as read")
                        .accessibilityLabel("Keep, mark as read")
                        .accessibilityIdentifier("inbox.read.\(suffix)")
                }
                if model.canRevert(change) {
                    Button { model.requestRevert(change) } label: {
                        Image(systemName: "arrow.uturn.backward").touchTarget()
                    }
                    .buttonStyle(CardButtonStyle(role: .destructive))
                    .help("Revert this change")
                    .accessibilityLabel("Revert")
                    .accessibilityIdentifier("inbox.revert.\(suffix)")
                }
            }
        }
        .fixedSize()
    }

    private func undoButton(suffix: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Text("Undo").touchTarget() }
            .buttonStyle(CardButtonStyle())
            .accessibilityIdentifier("inbox.undo.\(suffix)")
    }

    @ViewBuilder private func diffBody(_ stateOfDiff: VersionHistoryModel.DiffState?, suffix: String) -> some View {
        let model = models.inbox
        switch stateOfDiff {
        case .none, .loading:
            RoundedRectangle(cornerRadius: 4).fill(SkeletonStyle.fill).frame(height: 12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .scaleEffect(x: SkeletonStyle.share(3), anchor: .leading)
                .accessibilityHidden(true)
        case .loaded(let diff):
            let unfolded = model.expanded.contains(change.id)
            let cut = unfolded ? (diff: diff, omitted: 0) : diff.limited(to: Self.collapsedLines)
            VStack(alignment: .leading, spacing: 6) {
                DiffView(diff: cut.diff)
                if cut.omitted > 0 || unfolded {
                    Button { Task { await model.toggleExpanded(change) } } label: {
                        Text(unfolded ? "Show less" : "Show \(cut.omitted) more \(cut.omitted == 1 ? "line" : "lines")")
                            .font(.callout)
                            .touchTarget()
                    }
                    .linkButtonStyle()
                    .accessibilityIdentifier("inbox.toggle.\(suffix)")
                }
            }
        case .unavailable(let reason):
            Text(reason).foregroundStyle(.secondary)
        case .failed(let message):
            Text(message).foregroundStyle(.red)
        }
    }
}
