import Foundation
import WebKit
#if os(macOS)
import AppKit
#endif

/// `-m0-perf`: one measured run per app launch.
///
/// - first editable frame: host monotonic clock from the `WKWebView.load` call (`EditorSession.start`) to the
///   receipt of the bundle's `ready` message, posted in a task after the first frame with the editor mounted,
///   editable and focused has rendered on the main thread;
/// - keystroke: the bundle's report (`editor/src/bridge/metrics.ts`), read with `getMetrics` after the typing.
///   Its primary measure is Event Timing (event to next paint) when WebKit supports it, otherwise the time to
///   the end of the next frame's rendering update; the rAF proxy of the first run is kept in the details;
/// - memory: the WebContent process's lifetime-maximum footprint after the typing (load and typing included),
///   with the current footprint in the details.
///
/// On the Mac the harness types by itself (`MacInput`). On iOS the typing is the UI test's: the harness
/// publishes `status` and the paragraph's rectangle, and finishes when the test presses the finish button.
@MainActor
final class PerfHarness: ObservableObject {
    /// "perf: loading" -> "perf: armed" (editor ready, metrics reset) -> "perf: done" (result written).
    @Published private(set) var status = "perf: loading"
    /// JSON of the paragraph the typing goes into, in viewport coordinates, published when armed.
    @Published private(set) var targetJSON = "{}"

    static let typingIntervalMs = 60
    static let typedCharacters = 240

    let session: EditorSession
    private let options: LaunchOptions
    private(set) var result: [String: Any]?
    /// Called with the finished run (the device harness collects the runs itself).
    var onResult: (([String: Any]) -> Void)?
    /// Writes each run to its own file; the device harness turns this off.
    var writesRunFile = true

    init(session: EditorSession, options: LaunchOptions) {
        self.session = session
        self.options = options
    }

    /// `restart` builds a fresh web view first (a second or third run in the same app launch).
    func start(restart: Bool = false) {
        session.onReady = { [weak self] _ in self?.arm() }
        #if os(macOS)
        Task {
            for _ in 0..<400 {
                if let window = session.controller.webView.window {
                    MacInput.prepareProbeWindow(window)
                    if restart { session.restart() } else { session.start() }
                    return
                }
                try? await Task.sleep(for: .milliseconds(50))
            }
            status = "perf: failed, no window"
        }
        #else
        if restart { session.restart() } else { session.start() }
        #endif
    }

    static let instruments: [String: String] = [
        "first_editable": "host monotonic clock (clock_gettime_nsec_np CLOCK_UPTIME_RAW): from the WKWebView.load call to receipt of the bundle's `ready` message, posted from a MessageChannel task queued in the requestAnimationFrame callback of the first frame with the editor mounted, editable and focused, so it follows that frame's rendering update on the main thread; excludes compositing and display",
        "keystroke": "bundle instrument (editor/src/bridge/metrics.ts) over every trusted keydown and beforeinput, read with getMetrics; `keystroke` holds the primary measure named by its `source`: `eventTiming` = W3C Event Timing entry duration (event timeStamp to next paint, rounded to 8 ms; events under 16 ms are counted as under 16 ms), `afterRender` = performance.now() in a MessageChannel task queued in the next requestAnimationFrame callback, i.e. after that frame's main-thread rendering update, excluding compositing and display",
        "memory": "proc_pid_rusage(RUSAGE_INFO_CURRENT).ri_lifetime_max_phys_footprint of the WebContent process serving the web view (pid from WKWebView._webProcessIdentifier), read after typing: the peak since the process started, covering load and typing, in MiB",
    ]

    /// Block 1 of the fixture page is the first paragraph: "## Section heading" is block 0.
    private func arm() {
        Task {
            try? await Task.sleep(for: .milliseconds(1000))
            try? await session.controller.send(.resetMetrics)
            guard let state = await session.requestState(),
                  let blocks = state["blocks"] as? [[String: Any]],
                  let paragraph = blocks.first(where: { ($0["index"] as? Int) == 1 }) else {
                status = "perf: failed, no paragraph on screen"
                return
            }
            targetJSON = EditorSession.compactJSON(paragraph)
            status = "perf: armed"
            #if os(macOS)
            await typeOnMac(paragraph: paragraph)
            #endif
        }
    }

    #if os(macOS)
    private func typeOnMac(paragraph: [String: Any]) async {
        let webView = session.controller.webView
        guard let window = webView.window,
              let x = (paragraph["x"] as? NSNumber)?.doubleValue, let y = (paragraph["y"] as? NSNumber)?.doubleValue else {
            status = "perf: failed, no window"
            return
        }
        MacInput.prepare(window, webView: webView)
        try? await Task.sleep(for: .milliseconds(300))
        MacInput.click(at: CGPoint(x: x + 60, y: y + 12), in: webView)
        try? await Task.sleep(for: .milliseconds(400))
        let phrase = "the quick brown fox jumps over the lazy dog, "
        let text = String(String(repeating: phrase, count: 8).prefix(Self.typedCharacters))
        let sent = await MacInput.type(text, into: window, intervalMs: Self.typingIntervalMs)
        try? await Task.sleep(for: .milliseconds(800))
        await finish(typed: sent)
    }
    #endif

    /// Reads the instruments and writes the run's result file.
    func finish(typed: Int?) async {
        let metrics = await session.requestMetrics()
        let state = await session.requestState()
        let webView = session.controller.webView
        let pid = Footprint.webContentPid(of: webView)
        let footprint = pid.flatMap { Footprint.physicalFootprint(pid: $0) }

        var run: [String: Any] = [
            "platform": HostInfo.platform,
            "device": HostInfo.device,
            "os": HostInfo.os,
            "page_lines": Int(EditorSession.fixtureLines),
            "run_index": options.runIndex,
            "keystroke": metrics?["keystroke"] ?? NSNull(),
            "keystroke_detail": metrics?["keystrokeDetail"] ?? NSNull(),
            "instruments": Self.instruments,
        ]
        if let readyNs = session.readyNs {
            run["first_editable_ms"] = Double(readyNs - session.loadStartNs) / 1e6
        }
        run["webcontent_memory_mb"] = footprint.map { Double($0.peak) / 1_048_576 } ?? NSNull()
        run["details"] = [
            "webcontent_pid": pid.map { Int($0) } ?? NSNull(),
            "webcontent_peak_footprint_bytes": footprint.map { Int($0.peak) } ?? NSNull(),
            "webcontent_footprint_after_typing_bytes": footprint.map { Int($0.current) } ?? NSNull(),
            "characters_typed_by_host": typed ?? NSNull(),
            "typing_interval_ms": typed == nil ? NSNull() : Self.typingIntervalMs as Any,
            "block_text_length": (state?["blockText"] as? String)?.count ?? NSNull(),
            "block_text": state?["blockText"] ?? NSNull(),
            "active_block_type": state?["activeBlockType"] ?? NSNull(),
            "writes_sent": session.writeCount,
            "dirty": state?["dirty"] ?? NSNull(),
            "pending_writes": state?["pendingWrites"] ?? NSNull(),
            "last_write_error": state?["lastWriteError"] ?? NSNull(),
        ] as [String: Any]
        result = run

        if writesRunFile {
            let path = options.resultPath ?? HostInfo.resultURL(named: "m0-perf-run-\(options.runIndex).json").path
            do {
                let data = try JSONSerialization.data(withJSONObject: run, options: [.prettyPrinted, .sortedKeys])
                try data.write(to: URL(fileURLWithPath: path), options: .atomic)
                print("[basa] perf result written to \(path)")
                print(String(decoding: data, as: UTF8.self))
                status = "perf: done"
            } catch {
                status = "perf: write failed \(error)"
            }
        } else {
            status = "perf: done"
        }
        onResult?(run)
        if options.exitWhenDone {
            try? await Task.sleep(for: .milliseconds(500))
            exit(0)
        }
    }
}
