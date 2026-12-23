import SwiftUI

struct AssistantConversation {
    struct Exchange: Identifiable {
        let id = UUID()
        let prompt: String
        let answer: String
        /// `answer` as it is shown, made once.
        let styled: AttributedString
        let pages: [FfiPageRef]
        let editIDs: [String]
        let notices: [String]
    }

    private(set) var id = UUID().uuidString
    private(set) var exchanges: [Exchange] = []
    private(set) var savedPage: String?
    private var savedCount = 0
    var pageID: String?
    var selection: String?
    var draft = ""
    /// What the page wrote, to tell it from a draft the person changed.
    private let pagePrompt: String?
    var allowEdits = false
    var searchWorkspace = false
    var includePage = true
    var includeSelection = true

    init(pageID: String? = nil, selection: String? = nil, pagePrompt: String? = nil) {
        self.pageID = pageID
        self.selection = selection
        self.pagePrompt = pagePrompt
        draft = pagePrompt ?? ""
    }

    /// A page's words stay in the history, so the whole conversation can only suggest changes.
    var proposeOnly: Bool { pagePrompt != nil }
    var unsaved: Bool { exchanges.count > savedCount }
    var worthKeeping: Bool {
        !exchanges.isEmpty || (draft != pagePrompt && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    var history: [FfiAssistantTurn] {
        exchanges.flatMap { [FfiAssistantTurn(role: .person, text: $0.prompt), FfiAssistantTurn(role: .assistant, text: $0.answer)] }
    }

    mutating func answered(_ prompt: String, with reply: FfiAssistantReply) {
        var notices = reply.notices
        if reply.plainText && allowEdits { notices.append("No changes were proposed.") }
        for event in reply.calendarDrafts {
            notices.append("Unsent calendar draft: \(event.title) · \(event.start) – \(event.end) · \(event.calendar)")
        }
        exchanges.append(Exchange(prompt: prompt, answer: reply.text, styled: assistantText(reply.text), pages: reply.pagesRead,
                                  editIDs: reply.edits.map(\.id), notices: notices))
        draft = ""
        selection = nil
    }

    mutating func saved(as page: String, count: Int) {
        savedPage = page
        savedCount = count
    }

    /// Drops the messages and keeps what was not sent.
    mutating func restart() {
        id = UUID().uuidString
        exchanges = []
        savedPage = nil
        savedCount = 0
    }
}

/// The assistant of one vault. It outlives the sheet, so closing it or opening a page loses nothing.
@MainActor @Observable
final class AssistantSession {
    private(set) var config: FfiAssistantConfig?
    var current = AssistantConversation()
    private(set) var earlier: [AssistantConversation] = []
    let edits = AssistantEdits()
    let chat = AssistantActivity()
    let upkeep = AssistantActivity()
    private(set) var report: FfiUpkeepReport?
    private(set) var saving = false

    /// Command-line providers don't run on iPhone.
    var provider: FfiAssistantConfig? { config?.provider == .openAiCompatible ? config : nil }
    var unsaved: Bool { current.unsaved || earlier.contains(where: \.unsaved) }

    /// Continues the conversation. A request a page wrote starts its own, so it can't inherit direct edits.
    func open(pageID: String?, selection: String?, prompt: String?) {
        // An unchanged prompt can still have an answer in flight. Its ID must
        // remain reachable by the completion handler after the sheet reopens.
        let retain = current.worthKeeping || chat.busy
        if let prompt {
            if retain { earlier.append(current) }
            current = AssistantConversation(pageID: pageID, selection: selection, pagePrompt: prompt)
            return
        }
        // An unsent request belongs to the page that wrote it. Return to what it interrupted.
        if current.proposeOnly && !retain { current = earlier.popLast() ?? AssistantConversation() }
        if selection != nil || current.pageID != pageID {
            current.selection = selection
            current.includeSelection = true
        }
        current.pageID = pageID
    }

    func startNew() {
        current = AssistantConversation(pageID: current.pageID)
        chat.failure = nil
    }

    /// Goes through the earlier conversations in turn.
    func showPrevious() {
        guard let previous = earlier.popLast() else { return }
        if current.worthKeeping { earlier.insert(current, at: 0) }
        current = previous
        chat.failure = nil
    }

    /// Another server or model never receives messages written for the last one.
    func adopt(_ next: FfiAssistantConfig?, in workspace: Workspace) {
        guard next != config else { return }
        stop(in: workspace)
        config = next
        current.restart()
        for index in earlier.indices { earlier[index].restart() }
        earlier.removeAll { !$0.worthKeeping }
        report = nil
    }

    func load(in workspace: Workspace) async {
        do { adopt(try await workspace.perform { try $0.assistantConfig() }, in: workspace) }
        catch { chat.failure = assistantMessage(error) }
    }

    func stop(in workspace: Workspace) {
        chat.stop(in: workspace)
        upkeep.stop(in: workspace)
    }

    func ask(in workspace: Workspace) {
        guard let config = provider, !saving else { return }
        let asked = current
        let date = localDate()
        chat.start(in: workspace, config: config, edits: edits) { vault, id, key in
            let request = FfiAssistantRequest(requestId: id, scope: asked.searchWorkspace ? .workspace : .provided,
                                              events: [], localDate: date,
                                              prompt: asked.draft, pageId: asked.includePage ? asked.pageID : nil,
                                              selection: asked.includePage && asked.includeSelection ? asked.selection : nil,
                                              history: asked.history, allowEdits: asked.allowEdits,
                                              proposeOnly: true)
            return try vault.assistantAsk(config: config, request: request, apiKey: key)
        } finished: { [self] reply in
            for edit in reply.edits.reversed() { edits.update(edit) }
            change(asked.id) { $0.answered(asked.draft, with: reply) }
        }
    }

    func checkPages(in workspace: Workspace) {
        guard let config = provider else { return }
        report = nil
        upkeep.start(in: workspace, config: config, edits: edits) { vault, id, key in
            try vault.assistantUpkeepRun(config: config, requestId: id, apiKey: key)
        } finished: { [self] result in
            for proposal in result.proposed.reversed() { edits.update(proposal) }
            report = result
        }
    }

    func save(in workspace: Workspace) async throws {
        try await save([current], in: workspace)
    }

    func saveAll(in workspace: Workspace) async throws {
        try await save((earlier + [current]).filter(\.unsaved), in: workspace)
    }

    private func save(_ conversations: [AssistantConversation], in workspace: Workspace) async throws {
        guard let config, !saving else { return }
        saving = true
        defer { saving = false }
        let date = localDate()
        try await workspace.flushEditor?()
        for conversation in conversations {
            let page = try await workspace.perform { vault in
                try vault.assistantSaveConversation(conversationId: conversation.id, localDate: date,
                                                    model: config.model, turns: conversation.history)
            }
            change(conversation.id) { $0.saved(as: page, count: conversation.exchanges.count) }
        }
        workspace.refresh()
    }

    /// The conversation may have been set aside, or restarted, while the vault worked.
    private func change(_ id: String, _ body: (inout AssistantConversation) -> Void) {
        if current.id == id { body(&current) }
        else if let index = earlier.firstIndex(where: { $0.id == id }) { body(&earlier[index]) }
    }

    private func localDate() -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.dateFormat = "yyyy-MM-dd"
        return formatter.string(from: .now)
    }
}
