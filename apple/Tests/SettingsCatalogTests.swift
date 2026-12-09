import XCTest
@testable import Basa

final class SettingsCatalogTests: XCTestCase {
    private func ids(_ query: String) -> [String] { SettingsCatalog.search(query).map(\.id) }

    func testSearchFindsARowByItsLabelDescriptionSectionOrCategory() {
        XCTAssertEqual(ids("spell"), ["editor.spellcheck"])
        XCTAssertEqual(ids("  SPELLING  "), ["editor.spellcheck"], "case, accents and the space around the query do not matter")
        XCTAssertEqual(ids("typeface"), ["editor.font"], "a word of the description")
        XCTAssertEqual(ids("writing"), ["editor.spellcheck", "editor.readingMode"], "the section")
        XCTAssertEqual(ids("width page"), ["editor.width"], "every word, in any order")
        XCTAssertEqual(ids("hub url"), ["sync.hub"], "a keyword: the name of a control the row holds")

        let calendarRows = SettingsCatalog.entries.filter { $0.category == .calendar }.map(\.id)
        XCTAssertFalse(calendarRows.isEmpty)
        XCTAssertTrue(Set(calendarRows).isSubset(of: Set(ids("calendar"))), "the name of a category finds all its rows")
        XCTAssertEqual(ids("agents"), SettingsCatalog.entries.filter { $0.category == .agents }.map(\.id))
    }

    func testBlankAndUnmatchedQueries() {
        XCTAssertFalse(SettingsCatalog.isSearching("   "))
        XCTAssertEqual(SettingsCatalog.search("  ").count, SettingsCatalog.entries.count, "a blank query is not a filter")
        XCTAssertTrue(SettingsCatalog.isSearching("a"))
        XCTAssertTrue(ids("zzzz-no-such-setting").isEmpty)
        XCTAssertTrue(ids("spell zzzz").isEmpty, "a word that is not found rules the row out")
    }

    func testResultsAreCutIntoSectionsAndCategoriesInListOrder() {
        let editor = SettingsCatalog.entries.filter { $0.category == .editor }
        XCTAssertEqual(SettingsCatalog.sections(of: editor).map(\.title), ["Text", "Writing"])
        XCTAssertEqual(SettingsCatalog.sections(of: editor).map(\.entries.count), [3, 2])

        let found = SettingsCatalog.categories(of: SettingsCatalog.search("sidebar") + SettingsCatalog.search("spell"))
        XCTAssertEqual(found.map(\.category), [.editor, .appearance], "list order, not the order the matches came in")
    }

    func testEveryRowHasOneIdAndEveryCategoryHasRows() {
        let ids = SettingsCatalog.entries.map(\.id)
        XCTAssertEqual(Set(ids).count, ids.count)
        for category in SettingsCategory.allCases {
            XCTAssertTrue(SettingsCatalog.entries.contains { $0.category == category }, category.title)
        }
    }

    func testTheStoredTabOfTheFourTabWindowOpensTheSameCategory() {
        XCTAssertEqual(SettingsCategory.stored("general"), .general)
        XCTAssertEqual(SettingsCategory.stored("appearance"), .appearance)
        XCTAssertEqual(SettingsCategory.stored("calendars"), .calendar)
        XCTAssertEqual(SettingsCategory.stored("sync"), .sync)
        XCTAssertEqual(SettingsCategory.stored("hotkeys"), .hotkeys)
        XCTAssertEqual(SettingsCategory.stored("nonsense"), .general)
    }
}

final class AgentGrantsTests: XCTestCase {
    private func file(_ text: String?) throws -> URL {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("agent-grants-" + UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent(AgentGrants.fileName)
        if let text { try text.write(to: url, atomically: true, encoding: .utf8) }
        return url
    }

    func testOnlyAWriterTheFileNamesWithSchemaTrueIsGranted() throws {
        let grants = try AgentGrants.read(from: file(#"{"writers":{"gemini":{"schema":false},"claude":{"schema":true},"codex":{}}}"#))
        XCTAssertEqual(grants.writers, [
            .init(name: "claude", schema: true), .init(name: "codex", schema: false), .init(name: "gemini", schema: false),
        ])
    }

    func testAMissingFileGrantsNothingAndABrokenOneIsAnErrorNamingIt() throws {
        XCTAssertEqual(try AgentGrants.read(from: file(nil)).writers, [])
        for text in ["{", #"{"writers":{"claude":{"schemas":true}}}"#, #"{"writer":{}}"#, #"{"writers":{"claude":{"schema":"yes"}}}"#, #"{"writers":{"claude":{"schema":1}}}"#] {
            let url = try file(text)
            XCTAssertThrowsError(try AgentGrants.read(from: url), text) { error in
                XCTAssertTrue(error.localizedDescription.contains(AgentGrants.fileName), "\(text): \(error.localizedDescription)")
            }
        }
    }

    func testTheStateRootFollowsTheCoreRule() {
        XCTAssertEqual(AgentGrants.file(environment: ["BASA_STATE_DIR": "/tmp/basa-state"]).path, "/tmp/basa-state/writers.json")
        XCTAssertTrue(AgentGrants.file(environment: ["BASA_STATE_DIR": ""]).path.hasSuffix("/Library/Application Support/Basa/writers.json"))
    }
}
