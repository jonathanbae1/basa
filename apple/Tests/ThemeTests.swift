import XCTest
@testable import Basa

/// The colour themes (docs/themes.md): the files the app ships, the file format, and where an imported theme is kept.
@MainActor
final class ThemeTests: XCTestCase {
    private func themesDirectory() throws -> URL {
        try XCTUnwrap(Bundle.main.url(forResource: "Themes", withExtension: nil), "the app has no Themes folder")
    }

    private func suite() -> UserDefaults {
        let name = "basa.theme-tests." + UUID().uuidString
        addTeardownBlock { UserDefaults().removePersistentDomain(forName: name) }
        return UserDefaults(suiteName: name)!
    }

    /// A theme file of the bundled Mocha with `change` applied to its JSON.
    private func file(_ change: (inout [String: Any]) -> Void = { _ in }) throws -> URL {
        var object = try JSONSerialization.jsonObject(with: Data(contentsOf: themesDirectory().appendingPathComponent("catppuccin-mocha.json"))) as! [String: Any]
        change(&object)
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("theme-\(UUID().uuidString).json")
        try JSONSerialization.data(withJSONObject: object).write(to: url)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }

    private func edit(tokens change: @escaping (inout [String: Any]) -> Void) -> (inout [String: Any]) -> Void {
        { object in
            var tokens = object["tokens"] as! [String: Any]
            change(&tokens)
            object["tokens"] = tokens
        }
    }

    // MARK: The bundled themes

    func testEveryBundledFileParsesCoversEveryTokenAndPassesTheContrastRule() throws {
        let files = try FileManager.default.contentsOfDirectory(at: themesDirectory(), includingPropertiesForKeys: nil).filter { $0.pathExtension == "json" }
        XCTAssertGreaterThanOrEqual(files.count, 17)
        XCTAssertEqual(ThemeLibrary.bundled.count, files.count, "a file that does not parse is left out of the library")
        for file in files {
            let theme = try Theme.parse(Data(contentsOf: file))
            XCTAssertEqual(file.deletingPathExtension().lastPathComponent, theme.id, "a file is named after its theme")
            XCTAssertEqual(Set(theme.tokens.keys), Set(Theme.requiredTokens), theme.id)
            XCTAssertEqual(theme.contrastProblems, [], theme.id)
            XCTAssertNotNil(theme.origin, "\(theme.id): a bundled theme names its project and licence, which NOTICE lists")
        }
    }

    func testTheCatppuccinFlavoursAreThereInTheProjectsOrder() {
        let names = ThemeLibrary.bundled.map(\.name)
        let flavours = ["Catppuccin Latte", "Catppuccin Frappé", "Catppuccin Macchiato", "Catppuccin Mocha"]
        XCTAssertEqual(names.filter { flavours.contains($0) }, flavours)
        XCTAssertEqual(ThemeLibrary.bundled.first { $0.name == "Catppuccin Latte" }?.appearance, .light)
        XCTAssertEqual(ThemeLibrary.bundled.first { $0.name == "Catppuccin Mocha" }?.appearance, .dark)
        XCTAssertEqual(Set(ThemeLibrary.bundled.map(\.id)).count, ThemeLibrary.bundled.count)
    }

    func testTheContrastRuleCatchesTextThatCannotBeRead() throws {
        // body text as light as the page: the rule must say so, for the page and for every surface it is read on
        let theme = try Theme.parse(Data(contentsOf: file(edit { $0["text"] = "#2c2c3c" })))
        XCTAssertTrue(theme.contrastProblems.contains { $0.hasPrefix("text on surface-page is 1.") }, "\(theme.contrastProblems)")
        XCTAssertTrue(theme.contrastProblems.contains { $0.hasPrefix("text on sidebar") })
    }

    // MARK: The format

    func testAFileThatBreaksTheFormatIsRefusedWithWhatIsWrong() throws {
        func problem(_ change: @escaping (inout [String: Any]) -> Void) throws -> String {
            do {
                _ = try Theme.parse(Data(contentsOf: file(change)))
                return ""
            } catch { return error.localizedDescription }
        }
        XCTAssertTrue(try problem(edit { $0["accent"] = nil }).contains("Missing tokens: accent"))
        XCTAssertTrue(try problem(edit { $0["accent-fancy"] = "#ffffff" }).contains("Unknown tokens: accent-fancy"))
        XCTAssertTrue(try problem(edit { $0["accent"] = "purple" }).contains("\"accent\" must be a colour"))
        XCTAssertTrue(try problem(edit { $0["shadow-popover"] = "0 0 1px red; } body { display: none" }).contains("not a box-shadow"))
        XCTAssertTrue(try problem { $0["appearance"] = "sepia" }.contains("\"appearance\""))
        XCTAssertTrue(try problem { $0["id"] = "Not An Id" }.contains("\"id\""))
        XCTAssertTrue(try problem { $0["format"] = 2 }.contains("format 2"))
        XCTAssertThrowsError(try Theme.parse(Data("[]".utf8)))
    }

    func testAColorIsThreeSixOrEightHexDigits() {
        XCTAssertEqual(RGBA(hex: "#fff")?.red, 1)
        XCTAssertEqual(RGBA(hex: "#00000080")?.alpha ?? 0, 128.0 / 255, accuracy: 1e-9)
        XCTAssertNil(RGBA(hex: "ffffff"))
        XCTAssertNil(RGBA(hex: "#ffff"))
        XCTAssertNil(RGBA(hex: "#gggggg"))
        // black on white is the 21:1 the standard names
        XCTAssertEqual(RGBA.contrast(RGBA(hex: "#000")!, RGBA(hex: "#fff")!), 21, accuracy: 1e-9)
    }

    // MARK: Importing and choosing

    func testAnImportedThemeIsKeptInTheSettingsAndCanBeChosen() throws {
        let defaults = suite()
        let imported = try ThemeLibrary.importTheme(from: file { $0["id"] = "my-mocha"; $0["name"] = "My Mocha" }, defaults: defaults)
        XCTAssertEqual(imported.theme.id, "my-mocha")
        XCTAssertEqual(imported.contrastProblems, [])
        XCTAssertEqual(ThemeLibrary.imported(defaults: defaults).map(\.name), ["My Mocha"])
        XCTAssertNil(ThemeLibrary.selected(defaults: defaults), "importing does not choose")
        defaults.set("my-mocha", forKey: AppSettings.colorThemeKey)
        XCTAssertEqual(ThemeLibrary.selected(defaults: defaults)?.name, "My Mocha")

        // the same id again replaces the theme, it does not add a second one
        _ = try ThemeLibrary.importTheme(from: file { $0["id"] = "my-mocha"; $0["name"] = "My Mocha 2" }, defaults: defaults)
        XCTAssertEqual(ThemeLibrary.imported(defaults: defaults).map(\.name), ["My Mocha 2"])

        // removing the chosen theme goes back to Default
        ThemeLibrary.removeImported(id: "my-mocha", defaults: defaults)
        XCTAssertTrue(ThemeLibrary.imported(defaults: defaults).isEmpty)
        XCTAssertNil(ThemeLibrary.selected(defaults: defaults))
    }

    func testAnImportedThemeNeverTakesTheIdOfABundledOne() throws {
        let defaults = suite()
        XCTAssertThrowsError(try ThemeLibrary.importTheme(from: file(), defaults: defaults)) { error in
            XCTAssertTrue(error.localizedDescription.contains("catppuccin-mocha"), error.localizedDescription)
        }
        XCTAssertTrue(ThemeLibrary.imported(defaults: defaults).isEmpty)
    }

    func testAnImportedThemeBelowTheContrastRuleIsKeptAndSaysSo() throws {
        let defaults = suite()
        let faint = try ThemeLibrary.importTheme(from: file { object in
            object["id"] = "faint"
            edit { $0["text-2"] = "#3a3a4c" }(&object)
        }, defaults: defaults)
        XCTAssertTrue(faint.contrastProblems.contains { $0.hasPrefix("text-2 on surface-page") }, "\(faint.contrastProblems)")
        XCTAssertEqual(ThemeLibrary.imported(defaults: defaults).map(\.id), ["faint"], "a low contrast is a warning, not a refusal")
    }

    func testAChosenThemeThatIsGoneIsTheDefaultLook() {
        let defaults = suite()
        defaults.set("deleted-theme", forKey: AppSettings.colorThemeKey)
        XCTAssertNil(ThemeLibrary.selected(defaults: defaults))
    }

    func testTheEditorGetsTheAppearanceAndEveryToken() throws {
        let theme = try XCTUnwrap(ThemeLibrary.bundled.first { $0.id == "catppuccin-latte" })
        let payload = theme.editorPayload
        XCTAssertEqual(payload["appearance"] as? String, "light")
        XCTAssertEqual(payload["id"] as? String, "catppuccin-latte")
        XCTAssertEqual(Set((payload["tokens"] as? [String: String] ?? [:]).keys), Set(Theme.requiredTokens))
        XCTAssertTrue(JSONSerialization.isValidJSONObject(payload))
    }
}
