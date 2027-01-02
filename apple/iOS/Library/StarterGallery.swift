import SwiftUI

private extension Starter {
    var symbol: String {
        switch id {
        case "Daily journal": "sun.and.horizon"
        case "Project brief": "list.clipboard"
        case "Meeting notes": "person.2"
        case "Personal budget": "chart.pie"
        case "Habit tracker": "figure.walk"
        case "Reading list": "books.vertical"
        case "Recipe book": "fork.knife"
        case "Travel planner": "map"
        case "Job tracker": "briefcase"
        case "CRM": "person.crop.rectangle.stack"
        default: "doc.text"
        }
    }
}

struct StarterGallery: View {
    @Environment(Workspace.self) private var workspace
    @State private var starters: [Starter]?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var templates: [PersonalTemplate]?
    @State private var expanded = false
    @State private var retry = 0
    @State private var preview: Starter?
    @State private var sheet: TemplateAction?
    @State private var category: String?
    @State private var failure: String?
    @State private var templateFailure: String?

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                personalTemplates
                Divider().padding(.vertical, 10)
                if let starters {
                    let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
                    layout {
                        Text("Collection").font(.title2.bold()).tracking(-0.3).frame(maxWidth: .infinity, alignment: .leading)
                            .accessibilityAddTraits(.isHeader)
                        Menu {
                            Picker("Category", selection: $category) {
                                Text("All categories").tag(String?.none)
                                ForEach(Set(starters.map(\.category)).sorted(), id: \.self) { name in
                                    Text(name).tag(Optional(name))
                                }
                            }
                        } label: {
                            HStack(spacing: 6) {
                                Text(verbatim: category ?? String(localized: "All categories"))
                                Image(systemName: "chevron.down").font(.caption.weight(.medium))
                            }.font(.subheadline.weight(.medium)).frame(minHeight: 44).contentShape(Rectangle())
                        }
                    }
                    let visible = starters.filter { category == nil || $0.category == category }
                    ForEach(visible) { starter in
                        Button { preview = starter } label: { entry(starter) }
                            .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10)).accessibilityLabel(starter.id).accessibilityHint("Preview \(starter.id). \(starter.summary)")
                            .accessibilityIdentifier("starter.\(starter.id)")
                        if starter.id != visible.last?.id { Divider().padding(.leading, typeSize.isAccessibilitySize ? 0 : 52) }
                    }
                    .animation(reduceMotion ? nil : .snappy(duration: 0.22), value: category)
                } else if let failure {
                    ContentUnavailableView {
                        Label("Collection unavailable", systemImage: "books.vertical")
                    } description: { Text(failure) } actions: {
                        Button("Reload collection") { retry += 1 }
                    }
                } else { DelayedActivityMark(.waiting, label: "Loading collection…").frame(maxWidth: .infinity).padding() }
            }.padding(.horizontal, 20).padding(.bottom).frame(maxWidth: 680)
                .frame(maxWidth: .infinity)
        }
        .task(id: retry) {
            failure = nil
            do {
                let items = try await Task.detached(priority: .userInitiated) { try Starter.catalog() }.value
                guard !Task.isCancelled else { return }
                guard !items.isEmpty else { throw CocoaError(.fileNoSuchFile) }
                starters = items
            } catch { if !Task.isCancelled { failure = error.localizedDescription } }
        }
        .task(id: workspace.generation) { await loadTemplates() }
        .sheet(item: $preview) { starter in StarterPreview(starter: starter) }
        .sheet(item: $sheet) { action in TemplateSheet(action: action) }
    }

    private func loadTemplates() async {
        templateFailure = nil
        do {
            let items = try await workspace.perform { try PersonalTemplate.list(in: $0) }
            if !Task.isCancelled { templates = items }
        } catch { if !Task.isCancelled { templateFailure = error.localizedDescription } }
    }

    @ViewBuilder private var personalTemplates: some View {
        if let templateFailure {
            Text(templateFailure).foregroundStyle(.secondary)
            Button("Reload templates") { Task { await loadTemplates() } }.frame(minHeight: 44)
        } else if let templates {
            if !templates.isEmpty {
                Text("Your templates").font(.headline).accessibilityAddTraits(.isHeader).padding(.vertical, 8)
                ForEach(templates.prefix(expanded ? templates.count : 3)) { template in
                    Button { sheet = .use(template) } label: {
                        HStack(spacing: 12) {
                            Image(systemName: template.databaseID == nil ? "doc.on.doc" : "tablecells")
                                .foregroundStyle(.secondary).frame(width: 24)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: template.page.title.isEmpty ? String(localized: "Untitled template") : template.page.title)
                                    .lineLimit(2)
                                if let id = template.databaseID {
                                    Text(verbatim: workspace.pages.first { $0.id == id }?.title ?? String(localized: "Database unavailable"))
                                        .font(.subheadline).foregroundStyle(.secondary)
                                }
                            }
                            Spacer()
                            Image(systemName: "chevron.right").font(.caption.weight(.medium)).foregroundStyle(.tertiary)
                        }.multilineTextAlignment(.leading).padding(.vertical, 4).frame(minHeight: 48).contentShape(Rectangle())
                    }.buttonStyle(PressHighlightButtonStyle(cornerRadius: 10)).accessibilityHint("Create a page or edit this template")
                }
                if templates.count > 3 {
                    Button {
                        withAnimation(reduceMotion ? nil : .snappy) { expanded.toggle() }
                    } label: {
                        Text(expanded ? "Show fewer" : "Show all \(templates.count) templates").frame(minHeight: 44)
                    }
                }
            }
            Button { sheet = .new } label: {
                Label(templates.isEmpty ? "Make a template from a page" : "New template", systemImage: "plus.circle")
                    .font(.body.weight(.medium)).multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
            }.accessibilityIdentifier("template.new")
        } else {
            DelayedActivityMark(.waiting, label: "Loading templates…").frame(minHeight: 44)
        }
    }

    private func entry(_ starter: Starter) -> some View {
        let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 12))
        return layout {
            Image(systemName: starter.symbol).font(.title3.weight(.medium)).symbolRenderingMode(.hierarchical)
                .foregroundStyle(.tint).frame(width: 40, height: 40)
                .background(.tint.opacity(0.09), in: RoundedRectangle(cornerRadius: 11))
                .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(starter.id).font(.headline)
                    Spacer()
                    Image(systemName: "chevron.right").font(.caption.weight(.medium)).foregroundStyle(.tertiary)
                }
                Text(starter.summary).font(.subheadline).lineSpacing(2).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }.multilineTextAlignment(.leading).padding(.vertical, 14).contentShape(Rectangle())
    }
}

private enum TemplateAction: Identifiable {
    case new, use(PersonalTemplate)
    var id: String {
        switch self { case .new: "new"; case .use(let template): template.id }
    }
}

private struct TemplateSheet: View {
    let action: TemplateAction
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var databaseID: String?
    @State private var sourceID: String?
    @State private var title = ""
    @State private var query = ""
    @State private var busy = false
    @State private var discard = false
    @State private var editAfterDiscard = false
    @FocusState private var searching: Bool
    @State private var failure: String?

    private var databases: [FfiPageNode] { workspace.pages.filter { $0.kind == .database && $0.hasFile } }
    private var name: String { title.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var template: PersonalTemplate? {
        if case .use(let template) = action { return template }
        return nil
    }
    private var canSubmit: Bool {
        if let template {
            return template.databaseID == nil || databases.contains { $0.id == template.databaseID }
        }
        if let sourceID { return workspace.pages.contains { $0.id == sourceID && $0.hasFile } }
        return databaseID != nil && !name.isEmpty
    }

    var body: some View {
        NavigationStack {
            CanvasForm {
                if let template {
                    Section(template.page.title.isEmpty ? String(localized: "New page")
                        : String(localized: "New page from \(template.page.title)")) {
                        TextField("Page title", text: $title, prompt: Text(template.page.title.isEmpty ? "Page title" : template.page.title))
                            .submitLabel(.done)
                        if let id = template.databaseID {
                            LabeledContent("Database",
                                           value: databases.first { $0.id == id }?.title ?? String(localized: "Unavailable"))
                        }
                    }
                    Button("Edit template", systemImage: "pencil") {
                        if name.isEmpty { dismiss(); workspace.open(template.id) }
                        else { editAfterDiscard = true; discard = true }
                    }
                } else {
                    Section {
                        Picker("Template for", selection: $databaseID) {
                            Text("Pages").tag(String?.none)
                            ForEach(databases, id: \.id) { db in Text(db.title).tag(Optional(db.id)) }
                        }
                        if databaseID != nil {
                            Button {
                                sourceID = nil
                            } label: {
                                HStack { Text("Blank row"); Spacer(); if sourceID == nil { Image(systemName: "checkmark") } }
                                    .frame(minHeight: 44).contentShape(Rectangle())
                            }
                            if sourceID == nil { TextField("Template name", text: $title) }
                        }
                    } footer: { Text("A template is a separate copy. Editing it won’t change your original page.") }
                    let pages = sources
                    Section(databaseID == nil ? "Copy a page" : "Copy a row") {
                        if !pages.isEmpty || !query.isEmpty {
                            TextField("Find a page", text: $query).autocorrectionDisabled().focused($searching)
                                .textInputAutocapitalization(.never)
                        }
                        ForEach(pages, id: \.id) { page in
                            Button { sourceID = page.id; searching = false } label: {
                                HStack {
                                    VStack(alignment: .leading) {
                                        Text(page.title.isEmpty ? "Untitled" : page.title).foregroundStyle(.primary)
                                        if page.parentId != nil { Text(page.path).font(.caption).foregroundStyle(.secondary) }
                                    }
                                    Spacer()
                                    if sourceID == page.id { Image(systemName: "checkmark") }
                                }.frame(minHeight: 44).contentShape(Rectangle())
                            }
                            .accessibilityIdentifier("template.source.\(page.id)")
                            .accessibilityAddTraits(sourceID == page.id ? .isSelected : [])
                        }
                        if pages.isEmpty {
                            if !query.isEmpty {
                                ContentUnavailableView.search(text: query)
                            } else if databaseID != nil {
                                Text("No rows to copy. Start with a blank row above.").foregroundStyle(.secondary)
                            } else {
                                ContentUnavailableView {
                                    Label("No pages to copy", systemImage: "doc.on.doc")
                                } description: {
                                    Text("Create a page first, then save it as a template.")
                                } actions: {
                                    Button("Browse starters") { dismiss() }
                                }
                            }
                        }
                    }
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(template == nil ? "New template" : "Use template").navigationBarTitleDisplayMode(.inline)
            .onChange(of: databaseID) { sourceID = nil; query = "" }
            .onChange(of: query) { sourceID = nil }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") {
                        if name.isEmpty { dismiss() }
                        else { editAfterDiscard = false; discard = true }
                    }.disabled(busy)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() }
                    else { Button(template == nil ? "Save" : "Create") { submit() }.disabled(!canSubmit) }
                }
            }
            .disabled(busy)
            .confirmationDialog("Discard this title?", isPresented: $discard, titleVisibility: .visible) {
                Button("Discard", role: .destructive) {
                    dismiss()
                    if editAfterDiscard, let template { workspace.open(template.id) }
                }
            }
            .alert(template == nil ? "Couldn’t save template" : "Couldn’t create page", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }.interactiveDismissDisabled(busy || !name.isEmpty)
        .holdsArrival(when: busy || !name.isEmpty)
        .presentationDragIndicator(.visible)
    }

    private var sources: [FfiPageNode] {
        let root = workspace.pages.first { $0.kind == .templates && $0.parentId == nil }
        return workspace.pages.filter { page in
            page.hasFile && page.kind == .page && (root == nil || page.parentId != root?.id)
                && (databaseID == nil || page.parentId == databaseID)
                && (query.isEmpty || page.title.localizedCaseInsensitiveContains(query))
        }
    }

    private func submit() {
        let id = newPageID()
        let now = Date.now
        var command: [String: Any] = ["id": id, "now": Int64(now.timeIntervalSince1970 * 1000)]
        if let template {
            command["type"] = "page.createFromTemplate"
            command["templateId"] = template.id
            command["parentId"] = template.databaseID as Any
            command["tzOffsetMinutes"] = TimeZone.current.secondsFromGMT(for: now) / 60
            if !name.isEmpty { command["title"] = name }
        } else if let sourceID {
            command["type"] = "page.saveAsTemplate"
            command["pageId"] = sourceID
            command["templateFor"] = databaseID
        } else {
            command["type"] = "page.createTemplate"
            command["templateFor"] = databaseID
            command["title"] = name
        }
        busy = true
        Task {
            defer { busy = false }
            do {
                _ = try await workspace.perform { try $0.apply([command]) }
                Feedback.success()
                dismiss()
                workspace.refresh()
                workspace.open(id)
            } catch { failure = error.localizedDescription }
        }
    }
}
