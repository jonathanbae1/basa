import Foundation
import SwiftUI
import WebKit

/// Hosting test (`-m0-hosting-test`): loads `basa://editor/hosting-test.html`, which exercises the
/// scheme handler, the CSP, the bridge and the navigation policy, and writes the outcome as JSON.
/// The host side of every check is recorded here (what the handler served, what the policy decided,
/// what the bridge rejected); the page only contributes what the web view alone can observe.
@MainActor
final class HostingTestRun: ObservableObject {
    static let externalLinkURL = "https://example.org/basa-external-link"
    static let embedTopNavigationURL = "https://example.com/basa-embed-top-navigation"

    @Published private(set) var status = "hosting test: loading"
    @Published private(set) var finished = false

    private let options: LaunchOptions
    private let opener: RecordingOpener
    private var served: [ServedRequest] = []
    private var decisions: [NavigationDecision] = []
    private var rejections: [BridgeRejection] = []
    private var acceptedTypes: [String] = []
    private var probes: [String: [String: Any]] = [:]
    private var hostMessageEcho: [String: Any]?
    private weak var controller: EditorWebController?
    let httpsPage = YouTubeHTTPSPage()
    private var pageDone = false
    private var httpsResult: [String: Any]?
    private var timeout: Task<Void, Never>?

    init(options: LaunchOptions, opener: RecordingOpener) {
        self.options = options
        self.opener = opener
    }

    func attach(to controller: EditorWebController, testContent: URL) {
        self.controller = controller
        httpsPage.onResult = { [weak self] result in
            self?.httpsResult = result
            self?.finishIfComplete()
        }
        httpsPage.start(testContent: testContent)
        controller.schemeHandler.onServed = { [weak self] in self?.served.append($0) }
        controller.navigationPolicy.onDecision = { [weak self] in self?.decisions.append($0) }
        controller.bridge.onRejected = { [weak self] in self?.rejections.append($0) }
        controller.bridge.onMessage = { [weak self] body, _ in await self?.handle(body) }
        let query = "yt=\(options.youtubeVariant)"
        controller.load(URL(string: "basa://editor/hosting-test.html?\(query)")!)
        timeout = Task { [weak self] in
            try? await Task.sleep(for: .seconds(150))
            self?.finish(reason: "timeout")
        }
    }

    private func handle(_ body: [String: Any]) async -> Any? {
        let type = body["type"] as? String ?? ""
        acceptedTypes.append(type)
        switch type {
        case "hostingProbe":
            if let name = body["name"] as? String {
                probes[name] = body
                status = "hosting test: \(probes.keys.sorted().joined(separator: ", "))"
            }
        case "hostingReady":
            // Exercise a host -> JS helper; the page echoes what it received in a probe.
            Task { try? await controller?.send(.resetMetrics) }
        case "hostingDone":
            // Give the navigation policy and the scheme handler a moment to report their last events.
            Task {
                try? await Task.sleep(for: .seconds(1))
                pageDone = true
                finishIfComplete()
            }
        default:
            break
        }
        return ["ok": true]
    }

    // MARK: - Result

    private func finishIfComplete() {
        if pageDone && httpsResult != nil { finish(reason: "done") }
    }

    private func probe(_ name: String) -> [String: Any] { probes[name] ?? [:] }

    private func finish(reason: String) {
        guard !finished else { return }
        finished = true
        timeout?.cancel()

        let image = probe("image")
        let audio = probe("audio")
        let youtube = probe("youtube")
        let embed = probe("embed")
        let embedDetail = embed["detail"] as? [String: Any] ?? [:]
        let embedBridge = (embedDetail["bridge"] as? [String: Any])?["outcome"] as? String
        let embedNav = embedDetail["nav"] as? [String: Any] ?? [:]
        let ytDetail = youtube["detail"] as? [String: Any] ?? [:]

        func servedStatus(_ suffix: String, range: Bool) -> [ServedRequest] {
            served.filter { $0.host == Hosting.filesHost && $0.path.hasSuffix(suffix) && (!range || $0.range != nil) }
        }
        let imageLoaded = (image["ok"] as? Bool) == true && servedStatus("test-image.png", range: false).contains { $0.status == 200 }
        let audioRange206 = (audio["ok"] as? Bool) == true && servedStatus("test-audio.m4a", range: true).contains { $0.status == 206 }
        let youtubeInEditor = (youtube["ok"] as? Bool) == true && (ytDetail["errors"] as? [Any] ?? []).isEmpty
        let youtubeHTTPS = (httpsResult?["ok"] as? Bool) == true
        let youtubePlaying = youtubeInEditor || youtubeHTTPS
        let youtubeRoute = youtubeInEditor ? "iframe in basa://editor page"
            : youtubeHTTPS ? "player document with https base URL (own web view)" : "none"
        let cdnRan = (embedDetail["cdnVersion"] as? String)?.isEmpty == false
        let embedRejections = rejections.filter { !$0.isMainFrame }
        let bridgeBlocked = (embedBridge == "rejected" || embedBridge == "no-handler")
            && embedRejections.allSatisfy { !$0.isMainFrame }
            && (embedBridge == "no-handler" || !embedRejections.isEmpty)
        let embedNavURL = Self.embedTopNavigationURL
        let embedNavAttempted = (embedNav["attempted"] as? Bool) == true
        let embedNavReached = decisions.filter { $0.url == embedNavURL }
        let mainURL = controller?.webView.url?.absoluteString ?? ""
        let embedNavBlocked = embedNavAttempted
            && mainURL.hasPrefix("basa://editor/hosting-test.html")
            && !embedNavReached.contains { $0.allowed }
            && !opener.opened.contains { $0.absoluteString == embedNavURL }
        let externalURL = Self.externalLinkURL
        let external = decisions.contains { $0.url == externalURL && $0.targetIsMainFrame && !$0.allowed && $0.openedExternally }
            && opener.opened.contains { $0.absoluteString == externalURL }

        var result: [String: Any] = [
            "platform": Self.platform,
            "image_loaded": imageLoaded,
            "audio_range_206": audioRange206,
            "youtube_playing": youtubePlaying,
            "embed_cdn_script_ran": cdnRan,
            "embed_bridge_blocked": bridgeBlocked,
            "embed_main_navigation_blocked": embedNavBlocked,
            "external_link_opened_outside": external,
        ]
        result["details"] = [
            "finishedBy": reason,
            "device": Self.device,
            "os": Self.os,
            "youtubeVariant": options.youtubeVariant,
            "youtubeRoute": youtubeRoute,
            "youtubeInEditorIframePlaying": youtubeInEditor,
            "youtubeHTTPSBasePagePlaying": youtubeHTTPS,
            "youtubeHTTPSBasePage": httpsResult ?? NSNull(),
            "mainFrameURLAtEnd": mainURL,
            "probes": probes.mapValues { $0 },
            "schemeRequests": served.map { Self.encode($0) },
            "navigationDecisions": decisions.map { Self.encode($0) },
            "bridgeRejections": rejections.map { Self.encode($0) },
            "bridgeAcceptedTypes": acceptedTypes,
            "externalOpenerRecorded": opener.opened.map(\.absoluteString),
        ] as [String: Any]

        let path = options.resultPath ?? Self.defaultResultPath()
        do {
            let data = try JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys])
            try data.write(to: URL(fileURLWithPath: path), options: .atomic)
            status = "hosting test: written \(path)"
            print("[basa] hosting-test result written to \(path)")
            print(String(decoding: data, as: UTF8.self))
        } catch {
            status = "hosting test: write failed \(error)"
            print("[basa] hosting-test write failed: \(error)")
        }
        if options.exitWhenDone {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { exit(0) }
        }
    }

    private static func encode<T: Encodable>(_ value: T) -> Any {
        guard let data = try? JSONEncoder().encode(value),
              let object = try? JSONSerialization.jsonObject(with: data) else { return NSNull() }
        return object
    }

    private static func defaultResultPath() -> String {
        HostInfo.resultURL(named: "m0-hosting-result.json").path
    }

    static var platform: String { HostInfo.platform }
    static var device: String { HostInfo.device }
    static var os: String { HostInfo.os }
}
