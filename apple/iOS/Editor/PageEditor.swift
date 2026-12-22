import SwiftUI
import WebKit

struct PageEditor: View {
    @Environment(Workspace.self) private var workspace
    let pageID: String

    var body: some View {
        // What the shell covers at the top and bottom of the full-bleed page, read here so that a change of either
        // reaches the web view (Workspace.chrome).
        EditorSurface(workspace: workspace, pageID: pageID,
                      insets: EditorInsets(top: workspace.chrome.topInset, bottom: workspace.chrome.bottomInset))
    }
}

/// The lengths of the page's top and bottom edge that the shell's glass covers, safe areas included.
struct EditorInsets: Equatable {
    var top: CGFloat
    var bottom: CGFloat
}

private struct EditorSurface: View {
    let workspace: Workspace
    let pageID: String
    let insets: EditorInsets
    @StateObject private var host: EditorHost
    @State private var confirmDiscard = false
    @State private var discardingDraft = false
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(workspace: Workspace, pageID: String, insets: EditorInsets) {
        self.workspace = workspace
        self.pageID = pageID
        self.insets = insets
        _host = StateObject(wrappedValue: EditorHost(workspace: workspace))
    }

    var body: some View {
        // A sheet over the page has scroll views of its own: while one is up, the status bar belongs to it.
        EditorWebView(host: host, statusTapActive: host.presentation == nil)
            .overlay {
                if let failure = host.failure {
                    ContentUnavailableView {
                        Label("Couldn’t open page", systemImage: "doc.badge.ellipsis")
                    } description: {
                        Text(failure)
                    } actions: {
                        Button("Try Again") { host.retry() }
                    }
                    .background(Color(.canvas))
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
                    .background(Color(.canvas))
                } else if host.loading {
                    ProgressView("Opening page…").frame(maxWidth: .infinity, maxHeight: .infinity).background(Color(.canvas))
                }
            }
            // An overlay: an inset would shorten the full-bleed page even while there is nothing to review.
            .overlay(alignment: .bottom) {
                if host.conflict == nil, host.saveFailure == nil, !host.loading, host.toast == nil {
                    AssistantEditNotice(pageID: pageID).padding(.bottom, insets.bottom + 8)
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
            .onAppear { host.mount(pageID) }
            .onDisappear { host.unmount() }
            .onChange(of: pageID) { _, id in
                confirmDiscard = false
                host.open(id)
            }
            .onChange(of: workspace.generation) { host.changed() }
            .onChange(of: typeSize) { host.updateAppearance() }
            .onChange(of: reduceMotion) { host.updateAppearance() }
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
    let host: EditorHost
    @Environment(\.isEnabled) private var isEnabled
    let statusTapActive: Bool
    func makeUIView(context: Context) -> WKWebView { host.makeWebView() }

    func updateUIView(_ uiView: WKWebView, context: Context) {
        guard let view = uiView as? EditorWKWebView else { return }
        view.statusTap.scrollsToTop = isEnabled && statusTapActive
    }

    static func dismantleUIView(_ view: WKWebView, coordinator: ()) {
        view.configuration.userContentController.removeScriptMessageHandler(forName: Hosting.bridgeName, contentWorld: .page)
        view.navigationDelegate = nil
        view.uiDelegate = nil
        view.stopLoading()
    }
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
