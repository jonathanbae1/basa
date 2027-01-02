import SwiftUI

struct AssistantContext: View {
    @Bindable var session: AssistantSession
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var preview: FfiAssistantContext?
    @State private var failure: String?
    @State private var facts: [FfiAssistantFact] = []
    @State private var reload = 0
    @State private var forget: FfiAssistantFact?
    var memoryOnly = false
    private var conversation: AssistantConversation { session.current }

    var body: some View {
        NavigationStack {
            List {
                if let failure { Text(failure).foregroundStyle(.red) }
                if !memoryOnly && !conversation.otherProvider {
                    access
                    Section("Conversation context") {
                        Toggle("Use earlier chats", isOn: $session.current.useEarlier)
                        if let preview {
                            if let goal = preview.goal { LabeledContent("Continuing", value: goal) }
                            LabeledContent("Recent exchanges", value: String(preview.exchanges))
                            if preview.leftOut > 0 { LabeledContent("Omitted", value: String(preview.leftOut)) }
                            Text("Estimated input: \(preview.estimatedTokens) of \(preview.windowTokens) tokens. Not a bill.")
                                .font(.footnote).foregroundStyle(.secondary)
                            ForEach(preview.earlier, id: \.requestId) { hit in
                                VStack(alignment: .leading) { Text(hit.title).font(.headline); Text(hit.excerpt) }
                            }
                        }
                    }
                }
                memory
            }
            .navigationTitle(memoryOnly ? "Saved facts" : "Context").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            .task(id: Snapshot(conversation, reload, workspace.generation)) { await load() }
            .confirmationDialog("Forget this fact?", isPresented: Binding(get: { forget != nil }, set: { if !$0 { forget = nil } }), presenting: forget) { fact in
                Button("Forget", role: .destructive) { change { try $0.assistantForgetFact(factId: fact.id) } }
            } message: { fact in Text(verbatim: fact.value) }
        }
    }

    @ViewBuilder private var access: some View {
        Section {
            if let id = conversation.pageID {
                Toggle(isOn: $session.current.includePage) {
                    AssistantPageLabel(id: id, prefix: "Current page")
                }
            }
            if let selection = conversation.selection, conversation.includePage {
                Toggle("Include selection", isOn: $session.current.includeSelection)
                DisclosureGroup("Selected text") { Text(verbatim: selection).textSelection(.enabled) }
            }
            Toggle("Workspace pages and tasks", isOn: $session.current.searchWorkspace)
            if workspace.events.connected {
                Toggle("Next 7 days of calendar events", isOn: Binding(get: { conversation.weekAhead }, set: { on in
                    Task { await session.includeWeek(on, in: workspace) }
                }))
                .accessibilityIdentifier("assistant.events.week")
            }
            if conversation.searchWorkspace && workspace.events.connected {
                NavigationLink("Include calendar events (\(conversation.events.count))") { AssistantEventPicker(session: session) }
                ForEach(conversation.events, id: \.self) { event in
                    Button {
                        session.current.events.removeAll { $0 == event }
                    } label: {
                        Label("Remove \(event.title) · \(event.start) – \(event.end) · \(event.calendar)", systemImage: "minus.circle")
                    }
                }
            }
            Picker("Changes", selection: $session.current.access) {
                ForEach(AssistantAccess.choices(pageAuthored: conversation.pageAuthored)) { Text(verbatim: $0.title).tag($0) }
            }
        } header: { Text(verbatim: session.provider?.model ?? String(localized: "Included inputs")) }
        footer: { Text("The current page grants only that page. Workspace includes pages and tasks, not calendar access. Nothing is sent until you confirm.") }
        Section {
            ForEach(conversation.connections, id: \.self) { id in
                HStack {
                    AssistantPageLabel(id: id)
                    Spacer()
                    Button("Disconnect") { session.current.connections.removeAll { $0 == id } }.buttonStyle(.borderless)
                }
            }
            NavigationLink("Connect a page or folder") { AssistantConnections(session: session) }
        } header: { Text("Connected pages") } footer: { Text("A connection includes readable subpages. Disconnecting won’t recall anything already sent.") }
        if !conversation.unconfirmed.isEmpty {
            Section("Not included · review saved attachments") {
                ForEach(conversation.unconfirmed, id: \.self) { id in
                    VStack(alignment: .leading, spacing: 8) {
                        AssistantPageLabel(id: id)
                        if workspace.page(id) != nil {
                            Button("Connect with subpages") {
                                session.current.unconfirmed.removeAll { $0 == id }
                                if !conversation.connections.contains(id) { session.current.connections.append(id) }
                            }.buttonStyle(.bordered)
                        }
                        Button("Remove reference") { session.current.unconfirmed.removeAll { $0 == id } }.buttonStyle(.borderless)
                    }
                }
            }
        }
    }

    private var memory: some View {
        Section {
            ForEach(facts, id: \.id) { fact in
                VStack(alignment: .leading, spacing: 8) {
                    Text(verbatim: fact.value).textSelection(.enabled)
                    Text(fact.audience).font(.caption).foregroundStyle(.secondary)
                    if !fact.sameProvider { Text("Different model or account · not included").font(.caption) }
                    else if fact.paused { Text("Paused").font(.caption) }
                    else if !memoryOnly {
                        let removed = conversation.excluded.contains(fact.id)
                        if removed || preview?.facts.contains(where: { $0.id == fact.id }) == true {
                            Toggle("Include this turn", isOn: Binding(get: { !removed }, set: { on in
                                if on { session.current.excluded.remove(fact.id) } else { session.current.excluded.insert(fact.id) }
                            }))
                        } else { Text("Not included in this request").font(.caption) }
                    }
                    HStack {
                        Button(fact.paused ? "Resume" : "Pause") { change { try $0.assistantPauseFact(factId: fact.id, paused: !fact.paused) } }
                        NavigationLink("Correct") { AssistantFactEditor(session: session, source: fact.source, value: fact.value, original: fact) { reload += 1 } }
                        Button("Forget", role: .destructive) { forget = fact }
                    }.buttonStyle(.borderless).frame(minHeight: 44)
                }
            }
            if session.provider != nil {
                NavigationLink("Remember a fact") { AssistantFactEditor(session: session, source: .typed, value: "") { reload += 1 } }
            }
        } header: { Text("Saved facts") } footer: { Text("Only facts you approve are saved. A fact from a page or reply still requires its original sources.") }
    }

    private struct Snapshot: Equatable {
        let input: FfiAssistantDraftInput
        let flags: [Bool]
        let connections: [String]
        let excluded: Set<String>
        let events: [FfiAssistantEvent]
        let reload: Int
        let generation: UInt64
        init(_ c: AssistantConversation, _ reload: Int, _ generation: UInt64) {
            input = c.input
            connections = c.connections
            flags = [c.includePage, c.includeSelection, c.searchWorkspace, c.access.allowEdits, c.access.saves, c.useEarlier]
            excluded = c.excluded
            events = c.events
            self.reload = reload
            self.generation = generation
        }
    }

    private func load() async {
        let config = session.provider, request = session.request
        failure = nil
        preview = nil
        do {
            let saved = try await workspace.perform { try $0.assistantFacts(config: config, accountGeneration: request.accountGeneration) }
            guard !Task.isCancelled else { return }
            facts = saved
            if !memoryOnly, !conversation.otherProvider, let config {
                let result = try await workspace.perform { try $0.assistantContext(config: config, request: request) }
                if !Task.isCancelled { preview = result }
            }
        } catch { if !Task.isCancelled { failure = assistantMessage(error) } }
    }

    private func change(_ action: @escaping (VaultHandle) throws -> Void) {
        Task {
            do { try await workspace.perform(action); reload += 1 }
            catch { failure = assistantMessage(error) }
        }
    }
}

/// Resolve saved facts only when the person inspects a turn. Don't cache corrected or forgotten values.
struct AssistantUsedContext: View {
    let session: AssistantSession
    let exchange: AssistantConversation.Exchange
    @Environment(Workspace.self) private var workspace
    @State private var facts: [FfiAssistantFact] = []
    @State private var omitted = 0
    @State private var failure: String?
    @State private var loading = true

    var body: some View {
        List {
            Section("At send time") {
                Text(exchange.asked.formatted())
                Text(exchange.scope)
                if let page = exchange.openPage, session.current.searchWorkspace || session.current.openPage == page {
                    AssistantPageLabel(id: page, prefix: "Current page")
                }
                ForEach(exchange.connections, id: \.self) { id in
                    if session.current.searchWorkspace || session.current.connections.contains(id) {
                        AssistantPageLabel(id: id, prefix: "Connected with subpages")
                    } else { Label("Connection removed", systemImage: "lock") }
                }
            }
            Section("Saved facts used") {
                if loading { ProgressView() }
                else if let failure { Text(failure).foregroundStyle(.red) }
                else {
                    ForEach(facts, id: \.id) { fact in
                        Text(verbatim: fact.value).textSelection(.enabled)
                    }
                    if omitted > 0 { Text("\(omitted) no longer available in this scope") }
                    else if facts.isEmpty { Text("None") }
                }
            }
        }
        .navigationTitle("Context used")
        .task(id: workspace.generation) {
            guard let config = session.provider else { return }
            let request = session.request
            let known = exchange.factIDs, id = exchange.id
            do {
                let (used, unavailable) = try await workspace.perform { vault in
                    let ids: [String]
                    if let known { ids = known }
                    else {
                        let record = try vault.assistantConversation(conversationId: request.conversationId, config: config,
                                                                     accountGeneration: request.accountGeneration)
                        ids = record?.exchanges.first { $0.requestId == id }?.factIds ?? []
                    }
                    guard !ids.isEmpty else { return ([FfiAssistantFact](), 0) }
                    let preview = try vault.assistantContext(config: config, request: request)
                    let included = preview.facts.filter { ids.contains($0.id) }
                    return (included, ids.count - included.count)
                }
                guard !Task.isCancelled else { return }
                facts = used
                omitted = unavailable
                failure = nil
            } catch { failure = assistantMessage(error) }
            loading = false
        }
    }
}

private extension FfiAssistantFact {
    var audience: String {
        let origin: String
        switch source {
        case .typed: origin = String(localized: "Typed here")
        case .exchange: origin = String(localized: "From a conversation")
        case .page: origin = String(localized: "From a page")
        }
        let scope = needsWorkspace ? String(localized: "Workspace required")
            : pageIds.isEmpty ? String(localized: "Across pages") : String(localized: "Requires \(pageIds.count) source pages")
        return "\(origin) · \(model) · \(scope)"
    }
}

struct AssistantFactEditor: View {
    let session: AssistantSession
    let source: FfiAssistantFactSource
    @State var value: String
    var original: FfiAssistantFact? = nil
    var saved: () -> Void = {}
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var preview: FfiAssistantFact?
    @State private var failure: String?
    @State private var busy = false

    var body: some View {
        Form {
            Section("Fact") { TextField("What should the assistant remember?", text: $value, axis: .vertical) }
            if let preview {
                Section("Review before saving") {
                    Text(verbatim: preview.value)
                    Text(preview.audience)
                    ForEach(preview.pageIds, id: \.self) { AssistantPageLabel(id: $0) }
                }
            }
            if let failure { Text(failure).foregroundStyle(.red) }
            Button(preview == nil ? "Preview" : original == nil ? "Remember" : "Save correction") { submit() }
                .disabled(value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .navigationTitle(original == nil ? "Remember" : "Correct fact")
        .onChange(of: value) { preview = nil }
        .disabled(busy)
    }

    private func submit() {
        let account = session.account, config = session.provider, text = value
        busy = true
        failure = nil
        Task {
            defer { busy = false }
            do {
                if let original {
                    if preview == nil { var next = original; next.value = text; preview = next; return }
                    _ = try await workspace.perform { try $0.assistantCorrectFact(factId: original.id, value: text, version: original.version) }
                } else if let config {
                    if preview == nil {
                        preview = try await workspace.perform { try $0.assistantFactPreview(config: config, accountGeneration: account, value: text, source: source) }
                        return
                    }
                    _ = try await workspace.perform { try $0.assistantRemember(config: config, accountGeneration: account, value: text, source: source) }
                } else { return }
                saved()
                dismiss()
            } catch { failure = assistantMessage(error) }
        }
    }
}

struct AssistantPageLabel: View {
    let id: String
    var prefix: String? = nil
    @Environment(Workspace.self) private var workspace
    @State private var page: FfiPageRef?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let prefix { Text(prefix).font(.caption).foregroundStyle(.secondary) }
            Text(verbatim: page?.title ?? workspace.page(id)?.title ?? String(localized: "Page unavailable"))
            if let page, !page.path.isEmpty { Text(page.path.joined(separator: " / ")).font(.caption).foregroundStyle(.secondary) }
        }.task(id: workspace.generation) {
            let result = await Task.detached { [vault = workspace.vault] in vault.assistantPageRef(pageId: id) }.value
            if !Task.isCancelled { page = result }
        }
    }
}

struct AssistantConnections: View {
    @Bindable var session: AssistantSession
    @Environment(Workspace.self) private var workspace
    @State private var query = ""

    var body: some View {
        List(workspace.pages.filter { query.isEmpty || $0.title.localizedCaseInsensitiveContains(query) || $0.path.localizedCaseInsensitiveContains(query) }, id: \.id) { page in
            Toggle(isOn: Binding(get: { session.current.connections.contains(page.id) }, set: { on in
                session.current.unconfirmed.removeAll { $0 == page.id }
                if on { session.current.connections.append(page.id) } else { session.current.connections.removeAll { $0 == page.id } }
            })) {
                VStack(alignment: .leading) { Text(page.title); Text(page.path).font(.caption).foregroundStyle(.secondary) }
            }
        }.navigationTitle("Connect pages").searchable(text: $query, prompt: "Page or folder")
    }
}

private struct AssistantEventPicker: View {
    @Bindable var session: AssistantSession
    @Environment(Workspace.self) private var workspace
    @State private var events: [CalendarEvent] = []
    @State private var day = Date.now

    var body: some View {
        List {
            DatePicker("Date", selection: $day, displayedComponents: .date)
            Text("Only the events you select are included. Locations and notes stay private.").font(.footnote)
            if let failure = workspace.events.failure { Text(failure.localizedDescription).foregroundStyle(.red) }
            ForEach(events) { event in
                let snapshot = AssistantSession.snapshot(event, in: workspace)
                Toggle(isOn: Binding(get: { session.current.events.contains(snapshot) }, set: { on in
                    if on { session.current.events.append(snapshot) } else { session.current.events.removeAll { $0 == snapshot } }
                })) {
                    VStack(alignment: .leading) { Text(snapshot.title); Text("\(snapshot.start) – \(snapshot.end) · \(snapshot.calendar)").font(.caption) }
                }
            }
        }.navigationTitle("Calendar snapshots")
        .task(id: day) {
            guard let range = Calendar.current.dateInterval(of: .day, for: day) else { return }
            let found = await workspace.events.events(in: range.start..<range.end)
            if !Task.isCancelled { events = found }
        }
    }

}
