import SwiftUI

struct AssistantView: View {
    let pageID: String?
    var selection: String? = nil
    var prompt: String? = nil
    @Environment(Workspace.self) private var workspace
    @Environment(\.scenePhase) private var phase
    @Environment(\.accessibilityReduceMotion) private var reduced
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var loading = true
    @State private var settings = false
    @State private var changes = false
    @State private var upkeep = false
    @State private var context = false
    @State private var history = false
    @State private var filing = false
    @State private var composing = false
    @State private var marked = false
    @State private var confirmSend = false
    @State private var following = true
    @State private var target: String?
    @State private var dragging = false

    private var session: AssistantSession { workspace.assistantSession }
    private var conversation: AssistantConversation { session.current }
    private var activity: AssistantActivity { session.chat }
    private var edits: AssistantEdits { session.edits }
    private var busy: Bool { loading || session.saving || activity.busy || session.upkeep.busy }
    private var pending: FfiAssistantRequest? {
        guard session.submitted?.conversationId == conversation.id else { return nil }
        return session.submitted
    }

    var body: some View {
        readingColumn
            .navigationTitle("Assistant").navigationBarTitleDisplayMode(.inline)
            .navigationSubtitle(Text(verbatim: session.provider?.model ?? ""))
            .toolbar { ToolbarItem(placement: .primaryAction) { options } }
            .navigationDestination(isPresented: $settings) { AssistantSettings() }
            .navigationDestination(isPresented: $changes) { AssistantEditList(edits: edits) }
            .navigationDestination(isPresented: $upkeep) { AssistantUpkeep(pageID: pageID, session: session) }
            .navigationDestination(isPresented: $history) { AssistantHistory(session: session, target: $target) }
            .navigationDestination(isPresented: $filing) { AssistantFiling(session: session) }
            .sheet(isPresented: $context) { AssistantContext(session: session) }
            .safeAreaBar(edge: .bottom) {
                if session.upkeep.busy { AssistantProgress(activity: session.upkeep).padding() }
                else if let provider = session.provider, !loading, !conversation.otherProvider {
                    composer(provider).padding(.horizontal, 12).padding(.bottom, 8)
                } else if conversation.otherProvider {
                    Button("New conversation", action: newConversation).buttonStyle(.glassProminent).padding()
                }
            }
            .task {
                guard loading else { return }
                await session.load(in: workspace)
                await session.open(pageID: pageID, selection: selection, prompt: prompt, in: workspace)
                loading = false
                composing = prompt == ""
            }
            .task(id: conversation.generation) {
                guard conversation.dirty else { return }
                do { try await Task.sleep(for: .milliseconds(300)) } catch { return }
                await session.persist(in: workspace)
            }
            .onChange(of: composing) { if !composing { persist() } }
            .onChange(of: phase) { if phase != .active { persist() } }
            .onDisappear { persist() }
    }

    private var readingColumn: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 16) {
                    if loading {
                        DelayedActivityMark(.waiting, label: "Loading assistant…").font(.callout).frame(maxWidth: .infinity).padding(.top, 40)
                    } else if session.provider != nil || conversation.otherProvider {
                        if conversation.otherProvider {
                            Label("Another model or account · view only", systemImage: "lock").font(.callout)
                            if !conversation.draft.isEmpty { Text(verbatim: conversation.draft).textSelection(.enabled) }
                        }
                        let count = edits.items.count { $0.action?.state == .proposed || $0.needsReview }
                        if count > 0 {
                            Button("Review assistant changes (\(count))", systemImage: "doc.text.magnifyingglass") { changes = true }
                                .frame(minHeight: 44).disabled(busy).accessibilityIdentifier("assistant.review")
                        }
                        if conversation.exchanges.isEmpty && pending == nil && !conversation.otherProvider { introduction }
                        ForEach(conversation.exchanges.enumerated(), id: \.element.id) { index, exchange in
                            response(exchange, showScope: index == 0 || conversation.exchanges[index - 1].scope != exchange.scope).id(exchange.id)
                        }
                        if let pending {
                            VStack(alignment: .leading, spacing: 12) {
                                question(pending.prompt, caption: conversation.scope)
                                AssistantLiveAnswer(activity: activity, follow: following && !dragging, proxy: proxy)
                            }.id("pending") // Sharing the exchange id would keep this row in the lazy stack instead of the answer.
                        }
                        if let savedPage = conversation.savedPage {
                            Button("Open saved conversation", systemImage: "doc.text") { open(savedPage) }.frame(minHeight: 44)
                        }
                    } else { setup }
                    if let failure = activity.failure { problem(failure) }
                    if let failure = edits.failure { problem(failure) }
                    Color.clear.frame(height: 1).id("tail")
                }
                .padding(.horizontal, 16).padding(.vertical, 12)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .buttonStyle(.plain).scrollDismissesKeyboard(.interactively).canvasBackground()
            .onScrollPhaseChange { _, next in dragging = next == .interacting || next == .decelerating }
            .onScrollGeometryChange(for: Bool.self) { geometry in
                geometry.contentOffset.y + geometry.containerSize.height >= geometry.contentSize.height + geometry.contentInsets.bottom - 48
            } action: { _, atTail in if dragging || atTail { following = atTail } }
            .onChange(of: conversation.id) { following = true }
            .onChange(of: pending?.requestId) {
                if following { proxy.scrollTo("tail", anchor: .bottom) }
            }
            .onChange(of: conversation.exchanges.last?.id) { if following && target == nil { proxy.scrollTo("tail", anchor: .bottom) } }
            .onAppear {
                if let target { following = false; proxy.scrollTo(target, anchor: .top); self.target = nil }
                else if following { proxy.scrollTo("tail", anchor: .bottom) }
            }
            .overlay(alignment: .bottomTrailing) {
                if !following {
                    Button("Jump to latest", systemImage: "arrow.down") {
                        following = true
                        withAnimation(reduced ? nil : .easeOut(duration: 0.18)) { proxy.scrollTo("tail", anchor: .bottom) }
                    }.buttonStyle(.glass).padding(12)
                }
            }
        }
    }

    private var options: some View {
        Menu("Assistant options", systemImage: "ellipsis") {
            Button("New conversation", systemImage: "square.and.pencil", action: newConversation)
            Button("History", systemImage: "clock.arrow.circlepath") { history = true }
            Button("Save conversation as page", systemImage: "square.and.arrow.down") { filing = true }
                .disabled(conversation.exchanges.isEmpty)
            Button("File into Topics", systemImage: "folder.badge.plus") {
                session.current.compose("File this conversation: put what is worth keeping into pages under Topics.")
                session.current.allowEdits = true
                composing = true
            }.disabled(conversation.otherProvider || conversation.exchanges.isEmpty || !conversation.draft.isEmpty)
            Divider()
            Button("Assistant changes", systemImage: "doc.text.magnifyingglass") { changes = true }
            Button("Upkeep", systemImage: "checklist") { upkeep = true }
            Button("Assistant settings", systemImage: "gearshape") { settings = true }.accessibilityIdentifier("assistant.settings")
        }.disabled(loading || activity.busy || marked || session.saving).accessibilityIdentifier("assistant.options")
    }

    private var setup: some View {
        VStack(alignment: .leading, spacing: 12) {
            AssistantNotebookMascot()
            Text("Connect a model").font(.title2.bold()).accessibilityAddTraits(.isHeader)
            Text("Use a hosted service with your own key, or a model running on your computer. Your pages stay on this iPhone until you send a message.").foregroundStyle(.secondary)
            Button { settings = true } label: {
                Text("Choose a model").font(.headline).frame(maxWidth: .infinity, minHeight: 44).foregroundStyle(.white)
            }.buttonStyle(.glassProminent).padding(.top, 8)
        }.padding(.top, 24)
    }

    private var introduction: some View {
        VStack(alignment: .leading, spacing: 12) {
            AssistantNotebookMascot()
            Text(conversation.pageAuthored ? "Review this request" : "Ask about your notes").font(.title2.bold()).accessibilityAddTraits(.isHeader)
            if conversation.pageAuthored {
                Text("This conversation started from a page. Check the message and attached context before sending. Changes need your approval.").foregroundStyle(.secondary)
            } else if conversation.draft.isEmpty {
                let suggestions = conversation.openPage != nil ? ["Summarize this page", "List what is still open on this page", "Correct spelling and grammar on this page"] : ["What did I write about this week?", "Which questions are still open in my notes?", "Which pages should link to each other?"]
                ForEach(suggestions, id: \.self) { suggestion in
                    Button { Feedback.selection(); session.current.compose(suggestion); composing = true } label: {
                        Label(suggestion, systemImage: "text.bubble").multilineTextAlignment(.leading).frame(minHeight: 44)
                    }.accessibilityHint("Fills in the message without sending it")
                }
            }
        }.padding(.top, 8)
    }

    private func question(_ prompt: String, caption: String?) -> some View {
        VStack(alignment: .trailing, spacing: 4) {
            Text(verbatim: prompt).textSelection(.enabled)
                .padding(.horizontal, 12).padding(.vertical, 8)
                .background(.primary.opacity(0.07), in: .rect(cornerRadius: 18, style: .continuous))
                .accessibilityAddTraits(.isHeader)
            if let caption { Text(caption).font(.caption).foregroundStyle(.secondary) }
        }.padding(.leading, typeSize.isAccessibilitySize ? 12 : 44).frame(maxWidth: .infinity, alignment: .trailing)
    }

    private func response(_ exchange: AssistantConversation.Exchange, showScope: Bool) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            question(exchange.prompt, caption: showScope ? "\(exchange.scope) · \(exchange.asked.formatted(date: .omitted, time: .shortened))" : nil)
            if let reply = exchange.reply {
                if exchange.shownOnly { Label("Local history only", systemImage: "lock").font(.caption).foregroundStyle(.secondary) }
                if !reply.text.isEmpty {
                    Text(exchange.styled).lineSpacing(4).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }
                outcome(reply.outcome)
                ForEach(exchange.notices, id: \.self) { notice in Text(verbatim: notice).font(.callout).foregroundStyle(.secondary) }
                if let proof = exchange.proof {
                    let visible = !exchange.shownOnly && (conversation.searchWorkspace ||
                        (!exchange.workspaceGranted && (exchange.openPage == nil || exchange.openPage == conversation.openPage) &&
                         exchange.connections.allSatisfy(conversation.connections.contains)))
                    AssistantReceipt(proof: proof, session: session, showSteps: visible, open: open)
                }
                ForEach(reply.calendarDrafts.enumerated(), id: \.offset) { _, draft in
                    VStack(alignment: .leading, spacing: 4) {
                        Label("Unsent calendar draft", systemImage: "calendar").font(.caption.bold())
                        Text(verbatim: draft.title).font(.headline)
                        Text(verbatim: "\(draft.start) – \(draft.end) · \(draft.calendar)").font(.callout)
                    }.textSelection(.enabled).padding(12).background(.primary.opacity(0.05), in: .rect(cornerRadius: 12))
                }
                ForEach(reply.edits, id: \.id) { edit in
                    if let row = edits.rows.first(where: { $0.action?.editId == edit.id }) {
                        AssistantEditLink(item: row).disabled(busy).frame(maxWidth: .infinity, alignment: .leading)
                            .padding(12).background(.primary.opacity(0.05), in: .rect(cornerRadius: 12))
                    } else if edits.loaded { Text("Change no longer available").font(.caption).foregroundStyle(.secondary) }
                }
            } else { problem(exchange.interrupted ? "Interrupted before completion." : "No answer received.") }
            responseActions(exchange)
            Divider()
        }
    }

    @ViewBuilder private func outcome(_ outcome: FfiAssistantOutcome) -> some View {
        switch outcome {
        case .needsScope:
            Button("Choose what to include", systemImage: "slider.horizontal.3") { context = true }.buttonStyle(.bordered).disabled(busy)
        case .needsClarification:
            Button("Clarify or choose a page", systemImage: "questionmark.bubble") { context = true }.buttonStyle(.bordered).disabled(busy)
        case .noMatch: Label("No matches in this scope", systemImage: "magnifyingglass").font(.callout)
        case .incomplete: problem("Incomplete answer")
        case .partial: problem("Some changes need attention")
        case .failed: problem("Couldn’t complete this request")
        case .answered, .applied, .review: EmptyView()
        }
    }

    @ViewBuilder private func responseActions(_ exchange: AssistantConversation.Exchange) -> some View {
        if !conversation.otherProvider && !exchange.shownOnly && session.provider != nil {
            let recoverable = exchange.reply == nil || exchange.reply?.outcome == .failed || exchange.reply?.outcome == .incomplete
            let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 16))
            layout {
                Button("Reply", systemImage: "arrowshape.turn.up.left") { session.current.replyTo = exchange.id; composing = true }
                if recoverable {
                    Button("Retry") { session.current.retry(exchange); send() }
                        .disabled(!conversation.draft.isEmpty && conversation.draft != exchange.prompt)
                    Button("Edit") { session.current.compose(exchange.prompt); session.current.replyTo = ""; composing = true }
                        .disabled(!conversation.draft.isEmpty && conversation.draft != exchange.prompt)
                } else if let reply = exchange.reply, !reply.text.isEmpty {
                    NavigationLink("Remember") {
                        AssistantFactEditor(session: session, source: .exchange(conversationId: conversation.id, requestId: exchange.id), value: reply.text)
                    }
                }
                NavigationLink {
                    AssistantUsedContext(session: session, exchange: exchange)
                } label: {
                    Label("Context used", systemImage: "info.circle").labelStyle(.iconOnly).frame(minWidth: 44, minHeight: 44)
                }
            }.font(.callout).foregroundStyle(.secondary).frame(minHeight: 44).disabled(busy || marked)
        }
    }

    private func problem(_ message: String) -> some View {
        Label { Text(verbatim: message).textSelection(.enabled) } icon: { Image(systemName: "exclamationmark.triangle") }
            .font(.callout).foregroundStyle(.orange)
    }

    private func composer(_ provider: FfiAssistantConfig) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if let failure = session.draftFailure {
                Button { persist() } label: { problem(failure).lineLimit(2) }.accessibilityHint("Try saving the draft again")
            }
            if let id = conversation.replyTo ?? conversation.pending, let exchange = conversation.exchanges.first(where: { $0.id == id && !$0.shownOnly }) {
                let reference = conversation.replyTo == nil ? conversation.pendingGoal ?? exchange.prompt : exchange.prompt
                Button { session.current.replyTo = "" } label: {
                    Label(conversation.replyTo == nil ? "Follow-ups refer to: \(reference)" : "Reply to: \(reference)", systemImage: "xmark.circle")
                        .font(.caption).lineLimit(1)
                }.accessibilityLabel("Remove reply to \(reference)").disabled(session.preparing)
            }
            scopeControls
            HStack(alignment: .bottom, spacing: 8) {
                AssistantComposer(session: session, focused: $composing, marked: $marked, submit: send)
                    .id(conversation.id).disabled(session.preparing || session.saving)
                    .overlay(alignment: .leading) {
                        if conversation.draft.isEmpty && !marked {
                            Text("Ask the assistant").lineLimit(1).padding(.leading, 5).foregroundStyle(.secondary).allowsHitTesting(false).accessibilityHidden(true)
                        }
                    }
                if activity.busy {
                    Button("Stop", systemImage: "stop.fill") { activity.stop(in: workspace) }
                        .labelStyle(.iconOnly).buttonStyle(.borderedProminent).buttonBorderShape(.circle).controlSize(.large).disabled(activity.stopping)
                } else {
                    Button("Send", systemImage: "arrow.up", action: send)
                        .labelStyle(.iconOnly).buttonStyle(.borderedProminent).buttonBorderShape(.circle).controlSize(.large)
                        .accessibilityIdentifier("assistant.send").disabled(busy || marked || !conversation.canSend)
                }
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 26, style: .continuous))
        .confirmationDialog("Send to this model?", isPresented: $confirmSend, titleVisibility: .visible) {
            Button(conversation.allowEdits ? "Send for review" : "Send read-only request") { session.ask(in: workspace); composing = true }
        } message: {
            Text("\(conversation.scope) · \(conversation.events.count) events. Messages, selected text, included pages, properties and eligible saved facts can leave this iPhone.\(conversation.searchWorkspace ? " Includes workspace pages and tasks." : "")\(conversation.useEarlier ? " Earlier chats may be included." : "")\n\(provider.transmissionNotice)")
        }
    }

    private var scopeControls: some View {
        @Bindable var session = session
        let attachments = conversation.unconfirmed.count + conversation.events.count + (conversation.includeSelection && conversation.selection != nil && conversation.includePage ? 1 : 0)
        return ScrollView(.horizontal) {
            HStack(spacing: 12) {
                Button { composing = false; context = true } label: {
                    Label(attachments == 0 ? "Context" : "Context +\(attachments)", systemImage: "slider.horizontal.3").frame(minHeight: 44)
                }
                Menu {
                    Toggle("Workspace pages and tasks", isOn: $session.current.searchWorkspace)
                    if conversation.pageID != nil { Toggle("Include current page", isOn: $session.current.includePage) }
                } label: { Label(conversation.scope, systemImage: "doc.text").frame(minHeight: 44) }
                Menu {
                    Picker("Changes", selection: $session.current.allowEdits) {
                        Text("Review first").tag(true)
                        Text("Answers only").tag(false)
                    }
                } label: { Label(conversation.allowEdits ? "Review" : "Answers only", systemImage: conversation.allowEdits ? "pencil" : "eye").frame(minHeight: 44) }
                    .accessibilityIdentifier("assistant.access")
                if let id = conversation.openPage { AssistantPageLabel(id: id).id(id) }
            }.font(.subheadline).disabled(busy || marked)
        }.scrollIndicators(.hidden).fixedSize(horizontal: false, vertical: true)
        .onChange(of: conversation.searchWorkspace) { if !conversation.searchWorkspace { session.current.events = [] } }
    }

    private func send() {
        guard !busy, !marked, conversation.canSend else { return }
        composing = false
        confirmSend = true
    }

    private func newConversation() {
        Task {
            do { try await session.select(nil, in: workspace); composing = true }
            catch { activity.failure = assistantMessage(error) }
        }
    }

    private func persist() { Task { await session.persist(in: workspace) } }

    private func open(_ id: String) {
        workspace.assistant = nil
        workspace.open(id)
    }
}

/// Only this row observes streaming text. Settled answers never reparse on token delivery.
private struct AssistantLiveAnswer: View {
    let activity: AssistantActivity
    let follow: Bool
    let proxy: ScrollViewProxy
    @Environment(\.accessibilityReduceMotion) private var reduced
    @State private var arrived = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                ActivityMark(activity.stopping ? .waiting : .thinking)
                Text(activity.stopping ? "Stopping…" : activity.progress).font(.callout).foregroundStyle(.secondary)
            }.onChange(of: activity.progress) { _, status in
                if !activity.stopping { UIAccessibility.post(notification: .announcement, argument: status) }
            }
            if !activity.preview.isEmpty { Text(verbatim: activity.preview).lineSpacing(4).accessibilityHidden(true) }
            if !activity.steps.isEmpty {
                DisclosureGroup("Activity (\(activity.steps.count))") {
                    ForEach(activity.steps, id: \.seq) { step in Text(verbatim: step.text).frame(maxWidth: .infinity, alignment: .leading) }
                }.font(.callout)
            }
        }
        .opacity(arrived || reduced ? 1 : 0.5)
        .onAppear { withAnimation(reduced ? nil : .easeOut(duration: 0.16)) { arrived = true } }
        .onChange(of: activity.sequence) { if follow { proxy.scrollTo("tail", anchor: .bottom) } }
    }
}
