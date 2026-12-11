import Foundation
import os

// New in Basa: the read-only page host of the template picker. It draws a page of a store with the
// editor, as the page view does, but it can only look: the page is loaded with `readOnly: true`, so the editor offers no edit,
// and the host answers no write. It sends the editor the mirror and `loadPage`, nothing else; it never opens a write path of
// the store (`execute`, `storeFile`, `reorder`, `today`, `restore`, `revert`), never writes through the page's editing session,
// never sends `flush`, and keeps no view state, no Back or Forward history and no tab.
//
// What the editor asks for while it shows a page is answered from here:
// - `pageRendered` ends the timing of a page; `openPage` (a row or a link) shows that page in the preview, and the trail is the
//   breadcrumb that goes back;
// - `preferences` and `propertyTypes` are read from the user's vault so that the page looks as it does there; their writes are
//   dropped;
// - `write` is rejected and `execute` fails, so that an editor that tried anyway rolls its change back; the store is not asked;
// - `backlinks` is empty; `storeFiles`, `fetchImage`, `getFile`, `dialog`, `openTag`, `openToday` and the rest get no handler.
//
// The host does not own the vault it shows: `TemplatePickerModel` opens and closes the temporary vault of a starter.

/// A page tree the preview can show: the store to read, the page to start at, and where its files are for `basa://files/`.
struct TemplatePreviewContent {
    var store: any VaultStore
    var root: PageID
    var vaultRoot: URL?
}

@MainActor
final class TemplatePreviewHost: ObservableObject {
    struct Crumb: Equatable, Identifiable {
        var id: PageID
        var title: String
    }

    enum Phase: Equatable {
        /// Nothing is shown (before the first page, and after `unload`).
        case idle
        /// A page is being read and drawn; what the web view shows meanwhile is the previous page.
        case loading
        /// The editor reported the page drawn.
        case shown
        case failed(String)
    }

    static let readOnlyMessage = String(localized: "This is a preview of a template. Use the template to edit it.")
    private static let log = Logger(subsystem: "dev.basa", category: "template-preview")

    /// The pages shown inside the preview, the template's own page first; the last is on screen.
    @Published private(set) var trail: [Crumb] = []
    @Published private(set) var phase = Phase.idle
    /// How long the last page took from the request to the editor's `pageRendered`.
    @Published private(set) var lastFrame: Duration?
    /// The web view of the picker, when the host was made with `makeWeb()`.
    private(set) var session: EditorSession?

    /// Called with the time a page took to be drawn, for the page the request named.
    var onFrame: ((PageID, Duration) -> Void)?

    private let link: any EditorLink
    private let assets: (URL?) -> Void
    private let preferences: () -> [String: Any]
    private var content: TemplatePreviewContent?
    private var titles: [PageID: String] = [:]
    /// Numbers the requests; a request that a later one overtook stops.
    private var serial = 0
    private var waitingFrame: (page: PageID, since: ContinuousClock.Instant)?

    /// - Parameters:
    ///   - link: the editor's web view.
    ///   - router: the web view's bridge router; the host registers its handlers on it.
    ///   - assets: sets the folder `basa://files/` serves, for each store shown.
    ///   - preferences: the editor preferences the user chose, as the editor reads them (`VaultPreferences.values`).
    init(
        link: any EditorLink, router: BridgeRouter, assets: @escaping (URL?) -> Void,
        preferences: @escaping () -> [String: Any]
    ) {
        self.link = link
        self.assets = assets
        self.preferences = preferences
        register(with: router)
    }

    /// A host over one new web view that keeps nothing, with the editor loading at once. Links the editor hands to the system
    /// go nowhere: a preview does not leave the app.
    static func makeWeb(preferences: @escaping () -> [String: Any]) -> TemplatePreviewHost {
        let session = EditorSession(opener: PreviewOpener(), ephemeral: true)
        let host = TemplatePreviewHost(
            link: session, router: session.router,
            assets: { [weak session] root in session?.controller.schemeHandler.sources.vaultRoot = root },
            preferences: preferences
        )
        host.session = session
        // without an initial load the session would send the editor its fixture page when the bundle has loaded
        session.initialLoad = { [] }
        session.start()
        return host
    }

    // MARK: Showing

    /// Shows the root page of `content`, replacing what was shown. A later `present` or `unload` stops this one.
    func present(_ content: TemplatePreviewContent) async {
        serial += 1
        let mine = serial
        let started = ContinuousClock.now
        self.content = content
        trail = []
        titles = [:]
        phase = .loading
        assets(content.vaultRoot)
        do {
            let mirrorJSON = try await content.store.mirrorJSON()
            guard mine == serial else { return }
            let mirror = try HostMessage.mirror(json: mirrorJSON)
            titles = Self.titles(inMirror: mirrorJSON)
            let load = try await loadMessage(content.root, in: content.store)
            guard mine == serial else { return }
            trail = [Crumb(id: content.root, title: titles[content.root] ?? "")]
            waitingFrame = (content.root, started)
            try await link.deliver([mirror, load])
        } catch {
            guard mine == serial else { return }
            phase = .failed(Self.message(for: error))
        }
    }

    /// Forgets the page and the store; the web view keeps drawing the last page until the next `present`, so that a change of
    /// template does not flash blank.
    func unload() {
        serial += 1
        content = nil
        titles = [:]
        trail = []
        waitingFrame = nil
        phase = .idle
    }

    /// Shows `id` inside the preview, if the store has it: a page already on the trail goes back to it, any other is added.
    func open(_ id: PageID) async {
        guard let content, titles[id] != nil, id != trail.last?.id else { return }
        if let at = trail.firstIndex(where: { $0.id == id }) {
            await go(toTrail: at)
            return
        }
        await show(id, trail: trail + [Crumb(id: id, title: titles[id] ?? "")], in: content)
    }

    /// One page back on the trail; nothing at the template's own page.
    func back() async {
        guard trail.count > 1 else { return }
        await go(toTrail: trail.count - 2)
    }

    /// The page at `index` of the trail, dropping the pages after it.
    func go(toTrail index: Int) async {
        guard let content, trail.indices.contains(index), index != trail.count - 1 else { return }
        await show(trail[index].id, trail: Array(trail[...index]), in: content)
    }

    private func show(_ id: PageID, trail newTrail: [Crumb], in content: TemplatePreviewContent) async {
        serial += 1
        let mine = serial
        let started = ContinuousClock.now
        phase = .loading
        do {
            let load = try await loadMessage(id, in: content.store)
            guard mine == serial else { return }
            trail = newTrail
            waitingFrame = (id, started)
            try await link.deliver([load])
        } catch {
            guard mine == serial else { return }
            phase = .failed(Self.message(for: error))
        }
    }

    /// The page's `loadPage` as the core composes it, marked read-only. The editing session that read it is dropped unused.
    private func loadMessage(_ id: PageID, in store: any VaultStore) async throws -> HostMessage {
        let editing = try await store.openPage(id: id)
        let json = try await editing.load()
        guard var message = PageEditFlow.parse(json), message["type"] as? String == "loadPage" else {
            throw VaultStoreError.internalFailure(message: "load() did not return a loadPage message")
        }
        message["readOnly"] = true
        message["readOnlyReason"] = Self.readOnlyMessage
        message.removeValue(forKey: "conflictCopies")
        return .raw(message)
    }

    // MARK: Messages of the editor

    private func register(with router: BridgeRouter) {
        router.register("pageRendered") { [weak self] body in
            self?.rendered(body["pageId"] as? String)
            return nil
        }
        router.register("openPage") { [weak self] body in
            guard let id = body["pageId"] as? String else { return nil }
            await self?.open(id)
            return nil
        }
        router.register("write") { [weak self] body in
            self?.reject(write: body)
            return nil
        }
        router.register("execute") { [weak self] body in
            self?.reject(execute: body)
            return nil
        }
        router.register("preferences") { [weak self] body in
            guard let self, body["operation"] as? String == "get" else { return nil }
            return self.preferences()
        }
        router.register("propertyTypes") { [weak self] body in
            guard let self, body["operation"] as? String == "read" else { return nil }
            return Self.propertyTypes(in: self.content?.vaultRoot)
        }
        router.register("backlinks") { _ in ["items": [Any]()] }
    }

    private func rendered(_ page: PageID?) {
        guard let waiting = waitingFrame, waiting.page == page else { return }
        waitingFrame = nil
        let elapsed = ContinuousClock.now - waiting.since
        lastFrame = elapsed
        phase = .shown
        Self.log.notice("preview frame \(Self.milliseconds(elapsed), privacy: .public) ms")
        onFrame?(waiting.page, elapsed)
    }

    /// A write of a read-only page is refused as the page flow refuses it (`read_only`).
    private func reject(write body: [String: Any]) {
        let ack = HostMessage.ack(
            requestId: body["requestId"] as? String ?? "", ok: false, revision: nil, error: String(localized: "This page is read-only."),
            outcome: .rejected, code: "read_only"
        )
        Task { [link] in _ = try? await link.send(ack) }
    }

    /// A command batch fails without reaching the store, so that the editor undoes what it showed.
    private func reject(execute body: [String: Any]) {
        guard let commandID = body["commandId"] as? String else { return }
        let result = HostMessage.commandResult(commandId: commandID, ok: false, error: Self.readOnlyMessage)
        Task { [link] in _ = try? await link.send(result) }
    }

    // MARK: Helpers

    static func milliseconds(_ duration: Duration) -> Double {
        Double(duration.components.seconds) * 1000 + Double(duration.components.attoseconds) / 1e15
    }

    /// The page titles of a mirror, by id.
    nonisolated static func titles(inMirror json: String) -> [PageID: String] {
        guard let entries = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [[String: Any]] else { return [:] }
        var titles: [PageID: String] = [:]
        for entry in entries {
            if let id = entry["id"] as? String { titles[id] = entry["title"] as? String ?? "" }
        }
        return titles
    }

    /// The vault's custom property types (`property-types.json` in its own folder), read and never written; empty
    /// without the file.
    nonisolated static func propertyTypes(in root: URL?) -> [String: String] {
        guard let root,
              case let url = URL(fileURLWithPath: vaultOwnFileToRead(root: root.path, name: "property-types.json")),
              let data = try? Data(contentsOf: url),
              let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let types = object["types"] as? [String: String] else { return [:] }
        return types
    }

    private static func message(for error: Error) -> String {
        (error as? LocalizedError)?.errorDescription ?? String(localized: "The template could not be shown: \(error.localizedDescription)")
    }
}

/// The preview does not hand a link to the system.
private final class PreviewOpener: ExternalOpener {
    func open(_ url: URL) {}
}
