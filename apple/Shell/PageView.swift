import SwiftUI

// The page view. It hosts the editor web view (`EditorSession` in hosted mode) for one
// page of a `VaultStore` and speaks bridge v1 (spec/BRIDGE.md). `PageHost` opens the page in the core
// (`VaultStore.openPage`), and `EditCoordinator` runs the edit path for it: the first load (the index mirror,
// then `loadPage`), the writes, the patches of external changes and the leave protocol on a page switch. A page
// the core reports read-only is loaded read-only and never written. The editor's `openPage`, `openTag` and
// `openToday` are handed to the closures, and the view does not act on them itself.
//
// Accessibility identifiers: `page.view` (the whole view), `page.error` (the text shown when the page could not
// be opened).

struct PageView: View {
    let pageID: PageID
    /// Changes when the store reports a change; the view then sends the mirror again and has the core check
    /// whether the open page changed (a change of the page's own write does not reload it).
    let refresh: Int
    /// Whether this is the selected tab's page view. Page views of other loaded tabs stay in the window, hidden; only
    /// the active one answers the automation probe. Its save state is shown by the window's tab strip.
    let isActive: Bool
    /// Whether the tab shows this page. A tab that went from its page to a route without one (Home, Tasks, the graph)
    /// keeps its page view, hidden and parked: the page was left as for a page switch, and the next page the tab shows
    /// opens in the same web view instead of loading the editor again.
    let shown: Bool
    let onHost: ((PageHost) -> Void)?
    @StateObject private var host: PageHost
    /// - Parameters:
    ///   - refresh: any value that changes when the open page has to be read again.
    ///   - onOpenPage: the editor opens a page, with an optional search term and heading or block anchor.
    ///   - onOpenTag: the editor opens a tag.
    ///   - onOpenToday: the editor opens the daily note of a local date, `YYYY-MM-DD`.
    ///   - opener: opens the links the editor hands to the system; `nil` is the system opener.
    ///   - onTitleDraft: the editor's title field changed, before the page is renamed.
    ///   - onSwitchEnded: a switch to the page with this id ended: shown (`true`), or cancelled because the open page
    ///     could not be left (`false`, the id is the page that stays).
    ///   - onHost: receives the host once the view exists, so the tab can leave its page before closing or unloading.
    ///   - onViewState: the page was left; where the reader was on it.
    ///   - viewStateFor: the page is about to open; where the reader was when a Back or Forward returns to it, `nil` for any
    ///     other way of opening it (the page then opens at its top).
    ///   - onOpenHtmlFile: the editor's Open of an HTML file's frame, with the file's vault-relative path; whether the file
    ///     is shown (`false` makes the editor say it is missing). `nil` shows nothing.
    init(
        store: any VaultStore,
        pageID: PageID,
        refresh: Int = 0,
        isActive: Bool = true,
        shown: Bool = true,
        onOpenPage: @escaping (_ pageID: PageID, _ find: String?, _ anchor: String?) -> Void,
        onOpenTag: @escaping (_ tag: String) -> Void,
        onOpenToday: @escaping (_ date: String) -> Void,
        opener: ExternalOpener? = nil,
        onTitleDraft: ((_ pageID: PageID, _ title: String) -> Void)? = nil,
        onSwitchEnded: ((_ pageID: PageID, _ shown: Bool) -> Void)? = nil,
        onHost: ((PageHost) -> Void)? = nil,
        onViewState: ((_ pageID: PageID, _ state: PageViewState) -> Void)? = nil,
        viewStateFor: ((_ pageID: PageID) -> PageViewState?)? = nil,
        onOpenHtmlFile: ((_ path: String) -> Bool)? = nil
    ) {
        self.pageID = pageID
        self.refresh = refresh
        self.isActive = isActive
        self.shown = shown
        self.onHost = onHost
        _host = StateObject(wrappedValue: PageHost(
            store: store, pageID: pageID, onOpenPage: onOpenPage, onOpenTag: onOpenTag, onOpenToday: onOpenToday,
            opener: opener, onTitleDraft: onTitleDraft, onSwitchEnded: onSwitchEnded, onViewState: onViewState,
            viewStateFor: viewStateFor, onOpenHtmlFile: onOpenHtmlFile
        ))
    }

    var body: some View {
        VStack(spacing: 0) {
            if let message = host.errorMessage {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(8)
                    .accessibilityIdentifier("page.error")
            }
            let status = host.features.compactMap({ $0 as? PageStatusBar }).first
            PageEditor(session: host.session)
                .overlay {
                    // until the editor has drawn the page it shows (a new web view, or a parked one showing another
                    // page again), the page area shows the page's background with a placeholder, not an empty or stale
                    // frame; it fades out once the page is drawn
                    if host.covered { PageSkeleton().transition(.opacity) }
                }
                .animation(.easeOut(duration: 0.12), value: host.covered)
            if let status {
                PageStatusView(status: status)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("page.view")
        .onAppear {
            onHost?(host)
            host.start()
            if isActive { host.becameActive() }
        }
        .onChange(of: isActive) { if isActive { host.becameActive() } }
        #if os(macOS)
        // the web view of a page that is not on show stays in the window, invisible, and is not a stop of the Tab key
        .onChange(of: isActive && shown, initial: true) {
            (host.session.controller.webView as? EditorWKWebView)?.takesKeyboardFocus = isActive && shown
        }
        #endif
        .task(id: shown ? pageID : nil) {
            if shown { await host.show(pageID) } else { host.park() }
        }
        .onChange(of: refresh) { Task { await host.storeChanged() } }
    }
}

/// What the page area shows until the editor has drawn the page: the page's background and the outline of a title and
/// a few lines, where the editor puts them, so a new or parked web view never shows an empty or stale frame.
struct PageSkeleton: View {
    @Environment(\.shellPalette) private var palette

    var body: some View {
        ZStack(alignment: .top) {
            if let palette {
                palette.window
            } else {
                #if os(macOS)
                Color(nsColor: .textBackgroundColor)
                #else
                Color(uiColor: .systemBackground)
                #endif
            }
            VStack(alignment: .leading, spacing: 14) {
                RoundedRectangle(cornerRadius: 6).fill(SkeletonStyle.fill).frame(width: 280, height: 30).padding(.bottom, 12)
                ForEach(0..<4, id: \.self) { index in
                    RoundedRectangle(cornerRadius: 4).fill(SkeletonStyle.fill).frame(height: 12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .scaleEffect(x: SkeletonStyle.share(index), anchor: .leading)
                }
            }
            .frame(maxWidth: 680)
            .padding(.horizontal, 48)
            .padding(.top, 150)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// The web view of one session; observing the session rebuilds the representable when `restart()` replaces
/// the controller.
private struct PageEditor: View {
    @ObservedObject var session: EditorSession

    var body: some View {
        EditorWebView(controller: session.controller)
            .id(session.generation)
    }
}

extension EditorSession: EditorLink {}

/// Opens pages in the store and feeds the editor session through the `EditCoordinator`.
@MainActor
final class PageHost: ObservableObject {
    let session: EditorSession
    #if os(macOS)
    static weak var probeAppState: AppState?
    var firstFrameAck: ((Bool) -> Void)?
    /// Bridge messages the handler refused (not the main frame, wrong origin, malformed), for the automation probe.
    private(set) var bridgeRejections: [BridgeRejection] = []
    /// Texts of the `log` messages the bridge accepted from the main frame, for the automation probe: markup that ran
    /// in the editor (the `RawHTML.md` preview) would announce itself with one.
    private(set) var editorLogs: [String] = []
    #endif
    /// Why the current page could not be shown, or `nil`.
    @Published private(set) var errorMessage: String?

    let store: any VaultStore
    private(set) var pageID: PageID
    let embeds: EmbedStore
    /// Receives every state of a page's title field while it is edited (`titleDraft`), with the page id and the text.
    let onTitleDraft: ((PageID, String) -> Void)?
    /// A page switch ended: shown, or cancelled with the page that stays (see `PageView.init`).
    let onSwitchEnded: ((PageID, Bool) -> Void)?
    /// A page was left: where the reader was on it (see `PageView.init`).
    let onViewState: ((PageID, PageViewState) -> Void)?
    /// Where a Back or Forward returns the reader to when a page opens (see `PageView.init`).
    private let viewStateFor: ((PageID) -> PageViewState?)?
    /// The page the editor last reported drawn (`pageRendered`), with the reader where the page opens. A slide that
    /// covers a page switch ends when this is the page it leads to.
    @Published private(set) var renderedPageID: PageID?
    /// Whether the page view covers its web view with `PageSkeleton`: from its creation, and from `park()`, until the
    /// editor reports the page drawn. A page switch inside a tab keeps the page that is drawn until the next one is.
    @Published private(set) var covered = true
    /// The tab went to a route without a page view; the page was left as for a page switch (`Navigation.leavePage`),
    /// so the next `show` opens its page even when it is the page this host last showed.
    private var parked = false
    /// The place taken for a page that was shown before the editor had loaded, for the initial load.
    private var pendingView: PageViewState?
    /// The page features, built once the host exists; each registers its bridge messages.
    private(set) var features: [any BridgeFeature] = []
    private var started = false
    /// Whether the editor has loaded and asked for the first page, so that a page change must be delivered
    /// by `show` and not by the initial load.
    private var editorLoaded = false
    /// Numbers the page switches; a switch that a later one has overtaken stops.
    private var showSerial = 0
    /// How many `show` calls are leaving the open page now. A request for the page that is still open while one runs is a
    /// switch back: the leave closes the page's edit flow whichever page is asked for, so the later request opens the page again.
    private var leaving = 0
    /// The last open of a page in the core; the next open and the next leave wait for it.
    private var opening: Task<Void, Never>?
    /// Numbers the page views for `PageSwitchTrace`, so a timeline tells a new web view from a reused one.
    private static var made = 0
    let viewNumber: Int

    /// Waits for the open of a page that is under way, if any.
    func openingSettled() async {
        await opening?.value
    }

    init(
        store: any VaultStore,
        pageID: PageID,
        onOpenPage: @escaping (PageID, String?, String?) -> Void,
        onOpenTag: @escaping (String) -> Void,
        onOpenToday: @escaping (String) -> Void,
        opener: ExternalOpener? = nil,
        onTitleDraft: ((PageID, String) -> Void)? = nil,
        onSwitchEnded: ((PageID, Bool) -> Void)? = nil,
        onViewState: ((PageID, PageViewState) -> Void)? = nil,
        viewStateFor: ((PageID) -> PageViewState?)? = nil,
        onOpenHtmlFile: ((String) -> Bool)? = nil
    ) {
        self.store = store
        self.pageID = pageID
        self.onTitleDraft = onTitleDraft
        self.onSwitchEnded = onSwitchEnded
        self.onViewState = onViewState
        self.viewStateFor = viewStateFor
        Self.made += 1
        viewNumber = Self.made
        PageSwitchTrace.mark("viewInit", page: pageID, view: viewNumber)
        let embeds = EmbedStore()
        let embed: @Sendable (String) -> Data? = { embeds.html(for: $0) }
        #if os(macOS)
        let effectiveOpener = opener ?? (AutomationProbe.shared.recordingOpens ? AutomationProbe.shared.opener : nil)
        #else
        let effectiveOpener = opener
        #endif
        // `-basa.editor.ephemeral YES` (the screenflow recordings): the editor keeps nothing between runs and reads
        // nothing the user's own app stored, such as the view last chosen in a database whose id the demo vault reuses
        let ephemeral = UserDefaults.standard.bool(forKey: "basa.editor.ephemeral")
        session = effectiveOpener.map {
            EditorSession(opener: $0, vaultRoot: store.vaultRoot, ephemeral: ephemeral, embed: embed)
        } ?? EditorSession(vaultRoot: store.vaultRoot, ephemeral: ephemeral, embed: embed)
        self.embeds = embeds
        session.onOpenPage = onOpenPage
        session.onOpenTag = onOpenTag
        session.onOpenToday = onOpenToday
        session.onOpenHtmlFile = onOpenHtmlFile
        var types: [any BridgeFeature.Type] = [EditCoordinator.self, EditorFiles.self,
            EditorPreferences.self, CommandRouter.self, PageStatusBar.self, SidebarReorder.self,
            TitleDraftFeature.self, BacklinksFeature.self, TemplateStripFeature.self]
        #if os(macOS)
        types += [EditorDialogs.self, YouTubeOverlay.self, AutomationProbe.self, MacDialogs.self, MacFilePanels.self]
        #else
        types += [FormatBarFeature.self]
        #endif
        features = [embeds] + types.map { $0.init(host: self) }
        features.forEach { $0.register(with: session.router) }
        session.router.register("pageRendered") { [weak self] body in
            self?.rendered(body["pageId"] as? String)
            return nil
        }
        #if os(macOS)
        session.onWire.append { [weak self] controller in
            controller.bridge.onRejected = { rejection in self?.bridgeRejections.append(rejection) }
        }
        session.onBridgeMessage = { [weak self] body in
            if body["type"] as? String == "log" { self?.editorLogs.append(body["text"] as? String ?? "") }
        }
        #endif
        session.initialLoad = { [weak self] in
            guard let self else { return [] }
            self.editorLoaded = true
            let restore = self.pendingView ?? self.viewStateFor?(self.pageID)
            self.pendingView = nil
            await self.open(self.pageID, includeMirror: true, restore: restore)
            return self.features.flatMap(\.messagesOnLoad)
        }
    }

    /// The editor's web view as the flow of a page sees it.
    var editorLink: any EditorLink { session }

    var coordinator: EditCoordinator? { features.compactMap { $0 as? EditCoordinator }.first }

    var commandRouter: CommandRouter? { features.compactMap { $0 as? CommandRouter }.first }

    /// Loads the editor, once.
    func start() {
        guard !started else { return }
        started = true
        #if os(macOS)
        let args = ProcessInfo.processInfo.arguments
        if let index = args.firstIndex(of: "-m4-first-frame"), args.indices.contains(index + 1),
           let vaultIndex = args.firstIndex(of: "-vault"), args.indices.contains(vaultIndex + 1),
           let pageIndex = args.firstIndex(of: "-m4-first-frame-page"), args.indices.contains(pageIndex + 1) {
            let probe = FirstFrameProbe(host: self, vault: URL(fileURLWithPath: args[vaultIndex + 1]),
                                        page: args[pageIndex + 1], result: URL(fileURLWithPath: args[index + 1]))
            Task { await probe.run() }
        }
        #endif
        session.start()
    }

    /// The page view became the selected tab's: the automation probe drives this host from now on.
    func becameActive() {
        #if os(macOS)
        AutomationProbe.shared.host = self
        #endif
    }

    /// The editor drew `id` where the reader sees it. The cover lifts when that is the page this view shows now, not the
    /// page it was made for: after `park()`, or a switch before the editor had loaded, the two differ, and a handler
    /// written in `init` that read `pageID` compared against `init`'s parameter, so the cover stayed up for good.
    private func rendered(_ id: PageID?) {
        renderedPageID = id
        if id == pageID, !parked { covered = false }
        PageSwitchTrace.mark("pageRendered", page: id, view: viewNumber)
    }

    /// Shows another page. Before the editor has loaded this only records the page, which the initial load reads.
    /// The open page is left first (flush, wait until it is clean); when that is cancelled the page stays and the
    /// navigation goes back to it, and when it is done the navigation is told the switch happened. A page asked for again
    /// while its own leave is under way (the route went to another page and back) is left and opened again by the later
    /// request, which the earlier one yields to: the successful leave has closed the page's edit flow.
    func show(_ id: PageID) async {
        showSerial += 1
        let serial = showSerial
        guard id != pageID || leaving > 0 || parked else { return }
        #if os(macOS)
        (features.first { $0 is YouTubeOverlay } as? YouTubeOverlay)?.removeAll()
        #endif
        // taken now: a Back or Forward that led here is answered once, whatever happens to the switch
        let restore = viewStateFor?(id)
        guard editorLoaded else {
            pageID = id
            parked = false
            pendingView = restore
            onSwitchEnded?(id, true)
            return
        }
        leaving += 1
        PageSwitchTrace.mark("showStart", page: id, view: viewNumber)
        await opening?.value
        let result = await coordinator?.leave(.pageSwitch) ?? .proceed
        leaving -= 1
        PageSwitchTrace.mark("leaveEnd", page: id, view: viewNumber)
        guard serial == showSerial else { return }
        guard result.allowsLeaving else {
            onSwitchEnded?(pageID, false)
            return
        }
        // the page this view was parked on, shown again: the editor still holds it and takes the new load as a reload of
        // that page, which it does not report drawn (`pageRendered` follows only another page), so the view uncovers it
        // once the load is delivered
        let reopening = parked && id == pageID
        pageID = id
        parked = false
        onSwitchEnded?(id, true)
        await open(id, includeMirror: false, restore: restore)
        if reopening, serial == showSerial, !parked {
            renderedPageID = id
            covered = false
            PageSwitchTrace.mark("reloadShown", page: id, view: viewNumber)
        }
    }

    /// The tab shows a route without a page view; this view stays, hidden, for the tab's next page. The navigation left the
    /// page before it changed the route; a page that is gone from the vault (`Navigation.forget`) was not left, since there
    /// is no file to save it to, and its edit flow is closed here as the page view's teardown closed it before.
    func park() {
        guard !parked else { return }
        parked = true
        covered = true
        renderedPageID = nil
        showSerial += 1
        coordinator?.closeWithoutLeaving()
        // the hidden web view must not keep the keyboard: keys typed on Home go to Home, and the automation probe sends its keys to
        // the window as it did when this view was torn down
        #if os(macOS)
        let web = session.controller.webView
        if let window = web.window, let responder = window.firstResponder as? NSView, responder.isDescendant(of: web) {
            window.makeFirstResponder(nil)
        }
        if (AutomationProbe.shared.host as AnyObject?) === self { AutomationProbe.shared.host = nil }
        #else
        session.controller.webView.endEditing(true)
        #endif
        PageSwitchTrace.mark("park", page: pageID, view: viewNumber)
    }

    /// The store reported a change batch: the mirror goes out again and the core decides whether the open page
    /// has to change. The page is never reloaded because of its own write.
    func storeChanged() async {
        guard editorLoaded else { return }
        await opening?.value
        await coordinator?.storeChanged()
    }

    private func open(_ id: PageID, includeMirror: Bool, restore: PageViewState? = nil) async {
        let previous = opening
        let task = Task { @MainActor [self] in
            await previous?.value
            do {
                try await coordinator?.open(id, includeMirror: includeMirror, restore: restore)
                errorMessage = nil
            } catch {
                errorMessage = String(localized: "Could not open the page: \(error)")
            }
        }
        opening = task
        await task.value
    }

    /// The native confirmation of CP-11: a page that cannot be saved is left a second time only on request.
    func confirmDiscardUnsaved() async -> Bool {
        #if os(macOS)
        guard let window = session.controller.webView.window, let dialog = EditorDialog([
            "kind": "confirm", "title": String(localized: "Discard unsaved edits?"),
            "body": String(localized: "The page could not be saved. Leaving it now loses the edits made since the last save."),
            "confirmLabel": String(localized: "Discard"), "danger": true,
        ]) else { return false }
        return await MacDialogs.present(dialog, in: window) as? Bool == true
        #else
        return false
        #endif
    }
}

#if os(macOS)
extension PageHost: AutomationProbeHost, FirstFrameProbeHost {
    var probeSession: EditorSession { session }
    func probeState() -> [String: Any] {
        var record = coordinator?.probeRecord ?? [:]
        record["conflictCopies"] = features.compactMap { $0 as? PageStatusBar }.first?.conflictCopies ?? []
        record["bridgeRejections"] = bridgeRejections.map {
            ["reason": $0.reason, "isMainFrame": $0.isMainFrame, "origin": $0.origin, "body": $0.body] as [String: Any]
        }
        let playing = features.compactMap { $0 as? YouTubeOverlay }.first?.playingEmbedIds ?? []
        record["editorLogs"] = editorLogs
        record["youtubePlaying"] = !playing.isEmpty
        record["youtubePlayingIds"] = playing
        return record
    }
    func probeHoldWrites() async { await WriteGate.shared.hold() }
    func probeReleaseWrites() async { await WriteGate.shared.release() }
    func probeResendAck(requestId: String) async throws {
        guard let coordinator else { throw AutomationProbeError.message("no coordinator") }
        try await coordinator.resendAck(requestId: requestId)
    }
    func probeNative(command: String) async throws {
        guard let flow = coordinator?.flow else { throw AutomationProbeError.message("no open page") }
        switch command {
        case "retry": await flow.retry()
        case "keepMine": _ = await flow.keepMine()
        case "useFile": _ = await flow.useFile()
        case "discardEdits": _ = await flow.leave(.pageSwitch)
        default: throw AutomationProbeError.message("unknown native command")
        }
    }
    func firstFrameSelectPage(path: String) async throws {
        guard let page = try await store.pageTree().first(where: { $0.path == path }) else {
            throw AutomationProbeError.message("page not found: \(path)")
        }
        if let app = Self.probeAppState { app.models?.sidebar.select(page.id) }
        await show(page.id)
    }
    func firstFrameSession() async throws -> EditorSession { session }
}
#endif
