import XCTest
@testable import Basa

/// The two pure functions behind the Inbox cards and the Tasks meter: a change's chips come only from journal fields and
/// the loaded diff, and a page's progress counts every task of the page whatever the filter shows.
@MainActor
final class AgentCardsTests: XCTestCase {
    private func change(kind: String, writer: String = "claude", path: String = "Plans/Week.md") -> AgentChange {
        AgentChange(pageID: "p1", title: "Week", path: path, timeMs: 1_700_000_000_000, writer: writer, kind: kind,
                    oldRevision: "r0", newRevision: "r1")
    }

    private func diff(added: Int, removed: Int, frontmatter: Bool = false) -> PageDiff {
        var lines = (0..<removed).map { DiffLine(kind: .removed, text: "old \($0)") }
        lines += (0..<added).map { DiffLine(kind: .added, text: "new \($0)") }
        lines.append(DiffLine(kind: .context, text: "same"))
        let changes = frontmatter ? [FrontmatterChange(key: "status", old: "a", new: "b")] : []
        return PageDiff(frontmatter: changes, hunks: lines.isEmpty ? [] : [DiffHunk(oldStart: 1, newStart: 1, lines: lines)],
                        identical: false)
    }

    func testChipsAreWriterKindAndPathUntilTheDiffIsLoaded() {
        let chips = InboxChip.chips(for: change(kind: "applied"), diff: nil)
        XCTAssertEqual(chips.map(\.role), [.writer, .kind, .path])
        XCTAssertEqual(chips.map(\.text), ["claude", "edited", "Plans/Week.md"])
    }

    func testKindWordsFollowTheJournal() {
        XCTAssertEqual(InboxChip.kindWord("applied"), "edited")
        XCTAssertEqual(InboxChip.kindWord("merged"), "merged")
        XCTAssertEqual(InboxChip.kindWord("created"), "created")
    }

    func testLoadedDiffAddsTheLineCountsBeforeThePath() {
        let chips = InboxChip.chips(for: change(kind: "merged", writer: "gemini"), diff: diff(added: 12, removed: 3))
        XCTAssertEqual(chips.map(\.role), [.writer, .kind, .lines, .path])
        let lines = chips[2]
        XCTAssertEqual(lines.text, "+12 −3")
        XCTAssertEqual(lines.added, 12)
        XCTAssertEqual(lines.removed, 3)
    }

    func testChangeOfFrontmatterOnlyHasNoLinesChip() {
        let chips = InboxChip.chips(for: change(kind: "applied"), diff: diff(added: 0, removed: 0, frontmatter: true))
        XCTAssertEqual(chips.map(\.role), [.writer, .kind, .path])
    }

    func testProgressCountsEveryTaskOfAPageAndKeepsPagesApart() {
        func task(_ page: String, _ index: Int, checked: Bool) -> TaskItem {
            TaskItem(pageID: page, pageTitle: page, pageIcon: nil, index: index, text: "t\(index)", checked: checked)
        }
        let tasks = [
            task("a", 0, checked: true), task("a", 1, checked: false), task("a", 2, checked: true),
            task("b", 0, checked: false),
        ]
        let progress = TaskProgress.byPage(tasks)
        XCTAssertEqual(progress["a"], TaskProgress(done: 2, total: 3))
        XCTAssertEqual(progress["a"]?.label, "2/3")
        XCTAssertEqual(progress["b"], TaskProgress(done: 0, total: 1))
        XCTAssertEqual(progress["b"]?.fraction, 0)
        // the Open filter lists page a's one open task, and its meter still says 2/3
        let open = TasksModel.grouped(of: tasks, filter: .open)
        XCTAssertEqual(open.first { $0.pageID == "a" }?.tasks.count, 1)
    }
}
