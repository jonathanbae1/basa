import SwiftUI
#if os(iOS)
import UIKit
#endif

/// `-m0-device`: the harness run by hand on a device.
/// On a real iPhone it has Perf, Korean, Touch and Files tabs and writes `perf-iphone.json`, `ime-iphone.json` and
/// `touch-iphone.json`. On the Mac it has the Korean and Files tabs and writes `ime-mac.json`: the Mac's Korean
/// input source is system-wide state, so the person selects it and types; nothing is synthesized.
/// The harness reads the editor through `debugState` and `getMetrics` and decides each result by the rules
/// written next to it.
@MainActor
final class DeviceHarness: ObservableObject {
    enum Tab: String, CaseIterable, Identifiable {
        case perf = "Perf", ime = "Korean", touch = "Touch", files = "Files"
        var id: String { rawValue }
    }

    #if os(iOS)
    static let platform = "iphone"
    static let tabs: [Tab] = Tab.allCases
    static let imeMethod = "iOS Korean 2-set (Dubeolsik) software keyboard, typed by the person on the device"
    #else
    static let platform = "mac"
    static let tabs: [Tab] = [.ime, .files]
    static let imeMethod = "macOS Korean 2-Set input source (com.apple.inputmethod.Korean.2SetKorean), typed by the person"
    #endif
    static let perfFile = "perf-\(platform).json"
    static let imeFile = "ime-\(platform).json"
    static let touchFile = "touch-\(platform).json"

    static let sentence = "한국어 입력을 시험합니다"
    static let triggers = ["after_wikilink": "[[", "after_slash": "/", "after_hash": "#"]

    let session: EditorSession
    @Published var tab: Tab = tabs[0]
    @Published var panelOpen = true
    @Published var message = ""

    // MARK: perf
    @Published private(set) var perf: PerfHarness?
    @Published private(set) var perfRuns: [[String: Any]] = []
    @Published private(set) var liveSamples = 0
    @Published var memoryText = ""
    private var live: Task<Void, Never>?

    // MARK: Korean IME
    @Published var imeContext = EditorSession.contextPages[0].context
    @Published private(set) var imeResults: [String: [[String: Any]]] = [:]

    // MARK: touch
    @Published private(set) var touchResults: [String: Bool] = ["caret": false, "range_selection": false,
                                                                 "long_press_block_move": false, "formatting": false]
    private var baseline: [String: Any]?

    init(session: EditorSession) {
        self.session = session
        perfRuns = Self.readJSON(Self.perfFile)?["runs"] as? [[String: Any]] ?? []
        imeResults = (Self.readJSON(Self.imeFile)?["contexts"] as? [String: [[String: Any]]]) ?? [:]
        if let saved = Self.readJSON(Self.touchFile) as? [String: Bool] { touchResults = saved }
    }

    func start() {
        #if os(iOS)
        startPerfRun(restart: false)
        #else
        session.start()
        #endif
    }

    // MARK: - Files

    static func url(_ name: String) -> URL { HostInfo.resultURL(named: name) }

    static func readJSON(_ name: String) -> [String: Any]? {
        guard let data = try? Data(contentsOf: url(name)) else { return nil }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }

    private func writeJSON(_ name: String, _ object: [String: Any]) {
        do {
            let data = try JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys])
            try data.write(to: Self.url(name), options: .atomic)
        } catch {
            message = "write \(name) failed: \(error)"
        }
    }

    var existingFiles: [URL] {
        (Self.tabs.contains(.perf) ? [Self.perfFile, Self.imeFile, Self.touchFile] : [Self.imeFile]).map(Self.url)
            .filter { FileManager.default.fileExists(atPath: $0.path) }
    }

    // MARK: - Perf

    /// A fresh web view and a fresh measurement. Kill and relaunch the app between runs for a cold start.
    func startPerfRun(restart: Bool) {
        live?.cancel()
        let harness = PerfHarness(session: session, options: LaunchOptions())
        harness.writesRunFile = false
        harness.onResult = { [weak self] run in self?.perfFinished(run) }
        perf = harness
        liveSamples = 0
        harness.start(restart: restart)
        live = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                guard let self, self.perf?.status == "perf: armed" else { continue }
                let metrics = await self.session.requestMetrics(timeout: 1)
                self.liveSamples = (metrics?["keystroke"] as? [String: Any])?["samples"] as? Int ?? self.liveSamples
            }
        }
    }

    func finishPerfRun() {
        guard let perf, perf.status == "perf: armed" else { return }
        Task { await perf.finish(typed: nil) }
    }

    private func perfFinished(_ run: [String: Any]) {
        var run = run
        run["run_index"] = perfRuns.count + 1
        if run["webcontent_memory_mb"] is NSNull {
            run["memory_source"] = "unavailable in the app on a device; enter the Xcode reading"
        }
        perfRuns.append(run)
        writePerf()
        message = "run \(perfRuns.count) recorded"
    }

    func setMemoryOfLastRun() {
        guard var run = perfRuns.last, let value = Double(memoryText.replacingOccurrences(of: ",", with: ".")) else {
            message = "enter the memory in MB as a number"
            return
        }
        run["webcontent_memory_mb"] = value
        run["memory_source"] = "entered by the person from Xcode (Debug navigator or Instruments), WebContent process"
        perfRuns[perfRuns.count - 1] = run
        writePerf()
        message = "memory of run \(perfRuns.count) set to \(value) MB"
    }

    func resetPerf() {
        perfRuns = []
        writePerf()
        message = "perf runs cleared"
    }

    private func writePerf() {
        var instruments = PerfHarness.instruments
        instruments["memory"] = "WebContent process footprint: " + PerfHarness.instruments["memory"]!
            + "; on a device the sandbox refuses that call, so the person's reading of the com.apple.WebKit.WebContent process in Xcode (Debug navigator memory, or Instruments) is entered per run (memory_source says which)"
        writeJSON(Self.perfFile, [
            "platform": Self.platform, "device": HostInfo.device, "os": HostInfo.os,
            "page_lines": Int(EditorSession.fixtureLines), "runs": perfRuns, "instruments": instruments,
        ])
    }

    // MARK: - Korean IME

    func loadImeBlock() {
        guard let page = EditorSession.contextPages.first(where: { $0.context == imeContext }) else { return }
        session.loadContextPage(doc: page.doc)
        let trigger = Self.triggers[imeContext].map { " First type \($0) on the English keyboard." } ?? ""
        message = "Tap the empty block.\(trigger) Then switch to the Korean 2-set keyboard and type the sentence."
    }

    func recordImeAttempt() {
        Task {
            guard let state = await session.requestState() else {
                message = "no state from the editor"
                return
            }
            var text = state["blockText"] as? String ?? ""
            if let trigger = Self.triggers[imeContext], text.hasPrefix(trigger) { text.removeFirst(trigger.count) }
            let attempt: [String: Any] = [
                "typed_text": text,
                "cursor_ok": state["caretAtBlockEnd"] as? Bool ?? false,
                "block_path": state["activeBlockPath"] ?? NSNull(),
                "raw_block_text": state["blockText"] ?? NSNull(),
            ]
            var list = imeResults[imeContext] ?? []
            if list.count >= 3 { list.removeAll() }
            list.append(attempt)
            imeResults[imeContext] = list
            writeIme()
            message = "\(imeContext) attempt \(list.count): \(text == Self.sentence ? "text exact" : "text differs") / cursor \(attempt["cursor_ok"] as? Bool == true ? "at end" : "moved")"
        }
    }

    private func writeIme() {
        writeJSON(Self.imeFile, [
            "platform": Self.platform,
            "input_method": Self.imeMethod,
            "sentence": Self.sentence,
            "contexts": imeResults,
        ])
    }

    // MARK: - Touch

    func prepareTouch() {
        session.loadContextPage(doc: FixtureDoc.page(lines: EditorSession.fixtureLines))
        Task {
            try? await Task.sleep(for: .milliseconds(1500))
            baseline = await session.requestState()
            message = "Fresh page loaded. Do the gesture, then press its Verify button."
        }
    }

    func verify(_ key: String) {
        Task {
            guard let state = await session.requestState(), let baseline else {
                message = "press Prepare first"
                return
            }
            let from = state["selectionFrom"] as? Int ?? 0
            let to = state["selectionTo"] as? Int ?? 0
            var ok = false
            switch key {
            case "caret":
                // a caret (empty selection) somewhere in a paragraph, not where the page opened
                ok = from == to && state["activeBlockType"] as? String == "paragraph" && from != baseline["selectionFrom"] as? Int
            case "range_selection":
                ok = from != to && !(state["selectedText"] as? String ?? "").isEmpty
            case "long_press_block_move":
                // a write that carries `order` with the whole page's block count and no changed block: a pure move
                ok = session.lastWriteIsPureMove(blockCount: baseline["blockCount"] as? Int ?? -1)
            case "formatting":
                let selected = state["selectedText"] as? String ?? ""
                ok = !selected.isEmpty && session.lastWriteBoldTexts().contains(selected)
            default: break
            }
            touchResults[key] = ok
            writeJSON(Self.touchFile, touchResults)
            message = "\(key): \(ok ? "yes" : "no")"
        }
    }
}

struct DeviceHarnessView: View {
    @ObservedObject var harness: DeviceHarness

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Picker("", selection: $harness.tab) {
                    ForEach(DeviceHarness.tabs) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)
                Button(harness.panelOpen ? "hide" : "show") { harness.panelOpen.toggle() }
                    .font(.caption)
            }
            if harness.panelOpen {
                switch harness.tab {
                case .perf: PerfPanel(harness: harness)
                case .ime: ImePanel(harness: harness)
                case .touch: TouchPanel(harness: harness)
                case .files: FilesPanel(harness: harness)
                }
            }
            Text(harness.message).font(.caption2).foregroundStyle(.secondary)
                .accessibilityIdentifier("device-message")
        }
        .padding(6)
        .background(Color.secondary.opacity(0.12))
    }
}

private struct PerfPanel: View {
    @ObservedObject var harness: DeviceHarness
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("1. Wait for \"armed\". 2. Tap inside the second block (the paragraph). 3. Type at least 200 characters with the on-screen keyboard. 4. Finish run. Three runs; relaunch the app between runs for cold starts.")
                .font(.caption2)
            if let perf = harness.perf { PerfLine(perf: perf, samples: harness.liveSamples, runs: harness.perfRuns.count) }
            HStack {
                Button("Finish run") { harness.finishPerfRun() }
                Button("New run") { harness.startPerfRun(restart: true) }
                Button("Clear") { harness.resetPerf() }
            }
            .buttonStyle(.bordered)
            .font(.caption)
            HStack {
                TextField("WebContent MB from Xcode", text: $harness.memoryText)
                    #if os(iOS)
                    .keyboardType(.decimalPad)
                    #endif
                    .textFieldStyle(.roundedBorder)
                    .font(.caption)
                Button("Set on last run") { harness.setMemoryOfLastRun() }
                    .font(.caption)
            }
        }
    }
}

private struct PerfLine: View {
    @ObservedObject var perf: PerfHarness
    let samples: Int
    let runs: Int
    var body: some View {
        Text("\(perf.status), keystroke samples so far: \(samples), runs recorded: \(runs)/3")
            .font(.caption.bold())
    }
}

private struct ImePanel: View {
    @ObservedObject var harness: DeviceHarness
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Sentence: \(DeviceHarness.sentence). Three attempts per context, each in a fresh block (Load block).")
                .font(.caption2)
            Picker("Context", selection: $harness.imeContext) {
                ForEach(EditorSession.contextPages, id: \.context) { Text($0.context).tag($0.context) }
            }
            .pickerStyle(.menu)
            HStack {
                Button("Load block") { harness.loadImeBlock() }
                Button("Record attempt") { harness.recordImeAttempt() }
                Text("done: \(harness.imeResults[harness.imeContext]?.count ?? 0)/3").font(.caption)
            }
            .buttonStyle(.bordered)
            .font(.caption)
        }
    }
}

private struct TouchPanel: View {
    @ObservedObject var harness: DeviceHarness
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button("Prepare (fresh page)") { harness.prepareTouch() }
                .buttonStyle(.bordered).font(.caption)
            row("caret", "Tap inside a paragraph")
            row("range_selection", "Double-tap a word, or drag the selection handles")
            row("long_press_block_move", "Tap a block, long-press its handle, drag it below the next block")
            row("formatting", "Select a word, press Bold in the toolbar")
        }
    }

    private func row(_ key: String, _ text: String) -> some View {
        HStack {
            Text(text).font(.caption2)
            Spacer()
            Button("Verify") { harness.verify(key) }.buttonStyle(.bordered).font(.caption)
            Text(harness.touchResults[key] == true ? "yes" : "no").font(.caption.bold())
        }
    }
}

private struct FilesPanel: View {
    @ObservedObject var harness: DeviceHarness
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(harness.existingFiles.isEmpty ? "Result files are written next to the app's data." : harness.existingFiles.map(\.path).joined(separator: "\n"))
                .textSelection(.enabled)
                .font(.caption2)
            let files = harness.existingFiles
            if files.isEmpty {
                Text("No result file yet.").font(.caption)
            } else {
                ShareLink(items: files) { Label("Share \(files.count) result file(s)", systemImage: "square.and.arrow.up") }
                    .font(.caption)
            }
        }
    }
}
