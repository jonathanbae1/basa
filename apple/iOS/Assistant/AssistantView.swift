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
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 20) {
                    if loading {
                        DelayedActivityMark(.waiting, label: "Loading assistant…")
                            .font(.callout).frame(maxWidth: .infinity).padding(.top, 40)
                    }
                    else if session.provider != nil {
                        let pending = edits.items.count(where: \.needsReview)
                        if pending > 0 {
                            AssistantPanel {
                                Button { changes = true } label: {
                                    AssistantPanelRow("Needs review", symbol: "doc.text.magnifyingglass", value: "\(pending)")
                                }.disabled(busy).accessibilityIdentifier("assistant.review")
                            }
                        }
                        if conversation.exchanges.isEmpty { introduction }
                        ForEach(conversation.exchanges) { response($0).id($0.id) }
                        if let savedPage = conversation.savedPage {
                            AssistantPanel {
                                Button { open(savedPage) } label: {
                                    AssistantPanelRow("Open saved conversation", symbol: "doc.text")
                                }
                            }
                        }
                        if let selection = conversation.selection, !selection.isEmpty, conversation.includePage { attached(selection) }
                    } else { setup }
                    if let failure = activity.failure { problem(failure).id("failure") }
                    if session.saving { HStack { ActivityMark(.writing); Text("Saving conversation…") } }
                    if let failure = edits.failure { problem(failure) }
                }
                .padding(.horizontal, 20).padding(.top, 12).padding(.bottom, 24)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .buttonStyle(.plain)
            .scrollDismissesKeyboard(.interactively)
            .canvasBackground()
            .onChange(of: conversation.exchanges.last?.id) { _, id in if let id { proxy.scrollTo(id, anchor: .top) } }
            .onChange(of: activity.failure) { _, message in if message != nil { proxy.scrollTo("failure") } }
        }
        .navigationTitle("Assistant").navigationBarTitleDisplayMode(.inline)
        .navigationSubtitle(Text(verbatim: session.provider?.model ?? ""))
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
                    Button("Assistant settings", systemImage: "gearshape") { settings = true }
                        .accessibilityIdentifier("assistant.settings")
                }.disabled(busy).accessibilityIdentifier("assistant.options")
            }
        }
        .navigationDestination(isPresented: $settings) { AssistantSettings() }
        .navigationDestination(isPresented: $changes) { AssistantEditList(edits: edits) }
        .navigationDestination(isPresented: $upkeep) { AssistantUpkeep(pageID: pageID, session: session) }
        .confirmationDialog("Start a new conversation?", isPresented: $confirmReset, titleVisibility: .visible) {
            Button("Start new conversation", role: .destructive) { session.startNew() }
        } message: { Text("Unsaved messages and unsent text will be lost. Changes already made to pages will stay.") }
        .safeAreaBar(edge: .bottom) {
            if let provider = session.provider, !loading { composer(provider).padding(.horizontal, 12).padding(.bottom, 8) }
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

    // MARK: Before the first message

    private var setup: some View {
        VStack(alignment: .leading, spacing: 12) {
            AssistantNotebookMascot()
            Text("Connect a model").font(.title2.bold()).accessibilityAddTraits(.isHeader)
            Text("Use a hosted service with your own key, or a model running on your computer. Your pages stay on this iPhone until you send a message.")
                .foregroundStyle(.secondary)
            Button { settings = true } label: {
                Text("Choose a model").font(.headline).frame(maxWidth: .infinity, minHeight: 44)
                    .foregroundStyle(.white)
            }
            .buttonStyle(.glassProminent).padding(.top, 8)
        }.padding(.top, 24)
    }

    private var introduction: some View {
        VStack(alignment: .leading, spacing: 12) {
            AssistantNotebookMascot()
            Text(conversation.proposeOnly ? "Review this request" : "Ask about your notes").font(.title2.bold()).accessibilityAddTraits(.isHeader)
            Group {
                if conversation.proposeOnly {
                    Text("This conversation started from a page. Review the message before sending it. Changes need your approval.")
                } else if conversation.allowEdits {
                    Text("Review each proposed change before saving it.")
                } else {
                    Text(conversation.searchWorkspace ? "Answers only. The assistant can search workspace pages and tasks." : "Answers only. Lookups are limited to included pages.")
                }
            }.foregroundStyle(.secondary)
            if !conversation.proposeOnly && conversation.draft.isEmpty {
                AssistantPanel {
                    ForEach(suggestions, id: \.self) { suggestion in
                        Button {
                            Feedback.selection()
                            session.current.draft = suggestion
                            composing = true
                        } label: { AssistantPanelRow(suggestion, symbol: "text.bubble", chevron: false) }
                            .accessibilityHint("Fills in the message without sending it")
                    }
                }.disabled(busy).padding(.top, 4)
            }
        }.padding(.top, 8)
    }

    private var suggestions: [String] {
        page != nil && conversation.includePage
            ? ["Summarize this page", "List what is still open on this page", "Correct spelling and grammar on this page"]
            : ["What did I write about this week?", "Which questions are still open in my notes?", "Which pages should link to each other?"]
    }

    // MARK: Conversation

    /// All of it can be read before it is sent: a page may have attached it.
    private func attached(_ selection: String) -> some View {
        @Bindable var session = session
        return AssistantPanel {
            Toggle(conversation.proposeOnly ? "Include attached context" : "Include selected text", isOn: $session.current.includeSelection)
                .frame(minHeight: 44)
            DisclosureGroup {
                Text(verbatim: selection).font(.callout).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 8)
            } label: {
                Text(verbatim: selection).font(.callout).lineLimit(2).foregroundStyle(.secondary)
                    .frame(minHeight: 44)
            }
        }.disabled(busy)
    }

    private func response(_ exchange: AssistantConversation.Exchange) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(verbatim: exchange.prompt).textSelection(.enabled)
                .padding(.horizontal, 14).padding(.vertical, 10)
                .background(.primary.opacity(0.07), in: .rect(cornerRadius: 18, style: .continuous))
                .padding(.leading, 44).frame(maxWidth: .infinity, alignment: .trailing)
                .accessibilityAddTraits(.isHeader)
            Text(exchange.styled).lineSpacing(3).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            ForEach(exchange.notices.enumerated(), id: \.offset) { _, notice in
                Text(notice).font(.callout).foregroundStyle(.secondary)
            }
            let changed = exchange.editIDs.compactMap { id in edits.items.first { $0.id == id } }
            if !changed.isEmpty || !exchange.pages.isEmpty {
                AssistantPanel {
                    ForEach(changed, id: \.id) { edit in
                        HStack(spacing: 8) {
                            AssistantEditLink(edit: edit, edits: edits).frame(maxWidth: .infinity, alignment: .leading)
                            Image(systemName: "chevron.forward").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary)
                                .accessibilityHidden(true)
                        }.disabled(busy)
                    }
                    if !exchange.pages.isEmpty {
                        DisclosureGroup {
                            ForEach(exchange.pages, id: \.id) { page in
                                Button { open(page.id) } label: { AssistantPanelRow(page.title, symbol: "doc.text") }
                            }
                        } label: {
                            Text("Pages read (\(exchange.pages.count))").font(.callout).foregroundStyle(.secondary).frame(minHeight: 44)
                        }
                    }
                }
            }
        }
    }

    private func problem(_ message: String) -> some View {
        Label { Text(message).textSelection(.enabled) } icon: { Image(systemName: "exclamationmark.triangle") }
            .font(.callout).foregroundStyle(.red)
    }

    // MARK: Composer

    private func composer(_ provider: FfiAssistantConfig) -> some View {
        @Bindable var session = session
        let allowEdits = conversation.allowEdits
        return VStack(alignment: .leading, spacing: 8) {
            if activity.busy { AssistantProgress(activity: activity) }
            TextField("Ask the assistant", text: $session.current.draft, axis: .vertical)
                .lineLimit(1...5).focused($composing).disabled(busy)
                .padding(.horizontal, 4).frame(minHeight: 32)
                .accessibilityIdentifier("assistant.message")
                .onAppear {
                    if focusRequest { composing = true; focusRequest = false }
                }
            HStack(spacing: 8) {
                if let page {
                    Toggle(isOn: $session.current.includePage) { Label(page.title, systemImage: "doc.text").lineLimit(1) }
                        .toggleStyle(.button).buttonBorderShape(.capsule).tint(.primary)
                        .accessibilityLabel("Include \(page.title)").accessibilityIdentifier("assistant.includePage")
                        .disabled(busy)
                }
                Menu {
                    Picker("Page access", selection: $session.current.allowEdits) {
                        Label("Allow suggestions", systemImage: "pencil").tag(true)
                        Label("Read only", systemImage: "eye").tag(false)
                    }
                    Toggle("Search workspace pages and tasks", isOn: $session.current.searchWorkspace)
                        .disabled(!conversation.exchanges.isEmpty)
                } label: {
                    Label(allowEdits ? "Suggests" : "Read only",
                          systemImage: allowEdits ? "pencil" : "eye")
                        .frame(minHeight: 44).contentShape(Rectangle())
                }
                .foregroundStyle(.secondary).fixedSize()
                .accessibilityLabel("Page access").accessibilityValue(allowEdits ? "Allowed" : "Read only")
                .accessibilityIdentifier("assistant.access").disabled(busy)
                Spacer(minLength: 0)
                Button("Send", systemImage: "arrow.up") { composing = false; confirmSend = true }
                    .labelStyle(.iconOnly).buttonStyle(.borderedProminent).buttonBorderShape(.circle).controlSize(.large)
                    .accessibilityIdentifier("assistant.send")
                    .disabled(busy || conversation.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .confirmationDialog("Send to this model?", isPresented: $confirmSend, titleVisibility: .visible) {
                        Button(allowEdits ? "Send for suggestions" : "Send read-only request") {
                            session.ask(in: workspace)
                        }
                    } message: {
                        if conversation.searchWorkspace {
                            Text("Messages, included context, workspace pages, properties and tasks can leave this iPhone.\n\(provider.transmissionNotice)")
                        } else {
                            Text("Messages, included pages, their properties and selected text can leave this iPhone.\n\(provider.transmissionNotice)")
                        }
                    }
            }
            .font(.subheadline)
        }
        .padding(.leading, 14).padding(.trailing, 10).padding(.top, 12).padding(.bottom, 8)
        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 26, style: .continuous))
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

/// Rows on one soft surface with a hairline between them.
private struct AssistantPanel<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Group(subviews: content) { rows in
                ForEach(rows) { row in
                    if row.id != rows.first?.id { Divider() }
                    row
                }
            }
        }
        .padding(.horizontal, 14)
        .background(.primary.opacity(0.045), in: .rect(cornerRadius: 16, style: .continuous))
    }
}

private struct AssistantPanelRow: View {
    let title: String
    let symbol: String
    let value: String?
    let chevron: Bool

    init(_ title: String, symbol: String, value: String? = nil, chevron: Bool = true) {
        self.title = title
        self.symbol = symbol
        self.value = value
        self.chevron = chevron
    }

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: symbol).foregroundStyle(.secondary).frame(width: 24).accessibilityHidden(true)
            Text(title).multilineTextAlignment(.leading)
            Spacer(minLength: 8)
            if let value { Text(value).monospacedDigit().foregroundStyle(.secondary) }
            if chevron {
                Image(systemName: "chevron.forward").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary).accessibilityHidden(true)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
    }
}
