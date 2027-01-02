import XCTest
@testable import Basa

final class ThemeTests: XCTestCase {
    private func folder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try FileManager.default.removeItem(at: folder) }
        return folder
    }

    private func store() throws -> (ThemeStore, UserDefaults, URL) {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        addTeardownBlock { defaults.removePersistentDomain(forName: suite) }
        let file = try folder().appendingPathComponent("themes.json")
        let themes = ThemeStore(bundledFolder: Bundle.main.url(forResource: "Themes", withExtension: nil),
                                file: file, defaults: defaults)
        return (themes, defaults, file)
    }

    private func json(_ theme: ColorTheme) throws -> Data { try JSONEncoder().encode(theme) }

    private func copy(of theme: ColorTheme, id: String, name: String = "Mine", tokens: [String: String]? = nil) -> ColorTheme {
        ColorTheme(format: 1, id: id, name: name, appearance: theme.appearance, origin: nil, shell: theme.shell,
                   tokens: tokens ?? theme.tokens)
    }

    func testBundledThemesLoadAndAreReadable() throws {
        let (themes, _, _) = try store()
        XCTAssertEqual(themes.bundled.count, 19)
        XCTAssertTrue(themes.bundled.contains { $0.id == "banana-smoothie" })
        XCTAssertTrue(themes.bundled.contains { $0.id == "seoul-blossom" })
        XCTAssertNil(themes.active)
        for theme in themes.bundled {
            XCTAssertEqual(theme.contrastProblems(), [], theme.name)
        }
    }

    func testImportKeepsTheThemeAndRefusesABundledIdOrAMissingToken() throws {
        let (themes, defaults, file) = try store()
        let source = try XCTUnwrap(themes.bundled.first { $0.id == "seoul-blossom" })
        XCTAssertThrowsError(try themes.importTheme(json(source)))
        var fewer = source.tokens
        fewer["accent"] = nil
        XCTAssertThrowsError(try themes.importTheme(json(copy(of: source, id: "mine", tokens: fewer))))
        var wrong = source.tokens
        wrong["accent"] = "red"
        XCTAssertThrowsError(try themes.importTheme(json(copy(of: source, id: "mine", tokens: wrong))))
        XCTAssertTrue(themes.imported.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))

        XCTAssertEqual(try themes.importTheme(json(copy(of: source, id: "mine"))), [])
        XCTAssertEqual(themes.active?.id, "mine")
        // The same id again replaces the earlier import.
        try themes.importTheme(json(copy(of: source, id: "mine", name: "Renamed")))
        XCTAssertEqual(themes.imported.map(\.name), ["Renamed"])

        let reopened = ThemeStore(bundledFolder: Bundle.main.url(forResource: "Themes", withExtension: nil),
                                  file: file, defaults: defaults)
        XCTAssertEqual(reopened.active?.name, "Renamed")
        try reopened.remove("mine")
        XCTAssertNil(reopened.active)
        XCTAssertTrue(reopened.imported.isEmpty)
    }

    func testColorsReadEveryHexForm() {
        XCTAssertEqual(ColorTheme.rgba("#abc"), 0xaabbccff)
        XCTAssertEqual(ColorTheme.rgba("#102030"), 0x102030ff)
        XCTAssertEqual(ColorTheme.rgba("#10203040"), 0x10203040)
        XCTAssertNil(ColorTheme.rgba("102030"))
        XCTAssertNil(ColorTheme.rgba("#12345"))
        XCTAssertNil(ColorTheme.rgba("#gg0000"))
    }
}
