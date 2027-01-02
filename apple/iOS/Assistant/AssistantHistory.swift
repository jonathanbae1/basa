import SwiftUI

struct AssistantHistory: View {
    let session: AssistantSession
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var history: FfiAssistantHistory?
    @State private var query = ""
    @State private var hits: [FfiAssistantHistoryHit] = []
    @State private var forget: String?
    @State private var failure: String?
    @State private var busy = false

    var body: some View {
        List {
            if let failure { Text(failure).foregroundStyle(.red) }
            if let history {
                ForEach(history.problems.enumerated(), id: \.offset) { _, problem in Text(problem).foregroundStyle(.red) }
                let drafts = history.drafts.filter { query.isEmpty || $0.text.localizedCaseInsensitiveContains(query) }
                if !drafts.isEmpty {
                    Section("Unsent drafts") {
                        ForEach(drafts, id: \.conversationId) { draft in
                            row(draft.conversationId, title: draft.text.isEmpty ? String(localized: "Attached pages") : draft.text,
                                detail: draft.otherProvider ? String(localized: "Another model or account · view only")
                                    : String(localized: "Draft · \(libraryDate(draft.updatedMs))"))
                        }
                    }
                }
                if query.isEmpty {
                    Section("Conversations on this iPhone") {
                        ForEach(history.conversations, id: \.id) { summary in
                            row(summary.id, title: summary.title, detail: "\(summary.model) · \(libraryDate(summary.updatedMs))"
                                + (summary.sameProvider ? "" : " · " + String(localized: "View only"))
                                + (summary.interrupted ? " · " + String(localized: "Interrupted") : ""))
                        }
                    }
                } else {
                    Section("Matching messages") {
                        ForEach(hits, id: \.requestId) { hit in row(hit.conversationId, title: hit.title, detail: hit.excerpt, target: hit.requestId) }
                    }
                }
                if drafts.isEmpty && (query.isEmpty ? history.conversations.isEmpty : hits.isEmpty) {
                    ContentUnavailableView("No conversations", systemImage: "bubble.left.and.bubble.right")
                }
            } else if failure == nil { ProgressView("Loading conversations…") }
        }
        .disabled(busy)
        .navigationTitle("History").searchable(text: $query, prompt: "Search chats on this iPhone")
        .task { await load() }
        .task(id: query) { await search() }
        .confirmationDialog("Forget this conversation?", isPresented: Binding(get: { forget != nil }, set: { if !$0 { forget = nil } }), presenting: forget) { id in
            Button("Forget conversation", role: .destructive) {
                busy = true
                Task {
                    defer { busy = false }
                    do { try await session.forget(id, in: workspace); await load(); await search() }
                    catch { failure = assistantMessage(error) }
                }
            }
        } message: { _ in Text("Deletes the local messages and draft. Filed pages, saved facts and change history stay separate.") }
    }

    @Binding var target: String?

    private func row(_ id: String, title: String, detail: String, target: String? = nil) -> some View {
        Button {
            busy = true
            Task {
                defer { busy = false }
                do {
                    try await session.select(id, in: workspace)
                    self.target = target
                    dismiss()
                } catch { failure = assistantMessage(error) }
            }
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: title).lineLimit(3)
                Text(verbatim: detail).font(.caption).foregroundStyle(.secondary).lineLimit(4)
            }.frame(minHeight: 44).multilineTextAlignment(.leading)
        }
        .contextMenu { Button("Forget", role: .destructive) { forget = id } }
        .swipeActions(allowsFullSwipe: false) { Button("Forget", role: .destructive) { forget = id } }
    }

    private func load() async {
        do { try await session.flush(in: workspace); history = try await session.history(in: workspace) }
        catch { failure = assistantMessage(error) }
    }

    private func search() async {
        hits = []
        let term = query
        guard !term.isEmpty else { return }
        do {
            try await Task.sleep(for: .milliseconds(180))
            let matches = try await workspace.perform { try $0.assistantSearchHistory(query: term) }
            if !Task.isCancelled { hits = matches }
        } catch { if !Task.isCancelled { failure = assistantMessage(error) } }
    }
}

struct AssistantFiling: View {
    let session: AssistantSession
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var preview: FfiAssistantFiling?
    @State private var failure: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                if let failure { Text(failure).foregroundStyle(.red) }
                if let preview {
                    Text(preview.title).font(.title2.bold())
                    if let problem = preview.problem { Text(problem).foregroundStyle(.secondary) }
                    Text("This text will become a workspace page and may sync to other devices.").font(.callout)
                    Divider()
                    Text(verbatim: preview.text).textSelection(.enabled)
                } else if failure == nil { ProgressView("Preparing preview…") }
            }.padding().frame(maxWidth: .infinity, alignment: .leading)
        }
        .navigationTitle("Review page").navigationBarTitleDisplayMode(.inline)
        .safeAreaBar(edge: .bottom) {
            if let preview, preview.problem == nil {
                Button(preview.pageId == nil ? "Save as page" : "Add to saved page") {
                    Task {
                        do { try await session.save(preview, in: workspace); Feedback.success(); dismiss() }
                        catch { failure = assistantMessage(error) }
                    }
                }.buttonStyle(.glassProminent).disabled(session.saving).padding()
            }
        }
        .task {
            let id = session.current.id
            do { preview = try await workspace.perform { try $0.assistantFilingPreview(conversationId: id) } }
            catch { failure = assistantMessage(error) }
        }
    }
}
