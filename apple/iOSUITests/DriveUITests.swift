import XCTest

/// Real touches and the keyboard in the simulator, driven from the Mac. The simulator here
/// runs without Simulator.app, so nothing else can tap: this test launches the app with the `-ios-control` probe (in the
/// folder `BASA_DRIVE_PROBE`, default `drive`; give each launch its own, since the probe numbers its steps from 001) and
/// performs gestures from `NNN.json` steps in `BASA_DRIVE_DIR` (default `/tmp/basa-drive`), answering each with
/// `NNN.result.json`, until a `quit` step or `BASA_DRIVE_MINUTES` (default 30) pass. xcodebuild hands the test the
/// variables it is given with the prefix `TEST_RUNNER_`. The probe answers the app's own state meanwhile; this only
/// touches. Points are the app's, in points from its top left. Not part of a test run: it waits for steps and passes
/// when told to quit.
///
/// Steps (`action`): `tap`, `doubleTap` (`x`, `y`); `press` (`x`, `y`, `seconds`, optional `toX`, `toY`: a press, then a
/// drag); `swipe` (`x`, `y`, `toX`, `toY`, optional `seconds`); `type` (`text`); `key` (`name`: `delete`, `return`);
/// `tapElement` (`id`: an accessibility identifier or label; the first hittable match, else the first match, which
/// XCUITest scrolls into view; `hittable: true` waits for the first match to be hittable, with no fallback);
/// `webView` (frame in app points);
/// `keyboard` (whether the software keyboard shows, and its frame); `screenshot` (written as `NNN.png`);
/// `tree` (the accessibility hierarchy as text); `quit`.
final class DriveUITests: XCTestCase {
    func testDrive() throws {
        let path = ProcessInfo.processInfo.environment["BASA_DRIVE_DIR"] ?? "/tmp/basa-drive"
        let directory = URL(fileURLWithPath: path, isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let app = XCUIApplication()
        app.launchArguments = ["-ios-control", ProcessInfo.processInfo.environment["BASA_DRIVE_PROBE"] ?? "drive"]
        app.launch()
        let minutes = Double(ProcessInfo.processInfo.environment["BASA_DRIVE_MINUTES"] ?? "") ?? 30
        let end = Date().addingTimeInterval(minutes * 60)
        var index = 1
        while Date() < end {
            let stem = String(format: "%03d", index)
            let input = directory.appending(path: stem + ".json")
            guard let data = try? Data(contentsOf: input) else {
                Thread.sleep(forTimeInterval: 0.1)
                continue
            }
            try? FileManager.default.removeItem(at: input)
            var result: [String: Any] = ["ok": true]
            let step = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
            if step["action"] as? String == "quit" {
                write(result, to: directory.appending(path: stem + ".result.json"))
                return
            }
            do {
                result.merge(try perform(step, app: app, stem: stem, directory: directory)) { $1 }
            } catch {
                result = ["ok": false, "error": String(describing: error)]
            }
            write(result, to: directory.appending(path: stem + ".result.json"))
            index += 1
        }
    }

    private struct DriveError: Error, CustomStringConvertible {
        let description: String
    }

    private func perform(_ step: [String: Any], app: XCUIApplication, stem: String, directory: URL) throws -> [String: Any] {
        func number(_ key: String) throws -> CGFloat {
            guard let value = step[key] as? NSNumber else { throw DriveError(description: "missing \(key)") }
            return CGFloat(value.doubleValue)
        }
        func point(_ x: CGFloat, _ y: CGFloat) -> XCUICoordinate {
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: y))
        }
        switch step["action"] as? String {
        case "tap":
            point(try number("x"), try number("y")).tap()
        case "doubleTap":
            point(try number("x"), try number("y")).doubleTap()
        case "press":
            let start = point(try number("x"), try number("y"))
            let seconds = (step["seconds"] as? NSNumber)?.doubleValue ?? 1
            if step["toX"] != nil {
                start.press(forDuration: seconds, thenDragTo: point(try number("toX"), try number("toY")))
            } else {
                start.press(forDuration: seconds)
            }
        case "swipe":
            let seconds = (step["seconds"] as? NSNumber)?.doubleValue ?? 0.05
            point(try number("x"), try number("y")).press(
                forDuration: seconds, thenDragTo: point(try number("toX"), try number("toY")),
                withVelocity: .fast, thenHoldForDuration: 0
            )
        case "type", "key":
            // XCUITest fails the whole test when nothing has the keyboard; the driver would stop
            guard app.keyboards.firstMatch.exists else { throw DriveError(description: "no keyboard") }
            if step["action"] as? String == "type" {
                guard let text = step["text"] as? String else { throw DriveError(description: "missing text") }
                app.typeText(text)
                break
            }
            switch step["name"] as? String {
            case "delete": app.typeText(XCUIKeyboardKey.delete.rawValue)
            case "return": app.typeText(XCUIKeyboardKey.return.rawValue)
            default: throw DriveError(description: "unknown key")
            }
        case "tapElement":
            guard let id = step["id"] as? String else { throw DriveError(description: "missing id") }
            let matches = app.descendants(matching: .any).matching(NSPredicate(format: "identifier == %@ OR label == %@", id, id))
            let element: XCUIElement
            if step["hittable"] as? Bool == true {
                let target = matches.firstMatch
                guard target.wait(for: \.isHittable, toEqual: true, timeout: 8) else {
                    throw DriveError(description: "element \(id) did not become hittable")
                }
                element = target
            } else {
                let elements = matches.allElementsBoundByIndex.filter(\.exists)
                guard let target = elements.first(where: \.isHittable) ?? elements.first else {
                    throw DriveError(description: "no element \(id)")
                }
                element = target
            }
            element.tap()
        case "webView":
            let web = app.webViews.firstMatch
            guard web.exists else { throw DriveError(description: "no web view") }
            let appFrame = app.frame
            let frame = web.frame.offsetBy(dx: -appFrame.minX, dy: -appFrame.minY)
            return ["x": frame.minX, "y": frame.minY, "width": frame.width, "height": frame.height]
        case "keyboard":
            let keyboard = app.keyboards.firstMatch
            guard keyboard.exists else { return ["shown": false] }
            let frame = keyboard.frame
            return ["shown": true, "frame": ["x": frame.minX, "y": frame.minY, "width": frame.width, "height": frame.height]]
        case "screenshot":
            let file = stem + ".png"
            try XCUIScreen.main.screenshot().pngRepresentation.write(to: directory.appending(path: file))
            return ["file": file]
        case "tree":
            return ["tree": app.debugDescription]
        default:
            throw DriveError(description: "unknown action")
        }
        return [:]
    }

    private func write(_ result: [String: Any], to url: URL) {
        guard let data = try? JSONSerialization.data(withJSONObject: result, options: [.sortedKeys]) else { return }
        try? data.write(to: url, options: .atomic)
    }
}
