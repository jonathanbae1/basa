import SwiftUI

struct AssistantProof {
    let steps: [AssistantTurnEvent]
    let sources: [FfiPageRef]
    let supplied: [FfiPageRef]
    let summary: String

    init(_ reply: FfiAssistantReply) {
        steps = reply.steps.filter { $0.kind == .toolFinished || $0.kind == .toolError }
        var seen = Set<String>()
        sources = reply.citations.filter { seen.insert($0.id).inserted }
        supplied = reply.pagesRead.filter { seen.insert($0.id).inserted }
        let completed = steps.filter { $0.kind == .toolFinished }
        let searches = completed.count { $0.text.hasPrefix("Searching for ") }
        let reads = completed.count { $0.text.hasPrefix("Reading ") }
        let errors = steps.count - completed.count
        var parts: [String] = []
        if searches > 0 { parts.append(searches == 1 ? String(localized: "1 search") : String(localized: "\(searches) searches")) }
        if reads > 0 { parts.append(reads == 1 ? String(localized: "1 read") : String(localized: "\(reads) reads")) }
        if parts.isEmpty && !completed.isEmpty {
            parts.append(completed.count == 1 ? String(localized: "1 step") : String(localized: "\(completed.count) steps"))
        }
        if errors > 0 { parts.append(errors == 1 ? String(localized: "1 failed step") : String(localized: "\(errors) failed steps")) }
        if !sources.isEmpty {
            parts.append(sources.count == 1 ? String(localized: "1 source") : String(localized: "\(sources.count) sources"))
        }
        summary = parts.isEmpty ? String(localized: "Included pages") : parts.joined(separator: " · ")
    }
}

struct AssistantReceipt: View {
    let proof: AssistantProof
    let session: AssistantSession
    let showSteps: Bool
    let open: (String) -> Void
    @Environment(Workspace.self) private var workspace

    private func permitted(_ page: FfiPageRef) -> Bool {
        let current = session.current
        if current.otherProvider { return false }
        if current.searchWorkspace || current.openPage == page.id || current.connections.contains(page.id) { return true }
        var parent = workspace.page(page.id)?.parentId
        while let id = parent {
            if current.connections.contains(id) { return true }
            parent = workspace.page(id)?.parentId
        }
        return false
    }

    var body: some View {
        if !proof.steps.isEmpty || !proof.sources.isEmpty || !proof.supplied.isEmpty {
            let privateSteps = !showSteps || !proof.sources.allSatisfy(permitted) || !proof.supplied.allSatisfy(permitted)
            DisclosureGroup {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(proof.steps, id: \.seq) { step in
                        let failed = step.kind == .toolError
                        Label {
                            Text(verbatim: privateSteps ? (failed ? String(localized: "Step failed · outside current scope")
                                : String(localized: "Completed · outside current scope")) : step.text)
                        } icon: { Image(systemName: failed ? "exclamationmark.triangle" : "checkmark") }
                            .foregroundStyle(failed ? Color.orange : Color.secondary)
                    }
                    if !proof.supplied.isEmpty {
                        Text("Other pages supplied").font(.caption.bold())
                        ForEach(proof.supplied, id: \.id) { page in source(page) }
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            } label: {
                Label(proof.summary, systemImage: "list.bullet").foregroundStyle(.secondary).frame(minHeight: 44)
            }.font(.callout)
            ForEach(proof.sources, id: \.id) { page in source(page) }
        }
    }

    @ViewBuilder private func source(_ page: FfiPageRef) -> some View {
        if permitted(page) { AssistantSource(snapshot: page, open: open) }
        else { Label("Source outside current scope", systemImage: "lock").font(.callout).foregroundStyle(.secondary) }
    }
}

private struct AssistantSource: View {
    let snapshot: FfiPageRef
    let open: (String) -> Void
    @Environment(Workspace.self) private var workspace
    @State private var live: FfiPageRef?
    @State private var resolved = false

    var body: some View {
        let changed = live != nil && (snapshot.updatedAt != live?.updatedAt || snapshot.title != live?.title || snapshot.path != live?.path)
        Button {
            Task {
                let before = live
                await resolve()
                if live != nil && live == before { open(snapshot.id) }
            }
        } label: {
            Label {
                VStack(alignment: .leading, spacing: 4) {
                    if let live {
                        Text(snapshot.title).fontWeight(.medium)
                        if !snapshot.path.isEmpty { Text(snapshot.path.joined(separator: " / ")).font(.caption) }
                        if changed { Text("Source changed · Open current version: \(live.title)").font(.caption).foregroundStyle(.secondary) }
                    } else { Text(resolved ? "Source unavailable" : "Checking source…") }
                }
            } icon: { Image(systemName: live == nil ? "lock" : "doc.text") }
                .font(.callout).frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        }.disabled(live == nil).multilineTextAlignment(.leading)
        .task(id: workspace.generation) { await resolve() }
    }

    private func resolve() async {
        let id = snapshot.id
        let result = await Task.detached { [vault = workspace.vault] in vault.assistantPageRef(pageId: id) }.value
        if !Task.isCancelled { live = result; resolved = true }
    }
}
