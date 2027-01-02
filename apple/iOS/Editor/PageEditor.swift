import SwiftUI
import WebKit

struct PageEditor: View {
    @Environment(Workspace.self) private var workspace
    let visit: Visit
    let pageID: String
    let title: String
    let editors: EditorPool
    let interactive: Bool

    var body: some View {
        // Each editor is a web view of its own. Only the open page and the one a swipe back uncovers have one.
        if workspace.path.dropLast(2).contains(visit) {
            Color.basaCanvas
        } else {
            EditorHolder(workspace: workspace, visit: visit, pageID: pageID, title: title, editors: editors,
                         interactive: interactive)
        }
    }
}

private struct EditorHolder: View {
    let workspace: Workspace
    let visit: Visit
    let pageID: String
    let title: String
    let interactive: Bool
    @StateObject private var seat: EditorSeat

    init(workspace: Workspace, visit: Visit, pageID: String, title: String, editors: EditorPool, interactive: Bool) {
        self.workspace = workspace
        self.visit = visit
        self.pageID = pageID
        self.title = title
        self.interactive = interactive
        // A page that could not be saved comes back with the editor that still holds its edits.
        _seat = StateObject(wrappedValue: workspace.editor.flatMap { $0.visit == visit.id ? $0 : nil }
            ?? editors.claim(for: visit, in: workspace))
    }

    var body: some View {
        EditorSurface(workspace: workspace, pageID: pageID, title: title, seat: seat, host: seat.host,
                      active: workspace.current == visit, interactive: interactive)
    }
}

/// Keeps one editor loaded ahead of the next page, whose content can then arrive while its screen still slides in.
/// It waits as a whole seat: its web view reports to the same host before and after it is claimed.
@MainActor
final class EditorPool {
    private var standby: EditorSeat?
    private var warming: Task<Void, Never>?

    /// Loads the waiting editor, unless there is a working one. After a delay, to stay clear of a launch or a push.
    func warm(for workspace: Workspace) {
        if let standby, standby.host.failure == nil { return }
        drain()
        warming = Task { [weak self, weak workspace] in
            do { try await Task.sleep(for: .seconds(1)) } catch { return }
            guard !Task.isCancelled, let self, let workspace else { return }
            let seat = EditorSeat(host: EditorHost(workspace: workspace))
            seat.load()
            standby = seat
        }
    }

    fileprivate func claim(for visit: Visit, in workspace: Workspace) -> EditorSeat {
        let ready = standby.flatMap { $0.host.failure == nil ? $0 : nil }
        if ready != nil { standby = nil }
        drain()
        warm(for: workspace)
        let seat = ready ?? EditorSeat(host: EditorHost(workspace: workspace))
        seat.visit = visit.id
        return seat
    }

    func drain() {
        warming?.cancel()
        warming = nil
        standby?.closeIfUnused()
        standby = nil
    }
}

/// Keeps an editor and its web view together until neither the screen nor an unsaved page needs them.
@MainActor
final class EditorSeat: ObservableObject {
    /// None while it waits in `EditorPool`.
    fileprivate(set) var visit: Visit.ID?
    let host: EditorHost
    private var view: EditorWKWebView?
    private var screens = 0
    private var following: UInt64?
    private var workspace: Workspace { host.workspace }

    init(host: EditorHost) { self.host = host }

    /// Its page is the open one: the workspace saves, prints and reads the selection through this editor.
    func take(_ pageID: String) {
        guard workspace.editor !== self else { return }
        workspace.editor = self
        stopFollowing()
        let returning = host.pageID != nil
        host.mount(pageID)
        if returning { host.changed() }
    }

    /// Its page is saved and no longer the open one. It may stay on screen below the next page.
    func release() {
        workspace.editor = nil
        host.unmount()
        if screens > 0 {
            // Embedded pages keep up with edits made in the page above.
            following = workspace.vault.subscribe(subscriber: VaultEvents { [weak host] event in host?.notify(event) })
        }
        closeIfUnused()
    }

    fileprivate func makeView() -> EditorWKWebView {
        screens += 1
        return load()
    }

    @discardableResult
    fileprivate func load() -> EditorWKWebView {
        let view = self.view ?? host.makeWebView()
        self.view = view
        return view
    }

    fileprivate func dismantled() {
        screens -= 1
        closeIfUnused()
    }

    private func stopFollowing() {
        if let following { workspace.vault.unsubscribe(token: following) }
        following = nil
    }

    fileprivate func closeIfUnused() {
        guard screens == 0, workspace.editor !== self, let view else { return }
        stopFollowing()
        view.configuration.userContentController.removeScriptMessageHandler(forName: Hosting.bridgeName, contentWorld: .page)
        view.navigationDelegate = nil
        view.uiDelegate = nil
        view.stopLoading()
        self.view = nil
    }
}

/// The lengths of the page's top and bottom edge that the system bars cover, safe areas included.
private struct EditorInsets: Equatable {
    var top: CGFloat
    var bottom: CGFloat
}

private struct EditorSurface: View {
    let workspace: Workspace
    let pageID: String
    let title: String
    let seat: EditorSeat
    @ObservedObject var host: EditorHost
    let active: Bool
    let interactive: Bool
    @State private var insets: EditorInsets
    @State private var confirmDiscard = false
    @State private var discardingDraft = false
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(workspace: Workspace, pageID: String, title: String, seat: EditorSeat, host: EditorHost, active: Bool,
         interactive: Bool) {
        self.workspace = workspace
        self.pageID = pageID
        self.title = title
        self.seat = seat
        self.host = host
        self.active = active
        self.interactive = interactive
        // The bars rarely differ between two pages: start from the last page's.
        _insets = State(initialValue: EditorInsets(top: workspace.chrome.topInset, bottom: workspace.chrome.bottomInset))
    }

    var body: some View {
        // A sheet over the page has scroll views of its own: while one is up, the status bar belongs to it.
        EditorWebView(seat: seat, statusTapActive: interactive && host.presentation == nil)
            // The page runs behind the bars and pads itself (`setChrome`). The keyboard still shortens it.
            .ignoresSafeArea(.container, edges: .vertical)
            .background { clearance }
            .toolbar { ToolbarItem(placement: .principal) { ShellPageTitle(title: title, scroll: host.scroll) } }
            .overlay {
                ZStack {
                    if let failure = host.failure {
                        ContentUnavailableView {
                            Label("Couldn’t open page", systemImage: "doc.badge.ellipsis")
                        } description: {
                            Text(failure)
                        } actions: {
                            Button("Try Again") { host.retry() }
                        }
                        .background(Color.basaCanvas)
                    } else if let date = host.recoveryDate {
                        ContentUnavailableView {
                            Label("Unsaved edits", systemImage: "doc.badge.clock")
                        } description: {
                            Text("This iPhone kept a draft on \(date.formatted()). Restore it to merge it with the saved page.")
                        } actions: {
                            Button("Restore Draft") { host.recover(restore: true) }.buttonStyle(.borderedProminent)
                            Button("Discard Draft", role: .destructive) {
                                discardingDraft = true
                                confirmDiscard = true
                            }
                            Button("Decide Later") { host.recoveryDate = nil }
                        }
                        .background(Color.basaCanvas)
                    } else if host.loading {
                        DelayedActivityMark(.writing, label: "Opening page…")
                            .frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.basaCanvas)
                            .transition(.asymmetric(insertion: .identity, removal: .opacity))
                    }
                }
                .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: host.loading)
            }
            // An overlay: an inset would shorten the full-bleed page even while there is nothing to review.
            .overlay(alignment: .bottom) {
                if host.conflict == nil, host.saveFailure == nil, !host.loading, host.toast == nil {
                    AssistantEditNotice(pageID: pageID).padding(.bottom, 8)
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if host.conflict != nil || host.saveFailure != nil {
                    ViewThatFits(in: .vertical) {
                        saveNotice.fixedSize(horizontal: false, vertical: true)
                        ScrollView { saveNotice }.frame(maxHeight: 160)
                    }
                    .background(.regularMaterial)
                }
            }
            .overlay(alignment: .bottom) {
                if host.conflict == nil, host.saveFailure == nil, let toast = host.toast {
                    HStack(spacing: 12) {
                        Text(toast.message).fixedSize(horizontal: false, vertical: true)
                        if let action = toast.action {
                            Button(action) { host.finishToast(true) }
                                .frame(minWidth: 44, minHeight: 44)
                                .layoutPriority(1)
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 6)
                    .frame(minHeight: 48)
                    .background(.regularMaterial, in: .rect(cornerRadius: 16))
                    .padding(.horizontal, 12)
                    .padding(.bottom, 8)
                    .allowsHitTesting(toast.action != nil)
                    .transition(.opacity)
                }
            }
            .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: host.toast != nil)
            .confirmationDialog(discardingDraft ? "Discard this draft?" : "Discard unsaved edits?", isPresented: $confirmDiscard, titleVisibility: .visible) {
                Button(discardingDraft ? "Discard Draft" : "Discard Edits", role: .destructive) {
                    guard pageID == host.pageID, !host.loading else { return }
                    if discardingDraft { host.recover(restore: false) }
                    else if host.recoveryDate == nil { host.discardEdits() }
                }
            }
            .sheet(item: $host.presentation, onDismiss: host.dismissPresentation) { presentation in
                switch presentation.content {
                case let .document(url): DocumentPreview(url: url)
                case let .export(url): EditorShare(url: url)
                case let .dialog(dialog): EditorDialogView(dialog: dialog, finish: host.finishDialog)
                }
            }
            .onChange(of: insets, initial: true) { _, value in host.setChrome(top: value.top, bottom: value.bottom) }
            // The page under the open one loads too, for the swipe back that uncovers it.
            .onAppear { host.open(pageID) }
            .onChange(of: active, initial: true) { if active { seat.take(pageID) } }
            .onChange(of: workspace.generation) { host.changed() }
            .onChange(of: typeSize) { host.updateAppearance() }
            .onChange(of: reduceMotion) { host.updateAppearance() }
    }

    /// Measures how far the page runs past the area that the bars, a notice and the keyboard leave free.
    private var clearance: some View {
        GeometryReader { free in
            let top = free.safeAreaInsets.top
            let height = free.size.height
            Color.clear
                .onGeometryChange(for: EditorInsets.self) { page in
                    EditorInsets(top: top, bottom: max(0, page.size.height - height - top))
                } action: { value in
                    insets = value
                    if active { workspace.chrome.setInsets(top: value.top, bottom: value.bottom) }
                }
                .ignoresSafeArea(.container, edges: .vertical)
        }
    }

    private var saveNotice: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let conflict = host.conflict {
                Text("This page changed elsewhere.").font(.headline)
                if conflict.saved {
                    Text("Your edits are saved in \(conflict.file).")
                    noticeActions {
                        Button("Keep Both") { host.resolve(keepMine: false) }
                        Button("Use My Edits") { host.resolve(keepMine: true) }
                    }
                } else {
                    Text("Your edits haven’t been saved to a conflict copy yet.")
                    Button("Retry Save") { host.retrySave() }
                }
            } else if let text = host.saveFailure {
                Label(text, systemImage: "exclamationmark.triangle")
                noticeActions {
                    Button("Retry") { host.retrySave() }
                    Button("Discard", role: .destructive) {
                        discardingDraft = false
                        confirmDiscard = true
                    }
                }
            }
        }
        .buttonStyle(.bordered)
        .controlSize(.large)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding()
    }

    private func noticeActions<Actions: View>(@ViewBuilder actions: () -> Actions) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { actions() }.fixedSize(horizontal: true, vertical: false)
            VStack(alignment: .leading) { actions() }
        }
    }
}

private struct EditorWebView: UIViewRepresentable {
    let seat: EditorSeat
    let statusTapActive: Bool
    func makeCoordinator() -> EditorSeat { seat }
    func makeUIView(context: Context) -> EditorWKWebView { seat.makeView() }

    func updateUIView(_ view: EditorWKWebView, context: Context) {
        view.statusTap.scrollsToTop = statusTapActive
    }

    static func dismantleUIView(_ view: EditorWKWebView, coordinator: EditorSeat) { coordinator.dismantled() }
}

final class EditorWKWebView: WKWebView {
    var keyboardBar: UIView?
    override var inputAccessoryView: UIView? { keyboardBar ?? super.inputAccessoryView }

    /// The page scrolls inside its own element, so this view's scroll view has nothing to scroll and never answers a tap
    /// on the status bar. `statusTap` does, and hands the tap to the page.
    let statusTap = StatusTapScroller(frame: .zero)

    func installStatusTap(_ onTap: @escaping @MainActor () -> Void) {
        scrollView.scrollsToTop = false
        statusTap.onTap = onTap
        statusTap.frame = bounds
        insertSubview(statusTap, at: 0)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        statusTap.frame = bounds
    }
}

/// Receive status-bar taps for the DOM scroller without taking touches from WebKit.
@MainActor
final class StatusTapScroller: UIScrollView, UIScrollViewDelegate {
    var onTap: (@MainActor () -> Void)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        delegate = self
        backgroundColor = .clear
        showsVerticalScrollIndicator = false
        showsHorizontalScrollIndicator = false
        contentInsetAdjustmentBehavior = .never
        isAccessibilityElement = false
        accessibilityElementsHidden = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    /// Never the target of a touch: those belong to the page beneath.
    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool { false }

    /// UIKit has nothing to scroll back to in a scroll view at its top, so this one rests below it.
    override func layoutSubviews() {
        super.layoutSubviews()
        let height = max(bounds.height, 1)
        let size = CGSize(width: bounds.width, height: height * 3)
        if contentSize != size { contentSize = size }
        if contentOffset.y < height { contentOffset = CGPoint(x: 0, y: height) }
    }

    func scrollViewShouldScrollToTop(_ scrollView: UIScrollView) -> Bool {
        onTap?()
        return false
    }
}
