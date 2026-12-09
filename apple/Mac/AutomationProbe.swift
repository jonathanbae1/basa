#if os(macOS)
import AppKit
import CryptoKit
import Foundation
import WebKit

enum AutomationProbeError: LocalizedError {
    case message(String)
    var errorDescription: String? { if case .message(let message) = self { return message }; return nil }
}

/// Integration supplies the active page and the coordinator's observable state and write gate.
@MainActor
protocol AutomationProbeHost: AnyObject {
    var probeSession: EditorSession { get }
    func probeState() -> [String: Any]
    func probeHoldWrites() async
    func probeReleaseWrites() async
    func probeNative(command: String) async throws
    func probeResendAck(requestId: String) async throws
}

@MainActor
final class AutomationProbe: BridgeFeature {
    static let shared = AutomationProbe()
    private init() {}
    required init(host: PageHost) {}
    private weak var appState: AppState?
    weak var host: (any AutomationProbeHost)?
    private var running = false
    private var commandResults: [[String: Any]] = []
    func recordCommandResult(_ result: [String: Any]) {
        commandResults.append([
            "ok": result["ok"] ?? NSNull(),
            "failedIndex": result["failedIndex"] ?? NSNull(),
            "error": result["error"] ?? NSNull(),
            "writePaths": result["writePaths"] ?? NSNull()
        ])
    }
    private let arguments = ProcessInfo.processInfo.arguments
    private(set) lazy var opener = FileRecordingOpener(path: value("-m4-record-opens"))
    var enabled: Bool { value("-m4-control") != nil }
    var recordingOpens: Bool { enabled || value("-m4-record-opens") != nil }
    private func value(_ flag: String) -> String? {
        guard let index = arguments.firstIndex(of: flag), arguments.indices.contains(index + 1) else { return nil }
        return arguments[index + 1]
    }

    func start(appState: AppState) {
        guard enabled, !running else { return }
        running = true
        self.appState = appState
        MacInput.ignoreHardwareMouse()
        Task {
            do {
                guard let vault = value("-vault"), let dir = value("-m4-control"), let identity = value("-m4-identity-path") else {
                    throw AutomationProbeError.message("-vault, -m4-control and -m4-identity-path are required")
                }
                try writeIdentity(vault: vault, path: identity)
                await loop(URL(fileURLWithPath: dir, isDirectory: true))
            } catch { NSLog("automation probe startup failed: %@", String(describing: error)) }
        }
    }

    private func writeIdentity(vault: String, path: String) throws {
        guard let binary = AppIdentity.binarySHA256(), let root = Bundle.main.resourceURL?.appendingPathComponent("EditorBundle", isDirectory: true),
              let enumerator = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey]) else {
            throw AutomationProbeError.message("cannot hash app identity")
        }
        var entries: [(String, String)] = []
        for case let url as URL in enumerator {
            guard try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true else { continue }
            let bytes = try Data(contentsOf: url)
            let hash = SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
            entries.append((String(url.path.dropFirst(root.path.count + 1)), hash))
        }
        let lines = entries.sorted { $0.0 < $1.0 }.map { "\($0.0) \($0.1)\n" }.joined()
        let absolute = URL(fileURLWithPath: vault).standardizedFileURL.path
        try publish(["binary_sha256": binary, "editor_bundle_sha256": AppIdentity.sha256Hex(of: lines),
                     "vault_path_sha256": AppIdentity.sha256Hex(of: absolute), "vault_path": absolute], to: URL(fileURLWithPath: path))
    }

    /// WebKit reports a JavaScript exception as "A JavaScript exception occurred"; the message is in its user info.
    private static func describe(_ error: Error) -> String {
        let nsError = error as NSError
        guard let message = nsError.userInfo["WKJavaScriptExceptionMessage"] as? String else { return error.localizedDescription }
        return "\(error.localizedDescription): \(message)"
    }

    private func publish(_ object: [String: Any], to url: URL) throws {
        let data = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        try data.write(to: url, options: .atomic)
    }

    private func loop(_ directory: URL) async {
        var index = 1
        while true {
            let stem = String(format: "%03d", index)
            let input = directory.appendingPathComponent(stem + ".json")
            guard FileManager.default.fileExists(atPath: input.path) else {
                try? await Task.sleep(for: .milliseconds(50)); continue
            }
            var result: [String: Any]
            var quit = false
            do {
                guard let step = try JSONSerialization.jsonObject(with: Data(contentsOf: input)) as? [String: Any] else {
                    throw AutomationProbeError.message("step must be a JSON object")
                }
                if index == 1 { try await ensurePage(firstStep: step) }
                result = try await run(step)
                quit = step["action"] as? String == "quit"
                result["ok"] = true
                result["error"] = NSNull()
            } catch { result = ["ok": false, "error": Self.describe(error)] }
            do { try publish(result, to: directory.appendingPathComponent(stem + ".result.json")) }
            catch { NSLog("automation result publication failed: %@", String(describing: error)); return }
            index += 1
            if quit { NSApp.terminate(nil); return }
        }
    }

    /// The page the first step makes sure is shown: the one it names (a path, title or id; the vault's first page when no page
    /// has that name), or the vault's first page when it names none and no page is shown. `nil` when a page is shown already and
    /// the step names none: a restored tab's page stays, and a page the shell opened since (New page) is not taken back by an
    /// instrument that only reads the state.
    static func firstStepPage(named name: String?, shown: PageID?, in pages: [PageNode]) throws -> PageID? {
        if name == nil, shown != nil { return nil }
        guard let page = name.flatMap({ name in pages.first { $0.path == name || $0.title == name || $0.id == name } }) ?? pages.first else {
            throw AutomationProbeError.message("vault has no pages")
        }
        return page.id
    }

    private func ensurePage(firstStep: [String: Any]) async throws {
        for _ in 0..<400 {
            if let appState, let models = appState.models {
                let pages = try await models.store.pageTree()
                if let id = try Self.firstStepPage(named: firstStep["page"] as? String, shown: appState.navigation.selectedID, in: pages) {
                    models.sidebar.select(id)
                }
                return
            }
            try await Task.sleep(for: .milliseconds(50))
        }
        throw AutomationProbeError.message("vault did not open")
    }

    private func activeHost() async throws -> any AutomationProbeHost {
        var prepared = false
        for _ in 0..<400 {
            if let host, let window = host.probeSession.controller.webView.window {
                if !prepared {
                    MacInput.prepareProbeWindow(window)
                    prepared = true
                }
                if host.probeSession.readyNs != nil { return host }
            }
            try await Task.sleep(for: .milliseconds(50))
        }
        if let host {
            let web = host.probeSession.controller.webView
            let details = try? await web.callAsyncJavaScript(
                "return {visibility:document.visibilityState, ready:document.readyState, bridge:typeof window.basa, text:document.body?.innerText?.slice(0,500)};",
                contentWorld: .page
            )
            throw AutomationProbeError.message("editor host did not become ready: \(String(describing: details))")
        }
        throw AutomationProbeError.message("editor host did not become ready: no host")
    }

    private func point(_ value: Any?, webView: WKWebView) async throws -> CGPoint {
        let spec = value as? [String: Any]
        if let x = spec?["x"] as? NSNumber, let y = spec?["y"] as? NSNumber {
            return CGPoint(x: x.doubleValue, y: y.doubleValue)
        }
        if let selector = (value as? String) ?? (spec?["selector"] as? String) {
            let edge = spec?["edge"] as? String ?? "center"
            guard ["left", "right", "top", "bottom", "center"].contains(edge) else {
                throw AutomationProbeError.message("invalid selector edge")
            }
            let dx = (spec?["dx"] as? NSNumber)?.doubleValue ?? 0
            let dy = (spec?["dy"] as? NSNumber)?.doubleValue ?? 0
            guard let rect = try await webView.callAsyncJavaScript(
                "const e = document.querySelector(sel); if (!e) throw new Error('selector not found: '+sel); e.scrollIntoView({block:'nearest',inline:'nearest'}); const r=e.getBoundingClientRect(); return [r.x,r.y,r.width,r.height];",
                arguments: ["sel": selector], contentWorld: .page
            ) as? [Double], rect.count == 4 else { throw AutomationProbeError.message("invalid selector rectangle") }
            let x = rect[0] + (edge == "left" ? 0 : edge == "right" ? rect[2] : rect[2] / 2) + dx
            let y = rect[1] + (edge == "top" ? 0 : edge == "bottom" ? rect[3] : rect[3] / 2) + dy
            return CGPoint(x: x, y: y)
        }
        throw AutomationProbeError.message("invalid point or selector")
    }

    /// Send one real click, then observe focus before typing. Selecting a tab in the model does
    /// not imply that its window is key or that WebKit has processed a posted mouse event.
    private func clickForTyping(_ selector: String, step: [String: Any], web: WKWebView, window: NSWindow) async throws {
        for _ in 0..<40 {
            if NSApp.isActive && window.isKeyWindow { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        guard NSApp.isActive, window.isKeyWindow else {
            throw AutomationProbeError.message("cannot click \(selector): editor window is not key and active")
        }
        let p = try await point(step, webView: web)
        guard try await web.callAsyncJavaScript(
            "return document.querySelector(sel)?.contains(document.elementFromPoint(x, y)) === true;",
            arguments: ["sel": selector, "x": p.x, "y": p.y], contentWorld: .page
        ) as? Bool == true else { throw AutomationProbeError.message("click point is outside \(selector) or covered") }
        MacInput.click(at: p, in: web)
        for _ in 0..<40 {
            if try await web.callAsyncJavaScript(
                "return document.hasFocus() && document.activeElement === document.querySelector(sel);",
                arguments: ["sel": selector], contentWorld: .page
            ) as? Bool == true, NSApp.isActive, window.isKeyWindow { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        throw AutomationProbeError.message("native click did not focus \(selector); no keys sent")
    }

    private func send(_ message: [String: Any], to webView: WKWebView) async throws -> Any? {
        try await webView.callAsyncJavaScript("return window.basa.receive(message);", arguments: ["message": message], contentWorld: .page)
    }

    /// The Calendar route as the probe reports it: the mode, the title, the calendar access and one entry per day cell.
    private func calendarSnapshot(_ appState: AppState, _ calendar: CalendarModel) -> [String: Any] {
        ["mode": calendar.mode.rawValue, "title": calendar.title, "access": appState.calendars.access.rawValue,
         "days": calendar.days.map { day -> [String: Any] in
             ["date": day.dateKey, "inMonth": day.inMonth, "note": day.note?.id ?? NSNull(),
              "tasks": day.tasks.map(\.text), "events": day.events.map(\.title)]
         }]
    }

    private func run(_ step: [String: Any]) async throws -> [String: Any] {
        guard let action = step["action"] as? String else { throw AutomationProbeError.message("missing action") }
        if action == "open" || action == "select" {
            guard let name = step["page"] as? String, let appState, let models = appState.models else { throw AutomationProbeError.message("missing page or vault") }
            // `select` reads the sidebar's own tree first: the store answers only once a pending vault write has finished.
            let matches: (PageNode) -> Bool = { $0.path == name || $0.title == name || $0.id == name }
            let known = action == "select" ? models.sidebar.tree.nodes.first(where: matches) : nil
            let found: PageNode?
            if let known { found = known } else { found = try await models.store.pageTree().first(where: matches) }
            guard let page = found else { throw AutomationProbeError.message("page not found: \(name)") }
            models.sidebar.select(page.id)
            return ["pageId": page.id, "path": page.path]
        }
        if action == "quit" { return [:] }
        if action == "windows" {
            return ["visible": NSApp.windows.filter { $0.isVisible && $0.styleMask.contains(.titled) }.count]
        }
        if action == "switchVault" {
            // the vault menu's path; the leave can wait for a held lock, so the step answers at once and `vault` reports
            guard let path = step["path"] as? String, let appState else { throw AutomationProbeError.message("missing path or app") }
            Task { await appState.switchVault(to: path) }
            return [:]
        }
        if action == "newVault" {
            // File ▸ New Vault… after its panel: the folder at `path` is made (or refused) and opened as the vault menu does
            guard let path = step["path"] as? String, let appState else { throw AutomationProbeError.message("missing path or app") }
            let opened = await appState.createVault(at: URL(fileURLWithPath: path))
            return ["opened": opened, "path": appState.models?.store.vaultRoot?.path ?? NSNull(),
                    "problem": appState.vaultProblem ?? appState.openVault.errorMessage ?? NSNull(),
                    "recent": appState.openVault.recentPaths]
        }
        if action == "recentVaults" {
            // the vault menu's list of recent vaults, replaced by the folders in `paths` (newest first)
            guard let paths = step["paths"] as? [String], let appState else { throw AutomationProbeError.message("missing paths or app") }
            let store = RecentVaultsStore(launch: ShellLaunch())
            for path in store.paths { store.forget(path) }
            for path in paths.reversed() { store.remember(path) }
            appState.openVault.refreshRecents()
            return ["recent": appState.openVault.recentPaths]
        }
        if action == "vaultAppearance" {
            // the color and emoji of the vault at `path` (the open vault by default), as the vault menu's popover sets them (no
            // color and no emoji: none chosen), and with `shown` the popover itself
            guard let appState else { throw AutomationProbeError.message("no app") }
            let root = (step["path"] as? String).map { URL(fileURLWithPath: $0) } ?? appState.models?.store.vaultRoot
            guard let root else { throw AutomationProbeError.message("no vault") }
            if ["color", "emoji", "path"].contains(where: step.keys.contains) {
                appState.vaultAppearances.set(VaultAppearance(color: step["color"] as? String, emoji: step["emoji"] as? String), for: root)
            }
            if let shown = step["shown"] as? Bool { appState.vaultAppearanceShown = shown }
            return [:]
        }
        if action == "vault" {
            guard let appState else { throw AutomationProbeError.message("no app") }
            return ["path": appState.models?.store.vaultRoot?.path ?? NSNull(),
                    "opening": appState.openVault.isOpening,
                    "openError": appState.openVault.errorMessage ?? NSNull()]
        }
        if action == "navigation" {
            guard let navigation = appState?.navigation else { throw AutomationProbeError.message("no app") }
            return ["route": navigation.route.key, "back": navigation.backStack.map(\.key),
                    "forward": navigation.forwardStack.map(\.key)]
        }
        if action == "tabs" {
            // the routes of the tabs, the selected one, and the tabs whose page editor is loaded; needs no editor
            guard let tabs = appState?.tabs else { throw AutomationProbeError.message("no app") }
            let loaded = Set(tabs.loadedPageTabs.map(\.id))
            return ["routes": tabs.tabs.map(\.navigation.route.key), "selected": tabs.selectedIndex,
                    "loaded": tabs.tabs.indices.filter { loaded.contains(tabs.tabs[$0].id) },
                    "closed": tabs.closedRoutes.map(\.key)]
        }
        if action == "navigate" {
            // the toolbar's Back and Forward and the sidebar's route rows; they need no editor. `to` is `back`, `forward`
            // or a route key (`home`, `graph`, `tasks`, `tags`, `trash`, `calendar`, `tag:<name>`, `page:<id>`)
            guard let navigation = appState?.navigation, let to = step["to"] as? String else { throw AutomationProbeError.message("missing to") }
            switch to {
            case "back": navigation.goBack()
            case "forward": navigation.goForward()
            default:
                guard let route = Route(key: to) else { throw AutomationProbeError.message("unknown route: \(to)") }
                navigation.show(route)
            }
            return [:]
        }
        if action == "pageAction" {
            guard let name = step["page"] as? String, let op = step["op"] as? String,
                  let models = appState?.models else { throw AutomationProbeError.message("missing page, op or vault") }
            guard op == "favorite" || op == "unfavorite" else { throw AutomationProbeError.message("unknown page action: \(op)") }
            guard let page = try await models.store.pageTree().first(where: { $0.path == name || $0.title == name || $0.id == name }) else {
                throw AutomationProbeError.message("page not found: \(name)")
            }
            if models.actions.isFavorite(page.id) != (op == "favorite") {
                models.actions.toggleFavorite(page.id)
            }
            return [:]
        }
        if action == "sync" {
            // One sync cycle of the open vault, after the one in flight if there is one; it needs no editor. With `hub` (a URL),
            // `token` and optionally `device` it first stores the hub and the token (the Keychain), as Settings → Sync does;
            // `disconnect: true` clears the token instead; `release: true` is the person's Release, which releases the
            // sync hold and syncs. The answer is `configured`, `status` (what the footer mark shows), `hold` (holder, reason,
            // expired, or null), `syncError` (the model's last error, or null), `cycles` (cycles ended in this app run),
            // `report`, and what the app made of the changes it adopted: `changeBatches` (change batches the shell has
            // applied) and `sidebarPaths`.
            guard let appState, let sync = appState.models?.sync, sync.isAvailable else { throw AutomationProbeError.message("no open vault that can sync") }
            if step["disconnect"] as? Bool == true {
                await sync.disconnect()
            } else if let hub = step["hub"] as? String {
                guard let token = step["token"] as? String else { throw AutomationProbeError.message("hub needs a token") }
                await sync.connect(url: hub, device: step["device"] as? String ?? "mac", token: token)
            } else if step["release"] as? Bool == true {
                guard let shown = sync.hold else { throw AutomationProbeError.message("sync is not held") }
                await sync.releaseAndSync(shown)
            } else {
                await sync.syncNow()
            }
            let hold: Any = sync.hold.map { ["holder": $0.holder, "reason": $0.reason, "expired": $0.expired] as [String: Any] }
                ?? NSNull()
            return ["configured": sync.isConfigured, "status": sync.status.probeName, "hold": hold,
                    "syncError": sync.errorMessage ?? NSNull(), "cycles": sync.cyclesEnded,
                    "report": sync.report?.probeObject ?? NSNull(), "changeBatches": appState.pageRefresh,
                    "sidebarPaths": appState.models?.sidebar.tree.nodes.map(\.path) ?? []]
        }
        if action == "calendar" || action == "calendarOpenDay" || action == "calendarStep" || action == "calendarMode" {
            // the Calendar route's grid and its controls; they need no editor and never ask for calendar access. Every
            // action but `calendarOpenDay` answers with the grid as `calendar` reports it
            guard let appState, let models = appState.models else { throw AutomationProbeError.message("no app or vault") }
            let calendar = models.calendar
            switch action {
            case "calendarOpenDay":
                guard let date = step["date"] as? String else { throw AutomationProbeError.message("missing date") }
                await calendar.openDay(date)
                if let message = calendar.errorMessage { throw AutomationProbeError.message(message) }
                return ["date": date, "pageId": appState.navigation.selectedID ?? NSNull(), "route": appState.navigation.route.key]
            case "calendarStep":
                guard let delta = (step["delta"] as? NSNumber)?.intValue else { throw AutomationProbeError.message("missing delta") }
                await calendar.step(delta)
            case "calendarMode":
                guard let name = step["mode"] as? String, let mode = CalendarMode(rawValue: name) else {
                    throw AutomationProbeError.message("mode must be month or week")
                }
                calendar.mode = mode
                await calendar.reload()
            default:
                await appState.calendars.refresh()
                await models.tasks.reload()
                await calendar.reload()
            }
            return calendarSnapshot(appState, calendar)
        }
        // a menu shortcut with no page open (Home, the graph, a closed last page tab) goes to the vault window; so does
        // a key step with `window: true`, which is a menu shortcut that must not wait for the active editor to load (the
        // editor of a tab chosen while the core is held by another tab's save is not ready until that save ends)
        if action == "key", step["window"] as? Bool == true || host?.probeSession.controller.webView.window == nil,
           let window = MainWindowReference.window {
            let (code, characters, flags) = try Self.keyEvent(step)
            window.makeKeyAndOrderFront(nil)
            // through the application, as a keyboard's event arrives: the app's key monitors see it before the main menu
            // (`NavigationInput` takes ⌘⇧T, ⌘[ and ⌘]), then the menu gets its key equivalents
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                if let event = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: flags,
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                    characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code) {
                    NSApp.sendEvent(event)
                }
            }
            return [:]
        }
        if action == "sideButton" {
            // a mouse side button through the window server at the HID tap, as the mouse sends it: `button` is `back` or
            // `forward`. The pointer is moved over the middle of the vault window first, since the event goes to the
            // window under it.
            guard let window = MainWindowReference.window, let primary = NSScreen.screens.first else {
                throw AutomationProbeError.message("no vault window")
            }
            let number: Int64
            switch step["button"] as? String {
            case "back": number = Int64(NavigationInput.backButton)
            case "forward": number = Int64(NavigationInput.forwardButton)
            default: throw AutomationProbeError.message("button must be back or forward")
            }
            window.makeKeyAndOrderFront(nil)
            let middle = window.frame.insetBy(dx: window.frame.width / 4, dy: window.frame.height / 4)
            // Quartz points have their origin at the top left of the primary screen, whichever screen the window is on
            let point = CGPoint(x: middle.midX, y: primary.frame.maxY - middle.midY)
            CGWarpMouseCursorPosition(point)
            let postedAt = ProcessInfo.processInfo.systemUptime
            for type in [CGEventType.otherMouseDown, .otherMouseUp] {
                guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .center) else {
                    throw AutomationProbeError.message("could not make a mouse event")
                }
                event.setIntegerValueField(.mouseEventButtonNumber, value: number)
                event.post(tap: .cghidEventTap)
            }
            // on the host clock of `ProcessInfo.systemUptime`, so a recording of the screen can be lined up with it
            return ["postedAt": postedAt]
        }
        if action == "busyMain" {
            // keeps the main thread busy for `ms` milliseconds, as the navigation under a slide does, to see whether the
            // slide's frames still arrive on time
            guard let ms = (step["ms"] as? NSNumber)?.doubleValue, ms >= 0, ms <= 2000 else { throw AutomationProbeError.message("ms must be 0...2000") }
            let end = ProcessInfo.processInfo.systemUptime + ms / 1000
            while ProcessInfo.processInfo.systemUptime < end {}
            return [:]
        }
        let host = try await activeHost()
        let session = host.probeSession
        let web = session.controller.webView
        guard let window = web.window else { throw AutomationProbeError.message("no editor window") }
        switch action {
        case "viewState", "scroll":
            // where the reader is on the open page: the editor's scroller. `scroll` first moves it to `top`, as a scroll would.
            let script = """
            const scroller = document.querySelector('.page-scroll');
            if (!scroller) throw new Error('selector not found: .page-scroll');
            if (offset !== null) scroller.scrollTop = offset;
            return {scrollTop: scroller.scrollTop, scrollHeight: scroller.scrollHeight, clientHeight: scroller.clientHeight};
            """
            let top: Any = action == "scroll" ? (step["top"] as? NSNumber ?? NSNull()) : NSNull()
            guard let result = try await web.callAsyncJavaScript(script, arguments: ["offset": top], contentWorld: .page) as? [String: Any] else {
                throw AutomationProbeError.message("invalid scroller state")
            }
            return result.merging(["pageId": host.probeState()["pageId"] ?? NSNull()]) { current, _ in current }
        case "state", "editorState":
            guard let state = await session.requestState() else { throw AutomationProbeError.message("editor state timed out") }
            if action == "editorState" { return ["state": state] }
            var hostState = host.probeState()
            hostState["mainFrameURL"] = web.url?.absoluteString ?? NSNull()
            guard let audio = try await web.callAsyncJavaScript(
                "return Array.from(document.querySelectorAll('audio'), e => ({readyState: e.readyState, duration: Number.isFinite(e.duration) ? e.duration : null}));",
                contentWorld: .page
            ) as? [[String: Any]] else { throw AutomationProbeError.message("invalid audio metadata") }
            hostState["audio"] = audio
            hostState["audioMetadataLoaded"] = audio.contains { ($0["readyState"] as? Int ?? 0) >= 1 }
            hostState["sidebarRows"] = appState?.models?.sidebar.rows.map { ["id": $0.id] } ?? []
            hostState["commandResults"] = commandResults
            hostState["openedURLs"] = opener.opened
            return ["state": state, "host": hostState]
        case "fetchInEditor":
            guard let url = step["url"] as? String else { throw AutomationProbeError.message("missing fetch URL") }
            if let range = step["range"], !(range is String) { throw AutomationProbeError.message("range must be a string") }
            let result = try await web.callAsyncJavaScript(
                "const headers = range === null ? {} : {Range: range}; const response = await fetch(url, {headers}); return {status: response.status, body: await response.text()};",
                arguments: ["url": url, "range": step["range"] ?? NSNull()], contentWorld: .page
            )
            guard let response = result as? [String: Any] else { throw AutomationProbeError.message("invalid fetch response") }
            return response
        case "type":
            guard let text = step["text"] as? String else { throw AutomationProbeError.message("missing text") }
            MacInput.prepare(window, webView: web)
            if let selector = step["selector"] as? String {
                try await clickForTyping(selector, step: step, web: web, window: window)
            }
            if step["korean"] as? Bool == true {
                // an input method only talks to the active application's key window, so the run records both
                let sent = try await AutomationMacInput.typeKorean(text, window: window)
                return ["sent": sent, "appActive": NSApp.isActive, "keyWindow": window.isKeyWindow]
            }
            return ["sent": try await AutomationMacInput.typeLatin(text, window: window)]
        case "click", "doubleClick", "rightClick", "hover":
            let p = try await point(step, webView: web)
            MacInput.prepare(window, webView: web)
            if action == "hover" { try await MacInput.hover(at: p, in: web) }
            else { MacInput.click(at: p, in: web, clickCount: action == "doubleClick" ? 2 : 1, right: action == "rightClick") }
            try await Task.sleep(for: .milliseconds(150))
            return ["x": p.x, "y": p.y]
        case "domText":
            guard let selector = step["selector"] as? String else { throw AutomationProbeError.message("missing selector") }
            guard let text = try await web.callAsyncJavaScript(
                "const e = document.querySelector(selector); if (!e) throw new Error('selector not found: ' + selector); return e.innerText;",
                arguments: ["selector": selector], contentWorld: .page
            ) as? String else { throw AutomationProbeError.message("element has no innerText") }
            return ["text": text]
        case "sourceDialog":
            guard let text = step["text"] as? String else { throw AutomationProbeError.message("missing text") }
            try await AutomationMacInput.confirmSourceDialog(text, window: window)
            return [:]
        case "sidebarDrag":
            guard let source = step["source"] as? String, let before = step["before"] as? String,
                  let sidebar = appState?.models?.sidebar,
                  source != before, let sourceNode = sidebar.tree.node(source),
                  let targetNode = sidebar.tree.node(before), sourceNode.parentID == targetNode.parentID else {
                throw AutomationProbeError.message("sidebar source and target must be distinct siblings")
            }
            let siblings = sourceNode.parentID.map { sidebar.tree.children(of: $0) } ?? sidebar.tree.roots
            guard let index = siblings.firstIndex(where: { $0.id == before }), let newIndex = UInt32(exactly: index) else {
                throw AutomationProbeError.message("sidebar target not found")
            }
            let store = sidebar.store
            _ = try await Task.detached { try await store.reorder(pageID: source, newIndex: newIndex) }.value
            return [:]
        case "drag":
            let a = try await point(step["from"], webView: web), b = try await point(step["to"], webView: web)
            MacInput.prepare(window, webView: web); try await MacInput.drag(from: a, to: b, in: web)
            return [:]
        case "key":
            let (code, characters, flags) = try Self.keyEvent(step)
            MacInput.prepare(window, webView: web); MacInput.press(keyCode: code, characters: characters, modifiers: flags, in: window)
            return [:]
        case "paste":
            guard let file = step["file"] as? String else { throw AutomationProbeError.message("missing paste file") }
            try await AutomationMacInput.paste(file: file, kind: step["kind"] as? String ?? "plain", window: window, webView: web)
            return [:]
        case "hold", "release":
            guard let target = step["target"] as? String, ["commits", "writes"].contains(target) else {
                throw AutomationProbeError.message("hold/release target must be commits or writes")
            }
            let hold = action == "hold"
            if target == "writes" { if hold { await host.probeHoldWrites() } else { await host.probeReleaseWrites() } }
            else { _ = try await send(["type": "debugHold", "commits": hold], to: web) }
            return [:]
        case "execute":
            guard let commands = step["commands"] as? [Any] else { throw AutomationProbeError.message("missing commands") }
            let result = try await send(["type": "debugExecute", "commands": commands], to: web)
            return ["value": result ?? NSNull()]
        case "editorCommand":
            guard let name = step["name"] as? String, let args = step["args"] else {
                throw AutomationProbeError.message("missing editor command name or args")
            }
            let result = try await send(["type": "debugCommand", "name": name, "args": args], to: web)
            return ["value": result ?? NSNull()]
        case "native":
            guard let command = step["command"] as? String,
                  ["retry", "keepMine", "useFile", "discardEdits"].contains(command) else {
                throw AutomationProbeError.message("invalid native command")
            }
            try await host.probeNative(command: command)
            return [:]
        case "resendAck":
            guard let requestId = step["requestId"] as? String else { throw AutomationProbeError.message("missing requestId") }
            try await host.probeResendAck(requestId: requestId)
            return [:]
        case "closeWindow": window.performClose(nil); return [:]
        default: throw AutomationProbeError.message("unknown action: \(action)")
        }
    }

    /// The key code, characters and modifiers of a `key` step. The arrow keys are private-use function-key characters.
    private static func keyEvent(_ step: [String: Any]) throws -> (UInt16, String, NSEvent.ModifierFlags) {
        guard let key = step["key"] as? String else { throw AutomationProbeError.message("missing key") }
        func functionKey(_ key: Int) -> String { String(utf16CodeUnits: [UInt16(key)], count: 1) }
        let special: [String: (code: UInt16, characters: String)] = [
            "Enter": (36, "\r"), "Return": (36, "\r"), "Tab": (48, "\t"), "Escape": (53, "\u{1B}"),
            "Backspace": (51, "\u{7F}"), "Delete": (51, "\u{7F}"),
            "ArrowLeft": (123, functionKey(NSLeftArrowFunctionKey)), "ArrowRight": (124, functionKey(NSRightArrowFunctionKey)),
            "ArrowDown": (125, functionKey(NSDownArrowFunctionKey)), "ArrowUp": (126, functionKey(NSUpArrowFunctionKey)),
        ]
        guard let code = special[key]?.code ?? key.lowercased().first.flatMap({ MacInput.fullKeyCodes[$0] }) else {
            throw AutomationProbeError.message("unsupported key: \(key)")
        }
        var flags: NSEvent.ModifierFlags = []
        for modifier in step["modifiers"] as? [String] ?? [] {
            switch modifier.lowercased() {
            case "command", "cmd": flags.insert(.command)
            case "shift": flags.insert(.shift)
            case "option", "alt": flags.insert(.option)
            case "control", "ctrl": flags.insert(.control)
            default: throw AutomationProbeError.message("unknown modifier: \(modifier)")
            }
        }
        return (code, special[key]?.characters ?? key, flags)
    }
}
#endif
