import SwiftUI

struct ShellTrash: View {
    @Environment(Workspace.self) private var workspace
    @State private var pages: [FfiTrashedPage]?
    @State private var deletion: Deletion?
    @State private var busy = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private enum Deletion {
        case page(FfiTrashedPage), all
        var question: String {
            switch self {
            case .page(let item): String(localized: "Permanently delete “\(item.title)” and its subpages?")
            case .all: String(localized: "Permanently delete everything in Trash?")
            }
        }
        var command: [String: Any] {
            switch self {
            case .page(let item): ["type": "page.deleteForever", "id": item.id]
            case .all: ["type": "trash.empty"]
            }
        }
    }

    var body: some View {
        Group {
            if let pages {
                if pages.isEmpty {
                    ArtworkUnavailableView("Trash is empty", systemImage: "trash",
                                           description: Text("You can restore deleted pages here."))
                } else {
                    CanvasList(rows: .clear) {
                        ForEach(pages, id: \.id) { page in
                            HStack(alignment: .top, spacing: 12) {
                                PageMark(icon: page.icon).padding(.top, 8)
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(page.title).font(.body.weight(.medium)).lineLimit(2)
                                    Text("Deleted \(Date(timeIntervalSince1970: page.trashedAt / 1000), format: .dateTime.month().day().year())")
                                        .font(.caption).foregroundStyle(.secondary)
                                    Text("Restores to \(page.restoreTo ?? String(localized: "the top level"))")
                                        .font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                                    Button { restore(page) } label: {
                                        Label("Restore", systemImage: "arrow.uturn.backward")
                                            .font(.subheadline.weight(.medium))
                                            .frame(minHeight: 44).contentShape(Rectangle())
                                    }
                                    .buttonStyle(.borderless)
                                    .accessibilityLabel("Restore \(page.title)")
                                    .accessibilityIdentifier("trash.restore.\(page.id)")
                                }.padding(.top, 6)
                                Spacer(minLength: 0)
                                Button(role: .destructive) {
                                    Feedback.selection()
                                    deletion = .page(page)
                                } label: { ShellSymbol("trash") }
                                    .buttonStyle(.borderless)
                                    .accessibilityLabel("Delete \(page.title) permanently")
                                    .accessibilityIdentifier("trash.delete.\(page.id)")
                            }
                            .listRowInsets(EdgeInsets(top: 6, leading: 20, bottom: 6, trailing: 12))
                            .alignmentGuide(.listRowSeparatorLeading) { _ in 58 }
                            .swipeActions(edge: .leading) {
                                Button("Restore", systemImage: "arrow.uturn.backward") { restore(page) }
                                    .tint(Color.basaAccent)
                            }
                            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                                Button("Delete permanently", systemImage: "trash") {
                                    Feedback.selection()
                                    deletion = .page(page)
                                }
                                .tint(.red)
                            }
                        }
                        Button("Empty Trash", role: .destructive) {
                            Feedback.selection()
                            deletion = .all
                        }
                        .font(.body.weight(.medium))
                        .frame(maxWidth: .infinity, minHeight: 48, alignment: .center)
                        .listRowInsets(EdgeInsets(top: 6, leading: 20, bottom: 6, trailing: 20))
                        .accessibilityIdentifier("trash.empty")
                    }
                    .listStyle(.plain)
                    .scrollEdgeEffectStyle(.soft, for: .all)
                    .disabled(busy)
                }
            } else { DelayedActivityMark(.waiting, label: "Loading Trash…") }
        }
        .task(id: workspace.generation) {
            do {
                let result = try await workspace.perform { $0.trash() }
                if !Task.isCancelled { pages = result }
            } catch { workspace.report(error) }
        }
        .confirmationDialog(deletion?.question ?? String(localized: "Delete permanently?"), isPresented: Binding(get: { deletion != nil }, set: { if !$0 { deletion = nil } }), titleVisibility: .visible, presenting: deletion) { target in
            Button("Delete permanently", role: .destructive) { apply(target.command, destructive: true) }
                .accessibilityIdentifier("trash.deleteConfirm")
        } message: { _ in Text("This cannot be undone.") }
    }

    private func restore(_ page: FfiTrashedPage) {
        apply(["type": "page.restore", "id": page.id], destructive: false)
    }

    private func apply(_ command: [String: Any], destructive: Bool) {
        guard !busy else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                try await workspace.flushEditor?()
                let remaining = try await workspace.perform { vault in
                    try vault.apply([command])
                    return vault.trash()
                }
                withAnimation(reduceMotion ? nil : .snappy(duration: 0.22)) { pages = remaining }
                if destructive { Feedback.warning() } else { Feedback.success() }
                workspace.refresh()
            } catch { workspace.report(error) }
        }
    }
}
