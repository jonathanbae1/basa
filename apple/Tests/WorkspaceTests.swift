import CryptoKit
import XCTest
@testable import Basa

@MainActor
final class WorkspaceTests: XCTestCase {
    private func paths() throws -> (root: URL, state: URL) {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let root = base.appendingPathComponent("Vault")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        addTeardownBlock { try FileManager.default.removeItem(at: base) }
        return (root, base.appendingPathComponent("State"))
    }

    func testCapturePersistsAndReplayDoesNotOverwrite() throws {
        let (root, state) = try paths()
        let id = newPageID()
        do {
            let vault = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
            XCTAssertTrue(try vault.capture(id: id, title: "Call", text: "서울에서 만나요", task: true, now: 123, parentId: nil))
            try vault.apply([["type": "page.setFavorite", "id": id, "favorite": true]])
            XCTAssertThrowsError(try vault.apply([["type": "page.rename", "id": id, "title": "Lost", "now": 124]], bases: [id: String(repeating: "0", count: 64)]))
        }
        let vault = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
        XCTAssertFalse(try vault.capture(id: id, title: "Changed", text: "Other", task: false, now: 124, parentId: nil))
        XCTAssertEqual(vault.tasks().map(\.text), ["서울에서 만나요"])
        XCTAssertEqual(vault.favorites().map(\.id), [id])
        XCTAssertEqual(vault.pageTree().map(\.title), ["Call"])
    }

    func testFolderConnectionsIgnoreConflictCopiesAndMismatchedKeys() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let workspace = root.appendingPathComponent("Basa Workspace")
        try FileManager.default.createDirectory(at: workspace, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let folder = "folder-id"
        let id = "site"
        var bytes = Data(folder.utf8)
        bytes.append(0)
        bytes.append(contentsOf: id.utf8)
        let key = SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
        let record = #"{"version":1,"folder":"folder-id","id":"site","kind":"web","name":"Blog","url":"https://example.com/"}"#
        for name in ["connection-\(key).json",
                     "connection-\(key) (conflict hub 2026-11-14).json",
                     "connection-\(String(repeating: "0", count: 64)).json"] {
            try Data(record.utf8).write(to: workspace.appendingPathComponent(name))
        }
        let metadata = FolderMetadata.load(root: root, folderID: folder, children: [])
        XCTAssertEqual(metadata.connections.map(\.id), [id])
        XCTAssertEqual(metadata.connections.first?.link?.absoluteString, "https://example.com/")
    }

    func testBundledStartersPreviewWithoutWritingThenCreateAndReopen() throws {
        let (root, state) = try paths()
        let starters = try Starter.catalog()
        let names: Set<String> = ["Daily journal", "Project brief", "Meeting notes", "Personal budget",
                                  "Habit tracker", "Reading list", "Recipe book", "Travel planner", "Job tracker", "CRM", "Roadmap"]
        XCTAssertEqual(Set(starters.map(\.id)), names)
        var installed: [String: String] = [:]
        do {
            let vault = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
            for starter in starters {
                let before = vault.indexGeneration()
                let snapshot = try starter.preview()
                XCTAssertEqual(vault.indexGeneration(), before)
                XCTAssertEqual(snapshot.pages.first { $0.id == snapshot.root }?.title, starter.id)
                XCTAssertNotNil(snapshot.messages[snapshot.root])
                let id = try starter.create(in: vault)
                XCTAssertNotEqual(snapshot.root, id)
                installed[id] = starter.id
            }
        }
        let reopened = try VaultHandle.openIn(path: root.path, stateRoot: state.path)
        let pages = reopened.pageTree()
        for (id, title) in installed {
            XCTAssertEqual(pages.first { $0.id == id }?.title, title)
            XCTAssertFalse(try reopened.pageMarkdown(pageId: id).contains("{{date"), title)
        }
        XCTAssertEqual(Set(installed.values), names)
    }

    func testFailedFlushPreservesPageAndBackDestination() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let page = try workspace.vault.createBlankPage(parentID: nil)
        let child = try workspace.vault.createBlankPage(parentID: page)
        XCTAssertEqual(workspace.vault.pageTree().first { $0.id == child }?.parentId, page)
        workspace.open(page)
        try await until { workspace.route == .page(page) && workspace.pages.count == 2 }
        workspace.flushEditor = { throw VaultError.WriteRefused(message: "Edit conflict") }
        workspace.back()
        try await until { workspace.errorMessage != nil }
        XCTAssertEqual(workspace.route, .page(page))
        XCTAssertEqual(workspace.errorMessage, "Edit conflict")
        workspace.flushEditor = nil
        workspace.back()
        try await until { workspace.route == .home }
    }

    func testForwardSurvivesRefusedSaveButNotANewVisit() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let page = try workspace.vault.createBlankPage(parentID: nil)
        workspace.open(page)
        try await until { workspace.route == .page(page) }
        workspace.go(.files)
        try await until { workspace.route == .files }
        workspace.back()
        try await until { workspace.route == .page(page) }
        workspace.flushEditor = { throw VaultError.WriteRefused(message: "Not saved") }
        workspace.forward()
        try await until { workspace.errorMessage == "Not saved" }
        XCTAssertEqual(workspace.route, .page(page))
        XCTAssertTrue(workspace.canGoForward)
        workspace.flushEditor = nil
        workspace.forward()
        try await until { workspace.route == .files }
        workspace.back()
        try await until { workspace.route == .page(page) }
        workspace.go(.tasks)
        try await until { workspace.route == .tasks }
        XCTAssertFalse(workspace.canGoForward)
    }

    private func pageTask(_ text: String, due: String?, in workspace: Workspace) async throws -> FfiTask {
        let id = newPageID()
        _ = try workspace.vault.capture(id: id, title: text, text: text, task: true, now: 123, parentId: nil)
        let task = try XCTUnwrap(workspace.vault.tasks().first { $0.pageId == id })
        guard let due else { return task }
        let saved = await workspace.update(task, fields: ["type": "task.setDue", "due": due])
        XCTAssertTrue(saved)
        return try XCTUnwrap(workspace.vault.tasks().first { $0.pageId == id })
    }

    func testEveryDateScopeHoldsPageAndOwnTasks() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let today = TaskDate.day(.now)
        let days: [String: String?] = ["late": TaskDate.day(today, plus: -1), "now": today, "next": TaskDate.day(today, plus: 1), "someday": nil]
        for (name, due) in days {
            _ = try await pageTask("page \(name)", due: due, in: workspace)
            var own = personalNew(title: "own \(name)")
            own.due = due
            let saved = await workspace.savePersonal(nil, as: own)
            XCTAssertTrue(saved)
        }
        func names(_ scope: TaskFilter.Scope) -> Set<String> {
            let items = workspace.vault.tasks().map(TaskItem.page) + workspace.personal.tasks.map(TaskItem.own)
            return Set(items.filter { TaskFilter(scope: scope).includes($0, today: today) }.map(\.name))
        }
        func both(_ names: String...) -> Set<String> { Set(names.flatMap { ["page \($0)", "own \($0)"] }) }
        XCTAssertEqual(names(.open), both("late", "now", "next", "someday"))
        XCTAssertEqual(names(.today), both("late", "now"))
        XCTAssertEqual(names(.overdue), both("late"))
        XCTAssertEqual(names(.upcoming), both("next"))
        XCTAssertEqual(names(.undated), both("someday"))
        XCTAssertEqual(names(.completed), [])

        workspace.taskFilter = TaskFilter(scope: .completed, tag: "work", query: "own")
        workspace.showOpenTasks()
        XCTAssertEqual(workspace.route, .tasks)
        XCTAssertEqual(workspace.taskFilter, TaskFilter())
    }

    func testATimeAtTheEndOfANewTaskTitleSetsItsTime() throws {
        let now = try XCTUnwrap(TaskDate.moment(day: "2026-12-28", time: "14:00"))
        let timed = try XCTUnwrap(TaskDate.quick("Call Mina at 3pm ", today: "2026-12-28", now: now))
        XCTAssertEqual([timed.title, timed.due, timed.time], ["Call Mina", "2026-12-28", "15:00"])
        let dated = try XCTUnwrap(TaskDate.quick("Call Mina tomorrow", today: "2026-12-28", now: now))
        XCTAssertEqual([dated.title, dated.due, dated.time], ["Call Mina", "2026-12-29", nil])
        XCTAssertNil(TaskDate.quick("Call Mina", today: "2026-12-28", now: now))
    }

    func testReschedulingInTheEditorKeepsACompletedTaskDone() {
        var task = personalNew(title: "Done")
        task.done = true
        task.due = "2026-01-02"
        let cleared = personalRescheduledKeepingDone(task, due: nil)
        XCTAssertTrue(cleared.done)
        XCTAssertNil(cleared.due)
        let moved = personalRescheduledKeepingDone(task, due: "2026-01-03", minutes: 600)
        XCTAssertTrue(moved.done)
        XCTAssertEqual(moved.due, "2026-01-03")
        XCTAssertEqual(moved.time, "10:00")
    }

    func testUndoRestoresAPageTaskAndEveryDetailOfARepeatingTask() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let today = TaskDate.day(.now)

        let written = try await pageTask("Call the bank", due: today, in: workspace)
        await workspace.toggle(.page(written))
        XCTAssertEqual(workspace.vault.tasks().map(\.checked), [true])
        await workspace.undoCompletion()
        XCTAssertEqual(workspace.vault.tasks(), [written])
        XCTAssertNil(workspace.completedTask)

        var own = personalNew(title: "Water plants")
        own.due = today
        own.time = "09:30"
        own.reminder = Int64(try XCTUnwrap(TaskDate.moment(day: today, time: "09:00")).timeIntervalSince1970 * 1_000)
        own.repeat = "weekly"
        own.subtasks = [FfiSubtask(title: "Balcony", done: true), FfiSubtask(title: "Kitchen", done: false)]
        let saved = await workspace.savePersonal(nil, as: own)
        XCTAssertTrue(saved)
        await workspace.toggle(.own(own))
        let next = try XCTUnwrap(workspace.personal.tasks.first)
        XCTAssertFalse(next.done)
        XCTAssertEqual(next.due, TaskDate.day(today, plus: 7))
        XCTAssertEqual(next.subtasks.map(\.done), [false, false])
        await workspace.undoCompletion()
        XCTAssertEqual(workspace.personal.tasks, [own])
        XCTAssertNil(workspace.errorMessage)
    }

    func testUndoDoesNotOverwriteATaskChangedSinceItsTick() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)

        let own = personalNew(title: "Send invoice")
        let saved = await workspace.savePersonal(nil, as: own)
        XCTAssertTrue(saved)
        await workspace.toggle(.own(own))
        let done = try XCTUnwrap(workspace.personal.tasks.first)
        var renamed = done
        renamed.title = "Send the invoice"
        try workspace.vault.personalSave(before: FfiPersonalTasks(tasks: [done], lists: []),
                                         after: FfiPersonalTasks(tasks: [renamed], lists: []))
        await workspace.undoCompletion()
        XCTAssertNotNil(workspace.errorMessage)
        XCTAssertEqual(workspace.personal.tasks, [renamed])

        workspace.errorMessage = nil
        let written = try await pageTask("Book a room", due: nil, in: workspace)
        await workspace.toggle(.page(written))
        let ticked = try XCTUnwrap(workspace.vault.tasks().first)
        let rescheduled = await workspace.update(ticked, fields: ["type": "task.setDue", "due": "2030-01-02"])
        XCTAssertTrue(rescheduled)
        await workspace.undoCompletion()
        XCTAssertNotNil(workspace.errorMessage)
        XCTAssertEqual(workspace.vault.tasks().map(\.checked), [true])
    }

    func testReopeningAssistantKeepsPendingPageRequest() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let session = workspace.assistantSession
        session.adopt(FfiAssistantConfig(provider: .openAiCompatible, baseUrl: "http://localhost", model: "local"), in: workspace)
        workspace.flushEditor = { throw VaultError.WriteRefused(message: "Not saved") }
        await session.open(pageID: "one", selection: nil, prompt: "Review the agenda", in: workspace)
        let first = session.current.id
        session.ask(in: workspace)
        XCTAssertTrue(session.chat.busy)
        await session.open(pageID: "one", selection: nil, prompt: nil, in: workspace)
        XCTAssertEqual(session.current.id, first)
        await session.open(pageID: "two", selection: nil, prompt: "Make a list", in: workspace)
        try await until { !session.chat.busy }
        try await session.select(first, in: workspace)
        XCTAssertEqual(session.current.id, first)
        XCTAssertEqual(session.current.draft, "Review the agenda")
        XCTAssertTrue(session.current.pageAuthored)
        XCTAssertNil(session.request.pageId)
        XCTAssertFalse(session.request.allowEdits)
    }

    func testAssistantDraftRestoresTextAndCaretWithoutRestoringAccess() async throws {
        let (root, state) = try paths()
        let workspace = try await Workspace.load(root: root, state: state)
        let config = FfiAssistantConfig(provider: .openAiCompatible, baseUrl: "http://localhost", model: "local")
        let id = newPageID()
        XCTAssertTrue(try workspace.vault.capture(id: id, title: "Research", text: "Notes", task: false, now: 1, parentId: nil))
        let session = workspace.assistantSession
        session.adopt(config, in: workspace)
        session.current.connections = [id]
        session.current.access = .review
        session.current.searchWorkspace = true
        session.current.useEarlier = true
        session.current.compose("첫째 줄\n다음 질문", range: NSRange(location: 5, length: 2))
        try await session.flush(in: workspace)
        let earlier = session.current.input
        session.current.compose("첫째 줄\n다음 질문을 기억해", range: NSRange(location: 5, length: 2))
        try await session.flush(in: workspace)
        XCTAssertFalse(try workspace.vault.assistantSaveDraft(draft: earlier, config: config, accountGeneration: 0))
        let reopened = AssistantSession()
        reopened.adopt(config, in: workspace)
        try await reopened.select(session.current.id, in: workspace)
        XCTAssertEqual(reopened.current.draft, "첫째 줄\n다음 질문을 기억해")
        XCTAssertEqual(reopened.current.caret, NSRange(location: 5, length: 2))
        XCTAssertEqual(reopened.current.unconfirmed, [id])
        XCTAssertTrue(reopened.request.addedPageIds.isEmpty)
        XCTAssertFalse(reopened.request.allowEdits)
        XCTAssertFalse(reopened.request.useEarlier)
        XCTAssertEqual(reopened.request.scope, .provided)
        let other = AssistantSession()
        other.adopt(config, generation: 1, in: workspace)
        try await other.select(session.current.id, in: workspace)
        XCTAssertTrue(other.current.otherProvider)
        XCTAssertFalse(other.current.canSend)
    }

    func testAssistantReceiptSeparatesCallsFromResultsAndProseFromEdits() {
        let source = FfiPageRef(id: "one", title: "Schedule", icon: nil, path: [], updatedAt: 10)
        let reply = FfiAssistantReply(text: "Two dates.", pagesRead: [source], edits: [], notices: ["Two dates."], outcome: .answered,
                                      steps: [.init(seq: 1, kind: .toolStarted, text: "Searching for dates"),
                                              .init(seq: 2, kind: .toolFinished, text: "Searching for dates · 12 results"),
                                              .init(seq: 3, kind: .toolFinished, text: "Reading Schedule"),
                                              .init(seq: 4, kind: .toolError, text: "Reading Archive · unavailable")],
                                      citations: [source, source], lookups: [], calendarDrafts: [])
        let proof = AssistantProof(reply)
        XCTAssertEqual(proof.summary, "1 search · 1 read · 1 failed step · 1 source")
        XCTAssertTrue(proof.supplied.isEmpty)
        XCTAssertTrue(reply.displayNotices.isEmpty)
    }

    func testChromeReversesOnlyOnDeliberateScroll() {
        let chrome = ScrollChrome()
        chrome.scrolled(to: 90)
        XCTAssertTrue(chrome.compact)
        chrome.scrolled(to: 87)
        XCTAssertTrue(chrome.compact)
        chrome.scrolled(to: 70)
        XCTAssertFalse(chrome.compact)
        XCTAssertTrue(chrome.titleHidden)
        chrome.scrolled(to: -5)
        XCTAssertFalse(chrome.titleHidden)
        chrome.scrolled(to: 100)
        chrome.reset()
        XCTAssertFalse(chrome.compact)
        XCTAssertFalse(chrome.titleHidden)
    }

    private func until(_ condition: () -> Bool) async throws {
        let end = ContinuousClock.now + .seconds(3)
        while !condition() && ContinuousClock.now < end { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(condition())
    }
}
