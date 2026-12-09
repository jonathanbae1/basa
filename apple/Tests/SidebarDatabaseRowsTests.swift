import XCTest
@testable import Basa

/// A database's rows are page files in its folder, but the sidebar lists them only when Settings → Appearance asks for it
/// (`AppSettings.showDatabaseRowsKey`, off by default, as in Notion). A hidden row that is opened scrolls the sidebar to its
/// database.
@MainActor
final class SidebarDatabaseRowsTests: XCTestCase {
    private func sidebar() async -> SidebarModel {
        let store = FakeVaultStore(pages: [
            .init(id: "parent", parentID: nil, path: "Basa Test.md", title: "Basa Test"),
            .init(id: "db", parentID: "parent", path: "Basa Test/Tasks.md", title: "Tasks", kind: .database),
            .init(id: "row1", parentID: "db", path: "Basa Test/Tasks/Row 1.md", title: "Row 1"),
            .init(id: "row2", parentID: "db", path: "Basa Test/Tasks/Row 2.md", title: "Row 2"),
            .init(id: "note", parentID: "parent", path: "Basa Test/Note.md", title: "Note"),
        ], links: [])
        let model = SidebarModel(store: store, tabs: Tabs())
        model.showDatabaseRows = false
        await model.reload()
        XCTAssertEqual(model.rows.map(\.id), ["parent"], "a vault without stored expansion starts collapsed")
        model.toggle("parent")
        return model
    }

    func testRowsOfADatabaseAreNotListedByDefault() async {
        let model = await sidebar()
        XCTAssertEqual(model.rows.map(\.id), ["parent", "db", "note"])
        XCTAssertEqual(model.rows.first { $0.id == "db" }?.hasChildren, false, "the database shows no disclosure for its rows")
    }

    func testTheSettingListsTheRowsUnderTheirDatabase() async {
        let model = await sidebar()
        model.showDatabaseRows = true
        model.expandAll()
        XCTAssertEqual(model.rows.map(\.id), ["parent", "db", "row1", "row2", "note"])
        model.showDatabaseRows = false
        XCTAssertEqual(model.rows.map(\.id), ["parent", "db", "note"])
    }

    func testAHiddenRowIsShownByItsDatabase() async {
        let model = await sidebar()
        XCTAssertEqual(model.shownRowID(for: "row1"), "db")
        XCTAssertEqual(model.shownRowID(for: "note"), "note")
    }
}
