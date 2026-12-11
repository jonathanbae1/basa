import Observation
import SwiftUI

// New in Basa: the Inbox route. It lists what agents (every writer but this app) changed in the last seven days, read from
// the journal of coordinated writes, as a timeline of who changed what: a heading for each day, the newest first, and under
// it the day's changes newest first. Consecutive changes by one writer with no gap over 30 minutes are a run (`InboxRun`);
// a run of two or more is one bordered block, a header ("omp edited 4 pages", the span of time it covers, Keep all and
// Revert all) over one compact row per change, and a run of one change is a single row that names the writer ("claude edited
// Design").
//
// A row has an unread dot, a chevron, the page's icon and title, the folder it is in, a chip when the write was not a plain
// edit (created, merged), the lines added and removed, the time, and Keep and Revert. The chevron unfolds the change in place
// as a diff (`DiffView`) from the revision before to the revision it produced, the first lines of it with "Show more lines"
// for the rest; a row is folded until then and its diff is not drawn. Keep keeps the change (what marking it read was);
// Revert undoes it by a three-way merge on the file as it is now, and a conflict is refused and its reason shown on the row.
// Either can be undone at once. Keep all on a run keeps its changes; Revert all reverts them newest first and stops at the
// first one that is refused. The header of the screen keeps every change or clears the Inbox. The sidebar's Inbox row shows
// the number of changes not kept yet; `AppState` reloads the model on every change batch, so an agent's write appears at once.
// Only what the journal and the diff record is shown: nothing records an agent's reasoning or tool calls.
//
// What the list costs: the lazy stack's children are the day headings, the run headers and the rows, never a day or a run
// as a whole, so a busy day builds only the rows on screen. A row reads the diff of its change (for the line counts) only
// when it is built, and draws it only when unfolded. What a row shows (kept, reverted, unfolded, the diff, the refusal) is
// kept in one `InboxChangeState` per change, so that acting on one row draws that row and not the others. `reload()` replaces
// the list only when the journal says something new.
//
// Keep is kept as it was stored: per vault in UserDefaults, the keys (`pageId@newRevision`) of the changes marked one by one
// and a high-water mark. A change is unread (not kept) when it is newer than the mark and not among the keys. Keeping all
// moves the mark to the newest change listed, which makes the keys redundant.
//
// Clear Inbox removes from the list every change that was reviewed (kept or reverted) and, when the user says so, the
// unreviewed ones too. It asks when there are unreviewed changes, offers Undo for six seconds, and records the ids it removed
// in the vault's local state folder (`InboxClearedState`). It never reverts or changes a page.
//
// Accessibility identifiers: `inbox.view`, `inbox.header`, `inbox.count`, `inbox.empty`, `inbox.keepAll` (the header's Keep
// all), `inbox.clear`, `inbox.clear.reviewed`, `inbox.clear.all`, `inbox.day.<yyyy-MM-dd>` (a day's heading),
// `inbox.run.<pageID>.<rev>` (a run's header, named by its first change), `inbox.run.keep.<pageID>.<rev>` and
// `inbox.run.revert.<pageID>.<rev>` (its Keep all and Revert all), `inbox.page.<pageID>`,
// `inbox.change.<pageID>.<rev>` (the row, with its state in the label), `inbox.toggle.<pageID>.<rev>` (the chevron),
// `inbox.more.<pageID>.<rev>` (the rest of the diff's lines), `inbox.read.<pageID>.<rev>` (Keep), `inbox.revert.<pageID>.<rev>`,
// `inbox.undo.<pageID>.<rev>`, `inbox.error.<pageID>.<rev>`, `inbox.toast`, `inbox.toast.undo`, `inbox.clearError`.

/// What the Inbox has kept, in one vault. A store without a root path (the fake store) keeps nothing.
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
        Self.title(of: start, now: now, calendar: calendar)
    }

    static func title(of start: Date, now: Date = Date(), calendar: Calendar = .current) -> String {
        if calendar.isDate(start, inSameDayAs: now) { return String(localized: "Today") }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(start, inSameDayAs: yesterday) {
            return String(localized: "Yesterday")
        }
        let formatter = DateFormatter()
        formatter.locale = AppLocale.current
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.setLocalizedDateFormatFromTemplate("EEEEMMMd")
        return formatter.string(from: start)
    }
}

/// Consecutive changes of one day by one writer, none more than `maxGap` after the one before it: what the Inbox shows as a
/// block with one header. A run of one change is a single row.
struct InboxRun: Identifiable, Hashable, Sendable {
    /// The longest time between two changes of a run, in milliseconds.
    static let maxGap: UInt64 = 30 * 60 * 1000

    /// The run's changes, newest first. Never empty.
    var changes: [AgentChange]

    /// Named by the first change, which stays the run's first while older changes join it.
    var id: String { changes[0].identifierSuffix }
    var writer: String { changes[0].writer }

    /// Splits one day's changes, newest first, into runs. A change joins the run it follows when its writer is the run's
    /// and the gap to that run's oldest change is at most `maxGap`; otherwise it starts a run.
    static func group(_ changes: [AgentChange], maxGap: UInt64 = InboxRun.maxGap) -> [InboxRun] {
        var runs: [InboxRun] = []
        for change in changes {
            if let last = runs.last?.changes.last, last.writer == change.writer, last.timeMs >= change.timeMs,
               last.timeMs - change.timeMs <= maxGap {
                runs[runs.count - 1].changes.append(change)
            } else {
                runs.append(InboxRun(changes: [change]))
            }
        }
        return runs
    }

    /// "omp edited 4 pages"; "omp changed 4 pages" when the writes were of different kinds; "omp made 4 changes" when a
    /// page is among them more than once.
    var headline: String {
        let writer = VersionLabels.writer(writer)
        let count = changes.count
        guard Set(changes.map(\.pageID)).count == count else { return String(localized: "\(writer) made \(count) changes") }
        let words = Set(changes.map { InboxLabels.kindWord($0.kind) })
        let word = words.count == 1 ? words.first! : String(localized: "changed")
        return String(localized: "\(writer) \(word) \(count) pages")
    }

    /// "2 hours ago · 10:12 AM to 10:41 AM": how long ago the run ended, and when it began and ended.
    func span(now: Date = Date()) -> String {
        let newest = changes[0].date
        let end = newest.formatted(date: .omitted, time: .shortened)
        let start = changes[changes.count - 1].date.formatted(date: .omitted, time: .shortened)
        let times = start == end ? end : String(localized: "\(start) to \(end)")
        return "\(VersionLabels.relative(newest, now: now)) · \(times)"
    }
}

/// The heading of a day in the flat list.
struct InboxDayHeading: Hashable, Sendable {
    var id: String
    var start: Date
    var count: Int
    var isFirst: Bool
}

/// One row of a run or a single change, with where it sits in its block.
struct InboxRow: Hashable, Sendable {
    var change: AgentChange
    var position: BlockPosition
    /// Whether the row is under a run's header, which names the writer; a single row names it itself.
    var inRun: Bool
}

/// What the Inbox's lazy stack lays out: day headings, run headers and rows, all at one level.
enum InboxItem: Identifiable, Hashable, Sendable {
    case day(InboxDayHeading)
    case runHeader(InboxRun)
    case row(InboxRow)

    var id: String {
        switch self {
        case .day(let heading): "day.\(heading.id)"
        case .runHeader(let run): "run.\(run.id)"
        case .row(let row): "row.\(row.change.id)"
        }
    }

    /// The days' headings, runs and rows, in the order they are shown.
    static func flatten(_ days: [InboxDay]) -> [InboxItem] {
        var items: [InboxItem] = []
        for (index, day) in days.enumerated() {
            items.append(.day(InboxDayHeading(id: day.id, start: day.start, count: day.changes.count, isFirst: index == 0)))
            for run in InboxRun.group(day.changes) {
                if run.changes.count == 1 {
                    items.append(.row(InboxRow(change: run.changes[0], position: .single, inRun: false)))
                    continue
                }
                items.append(.runHeader(run))
                for (offset, change) in run.changes.enumerated() {
                    let position: BlockPosition = offset == run.changes.count - 1 ? .last : .middle
                    items.append(.row(InboxRow(change: change, position: position, inRun: true)))
                }
            }
        }
        return items
    }
}

/// What a revert is being confirmed for; the view shows an alert while one is set.
enum InboxRevertRequest: Hashable, Sendable {
    case change(AgentChange)
    case run(InboxRun)
}

/// What a Clear Inbox removed, for the toast that offers Undo.
struct InboxClearToast: Identifiable, Equatable {
    let id = UUID()
    /// The changes the clear removed (`AgentChange.id`).
    var changeIDs: [String]
    var count: Int { changeIDs.count }
}

/// How many changes a Clear Inbox would remove, asked about when some were not reviewed.
struct InboxClearCounts: Equatable {
    var reviewed = 0
    var unreviewed = 0
}

/// What one row shows and acts on, apart from the change itself. A row reads only its own state, so that keeping, reverting
/// or unfolding it draws that row and not the others.
@MainActor @Observable
final class InboxChangeState {
    let change: AgentChange
    /// Kept: at or before the vault's mark, or among the kept keys (the stored state is still called read).
    var isRead: Bool
    /// Kept with Keep in this session, so that Undo is offered.
    var isKept = false
    var isReverted = false
    /// What undoes the revert, as the core reported it: the revision of the file the revert was built on and the one it
    /// wrote. Never a revision this model read itself: an edit may land between that read and the revert.
    var revertUndo: RevertResult?
    /// The core's reason for the last refused revert.
    var revertError: String?
    /// Whether the change's diff is unfolded.
    var isUnfolded = false
    /// Whether the unfolded diff shows every line and not the first few.
    var showsAllLines = false
    /// The change's diff; `nil` until a row asked for it.
    var diff: VersionHistoryModel.DiffState?
    /// The lines the diff adds and removes, once it is loaded.
    var lineCounts: InboxLineCounts?

    init(change: AgentChange, isRead: Bool) {
        self.change = change
        self.isRead = isRead
    }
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
    /// The runs being reverted, so that a second Revert all on one waits for the first.
    @ObservationIgnored private var revertingRuns: Set<String> = []
    /// What each change that has been shown or acted on has, by `AgentChange.id`. Not observed: a row asks for its own
    /// state and then observes that.
    @ObservationIgnored private var states: [String: InboxChangeState] = [:]

    /// Everything the journal lists for the window, newest first, cleared or not.
    private(set) var fetched: [AgentChange] = []
    private(set) var isLoaded = false
    /// The changes the Inbox lists: the journal's, newest first, without the ones a clear removed.
    private(set) var changes: [AgentChange] = []
    /// The changes by day, as day headings, run headers and rows in the order they are shown.
    private(set) var items: [InboxItem] = []
    /// How many listed changes are not kept yet.
    private(set) var unreadCount = 0
    /// Changes at or before this time (ms since 1970) count as kept.
    @ObservationIgnored private(set) var readMark: UInt64
    /// The ids of the changes kept one by one.
    @ObservationIgnored private(set) var readKeys: Set<String>
    /// The revert (of one change or of a run) that is being confirmed; the view shows an alert while it is set.
    var pendingRevert: InboxRevertRequest?

    /// The changes Clear Inbox removed from the list, by `AgentChange.id`.
    private(set) var cleared: [String: InboxClearedState.Entry] = [:]
    /// Set after a clear until its Undo runs out.
    private(set) var clearToast: InboxClearToast?
    /// Whether the dialog that asks about the unreviewed changes is shown.
    var confirmingClear = false
    /// What the dialog is asking about; set when it opens.
    private(set) var clearCounts = InboxClearCounts()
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
            self.clearError = String(localized: "The list of cleared changes (\(InboxClearedState.fileName)) could not be read: \(error.localizedDescription)")
        }
    }

    // MARK: Reading

    /// Reads the journal. The list is replaced only when the journal says something other than what it shows: the app
    /// reloads on every batch of vault changes, and most of them are not an agent's.
    func reload() async {
        loadGeneration += 1
        let generation = loadGeneration
        let since = now().addingTimeInterval(-Self.window)
        let read = await store.agentChanges(since: since)
        guard generation == loadGeneration else { return }
        var seen = Set<String>()
        let next = read
            .filter { seen.insert($0.id).inserted }
            .sorted { ($0.timeMs, $0.id) > ($1.timeMs, $1.id) }
        if !isLoaded { isLoaded = true }
        guard next != fetched else { return }
        fetched = next
        let listed = Set(next.map(\.id))
        states = states.filter { listed.contains($0.key) }
        rebuild()
    }

    /// The listed changes, the day headings, runs and rows, and the count not kept, from the journal's changes and the
    /// ones a clear removed.
    private func rebuild() {
        let listed = fetched.filter { cleared[$0.id] == nil }
        if listed != changes {
            changes = listed
            items = InboxItem.flatten(Self.byDay(listed, calendar: .current))
        }
        recountUnread()
    }

    private func recountUnread() {
        let count = changes.reduce(0) { $0 + (isRead($1) ? 0 : 1) }
        if count != unreadCount { unreadCount = count }
    }

    /// The state a row shows for `change`, made on first use.
    func state(for change: AgentChange) -> InboxChangeState {
        if let existing = states[change.id] { return existing }
        let made = InboxChangeState(change: change, isRead: isRead(change))
        states[change.id] = made
        return made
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

    // MARK: Keep

    func isRead(_ change: AgentChange) -> Bool {
        change.timeMs <= readMark || readKeys.contains(change.id)
    }

    func markRead(_ change: AgentChange) {
        guard !isRead(change) else { return }
        readKeys.insert(change.id)
        saveReadState()
    }

    /// Keep: the change is read, and this session remembers that it was kept so that Undo is offered.
    func keep(_ change: AgentChange) {
        keep([change])
    }

    /// Keeps a run's changes that are not kept yet.
    func keep(_ run: InboxRun) {
        keep(run.changes)
    }

    private func keep(_ targets: [AgentChange]) {
        var kept = false
        for change in targets where !isRead(change) {
            state(for: change).isKept = true
            readKeys.insert(change.id)
            kept = true
        }
        if kept { saveReadState() }
    }

    /// Undo after Keep: the change is unread again.
    func undoKeep(_ change: AgentChange) {
        let state = state(for: change)
        guard state.isKept else { return }
        state.isKept = false
        if readKeys.remove(change.id) != nil { saveReadState() }
    }

    /// Keeps every listed change: the mark moves to the newest one.
    func markAllRead() {
        guard let newest = changes.map(\.timeMs).max() else { return }
        readMark = max(readMark, newest)
        // every change listed is now at or before the mark, so the keys say nothing more
        readKeys.removeAll()
        saveReadState()
    }

    /// Saves, and brings the states of the rows and the count in line with what is kept.
    private func saveReadState() {
        readState.save(mark: readMark, read: readKeys)
        for state in states.values {
            let read = isRead(state.change)
            if state.isRead != read { state.isRead = read }
        }
        recountUnread()
    }

    // MARK: Diffs

    /// Unfolds or folds a change's diff; unfolding reads it once if the row has not.
    func toggleExpanded(_ change: AgentChange) async {
        let state = state(for: change)
        state.isUnfolded.toggle()
        if state.isUnfolded { await loadDiff(change) }
    }

    /// Shows every line of an unfolded diff, or the first few again.
    func toggleAllLines(_ change: AgentChange) {
        state(for: change).showsAllLines.toggle()
    }

    /// Reads a change's diff once, for the line counts of a row on screen and for its unfolded diff. A failed read is tried
    /// again the next time; so is one that the row's disappearing cancelled.
    func loadDiff(_ change: AgentChange) async {
        let state = state(for: change)
        switch state.diff {
        case .loaded, .loading: return
        default: break
        }
        // a change that created the page has no old revision: the core reads it as the empty file, so the whole page is added
        guard let new = change.newRevision else {
            state.diff = .unavailable(String(localized: "This change deleted the page."))
            return
        }
        let old = change.oldRevision
        state.diff = .loading
        do {
            let diff = try await store.diff(of: change.pageID, from: old, to: new)
            state.lineCounts = InboxLabels.lineCounts(diff)
            state.diff = .loaded(diff)
        } catch {
            if Task.isCancelled {
                state.diff = nil
            } else {
                state.diff = .failed(PageActions.message(for: error))
            }
        }
    }

    // MARK: Revert

    /// A deleted page has no revision to undo; a change already reverted needs no second revert.
    func canRevert(_ change: AgentChange) -> Bool {
        change.newRevision != nil && !state(for: change).isReverted
    }

    func canUndoRevert(_ change: AgentChange) -> Bool {
        state(for: change).revertUndo != nil
    }

    /// Asks before reverting.
    func requestRevert(_ change: AgentChange) {
        guard canRevert(change) else { return }
        state(for: change).revertError = nil
        pendingRevert = .change(change)
    }

    /// Asks before reverting a run's changes that can be reverted.
    func requestRevert(_ run: InboxRun) {
        let revertable = run.changes.filter(canRevert)
        guard !revertable.isEmpty else { return }
        for change in revertable { state(for: change).revertError = nil }
        pendingRevert = .run(run)
    }

    func cancelRevert() {
        pendingRevert = nil
    }

    /// Undoes the change on the page's current file. A refusal (the merge conflicts, the page is read-only, the revision's
    /// bytes are gone) is kept beside the change.
    func revert(_ change: AgentChange) async {
        pendingRevert = nil
        await performRevert(change)
    }

    /// Reverts a run's changes, the newest first, through the same path as a single revert, and stops at the first one the
    /// core refuses: its reason is shown on that change and the older ones are left as they are.
    func revert(_ run: InboxRun) async {
        pendingRevert = nil
        guard revertingRuns.insert(run.id).inserted else { return }
        defer { revertingRuns.remove(run.id) }
        for change in run.changes where canRevert(change) {
            await performRevert(change)
            if state(for: change).revertError != nil { return }
        }
    }

    private func performRevert(_ change: AgentChange) async {
        guard canRevert(change), let new = change.newRevision else { return }
        let state = state(for: change)
        do {
            let result = try await store.revert(change.pageID, old: change.oldRevision, new: new)
            state.revertError = nil
            state.isReverted = true
            state.revertUndo = result
            markRead(change)
        } catch {
            state.revertError = PageActions.message(for: error)
        }
    }

    /// Undo after Revert: the agent's change is put back on the page's current file (the revert undone by a merge) and
    /// the change is unread again.
    func undoRevert(_ change: AgentChange) async {
        let state = state(for: change)
        guard let undo = state.revertUndo else { return }
        do {
            _ = try await store.revert(change.pageID, old: undo.against, new: undo.written)
            state.revertError = nil
            state.revertUndo = nil
            state.isReverted = false
            if readKeys.remove(change.id) != nil { saveReadState() }
        } catch {
            state.revertError = PageActions.message(for: error)
        }
    }

    // MARK: Clear Inbox

    private func isReviewed(_ change: AgentChange) -> Bool {
        isRead(change) || states[change.id]?.isReverted == true
    }

    /// The listed changes that were reviewed: kept or reverted.
    var reviewedChanges: [AgentChange] { changes.filter(isReviewed) }
    var unreviewedChanges: [AgentChange] { changes.filter { !isReviewed($0) } }

    /// Clear Inbox: clears at once when every listed change was reviewed, and asks whether the unreviewed ones go too
    /// when there are any.
    func requestClear() {
        let reviewed = reviewedChanges.count
        let unreviewed = changes.count - reviewed
        if unreviewed > 0 {
            clearCounts = InboxClearCounts(reviewed: reviewed, unreviewed: unreviewed)
            confirmingClear = true
        } else if reviewed > 0 {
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
        rebuild()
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
        rebuild()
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
            clearError = String(localized: "The cleared changes could not be saved, so they stay in the Inbox: \(error.localizedDescription)")
            return false
        }
    }
}

extension AgentChange {
    /// "claude · Edited".
    var summary: String { VersionLabels.writer(writer) + " · " + VersionLabels.kind(kind) }

    /// `<pageID>.<revision>`: what the accessibility identifiers of a change end in.
    var identifierSuffix: String { "\(pageID).\(revisionKey)" }

    /// The folders the page is in, "Notes / Plans", from its path; empty for a page at the top of the vault.
    var folderPath: String {
        path.split(separator: "/").dropLast().joined(separator: " / ")
    }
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

/// The lines a diff adds and removes.
struct InboxLineCounts: Hashable, Sendable {
    var added: Int
    var removed: Int
}

/// The words the Inbox puts on a change; every one comes from a field the journal records or from the change's diff.
enum InboxLabels {
    /// The kind of write in a word: "edited", "merged", "created".
    static func kindWord(_ kind: String) -> String {
        switch kind {
        case "applied": String(localized: "edited")
        case "merged": String(localized: "merged")
        case "created": String(localized: "created")
        case "deleted": String(localized: "deleted")
        case "conflict_copy": String(localized: "conflict copy")
        case "snapshot": String(localized: "snapshot")
        default: kind
        }
    }

    /// Whether the write was an ordinary edit, which a row does not label.
    static func isPlainEdit(_ kind: String) -> Bool {
        kind == "applied"
    }

    /// The lines of the body the diff adds and removes; frontmatter keys are not lines.
    static func lineCounts(_ diff: PageDiff) -> InboxLineCounts {
        var counts = InboxLineCounts(added: 0, removed: 0)
        for line in diff.hunks.lazy.flatMap(\.lines) {
            switch line.kind {
            case .added: counts.added += 1
            case .removed: counts.removed += 1
            case .context: break
            }
        }
        return counts
    }
}

// MARK: - View

struct InboxView: View {
    var state: AppState
    var models: ShellModels

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let model = models.inbox
        ScreenPage(
            title: String(localized: "Inbox"), systemImage: Route.inbox.systemImage, count: model.unreadCount > 0 ? model.unreadCount : nil,
            identifier: "inbox", isLoaded: model.isLoaded
        ) {
            HStack(spacing: 8) {
                Button { model.markAllRead() } label: { Text("Keep all").touchTarget() }
                    .buttonStyle(CardButtonStyle())
                    .disabled(model.unreadCount == 0)
                    .help("Keep every change in the list")
                    .accessibilityIdentifier("inbox.keepAll")
                Button { model.requestClear() } label: { Text("Clear Inbox…").touchTarget() }
                    .buttonStyle(CardButtonStyle())
                    .disabled(model.changes.isEmpty)
                    .help("Remove the changes from this list; no page is changed")
                    .accessibilityIdentifier("inbox.clear")
            }
        } content: {
            if let message = model.clearError {
                Label(message, systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(.red)
                    .accessibilityIdentifier("inbox.clearError")
            }
            if model.items.isEmpty {
                CollectionEmptyState(
                    systemImage: "tray",
                    message: model.fetched.isEmpty
                        ? String(localized: "No agent has changed a page in the last 7 days.") : String(localized: "The Inbox is clear. Cleared changes stay in each page's version history.")
                )
                .accessibilityIdentifier("inbox.empty")
            } else {
                // flat and lazy: a week of agent changes can be hundreds of rows on one day, and a row is built (and reads
                // its diff) when it comes on screen
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(model.items) { item in
                        switch item {
                        case .day(let heading): InboxDayHeadingView(heading: heading)
                        case .runHeader(let run): InboxRunHeader(models: models, run: run)
                        case .row(let row): InboxChangeRow(state: state, models: models, row: row)
                        }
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
            Self.title(of: model.pendingRevert),
            isPresented: Binding(get: { model.pendingRevert != nil }, set: { if !$0 { model.cancelRevert() } }),
            presenting: model.pendingRevert
        ) { request in
            switch request {
            case .change(let change): Button("Revert", role: .destructive) { Task { await model.revert(change) } }
            case .run(let run): Button("Revert all", role: .destructive) { Task { await model.revert(run) } }
            }
            Button("Cancel", role: .cancel) {}
        } message: { request in
            switch request {
            case .change(let change):
                Text("The page goes back to how it was before this change by \(VersionLabels.writer(change.writer)). Edits made to the page since then stay unless they overlap it; if they do, nothing is changed.")
            case .run(let run):
                Text("Each page goes back to how it was before the change by \(VersionLabels.writer(run.writer)), the newest change first. Edits made to a page since then stay unless they overlap it; the first change that cannot be reverted stops the rest, and the reason is shown beside it.")
            }
        }
        .confirmationDialog(
            "Clear the Inbox?", isPresented: Binding(get: { model.confirmingClear }, set: { model.confirmingClear = $0 })
        ) {
            let counts = model.clearCounts
            if counts.reviewed > 0 {
                Button("Clear \(counts.reviewed) reviewed") { model.clear(includingUnreviewed: false) }
                    .accessibilityIdentifier("inbox.clear.reviewed")
            }
            Button(counts.reviewed > 0 ? "Clear all \(counts.reviewed + counts.unreviewed)" : "Clear \(counts.unreviewed) unreviewed", role: .destructive) {
                model.clear(includingUnreviewed: true)
            }
            .accessibilityIdentifier("inbox.clear.all")
            Button("Cancel", role: .cancel) {}
        } message: {
            let unreviewed = model.clearCounts.unreviewed
            Text("\(unreviewed) changes have not been reviewed. Clearing only empties this list: no page is changed, and every change stays in the page's version history.")
        }
    }

    private static func title(of request: InboxRevertRequest?) -> String {
        switch request {
        case .run(let run): String(localized: "Revert \(run.changes.count) changes?")
        default: String(localized: "Revert this change?")
        }
    }
}

/// The undo toast of a clear, in the look of the Trash toast.
private struct InboxClearToastView: View {
    var toast: InboxClearToast
    var onUndo: () -> Void
    var onDismiss: () -> Void

    var body: some View {
        let text = String(localized: "Cleared \(toast.count) changes from the Inbox")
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

/// The space between one block (a run, or a single change) and what follows it.
private let inboxBlockGap: CGFloat = 10

private struct InboxDayHeadingView: View {
    var heading: InboxDayHeading

    var body: some View {
        HStack(spacing: 6) {
            Text(InboxDay.title(of: heading.start)).font(.system(size: 13, weight: .semibold)).foregroundStyle(.secondary)
            Text("\(heading.count) changes").font(.caption.monospacedDigit()).foregroundStyle(.tertiary)
        }
        .padding(.horizontal, 2)
        .padding(.top, heading.isFirst ? 0 : 14)
        .padding(.bottom, 8)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        .accessibilityIdentifier("inbox.day.\(heading.id)")
    }
}

/// The letter of a writer in a circle, the way a person's initial is shown.
private struct InboxWriterBadge: View {
    var writer: String
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Text(verbatim: String(VersionLabels.writer(writer).prefix(1)).uppercased())
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(accent)
            .frame(width: 20, height: 20)
            .background(accent.opacity(0.14), in: Circle())
            .accessibilityHidden(true)
    }
}

/// The header of a run: who changed how many pages, over what time, and Keep all and Revert all for the run.
private struct InboxRunHeader: View {
    var models: ShellModels
    var run: InboxRun

    var body: some View {
        let model = models.inbox
        let suffix = run.id
        let hasUnread = run.changes.contains { !model.state(for: $0).isRead }
        let canRevert = run.changes.contains { model.canRevert($0) }
        let headline = run.headline
        let span = run.span()
        let layout = PlatformMetrics.isTouch
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 8))
        layout {
            HStack(spacing: 8) {
                InboxWriterBadge(writer: run.writer)
                Text(headline).fontWeight(.semibold).lineLimit(1)
                if !PlatformMetrics.isTouch { Spacer(minLength: 8) }
                Text(span).font(.callout.monospacedDigit()).foregroundStyle(.secondary).lineLimit(1)
                    .truncationMode(.head)
            }
            HStack(spacing: 6) {
                Button { model.keep(run) } label: { Text("Keep all").touchTarget() }
                    .buttonStyle(CardButtonStyle(role: hasUnread ? .prominent : .normal))
                    .disabled(!hasUnread)
                    .help("Keep every change in this run")
                    .accessibilityIdentifier("inbox.run.keep.\(suffix)")
                Button { model.requestRevert(run) } label: { Text("Revert all").touchTarget() }
                    .buttonStyle(CardButtonStyle(role: .destructive))
                    .disabled(!canRevert)
                    .help("Revert every change in this run, the newest first")
                    .accessibilityIdentifier("inbox.run.revert.\(suffix)")
            }
            .fixedSize()
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardBlockSurface(.first, tinted: true)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(headline), \(span)")
        .accessibilityIdentifier("inbox.run.\(suffix)")
    }
}

/// A change: one compact row, with its diff under it when unfolded.
private struct InboxChangeRow: View {
    var state: AppState
    var models: ShellModels
    var row: InboxRow

    /// How far the chevron's box reaches past its 16 point glyph column on each side, and how tall it is, on the Mac, where
    /// the box is 28 by 28 points: the glyph is 10 points, and a click that misses it by a few points did nothing. The
    /// iPhone's box is `touchTarget()`'s.
    private static let chevronSlop: CGFloat = PlatformMetrics.isTouch ? 0 : 6
    private static let chevronHeight: CGFloat = 28

    /// Lines of an unfolded diff a row shows before "Show more lines".
    static let collapsedLines = 8

    @Environment(\.vaultAccent) private var accent

    var body: some View {
        let model = models.inbox
        let change = row.change
        let item = model.state(for: change)
        let node = models.sidebar.tree.node(change.pageID)
        let title = node.map { models.sidebar.displayTitle(of: $0) } ?? change.title
        let unread = !item.isRead
        let suffix = change.identifierSuffix
        VStack(alignment: .leading, spacing: 0) {
            summary(item: item, node: node, title: title, unread: unread, suffix: suffix)
            if let error = item.revertError {
                Text(error)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(.leading, 12 + 16 + 8 + 7 + 8)
                    .padding(.trailing, 12)
                    .padding(.bottom, 8)
                    .accessibilityIdentifier("inbox.error.\(suffix)")
            }
            if item.isUnfolded {
                diffBody(item, suffix: suffix)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .top) {
            // a row under a header or another row is set off from it by a hairline
            if row.position == .middle || row.position == .last { InboxSeparator() }
        }
        .cardBlockSurface(row.position)
        .padding(.bottom, row.position.endsBlock ? inboxBlockGap : 0)
        .contextMenu {
            if node != nil { Button("Open Page") { state.tabs.open(change.pageID) } }
            Button("Clear Inbox…") { model.requestClear() }
        }
        .task { await model.loadDiff(change) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(change.summary), \(title), \(VersionLabels.relative(change.date)), \(Self.status(of: item))")
        .accessibilityIdentifier("inbox.change.\(suffix)")
    }

    private static func status(of item: InboxChangeState) -> String {
        if item.isReverted { return "reverted" }
        return item.isRead ? "kept" : "new"
    }

    /// The row's one line: where it is, what it is, how big it is and when, and what can be done with it.
    private func summary(item: InboxChangeState, node: PageNode?, title: String, unread: Bool, suffix: String) -> some View {
        let change = row.change
        let layout = PlatformMetrics.isTouch
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6)) : AnyLayout(HStackLayout(spacing: 10))
        return layout {
            HStack(spacing: 8) {
                // the chevron's box is wider than its glyph on the Mac: the gap and the row's edge give back what it takes
                HStack(spacing: 8 - Self.chevronSlop) {
                    chevron(item, suffix: suffix)
                    Circle()
                        .fill(unread ? accent : Color.clear)
                        .frame(width: 7, height: 7)
                        .accessibilityHidden(true)
                }
                HStack(spacing: 8) {
                    if row.inRun {
                        pageButton(node: node, title: title, leading: nil)
                    } else {
                        InboxWriterBadge(writer: change.writer)
                        pageButton(node: node, title: title, leading: "\(VersionLabels.writer(change.writer)) \(InboxLabels.kindWord(change.kind))")
                    }
                    if row.inRun, !InboxLabels.isPlainEdit(change.kind) {
                        Text(InboxLabels.kindWord(change.kind))
                            .cardChip(tone: Self.kindTone(change.kind))
                            .fixedSize()
                    }
                    Text(change.folderPath)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .layoutPriority(-1)
                }
                .opacity(item.isKept || item.isReverted ? 0.55 : 1)
                if !PlatformMetrics.isTouch { Spacer(minLength: 8) }
            }
            HStack(spacing: 10) {
                if let counts = item.lineCounts, counts.added + counts.removed > 0 {
                    HStack(spacing: 4) {
                        Text("+\(counts.added)").foregroundStyle(.green)
                        Text("−\(counts.removed)").foregroundStyle(.red)
                    }
                    .font(.callout.monospacedDigit())
                    .opacity(item.isKept || item.isReverted ? 0.55 : 1)
                }
                Text(row.inRun ? change.date.formatted(date: .omitted, time: .shortened) : VersionLabels.relative(change.date))
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .opacity(item.isKept || item.isReverted ? 0.55 : 1)
                    .help("\(VersionLabels.absolute(change.date)) · \(VersionLabels.relative(change.date))")
                actions(item, suffix: suffix)
            }
            .fixedSize()
        }
        .padding(.leading, 12 - Self.chevronSlop)
        .padding(.trailing, 12)
        .frame(minHeight: 38)
        .padding(.vertical, PlatformMetrics.isTouch ? 6 : 0)
    }

    private func chevron(_ item: InboxChangeState, suffix: String) -> some View {
        let model = models.inbox
        let change = row.change
        return Button { Task { await model.toggleExpanded(change) } } label: {
            Image(systemName: "chevron.right")
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(.secondary)
                .rotationEffect(.degrees(item.isUnfolded ? 90 : 0))
                .frame(width: 16 + 2 * Self.chevronSlop, height: PlatformMetrics.isTouch ? 22 : Self.chevronHeight)
                .contentShape(Rectangle())
                .touchTarget()
        }
        .ringButton(cornerRadius: 4)
        .help(item.isUnfolded ? "Hide the change" : "Show the change")
        .accessibilityLabel(item.isUnfolded ? "Hide the change" : "Show the change")
        .accessibilityIdentifier("inbox.toggle.\(suffix)")
    }

    /// The page's icon and title, which open the page; `leading` is the writer and what it did, before the title.
    @ViewBuilder private func pageButton(node: PageNode?, title: String, leading: String?) -> some View {
        let shown = title.isEmpty ? String(localized: "Untitled") : title
        let label = HStack(spacing: 6) {
            if let leading {
                Text(leading).lineLimit(1).layoutPriority(1)
            } else {
                PageRefIcon(icon: node?.icon)
            }
            Text(shown).fontWeight(.semibold).foregroundStyle(node == nil ? .secondary : .primary).lineLimit(1)
        }
        if node != nil {
            // ⌘-click opens the page in a new tab, as every list of pages does
            Button { state.tabs.open(row.change.pageID) } label: { label.touchTarget() }
                .ringButton(cornerRadius: 4)
                .accessibilityIdentifier("inbox.page.\(row.change.pageID)")
        } else {
            label
        }
    }

    /// A created page is green and a merge uses the accent.
    private static func kindTone(_ kind: String) -> Color? {
        switch kind {
        case "created": .green
        case "merged": .accentColor
        default: nil
        }
    }

    /// Keep and Revert while the change is unreviewed; after either, what was done and Undo.
    @ViewBuilder private func actions(_ item: InboxChangeState, suffix: String) -> some View {
        let model = models.inbox
        let change = row.change
        HStack(spacing: 6) {
            if item.isReverted {
                Text("Reverted").font(.callout).foregroundStyle(.secondary)
                if item.revertUndo != nil {
                    undoButton(suffix: suffix) { Task { await model.undoRevert(change) } }
                }
            } else if item.isKept {
                Text("Kept").font(.callout).foregroundStyle(.secondary)
                undoButton(suffix: suffix) { model.undoKeep(change) }
            } else {
                if !item.isRead {
                    Button { model.keep(change) } label: { Text("Keep").touchTarget() }
                        .buttonStyle(CardButtonStyle())
                        .help("Keep this change")
                        .accessibilityIdentifier("inbox.read.\(suffix)")
                }
                if change.newRevision != nil {
                    Button { model.requestRevert(change) } label: { Text("Revert").touchTarget() }
                        .buttonStyle(CardButtonStyle(role: .destructive))
                        .help("Revert this change")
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

    /// The unfolded change: its diff, the first lines of it until "Show more lines".
    @ViewBuilder private func diffBody(_ item: InboxChangeState, suffix: String) -> some View {
        let model = models.inbox
        let change = row.change
        VStack(alignment: .leading, spacing: 6) {
            switch item.diff {
            case .none, .loading:
                RoundedRectangle(cornerRadius: 4).fill(SkeletonStyle.fill).frame(height: 12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .scaleEffect(x: SkeletonStyle.share(3), anchor: .leading)
                    .accessibilityHidden(true)
            case .loaded(let diff):
                let all = item.showsAllLines
                let cut = all ? (diff: diff, omitted: 0) : diff.limited(to: Self.collapsedLines)
                DiffView(diff: cut.diff)
                if cut.omitted > 0 || all {
                    Button { model.toggleAllLines(change) } label: {
                        Text(all ? String(localized: "Show fewer lines") : String(localized: "Show \(cut.omitted) more lines"))
                            .font(.callout)
                            .touchTarget()
                    }
                    .linkButtonStyle()
                    .accessibilityIdentifier("inbox.more.\(suffix)")
                }
            case .unavailable(let reason):
                Text(reason).foregroundStyle(.secondary)
            case .failed(let message):
                Text(message).foregroundStyle(.red)
            }
        }
        .padding(.leading, 12 + 16 + 8)
        .padding(.trailing, 12)
        .padding(.bottom, 12)
    }
}

/// A one-point line across a block, between its pieces.
private struct InboxSeparator: View {
    @Environment(\.shellPalette) private var palette

    var body: some View {
        Rectangle().fill(palette?.separator ?? Color.hairline).frame(height: 1)
    }
}
