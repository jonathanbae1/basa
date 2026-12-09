import CryptoKit
import SwiftUI
import UIKit
import WebKit

// The iPhone's test probe, the counterpart of the Mac's `-m4-control`. Launched with
// `-ios-control <dir>`, where `<dir>` is relative to the app's Documents, the app reads `001.json`, `002.json`, … from that
// folder in order, removes each once read, and answers it with `NNN.result.json` (`ok`, `error` and the step's
// observations), written whole. The
// Mac sends steps with `xcrun devicectl device copy to` and reads the answers with `copy from`, over the local network.
// Without the flag the probe does not run.
//
// Steps (`action`):
// - `state`: `home` (the container's path this launch), `vault` (the open vault's path), `openError`, `route`, `pageId`,
//   `pages` (the tree's paths), and `sync` as below.
// - `sync`: one cycle (after the one running); with `hub`, `token` and `device` it first connects as Settings → Sync does,
//   `disconnect: true` clears the token instead. Answers `configured`, `status`, `syncError`, `cycles`, `report`, `hold`.
// - `open` with `page` (an id, a vault path or a title): shows the page in the tab and waits until the editor drew it.
// - `route` with `name` (a route's key: `home`, `tasks`, `inbox`, `tags`, `calendar`, `trash`, `tag:<name>`): shows it, as
//   the sidebar's buttons do. `back`: Back in the tab's history (the page is left first); answers the route after it.
// - `sidebar` with `shown`: opens or closes the sidebar (the drawer, or the iPad's column).
// - `js` with `script`: runs it in the open page's editor (main frame, page world) as a function body; `value` is its result.
// - `editorCommand` with `name` and `args`: the editor's debug command (`insertContent`, …); `value` is its reply.
// - `formatBar`: what the formatting bar above the keyboard shows now (`FormatBarModel`), as the editor last reported it.
// - `hashes`: `files`, every file of the vault with its SHA-256, the way the hub's manifest names them (vault-relative,
//   hidden folders left out).
// - `screenshot`: the window drawn into `<dir>/NNN.png`; `file` is its name.

@MainActor
final class IOSProbe {
    static let shared = IOSProbe()
    private var running = false
    private weak var state: AppState?
    /// Set by the shell, so `sidebar` can open and close it.
    var showSidebar: ((Bool) -> Void)?

    private static var directory: URL? {
        let arguments = ProcessInfo.processInfo.arguments
        guard let index = arguments.firstIndex(of: "-ios-control"), arguments.indices.contains(index + 1) else { return nil }
        return URL.documentsDirectory.appending(path: arguments[index + 1], directoryHint: .isDirectory)
    }

    func start(state: AppState) {
        guard let directory = Self.directory, !running else { return }
        running = true
        self.state = state
        Task { await loop(directory) }
    }

    private func loop(_ directory: URL) async {
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        } catch {
            NSLog("Basa probe: cannot make %@: %@", directory.path, String(describing: error))
            return
        }
        var index = 1
        while true {
            let stem = String(format: "%03d", index)
            let input = directory.appending(path: stem + ".json")
            guard FileManager.default.fileExists(atPath: input.path) else {
                try? await Task.sleep(for: .milliseconds(100))
                continue
            }
            var result: [String: Any]
            do {
                let bytes = try Data(contentsOf: input)
                // a `sync` step carries a hub token: the step file is removed once read, so the token does not stay in
                // the container's Documents (which the Files app shows)
                try FileManager.default.removeItem(at: input)
                guard let step = try JSONSerialization.jsonObject(with: bytes) as? [String: Any] else {
                    throw ProbeError("a step is a JSON object")
                }
                result = try await run(step, stem: stem, directory: directory)
                result["ok"] = true
                result["error"] = NSNull()
            } catch {
                result = ["ok": false, "error": Self.describe(error)]
            }
            do {
                let data = try JSONSerialization.data(withJSONObject: result, options: [.sortedKeys])
                try data.write(to: directory.appending(path: stem + ".result.json"), options: .atomic)
            } catch {
                NSLog("Basa probe: cannot write the answer to %@: %@", stem, String(describing: error))
                return
            }
            index += 1
        }
    }

    private func run(_ step: [String: Any], stem: String, directory: URL) async throws -> [String: Any] {
        guard let state else { throw ProbeError("the app has no state") }
        switch step["action"] as? String {
        case "state":
            var answer: [String: Any] = [
                "home": NSHomeDirectory(), "vault": state.models?.store.vaultRoot?.path ?? NSNull(),
                "openError": state.openVault.errorMessage ?? NSNull(), "route": state.navigation.route.key,
                "pageId": state.navigation.selectedID ?? NSNull(),
                "pages": state.models?.sidebar.tree.nodes.map(\.path) ?? [],
            ]
            if let sync = state.models?.sync { answer["sync"] = syncObject(sync, state: state) }
            return answer
        case "sync":
            guard let sync = state.models?.sync, sync.isAvailable else { throw ProbeError("no open vault that can sync") }
            if step["disconnect"] as? Bool == true {
                await sync.disconnect()
            } else if let hub = step["hub"] as? String {
                guard let token = step["token"] as? String, let device = step["device"] as? String else {
                    throw ProbeError("a hub needs a token and a device")
                }
                await sync.connect(url: hub, device: device, token: token)
            } else {
                await sync.syncNow()
            }
            return syncObject(sync, state: state)
        case "open":
            guard let models = state.models, let page = step["page"] as? String else { throw ProbeError("missing page or vault") }
            guard let node = models.sidebar.tree.nodes.first(where: { $0.id == page || $0.path == page || $0.title == page }) else {
                throw ProbeError("no page \(page)")
            }
            state.tabs.open(node.id)
            let host = try await waitForHost { $0.renderedPageID == node.id }
            return ["pageId": node.id, "path": node.path, "rendered": host.renderedPageID ?? NSNull()]
        case "route":
            guard let key = step["name"] as? String, let route = Route(key: key) else { throw ProbeError("unknown route") }
            state.tabs.open(route: route)
            return ["route": state.navigation.route.key]
        case "sidebar":
            guard let showSidebar else { throw ProbeError("no shell") }
            showSidebar(step["shown"] as? Bool ?? true)
            return ["shown": step["shown"] as? Bool ?? true]
        case "back":
            let before = state.navigation.route
            state.navigation.goBack()
            // the page is left (flushed) before the route moves
            for _ in 0..<100 where state.navigation.route == before {
                try await Task.sleep(for: .milliseconds(50))
            }
            return ["route": state.navigation.route.key, "canGoBack": state.navigation.canGoBack]
        case "js":
            guard let script = step["script"] as? String else { throw ProbeError("missing script") }
            let web = try await waitForHost { _ in true }.session.controller.webView
            return ["value": try await web.callAsyncJavaScript(script, contentWorld: .page) ?? NSNull()]
        case "editorCommand":
            guard let name = step["name"] as? String, let args = step["args"] else { throw ProbeError("missing name or args") }
            let web = try await waitForHost { _ in true }.session.controller.webView
            let message: [String: Any] = ["type": "debugCommand", "name": name, "args": args]
            let value = try await web.callAsyncJavaScript(
                "return window.basa.receive(message);", arguments: ["message": message], contentWorld: .page
            )
            return ["value": value ?? NSNull()]
        case "formatBar":
            let host = try await waitForHost { _ in true }
            guard let bar = host.features.compactMap({ $0 as? FormatBarFeature }).first else { throw ProbeError("no bar") }
            return ["bar": bar.model.probeObject]
        case "hashes":
            guard let root = state.models?.store.vaultRoot else { throw ProbeError("no open vault") }
            return ["files": try Self.hashes(of: root)]
        case "screenshot":
            guard let window = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
                .flatMap(\.windows).first(where: \.isKeyWindow) else { throw ProbeError("no key window") }
            let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
                window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
            }
            guard let png = image.pngData() else { throw ProbeError("the window drew no image") }
            let name = stem + ".png"
            try png.write(to: directory.appending(path: name), options: .atomic)
            return ["file": name, "width": image.size.width, "height": image.size.height, "scale": image.scale]
        default:
            throw ProbeError("unknown action \(String(describing: step["action"]))")
        }
    }

    private func syncObject(_ sync: SyncModel, state: AppState) -> [String: Any] {
        let hold: Any = sync.hold.map { ["holder": $0.holder, "reason": $0.reason, "expired": $0.expired] as [String: Any] }
            ?? NSNull()
        return ["configured": sync.isConfigured, "status": sync.status.probeName, "hold": hold,
                "syncError": sync.errorMessage ?? NSNull(), "cycles": sync.cyclesEnded,
                "report": sync.report?.probeObject ?? NSNull(), "changeBatches": state.pageRefresh]
    }

    /// The selected tab's page host once `ready` holds for it, waiting up to 20 s.
    private func waitForHost(_ ready: (PageHost) -> Bool) async throws -> PageHost {
        let deadline = ContinuousClock.now + .seconds(20)
        while ContinuousClock.now < deadline {
            if let host = state?.tabs.selected.host, ready(host) { return host }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw ProbeError("the page's editor was not ready after 20 s")
    }

    private static func hashes(of root: URL) throws -> [String: String] {
        var files: [String: String] = [:]
        let keys: [URLResourceKey] = [.isRegularFileKey]
        guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: keys,
                                                          options: [.skipsHiddenFiles]) else { return files }
        let base = root.standardizedFileURL.resolvingSymlinksInPath().path + "/"
        for case let url as URL in walker where try url.resourceValues(forKeys: Set(keys)).isRegularFile == true {
            let path = url.standardizedFileURL.resolvingSymlinksInPath().path
            guard path.hasPrefix(base) else { continue }
            let digest = SHA256.hash(data: try Data(contentsOf: url, options: .mappedIfSafe))
            files[String(path.dropFirst(base.count))] = digest.map { String(format: "%02x", $0) }.joined()
        }
        return files
    }

    private static func describe(_ error: Error) -> String {
        let nsError = error as NSError
        if let message = nsError.userInfo["WKJavaScriptExceptionMessage"] as? String { return "\(error.localizedDescription): \(message)" }
        return error.localizedDescription
    }
}

private struct ProbeError: LocalizedError {
    var errorDescription: String?
    init(_ message: String) { errorDescription = message }
}
