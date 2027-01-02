import XCTest
@testable import Basa

final class LocalizationTests: XCTestCase {
    private func korean() throws -> [String: String] {
        let url = try XCTUnwrap(Bundle.main.url(forResource: "Localizable", withExtension: "strings", subdirectory: nil,
                                                localization: "ko"))
        return try XCTUnwrap(NSDictionary(contentsOf: url) as? [String: String])
    }

    /// The argument types of a format, in argument order.
    private func arguments(_ format: String) throws -> [String] {
        let pattern = try NSRegularExpression(pattern: "%(?:(\\d+)\\$)?(lld|llu|lf|u|d|@|%)")
        let text = format as NSString
        var ordered: [(position: Int, type: String)] = []
        var next = 1
        for match in pattern.matches(in: format, range: NSRange(location: 0, length: text.length)) {
            let type = text.substring(with: match.range(at: 2))
            if type == "%" { continue }
            let position = match.range(at: 1).location == NSNotFound ? next : Int(text.substring(with: match.range(at: 1))) ?? 0
            ordered.append((position, type))
            next += 1
        }
        return ordered.sorted { $0.position < $1.position }.map(\.type)
    }

    /// A translation that takes other arguments than its key would crash or print garbage.
    func testKoreanTakesTheArgumentsOfItsKeys() throws {
        let strings = try korean()
        XCTAssertGreaterThan(strings.count, 900)
        for (key, value) in strings {
            XCTAssertEqual(try arguments(value), try arguments(key), key)
        }
    }

    func testShellWordsFollowTheDesktop() throws {
        let strings = try korean()
        XCTAssertEqual(strings["Tasks"], "할 일")
        XCTAssertEqual(strings["Inbox"], "받은 편지함")
        XCTAssertEqual(strings["Calendar"], "캘린더")
        XCTAssertEqual(strings["Notebook Canvas"], "노트 캔버스")
    }

    func testLanguageChoiceIsThePerAppOverride() throws {
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        addTeardownBlock { defaults.removePersistentDomain(forName: suite) }
        XCTAssertEqual(AppLanguage.stored(in: defaults, domain: suite), .system)
        AppLanguage.korean.store(in: defaults)
        XCTAssertEqual(AppLanguage.stored(in: defaults, domain: suite), .korean)
        XCTAssertEqual(defaults.stringArray(forKey: "AppleLanguages"), ["ko"])
        AppLanguage.system.store(in: defaults)
        XCTAssertEqual(AppLanguage.stored(in: defaults, domain: suite), .system)
    }
}
