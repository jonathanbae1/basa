import SwiftUI
import WebKit

extension EditorHost: WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandlerWithReply {
    func makeWebView() -> EditorWKWebView {
        let config = WKWebViewConfiguration()
        config.allowsInlineMediaPlayback = true
        let dist = Bundle.main.bundleURL.appendingPathComponent("dist", isDirectory: true)
        let sources = SchemeSources(editorRoots: [dist], vaultRoot: workspace.root, embed: { [embeds] in embeds.read($0) })
        let handler = BasaSchemeHandler(sources: sources)
        handler.download = { [weak self] path in
            guard let self else { throw CancellationError() }
            _ = try await self.attachment(path)
        }
        config.setURLSchemeHandler(handler, forURLScheme: Hosting.scheme)
        config.userContentController.addScriptMessageHandler(self, contentWorld: .page, name: Hosting.bridgeName)
        let view = EditorWKWebView(frame: .zero, configuration: config)
        webView = view
        view.accessibilityIdentifier = "editor.webView"
        view.navigationDelegate = self
        view.uiDelegate = self
        view.keyboardBar = format.bar.view
        view.installStatusTap { [weak self] in self?.returnToTop() }
        view.scrollView.contentInsetAdjustmentBehavior = .never
        view.scrollView.keyboardDismissMode = .interactive
        view.isOpaque = false
        view.backgroundColor = UIColor.basaCanvas
        view.load(URLRequest(url: Hosting.editorIndexURL))
        return view
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        Task {
            do {
                try await Hosting.waitForEditor(in: webView)
                didLoad()
            } catch { failed(error) }
        }
    }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(error) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed(error) }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        failed(EditorError(String(localized: "The editor stopped. Reopen the page to check the last saved version. Recent edits may not have been saved.")),
               terminated: true)
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url, let target = action.targetFrame else { decisionHandler(.cancel); return }
        if target.isMainFrame {
            decisionHandler(url == Hosting.editorIndexURL && action.sourceFrame.isMainFrame && pageID == nil ? .allow : .cancel)
        } else {
            let pdf = trusted(action.sourceFrame) && url.host == Hosting.filesHost && url.pathExtension.lowercased() == "pdf"
            let allowed = url.absoluteString == "about:blank" || (url.scheme == Hosting.scheme && (url.host == Hosting.embedHost || pdf))
            decisionHandler(allowed ? .allow : .cancel)
        }
    }

    private func trusted(_ frame: WKFrameInfo) -> Bool {
        frame.isMainFrame && frame.securityOrigin.protocol == Hosting.scheme && frame.securityOrigin.host == Hosting.editorHost
    }

    func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin,
                 initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType,
                 decisionHandler: @escaping @MainActor @Sendable (WKPermissionDecision) -> Void) {
        let allowed = trusted(frame) && origin.protocol == Hosting.scheme && origin.host == Hosting.editorHost
        let microphoneBusy = type != .camera && (workspace.meetings.isRecording || workspace.meetings.starting)
        decisionHandler(allowed && !microphoneBusy ? .prompt : .deny)
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void) {
        guard message.webView === webView, trusted(message.frameInfo), let body = message.body as? EditorMessage,
              let type = body["type"] as? String else { replyHandler(nil, "Untrusted editor message"); return }
        switch type {
        case "write", "execute": mutate(body)
        case "formatState": format.model.update(body)
        case "blockDrag": blockDrag(body)
        case "scroll": scrolled(body)
        case "resync": changed()
        case "openPage": if let id = body["pageId"] as? String { workspace.open(id) }
        case "openTag":
            if let tag = body["tag"] as? String { workspace.go(.tag(tag)) }
        case "openRunDiffs":
            if let agent = body["agent"] as? String, let start = body["start"] as? Double, let finish = body["finish"] as? Double {
                workspace.go(.run(AgentRun.route(agent: agent, start: start, finish: finish)))
            }
        case "openLink":
            if let href = body["href"] as? String, let url = URL(string: href),
               ["https", "http", "mailto", "tel"].contains(url.scheme?.lowercased()) {
                UIApplication.shared.open(url) { [weak self] ok in
                    if !ok { self?.showNotice(String(localized: "Couldn’t open this link.")) }
                }
            }
        case "askAgent":
            // Page content wrote this, on a click: only the open page may ask, and the person still sends it.
            if let id = body["pageId"] as? String, id == pageID, let prompt = body["prompt"] as? String {
                workspace.askAssistant(from: id, prompt: prompt, context: body["context"] as? EditorMessage ?? [:])
            }
        case "browseTemplates":
            if let id = body["pageId"] as? String, id == pageID { workspace.pageSheet = .fill(id) }
        case "embedFrame": positionPlayer(body)
        case "log":
            if body["level"] as? String == "error", let text = body["text"] as? String, text.hasPrefix("host message failed:") {
                saveFailure = text
            }
        case "ready", "pageRendered", "titleDraft", "metrics", "state", "pageDrag": break
        default:
            if type == "storeFiles" { beginImport() }
            Task { @MainActor in
                defer { if type == "storeFiles" { endImport() } }
                do { replyHandler(try await handle(type, body), nil) }
                catch {
                    if type == "conflictState" { workspace.report(error) }
                    replyHandler(nil, error.localizedDescription)
                }
            }
            return
        }
        replyHandler(nil, nil)
    }

    private func handle(_ type: String, _ body: EditorMessage) async throws -> Any? {
        let id = body["pageId"] as? String ?? ""
        switch type {
        case "openToday":
            guard let date = body["date"] as? String else { throw CocoaError(.coderReadCorrupt) }
            do {
                let note = try await workspace.perform { try $0.today(localDate: date) }
                workspace.open(note.pageId)
            } catch { workspace.report(error) }
            return nil
        case "pageHtml":
            let anchor = body["anchor"] as? String
            let html = try await workspace.perform { $0.embedHtml(pageId: id, anchor: anchor) }
            return ["html": html as Any? ?? NSNull()]
        case "backlinks":
            let links = try await workspace.perform { try $0.backlinks(pageId: id) }
            return ["items": links.map { link -> EditorMessage in
                ["pageId": link.sourceId, "title": link.title, "icon": link.icon as Any? ?? NSNull(), "contexts": link.contexts]
            }]
        case "unlinkedMentions":
            let mentions = try await workspace.perform { try $0.unlinkedMentions(pageId: id, limit: 100) }
            return ["items": mentions.map { link -> EditorMessage in
                ["pageId": link.sourceId, "title": link.title, "icon": link.icon as Any? ?? NSNull(), "snippet": link.snippet,
                 "block": link.block, "from": link.from, "to": link.to, "text": link.text]
            }]
        case "conflictState": return try await refreshCopy(body)
        case "applyStarter":
            do {
                guard let name = body["starter"] as? String else { throw CocoaError(.coderReadCorrupt) }
                guard let starter = try Starter.catalog().first(where: { $0.id == name }) else {
                    throw EditorError(String(localized: "This starter is not part of this version of Basa."))
                }
                try await fill(id, with: starter.fields())
                return ["ok": true] as EditorMessage
            } catch { return ["ok": false, "error": Workspace.message(for: error)] as EditorMessage }
        case "dialog": return await dialog(body)
        case "toast": return await displayToast(body)
        case "embedContent", "embedFolder": return ["ok": embeds.register(body, root: workspace.root)]
        case "preferences": return try preferences(body)
        case "propertyTypes": return try propertyTypes(body)
        default: return try await fileRequest(type, body)
        }
    }

    func updateAppearance() {
        guard let webView else { return }
        themeRevision = ThemeStore.shared.revision
        webView.backgroundColor = .basaCanvas
        let size = UIFont.preferredFont(forTextStyle: .body).pointSize
        Task {
            do {
                _ = try await webView.callAsyncJavaScript("document.documentElement.style.webkitTextSizeAdjust = percent;",
                    arguments: ["percent": "\(size / 17 * 100)%"], in: nil, contentWorld: .page)
                try await send(["type": "preferencesChanged", "values": try preferences(["operation": "get"])])
            } catch { workspace.report(error) }
        }
    }

    private func preferences(_ body: EditorMessage) throws -> EditorMessage {
        var values = try workspace.editorPreferences()
        if let patch = body["patch"] as? EditorMessage, body["operation"] as? String == "set" {
            values = try workspace.setEditorPreferences(patch)
        }
        values["vaultKey"] = workspace.vault.stateKey()
        values["reduceMotion"] = UIAccessibility.isReduceMotionEnabled
        values["locale"] = AppLanguage.running
        // The theme is one for every workspace, so it is not part of what is stored here.
        values["colorTheme"] = ThemeStore.shared.active?.editorValue ?? NSNull()
        values["canOpenPageInNewTab"] = false
        return values
    }

    private func propertyTypes(_ body: EditorMessage) throws -> [String: String] {
        let path = workspace.root.path
        let name = "property-types.json"
        if body["operation"] as? String == "write", let types = body["types"] as? [String: String] {
            let url = URL(fileURLWithPath: vaultOwnFileToWrite(root: path, name: name))
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            var data = try JSONSerialization.data(withJSONObject: ["types": types], options: [.prettyPrinted, .sortedKeys])
            data.append(10)
            try data.write(to: url, options: .atomic)
            return types
        }
        let url = URL(fileURLWithPath: vaultOwnFileToRead(root: path, name: name))
        guard FileManager.default.fileExists(atPath: url.path) else { return [:] }
        let object = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? EditorMessage
        guard let types = object?["types"] as? [String: String] else { throw CocoaError(.coderReadCorrupt) }
        return types
    }
}
