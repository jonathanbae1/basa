import SwiftUI
import XCTest
@testable import Basa

/// The models behind the Tasks, Tags and Trash routes: the filters and grouping, the optimistic toggle
/// and its revert, the tag order, and the Trash's labels and confirmation.
@MainActor
final class CollectionModelsTests: XCTestCase {
    private func task(
        _ page: String, _ index: Int, _ text: String, checked: Bool, title: String? = nil, tags: [String] = []
    ) -> TaskItem {
        TaskItem(pageID: page, pageTitle: title ?? page.capitalized, pageIcon: nil, index: index, text: text, checked: checked, ownTags: tags)
    }

    private lazy var sample = [
        task("a", 0, "write", checked: false),
        task("a", 1, "send", checked: true),
        task("b", 0, "call", checked: true),
        task("c", 0, "plan", checked: false),
        task("c", 1, "book", checked: false),
    ]

    private let accepted = #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#
    private let refused = #"{"type":"commandResult","commandId":"x","ok":false,"error":"the page changed on disk"}"#

    private func tasksModel(reply: String) -> (TasksModel, FakeVaultStore) {
        let store = FakeVaultStore(tasks: sample)
        store.commandResult = reply
        return (TasksModel(store: store, commands: PageCommands(store: store)), store)
    }

    // MARK: Tasks

    func testFiltersGroupTasksByPageInTheOrderOfTheCore() {
        let open = TasksModel.grouped(of: sample, filter: .open)
        XCTAssertEqual(open.map(\.pageID), ["a", "c"])
        XCTAssertEqual(open.map { $0.tasks.map(\.text) }, [["write"], ["plan", "book"]])

        let done = TasksModel.grouped(of: sample, filter: .done)
        XCTAssertEqual(done.map(\.pageID), ["a", "b"])
        XCTAssertEqual(done.map { $0.tasks.map(\.text) }, [["send"], ["call"]])

        let all = TasksModel.grouped(of: sample, filter: .all)
        XCTAssertEqual(all.map(\.pageID), ["a", "b", "c"])
        XCTAssertEqual(all.first?.tasks.map(\.index), [0, 1])
        XCTAssertEqual(all.first?.title, "A")
    }

    private func utcCalendar() -> Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        return calendar
    }

    private func dated(_ page: String, _ index: Int, due: String?, checked: Bool = false, tags: [String] = []) -> TaskItem {
        TaskItem(pageID: page, pageTitle: page.capitalized, pageIcon: nil, index: index, text: "t\(index)", checked: checked,
                 due: due, ownTags: tags)
    }

    func testTheDueFilterListsOpenTasksWithADate() {
        let tasks = [dated("a", 0, due: "2026-11-14"), dated("a", 1, due: nil), dated("a", 2, due: "2026-11-15", checked: true)]
        XCTAssertEqual(TasksModel.grouped(of: tasks, filter: .due).flatMap { $0.tasks.map(\.index) }, [0])
        XCTAssertEqual(TaskFilter.allCases.map(\.rawValue), ["Open", "Due", "Done", "All"])
    }

    func testGroupingByDueDateOrdersTheSpansAndCountsEachSpansProgress() throws {
        let calendar = utcCalendar()
        let now = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 11, day: 14, hour: 12)))
        let tasks = [
            dated("a", 0, due: nil), dated("a", 1, due: "2026-11-14"), dated("b", 0, due: "2026-11-10"),
            dated("b", 1, due: "2026-11-14", checked: true), dated("c", 0, due: "2026-11-16"), dated("c", 1, due: "2026-12-30"),
            dated("c", 2, due: "2026-11-15"),
        ]
        let groups = TasksModel.grouped(of: tasks, filter: .open, by: .due, now: now, calendar: calendar)
        XCTAssertEqual(groups.map(\.title), ["Overdue", "Today", "Tomorrow", "This week", "Later", "No date"])
        let today = try XCTUnwrap(groups.first { $0.title == "Today" })
        XCTAssertEqual(today.tasks.map(\.id), ["a:1"], "the done task is not listed")
        XCTAssertEqual(today.progress, TaskProgress(done: 1, total: 2), "the meter counts the done one too")
        XCTAssertNil(today.pageID, "a due span is no page")
    }

    func testGroupingByTagListsATaskOnceUnderItsFirstOwnTagAndUntaggedLast() {
        let tasks = [
            dated("a", 0, due: nil, tags: ["work", "home"]), dated("a", 1, due: nil), dated("b", 0, due: nil, tags: ["work"]),
        ]
        let groups = TasksModel.grouped(of: tasks, filter: .open, by: .tag)
        XCTAssertEqual(groups.map(\.title), ["#work", "No tag"])
        XCTAssertEqual(groups.map { $0.tasks.map(\.id) }, [["a:0", "b:0"], ["a:1"]])
    }

    /// A page with `tags: [basa, local-ai]` and tasks that carry no tag of their own.
    private func pageTaggedTasks() -> [TaskItem] {
        func item(_ page: String, _ index: Int, own: [String] = [], page tags: [String]) -> TaskItem {
            TaskItem(pageID: page, pageTitle: page.capitalized, pageIcon: nil, index: index, text: "t\(page)\(index)",
                     checked: false, ownTags: own, pageTags: tags)
        }
        return [
            item("a", 0, page: ["basa", "local-ai"]), item("a", 1, page: ["basa", "local-ai"]),
            item("a", 2, own: ["urgent", "basa"], page: ["basa", "local-ai"]), item("b", 0, page: []),
        ]
    }

    func testAPageWithTwoTagsAndTasksWithoutOwnTagsGroupsAndCountsEachTaskOnce() {
        let tasks = pageTaggedTasks()
        let groups = TasksModel.grouped(of: tasks, filter: .open, by: .tag)
        XCTAssertEqual(groups.map(\.title), ["#basa #local-ai", "#urgent", "No tag"], "one heading for the page's whole tag set")
        XCTAssertEqual(groups.map { $0.tasks.map(\.id) }, [["a:0", "a:1"], ["a:2"], ["b:0"]])
        XCTAssertEqual(groups.reduce(0) { $0 + $1.tasks.count }, tasks.count, "every task is listed once")
        XCTAssertEqual(groups.map(\.progress.total), [2, 1, 1], "so is every task of the meters")
    }

    func testTagChipsCountOnlyTheTagsWrittenOnTheTasks() {
        let counts = TasksModel.tagCounts(of: pageTaggedTasks())
        XCTAssertEqual(counts.map(\.tag), ["basa", "urgent"], "the page's tags are no chips")
        XCTAssertEqual(counts.map(\.count), [1, 1])
    }

    func testTheTagFilterMatchesOwnTagsOnlyAndAPageGroupKeepsItsPageTagsOnce() {
        let tasks = pageTaggedTasks()
        let filtered = TasksModel.grouped(of: tasks, filter: .open, tag: "basa").flatMap { $0.tasks.map(\.id) }
        XCTAssertEqual(filtered, ["a:2"], "the chip's count and the rows it leaves agree")
        let pages = TasksModel.grouped(of: tasks, filter: .open, by: .page)
        XCTAssertEqual(pages.map(\.pageTags), [["basa", "local-ai"], []])
    }

    func testARowShowsOnlyItsOwnTags() {
        let tasks = pageTaggedTasks()
        XCTAssertEqual(TaskMetaLayout.forTasks(Array(tasks[..<2])), PlatformMetrics.isTouch ? .stacked : .columns(tags: false, due: false),
                       "tasks that carry only their page's tags get no tag column")
        XCTAssertEqual(TaskMetaLayout.forTasks(tasks), PlatformMetrics.isTouch ? .stacked : .columns(tags: true, due: false))
        let item = TaskItem(pageID: "a", pageTitle: "A", pageIcon: nil, index: 0, text: "ship #basa", checked: false,
                            ownTags: [], pageTags: ["basa"])
        XCTAssertEqual(item.displayText, "ship #basa", "a page tag is no chip of the row, so the text keeps what it says")
    }

    func testTheGroupingIsKeptPerVaultAsUIState() {
        let suite = UserDefaults(suiteName: "basa.tests.grouping.\(UUID().uuidString)")!
        let store = FakeVaultStore(tasks: sample)
        let first = TasksModel(store: store, commands: PageCommands(store: store), defaults: suite,
                               root: URL(fileURLWithPath: "/tmp/basa-grouping-a", isDirectory: true))
        XCTAssertEqual(first.grouping, .page)
        first.grouping = .due
        let again = TasksModel(store: store, commands: PageCommands(store: store), defaults: suite,
                               root: URL(fileURLWithPath: "/tmp/basa-grouping-a", isDirectory: true))
        XCTAssertEqual(again.grouping, .due)
        let other = TasksModel(store: store, commands: PageCommands(store: store), defaults: suite,
                               root: URL(fileURLWithPath: "/tmp/basa-grouping-b", isDirectory: true))
        XCTAssertEqual(other.grouping, .page)
    }

    func testDueCountsSplitTheWeekFromTheOverdue() async throws {
        let calendar = utcCalendar()
        let now = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 11, day: 14, hour: 12)))
        let store = FakeVaultStore(tasks: [
            dated("a", 0, due: "2026-11-14"), dated("a", 1, due: "2026-11-20"), dated("a", 2, due: "2026-11-21"),
            dated("a", 3, due: "2026-11-01"), dated("a", 4, due: "2026-11-15", checked: true), dated("a", 5, due: nil),
        ])
        let model = TasksModel(store: store, commands: PageCommands(store: store))
        await model.reload()
        let counts = model.dueCounts(now: now, calendar: calendar)
        XCTAssertEqual(counts.thisWeek, 2, "today and the sixth day after count; the seventh does not")
        XCTAssertEqual(counts.overdue, 1)
    }

    func testARowDrawsWithoutTheTrailingTagsItsChipsShow() {
        func shown(_ text: String, tags: [String]) -> String {
            TaskItem(pageID: "p", pageTitle: "P", pageIcon: nil, index: 0, text: text, checked: false, ownTags: tags).displayText
        }
        XCTAssertEqual(shown("Prepare the interview #jobs", tags: ["jobs"]), "Prepare the interview")
        XCTAssertEqual(shown("Call Ann #Work  #home ", tags: ["work", "home"]), "Call Ann", "several trailing tags, any case")
        XCTAssertEqual(shown("Plan #jobs search now", tags: ["jobs"]), "Plan #jobs search now", "an inline tag stays")
        XCTAssertEqual(shown("Plan the week #jobs #later", tags: ["jobs"]), "Plan the week #jobs #later",
                       "a trailing word that is no chip stops the cut")
        XCTAssertEqual(shown("#jobs", tags: ["jobs"]), "#jobs", "a text that is only a tag is kept whole")
        XCTAssertEqual(shown("Plan #jobs", tags: []), "Plan #jobs", "without a chip nothing is left out")
        XCTAssertEqual(shown("Review #area/ops", tags: ["area/ops"]), "Review")
    }

    func testAPinnedTaskStaysListedWhateverTheFilterSays() {
        let groups = TasksModel.grouped(of: sample, filter: .open, keeping: ["b:0"])
        XCTAssertEqual(groups.map(\.pageID), ["a", "b", "c"])
        XCTAssertEqual(groups[1].tasks.map(\.text), ["call"])
    }

    func testTheModelCountsAndLimitsOpenTasks() async {
        let (model, _) = tasksModel(reply: accepted)
        XCTAssertFalse(model.isLoaded)
        await model.reload()
        XCTAssertTrue(model.isLoaded)
        XCTAssertEqual(model.openCount, 3)
        XCTAssertEqual(model.doneCount, 2)
        XCTAssertEqual(model.openTasks(limit: 2).map(\.text), ["write", "plan"])
    }

    func testCheckingATaskChangesTheRowAndSendsTheCommand() async throws {
        let (model, store) = tasksModel(reply: accepted)
        await model.reload()
        let write = try XCTUnwrap(model.items.first { $0.id == "a:0" })

        await model.toggle(write)
        XCTAssertTrue(try XCTUnwrap(model.items.first { $0.id == "a:0" }).checked)
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(model.openCount, 2)
        // the row stays listed under the Open filter until the filter changes
        XCTAssertEqual(model.groups.first?.tasks.map(\.text), ["write"])
        model.filter = .done
        model.filter = .open
        XCTAssertEqual(model.groups.map(\.pageID), ["c"])

        let request = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(try XCTUnwrap(store.executedRequests.last).utf8)) as? [String: Any])
        let command = try XCTUnwrap((request["commands"] as? [[String: Any]])?.first)
        XCTAssertEqual(command["type"] as? String, "task.setChecked")
        XCTAssertEqual(command["pageId"] as? String, "a")
        XCTAssertEqual(command["index"] as? Int, 0)
        XCTAssertEqual(command["checked"] as? Bool, true)
    }

    func testARefusedToggleRevertsTheRowAndShowsTheMessage() async throws {
        let (model, _) = tasksModel(reply: refused)
        await model.reload()
        let send = try XCTUnwrap(model.items.first { $0.id == "a:1" })
        XCTAssertTrue(send.checked)

        await model.toggle(send)
        XCTAssertTrue(try XCTUnwrap(model.items.first { $0.id == "a:1" }).checked, "the row must go back")
        XCTAssertEqual(model.errorMessage, VaultStoreError.writeRefused(message: "the page changed on disk").localizedDescription)
        XCTAssertEqual(TasksModel.grouped(of: model.items, filter: .open).count, 2)
        XCTAssertFalse(model.groups.contains { $0.tasks.contains { $0.id == "a:1" } }, "a reverted row is no longer pinned")
    }

    func testDueDateSurvivesReloadAndToggle() async throws {
        let dated = TaskItem(pageID: "a", pageTitle: "A", pageIcon: nil, index: 0, text: "write",
                             checked: false, due: "2026-11-14")
        let store = FakeVaultStore(tasks: [dated])
        store.commandResult = accepted
        let model = TasksModel(store: store, commands: PageCommands(store: store))
        await model.reload()
        XCTAssertEqual(model.items.first?.due, dated.due)
        await model.toggle(try XCTUnwrap(model.items.first))
        XCTAssertTrue(try XCTUnwrap(model.items.first).checked)
        XCTAssertEqual(model.items.first?.due, dated.due)
    }

    func testDueLabelsAndCompletedTaskColor() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        let now = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 11, day: 14, hour: 12)))
        let today = try XCTUnwrap(TaskRow.dueLabel("2026-11-14", now: now, calendar: calendar))
        XCTAssertEqual(today.text, "Today")
        XCTAssertFalse(today.overdue)
        let tomorrow = try XCTUnwrap(TaskRow.dueLabel("2026-11-15", now: now, calendar: calendar))
        XCTAssertEqual(tomorrow.text, "Tomorrow")
        XCTAssertFalse(tomorrow.overdue)
        let yesterday = try XCTUnwrap(TaskRow.dueLabel("2026-11-13", now: now, calendar: calendar))
        XCTAssertTrue(yesterday.overdue)
        XCTAssertEqual(TaskRow.dueColor(overdue: yesterday.overdue, today: false, checked: false), Color.orange)
        XCTAssertEqual(TaskRow.dueColor(overdue: yesterday.overdue, today: false, checked: true), Color.secondary)
        XCTAssertEqual(TaskRow.dueColor(overdue: today.overdue, today: today.today, checked: false), Color.orange,
                       "today is in the warning colour")
        XCTAssertEqual(TaskRow.dueColor(overdue: tomorrow.overdue, today: tomorrow.today, checked: false), Color.secondary)
        let nextYear = try XCTUnwrap(TaskRow.dueLabel("2027-01-03", now: now, calendar: calendar))
        XCTAssertTrue(nextYear.text.contains("2027"))
        XCTAssertFalse(nextYear.overdue)
        XCTAssertNil(TaskRow.dueLabel("2026-02-30", now: now, calendar: calendar))
        XCTAssertNil(TaskRow.dueLabel("not a date", now: now, calendar: calendar))
    }

    // MARK: Task categories

    private lazy var tagged = [
        task("a", 0, "ship", checked: false, tags: ["project/basa", "urgent"]),
        task("a", 1, "plan", checked: true, tags: ["project"]),
        task("b", 0, "paint", checked: false, tags: ["home", "project/basa/ui"]),
        task("b", 1, "nap", checked: false),
    ]

    func testATagAlsoMatchesTheTagsNestedUnderIt() {
        func texts(_ tag: String?) -> [String] {
            TasksModel.grouped(of: tagged, filter: .all, tag: tag).flatMap { $0.tasks.map(\.text) }
        }
        XCTAssertEqual(texts("project"), ["ship", "plan", "paint"])
        XCTAssertEqual(texts("project/basa"), ["ship", "paint"])
        XCTAssertEqual(texts("project/basa/ui"), ["paint"])
        XCTAssertEqual(texts("urgent"), ["ship"])
        XCTAssertEqual(texts("proj"), [], "a tag is matched by whole names, not by a prefix of its text")
        XCTAssertEqual(texts(nil), ["ship", "plan", "paint", "nap"])
        // the status filter still applies under a tag
        XCTAssertEqual(TasksModel.grouped(of: tagged, filter: .open, tag: "project").flatMap { $0.tasks.map(\.text) }, ["ship", "paint"])
    }

    func testTagCountsIncludeParentsAndCountEachTaskOnce() {
        let counts = TasksModel.tagCounts(of: tagged)
        XCTAssertEqual(counts.map(\.tag), ["home", "project", "project/basa", "project/basa/ui", "urgent"])
        XCTAssertEqual(counts.map(\.count), [1, 3, 2, 1, 1])

        let both = [task("a", 0, "x", checked: false, tags: ["project", "project/basa"])]
        XCTAssertEqual(TasksModel.tagCounts(of: both).map(\.count), [1, 1], "a task with a tag and its child counts once under each")
    }

    func testTheChosenTagIsListedEvenWhenNoShownTaskCarriesIt() {
        let counts = TasksModel.tagCounts(of: tagged, selected: "archive")
        XCTAssertEqual(counts.first, TaskTagCount(tag: "archive", count: 0))
    }

    func testTheBarKeepsNameOrderWhenCountsChange() {
        let tags = ["Work", "travel", "project-x", "project/basa", "project"]
        let before = tags.map { task("a", 0, $0, checked: false, tags: [$0]) }
        let order = ["project", "project/basa", "project-x", "travel", "Work"]
        XCTAssertEqual(TasksModel.tagCounts(of: before).map(\.tag), order, "case-insensitive, a nested tag right after its parent")

        // checking tasks of "Work" and "travel" changes what the counts are, not where the chips sit
        let more = before + [task("b", 0, "again", checked: false, tags: ["travel"]), task("b", 1, "and again", checked: false, tags: ["travel"])]
        let after = TasksModel.tagCounts(of: more)
        XCTAssertEqual(after.map(\.tag), order)
        XCTAssertEqual(after.first { $0.tag == "travel" }?.count, 3)
    }

    func testTheModelCountsTheTagsOfTheListedTasksAndNarrowsToTheChosenOne() async {
        let store = FakeVaultStore(tasks: tagged)
        let model = TasksModel(store: store, commands: PageCommands(store: store), defaults: UserDefaults(suiteName: "basa.tests.\(UUID())")!)
        await model.reload()

        // Open lists ship, paint and nap: "plan" is done, so its tag does not count
        XCTAssertEqual(model.listedCount, 3)
        XCTAssertEqual(model.tagCounts.first { $0.tag == "project" }?.count, 2)

        model.selectedTag = "project/basa"
        XCTAssertEqual(model.groups.flatMap { $0.tasks.map(\.text) }, ["ship", "paint"])
        XCTAssertEqual(model.listedCount, 3, "the All chip counts the tasks before the tag narrows them")

        model.filter = .done
        XCTAssertEqual(model.groups.count, 0)
        XCTAssertTrue(model.tagCounts.contains(TaskTagCount(tag: "project/basa", count: 0)), "the chosen tag stays in the bar so it can be cleared")
    }

    func testThePagesSheetListsPagesWithTasksUnderTheirParentsAndFollowsAHiddenAncestor() {
        func node(_ id: String, _ parent: String?, _ depth: Int) -> PageNode {
            PageNode(id: id, parentID: parent, path: id + ".md", title: id, icon: nil, kind: .page, depth: depth, hasFile: true)
        }
        // root ─ a (2 open, 1 done) ─ c (1 open)
        //      └ quiet (no tasks: not listed)
        // old (hidden) ─ child (hidden too: its tasks are not read)
        let tree = PageTree(nodes: [
            node("root", nil, 0), node("a", "root", 1), node("c", "a", 2), node("quiet", "root", 1),
            node("old", nil, 0), node("child", "old", 1), node("gone", "old", 1),
        ])
        let items = [
            task("a", 0, "x", checked: false), task("a", 1, "y", checked: false), task("a", 2, "z", checked: true),
            task("c", 0, "w", checked: false),
        ]
        let rows = TasksModel.pageRows(tree: tree, items: items, hiding: ["old", "child"], collapsed: [])
        XCTAssertEqual(rows.map(\.id), ["root", "a", "c", "old", "child"])
        XCTAssertEqual(rows.map(\.openCount), [3, 3, 1, 0, 0], "a page counts the open tasks of the listed pages under it")
        XCTAssertEqual(rows.map(\.hiddenByAncestor), [false, false, false, false, true])
        XCTAssertEqual(rows.map(\.hidesTasks), [false, false, false, true, true])
        XCTAssertEqual(rows.map(\.hasChildren), [true, true, false, true, false])

        let folded = TasksModel.pageRows(tree: tree, items: items, hiding: ["old", "child"], collapsed: ["a"])
        XCTAssertEqual(folded.map(\.id), ["root", "a", "old", "child"])
        XCTAssertEqual(folded[1].openCount, 3, "a collapsed page still counts what is under it")
    }

    func testTheChosenTagIsKeptPerVault() throws {
        let suite = "basa.tests.\(UUID())"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let store = FakeVaultStore(tasks: tagged)
        let first = URL(fileURLWithPath: "/tmp/basa-vault-one", isDirectory: true)
        let second = URL(fileURLWithPath: "/tmp/basa-vault-two", isDirectory: true)
        func model(_ root: URL) -> TasksModel {
            TasksModel(store: store, commands: PageCommands(store: store), defaults: defaults, root: root)
        }

        model(first).selectedTag = "project/basa"
        XCTAssertEqual(model(first).selectedTag, "project/basa")
        XCTAssertNil(model(second).selectedTag, "another vault has its own choice")

        model(first).selectedTag = nil
        XCTAssertNil(model(first).selectedTag, "choosing All forgets the tag")
    }

    func testATaskLeavesItsFilterAfterItsAnimationWhetherItWasCheckedOrUnchecked() async throws {
        let store = FakeVaultStore(tasks: sample)
        store.commandResult = accepted
        let model = TasksModel(store: store, commands: PageCommands(store: store), settleDelay: .milliseconds(30))
        await model.reload()

        await model.toggle(try XCTUnwrap(model.items.first { $0.id == "a:0" }))
        XCTAssertTrue(model.groups.contains { $0.tasks.contains { $0.id == "a:0" } }, "it stays while the check plays")
        XCTAssertTrue(model.openTasks(limit: 6).contains { $0.id == "a:0" }, "Home keeps it too")
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertFalse(model.groups.contains { $0.tasks.contains { $0.id == "a:0" } })
        XCTAssertFalse(model.openTasks(limit: 6).contains { $0.id == "a:0" })

        // taking a check back from the Done list leaves the row listed while the change plays, then it goes too
        model.filter = .done
        await model.toggle(try XCTUnwrap(model.items.first { $0.id == "a:1" }))
        XCTAssertTrue(model.groups.contains { $0.tasks.contains { $0.id == "a:1" } })
        XCTAssertTrue(model.settling.contains("a:1"))
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertFalse(model.groups.contains { $0.tasks.contains { $0.id == "a:1" } })
        XCTAssertTrue(model.settling.isEmpty)
    }

    // MARK: Tags

    func testTagsSortByCountThenName() {
        let sorted = TagsModel.sorted([
            TagSummary(name: "reference", count: 1),
            TagSummary(name: "project", count: 3),
            TagSummary(name: "Idea", count: 1),
            TagSummary(name: "zeta", count: 3),
        ])
        XCTAssertEqual(sorted.map(\.name), ["project", "zeta", "Idea", "reference"])
    }

    func testTheTagModelReadsTagsAndOnePagesList() async {
        let model = TagsModel(store: FakeVaultStore())
        await model.reloadTags()
        XCTAssertEqual(model.tags.map(\.name), ["project", "idea", "reference"])
        XCTAssertEqual(model.tags.first?.count, 2)

        await model.show("project")
        XCTAssertEqual(Set(model.pages.map(\.id)), ["basa", "orchard"])
        await model.show("idea")
        XCTAssertEqual(model.pages.map(\.id), ["ideas"])
    }

    func testUnknownTagClearsPriorResultsAndReadFailuresStayDistinct() async {
        let model = TagsModel(store: FakeVaultStore())
        await model.show("idea")
        XCTAssertFalse(model.pages.isEmpty)
        await model.show("not-a-tag")
        XCTAssertTrue(model.pagesLoaded)
        XCTAssertTrue(model.pages.isEmpty)
        XCTAssertNil(model.pagesError)

        let refused = VaultStoreError.io(path: "tags", message: "Vault closed")
        let broken = TagsModel(store: FakeVaultStore(failure: refused))
        await broken.reloadTags()
        await broken.show("idea")
        XCTAssertFalse(broken.tagsLoaded)
        XCTAssertFalse(broken.pagesLoaded)
        XCTAssertEqual(broken.tagsError, refused.localizedDescription)
        XCTAssertEqual(broken.pagesError, refused.localizedDescription)
    }

    // MARK: Trash

    func testTheTrashSaysWhereAPageReturnsAndWhenItWasTrashed() {
        let now = Date(timeIntervalSince1970: 1_763_000_000)
        func page(restoreTo: String?, ago: TimeInterval) -> TrashedPage {
            TrashedPage(id: "t", title: "T", icon: nil, path: ".trash/T.md", trashedAt: now.addingTimeInterval(-ago), restoreTo: restoreTo)
        }
        XCTAssertEqual(TrashModel.restoreLabel(for: page(restoreTo: "Projects", ago: 0)), "Restores to Projects")
        XCTAssertEqual(TrashModel.restoreLabel(for: page(restoreTo: nil, ago: 0)), "Restores to the top level")
        XCTAssertEqual(TrashModel.trashedLabel(for: page(restoreTo: nil, ago: 7200), now: now), "Trashed 2 hours ago")
    }

    func testDeletingForeverNamesThePageAndHowManyLinksBreak() async throws {
        let store = FakeVaultStore(trashed: [
            TrashedPage(id: "basa", title: "Basa", icon: nil, path: ".trash/Basa.md", trashedAt: Date(), restoreTo: "Projects"),
            TrashedPage(id: "lonely", title: "Lonely page", icon: nil, path: ".trash/Lonely page.md", trashedAt: Date(), restoreTo: nil),
        ])
        let model = TrashModel(store: store, commands: PageCommands(store: store))
        await model.reload()
        XCTAssertEqual(model.pages.count, 2)

        // three pages link to Basa in the sample vault
        await model.requestDelete(try XCTUnwrap(model.pages.first { $0.id == "basa" }))
        let linked = try XCTUnwrap(model.alert)
        XCTAssertEqual(linked.title, "Delete “Basa” forever?")
        XCTAssertTrue(linked.message.contains("cannot be undone"))
        XCTAssertTrue(linked.message.contains("3 pages link to it, and those links will break."), linked.message)

        await model.requestDelete(try XCTUnwrap(model.pages.first { $0.id == "lonely" }))
        let unlinked = try XCTUnwrap(model.alert)
        XCTAssertFalse(unlinked.message.contains("link"), unlinked.message)
    }

    func testCancelingPermanentDeletionLetsTrashRestoreTheOriginalSubtree() async throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let vault = root.appendingPathComponent("vault")
        let folder = vault.appendingPathComponent("Projects/Report")
        try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        let report = vault.appendingPathComponent("Projects/Report.md")
        let child = folder.appendingPathComponent("Child.md")
        let original = Data("---\nid: report\n---\nEvidence.\n".utf8)
        try Data("---\nid: projects\n---\n".utf8).write(to: vault.appendingPathComponent("Projects.md"))
        try original.write(to: report)
        try Data("---\nid: child\n---\nSupporting notes.\n".utf8).write(to: child)
        let store = try await FFIVaultStore.open(path: vault.path, stateRoot: root.appendingPathComponent("state").path)
        let commands = PageCommands(store: store)
        let model = TrashModel(store: store, commands: commands)

        try await commands.trash("report")
        await model.reload()
        XCTAssertEqual(model.pages.map(\.id), ["report"])
        let item = try XCTUnwrap(model.pages.first)
        XCTAssertEqual(item.restoreTo, "Projects")
        await model.requestDelete(item)
        XCTAssertEqual(model.alert?.title, "Delete “Report” forever?")
        model.dismissAlert()
        XCTAssertFalse(fm.fileExists(atPath: report.path))

        await model.restore(item)
        XCTAssertNil(model.alert)
        XCTAssertTrue(model.pages.isEmpty)
        XCTAssertEqual(try Data(contentsOf: report), original)
        XCTAssertTrue(fm.fileExists(atPath: child.path))
        let restored = try await store.readPage(id: "report")
        XCTAssertEqual(restored.path, "Projects/Report.md")
    }

    func testEmptyingAsksWithTheCountAndARefusalShowsTheCoresMessage() async throws {
        let store = FakeVaultStore(trashed: (1...3).map {
            TrashedPage(id: "t\($0)", title: "T\($0)", icon: nil, path: ".trash/T\($0).md", trashedAt: Date(), restoreTo: nil)
        })
        store.commandResult = refused
        let model = TrashModel(store: store, commands: PageCommands(store: store))
        await model.reload()

        model.requestEmpty()
        let ask = try XCTUnwrap(model.alert)
        XCTAssertEqual(ask.title, "Delete 3 pages forever?")
        XCTAssertTrue(ask.message.contains("cannot be undone"))

        await model.confirm(ask)
        XCTAssertEqual(model.alert, .failure(VaultStoreError.writeRefused(message: "the page changed on disk").localizedDescription))
        XCTAssertEqual(store.executedRequests.count, 1)
        XCTAssertTrue(store.executedRequests[0].contains("trash.empty"))
    }
}
