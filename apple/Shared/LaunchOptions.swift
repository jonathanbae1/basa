import Foundation

/// Launch arguments:
/// `-m0-hosting-test` runs the hosting test pages from TestContent;
/// `-m0-perf` runs the performance harness once (first editable frame, keystroke-to-paint, WebContent memory);
/// `-m0-run-index <n>` numbers that run in its result file;
/// `-m0-test-mode` adds the controls and accessibility elements the UI tests use (context pages, debug state);
/// `-m0-device` shows the on-device harness for the user (perf, Korean IME, touch);
/// `-m0-result-path <file>` overrides where a result JSON is written;
/// `-m0-youtube-variant <name>` selects the player URL variant of the hosting test;
/// `-m0-exit-when-done` ends the process after the result is written.
/// On macOS, AppKit reads `-key value` pairs as defaults and opens any leftover argument as a document,
/// which suppresses the window; write every flag with a value there (`-m0-perf YES`).
struct LaunchOptions {
    var hostingTest: Bool
    var perf: Bool
    var testMode: Bool
    var device: Bool
    var runIndex: Int
    var resultPath: String?
    var youtubeVariant: String
    var exitWhenDone: Bool

    init(arguments: [String] = ProcessInfo.processInfo.arguments) {
        func value(after flag: String) -> String? {
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else { return nil }
            return arguments[index + 1]
        }
        hostingTest = arguments.contains("-m0-hosting-test")
        perf = arguments.contains("-m0-perf")
        testMode = arguments.contains("-m0-test-mode")
        device = arguments.contains("-m0-device")
        runIndex = value(after: "-m0-run-index").flatMap(Int.init) ?? 1
        resultPath = value(after: "-m0-result-path")
        youtubeVariant = value(after: "-m0-youtube-variant") ?? "origin"
        exitWhenDone = arguments.contains("-m0-exit-when-done")
    }
}
