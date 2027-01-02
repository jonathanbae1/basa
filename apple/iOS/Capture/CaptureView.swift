import SwiftUI

private extension VaultHandle {
    func saveCapture(_ receipt: CaptureReceipt) throws {
        _ = try capture(id: receipt.id, title: receipt.title, text: receipt.text,
                        task: receipt.task, now: receipt.created.timeIntervalSince1970 * 1_000,
                        parentId: receipt.parent)
    }
}

// Synchronous actor isolation spans read, coordinated write and acknowledgement.
// A second activation waits, then scans again for arrivals during the first pass.
private actor CaptureImporter {
    static let shared = CaptureImporter()

    func drain(into vault: VaultHandle) throws -> Bool {
        try CaptureQueue.shared().drain(vault.saveCapture)
    }
}

extension Workspace {
    func importCaptures() async throws {
        if OpenCaptureIntent.pending {
            OpenCaptureIntent.pending = false
            showCapture = true
        }
        if try await CaptureImporter.shared.drain(into: vault) { refresh() }
    }
}

struct CaptureView: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var parent: String?
    @State private var typed = false

    var body: some View {
        CaptureComposer(text: "", parent: parent, cancel: { dismiss() }, save: { receipt in
            // Name the place before the write: the tree may refresh while it runs.
            let place = receipt.parent.map { id in
                workspace.pages.first { $0.id == id }?.title ?? String(localized: "the page you chose")
            }
            do {
                try await workspace.perform { try $0.saveCapture(receipt) }
            } catch VaultError.PageNotFound {
                throw CaptureError.missingParent
            }
            Feedback.success()
            workspace.refresh()
            workspace.savedCapture = SavedCapture(id: receipt.id, destination: place ?? String(localized: "Top level"))
            dismiss()
        }) { empty in
            CaptureDestinationRow(parent: $parent, empty: empty) {
                Feedback.selection()
                dismiss()
                workspace.newPage(parentID: parent)
            }
            .onChange(of: empty, initial: true) { typed = !empty }
        }
        .holdsArrival(when: typed)
    }
}

/// Where the capture goes, and while nothing is typed yet, a blank page in that same place.
private struct CaptureDestinationRow: View {
    @Environment(Workspace.self) private var workspace
    @Binding var parent: String?
    let empty: Bool
    let newPage: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    link.fixedSize(horizontal: true, vertical: false)
                    Spacer(minLength: 0)
                    if empty { blank.fixedSize(horizontal: true, vertical: false) }
                }
                VStack(alignment: .leading, spacing: 0) {
                    link
                    if empty { blank }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            Divider()
        }
    }

    private var link: some View {
        let page = parent.flatMap { id in workspace.pages.first { $0.id == id } }
        let missing = parent != nil && page == nil
        let name = missing ? String(localized: "Page no longer exists") : page?.title ?? String(localized: "Top level")
        return NavigationLink {
            CaptureDestinationPicker(parent: $parent)
        } label: {
            HStack(spacing: 6) {
                Text("Save in").foregroundStyle(.secondary)
                if missing {
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
                } else if let page {
                    PageMark(icon: page.icon, kind: page.kind, isFolder: page.isFolder)
                } else {
                    Image(systemName: "house").foregroundStyle(.secondary).frame(width: 26)
                }
                Text(name).lineLimit(1)
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(.tertiary)
                    .flipsForRightToLeftLayoutDirection(true)
            }
            .frame(minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Save in")
        .accessibilityValue(name)
        .accessibilityIdentifier("capture.destination")
    }

    private var blank: some View {
        Button(action: newPage) {
            Label("New page", systemImage: "square.and.pencil")
                .frame(minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityIdentifier("capture.newPage")
    }
}

private struct CaptureDestinationPicker: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @Binding var parent: String?
    @State private var query = ""

    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        let filter = term
        let searching = !filter.isEmpty
        let pages = searching ? workspace.pages.filter { $0.title.localizedStandardContains(filter) } : workspace.pages
        CanvasList {
            if !searching {
                choice(nil, key: "capture.destination.root") {
                    Label("Top level", systemImage: "house")
                }
                let recent = workspace.pages.ordered(by: Array(workspace.recent.prefix(5)))
                if !recent.isEmpty {
                    Section("Recent") {
                        ForEach(recent, id: \.id) { node in
                            choice(node.id, key: "capture.destination.recent.\(node.id)") { title(node, path: true) }
                        }
                    }
                }
            }
            Section {
                ForEach(pages, id: \.id) { node in
                    choice(node.id, key: "capture.destination.page.\(node.id)") { title(node, path: searching) }
                        .padding(.leading, searching ? 0 : CGFloat(min(node.depth, 4)) * 12)
                }
            } header: {
                if !searching && !pages.isEmpty { Text("All pages") }
            }
        }
        .overlay {
            if pages.isEmpty && searching { Text("No matching pages").foregroundStyle(.secondary) }
        }
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle("Save in").navigationBarTitleDisplayMode(.inline)
        .searchable(text: $query, prompt: "Find a page")
    }

    private func title(_ node: FfiPageNode, path: Bool) -> some View {
        HStack {
            PageMark(icon: node.icon, kind: node.kind, isFolder: node.isFolder)
            VStack(alignment: .leading) {
                Text(node.title).foregroundStyle(.primary)
                if path, node.parentId != nil {
                    Text(node.path).font(.caption).foregroundStyle(.secondary).lineLimit(2).truncationMode(.head)
                }
            }
        }
    }

    private func choice<Content: View>(_ id: String?, key: String, @ViewBuilder label: () -> Content) -> some View {
        Button {
            if parent != id { Feedback.selection() }
            parent = id
            dismiss()
        } label: {
            HStack {
                label()
                Spacer()
                if parent == id { Image(systemName: "checkmark") }
            }.frame(minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityIdentifier(key)
        .accessibilityAddTraits(parent == id ? .isSelected : [])
    }
}
