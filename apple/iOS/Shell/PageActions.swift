import SwiftUI

struct PageActions: View {
    @Environment(Workspace.self) private var workspace
    let pageID: String
    @State private var rename = false
    @State private var title = ""
    @State private var confirmTrash = false
    @State private var sheet: Presentation?
    @State private var busy = false

    private enum Presentation: Identifiable {
        case move, properties, share(String)
        var id: String {
            switch self {
            case .move: "move"
            case .properties: "properties"
            case .share: "share"
            }
        }
    }

    private var page: FfiPageNode? { workspace.pages.first { $0.id == pageID } }

    var body: some View {
        HStack(spacing: 0) {
            Button(action: share) { ShellSymbol("square.and.arrow.up") }
                .accessibilityLabel("Share page text").accessibilityIdentifier("page.share")
            Menu {
                let favorite = workspace.favorites.contains(pageID)
                Button(favorite ? "Remove from Favorites" : "Add to Favorites", systemImage: favorite ? "star.slash" : "star") {
                    workspace.toggleFavorite(pageID)
                }.accessibilityIdentifier("page.favorite")
                Divider()
                Button("Rename", systemImage: "pencil") {
                    title = page?.title ?? ""
                    rename = true
                }.accessibilityIdentifier("page.rename")
                Button("New subpage", systemImage: "doc.badge.plus") { workspace.newPage(parentID: pageID) }
                    .accessibilityIdentifier("page.newChild")
                Button("Duplicate", systemImage: "doc.on.doc") {
                    let copy = newPageID()
                    change("page.duplicate", fields: ["newId": copy], feedback: .success) { workspace.open(copy) }
                }.accessibilityIdentifier("page.duplicate")
                Button("Move to…", systemImage: "folder") { sheet = .move }.accessibilityIdentifier("page.move")
                Divider()
                Button("Properties", systemImage: "list.bullet.rectangle") {
                    run { sheet = .properties }
                }.accessibilityIdentifier("page.properties")
                Button("History", systemImage: "clock.arrow.circlepath") { workspace.go(.history(pageID)) }
                    .accessibilityIdentifier("page.history")
                Divider()
                Button("Move to Trash", systemImage: "trash", role: .destructive) { confirmTrash = true }
                    .accessibilityIdentifier("page.trash")
            } label: {
                if busy { ProgressView().frame(width: 44, height: 44) }
                else { ShellSymbol("ellipsis") }
            }.accessibilityLabel("Page actions").accessibilityIdentifier("shell.pageMenu")
        }
        .glassEffect(.regular.interactive(), in: .capsule)
        .disabled(busy)
        .alert("Rename page", isPresented: $rename) {
            TextField("Title", text: $title).submitLabel(.done).accessibilityIdentifier("rename.title")
            Button("Cancel", role: .cancel) {}
            Button("Save") {
                change("page.rename", fields: ["title": title.trimmingCharacters(in: .whitespacesAndNewlines)], feedback: .success)
            }.keyboardShortcut(.defaultAction)
                .disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityIdentifier("rename.save")
        }
        .confirmationDialog("Move “\(page?.title ?? "this page")” and its subpages to Trash?", isPresented: $confirmTrash, titleVisibility: .visible) {
            Button("Move to Trash", role: .destructive) {
                change("page.trash", feedback: .warning) { workspace.back() }
            }.accessibilityIdentifier("trash.confirm")
        } message: { Text("You can restore them from Trash.") }
        .sheet(item: $sheet) { presentation in
            switch presentation {
            case .move:
                MovePage(pageID: pageID) { parentID in
                    sheet = nil
                    change("page.move", fields: ["parentId": parentID as Any], feedback: .success)
                }
            case .properties: PageProperties(pageID: pageID)
            case .share(let text): ActivitySheet(text: text)
            }
        }
    }

    private enum ActionFeedback { case success, warning }

    private func share() {
        Feedback.selection()
        run {
            let body = try await workspace.perform { try $0.pageMarkdown(pageId: pageID) }
            guard workspace.route == .page(pageID) else { return }
            let heading = page?.title ?? "Untitled"
            sheet = .share(body.isEmpty ? heading : "\(heading)\n\n\(body)")
        }
    }

    private func change(_ type: String, fields: [String: Any] = [:], feedback: ActionFeedback, after: @escaping () -> Void = {}) {
        run {
            try await workspace.perform { vault in
                var command = fields
                command["type"] = type
                command["id"] = pageID
                command["now"] = Date.now.timeIntervalSince1970 * 1000
                try vault.apply([command])
            }
            switch feedback {
            case .success: Feedback.success()
            case .warning: Feedback.warning()
            }
            workspace.refresh()
            if workspace.route == .page(pageID) { after() }
        }
    }

    private func run(_ action: @escaping () async throws -> Void) {
        guard !busy else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                try await workspace.flushEditor?()
                guard workspace.route == .page(pageID) else { return }
                try await action()
            } catch { workspace.report(error) }
        }
    }
}

private struct ActivitySheet: UIViewControllerRepresentable {
    let text: String
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [text], applicationActivities: nil)
    }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

private struct MovePage: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    let pageID: String
    let move: (String?) -> Void

    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var destinations: [FfiPageNode] {
        var excludedDepth: UInt32?
        let filter = term
        return workspace.pages.filter { node in
            if node.id == pageID { excludedDepth = node.depth; return false }
            if let depth = excludedDepth, node.depth > depth { return false }
            excludedDepth = nil
            return filter.isEmpty || node.title.localizedStandardContains(filter)
        }
    }

    var body: some View {
        NavigationStack {
            let parent = workspace.pages.first { $0.id == pageID }?.parentId
            let choices = destinations
            let searching = !term.isEmpty
            List {
                if !searching {
                    Button { move(nil) } label: {
                        HStack {
                            Label("Top level", systemImage: "house")
                            Spacer()
                            if parent == nil { Image(systemName: "checkmark") }
                        }.frame(minHeight: 44)
                    }.disabled(parent == nil).accessibilityIdentifier("move.root")
                }
                ForEach(choices, id: \.id) { node in
                    Button { move(node.id) } label: {
                        HStack {
                            PageMark(icon: node.icon, kind: node.kind, isFolder: node.isFolder)
                            VStack(alignment: .leading) {
                                Text(node.title).foregroundStyle(.primary)
                                if searching, node.parentId != nil {
                                    Text(node.path).font(.caption).foregroundStyle(.secondary).lineLimit(2).truncationMode(.head)
                                }
                            }
                            Spacer()
                            if parent == node.id { Image(systemName: "checkmark") }
                        }.frame(minHeight: 44).padding(.leading, searching ? 0 : CGFloat(min(node.depth, 4)) * 12)
                    }.disabled(parent == node.id).accessibilityIdentifier("move.page.\(node.id)")
                }
            }
            .overlay {
                if choices.isEmpty && searching { Text("No matching pages").foregroundStyle(.secondary) }
            }
            .scrollDismissesKeyboard(.interactively)
            .scrollEdgeEffectStyle(.soft, for: .all)
            .navigationTitle("Move to").navigationBarTitleDisplayMode(.inline)
            .searchable(text: $query, prompt: "Find a parent page")
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
    }
}
