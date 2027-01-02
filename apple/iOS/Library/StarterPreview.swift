import SwiftUI
import WebKit

struct StarterPreview: View {
    let starter: Starter
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var snapshot: StarterSnapshot?
    @State private var selected = ""
    @State private var failure: String?
    @State private var creationFailure: String?
    @State private var renderedID: String?
    @State private var creating = false
    @State private var retry = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        NavigationStack {
            Group {
                if let failure {
                    ContentUnavailableView {
                        Label("Couldn’t open preview", systemImage: "doc.text.magnifyingglass")
                    } description: { Text(failure) } actions: {
                        Button("Reload preview") { retry += 1 }
                    }
                } else if let snapshot {
                    StarterCanvas(snapshot: snapshot, selected: $selected, renderedID: $renderedID, failure: $failure)
                        .clipped()
                        .allowsHitTesting(!creating && renderedID == selected)
                        .accessibilityHidden(renderedID != selected)
                        .overlay {
                            if renderedID != selected {
                                ZStack {
                                    Color.basaCanvas
                                    ProgressView("Opening preview…")
                                }
                            }
                        }
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: renderedID)
                } else { ProgressView("Preparing \(starter.id)…") }
            }
            .canvasBackground()
            .navigationTitle(starter.id).navigationBarTitleDisplayMode(.inline)
            .navigationSubtitle(Text(verbatim: snapshot.map {
                $0.pages.count == 1 ? String(localized: "Preview · 1 page") : String(localized: "Preview · \($0.pages.count) pages")
            } ?? String(localized: "Preview")))
            .toolbarTitleMenu {
                if let snapshot {
                    Section("Included pages") {
                        ForEach(snapshot.pages, id: \.id) { page in
                            Button(page.title.isEmpty ? "Untitled" : page.title,
                                   systemImage: selected == page.id ? "checkmark" : page.kind == .database ? "tablecells" : "doc.text") {
                                selected = page.id
                            }.disabled(creating)
                        }
                    }
                }
            }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }.disabled(creating).accessibilityIdentifier("starter.close")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create") { create() }
                        .disabled(renderedID != selected || failure != nil || creating)
                        .accessibilityHint("Creates a copy of \(starter.id) with all included pages.")
                        .accessibilityIdentifier("starter.create")
                }
                if let snapshot, selected != snapshot.root, failure == nil {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Back to \(starter.id)", systemImage: "chevron.left") { selected = snapshot.root }
                            .disabled(creating)
                    }
                }
            }
            .alert("Couldn’t create page", isPresented: Binding(get: { creationFailure != nil }, set: { if !$0 { creationFailure = nil } })) {
                Button("OK") { creationFailure = nil }
            } message: { Text(creationFailure ?? "") }
        }
        .presentationDragIndicator(.visible)
        .interactiveDismissDisabled(creating)
        .overlay { if creating { ProgressView("Creating \(starter.id)…").padding().background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16)) } }
        .task(id: retry) {
            failure = nil
            snapshot = nil
            renderedID = nil
            do {
                let result = try await Task.detached(priority: .userInitiated) { [starter] in try starter.preview() }.value
                guard !Task.isCancelled else { return }
                guard result.messages[result.root] != nil else { throw CocoaError(.fileReadCorruptFile) }
                selected = result.root
                snapshot = result
            } catch { if !Task.isCancelled { failure = error.localizedDescription } }
        }
    }

    private func create() {
        creating = true
        Task {
            defer { creating = false }
            do {
                let id = try await workspace.perform { try starter.create(in: $0) }
                Feedback.success()
                dismiss()
                workspace.refresh()
                workspace.open(id)
            } catch { creationFailure = error.localizedDescription }
        }
    }
}

/// The preview has neither a vault handle nor access to the user's files, storage or editor write bridge.
private struct StarterCanvas: UIViewRepresentable {
    let snapshot: StarterSnapshot
    @Binding var selected: String
    @Binding var renderedID: String?
    @Binding var failure: String?

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        let dist = Bundle.main.bundleURL.appendingPathComponent("dist", isDirectory: true)
        let sources = SchemeSources(editorRoots: [dist], vaultRoot: nil, embed: { _ in nil })
        config.setURLSchemeHandler(BasaSchemeHandler(sources: sources), forURLScheme: Hosting.scheme)
        config.userContentController.addScriptMessageHandler(context.coordinator, contentWorld: .page, name: Hosting.bridgeName)
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.accessibilityIdentifier = "starter.preview"
        view.scrollView.contentInsetAdjustmentBehavior = .never
        view.isOpaque = false
        view.backgroundColor = UIColor.basaCanvas
        view.load(URLRequest(url: Hosting.editorIndexURL))
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) { context.coordinator.showSelection(in: view) }

    static func dismantleUIView(_ view: WKWebView, coordinator: Coordinator) {
        view.configuration.userContentController.removeScriptMessageHandler(forName: Hosting.bridgeName, contentWorld: .page)
        view.navigationDelegate = nil
        view.stopLoading()
    }

    @MainActor final class Coordinator: NSObject, WKNavigationDelegate, WKScriptMessageHandlerWithReply {
        private let canvas: StarterCanvas
        private var ready = false
        private var current: String?
        init(_ canvas: StarterCanvas) { self.canvas = canvas }

        func webView(_ view: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
            decisionHandler(action.targetFrame?.isMainFrame == true && action.request.url == Hosting.editorIndexURL && !ready ? .allow : .cancel)
        }

        func webView(_ view: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { canvas.failure = error.localizedDescription }
        func webView(_ view: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { canvas.failure = error.localizedDescription }
        func webViewWebContentProcessDidTerminate(_ view: WKWebView) {
            canvas.failure = String(localized: "The preview stopped unexpectedly.")
        }

        func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
            Task {
                do {
                    try await Hosting.waitForEditor(in: view)
                    let pages = try JSONSerialization.jsonObject(with: Data(canvas.snapshot.mirror.utf8))
                    _ = try await view.callAsyncJavaScript("return window.basa.receive({type:'mirror',pages});", arguments: ["pages": pages], in: nil, contentWorld: .page)
                    ready = true
                    showSelection(in: view)
                } catch { canvas.failure = error.localizedDescription }
            }
        }

        func showSelection(in view: WKWebView) {
            guard ready, current != canvas.selected, let json = canvas.snapshot.messages[canvas.selected] else { return }
            current = canvas.selected
            Task {
                do {
                    var load = try editorObject(json)
                    load["readOnly"] = true
                    // Keep the title in view while charts and embedded content settle.
                    load["restore"] = ["scrollTop": 0]
                    _ = try await view.callAsyncJavaScript("return window.basa.receive(load);", arguments: ["load": load], in: nil, contentWorld: .page)
                } catch { canvas.failure = error.localizedDescription }
            }
        }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                                   replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void) {
            let frame = message.frameInfo
            guard frame.isMainFrame, frame.securityOrigin.protocol == Hosting.scheme, frame.securityOrigin.host == Hosting.editorHost,
                  let body = message.body as? EditorMessage, let type = body["type"] as? String else {
                replyHandler(nil, "Untrusted preview message")
                return
            }
            switch type {
            case "pageRendered":
                if let id = body["pageId"] as? String, id == current, id == canvas.selected { canvas.renderedID = id }
            case "openPage":
                if let id = body["pageId"] as? String, canvas.snapshot.messages[id] != nil { canvas.selected = id }
            case "log":
                if body["level"] as? String == "error", let text = body["text"] as? String,
                   text.hasPrefix("host message failed:") { canvas.failure = text }
            case "preferences":
                replyHandler(["readingMode": true, "reduceMotion": UIAccessibility.isReduceMotionEnabled, "canOpenPageInNewTab": false], nil)
                return
            case "write", "execute":
                replyHandler(nil, "This preview is read only.")
                return
            default: break
            }
            replyHandler(nil, nil)
        }
    }
}
