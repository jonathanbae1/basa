import XCTest

/// Korean IME on the simulator: the sentence is typed by tapping the keys of the iOS Korean
/// 2-set (Dubeolsik) software keyboard, one jamo at a time, so the system composes the syllables and the web
/// view receives real composition events. `typeText` is used only for the trigger characters `[[`, `/` and `#`,
/// on the English keyboard, never for Hangul.
///
/// Each attempt starts in a fresh empty block (the app's test-mode buttons load a one-block page). The
/// result of each attempt is read through the bridge `debugState` (`blockText`, `caretAtBlockEnd`) and written
/// to /tmp/m0-ime-simulator.json.
final class KoreanIMEUITests: XCTestCase {
    static let sentence = "한국어 입력을 시험합니다"
    static let outputPath = "/tmp/m0-ime-simulator.json"

    struct Context {
        var name: String
        var button: String
        var trigger: String?
    }

    static let contexts = [
        Context(name: "paragraph", button: "load-paragraph", trigger: nil),
        Context(name: "list_item", button: "load-list", trigger: nil),
        Context(name: "table_cell", button: "load-table", trigger: nil),
        Context(name: "after_wikilink", button: "load-paragraph", trigger: "[["),
        Context(name: "after_slash", button: "load-paragraph", trigger: "/"),
        Context(name: "after_hash", button: "load-paragraph", trigger: "#"),
    ]

    var app: XCUIApplication!

    func testKoreanSentenceInEveryContext() throws {
        continueAfterFailure = true
        app = XCUIApplication()
        app.launchArguments = ["-m0-test-mode", "YES"]
        app.launch()
        XCTAssertNotNil(app.waitForState(timeout: 60) { $0["pageId"] as? String == "page-1" }, "editor did not load")

        // `TEST_RUNNER_M0_ONLY=paragraph,list_item` and `TEST_RUNNER_M0_ATTEMPTS=1` narrow a trial run; a full
        // run uses neither
        let only = ProcessInfo.processInfo.environment["M0_ONLY"]?.split(separator: ",").map(String.init)
        let attemptCount = ProcessInfo.processInfo.environment["M0_ATTEMPTS"].flatMap(Int.init) ?? 3
        var contexts: [String: [[String: Any]]] = [:]
        var previousPage = "page-1"
        for context in Self.contexts where only?.contains(context.name) ?? true {
            var attempts: [[String: Any]] = []
            for attempt in 1...attemptCount {
                let attemptRecord = try runAttempt(context, attempt: attempt, previousPage: &previousPage)
                attempts.append(attemptRecord)
                print("[ime] \(context.name) #\(attempt): \(attemptRecord)")
            }
            contexts[context.name] = attempts
        }

        let result: [String: Any] = [
            "platform": "simulator",
            "input_method": "iOS Korean 2-set (Dubeolsik) software keyboard, jamo keys tapped through XCUITest; triggers typed on the English keyboard",
            "sentence": Self.sentence,
            "contexts": contexts,
        ]
        let data = try JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys])
        try data.write(to: URL(fileURLWithPath: Self.outputPath), options: .atomic)
        let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    // MARK: - One attempt

    private func runAttempt(_ context: Context, attempt: Int, previousPage: inout String) throws -> [String: Any] {
        app.buttons[context.button].tap()
        let loaded = app.waitForState { ($0["pageId"] as? String).map { $0 != previousPage && $0.hasPrefix("ctx-") } ?? false }
        let state = try XCTUnwrap(loaded, "\(context.name) #\(attempt): the fresh block did not load")
        previousPage = state["pageId"] as? String ?? previousPage
        Thread.sleep(forTimeInterval: 0.6)

        try focusBlock(context, state: app.debugState())
        if let trigger = context.trigger {
            try useKeyboard(korean: false)
            app.typeText(trigger)
        }
        try useKeyboard(korean: true)
        try typeSentence()
        Thread.sleep(forTimeInterval: 1.0)
        let before = app.debugState()

        // the last syllable is still being composed; moving to another keyboard commits it, as a person would
        // when they carry on in another language
        try useKeyboard(korean: false)
        Thread.sleep(forTimeInterval: 0.8)
        let after = app.debugState()

        var text = after["blockText"] as? String ?? ""
        if let trigger = context.trigger, text.hasPrefix(trigger) { text.removeFirst(trigger.count) }
        var textBefore = before["blockText"] as? String ?? ""
        if let trigger = context.trigger, textBefore.hasPrefix(trigger) { textBefore.removeFirst(trigger.count) }
        return [
            "typed_text": text,
            "cursor_ok": after["caretAtBlockEnd"] as? Bool ?? false,
            "raw_block_text": after["blockText"] ?? NSNull(),
            "block_path": after["activeBlockPath"] ?? NSNull(),
            "text_before_commit": textBefore,
            "cursor_ok_before_commit": before["caretAtBlockEnd"] as? Bool ?? false,
        ]
    }

    /// Puts the caret into the empty block with a tap, so the software keyboard comes up.
    private func focusBlock(_ context: Context, state: [String: Any]) throws {
        let rect = try XCTUnwrap(app.block(0, in: state), "\(context.name): block 0 not on screen")
        switch context.name {
        case "table_cell":
            // the empty body cell: lower half of the first column
            app.tap(atScreen: CGPoint(x: rect.minX + rect.width * 0.25, y: rect.minY + rect.height * 0.75))
        case "list_item":
            app.tap(atScreen: CGPoint(x: rect.minX + 40, y: rect.midY))
        default:
            app.tap(atScreen: CGPoint(x: rect.minX + 30, y: rect.midY))
        }
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10), "\(context.name): no keyboard after tapping the block")
    }

    // MARK: - Keyboard

    private var keyboardIsKorean: Bool { app.keyboards.keys["ㅂ"].exists }

    /// Cycles with the globe key until the wanted keyboard shows.
    private func useKeyboard(korean: Bool) throws {
        for _ in 0..<4 {
            if keyboardIsKorean == korean { return }
            let next = app.buttons["Next keyboard"]
            if !next.waitForExistence(timeout: 5) {
                try? app.debugDescription.write(toFile: "/tmp/m0-kbd-dump.txt", atomically: true, encoding: .utf8)
                XCTFail("no Next keyboard key (hierarchy in /tmp/m0-kbd-dump.txt)")
                return
            }
            next.tap()
            Thread.sleep(forTimeInterval: 0.5)
        }
        XCTFail("could not reach the \(korean ? "Korean" : "English") keyboard")
    }

    private func typeSentence() throws {
        let keys = app.keyboards.keys
        for character in Self.sentence {
            if character == " " {
                let space = keys["space"].exists ? keys["space"] : keys["스페이스"]
                XCTAssertTrue(space.exists, "no space key: \(app.keyboards.firstMatch.debugDescription)")
                space.tap()
                continue
            }
            for jamo in Jamo.keys(for: character) {
                if jamo.shifted { app.keyboards.buttons["shift"].tap() }
                let key = keys[jamo.label]
                XCTAssertTrue(key.exists, "no key \(jamo.label)")
                key.tap()
            }
        }
    }
}

/// Hangul syllable -> the keys of the 2-set keyboard: initial, vowel (compound vowels are two keys), final
/// (compound finals are two keys). Doubled consonants and ㅒ ㅖ sit on the shift layer.
enum Jamo {
    struct Key { var label: String; var shifted: Bool }

    private static let initials = Array("ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ")
    private static let vowels = Array("ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ")
    private static let finals: [String] = ["", "ㄱ", "ㄲ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ",
                                           "ㄹㅅ", "ㄹㅌ", "ㄹㅍ", "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅆ", "ㅇ", "ㅈ", "ㅊ",
                                           "ㅋ", "ㅌ", "ㅍ", "ㅎ"]
    private static let compoundVowels: [Character: String] = ["ㅘ": "ㅗㅏ", "ㅙ": "ㅗㅐ", "ㅚ": "ㅗㅣ", "ㅝ": "ㅜㅓ",
                                                              "ㅞ": "ㅜㅔ", "ㅟ": "ㅜㅣ", "ㅢ": "ㅡㅣ"]
    private static let shiftLayer: Set<Character> = ["ㄲ", "ㄸ", "ㅃ", "ㅆ", "ㅉ", "ㅒ", "ㅖ"]

    static func keys(for syllable: Character) -> [Key] {
        guard let scalar = syllable.unicodeScalars.first, (0xAC00...0xD7A3).contains(scalar.value) else {
            return [Key(label: String(syllable), shifted: false)]
        }
        let index = Int(scalar.value - 0xAC00)
        let initial = initials[index / 588]
        let vowel = vowels[(index % 588) / 28]
        let final = finals[index % 28]
        var jamo: [Character] = [initial]
        jamo += compoundVowels[vowel].map(Array.init) ?? [vowel]
        jamo += Array(final)
        return jamo.map { Key(label: String($0), shifted: shiftLayer.contains($0)) }
    }
}
