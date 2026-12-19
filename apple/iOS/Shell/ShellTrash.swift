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
            case .page(let item): "Permanently delete “\(item.title)” and its subpages?"
            case .all: "Permanently delete everything in Trash?"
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
                    ContentUnavailableView {
                        Text("Trash is empty").font(.headline)
                    } description: {
                        Text("You can restore deleted pages here.")
                    }
                } else {
                    List {
                        ForEach(pages, id: \.id) { page in
                            HStack(alignment: .top, spacing: 12) {
                                PageMark(icon: page.icon).padding(.top, 10)
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(page.title).font(.body.weight(.medium))
                                    Text("Deleted \(Date(timeIntervalSince1970: page.trashedAt / 1000), format: .dateTime.month().day().year())")
                                        .font(.subheadline).foregroundStyle(.secondary)
                                    Text("Restores to \(page.restoreTo ?? "the top level")").font(.subheadline).foregroundStyle(.secondary)
                                    Button { restore(page) } label: {
                                        Label("Restore", systemImage: "arrow.uturn.backward")
                                            .frame(minHeight: 44).contentShape(Rectangle())
                                    }.buttonStyle(.borderless)
                                        .accessibilityLabel("Restore \(page.title)").accessibilityIdentifier("trash.restore.\(page.id)")
                                }.padding(.top, 10)
                                Spacer(minLength: 0)
                                Button(role: .destructive) { deletion = .page(page) } label: { ShellSymbol("trash") }
                                    .buttonStyle(.borderless).accessibilityLabel("Delete \(page.title) permanently")
                                    .accessibilityIdentifier("trash.delete.\(page.id)")
                            }
                            .swipeActions(edge: .leading) {
                                Button("Restore", systemImage: "arrow.uturn.backward") { restore(page) }
                                    .tint(.accentColor)
                            }
                            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                                Button("Delete permanently", systemImage: "trash") { deletion = .page(page) }
                                    .tint(.red)
                            }
                        }
                        Button("Empty Trash", role: .destructive) { deletion = .all }
                            .frame(minHeight: 44).accessibilityIdentifier("trash.empty")
                    }.listStyle(.plain).disabled(busy)
                }
            } else { ProgressView("Loading Trash…") }
        }
        .task(id: workspace.generation) {
            do {
                let result = try await workspace.perform { $0.trash() }
                if !Task.isCancelled { pages = result }
            } catch { workspace.report(error) }
        }
        .confirmationDialog(deletion?.question ?? "Delete permanently?", isPresented: Binding(get: { deletion != nil }, set: { if !$0 { deletion = nil } }), titleVisibility: .visible, presenting: deletion) { target in
            Button("Delete permanently", role: .destructive) { apply(target.command) }
                .accessibilityIdentifier("trash.deleteConfirm")
        } message: { _ in Text("This cannot be undone.") }
    }

    private func restore(_ page: FfiTrashedPage) {
        apply(["type": "page.restore", "id": page.id])
    }

    private func apply(_ command: [String: Any]) {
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
                withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) { pages = remaining }
                Feedback.success()
                workspace.refresh()
            } catch { workspace.report(error) }
        }
    }
}
