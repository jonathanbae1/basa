import SwiftUI

extension FfiAssistantEdit {
    var needsReview: Bool { state == .proposed || (state == .applied && !seen) }

    var status: String {
        switch state {
        case .proposed: "Proposed"
        case .applied: createsPage ? "Created" : "Edited"
        case .undone: "Undone"
        }
    }
}

@MainActor @Observable
final class AssistantEdits {
    var items: [FfiAssistantEdit] = []
    var failure: String?
    @ObservationIgnored private var loads = 0

    func load(in workspace: Workspace, pageID: String? = nil) async {
        loads += 1
        let load = loads
        do {
            let latest = try await workspace.perform { try $0.assistantEdits(pageId: pageID) }
            guard !Task.isCancelled, load == loads else { return }
            items = latest
            failure = nil
        } catch { if !Task.isCancelled, load == loads { failure = assistantMessage(error) } }
    }

    func update(_ edit: FfiAssistantEdit) {
        if let index = items.firstIndex(where: { $0.id == edit.id }) { items[index] = edit }
        else { items.insert(edit, at: 0) }
    }
}

struct AssistantEditNotice: View {
    let pageID: String
    @Environment(Workspace.self) private var workspace
    @State private var edits = AssistantEdits()
    @State private var reviewing = false

    private struct Refresh: Equatable {
        let pageID: String
        let generation: UInt64
        let assistantOpen: Bool
    }

    var body: some View {
        let refresh = Refresh(pageID: pageID, generation: workspace.generation, assistantOpen: workspace.assistant != nil)
        let pending = edits.items.count { $0.pageId == pageID && $0.needsReview }
        VStack {
            if pending > 0 || edits.failure != nil {
                Button {
                    reviewing = true
                } label: {
                    Label(edits.failure != nil ? "Couldn’t load assistant changes" : pending == 1 ? "Review assistant change" : "Review \(pending) assistant changes",
                          systemImage: "doc.text.magnifyingglass")
                }.buttonStyle(.glass).padding(.horizontal)
            }
        }
        .task(id: refresh) {
            guard !refresh.assistantOpen else { return }
            await edits.load(in: workspace, pageID: pageID)
        }
        .sheet(isPresented: $reviewing) {
            NavigationStack {
                AssistantEditList(edits: edits, pageID: pageID)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) { Button("Close") { reviewing = false } }
                    }
            }
        }
    }
}

struct AssistantEditList: View {
    let edits: AssistantEdits
    var pageID: String? = nil
    @Environment(Workspace.self) private var workspace

    var body: some View {
        CanvasList {
            if let failure = edits.failure {
                Text(failure).foregroundStyle(.red)
                Button("Reload changes") { Task { await edits.load(in: workspace, pageID: pageID) } }
            } else if edits.items.isEmpty {
                ContentUnavailableView("No assistant changes", systemImage: "doc.text.magnifyingglass")
            } else {
                Section("Needs review") {
                    ForEach(edits.items.filter(\.needsReview), id: \.id) { edit in AssistantEditLink(edit: edit, edits: edits, pageID: pageID) }
                }
                Section("Reviewed") {
                    ForEach(edits.items.filter { !$0.needsReview }, id: \.id) { edit in AssistantEditLink(edit: edit, edits: edits, pageID: pageID) }
                }
            }
        }
        .navigationTitle("Assistant changes").navigationBarTitleDisplayMode(.inline)
        .refreshable { await edits.load(in: workspace, pageID: pageID) }
    }
}

struct AssistantEditLink: View {
    let edit: FfiAssistantEdit
    let edits: AssistantEdits
    var pageID: String? = nil

    var body: some View {
        NavigationLink {
            AssistantEditDetail(opened: edit, edits: edits, pageID: pageID)
        } label: {
            VStack(alignment: .leading, spacing: 5) {
                Label(edit.title, systemImage: edit.createsPage ? "doc.badge.plus" : "doc.text").font(.headline)
                Text(edit.summary).font(.callout)
                Text("\(edit.status) · \(edit.origin == .upkeep ? "Upkeep" : "Chat") · \(libraryDate(edit.tMs))")
                    .font(.caption).foregroundStyle(.secondary)
            }.padding(.vertical, 4)
        }
    }
}

private struct AssistantEditDetail: View {
    let opened: FfiAssistantEdit
    let edits: AssistantEdits
    let pageID: String?
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var busy = false
    @State private var loaded = false
    @State private var confirmUndo = false
    @State private var failure: String?
    private var edit: FfiAssistantEdit { edits.items.first { $0.id == opened.id } ?? opened }

    var body: some View {
        RevisionDiff(pageID: edit.pageId ?? "", from: edit.oldRevision, to: edit.newRevision,
                     heading: edit.title, detail: ([edit.summary, edit.destination, "\(edit.model) · \(libraryDate(edit.tMs))"].compactMap { $0 }
                        + edit.sideEffects + edit.warnings).joined(separator: "\n"),
                     suppliedDiff: edit.diff, loaded: $loaded)
            .id(edit.diff)
            .navigationTitle(edit.status).navigationBarTitleDisplayMode(.inline)
            .safeAreaBar(edge: .bottom) {
                VStack {
                    if let problem = edit.problem { Text(problem).font(.callout).foregroundStyle(.secondary) }
                    if busy { ActivityMark(.writing) }
                    else {
                        ViewThatFits {
                            HStack { actions }
                            VStack { actions }
                        }.disabled(!loaded)
                    }
                }.padding()
            }
            .interactiveDismissDisabled(busy)
            .confirmationDialog("Undo this change?", isPresented: $confirmUndo, titleVisibility: .visible) {
                Button("Undo change", role: .destructive) { apply(.undo) }
            } message: {
                Text(edit.createsPage ? "The new page will move to Trash only if it hasn’t changed." : "Later edits stay. If they overlap this change, nothing will be undone.")
            }
            .alert("Couldn’t update change", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
    }

    @ViewBuilder private var actions: some View {
        switch edit.state {
        case .proposed:
            Button("Dismiss", role: .destructive) { apply(.discard) }.buttonStyle(.glass)
            Button("Accept") { apply(.accept) }.buttonStyle(.glassProminent).disabled(edit.problem != nil)
        case .applied:
            Button("Undo", role: .destructive) { confirmUndo = true }.buttonStyle(.glass).disabled(edit.problem != nil)
            if !edit.seen { Button("Mark reviewed") { apply(.seen) }.buttonStyle(.glassProminent) }
            else { Button("Hide change") { apply(.discard) }.buttonStyle(.glass) }
        case .undone:
            Button("Hide change") { apply(.discard) }.buttonStyle(.glass)
        }
    }

    private enum Action { case accept, undo, discard, seen }

    private func apply(_ action: Action) {
        busy = true
        Task {
            defer { busy = false }
            do {
                let writesPage = action == .accept || action == .undo
                if writesPage { try await workspace.flushEditor?() }
                let result: FfiAssistantEdit? = try await workspace.perform { [edit] vault in
                    switch action {
                    case .accept: return try vault.assistantAccept(editId: edit.id)
                    case .undo: return try vault.assistantUndo(editId: edit.id)
                    case .discard:
                        try vault.assistantDismiss(editId: edit.id)
                        return nil
                    case .seen:
                        try vault.assistantMarkSeen(editIds: [edit.id])
                        var reviewed = edit
                        reviewed.seen = true
                        return reviewed
                    }
                }
                if let result { edits.update(result) }
                else { edits.items.removeAll { $0.id == edit.id } }
                if writesPage { workspace.refresh(); Feedback.success() }
                dismiss()
            } catch {
                failure = assistantMessage(error)
                // The page may have changed since the list was read.
                await edits.load(in: workspace, pageID: pageID)
            }
        }
    }
}
