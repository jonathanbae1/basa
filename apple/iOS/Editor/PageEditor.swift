import SwiftUI
import WebKit

struct PageEditor: View {
    @Environment(Workspace.self) private var workspace
    let pageID: String

    var body: some View {
        EditorSurface(workspace: workspace, pageID: pageID)
    }
}

private struct EditorSurface: View {
    let workspace: Workspace
    let pageID: String
    @StateObject private var host: EditorHost
    @State private var confirmDiscard = false
    @State private var discardingDraft = false
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(workspace: Workspace, pageID: String) {
        self.workspace = workspace
        self.pageID = pageID
        _host = StateObject(wrappedValue: EditorHost(workspace: workspace))
    }

    var body: some View {
        EditorWebView(host: host)
            .overlay {
                if let failure = host.failure {
                    ContentUnavailableView {
                        Label("Couldn’t open page", systemImage: "doc.badge.ellipsis")
                    } description: {
                        Text(failure)
                    } actions: {
                        Button("Try Again") { host.retry() }
                    }
                    .background(.background)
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
                    .background(.background)
                } else if host.loading {
                    ProgressView("Opening page…").frame(maxWidth: .infinity, maxHeight: .infinity).background(.background)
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
    func makeUIView(context: Context) -> WKWebView { host.makeWebView() }
    func updateUIView(_ uiView: WKWebView, context: Context) {}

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
}
