import SwiftUI

/// What the next request may do with the workspace.
enum AssistantAccess: String, CaseIterable, Identifiable {
    case answers, review, saveOnce, saveInChat
    var id: String { rawValue }

    var allowEdits: Bool { self != .answers }
    /// Whether page text is saved without approval. Never in a thread that a page's request started.
    var saves: Bool { self == .saveOnce || self == .saveInChat }
    func proposeOnly(pageAuthored: Bool) -> Bool { pageAuthored || !saves }
    /// What this mode does in a thread: saving becomes review where saving is not allowed.
    func effective(pageAuthored: Bool) -> AssistantAccess { pageAuthored && saves ? .review : self }

    var title: String {
        switch self {
        case .answers: String(localized: "Answers only")
        case .review: String(localized: "Review first")
        case .saveOnce: String(localized: "Save once")
        case .saveInChat: String(localized: "Save in chat")
        }
    }

    var symbol: String {
        switch self {
        case .answers: "eye"
        case .review: "pencil"
        case .saveOnce: "square.and.arrow.down"
        case .saveInChat: "bolt"
        }
    }

    static func choices(pageAuthored: Bool) -> [AssistantAccess] {
        pageAuthored ? [.answers, .review] : allCases
    }
}

/// A display projection, never a transcript to send to a provider.
struct AssistantConversation {
    struct Exchange: Identifiable {
        let id: String
        let prompt: String
        let asked: Date
        let scope: String
        let workspaceGranted: Bool
        let openPage: String?
        let connections: [String]
        let selection: String?
        let exclusions: [String]
        let factIDs: [String]?
        let reply: FfiAssistantReply?
        let styled: AttributedString
        let proof: AssistantProof?
        let notices: [String]
        let shownOnly: Bool
        let interrupted: Bool

        init(_ exchange: FfiAssistantExchange) {
            id = exchange.requestId
            prompt = exchange.prompt
            asked = Date(timeIntervalSince1970: Double(exchange.askedMs) / 1_000)
            scope = AssistantConversation.caption(exchange.scope, page: exchange.openPageId, connections: exchange.addedPageIds.count)
            workspaceGranted = exchange.scope == .workspace
            openPage = exchange.openPageId
            connections = exchange.addedPageIds
            selection = exchange.selection
            exclusions = []
            factIDs = exchange.factIds
            reply = exchange.reply
            styled = assistantText(exchange.reply?.text ?? "")
            proof = exchange.reply.map(AssistantProof.init)
            notices = exchange.reply?.displayNotices ?? []
            shownOnly = exchange.shownOnly
            interrupted = exchange.state == .interrupted || exchange.state == .running
        }

        init(request: FfiAssistantRequest, reply: FfiAssistantReply) {
            id = request.requestId
            prompt = request.prompt
            asked = .now
            scope = AssistantConversation.caption(request.scope, page: request.pageId, connections: request.addedPageIds.count)
            workspaceGranted = request.scope == .workspace
            openPage = request.pageId
            connections = request.addedPageIds
            selection = request.selection
            exclusions = request.excludedFactIds
            factIDs = nil
            self.reply = reply
            styled = assistantText(reply.text)
            proof = AssistantProof(reply)
            notices = reply.displayNotices
            shownOnly = false
            interrupted = false
        }
    }

    var id = UUID().uuidString
    var exchanges: [Exchange] = []
    var savedPage: String?
    var pageID: String?
    var selection: String?
    var selectionRevision: String?
    var draft = ""
    var caret = NSRange(location: 0, length: 0)
    var generation = UInt64(Date.now.timeIntervalSince1970 * 1_000_000)
    var pageAuthored = false
    var otherProvider = false
    var access = AssistantAccess.answers
    /// The events of the next seven days are attached to the next request.
    var weekAhead = false
    var searchWorkspace = false
    var includePage = true
    var includeSelection = true
    var connections: [String] = []
    var unconfirmed: [String] = []
    var useEarlier = false
    var excluded: Set<String> = []
    var events: [FfiAssistantEvent] = []
    var replyTo: String?
    var pending: String?
    var pendingGoal: String?
    var dirty = false

    static func caption(_ scope: FfiAssistantScope, page: String?, connections: Int) -> String {
        let base = scope == .workspace ? String(localized: "Workspace")
            : page == nil ? String(localized: "Message only") : String(localized: "Current page")
        if connections == 0 { return base }
        let name = scope == .provided && page == nil ? String(localized: "Pages") : base
        return String(localized: "\(name) · \(connections) connected")
    }

    var openPage: String? { includePage ? pageID : nil }
    var scope: String { Self.caption(searchWorkspace ? .workspace : .provided, page: openPage, connections: connections.count) }
    var canSend: Bool { !otherProvider && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    /// An explicit Retry is read-only. A new send can include newly granted sources.
    mutating func retry(_ exchange: Exchange) {
        compose(exchange.prompt)
        replyTo = exchange.id
        searchWorkspace = searchWorkspace && exchange.workspaceGranted
        includePage = includePage && pageID == exchange.openPage
        includeSelection = includeSelection && selection == exchange.selection
        connections.removeAll { !exchange.connections.contains($0) }
        access = .answers
        useEarlier = false
        events = []
        weekAhead = false
        excluded.formUnion(exchange.exclusions)
    }

    mutating func compose(_ text: String, range: NSRange? = nil) {
        draft = text
        caret = range ?? NSRange(location: text.utf16.count, length: 0)
    }

    var input: FfiAssistantDraftInput {
        .init(conversationId: id, generation: generation, text: draft,
              selectionStart: UInt32(clamping: caret.location), selectionEnd: UInt32(clamping: NSMaxRange(caret)),
              replyTo: replyTo, openPageId: draft.isEmpty ? nil : openPage,
              attachedPageIds: connections + unconfirmed, pageAuthored: pageAuthored)
    }

    func request(account: UInt64, date: String) -> FfiAssistantRequest {
        FfiAssistantRequest(requestId: UUID().uuidString, conversationId: id, replyTo: replyTo,
                            useEarlier: useEarlier, accountGeneration: account, pageAuthored: pageAuthored,
                            scope: searchWorkspace ? .workspace : .provided, events: searchWorkspace ? events : [],
                            localDate: date, prompt: draft, pageId: openPage, addedPageIds: connections,
                            selection: openPage != nil && includeSelection ? selection : nil,
                            allowEdits: access.allowEdits, proposeOnly: access.proposeOnly(pageAuthored: pageAuthored),
                            excludedFactIds: excluded.sorted(), draftGeneration: generation)
    }

    mutating func restore(_ record: FfiAssistantConversation?, draft stored: FfiAssistantDraft?) {
        if let record {
            exchanges = record.exchanges.map(Exchange.init)
            savedPage = record.summary.filedPageId
            pageAuthored = record.summary.proposeOnly
            otherProvider = !record.summary.sameProvider
            pending = record.summary.pendingRequestId
            pendingGoal = record.summary.pendingGoal
        }
        includePage = false
        if let stored {
            otherProvider = otherProvider || stored.otherProvider
            pageAuthored = pageAuthored || stored.pageAuthored
            let start = min(Int(stored.selectionStart), stored.text.utf16.count)
            let end = min(Int(stored.selectionEnd), stored.text.utf16.count)
            compose(stored.text, range: NSRange(location: start, length: max(0, end - start)))
            generation = stored.generation
            replyTo = stored.replyTo
            unconfirmed = stored.attachedPageIds
            if let open = stored.openPageId, !unconfirmed.contains(open) { unconfirmed.insert(open, at: 0) }
        }
    }
}

@MainActor @Observable
final class AssistantSession {
    private(set) var config: FfiAssistantConfig?
    private(set) var account: UInt64 = 0
    private var active = AssistantConversation()
    // Bump the generation in the same mutation as the text or attachment change.
    var current: AssistantConversation {
        get { active }
        set {
            var next = newValue
            if !installing, active.id == next.id, !next.otherProvider, active.input != next.input {
                next.generation &+= 1
                next.dirty = true
            }
            active = next
        }
    }
    let edits = AssistantEdits()
    let chat = AssistantActivity()
    let upkeep = AssistantActivity()
    private(set) var report: FfiUpkeepReport?
    private(set) var saving = false
    private(set) var submitted: FfiAssistantRequest?
    private(set) var preparing = false
    private(set) var draftFailure: String?
    @ObservationIgnored private var installing = false
    @ObservationIgnored private var restored = false
    @ObservationIgnored private var write: Task<Void, Error>?
    @ObservationIgnored private var writing: FfiAssistantDraftInput?

    var provider: FfiAssistantConfig? { config?.provider == .openAiCompatible ? config : nil }
    var request: FfiAssistantRequest { current.request(account: account, date: localDate()) }

    func adopt(_ next: FfiAssistantConfig?, generation: UInt64 = 0, in workspace: Workspace) {
        guard next != config || generation != account else { return }
        stop(in: workspace)
        config = next
        account = generation
        current = AssistantConversation(pageID: current.pageID)
        chat.failure = nil
        report = nil
    }

    func load(in workspace: Workspace) async {
        do {
            let store = AssistantKeychain(root: workspace.root)
            let (next, generation) = try await workspace.perform { vault in
                let next = try vault.assistantConfig()
                return (next, try next.map { try store.identity(for: $0.baseUrl).generation } ?? 0)
            }
            adopt(next, generation: generation, in: workspace)
        } catch { chat.failure = assistantMessage(error) }
    }

    func open(pageID: String?, selection: String?, prompt: String?, in workspace: Workspace) async {
        do {
            try await flush(in: workspace)
            if !restored && prompt == nil && !chat.busy {
                let history = try await history(in: workspace)
                let latest = history.conversations.first { $0.sameProvider }
                let draft = history.drafts.filter { !$0.otherProvider }.max { $0.updatedMs < $1.updatedMs }
                let resumeID = (draft?.updatedMs ?? 0) >= (latest?.updatedMs ?? 0) ? draft?.conversationId : latest?.id
                if let id = resumeID {
                    try await select(id, in: workspace)
                }
                if !history.problems.isEmpty { chat.failure = history.problems.joined(separator: "\n") }
            }
            restored = true
            if let prompt {
                if chat.busy { chat.stop(in: workspace) }
                current = AssistantConversation(pageID: pageID, pageAuthored: true)
                current.compose(prompt)
            } else if current.pageID != pageID {
                if chat.busy { chat.stop(in: workspace) }
                current.includePage = current.draft.isEmpty && current.unconfirmed.isEmpty
                current.pageID = pageID
                current.selection = nil
            }
            if let pageID, let selection, !selection.isEmpty {
                try await workspace.flushEditor?()
                let revision = try await workspace.perform { try $0.readPage(pageId: pageID).revision }
                current.selectionRevision = revision
                current.selection = selection
                current.includeSelection = true
                current.includePage = true
            }
        } catch { chat.failure = assistantMessage(error) }
    }

    func history(in workspace: Workspace) async throws -> FfiAssistantHistory {
        try await workspace.perform { [config, account] in try $0.assistantHistory(config: config, accountGeneration: account) }
    }

    func select(_ id: String?, in workspace: Workspace) async throws {
        try await flush(in: workspace)
        var next = AssistantConversation(pageID: current.pageID)
        if let id {
            let (record, draft) = try await workspace.perform { [config, account] vault in
                (try vault.assistantConversation(conversationId: id, config: config, accountGeneration: account),
                 try vault.assistantDraft(conversationId: id, config: config, accountGeneration: account))
            }
            next.id = id
            next.restore(record, draft: draft)
        }
        installing = true
        current = next
        installing = false
        chat.failure = nil
        draftFailure = nil
    }

    func forget(_ id: String, in workspace: Workspace) async throws {
        try await flush(in: workspace)
        try await workspace.perform { try $0.assistantDeleteConversation(conversationId: id) }
        if current.id == id { try await select(nil, in: workspace) }
    }

    func persist(in workspace: Workspace) async {
        do { try await flush(in: workspace) }
        catch { draftFailure = String(localized: "Draft not saved. \(assistantMessage(error))") }
    }

    func flush(in workspace: Workspace) async throws {
        guard current.dirty, !current.otherProvider else { return }
        let input = current.input
        if writing != input {
            writing = input
            let previous = write
            write = Task { [config, account] in
                // Even an empty draft must finish after any older write. Its caller reports a failed write.
                if let previous { _ = await previous.result }
                let saved = try await workspace.perform {
                    try $0.assistantSaveDraft(draft: input, config: config, accountGeneration: account)
                }
                if !saved {
                    throw VaultError.WriteRefused(message: String(localized: "A newer draft already exists. Open History to review it."))
                }
            }
        }
        defer { if writing == input { writing = nil; write = nil } }
        do { try await write?.value }
        catch { if current.input == input { throw error }; return }
        if current.input == input { current.dirty = false; draftFailure = nil }
    }

    func stop(in workspace: Workspace) {
        chat.stop(in: workspace)
        upkeep.stop(in: workspace)
    }

    func ask(in workspace: Workspace) {
        guard let config = provider, current.canSend, !saving, !chat.busy else { return }
        let attempt = request
        let revision = current.selectionRevision
        submitted = attempt
        preparing = true
        chat.start(in: workspace, config: config, generation: account, id: attempt.requestId, prepare: { [self] in
            try await flush(in: workspace)
            guard current.id == attempt.conversationId, current.generation == attempt.draftGeneration else { throw CancellationError() }
            if attempt.selection != nil, let page = attempt.pageId {
                let latest = try await workspace.perform { try $0.readPage(pageId: page).revision }
                guard latest == revision else {
                    throw VaultError.WriteRefused(message: String(localized: "The page changed. Remove the selection or select it again."))
                }
            }
            guard !chat.stopping else { throw CancellationError() }
            installing = true
            current.compose("")
            current.replyTo = nil
            current.selection = nil
            current.excluded = []
            current.events = []
            current.weekAhead = false
            // One save, then changes are reviewed again.
            if current.access == .saveOnce { current.access = .review }
            installing = false
            preparing = false
        }) { vault, _, key in
            try vault.assistantAsk(config: config, request: attempt, apiKey: key)
        } finished: { [self] reply in
            defer { preparing = false; submitted = nil }
            guard current.id == attempt.conversationId else { return }
            if let reply {
                current.exchanges.append(.init(request: attempt, reply: reply))
                current.pending = [.needsScope, .needsClarification, .incomplete, .failed].contains(reply.outcome) ? attempt.requestId : nil
                if current.pending == nil { current.pendingGoal = nil }
                else if current.pendingGoal == nil || attempt.replyTo == "" { current.pendingGoal = attempt.prompt }
            } else if !preparing {
                do {
                    let record = try await workspace.perform { [account] in
                        try $0.assistantConversation(conversationId: attempt.conversationId, config: config, accountGeneration: account)
                    }
                    guard current.id == attempt.conversationId else { return }
                    if let landed = record?.exchanges.first(where: { $0.requestId == attempt.requestId }) {
                        current.exchanges.append(.init(landed))
                        current.pending = record?.summary.pendingRequestId
                        current.pendingGoal = record?.summary.pendingGoal
                        if landed.reply != nil { chat.failure = nil }
                    } else if current.generation == attempt.draftGeneration { current.compose(attempt.prompt) }
                } catch { chat.failure = assistantMessage(error) }
            }
        }
    }

    func checkPages(in workspace: Workspace) {
        guard let config = provider else { return }
        report = nil
        upkeep.start(in: workspace, config: config, generation: account) { vault, id, key in
            try vault.assistantUpkeepRun(config: config, requestId: id, apiKey: key)
        } finished: { [self] result in report = result }
    }

    func save(_ preview: FfiAssistantFiling, in workspace: Workspace) async throws {
        guard !saving else { return }
        saving = true
        defer { saving = false }
        let date = localDate(), id = current.id
        try await workspace.flushEditor?()
        let page = try await workspace.perform { vault in
            guard try vault.assistantFilingPreview(conversationId: id) == preview else {
                throw VaultError.WriteRefused(message: String(localized: "This conversation changed. Review the page again."))
            }
            return try vault.assistantSaveConversation(conversationId: id, localDate: date)
        }
        if current.id == id { current.savedPage = page }
        workspace.refresh()
    }

    /// Attaches the events of today and the six days after it, or takes them out. Events only go along with the
    /// workspace, so attaching them includes it.
    func includeWeek(_ on: Bool, in workspace: Workspace) async {
        current.weekAhead = on
        guard on else { current.events = []; return }
        current.searchWorkspace = true
        let start = Calendar.current.startOfDay(for: .now)
        guard let end = Calendar.current.date(byAdding: .day, value: 7, to: start) else { return }
        let events = await workspace.events.events(in: start..<end)
        guard current.weekAhead else { return }
        current.events = events.map { Self.snapshot($0, in: workspace) }
    }

    /// What of an event goes to the model: its title, times and calendar.
    static func snapshot(_ event: CalendarEvent, in workspace: Workspace) -> FfiAssistantEvent {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.dateFormat = event.allDay ? "yyyy-MM-dd" : "yyyy-MM-dd'T'HH:mm"
        let source = workspace.events.calendars.first { $0.id == event.calendarID }?.title ?? ""
        return .init(title: event.name, start: formatter.string(from: event.start), end: formatter.string(from: event.end),
                     calendar: source)
    }

    private func localDate() -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.dateFormat = "yyyy-MM-dd"
        return formatter.string(from: .now)
    }
}
