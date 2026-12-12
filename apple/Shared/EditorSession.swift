import Foundation
import WebKit
import os

/// The host side of bridge v1 (spec/BRIDGE.md) for one editor web view.
///
/// Fixture mode (`initialLoad == nil`, the measurement harness): at `didFinish` it sends the index mirror and the
/// page (`loadPage` with the block tree of `fixture_page(1200)`, see `FixtureDoc`), and it answers every
/// `write` with a successful `ack` carrying a new revision.
/// Hosted mode (`PageView`): at `didFinish` it runs `initialLoad`, which delivers the first messages through
/// `deliver(_:)`; later messages go through `send(_:)`. The page feature `EditCoordinator` registers its own
/// `write`, `conflictState` and `resync` handlers on the router, so the `write` case below serves fixture mode only.
/// In both modes it routes `openPage`, `openTag` and `openToday` to its closures and keeps what the
/// harnesses and UI tests read: the time `ready` arrived, the last `metrics` and `state` replies, and a
/// record of the writes.
@MainActor
final class EditorSession: ObservableObject {
    static let fixtureLines: UInt32 = 1200
    static let fixturePageId = "page-1"

    @Published private(set) var controller: EditorWebController
    /// Incremented each time `restart()` builds a new web view.
    @Published private(set) var generation = 0
    @Published private(set) var status = "loading"
    /// Compact JSON of the last polled `state` reply (test mode), for an accessibility element.
    @Published private(set) var debugJSON = "{}"
    /// Compact JSON of what the writes carried (test mode).
    @Published private(set) var writesJSON = "[]"

    /// Host monotonic clock at the `WKWebView.load` call, and when `ready` arrived.
    private(set) var loadStartNs: UInt64 = 0
    private(set) var readyNs: UInt64?
    /// Called once per load when `ready` arrives, with the receive time.
    var onReady: ((UInt64) -> Void)?
    /// Called for every accepted bridge message after the session handled it.
    var onBridgeMessage: (([String: Any]) -> Void)?
    /// The editor asks to open a page, optionally with a search term to find in it and a heading or block anchor.
    var onOpenPage: ((_ pageId: String, _ find: String?, _ anchor: String?) -> Void)?
    /// Set by windows that can open a link in a separate tab.
    var onOpenPageInNewTab: ((_ pageId: String) -> Void)?
    /// The editor asks to open the page list of a tag (the tag without its `#`).
    var onOpenTag: ((_ tag: String) -> Void)?
    /// The editor asks to open the daily note of a local calendar date, `YYYY-MM-DD`.
    var onOpenToday: ((_ date: String) -> Void)?
    /// The editor asks to open an `.html` file of the vault (vault-relative path) as a page of its own; the answer is whether
    /// it is shown. Without a closure nothing is shown.
    var onOpenHtmlFile: ((_ path: String) -> Bool)?

    /// Hosted mode: runs when the editor has loaded; set it before `start()`. It sends the first messages itself
    /// (through `deliver(_:)`) or returns them. `nil` selects the fixture of the measurement harness.
    var initialLoad: (() async throws -> [HostMessage])?

    let router = BridgeRouter()
    private let opener: ExternalOpener
    private let ephemeral: Bool
    private let sources: SchemeSources
    private var latestState: [String: Any]?
    private var latestMetrics: [String: Any]?
    /// Fixture mode: the number of the page state the host has acknowledged, `FixtureDoc.revision(_:)`.
    private var revisionSerial = 1
    private var writeRecords: [[String: Any]] = []
    private(set) var writeCount = 0
    private var contextPageSerial = 0
    /// Fixture mode: the host's identity generation (CP-1), strictly increasing over the loads of one launch.
    private var loadGeneration = 0
    private var polling: Task<Void, Never>?
    private let log = Logger(subsystem: "dev.basa", category: "editor")

    init(
        opener: ExternalOpener = SystemOpener(), vaultRoot: URL? = nil, ephemeral: Bool = false,
        embed: @escaping @Sendable (String) -> Data? = { _ in nil }
    ) {
        self.opener = opener
        self.ephemeral = ephemeral
        let editorBundle = Bundle.main.resourceURL!.appendingPathComponent("EditorBundle", isDirectory: true)
        sources = SchemeSources(editorRoots: [editorBundle], vaultRoot: vaultRoot, embed: embed)
        controller = EditorWebController(sources: sources, opener: opener, ephemeral: ephemeral)
        registerHandlers()
        wire()
    }

    /// The fresh, empty blocks of the Korean IME test: caret at the start of the page (the table context is a
    /// two-by-two table with empty cells).
    static let contextPages: [(context: String, doc: [String: Any])] = [
        ("paragraph", FixtureDoc.emptyParagraph()),
        ("list_item", FixtureDoc.emptyListItem()),
        ("table_cell", FixtureDoc.emptyTable()),
        ("after_wikilink", FixtureDoc.emptyParagraph()),
        ("after_slash", FixtureDoc.emptyParagraph()),
        ("after_hash", FixtureDoc.emptyParagraph()),
    ]

    /// Called with each new web controller (at init and after `restart`), so features that hook the
    /// controller (navigation policy, file panels) re-attach.
    var onWire: [(EditorWebController) -> Void] = [] {
        didSet { for hook in onWire.dropFirst(oldValue.count) { hook(controller) } }
    }

    private func wire() {
        for hook in onWire { hook(controller) }
        controller.navigationPolicy.onDidFinish = { [weak self] in self?.didFinish() }
        controller.navigationPolicy.onDidFail = { [weak self] error in
            self?.status = "load failed: \(error)"
            self?.log.error("load failed \(error, privacy: .public)")
        }
        controller.bridge.onMessage = { [weak self] body, receivedNs in
            try await self?.handle(body, receivedNs: receivedNs)
        }
    }

    /// A fresh web view with the same wiring: the editor is loaded from scratch (a new `ready`).
    func restart() {
        polling?.cancel()
        controller.bridge.onMessage = nil
        controller.navigationPolicy.onDidFinish = nil
        controller = EditorWebController(sources: sources, opener: opener, ephemeral: ephemeral)
        generation += 1
        readyNs = nil
        revisionSerial = 1
        writeRecords = []
        writeCount = 0
        wire()
        start()
    }

    func start() {
        status = "loading"
        loadStartNs = HostInfo.nowNs()
        PageSwitchTrace.mark("webLoadStart")
        controller.load(Hosting.editorIndexURL)
    }

    // MARK: - Host to JS

    private func didFinish() {
        Task {
            do {
                if let initialLoad {
                    try await deliver(initialLoad())
                } else {
                    try await deliver(fixtureMessages())
                }
            } catch {
                status = "send failed: \(error)"
                log.error("send failed \(String(describing: error), privacy: .public)")
            }
        }
    }

    /// The index mirror and the first page of fixture mode.
    private func fixtureMessages() -> [HostMessage] {
        loadGeneration += 1
        return Self.fixtureMessages(generation: loadGeneration, revision: FixtureDoc.revision(revisionSerial))
    }

    /// The messages of fixture mode as the editor requires them (`editor/src/bridge/protocol.ts`): the mirror,
    /// then a `loadPage` carrying the host's `generation`.
    static func fixtureMessages(generation: Int, revision: String) -> [HostMessage] {
        [
            .mirror([
                MirrorPage(id: fixturePageId, path: "Fixture.md", title: "Fixture", icon: nil, parent: nil),
                MirrorPage(id: FixtureDoc.linkPageId, path: "Link.md", title: FixtureDoc.linkLabel, icon: nil, parent: nil),
                MirrorPage(id: "page-ideas", path: "Notes/Ideas.md", title: "Ideas", icon: "💡", parent: nil),
                MirrorPage(id: "page-journal", path: "Notes/Journal.md", title: "Journal", icon: nil, parent: "page-ideas"),
            ]),
            .loadPage(
                pageId: fixturePageId, revision: revision, doc: FixtureDoc.page(lines: fixtureLines),
                readOnly: false, readOnlyReason: nil, generation: generation
            ),
        ]
    }

    /// The acknowledgement fixture mode gives every write: applied, with the new revision.
    static func fixtureAck(requestId: String, revision: String) -> HostMessage {
        .ack(requestId: requestId, ok: true, revision: revision, error: nil, outcome: .applied)
    }

    /// Sends `messages` in order once the bundle has installed `window.basa`. `didFinish` can come
    /// while the module graph is still being evaluated (document.readyState "interactive"), so the first
    /// message waits for the bundle.
    func deliver(_ messages: [HostMessage]) async throws {
        guard !messages.isEmpty else { return }
        guard await bundleInstalled(timeout: 20) else {
            status = "bundle did not install window.basa"
            return
        }
        for message in messages { try await controller.send(message) }
        status = "page sent"
    }

    /// Sends one message and returns what the editor's `receive` returned: the reply of `patch` and `flush`,
    /// `nil` for the others. Throws when the web view cannot run the call.
    func send(_ message: HostMessage) async throws -> Any? {
        try await controller.send(message)
    }

    private func bundleInstalled(timeout: Double) async -> Bool {
        let end = HostInfo.nowNs() + UInt64(timeout * 1e9)
        let generation = self.generation
        while HostInfo.nowNs() < end && generation == self.generation {
            let installed = try? await controller.webView.callAsyncJavaScript(
                "return typeof window.basa?.receive === 'function';", contentWorld: .page
            ) as? Bool
            if installed == true { return true }
            try? await Task.sleep(for: .milliseconds(10))
        }
        return false
    }

    /// Test mode: replaces the open page by the block tree `doc` under a new page id, so the editor remounts
    /// and focuses the start of the page.
    func loadContextPage(doc: [String: Any]) {
        contextPageSerial += 1
        loadGeneration += 1
        let load = HostMessage.loadPage(
            pageId: "ctx-\(contextPageSerial)", revision: FixtureDoc.revision(0), doc: doc,
            readOnly: false, readOnlyReason: nil, generation: loadGeneration
        )
        Task { try? await controller.send(load) }
    }

    // MARK: - JS to host

    private func registerHandlers() {
        for type in ["ready", "write", "state", "metrics", "openPage", "openTag", "openToday", "openLink", "log"] {
            router.register(type) { [weak self] body in
                await self?.handleExisting(body, receivedNs: body["_hostReceivedNs"] as? UInt64 ?? HostInfo.nowNs())
            }
        }
        router.register("openHtmlFile") { [weak self] body in
            guard let path = body["path"] as? String, let open = self?.onOpenHtmlFile else { return ["ok": false] }
            return ["ok": open(path)]
        }
    }

    private func handle(_ body: [String: Any], receivedNs: UInt64) async throws -> Any? {
        var routed = body
        routed["_hostReceivedNs"] = receivedNs
        let result = try await router.route(routed)
        onBridgeMessage?(body)
        return result
    }

    private func handleExisting(_ body: [String: Any], receivedNs: UInt64) async -> Any? {
        let type = body["type"] as? String ?? ""
        switch type {
        case "ready":
            if readyNs == nil {
                readyNs = receivedNs
                PageSwitchTrace.mark("ready")
                status = "ready"
                onReady?(receivedNs)
            }
        case "write":
            recordWrite(body)
            let requestId = body["requestId"] as? String ?? ""
            revisionSerial += 1
            let ack = Self.fixtureAck(requestId: requestId, revision: FixtureDoc.revision(revisionSerial))
            Task { try? await controller.send(ack) }
        case "state":
            latestState = body
        case "metrics":
            latestMetrics = body
        case "openPage":
            if let pageId = body["pageId"] as? String {
                if body["newTab"] as? Bool == true {
                    onOpenPageInNewTab?(pageId)
                } else {
                    onOpenPage?(pageId, body["find"] as? String, body["anchor"] as? String)
                }
            } else {
                log.error("openPage without a string pageId")
            }
        case "openTag":
            if let tag = body["tag"] as? String {
                onOpenTag?(tag)
            } else {
                log.error("openTag without a string tag")
            }
        case "openToday":
            if let date = body["date"] as? String {
                onOpenToday?(date)
            } else {
                log.error("openToday without a string date")
            }
        case "openLink":
            // the reminder menu's link to System Settings when notifications are off: that one URL, no other system link
            let notificationSettings = "x-apple.systempreferences:com.apple.Notifications-Settings.extension"
            if let href = body["href"] as? String, let url = URL(string: href),
               href == notificationSettings || ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "") {
                opener.open(url)
            }
        case "log":
            let level = body["level"] as? String ?? "info"
            let text = body["text"] as? String ?? ""
            print("[editor \(level)] \(text)")
            log.notice("[editor \(level, privacy: .public)] \(text, privacy: .public)")
        default:
            break
        }
        return nil
    }

    /// What a write carried, reduced to what the tests assert: ids, order, and the text that has a bold mark.
    private func recordWrite(_ body: [String: Any]) {
        writeCount += 1
        let blocks = body["blocks"] as? [[String: Any]] ?? []
        var bold: [String] = []
        func walk(_ node: Any) {
            guard let node = node as? [String: Any] else { return }
            if let marks = node["marks"] as? [[String: Any]], marks.contains(where: { $0["type"] as? String == "bold" }),
               let text = node["text"] as? String {
                bold.append(text)
            }
            for child in node["content"] as? [Any] ?? [] { walk(child) }
        }
        blocks.forEach { walk($0["node"] as Any) }
        writeRecords.append([
            "n": writeCount,
            "requestId": body["requestId"] as? String ?? "",
            "ids": blocks.compactMap { $0["id"] as? String },
            "order": body["order"] as? [String] ?? NSNull(),
            "bold": bold,
        ])
        if writeRecords.count > 20 { writeRecords.removeFirst() }
        writesJSON = Self.compactJSON(writeRecords)
    }

    /// The last write carried only an `order` of `blockCount` blocks and no changed block: a block was moved.
    func lastWriteIsPureMove(blockCount: Int) -> Bool {
        guard let last = writeRecords.last, let order = last["order"] as? [String] else { return false }
        return order.count == blockCount && (last["ids"] as? [String] ?? []).isEmpty
    }

    /// The text that had a bold mark in the last write.
    func lastWriteBoldTexts() -> [String] { writeRecords.last?["bold"] as? [String] ?? [] }

    // MARK: - Asking the editor

    func requestState(timeout: Double = 3) async -> [String: Any]? {
        latestState = nil
        do { try await controller.send(.debugState) } catch { return nil }
        return await wait(timeout: timeout) { self.latestState }
    }

    func requestMetrics(timeout: Double = 3) async -> [String: Any]? {
        latestMetrics = nil
        do { try await controller.send(.getMetrics) } catch { return nil }
        return await wait(timeout: timeout) { self.latestMetrics }
    }

    private func wait(timeout: Double, for value: () -> [String: Any]?) async -> [String: Any]? {
        let end = HostInfo.nowNs() + UInt64(timeout * 1e9)
        while value() == nil && HostInfo.nowNs() < end { try? await Task.sleep(for: .milliseconds(15)) }
        return value()
    }

    /// Test mode: asks for `debugState` four times a second and publishes the compact JSON.
    func startPolling() {
        polling?.cancel()
        polling = Task { [weak self] in
            while !Task.isCancelled {
                if let self, let state = await self.requestState(timeout: 1) {
                    self.debugJSON = Self.compactJSON(state)
                }
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
    }

    static func compactJSON(_ value: Any) -> String {
        guard JSONSerialization.isValidJSONObject(value),
              let data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]) else { return "{}" }
        return String(decoding: data, as: UTF8.self)
    }
}
