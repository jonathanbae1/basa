import SwiftUI

extension FfiAssistantOperation {
    var label: String {
        switch self {
        case .text: String(localized: "Edit text")
        case .create: String(localized: "Create page")
        case .rename: String(localized: "Rename page")
        case .move: String(localized: "Move page")
        case .properties: String(localized: "Change properties")
        case .personalTask: String(localized: "Update task")
        case .trash: String(localized: "Move to Trash")
        }
    }

    var symbol: String {
        switch self {
        case .text: "doc.text"
        case .create: "doc.badge.plus"
        case .rename: "pencil"
        case .move: "folder"
        case .properties: "list.bullet.rectangle"
        case .personalTask: "checklist"
        case .trash: "trash"
        }
    }
}

extension FfiReviewAction {
    var status: String {
        if needsAttention { return String(localized: "Needs attention") }
        switch state {
        case .proposed: return String(localized: "Proposed")
        case .applied:
            return operation == .trash ? String(localized: "Moved to Trash")
                : createsPage ? String(localized: "Created") : String(localized: "Applied")
        case .undone: return operation == .trash ? String(localized: "Restored") : String(localized: "Undone")
        }
    }
}

/// One lightweight projection per workspace. Diffs are only fetched when opening a card.
@MainActor @Observable
final class AssistantEdits {
    private(set) var rows: [FfiReviewItem] = []
    private(set) var loaded = false
    private(set) var failure: String?
    private(set) var updating = false
    private(set) var cleared: FfiReviewMarkResult?
    @ObservationIgnored private var loads = 0

    var items: [FfiReviewItem] { rows.filter { $0.action != nil } }
    var unread: Int { rows.count(where: \.needsReview) }

    func load(in workspace: Workspace) async {
        loads += 1
        let load = loads
        do {
            let latest = try await workspace.perform { try $0.reviewFeed(sinceMs: 0) }
            guard load == loads else { return }
            rows = latest
            loaded = true
            failure = nil
            if let cleared, !latest.contains(where: { $0.id == cleared.id && $0.mark == .cleared }) { self.cleared = nil }
        } catch { if load == loads { failure = assistantMessage(error) } }
    }

    func mark(_ ids: [FfiReviewId], _ state: FfiInboxState, in workspace: Workspace) async throws {
        guard !updating else { throw CancellationError() }
        updating = true
        defer { updating = false }
        let results = try await workspace.perform { try $0.reviewMark(ids: ids, state: state) }
        if state == .cleared, let result = results.first, result.error == nil { cleared = result }
        await load(in: workspace)
        if results.contains(where: { $0.error == nil }) {
            Feedback.selection()
            await workspace.sync.synchronize()
        }
        let errors = results.compactMap(\.error)
        if !errors.isEmpty { throw VaultError.WriteRefused(message: errors.joined(separator: "\n")) }
    }
}

struct AssistantEditNotice: View {
    let pageID: String
    @Environment(Workspace.self) private var workspace
    @State private var reviewing = false

    var body: some View {
        let edits = workspace.assistantSession.edits
        let pending = edits.items.count { $0.pageId == pageID && ($0.needsReview || $0.action?.state == .proposed) }
        VStack {
            if pending > 0 || edits.failure != nil {
                Button { reviewing = true } label: {
                    Label(edits.failure != nil ? "Couldn’t load assistant changes"
                        : pending == 1 ? "Review assistant change" : "Review \(pending) assistant changes",
                          systemImage: "doc.text.magnifyingglass")
                }.buttonStyle(.glass).padding(.horizontal)
            }
        }
        .sheet(isPresented: $reviewing) {
            NavigationStack {
                AssistantEditList(edits: edits, pageID: pageID)
                    .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close") { reviewing = false } } }
            }
        }
    }
}

struct AssistantEditList: View {
    let edits: AssistantEdits
    var pageID: String? = nil
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let items = edits.items.filter { pageID == nil || $0.pageId == pageID }
        CanvasList {
            if let failure = edits.failure {
                Text(failure).foregroundStyle(.red)
                Button("Reload changes") { Task { await edits.load(in: workspace) } }
            } else if items.isEmpty {
                ContentUnavailableView("No assistant changes", systemImage: "doc.text.magnifyingglass")
            } else {
                ForEach([true, false], id: \.self) { pending in
                    Section(pending ? "Needs review" : "History") {
                        ForEach(items.filter { ($0.needsReview || $0.action?.state == .proposed || $0.action?.needsAttention == true) == pending }, id: \.id) {
                            AssistantEditLink(item: $0)
                        }
                    }
                }
            }
        }
        .navigationTitle("Assistant changes").navigationBarTitleDisplayMode(.inline)
        .refreshable { await edits.load(in: workspace) }
    }
}

struct AssistantEditLink: View {
    let item: FfiReviewItem

    var body: some View {
        if let action = item.action {
            NavigationLink { AssistantEditDetail(id: item.id) } label: {
                VStack(alignment: .leading, spacing: 8) {
                    Label(item.pageTitle, systemImage: action.operation.symbol).font(.headline)
                    Text(action.summary).font(.callout)
                    if let destination = action.destination { Text(destination).font(.callout) }
                    Text("\(action.status) · \(action.operation.label) · \(libraryDate(item.tMs))")
                        .font(.caption).foregroundStyle(.secondary)
                }.padding(.vertical, 8).multilineTextAlignment(.leading)
            }
        }
    }
}

struct AssistantEditDetail: View {
    let id: FfiReviewId
    var inInbox = false
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var detail: FfiAssistantEdit?
    @State private var busy = false
    @State private var loaded = false
    @State private var confirmUndo = false
    @State private var failure: String?
    @State private var loadError: String?
    private var edits: AssistantEdits { workspace.assistantSession.edits }
    private var item: FfiReviewItem? { edits.rows.first { $0.id == id } }

    var body: some View {
        Group {
            if let loadError {
                ContentUnavailableView { Label("Change unavailable", systemImage: "doc.text") } description: {
                    Text(loadError)
                } actions: { Button("Reload") { Task { await load() } } }
            } else if let edit = detail {
                let description = [edit.summary, item?.path, edit.destination, "\(edit.model) · \(libraryDate(edit.tMs))"].compactMap { $0 }
                RevisionDiff(pageID: edit.pageId ?? "", from: edit.oldRevision, to: edit.newRevision,
                             heading: edit.title, detail: description.joined(separator: "\n"),
                             suppliedDiff: edit.diff, effects: edit.sideEffects, warnings: edit.warnings, loaded: $loaded)
                    .id(edit.diff)
                    .safeAreaBar(edge: .bottom) {
                        VStack(spacing: 8) {
                            if let problem = edit.problem { Text(problem).font(.callout).foregroundStyle(.secondary) }
                            if busy { ActivityMark(.writing) }
                            else {
                                ViewThatFits {
                                    HStack { actions(edit) }
                                    VStack { actions(edit) }
                                }.disabled(!loaded || edits.updating)
                            }
                        }.padding()
                    }
                    .confirmationDialog(edit.operation == .trash ? "Restore from Trash?" : "Undo this change?", isPresented: $confirmUndo, titleVisibility: .visible) {
                        Button(edit.operation == .trash ? "Restore" : "Undo change") { apply(.undo, edit) }
                    } message: {
                        Text(edit.operation == .trash ? "Restore the original pages to their previous location." : edit.createsPage ? "The new page will move to Trash only if it hasn’t changed." : "Later edits stay. If they overlap this change, nothing will be undone.")
                    }
            } else { ProgressView("Loading change…") }
        }
        .navigationTitle(item?.action?.status ?? String(localized: "Review change")).navigationBarTitleDisplayMode(.inline)
        .task(id: [workspace.generation, workspace.sync.inboxGeneration]) { if !busy { await load() } }
        .interactiveDismissDisabled(busy)
        .toolbar {
            if inInbox { ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() }.disabled(busy) } }
            ToolbarItem(placement: .primaryAction) {
                Menu("More", systemImage: "ellipsis") {
                    if !inInbox { Button("View in Inbox") { navigate(.inbox) } }
                    if detail?.operation == .trash { Button("Open Trash") { navigate(.trash) } }
                    if let item {
                        Button(item.needsReview ? "Keep" : "Mark unread") { mark(item.needsReview ? .read : .unread) }
                        if item.mark != .cleared { Button("Clear from Inbox") { mark(.cleared) } }
                    }
                }.disabled(busy || edits.updating)
            }
        }
        .alert("Couldn’t update change", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
            Button("OK") { failure = nil }
        } message: { Text(failure ?? "") }
    }

    @ViewBuilder private func actions(_ edit: FfiAssistantEdit) -> some View {
        let unavailable = edit.problem != nil || item?.action?.needsAttention != false
        switch edit.state {
        case .proposed:
            Button("Dismiss") { apply(.discard, edit) }.buttonStyle(.glass).disabled(item?.action?.needsAttention == true)
            if edit.operation == .trash {
                Button("Move to Trash", role: .destructive) { apply(.accept, edit) }.buttonStyle(.glassProminent).disabled(unavailable)
            } else {
                Button(edit.operation.label) { apply(.accept, edit) }.buttonStyle(.glassProminent).disabled(unavailable)
            }
        case .applied:
            Button(edit.operation == .trash ? "Restore" : "Undo") { confirmUndo = true }.buttonStyle(.glass).disabled(unavailable)
            if item?.needsReview == true { Button("Keep") { mark(.read) }.buttonStyle(.glassProminent) }
            if unavailable && edit.operation == .trash { Button("Open Trash") { navigate(.trash) } }
        case .undone:
            if item?.needsReview == true { Button("Keep") { mark(.read) } }
        }
    }

    private func navigate(_ route: Route) {
        dismiss()
        workspace.assistant = nil
        workspace.go(route)
    }

    private func load() async {
        loadError = nil
        loaded = false
        detail = nil
        do {
            let result = try await workspace.perform { try $0.reviewDetail(id: id) }
            guard !Task.isCancelled else { return }
            guard case let .assistantAction(edit) = result else {
                throw VaultError.WriteRefused(message: String(localized: "This assistant change is unavailable."))
            }
            detail = edit
        } catch { if !Task.isCancelled { loadError = assistantMessage(error) } }
    }

    private func mark(_ state: FfiInboxState) {
        busy = true
        Task {
            defer { busy = false }
            do { try await edits.mark([id], state, in: workspace); dismiss() }
            catch { failure = assistantMessage(error) }
        }
    }

    private enum Action { case accept, undo, discard }

    private func apply(_ action: Action, _ edit: FfiAssistantEdit) {
        guard !busy else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                if action != .discard { try await workspace.flushEditor?() }
                let removesPage = (action == .accept && edit.operation == .trash) || (action == .undo && edit.createsPage)
                let gone = removesPage ? workspace.trashTargets([edit.pageId].compactMap { $0 }) : []
                let result: FfiAssistantEdit? = try await workspace.perform { vault in
                    switch action {
                    case .accept: return try vault.assistantAccept(editId: edit.id)
                    case .undo: return try vault.assistantUndo(editId: edit.id)
                    case .discard: try vault.assistantDismiss(editId: edit.id); return nil
                    }
                }
                await edits.load(in: workspace)
                if let result {
                    detail = result
                    workspace.refresh()
                    if let problem = result.problem { failure = problem }
                    else {
                        if !gone.isEmpty { workspace.didTrash(gone) }
                        if result.operation == .personalTask { await workspace.reloadShared() }
                        Feedback.success()
                    }
                    workspace.scheduleSync()
                } else { dismiss() }
            } catch {
                failure = assistantMessage(error)
                await edits.load(in: workspace)
                await load()
            }
        }
    }
}
