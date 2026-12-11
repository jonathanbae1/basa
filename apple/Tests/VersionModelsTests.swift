import XCTest
@testable import Basa

/// The models behind Version History and the Inbox: the unread rules and where they are kept, the grouping of agent
/// changes by page, the labels of the version list, and that restore and revert reach the store and show a refusal.
@MainActor
final class VersionModelsTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_700_000_000)

    private func suite() -> UserDefaults {
        UserDefaults(suiteName: "basa.tests.inbox.\(UUID().uuidString)")!
    }

    private func milliseconds(secondsAgo: Double) -> UInt64 {
        UInt64((now.timeIntervalSince1970 - secondsAgo) * 1000)
    }

    private func change(
        _ page: String, _ new: String?, ago: Double, writer: String = "claude", old: String? = "r0",
        kind: String = "applied", title: String? = nil
    ) -> AgentChange {
        AgentChange(
            pageID: page, title: title ?? page.capitalized, path: "\(page).md", timeMs: milliseconds(secondsAgo: ago),
            writer: writer, kind: kind, oldRevision: old, newRevision: new
        )
    }

    private func inbox(
        _ changes: [AgentChange], defaults: UserDefaults? = nil, root: String = "/tmp/basa-inbox-a"
    ) async -> (InboxModel, FakeVaultStore) {
        let store = FakeVaultStore()
        store.setAgentChanges(changes)
        let state = InboxReadState(root: URL(fileURLWithPath: root, isDirectory: true), defaults: defaults ?? suite())
        let fixedNow = now
        let model = InboxModel(store: store, readState: state, now: { fixedNow })
        await model.reload()
        return (model, store)
    }

    // MARK: Unread

    func testEveryChangeIsUnreadUntilItIsMarkedRead() async {
        let (model, _) = await inbox([change("a", "a1", ago: 60), change("a", "a2", ago: 30), change("b", "b1", ago: 10)])
        XCTAssertEqual(model.unreadCount, 3)

        model.markRead(model.changes.first { $0.newRevision == "a2" }!)
        XCTAssertEqual(model.unreadCount, 2)
        XCTAssertEqual(model.changes.filter { !model.isRead($0) }.compactMap(\.newRevision).sorted(), ["a1", "b1"])
    }

    func testMarkAllReadMovesTheMarkAndAChangeAfterItIsUnread() async {
        let earlier = [change("a", "a1", ago: 60), change("b", "b1", ago: 30)]
        let (model, store) = await inbox(earlier)
        model.markAllRead()
        XCTAssertEqual(model.unreadCount, 0)
        XCTAssertEqual(model.readMark, milliseconds(secondsAgo: 30))
        XCTAssertTrue(model.readKeys.isEmpty, "the mark makes the single keys redundant")

        store.setAgentChanges(earlier + [change("a", "a2", ago: 5)])
        await model.reload()
        XCTAssertEqual(model.unreadCount, 1)
        XCTAssertEqual(model.changes.first { !model.isRead($0) }?.newRevision, "a2")
    }

    func testAChangeAtOrBeforeTheMarkIsReadWhateverItsRevision() async {
        let (model, store) = await inbox([change("a", "a1", ago: 30)])
        model.markAllRead()
        // a change journaled with an older time than the mark (a clock step) does not come back as unread
        store.setAgentChanges([change("a", "a1", ago: 30), change("c", "c1", ago: 100)])
        await model.reload()
        XCTAssertEqual(model.unreadCount, 0)
    }

    func testReadStateIsKeptPerVault() async {
        let defaults = suite()
        let changes = [change("a", "a1", ago: 60), change("b", "b1", ago: 30)]
        let (first, _) = await inbox(changes, defaults: defaults, root: "/tmp/basa-inbox-a")
        first.markRead(first.changes.first { $0.pageID == "a" }!)

        let (again, _) = await inbox(changes, defaults: defaults, root: "/tmp/basa-inbox-a")
        XCTAssertEqual(again.unreadCount, 1, "the same vault reads what was marked")
        XCTAssertEqual(again.changes.first { !again.isRead($0) }?.pageID, "b")

        let (other, _) = await inbox(changes, defaults: defaults, root: "/tmp/basa-inbox-b")
        XCTAssertEqual(other.unreadCount, 2, "another vault starts unread")

        again.markAllRead()
        let (afterMark, _) = await inbox(changes, defaults: defaults, root: "/tmp/basa-inbox-a")
        XCTAssertEqual(afterMark.unreadCount, 0, "the mark is kept too")
        XCTAssertEqual(afterMark.readMark, milliseconds(secondsAgo: 30))
    }

    func testOnlyTheLastSevenDaysAreListed() async {
        let day = 24.0 * 3600
        let (model, _) = await inbox([change("old", "o1", ago: 8 * day), change("recent", "r1", ago: 6 * day)])
        XCTAssertEqual(model.changes.map(\.pageID), ["recent"])
    }

    // MARK: Order

    func testChangesAreListedNewestFirst() async {
        let (model, _) = await inbox([
            change("a", "a1", ago: 300), change("b", "b1", ago: 200), change("a", "a2", ago: 100),
            change("c", "c1", ago: 400), change("b", "b2", ago: 250),
        ])
        XCTAssertEqual(model.changes.compactMap(\.newRevision), ["a2", "b1", "b2", "a1", "c1"])
    }

    // MARK: Labels

    private func version(_ revision: String, ago: Double, writer: String, source: VersionSource, kind: String) -> PageVersion {
        PageVersion(revision: revision, timeMs: milliseconds(secondsAgo: ago), writer: writer, source: source, kind: kind)
    }

    private var sampleVersions: [PageVersion] {
        [
            version("v4", ago: 0, writer: "app", source: .current, kind: "applied"),
            version("v3", ago: 600, writer: "claude", source: .change, kind: "merged"),
            version("v2", ago: 1200, writer: "app", source: .change, kind: "applied"),
            version("v2", ago: 1200, writer: "app", source: .snapshot, kind: "snapshot"),
            version("v1", ago: 1800, writer: "app", source: .snapshot, kind: "snapshot"),
        ]
    }

    func testVersionsAreLabeledYouAgentOrSnapshotWithOneRowPerRevision() async {
        let store = FakeVaultStore()
        store.setVersions(sampleVersions, for: "basa")
        let model = VersionHistoryModel(store: store, pageID: "basa")
        await model.reload()

        XCTAssertEqual(model.versions.map(\.revision), ["v4", "v3", "v2", "v1"], "a repeated revision keeps its first entry")
        XCTAssertEqual(model.versions.map(\.writerLabel), ["You", "claude", "You", "Snapshot"])
        XCTAssertEqual(model.versions.map(\.kindLabel), ["Current version", "Merged", "Edited", "Snapshot"])
        XCTAssertEqual(model.selectedRevision, "v4", "the current version is selected first")
    }

    func testAPageWithOnlyItsCurrentVersionHasNoHistory() async {
        let store = FakeVaultStore()
        store.setVersions([version("v1", ago: 0, writer: "app", source: .current, kind: "applied")], for: "basa")
        let model = VersionHistoryModel(store: store, pageID: "basa")
        await model.reload()
        XCTAssertTrue(model.isLoaded)
        XCTAssertFalse(model.hasHistory)
    }

    func testTheDiffComparesWithThePreviousVersionOrTheCurrentFile() async {
        let store = FakeVaultStore()
        store.setVersions(sampleVersions, for: "basa")
        let scripted = PageDiff(
            frontmatter: [], hunks: [DiffHunk(oldStart: 1, newStart: 1, lines: [DiffLine(kind: .added, text: "new")])],
            identical: false
        )
        store.setDiff(scripted, of: "basa", from: "v2", to: "v3")
        let model = VersionHistoryModel(store: store, pageID: "basa")
        await model.reload()
        XCTAssertEqual(store.diffCalls.last, FakeVaultStore.DiffCall(pageID: "basa", from: "v3", to: nil),
                       "the current version against the one before it reads the file as it is")

        await model.select("v3")
        XCTAssertEqual(store.diffCalls.last, FakeVaultStore.DiffCall(pageID: "basa", from: "v2", to: "v3"))
        XCTAssertEqual(model.diffState, .loaded(scripted))

        await model.setComparison(.current)
        XCTAssertEqual(store.diffCalls.last, FakeVaultStore.DiffCall(pageID: "basa", from: "v3", to: nil))

        await model.select("v1")
        await model.setComparison(.previous)
        guard case .unavailable = model.diffState else { return XCTFail("the oldest version has nothing before it") }
    }

    // MARK: Restore

    func testRestoreWritesTheSelectedVersionAndClosesTheSheet() async {
        let store = FakeVaultStore()
        store.setVersions(sampleVersions, for: "basa")
        let model = VersionHistoryModel(store: store, pageID: "basa")
        await model.reload()
        await model.select("v3")

        model.requestRestore()
        XCTAssertTrue(model.confirmingRestore, "a restore asks first")
        await model.restore()
        XCTAssertEqual(store.restoreCalls, [FakeVaultStore.RestoreCall(pageID: "basa", revision: "v3")])
        XCTAssertTrue(model.didRestore)
        XCTAssertNil(model.restoreError)
        XCTAssertFalse(model.confirmingRestore)
    }

    func testTheCurrentVersionCannotBeRestored() async {
        let store = FakeVaultStore()
        store.setVersions(sampleVersions, for: "basa")
        let model = VersionHistoryModel(store: store, pageID: "basa")
        await model.reload()
        XCTAssertFalse(model.canRestore)
        model.requestRestore()
        XCTAssertFalse(model.confirmingRestore)
        await model.restore()
        XCTAssertTrue(store.restoreCalls.isEmpty)
    }

    func testARefusedRestoreShowsTheReasonAndKeepsTheSheet() async {
        let store = FakeVaultStore()
        store.setVersions(sampleVersions, for: "basa")
        store.restoreResult = .failure(.writeRefused(message: "the page is read-only"))
        let model = VersionHistoryModel(store: store, pageID: "basa")
        await model.reload()
        await model.select("v2")
        await model.restore()
        XCTAssertEqual(model.restoreError, "the page is read-only")
        XCTAssertFalse(model.didRestore)
    }

    // MARK: Revert

    func testRevertUndoesTheChangeAndMarksItRead() async {
        let target = change("a", "a2", ago: 30, old: "a1")
        let (model, store) = await inbox([target])
        model.requestRevert(target)
        XCTAssertEqual(model.pendingRevert, .change(target), "a revert asks first")

        await model.revert(target)
        XCTAssertEqual(store.revertCalls, [FakeVaultStore.RevertCall(pageID: "a", old: "a1", new: "a2")])
        XCTAssertNil(model.pendingRevert)
        XCTAssertTrue(model.state(for: target).isReverted)
        XCTAssertTrue(model.isRead(target))
        XCTAssertFalse(model.canRevert(target), "a reverted change is not reverted twice")
    }

    func testARefusedRevertShowsTheReasonBesideTheChange() async {
        let target = change("a", "a2", ago: 30, old: "a1")
        let (model, store) = await inbox([target])
        store.revertResult = .failure(.writeRefused(message: "the page changed in the same lines"))

        await model.revert(target)
        XCTAssertEqual(model.state(for: target).revertError, "the page changed in the same lines")
        XCTAssertFalse(model.state(for: target).isReverted)
        XCTAssertFalse(model.isRead(target))
        XCTAssertTrue(model.canRevert(target), "the user may try again")
    }

    func testADeletedPageCannotBeReverted() async {
        let deletion = change("a", nil, ago: 30, old: "a1", kind: "deleted")
        let (model, store) = await inbox([deletion])
        XCTAssertFalse(model.canRevert(deletion))
        model.requestRevert(deletion)
        XCTAssertNil(model.pendingRevert)
        await model.revert(deletion)
        XCTAssertTrue(store.revertCalls.isEmpty)
    }

    // MARK: Diffs in the Inbox

    func testUnfoldingAChangeReadsTheDiffFromItsOldToItsNewRevision() async {
        let edit = change("a", "a2", ago: 30, old: "a1")
        let creation = change("b", "b1", ago: 20, old: nil, kind: "created")
        let deletion = change("c", nil, ago: 10, old: "c1", kind: "deleted")
        let (model, store) = await inbox([edit, creation, deletion])

        await model.toggleExpanded(edit)
        XCTAssertEqual(store.diffCalls, [FakeVaultStore.DiffCall(pageID: "a", from: "a1", to: "a2")])
        XCTAssertEqual(model.state(for: edit).diff, .loaded(PageDiff(frontmatter: [], hunks: [], identical: true)))
        XCTAssertTrue(model.state(for: edit).isUnfolded)

        await model.toggleExpanded(edit)
        XCTAssertFalse(model.state(for: edit).isUnfolded)
        await model.toggleExpanded(edit)
        XCTAssertEqual(store.diffCalls.count, 1, "the diff is read once")

        let created = PageDiff(
            frontmatter: [], hunks: [DiffHunk(oldStart: 1, newStart: 1, lines: [DiffLine(kind: .added, text: "hello")])],
            identical: false
        )
        store.setDiff(created, of: "b", from: nil, to: "b1")
        await model.toggleExpanded(creation)
        XCTAssertEqual(store.diffCalls.last, FakeVaultStore.DiffCall(pageID: "b", from: nil, to: "b1"),
                       "a created page is compared with the empty file")
        XCTAssertEqual(model.state(for: creation).diff, .loaded(created))

        await model.toggleExpanded(deletion)
        guard case .unavailable? = model.state(for: deletion).diff else { return XCTFail("a deleted page has no new revision") }
        XCTAssertEqual(store.diffCalls.count, 2, "a deletion reads no diff")
    }

    // MARK: Diff layout

    func testTheDiffNumbersItsLinesAndCountsTheLinesBetweenHunks() {
        let first = DiffHunk(oldStart: 2, newStart: 2, lines: [
            DiffLine(kind: .context, text: "a"), DiffLine(kind: .removed, text: "b"), DiffLine(kind: .added, text: "B"),
            DiffLine(kind: .added, text: "B2"), DiffLine(kind: .context, text: "c"),
        ])
        let numbers = DiffView.numbered(first).map { [$0.old, $0.new] }
        XCTAssertEqual(numbers, [[2, 2], [3, nil], [nil, 3], [nil, 4], [4, 5]])

        // the first hunk shows old lines 2-4, so lines 5-9 lie between it and a hunk that starts at old line 10
        let second = DiffHunk(oldStart: 10, newStart: 11, lines: [DiffLine(kind: .context, text: "x")])
        XCTAssertEqual(DiffView.unchangedLines(between: first, and: second), 5)
    }

    func testTheInboxRouteKeepsItsKeyAndTitle() {
        XCTAssertEqual(Route(key: Route.inbox.key), .inbox)
        XCTAssertEqual(Route.inbox.title, "Inbox")
    }

    func testALongDiffIsCutAfterItsFirstLinesAndSaysHowManyWereLeftOut() {
        let hunk = DiffHunk(oldStart: 1, newStart: 1, lines: (0..<10).map { DiffLine(kind: .added, text: "line \($0)") })
        let tail = DiffHunk(oldStart: 30, newStart: 40, lines: [DiffLine(kind: .removed, text: "gone")])
        let diff = PageDiff(frontmatter: [FrontmatterChange(key: "status", old: "a", new: "b")], hunks: [hunk, tail], identical: false)

        let cut = diff.limited(to: 4)
        XCTAssertEqual(cut.diff.frontmatter.count, 1)
        XCTAssertEqual(cut.diff.hunks.map(\.lines.count), [3])
        XCTAssertEqual(cut.omitted, 8, "seven lines of the first hunk and the whole second one")
        XCTAssertEqual(diff.limited(to: 20).omitted, 0)
        XCTAssertEqual(diff.limited(to: 20).diff, diff)
    }

    // MARK: Days

    func testChangesAreGroupedByDayTheNewestDayFirst() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        let day: Double = 24 * 3600
        // the fixed "now" is 22:13 UTC, so 3 hours ago is still today and 23 hours ago is yesterday
        let days = InboxModel.byDay([
            change("a", "a1", ago: 3 * 3600), change("b", "b1", ago: 23 * 3600), change("c", "c1", ago: 100),
            change("d", "d1", ago: 3 * day),
        ], calendar: calendar)
        XCTAssertEqual(days.map { $0.changes.compactMap(\.newRevision) }, [["c1", "a1"], ["b1"], ["d1"]])
        XCTAssertEqual(days[0].title(now: now, calendar: calendar), "Today")
        XCTAssertEqual(days[1].title(now: now, calendar: calendar), "Yesterday")
        XCTAssertEqual(days[2].title(now: now, calendar: calendar), "Saturday, Nov 11")
    }

    // MARK: Keep, Revert and Undo

    func testUndoAfterKeepMakesTheChangeUnreadAgain() async {
        let target = change("a", "a2", ago: 30)
        let (model, _) = await inbox([target])
        model.keep(target)
        XCTAssertTrue(model.isRead(target))
        XCTAssertTrue(model.state(for: target).isKept)
        model.undoKeep(target)
        XCTAssertFalse(model.isRead(target))
        XCTAssertEqual(model.unreadCount, 1)
    }

    func testUndoAfterRevertPutsTheChangeBackByRevertingTheRevert() async {
        let target = change("a", "a2", ago: 30, old: "a1")
        let (model, store) = await inbox([target])
        store.setFileRevision("cur", for: "a")
        store.revertResult = .success("written")

        await model.revert(target)
        XCTAssertTrue(model.canUndoRevert(target))
        await model.undoRevert(target)
        XCTAssertEqual(store.revertCalls, [
            FakeVaultStore.RevertCall(pageID: "a", old: "a1", new: "a2"),
            FakeVaultStore.RevertCall(pageID: "a", old: "cur", new: "written"),
        ], "the second call undoes the first by a merge on the file as it is")
        XCTAssertFalse(model.state(for: target).isReverted)
        XCTAssertFalse(model.isRead(target))
        XCTAssertTrue(model.canRevert(target))
    }

    func testUndoAfterRevertKeepsAnEditThatLandedBeforeTheRevertRan() async {
        let target = change("a", "a2", ago: 30, old: "a1")
        let (model, store) = await inbox([target])
        // the page's last listed version is "b", but an edit made it "b+e" before the core reads the file for the revert
        store.setVersions([PageVersion(revision: "b", timeMs: 1, writer: "app", source: .current, kind: "applied")], for: "a")
        store.setFileRevision("b+e", for: "a")
        store.revertResult = .success("written")

        await model.revert(target)
        await model.undoRevert(target)
        XCTAssertEqual(store.revertCalls.last, FakeVaultStore.RevertCall(pageID: "a", old: "b+e", new: "written"),
                       "the undo goes back to the file the revert was built on, so the edit is not undone with it")
    }

    // MARK: Runs

    private var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        return calendar
    }

    func testChangesOfOneWriterWithinThirtyMinutesOfEachOtherAreOneRun() {
        // newest first: 10 min between the first two, exactly 30 between the second and third, 30 min and 1 s to the fourth
        let runs = InboxRun.group([
            change("a", "a1", ago: 100), change("b", "b1", ago: 700), change("c", "c1", ago: 2500),
            change("d", "d1", ago: 4301),
        ])
        XCTAssertEqual(runs.map { $0.changes.compactMap(\.newRevision) }, [["a1", "b1", "c1"], ["d1"]])
        XCTAssertEqual(runs[0].id, "a.a1", "a run is named by its newest change")
    }

    func testTheGapIsMeasuredFromTheNeighbouringChangeNotFromTheStartOfTheRun() {
        // 25 minutes apart each: the run covers 75 minutes
        let runs = InboxRun.group([
            change("a", "a1", ago: 0), change("b", "b1", ago: 1500), change("c", "c1", ago: 3000), change("d", "d1", ago: 4500),
        ])
        XCTAssertEqual(runs.count, 1)
    }

    func testAnotherWriterEndsTheRunEvenWithinTheGap() {
        let runs = InboxRun.group([
            change("a", "a1", ago: 60, writer: "claude"), change("b", "b1", ago: 120, writer: "claude"),
            change("c", "c1", ago: 180, writer: "omp"), change("d", "d1", ago: 240, writer: "claude"),
        ])
        XCTAssertEqual(runs.map { $0.changes.compactMap(\.newRevision) }, [["a1", "b1"], ["c1"], ["d1"]])
        XCTAssertEqual(runs.map(\.writer), ["claude", "omp", "claude"])
    }

    func testARunDoesNotCrossMidnight() {
        // the fixed "now" is 22:13:20 UTC: 22 h 13 min 20 s ago is midnight, so these two are a minute apart but a day apart
        let midnight = 22.0 * 3600 + 13 * 60 + 20
        let days = InboxModel.byDay([change("a", "a1", ago: midnight - 20), change("b", "b1", ago: midnight + 40)], calendar: utc)
        let items = InboxItem.flatten(days)
        XCTAssertEqual(days.count, 2)
        XCTAssertEqual(items.count, 4, "two day headings and two rows: no header joins them")
        guard case .row(let first) = items[1], case .row(let second) = items[3] else { return XCTFail("rows follow each heading") }
        XCTAssertEqual([first.position, second.position], [.single, .single])
    }

    func testAChangeAloneIsOneRowThatNamesItsWriter() {
        let items = InboxItem.flatten(InboxModel.byDay([change("a", "a1", ago: 60)], calendar: utc))
        XCTAssertEqual(items.count, 2)
        guard case .day(let heading) = items[0], case .row(let row) = items[1] else { return XCTFail("a heading and a row") }
        XCTAssertEqual(heading.count, 1)
        XCTAssertTrue(heading.isFirst)
        XCTAssertEqual(row.position, .single)
        XCTAssertFalse(row.inRun, "the row names the writer itself")
    }

    func testARunIsAHeaderOverItsRowsAndTheLastRowEndsTheBlock() {
        let changes = [change("a", "a1", ago: 60), change("b", "b1", ago: 120, kind: "created"), change("c", "c1", ago: 180)]
        let items = InboxItem.flatten(InboxModel.byDay(changes, calendar: utc))
        XCTAssertEqual(items.count, 5)
        guard case .runHeader(let run) = items[1] else { return XCTFail("the header follows the day") }
        XCTAssertEqual(run.headline, "claude changed 3 pages", "the kinds differ")
        let rows = items.dropFirst(2).compactMap { item -> InboxRow? in if case .row(let row) = item { row } else { nil } }
        XCTAssertEqual(rows.map(\.position), [.middle, .middle, .last])
        XCTAssertTrue(rows.allSatisfy(\.inRun))
        XCTAssertEqual(Set(items.map(\.id)).count, items.count, "every item has its own identity")
    }

    func testTheHeadlineNamesTheKindThePagesAndTheWriter() {
        let edits = InboxRun(changes: [change("a", "a1", ago: 60, writer: "omp"), change("b", "b1", ago: 120, writer: "omp")])
        XCTAssertEqual(edits.headline, "omp edited 2 pages")
        let merges = InboxRun(changes: [change("a", "a1", ago: 60, kind: "merged"), change("b", "b1", ago: 120, kind: "merged")])
        XCTAssertEqual(merges.headline, "claude merged 2 pages")
        let repeats = InboxRun(changes: [change("a", "a2", ago: 60), change("a", "a1", ago: 120)])
        XCTAssertEqual(repeats.headline, "claude made 2 changes", "one page twice is not two pages")
    }

    func testKeepAllOnARunKeepsItsChangesAndNoOthers() async {
        let inRun = [change("a", "a1", ago: 60), change("b", "b1", ago: 120)]
        let other = change("c", "c1", ago: 400, writer: "omp")
        let (model, _) = await inbox(inRun + [other])
        XCTAssertEqual(model.unreadCount, 3)
        model.keep(InboxRun(changes: inRun))
        XCTAssertEqual(model.unreadCount, 1)
        XCTAssertTrue(inRun.allSatisfy { model.isRead($0) && model.state(for: $0).isKept })
        XCTAssertFalse(model.isRead(other))
        model.undoKeep(inRun[0])
        XCTAssertEqual(model.unreadCount, 2)
        XCTAssertFalse(model.state(for: inRun[0]).isRead)
    }

    func testRevertAllGoesNewestFirstAndStopsAtTheFirstRefusal() async {
        // a is the oldest and c the newest; the core refuses b
        let changes = [change("a", "a1", ago: 300, old: "a0"), change("b", "b1", ago: 200, old: "b0"), change("c", "c1", ago: 100, old: "c0")]
        let (model, store) = await inbox(changes)
        store.revertRefusals["b"] = .writeRefused(message: "the page changed in the same lines")
        let run = InboxRun(changes: changes.reversed())

        model.requestRevert(run)
        XCTAssertEqual(model.pendingRevert, .run(run), "a revert of a run asks first")
        XCTAssertTrue(store.revertCalls.isEmpty)

        await model.revert(run)
        XCTAssertNil(model.pendingRevert)
        XCTAssertEqual(store.revertCalls, [
            FakeVaultStore.RevertCall(pageID: "c", old: "c0", new: "c1"),
            FakeVaultStore.RevertCall(pageID: "b", old: "b0", new: "b1"),
        ], "the run stops at the refusal: a is not tried")
        XCTAssertTrue(model.state(for: changes[2]).isReverted)
        XCTAssertFalse(model.state(for: changes[1]).isReverted)
        XCTAssertEqual(model.state(for: changes[1]).revertError, "the page changed in the same lines", "the reason is on the refused change")
        XCTAssertNil(model.state(for: changes[0]).revertError)
        XCTAssertFalse(model.state(for: changes[0]).isReverted)
        XCTAssertTrue(model.canRevert(changes[1]), "the user may try again")
    }

    func testRevertAllSkipsWhatCannotBeRevertedAndWhatIsAlreadyReverted() async {
        let done = change("a", "a2", ago: 100, old: "a1")
        let deleted = change("b", nil, ago: 200, old: "b1", kind: "deleted")
        let todo = change("c", "c1", ago: 300, old: "c0")
        let (model, store) = await inbox([done, deleted, todo])
        await model.revert(done)
        let run = InboxRun(changes: [done, deleted, todo])

        await model.revert(run)
        XCTAssertEqual(store.revertCalls.map(\.pageID), ["a", "c"], "a was reverted before, b has no revision to undo")
        XCTAssertTrue(model.state(for: todo).isReverted)
        XCTAssertTrue(model.isRead(todo))

        model.requestRevert(run)
        XCTAssertNil(model.pendingRevert, "nothing is left to revert")
    }

    // MARK: Cost

    /// Set by an observation's change handler, which runs outside the test's isolation.
    private final class Fired: @unchecked Sendable { var value = false }

    func testAReloadThatFindsTheSameChangesChangesNothingTheViewsObserve() async {
        let (model, _) = await inbox([change("a", "a1", ago: 60), change("b", "b1", ago: 120)])
        let fired = Fired()
        withObservationTracking {
            _ = model.fetched
            _ = model.changes
            _ = model.items
            _ = model.unreadCount
            _ = model.isLoaded
        } onChange: { fired.value = true }
        await model.reload()
        XCTAssertFalse(fired.value)
    }

    func testKeepingOneChangeLeavesTheStateOfTheOthersAlone() async {
        let first = change("a", "a1", ago: 60)
        let second = change("b", "b1", ago: 120)
        let (model, _) = await inbox([first, second])
        let other = model.state(for: second)
        let fired = Fired()
        withObservationTracking {
            _ = other.isRead
            _ = other.isKept
            _ = other.isUnfolded
            _ = other.diff
            _ = other.revertError
        } onChange: { fired.value = true }
        model.keep(first)
        await model.toggleExpanded(first)
        XCTAssertFalse(fired.value, "a row reads only its own change's state")
        XCTAssertTrue(model.state(for: first).isKept)
    }

    func testTheLineCountsComeWithTheLoadedDiff() async {
        let target = change("a", "a2", ago: 60, old: "a1")
        let (model, store) = await inbox([target])
        let lines = [DiffLine(kind: .removed, text: "x"), DiffLine(kind: .added, text: "y"), DiffLine(kind: .added, text: "z"),
                     DiffLine(kind: .context, text: "same")]
        store.setDiff(PageDiff(frontmatter: [], hunks: [DiffHunk(oldStart: 1, newStart: 1, lines: lines)], identical: false),
                      of: "a", from: "a1", to: "a2")
        XCTAssertNil(model.state(for: target).lineCounts)
        XCTAssertTrue(store.diffCalls.isEmpty, "nothing is read until a row asks")
        await model.loadDiff(target)
        XCTAssertEqual(model.state(for: target).lineCounts, InboxLineCounts(added: 2, removed: 1))
        XCTAssertFalse(model.state(for: target).isUnfolded, "the counts need the diff, not an unfolded row")
    }

    // MARK: Clear Inbox

    private func stateFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("basa-inbox-state-\(UUID().uuidString)")
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }

    private func clearingInbox(
        _ changes: [AgentChange], folder: URL, defaults: UserDefaults? = nil
    ) async -> (InboxModel, FakeVaultStore) {
        let store = FakeVaultStore()
        store.setAgentChanges(changes)
        let state = InboxReadState(root: URL(fileURLWithPath: "/tmp/basa-inbox-clear", isDirectory: true), defaults: defaults ?? suite())
        let fixedNow = now
        let model = InboxModel(store: store, readState: state, clearedState: InboxClearedState(directory: folder), now: { fixedNow })
        await model.reload()
        return (model, store)
    }

    private var reviewedAndNot: [AgentChange] {
        [change("a", "a1", ago: 300), change("b", "b1", ago: 200), change("c", "c1", ago: 100, old: "c0")]
    }

    func testClearInboxRemovesTheReviewedChangesAsksAboutTheRestAndRecordsThemInTheStateFolder() async throws {
        let folder = try stateFolder()
        let (model, store) = await clearingInbox(reviewedAndNot, folder: folder)
        let read = model.changes.first { $0.pageID == "a" }!
        let reverted = model.changes.first { $0.pageID == "c" }!
        model.keep(read)
        await model.revert(reverted)
        let pagesBefore = (store.revertCalls, store.restoreCalls, store.executedRequests)

        model.requestClear()
        XCTAssertTrue(model.confirmingClear, "b is unreviewed, so the Inbox asks")
        XCTAssertEqual(model.changes.count, 3, "nothing leaves before the answer")

        model.clear(includingUnreviewed: false)
        XCTAssertFalse(model.confirmingClear)
        XCTAssertEqual(model.changes.map(\.pageID), ["b"])
        XCTAssertEqual(model.clearToast?.count, 2)

        // the ids are in the state folder, not in the vault's pages
        let file = folder.appendingPathComponent("inbox-cleared.json")
        let entries = try InboxClearedState(directory: folder).load()
        XCTAssertEqual(Set(entries.map(\.id)), Set([read.id, reverted.id]))
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path))
        // no page was reverted again, restored or written by the clear
        XCTAssertEqual(store.revertCalls, pagesBefore.0)
        XCTAssertEqual(store.restoreCalls, pagesBefore.1)
        XCTAssertEqual(store.executedRequests, pagesBefore.2)

        // a new session of the same vault still hides them
        let (again, _) = await clearingInbox(reviewedAndNot, folder: folder)
        XCTAssertEqual(again.changes.map(\.pageID), ["b"])
    }

    func testUndoClearListsTheChangesAgainAndRewritesTheStateFolder() async throws {
        let folder = try stateFolder()
        let (model, _) = await clearingInbox(reviewedAndNot, folder: folder)
        model.markAllRead()
        model.requestClear()
        XCTAssertFalse(model.confirmingClear, "everything is reviewed, so there is nothing to ask")
        XCTAssertTrue(model.changes.isEmpty)
        XCTAssertEqual(try InboxClearedState(directory: folder).load().count, 3)

        model.undoClear()
        XCTAssertEqual(model.changes.count, 3)
        XCTAssertNil(model.clearToast)
        XCTAssertEqual(try InboxClearedState(directory: folder).load(), [])
        let (again, _) = await clearingInbox(reviewedAndNot, folder: folder)
        XCTAssertEqual(again.changes.count, 3, "an undone clear stays undone after a relaunch")
    }

    func testClearingTheUnreviewedToo() async throws {
        let folder = try stateFolder()
        let (model, _) = await clearingInbox(reviewedAndNot, folder: folder)
        model.keep(model.changes.first { $0.pageID == "a" }!)
        model.requestClear()
        model.clear(includingUnreviewed: true)
        XCTAssertTrue(model.changes.isEmpty)
        XCTAssertEqual(model.unreadCount, 0, "a cleared change is not counted as unread")
        XCTAssertEqual(model.clearToast?.count, 3)
    }

    func testAClearThatCannotBeRecordedLeavesTheInboxAsItWasAndSaysWhy() async throws {
        // a state folder that cannot be written to
        let folder = try stateFolder()
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: folder.path)
        addTeardownBlock { try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: folder.path) }
        let (model, _) = await clearingInbox(reviewedAndNot, folder: folder)
        XCTAssertNil(model.clearError, "reading an empty folder is no error")
        model.markAllRead()
        model.clear(includingUnreviewed: false)
        XCTAssertEqual(model.changes.count, 3)
        XCTAssertNil(model.clearToast)
        XCTAssertNotNil(model.clearError)
    }

    func testAClearedEntryWhoseChangeLeftTheWindowIsForgotten() async throws {
        let folder = try stateFolder()
        let day: Double = 24 * 3600
        let old = change("old", "o1", ago: 8 * day)
        let recent = change("recent", "r1", ago: 100)
        let state = InboxClearedState(directory: folder)
        try state.save([
            .init(id: old.id, changeMs: old.timeMs, clearedMs: 1), .init(id: recent.id, changeMs: recent.timeMs, clearedMs: 2),
        ])
        let (model, _) = await clearingInbox([recent, change("b", "b1", ago: 50)], folder: folder)
        XCTAssertEqual(model.changes.map(\.pageID), ["b"])
        XCTAssertNil(model.cleared[old.id], "the entry of a change older than seven days is dropped")
        XCTAssertNotNil(model.cleared[recent.id])
    }

    func testAnUnreadableClearedFileIsReportedAndNothingIsHidden() async throws {
        let folder = try stateFolder()
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data("not json".utf8).write(to: folder.appendingPathComponent("inbox-cleared.json"))
        let (model, _) = await clearingInbox(reviewedAndNot, folder: folder)
        XCTAssertEqual(model.changes.count, 3)
        XCTAssertNotNil(model.clearError)
    }
}
