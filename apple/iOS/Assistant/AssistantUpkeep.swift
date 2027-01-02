import SwiftUI

struct AssistantUpkeep: View {
    let pageID: String?
    let session: AssistantSession
    @Environment(Workspace.self) private var workspace
    @State private var rules: [FfiUpkeepRule] = []
    @State private var selectedID: String?
    @State private var pageEnabled = false
    @State private var loading = true
    @State private var ready = false
    @State private var confirm = false
    @State private var failure: String?

    private var activity: AssistantActivity { session.upkeep }
    private var edits: AssistantEdits { session.edits }
    private var selected: FfiPageNode? { workspace.pages.first { $0.id == (selectedID ?? pageID) } }
    private var busy: Bool { loading || activity.busy }

    var body: some View {
        CanvasList {
            Section {
                Toggle("Whole workspace", isOn: Binding(
                    get: { value(.vault) == true }, set: { save(.vault, on: $0) }
                ))
            } footer: {
                Text("On iPhone, upkeep runs only when you tap Check enabled pages. It looks at changed pages and suggests edits. Nothing changes until you accept. A page rule overrides its folder, and the nearest folder rule overrides the workspace.")
            }.disabled(busy || !ready)
            Section {
                NavigationLink {
                    UpkeepPagePicker { id in selectedID = id; reload() }
                } label: {
                    LabeledContent("Page or folder", value: selected?.title ?? String(localized: "Choose"))
                }
                if let selected {
                    rulePicker(String(localized: "Page and subpages"), scope: .folder(pageId: selected.id))
                    if selected.hasFile {
                        rulePicker(String(localized: "This page only"), scope: .page(pageId: selected.id))
                        Text(pageEnabled ? "Upkeep is on for this page." : "Upkeep is off for this page.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                }
            }.disabled(busy || !ready)
            let overrides = rules.filter { $0.scope != .vault }
            if !overrides.isEmpty {
                Section("Overrides") {
                    ForEach(overrides, id: \.scope) { rule in
                        rulePicker(rule.title, scope: rule.scope)
                            .accessibilityHint("Choose Inherit to remove this rule.")
                    }
                }.disabled(busy || !ready)
            }
            Section {
                if loading { ActivityMark(.checking) }
                if let config = session.provider {
                    Button("Check enabled pages", systemImage: "doc.text.magnifyingglass") { confirm = true }
                        .disabled(!ready || busy || !rules.contains { $0.on })
                        .confirmationDialog("Send enabled pages for review?", isPresented: $confirm, titleVisibility: .visible) {
                            Button("Send for review") { session.checkPages(in: workspace) }
                        } message: {
                            Text("Changed pages where upkeep is on will be sent to this server for suggestions.\n\(config.transmissionNotice)")
                        }
                } else { Text("Choose a model in Assistant settings before checking pages.") }
                if let failure = activity.failure { Text(failure).foregroundStyle(.red) }
                if let failure = edits.failure { Text(failure).foregroundStyle(.red) }
                if let failure {
                    Text(failure).foregroundStyle(.red)
                    if !ready { Button("Reload rules") { reload() } }
                }
            }
            let suggestions = edits.items.filter { $0.action?.origin == .upkeep && $0.action?.state == .proposed }
            if !suggestions.isEmpty {
                Section("Suggestions") {
                    ForEach(suggestions) { AssistantEditLink(item: $0) }
                }.disabled(activity.busy)
            }
            if let report = session.report {
                Section("Last check") {
                    LabeledContent("Checked", value: String(report.checked))
                    LabeledContent("Waiting", value: String(report.waiting))
                    ForEach(report.notices.enumerated(), id: \.offset) { _, note in Text(note) }
                }
            }
        }
        .navigationTitle("Upkeep").navigationBarTitleDisplayMode(.inline)
        .safeAreaBar(edge: .bottom) {
            if activity.busy { AssistantProgress(activity: activity).padding() }
        }
        .task { if !ready { await load() } }
    }

    private func value(_ scope: FfiUpkeepScope) -> Bool? { rules.first { $0.scope == scope }?.on }

    private func rulePicker(_ title: String, scope: FfiUpkeepScope) -> some View {
        let icon = if case .folder = scope { "folder" } else { "doc.text" }
        return Picker(selection: Binding(get: { value(scope) }, set: { save(scope, on: $0) })) {
            Text("Inherit").tag(nil as Bool?)
            Text("On").tag(true as Bool?)
            Text("Off").tag(false as Bool?)
        } label: {
            Label(title, systemImage: icon)
        }
    }

    private func reload() {
        loading = true
        Task { await load() }
    }

    private func load() async {
        loading = true
        defer { loading = false }
        let id = selected.flatMap { $0.hasFile ? $0.id : nil }
        do {
            (rules, pageEnabled) = try await workspace.perform { vault in
                let rules = try vault.assistantUpkeepRules()
                return (rules, try id.map { try vault.assistantUpkeepOn(pageId: $0) } ?? false)
            }
            ready = true
            failure = nil
        } catch { ready = false; failure = assistantMessage(error) }
    }

    private func save(_ scope: FfiUpkeepScope, on: Bool?) {
        loading = true
        Task {
            do {
                try await workspace.perform { try $0.assistantSetUpkeep(scope: scope, on: on) }
                await load()
            } catch { loading = false; failure = assistantMessage(error) }
        }
    }
}

private struct UpkeepPagePicker: View {
    let select: (String) -> Void
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""

    var body: some View {
        List(workspace.pages.filter { query.isEmpty || $0.path.localizedCaseInsensitiveContains(query) || $0.title.localizedCaseInsensitiveContains(query) }, id: \.id) { page in
            Button {
                select(page.id)
                dismiss()
            } label: {
                HStack {
                    PageMark(icon: page.icon, kind: page.kind, isFolder: page.isFolder)
                    VStack(alignment: .leading) {
                        Text(page.title)
                        Text(page.path).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }.buttonStyle(.plain)
        }
        .searchable(text: $query, prompt: "Find a page or folder")
        .navigationTitle("Page or folder")
    }
}
