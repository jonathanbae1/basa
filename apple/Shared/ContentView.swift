import SwiftUI
import WebKit
import os

/// First screen: the result of the FFI spike (a), then the editor web view.
@MainActor
final class AppModel: ObservableObject {
    let version: String
    let fixtureLines: Int
    let fixtureBytes: Int
    let options = LaunchOptions()
    let hostingTest: HostingTestRun?
    /// Present in every mode except the hosting test.
    let session: EditorSession?
    let perf: PerfHarness?
    let device: DeviceHarness?
    /// The web view of the hosting test; the other modes use `session.controller`.
    private let hostingController: EditorWebController?

    var controller: EditorWebController { session?.controller ?? hostingController! }

    init() {
        // Spike (a): both values come from the Rust core through UniFFI.
        version = coreVersion()
        let page = fixturePage(lines: 1200)
        fixtureLines = page.split(separator: "\n", omittingEmptySubsequences: false).count
        fixtureBytes = page.utf8.count
        let line = "[basa] spike-a core_version=\(version) fixture_page(1200) lines=\(fixtureLines) bytes=\(fixtureBytes)"
        print(line)
        Logger(subsystem: "dev.basa", category: "ffi").notice("\(line, privacy: .public)")

        if options.hostingTest {
            let bundleRoot = Bundle.main.resourceURL!
            let testContent = bundleRoot.appendingPathComponent("TestContent", isDirectory: true)
            let editorBundle = bundleRoot.appendingPathComponent("EditorBundle", isDirectory: true)
            let opener = RecordingOpener()
            let sources = SchemeSources(
                editorRoots: [testContent, editorBundle],
                vaultRoot: testContent.appendingPathComponent("vault", isDirectory: true),
                embed: { id in
                    try? Data(contentsOf: testContent.appendingPathComponent("embeds", isDirectory: true)
                        .appendingPathComponent("\(id).html"))
                }
            )
            let controller = EditorWebController(sources: sources, opener: opener)
            hostingController = controller
            let run = HostingTestRun(options: options, opener: opener)
            hostingTest = run
            run.attach(to: controller, testContent: testContent)
            session = nil
            perf = nil
            device = nil
        } else {
            hostingController = nil
            hostingTest = nil
            let session = EditorSession()
            self.session = session
            if options.perf {
                let harness = PerfHarness(session: session, options: options)
                perf = harness
                harness.start()
            } else {
                perf = nil
            }
            if options.device {
                let harness = DeviceHarness(session: session)
                device = harness
                harness.start()
            } else {
                device = nil
            }
            if !options.perf && !options.device { session.start() }
            if options.testMode { session.startPolling() }
        }
    }
}

struct ContentView: View {
    @StateObject private var model = AppModel()

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("Basa").font(.headline)
                Spacer()
                VStack(alignment: .trailing, spacing: 0) {
                    Text(verbatim: "core_version: " + model.version)
                        .accessibilityIdentifier("ffi-version")
                    Text(verbatim: "fixture_page(1200): " + String(model.fixtureLines) + " lines, " + String(model.fixtureBytes) + " bytes")
                        .accessibilityIdentifier("ffi-lines")
                }
                .font(.caption2)
            }
            if let run = model.hostingTest {
                HostingStatus(run: run)
            }
            if let session = model.session {
                SessionArea(session: session, perf: model.perf, testMode: model.options.testMode)
            } else {
                EditorWebView(controller: model.controller)
                    .border(Color.secondary.opacity(0.4))
            }
            if let device = model.device {
                DeviceHarnessView(harness: device)
            }
            if let run = model.hostingTest {
                YouTubeHTTPSView(page: run.httpsPage)
                    .frame(height: 180)
                    .border(Color.secondary.opacity(0.4))
            }
        }
        .padding(model.session == nil ? 16 : 8)
    }
}

/// The editor web view with the controls and accessibility elements of the harnesses around it.
private struct SessionArea: View {
    @ObservedObject var session: EditorSession
    let perf: PerfHarness?
    let testMode: Bool

    var body: some View {
        if let perf {
            PerfStatus(perf: perf)
        }
        if testMode {
            TestControls(session: session)
        }
        EditorWebView(controller: session.controller)
            .id(session.generation)
            .border(Color.secondary.opacity(0.4))
            .overlay(alignment: .topLeading) {
                if testMode {
                    VStack(spacing: 0) {
                        probe(id: "debug-state", value: session.debugJSON)
                        probe(id: "debug-writes", value: session.writesJSON)
                    }
                }
            }
    }

    /// A 2-point element that tests read through its accessibility value.
    private func probe(id: String, value: String) -> some View {
        Color.clear
            .frame(width: 2, height: 2)
            .accessibilityElement()
            .accessibilityIdentifier(id)
            .accessibilityValue(value)
    }
}

private struct PerfStatus: View {
    @ObservedObject var perf: PerfHarness
    var body: some View {
        HStack {
            Text(perf.status)
                .font(.caption2)
                .accessibilityIdentifier("perf-status")
                .accessibilityValue(perf.targetJSON)
            #if os(iOS)
            Button("finish run") { Task { await perf.finish(typed: nil) } }
                .font(.caption2)
                .accessibilityIdentifier("perf-finish")
            #endif
        }
    }
}

private struct TestControls: View {
    let session: EditorSession
    var body: some View {
        HStack {
            Button("paragraph") { session.loadContextPage(doc: FixtureDoc.emptyParagraph()) }
                .accessibilityIdentifier("load-paragraph")
            Button("list") { session.loadContextPage(doc: FixtureDoc.emptyListItem()) }
                .accessibilityIdentifier("load-list")
            Button("table") { session.loadContextPage(doc: FixtureDoc.emptyTable()) }
                .accessibilityIdentifier("load-table")
            Button("fixture") { session.loadContextPage(doc: FixtureDoc.page(lines: EditorSession.fixtureLines)) }
                .accessibilityIdentifier("load-fixture")
        }
        .font(.caption2)
        .buttonStyle(.bordered)
    }
}

private struct HostingStatus: View {
    @ObservedObject var run: HostingTestRun
    var body: some View {
        Text(run.status)
            .font(.footnote)
            .accessibilityIdentifier("hosting-status")
    }
}
