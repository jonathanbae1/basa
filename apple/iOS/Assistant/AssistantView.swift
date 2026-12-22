import SwiftUI

struct AssistantView: View {
    let pageID: String?
    let selection: String?
    let prompt: String?
    @Environment(Workspace.self) private var workspace
    @State private var opened = false
    @State private var loading = true
    @State private var focusRequest: Bool
    @State private var confirmSend = false
    @State private var confirmReset = false
    @State private var settings = false
    @State private var changes = false
    @State private var upkeep = false
    @FocusState private var composing: Bool

    init(pageID: String?, selection: String? = nil, prompt: String? = nil) {
        self.pageID = pageID
        self.selection = selection
        self.prompt = prompt
        _focusRequest = State(initialValue: prompt == "")
    }

    private var session: AssistantSession { workspace.assistantSession }
    private var conversation: AssistantConversation { session.current }
    private var activity: AssistantActivity { session.chat }
    private var edits: AssistantEdits { session.edits }
    private var busy: Bool { loading || session.saving || activity.busy }
    private var page: FfiPageNode? { workspace.pages.first { $0.id == conversation.pageID } }

    var body: some View {
        ScrollViewReader { proxy in
            List {
                if loading { ProgressView("Loading assistant…") }
                else if let provider = session.provider {
                    context(provider)
                    if conversation.exchanges.isEmpty {
                        Text("Ask a question or describe a change. To keep an answer, ask the assistant to file it on a page.")
                            .foregroundStyle(.secondary).listRowSeparator(.hidden)
                    }
                    ForEach(conversation.exchanges) { exchange in
                        Section { response(exchange) } header: {
                            Text(verbatim: exchange.prompt).font(.headline).foregroundStyle(.primary).textCase(nil).textSelection(.enabled)
                        }.id(exchange.id)
                    }
                    if let savedPage = conversation.savedPage {
                        Button("Open saved conversation", systemImage: "doc.text") { open(savedPage) }
                    }
                } else {
                    Section {
                        Button("Choose a model", systemImage: "network") { settings = true }
                    } footer: {
                        Text("Connect to a model on your network or an OpenAI-compatible service. Desktop command-line providers don’t run on iPhone.")
                    }
                }
                if let failure = activity.failure {
                    Text(failure).foregroundStyle(.red).textSelection(.enabled).id("failure")
                }
                if session.saving { ProgressView("Saving conversation…") }
                if let failure = edits.failure { Text(failure).foregroundStyle(.red) }
                let pending = edits.items.count(where: \.needsReview)
                if pending > 0 {
                    Button("Needs review (\(pending))", systemImage: "doc.text.magnifyingglass") { changes = true }.disabled(busy)
                }
            }
            .listStyle(.plain)
            .scrollDismissesKeyboard(.interactively)
            .onChange(of: conversation.exchanges.last?.id) { _, id in if let id { proxy.scrollTo(id, anchor: .top) } }
            .onChange(of: activity.failure) { _, message in if message != nil { proxy.scrollTo("failure") } }
        }
        .navigationTitle("Assistant").navigationBarTitleDisplayMode(.inline)
        .task(id: activity.requestID) { await activity.observe(in: workspace) }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu("Assistant options", systemImage: "ellipsis") {
                    Button("New conversation", systemImage: "square.and.pencil") { confirmReset = true }
                        .disabled(!conversation.worthKeeping && !conversation.proposeOnly)
                    if !session.earlier.isEmpty {
                        Button("Previous conversation", systemImage: "clock.arrow.circlepath") { session.showPrevious() }
                    }
                    Button("Save conversation", systemImage: "square.and.arrow.down") { save() }
                        .disabled(!conversation.unsaved)
                    Button("File into Topics", systemImage: "folder.badge.plus") {
                        session.current.draft = "File this conversation: put what is worth keeping into pages under Topics."
                        session.current.allowEdits = true
                        composing = true
                    }.disabled(conversation.exchanges.isEmpty || !conversation.draft.isEmpty)
                    Divider()
                    Button("Assistant changes", systemImage: "doc.text.magnifyingglass") { changes = true }
                    Button("Upkeep", systemImage: "checklist") { upkeep = true }
                    Button("Assistant settings", systemImage: "gear") { settings = true }
                }.disabled(busy)
            }
        }
        .navigationDestination(isPresented: $settings) { AssistantSettings() }
        .navigationDestination(isPresented: $changes) { AssistantEditList(edits: edits) }
        .navigationDestination(isPresented: $upkeep) { AssistantUpkeep(pageID: pageID, session: session) }
        .confirmationDialog("Start a new conversation?", isPresented: $confirmReset, titleVisibility: .visible) {
            Button("Start new conversation", role: .destructive) { session.startNew() }
        } message: { Text("Unsaved messages and unsent text will be lost. Changes already made to pages will stay.") }
        .safeAreaBar(edge: .bottom) {
            if let provider = session.provider, !loading { composer(provider) }
        }
        .onAppear {
            guard !opened else { return }
            opened = true
            session.open(pageID: pageID, selection: selection, prompt: prompt)
        }
        .task {
            guard loading else { return }
            await session.load(in: workspace)
            loading = false
        }
        // Whether an edit can still be accepted or undone depends on what the page says now.
        .task(id: workspace.generation) { await edits.load(in: workspace) }
    }

    private func context(_ provider: FfiAssistantConfig) -> some View {
        @Bindable var session = session
        let proposeOnly = conversation.proposeOnly
        let allowEdits = conversation.allowEdits
        return Section {
            Button { settings = true } label: {
                Label(provider.model, systemImage: "network").font(.headline)
            }
            if let page {
                Toggle(isOn: $session.current.includePage) {
                    Label(page.title, systemImage: "doc.text").lineLimit(2)
                }
            }
            if let selection = conversation.selection, !selection.isEmpty, conversation.includePage {
                Toggle(proposeOnly ? "Include attached context" : "Include selected text", isOn: $session.current.includeSelection)
                DisclosureGroup {
                    Text(verbatim: selection).font(.callout).textSelection(.enabled)
                } label: {
                    Text(verbatim: selection).font(.callout).lineLimit(2).foregroundStyle(.secondary)
                }
            }
            Toggle(proposeOnly ? "Allow suggestions" : "Allow page edits", isOn: $session.current.allowEdits)
        } footer: {
            if proposeOnly {
                Text("This conversation started from a page. Review the message before sending it. Changes need your approval.")
            } else {
                Text(allowEdits ? "Edits are saved immediately. Review and undo them here or on the page." : "Read only. The assistant can still look up pages in this vault.")
            }
        }.disabled(busy)
    }

    @ViewBuilder private func response(_ exchange: AssistantConversation.Exchange) -> some View {
        Text(verbatim: exchange.answer).textSelection(.enabled)
        ForEach(exchange.notices.enumerated(), id: \.offset) { _, notice in
            Text(notice).font(.callout).foregroundStyle(.secondary)
        }
        if !exchange.pages.isEmpty {
            DisclosureGroup("Pages read (\(exchange.pages.count))") {
                ForEach(exchange.pages, id: \.id) { page in
                    Button(page.title, systemImage: "doc.text") { open(page.id) }
                }
            }
        }
        ForEach(exchange.editIDs, id: \.self) { id in
            if let edit = edits.items.first(where: { $0.id == id }) {
                AssistantEditLink(edit: edit, edits: edits).disabled(busy)
            }
        }
    }

    private func composer(_ provider: FfiAssistantConfig) -> some View {
        @Bindable var session = session
        let allowEdits = conversation.allowEdits
        return VStack(alignment: .leading) {
            if activity.busy { AssistantProgress(activity: activity) }
            HStack(alignment: .bottom) {
                TextField("Ask the assistant", text: $session.current.draft, axis: .vertical)
                    .lineLimit(1...5).textFieldStyle(.roundedBorder).focused($composing).disabled(busy)
                    .onAppear {
                        if focusRequest { composing = true; focusRequest = false }
                    }
                Button("Send", systemImage: "arrow.up") { composing = false; confirmSend = true }
                    .labelStyle(.iconOnly).buttonStyle(.glassProminent).controlSize(.large)
                    .disabled(busy || conversation.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .confirmationDialog("Send to this model?", isPresented: $confirmSend, titleVisibility: .visible) {
                        Button(!allowEdits ? "Send read-only request" : conversation.proposeOnly ? "Send for suggestions" : "Send and allow edits") {
                            session.ask(in: workspace)
                        }
                    } message: {
                        Text("Your message, this conversation, included context and vault pages the assistant reads can leave this iPhone.\n\(provider.transmissionNotice)")
                    }
            }
        }.padding(.horizontal).padding(.vertical, 8)
    }

    private func save() {
        activity.failure = nil
        Task {
            do {
                try await session.save(in: workspace)
                Feedback.success()
            } catch { activity.failure = assistantMessage(error) }
        }
    }

    private func open(_ id: String) {
        workspace.assistant = nil
        workspace.open(id)
    }
}
