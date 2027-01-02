import SwiftUI
import WebKit

struct EditorError: LocalizedError {
    let errorDescription: String?
    init(_ description: String) { errorDescription = description }
}

typealias EditorMessage = [String: Any]

func editorObject(_ json: String) throws -> EditorMessage {
    guard let object = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? EditorMessage else {
        throw CocoaError(.coderReadCorrupt)
    }
    return object
}

func editorJSON(_ value: Any) throws -> String {
    String(decoding: try JSONSerialization.data(withJSONObject: value), as: UTF8.self)
}

// Cancelling a Swift task doesn't cancel a WebKit evaluation. Resolve the waiter only once,
// including when WebKit eventually delivers a reply after the leave was already refused.
@MainActor
private final class EditorReply {
    private var pending: CheckedContinuation<Any?, Error>?
    init(_ pending: CheckedContinuation<Any?, Error>) { self.pending = pending }

    func finish(_ result: Result<Any?, Error>) {
        pending?.resume(with: result)
        pending = nil
    }
}

/// Lays a page out on paper. `UIPrintPageRenderer` takes its paper from a print job; there is none for a PDF.
private final class PaperRenderer: UIPrintPageRenderer {
    private let paper: CGRect

    init(paper: CGRect) {
        self.paper = paper
        super.init()
    }

    override var paperRect: CGRect { paper }
    override var printableRect: CGRect { paper.insetBy(dx: 42, dy: 48) }
}

@MainActor
final class EditorHost: NSObject, ObservableObject {
    struct Conflict {
        let file: String
        let request: String
        var saved = false
    }

    let workspace: Workspace
    weak var webView: EditorWKWebView?
    lazy var format = FormatBarFeature(host: self)
    let embeds = EditorEmbeds()
    let scroll = ScrollChrome()
    var players: [String: WKWebView] = [:]
    var downloads: [String: Task<URL, Error>] = [:]
    var exportFolder: URL?
    var dialogReply: ((Any?) -> Void)?
    var toastReply: ((Bool) -> Void)?
    var toastTimeout: Task<Void, Never>?
    @Published var presentation: EditorPresentation?
    @Published var toast: EditorToast?
    @Published var loading = true
    private var draggingBlock = false
    @Published var failure: String?
    @Published var saveFailure: String?
    @Published var conflict: Conflict?
    @Published var recoveryDate: Date?
    private var keptDraft = false
    private var verifiedDraft: String?
    private var subscription: UInt64?
    private var ready = false
    private var wanted: String?
    private(set) var pageID: String?
    private var session: PageSession?
    private var tail: Task<Void, Never>?
    private var serial: UInt64 = 0
    private var needsReload = false
    private var commandFailure: String?
    private var pendingImports = 0
    private var processLost = false
    private var mounted = false
    /// The theme the editor was last told about (`ThemeStore.revision`).
    var themeRevision = -1
    private var chrome: (top: CGFloat, bottom: CGFloat)?
    private var scrollReport: (page: String, top: CGFloat)?

    init(workspace: Workspace) { self.workspace = workspace }

    func mount(_ id: String) {
        mounted = true
        workspace.flushEditor = { [weak self] in try await self?.flush() }
        workspace.preferencesChanged = { [weak self] in self?.updateAppearance() }
        workspace.insertMarkdown = { [weak self] markdown in try await self?.insert(markdown) == true }
        // The theme may have changed while another editor was the open one.
        if pageID != nil, themeRevision != ThemeStore.shared.revision { updateAppearance() }
        workspace.selectedText = { [weak self] in await self?.selectedText() }
        workspace.printPage = { [weak self] title in
            guard let self else { throw CancellationError() }
            return try self.printedPage(title: title)
        }
        workspace.fillPage = { [weak self] id, fields in
            guard let self else { throw CancellationError() }
            try await self.fill(id, with: fields)
        }
        if subscription == nil {
            subscription = workspace.vault.subscribe(subscriber: VaultEvents { [weak self] event in self?.notify(event) })
        }
        open(id)
    }

    func unmount() {
        mounted = false
        scrollReport = nil
        draggingBlock = false
        workspace.flushEditor = nil
        workspace.preferencesChanged = nil
        workspace.insertMarkdown = nil
        workspace.selectedText = nil
        workspace.printPage = nil
        workspace.fillPage = nil
        if let subscription { workspace.vault.unsubscribe(token: subscription) }
        subscription = nil
        dismissPresentation()
        finishToast(false)
        removePlayers()
    }

    func didLoad() {
        ready = true
        processLost = false
        if let wanted { open(wanted) }
    }

    func failed(_ error: Error, terminated: Bool = false) {
        draggingBlock = false
        ready = false
        processLost = terminated
        failure = error.localizedDescription
    }

    func retry() {
        failure = nil
        if ready, let wanted { open(wanted) }
        else {
            session = nil
            pageID = nil
            webView?.load(URLRequest(url: Hosting.editorIndexURL))
        }
    }

    func open(_ id: String) {
        wanted = id
        guard ready, pageID != id else { return }
        draggingBlock = false
        finishToast(false)
        loading = true
        failure = nil
        enqueue { [self] in
            guard wanted == id, pageID != id else { return }
            // Not when the editor loads: one that waits in `EditorPool` would miss later changes.
            if pageID == nil || themeRevision != ThemeStore.shared.revision { updateAppearance() }
            do {
                let (next, load, mirror, kept) = try await workspace.perform { vault in
                    let next = try vault.openPage(pageId: id)
                    return (next, try editorObject(next.load()), vault.mirrorJson(), next.keptAside())
                }
                guard wanted == id else { return }
                try await send(["type": "formatBar", "enabled": true])
                try await sendChrome()
                try await sendMirror(mirror)
                removePlayers()
                embeds.clear()
                var message = load
                message["restore"] = workspace.editorViews[id]
                try await send(message)
                pageID = id
                session = next
                recoveryDate = kept.map { Date(timeIntervalSince1970: Double($0) / 1_000) }
                keptDraft = false
                verifiedDraft = nil
                saveFailure = nil
                conflict = nil
                needsReload = false
                commandFailure = nil
                loading = false
                if let target = workspace.revealTask, target.pageID == id {
                    try await send(["type": "revealTask", "pageId": id, "index": target.index])
                    workspace.revealTask = nil
                }
            } catch {
                if wanted == id { failure = error.localizedDescription }
            }
        }
    }

    @discardableResult
    func send(_ message: EditorMessage) async throws -> Any? {
        guard let webView, ready else { throw EditorError(String(localized: "The editor is unavailable.")) }
        let script = "const result = window.basa.receive(message); return (result === undefined || result === null) ? false : result;"
        let args = ["message": message]
        if let type = message["type"] as? String, type == "flush" || type == "patch" {
            return try await withCheckedThrowingContinuation { continuation in
                let reply = EditorReply(continuation)
                let timeout = Task {
                    do { try await Task.sleep(for: .seconds(5)) } catch { return }
                    reply.finish(.failure(EditorError(String(localized: "The editor didn’t respond. Your page is still open."))))
                }
                webView.callAsyncJavaScript(script, arguments: args, in: nil, in: .page) { result in
                    timeout.cancel()
                    reply.finish(result.map { $0 as Any? })
                }
            }
        }
        return try await webView.callAsyncJavaScript(script, arguments: args, in: nil, contentWorld: .page)
    }

    private func sendMirror(_ json: String) async throws {
        let pages = try JSONSerialization.jsonObject(with: Data(json.utf8))
        try await send(["type": "mirror", "pages": pages])
    }

    // Only mutations and their replies share this queue. A dialog or a download must never hold up a write.
    private func enqueue(_ operation: @escaping @MainActor () async throws -> Void) {
        let previous = tail
        serial &+= 1
        let sequence = serial
        tail = Task { [self] in
            await previous?.value
            do { try await operation() }
            catch { saveFailure = error.localizedDescription }
            if serial == sequence { tail = nil }
        }
    }

    /// What the shell's glass covers at the top and bottom of the page (`Workspace.chrome`). The editor takes it
    /// before it loads a page, so the page is drawn clear of the glass from its first frame, and again at each change.
    func setChrome(top: CGFloat, bottom: CGFloat) {
        chrome = (top, bottom)
        guard ready, webView != nil else { return }
        Task {
            do { try await sendChrome() }
            catch { workspace.report(error) }
        }
    }

    private func sendChrome() async throws {
        guard let chrome else { return }
        try await send(["type": "chrome", "top": Double(chrome.top), "bottom": Double(chrome.bottom)])
    }

    /// A tap on the status bar (`StatusTapScroller`): the open page goes back to its top. Not while a block is lifted,
    /// a page is opening or the editor is not showing one.
    func returnToTop() {
        guard mounted, let id = pageID, wanted == id, ready, !loading, failure == nil, !draggingBlock else { return }
        Task {
            do { try await send(["type": "scrollToTop", "pageId": id]) }
            catch { workspace.report(error) }
        }
    }

    /// Writes `markdown` at the cursor of the open page. False when the page cannot be edited.
    func insert(_ markdown: String) async throws -> Bool {
        guard mounted, let id = pageID, wanted == id, ready, !loading, failure == nil else { return false }
        return try await send(["type": "insertMarkdown", "pageId": id, "markdown": markdown]) as? Bool == true
    }

    /// The page's scroll offset, as the editor reports it. It names its page: a report of any page but the one wanted
    /// is from one that is being left, and the shell is not told of it.
    func scrolled(_ message: EditorMessage) {
        guard mounted, failure == nil, let id = message["pageId"] as? String, id == wanted,
              let value = (message["top"] as? NSNumber)?.doubleValue, value.isFinite else { return }
        let top = CGFloat(max(0, value))
        if let last = scrollReport, last.page == id, last.top == top { return }
        scrollReport = (id, top)
        scroll.scrolled(to: top)
    }

    func blockDrag(_ message: EditorMessage) {
        guard let pageID, message["pageId"] as? String == pageID, wanted == pageID,
              subscription != nil, ready, !loading, failure == nil else { return }
        switch message["phase"] as? String {
        case "lift" where !draggingBlock:
            draggingBlock = true
            Feedback.lift()
        case "drop" where draggingBlock:
            draggingBlock = false
            Feedback.drop()
        case "cancel":
            draggingBlock = false
        default: break
        }
    }

    func mutate(_ message: EditorMessage) {
        enqueue { [self] in
            guard let session else { throw EditorError(String(localized: "No page is open.")) }
            let json = try editorJSON(message)
            if message["type"] as? String == "execute" {
                let (result, mirror) = try await workspace.perform { vault in
                    (try editorObject(vault.execute(requestJson: json)), vault.mirrorJson())
                }
                if result["ok"] as? Bool != true {
                    commandFailure = result["error"] as? String ?? String(localized: "The change was refused.")
                }
                try await send(result)
                try await sendMirror(mirror)
                try await reconcile(session)
            } else {
                guard message["pageId"] as? String == pageID else {
                    throw EditorError(String(localized: "The page changed before this edit was saved."))
                }
                let replies = try await workspace.perform { _ in try session.write(writeJson: json).map(editorObject) }
                guard let ack = replies.first, ack["type"] as? String == "ack", let request = ack["requestId"] as? String else {
                    throw EditorError(String(localized: "The workspace didn’t acknowledge the edit."))
                }
                keptDraft = ack["keptAside"] as? Bool == true
                verifiedDraft = keptDraft && ack["keptAsideUpdated"] as? Bool == false ? request : nil
                switch ack["outcome"] as? String {
                case "applied", "merged": saveFailure = nil
                case "conflict":
                    let file = (ack["conflict"] as? EditorMessage)?["file"] as? String
                    conflict = Conflict(file: file ?? "", request: request)
                default:
                    let message = ack["error"] as? String ?? String(localized: "Couldn’t save the page.")
                    saveFailure = keptDraft ? message + " " + String(localized: "A local draft was kept on this iPhone.") : message
                }
                try await send(ack)
                for reply in replies.dropFirst() { try await accept(reply, session) }
                if needsReload { try await reloadWhenClean(session) }
            }
            workspace.refresh()
        }
    }

    /// Fills the open, empty page from a template or a starter (`page.applyTemplate`), then loads it with the caret at
    /// its start. The core refuses a page that has content.
    func fill(_ id: String, with fields: EditorMessage) async throws {
        guard id == pageID, session != nil else {
            throw EditorError(String(localized: "The page changed before the template was applied."))
        }
        try await flush()
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            enqueue { [self] in
                do {
                    guard let session, id == pageID else {
                        throw EditorError(String(localized: "The page changed before the template was applied."))
                    }
                    let now = Date.now
                    var command = VaultHandle.command("page.applyTemplate", fields)
                    command["id"] = id
                    command["tzOffsetMinutes"] = TimeZone.current.secondsFromGMT(for: now) / 60
                    let (load, mirror) = try await workspace.perform { vault in
                        try vault.apply([command])
                        return (try editorObject(session.load()), vault.mirrorJson())
                    }
                    try await sendMirror(mirror)
                    var message = load
                    message["focus"] = "start"
                    try await send(message)
                    needsReload = false
                    workspace.refresh()
                    continuation.resume()
                } catch { continuation.resume(throwing: error) }
            }
        }
    }

    private func selectedText() async -> String? {
        guard let webView, ready, !loading else { return nil }
        // Without an answer the assistant opens without a selection.
        let text = try? await webView.callAsyncJavaScript("return String(window.getSelection() ?? '');", arguments: [:], in: nil,
                                                          contentWorld: .defaultClient) as? String
        guard let text, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        return text
    }

    /// The open page laid out by its print styles on A4, or Letter where that is the paper in use.
    private func printedPage(title: String) throws -> URL {
        guard let webView, ready, !loading, failure == nil else {
            throw EditorError(String(localized: "Wait for the page to open before exporting it."))
        }
        let letter = ["US", "CA", "MX"].contains(Locale.current.region?.identifier ?? "")
        let paper = CGRect(x: 0, y: 0, width: letter ? 612 : 595.2, height: letter ? 792 : 841.8)
        let renderer = PaperRenderer(paper: paper)
        renderer.addPrintFormatter(webView.viewPrintFormatter(), startingAtPageAt: 0)
        let pages = renderer.numberOfPages
        guard pages > 0 else { throw EditorError(String(localized: "The page could not be laid out as a PDF.")) }
        let data = UIGraphicsPDFRenderer(bounds: paper).pdfData { context in
            renderer.prepare(forDrawingPages: NSRange(location: 0, length: pages))
            for page in 0..<pages {
                context.beginPage()
                renderer.drawPage(at: page, in: paper)
            }
        }
        let name = title.components(separatedBy: CharacterSet(charactersIn: "/\\:\0").union(.newlines)).joined(separator: "-")
        let url = try workspace.exportFolder().appendingPathComponent(String((name.isEmpty ? "Untitled" : name).prefix(80)) + ".pdf")
        try data.write(to: url, options: .atomic)
        return url
    }

    func refreshCopy(_ message: EditorMessage) async throws -> EditorMessage {
        guard let session, let conflict, !conflict.file.isEmpty,
              message["pageId"] as? String == pageID, message["requestId"] as? String == conflict.request,
              let doc = message["doc"] else { throw EditorError(String(localized: "Couldn’t identify the conflict copy.")) }
        let json = try editorJSON(doc)
        try await workspace.perform { _ in try session.refreshConflictCopy(copy: conflict.file, docJson: json) }
        self.conflict?.saved = true
        return ["ok": true, "file": conflict.file]
    }

    func recover(restore: Bool) {
        guard let draft = recoveryDate, let page = pageID else { return }
        enqueue { [self] in
            guard let session, page == pageID, recoveryDate == draft else { return }
            do {
                if restore {
                    let message = try await workspace.perform { _ in try editorObject(session.restoreKeptAside()) }
                    try await send(message)
                    workspace.refresh()
                } else {
                    try await workspace.perform { _ in try session.discardKeptAside() }
                }
                recoveryDate = nil
            } catch { workspace.report(error) }
        }
    }

    // An explicit discard is the escape hatch for a permanently refused write. Never replace an
    // editable document just because a save failed or a second navigation request came in.
    func discardEdits() {
        guard let page = pageID else { return }
        enqueue { [self] in
            guard let session, page == pageID, recoveryDate == nil, saveFailure != nil, conflict == nil else { return }
            webView?.endEditing(true)
            webView?.isUserInteractionEnabled = false
            defer { webView?.isUserInteractionEnabled = true }
            let message = try await workspace.perform { [keptDraft] _ in
                if keptDraft { try session.discardKeptAside() }
                return try editorObject(session.load())
            }
            try await send(message)
            keptDraft = false
            verifiedDraft = nil
            saveFailure = nil
        }
    }

    func resolve(keepMine: Bool) {
        guard let request = conflict?.request, let page = pageID else { return }
        enqueue { [self] in
            guard let session, page == pageID, let conflict, request == conflict.request, conflict.saved else { return }
            let message = try await workspace.perform { _ in
                try editorObject(keepMine ? session.keepMine(copy: conflict.file) : session.load())
            }
            try await send(message)
            self.conflict = nil
            saveFailure = nil
            workspace.refresh()
        }
    }

    func notify(_ event: FfiChangeEvent) {
        guard ready, pageID != nil else { return }
        enqueue { [self] in
            let pages = event.changed + event.removed
            if !pages.isEmpty { try await send(["type": "pageHtmlChanged", "pageIds": pages]) }
            if !event.files.isEmpty { try await send(["type": "filesChanged", "paths": event.files]) }
        }
    }

    func changed() {
        guard ready, pageID != nil else { return }
        enqueue { [self] in
            guard let session else { return }
            let mirror = try await workspace.perform { $0.mirrorJson() }
            try await sendMirror(mirror)
            try await reconcile(session)
        }
    }

    private func reconcile(_ session: PageSession) async throws {
        guard conflict == nil else { return }
        if let json = try await workspace.perform({ _ in session.externalChange() }) {
            try await accept(editorObject(json), session)
        }
        if needsReload { try await reloadWhenClean(session) }
    }

    private func accept(_ message: EditorMessage, _ session: PageSession) async throws {
        switch message["type"] as? String {
        case "patch":
            guard let to = message["toRevision"] as? String else { throw CocoaError(.coderReadCorrupt) }
            let reply: EditorMessage?
            do { reply = try await send(message) as? EditorMessage }
            catch {
                try await workspace.perform { _ in session.patchResult(toRevision: to, applied: false) }
                needsReload = true
                throw error
            }
            let applied = reply?["applied"] as? Bool == true
            try await workspace.perform { _ in session.patchResult(toRevision: to, applied: applied) }
            if !applied && (reply?["reason"] as? String ?? "stale") == "stale" { needsReload = true }
        case "reload": needsReload = true
        case "conflictCopies":
            if let files = message["copies"] as? [String], !files.isEmpty {
                showNotice(String(localized: "Conflict copies: \(files.joined(separator: ", "))"))
            }
        default: throw CocoaError(.coderReadCorrupt)
        }
    }

    private func reloadWhenClean(_ session: PageSession) async throws {
        guard let pageID, conflict == nil else { return }
        webView?.isUserInteractionEnabled = false
        defer { webView?.isUserInteractionEnabled = true }
        let reply = try await flushReply(pageID)
        guard reply["dirty"] as? Bool == false else { return }
        let message = try await workspace.perform { _ in try editorObject(session.load()) }
        try await send(message)
        needsReload = false
    }

    private func flushReply(_ id: String) async throws -> EditorMessage {
        guard let reply = try await send(["type": "flush", "pageId": id]) as? EditorMessage,
              reply["dirty"] is Bool else { throw EditorError(String(localized: "Couldn’t confirm that your edits were saved.")) }
        return reply
    }

    func beginImport() { pendingImports += 1 }
    func endImport() { pendingImports -= 1 }

    func retrySave() {
        Task {
            do { try await flush() }
            catch { workspace.report(error) }
        }
    }

    // Flush may synchronously post both a title command and a body write. Wait for their Rust replies,
    // then ask again: the first ack can expose edits made while that write was outstanding.
    func flush() async throws {
        guard !processLost else {
            throw EditorError(String(localized: "The editor stopped. Reopen the page to check its last saved version."))
        }
        guard let pageID, ready else { return }
        guard pendingImports == 0 else { throw EditorError(String(localized: "Wait for the attachment to finish importing.")) }
        webView?.endEditing(true)
        webView?.isUserInteractionEnabled = false
        defer { webView?.isUserInteractionEnabled = true }
        var checkedKeptDraft = false
        for _ in 0..<20 {
            let before = serial
            let reply = try await flushReply(pageID)
            await tail?.value
            if let commandFailure {
                self.commandFailure = nil
                throw EditorError(commandFailure)
            }
            if let saveFailure {
                // A refusal of a write already in flight may not include the last keystrokes.
                // Only a fresh flush whose exact tree Rust read back unchanged permits leaving.
                if keptDraft, let request = reply["requestId"] as? String {
                    if verifiedDraft == request, tail == nil { return }
                    if checkedKeptDraft { throw EditorError(saveFailure) }
                    checkedKeptDraft = true
                    continue
                }
                throw EditorError(saveFailure)
            }
            if let conflict {
                throw EditorError(conflict.saved ? String(localized: "Choose which version to keep before leaving.")
                    : String(localized: "The conflict copy hasn’t been saved yet."))
            }
            if reply["dirty"] as? Bool == false, serial == before, tail == nil {
                workspace.editorViews[pageID] = reply["view"] as? EditorMessage
                return
            }
        }
        throw EditorError(String(localized: "Edits are still pending. Finish typing and try again."))
    }
}
