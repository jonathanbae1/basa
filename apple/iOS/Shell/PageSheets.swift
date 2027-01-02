import SwiftUI
import UIKit

/// The sheets and questions of the page commands, attached once to the shell.
struct PageSheets: ViewModifier {
    @Environment(Workspace.self) private var workspace
    // An alert may clear its binding before its button runs: what it asks about is kept here, with the text it starts with.
    @State private var renaming = false
    @State private var naming = false
    @State private var confirming = false
    @State private var subject: String?
    @State private var trashing: [String] = []
    @State private var text = ""

    func body(content: Content) -> some View {
        @Bindable var workspace = workspace
        content
            .sheet(item: $workspace.pageSheet) { sheet in
                Group {
                    switch sheet {
                    case let .move(ids): MovePages(ids: ids)
                    case let .icon(id): IconPicker(current: workspace.page(id)?.icon) { workspace.setIcon(id, $0) }
                    case let .properties(id): PageProperties(pageID: id)
                    case let .backlinks(id): Backlinks(pageID: id)
                    case let .newFromTemplate(parent): TemplatePicker(purpose: .create(parent: parent))
                    case let .fill(id): TemplatePicker(purpose: .fill(id))
                    case let .share(items): ActivitySheet(items: items)
                    case .appearance: WorkspaceAppearance()
                    case .homeSections: HomeSections()
                    }
                }
                .presentationBackground(Color.basaCanvas)
            }
            .onChange(of: workspace.pagePrompt) { _, prompt in
                guard let prompt else { return }
                workspace.pagePrompt = nil
                switch prompt {
                case let .rename(id):
                    subject = id
                    text = workspace.page(id)?.title ?? ""
                    renaming = true
                case let .newFolder(parent):
                    subject = parent
                    text = ""
                    naming = true
                case let .trash(ids):
                    trashing = ids
                    confirming = true
                }
            }
            .alert("Rename page", isPresented: $renaming) {
                TextField("Title", text: $text).submitLabel(.done).accessibilityIdentifier("rename.title")
                Button("Cancel", role: .cancel) {}
                Button("Save") { if let subject { workspace.rename(subject, to: entered) } }
                    .keyboardShortcut(.defaultAction).disabled(entered.isEmpty).accessibilityIdentifier("rename.save")
            }
            .alert("New folder", isPresented: $naming) {
                TextField("Name", text: $text).submitLabel(.done).accessibilityIdentifier("folder.title")
                Button("Cancel", role: .cancel) {}
                Button("Create") { workspace.newFolder(title: entered, parent: subject) }
                    .keyboardShortcut(.defaultAction).disabled(entered.isEmpty).accessibilityIdentifier("folder.create")
            } message: { Text("A folder is a page that keeps other pages together.") }
            .confirmationDialog(trashTitle, isPresented: $confirming, titleVisibility: .visible) {
                Button("Move to Trash", role: .destructive) { workspace.trash(trashing) }.accessibilityIdentifier("trash.confirm")
            } message: { Text("You can restore them from Trash.") }
    }

    private var entered: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var trashTitle: String {
        trashing.count > 1 ? String(localized: "Move \(trashing.count) pages and their subpages to Trash?")
            : String(localized: "Move “\(trashing.first.map(workspace.title) ?? String(localized: "this page"))” and its subpages to Trash?")
    }
}

struct ActivitySheet: UIViewControllerRepresentable {
    let items: [Any]
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

/// A searchable list of pages to pick one from.
struct PagePicker: View {
    @Environment(Workspace.self) private var workspace
    @State private var query = ""
    let title: String
    var excluded: Set<String> = []
    let choose: (String) -> Void

    var body: some View {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let pages = workspace.pages.filter { !excluded.contains($0.id) && (term.isEmpty || $0.title.localizedStandardContains(term)) }
        CanvasList {
            ForEach(pages, id: \.id) { node in
                Button { choose(node.id) } label: {
                    HStack {
                        PageMark(icon: node.icon, kind: node.kind, isFolder: node.isFolder)
                        VStack(alignment: .leading) {
                            Text(node.title).foregroundStyle(.primary)
                            if !term.isEmpty, node.parentId != nil {
                                Text(node.path).font(.caption).foregroundStyle(.secondary).lineLimit(2).truncationMode(.head)
                            }
                        }
                    }.frame(minHeight: 44).padding(.leading, term.isEmpty ? CGFloat(min(node.depth, 4)) * 12 : 0)
                }
            }
        }
        .overlay { if pages.isEmpty { Text("No matching pages").foregroundStyle(.secondary) } }
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
        .searchable(text: $query, prompt: "Find a page")
    }
}

extension FfiPageNode {
    /// A canvas takes no subpages, and a page does not move into a database: it would become a row of its schema,
    /// which it could not leave again.
    var takesMovedPages: Bool { kind != .canvas && kind != .database }
}

/// Picks where pages go. The recorder also picks where notes will go, with no page to move yet.
struct MovePages: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    private let ids: [String]
    private let title: String?
    private let current: String??
    private let choose: ((String?) -> Void)?

    /// Moves `ids`, or hands the place to `choose`. `current` marks a place when there is no page to read it from.
    init(ids: [String], title: String? = nil, current: String?? = nil, choose: ((String?) -> Void)? = nil) {
        self.ids = ids
        self.title = title
        self.current = current
        self.choose = choose
    }

    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var destinations: [FfiPageNode] {
        var excludedDepth: UInt32?
        let filter = term, moving = Set(ids)
        // A folder goes into another folder, not under a note.
        let foldersOnly = workspace.pages.contains { moving.contains($0.id) && $0.isFolder }
        return workspace.pages.filter { node in
            if let depth = excludedDepth, node.depth > depth { return false }
            excludedDepth = nil
            if moving.contains(node.id) { excludedDepth = node.depth; return false }
            return node.takesMovedPages && (!foldersOnly || node.isFolder)
                && (filter.isEmpty || node.title.localizedStandardContains(filter))
        }
    }

    var body: some View {
        NavigationStack {
            // Pages from one place share a parent, which is then no destination.
            let parents = Set(ids.map { workspace.page($0)?.parentId })
            let parent = current ?? (parents.count == 1 ? parents.first : nil)
            let choices = destinations
            let searching = !term.isEmpty
            CanvasList {
                if !searching {
                    Button { move(nil) } label: {
                        HStack {
                            Label("Top level", systemImage: "house")
                            Spacer()
                            if parent == .some(nil) { Image(systemName: "checkmark") }
                        }.frame(minHeight: 44)
                    }.disabled(parent == .some(nil)).accessibilityIdentifier("move.root")
                }
                ForEach(choices, id: \.id) { node in
                    let here = parent == .some(node.id)
                    Button { move(node.id) } label: {
                        HStack {
                            PageMark(icon: node.icon, kind: node.kind, isFolder: node.isFolder)
                            VStack(alignment: .leading) {
                                Text(node.title).foregroundStyle(.primary)
                                if searching, node.parentId != nil {
                                    Text(node.path).font(.caption).foregroundStyle(.secondary).lineLimit(2).truncationMode(.head)
                                }
                            }
                            Spacer()
                            if here { Image(systemName: "checkmark") }
                        }.frame(minHeight: 44).padding(.leading, searching ? 0 : CGFloat(min(node.depth, 4)) * 12)
                    }.disabled(here).accessibilityIdentifier("move.page.\(node.id)")
                }
            }
            .overlay {
                if choices.isEmpty && searching { Text("No matching pages").foregroundStyle(.secondary) }
            }
            .scrollDismissesKeyboard(.interactively)
            .scrollEdgeEffectStyle(.soft, for: .all)
            .navigationTitle(title ?? (ids.count > 1 ? String(localized: "Move \(ids.count) pages to") : String(localized: "Move to")))
            .navigationBarTitleDisplayMode(.inline)
            .searchable(text: $query, prompt: "Find a parent page")
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
        .presentationBackground(Color.basaCanvas)
    }

    private func move(_ parent: String?) {
        dismiss()
        if let choose { choose(parent) } else { workspace.move(ids, to: parent) }
    }
}

extension Character {
    /// Drawn as an emoji: a digit or `#` is one only with its variation or keycap.
    var isEmoji: Bool {
        guard let first = unicodeScalars.first, first.properties.isEmoji else { return false }
        return first.properties.isEmojiPresentation || unicodeScalars.count > 1
    }
}

/// One emoji for a page or the workspace: a few to tap, or any from the emoji keyboard.
struct IconPicker: View {
    @Environment(\.dismiss) private var dismiss
    let current: String?
    let choose: (String?) -> Void

    private static let suggestions = Array("📄📝📓📚🗂📁📌⭐️❤️🔥💡🎯✅📅⏰📈💰🧾🏠🏢✈️🗺🍽🍎☕️🏃💪🧘🎵🎬🎮📷🎨🧪🔬💻⚙️🔧🔒🌱🌍☀️🌙🎁🎉👤👥💬📞📦🚀")

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    HStack(spacing: 12) {
                        Text(current?.isEmpty == false ? current! : "–").font(.largeTitle).frame(width: 56, height: 56)
                            .accessibilityLabel(current?.isEmpty == false ? Text("Current icon \(current!)") : Text("No icon"))
                        EmojiField(choose: pick).frame(height: 44).accessibilityIdentifier("icon.field")
                    }
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 44))], spacing: 6) {
                        ForEach(Self.suggestions, id: \.self) { emoji in
                            Button { pick(String(emoji)) } label: { Text(String(emoji)).font(.title).frame(width: 44, height: 44) }
                                .buttonStyle(.plain)
                        }
                    }
                }.padding(20)
            }
            .scrollDismissesKeyboard(.interactively)
            .canvasBackground()
            .navigationTitle("Icon").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                if current?.isEmpty == false {
                    ToolbarItem(placement: .destructiveAction) { Button("Remove", role: .destructive) { choose(nil); dismiss() } }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(Color.basaCanvas)
    }

    private func pick(_ emoji: String) {
        choose(emoji)
        dismiss()
    }
}

/// A field that opens the emoji keyboard and gives the first emoji typed.
private struct EmojiField: UIViewRepresentable {
    let choose: (String) -> Void

    final class Field: UITextField {
        override var textInputMode: UITextInputMode? { .activeInputModes.first { $0.primaryLanguage == "emoji" } ?? super.textInputMode }
        // Without an identifier the system restores the last keyboard instead of asking for the emoji one.
        override var textInputContextIdentifier: String? { "" }
    }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var choose: (String) -> Void
        init(_ choose: @escaping (String) -> Void) { self.choose = choose }

        func textField(_ field: UITextField, shouldChangeCharactersIn range: NSRange, replacementString string: String) -> Bool {
            if let emoji = string.first(where: \.isEmoji) { choose(String(emoji)) }
            return false
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(choose) }

    func makeUIView(context: Context) -> Field {
        let field = Field()
        field.placeholder = String(localized: "Type any emoji")
        field.borderStyle = .roundedRect
        field.font = .preferredFont(forTextStyle: .body)
        field.adjustsFontForContentSizeCategory = true
        field.delegate = context.coordinator
        return field
    }

    func updateUIView(_ field: Field, context: Context) { context.coordinator.choose = choose }
}

/// The pages that link to a page, and those that name it without a link.
private struct Backlinks: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    let pageID: String
    @State private var links: [FfiBacklink]?
    @State private var mentions: [FfiMention] = []
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            CanvasList {
                if let links {
                    Section("Linked from") {
                        if links.isEmpty { Text("No backlinks").foregroundStyle(.secondary) }
                        ForEach(links, id: \.sourceId) { link in
                            row(link.sourceId, title: link.title, icon: link.icon, texts: Array(link.contexts.prefix(3)))
                        }
                    }
                    if !mentions.isEmpty {
                        Section("Mentioned without a link") {
                            ForEach(mentions, id: \.sourceId) { row($0.sourceId, title: $0.title, icon: $0.icon, texts: [$0.snippet]) }
                        }
                    }
                }
            }
            .overlay {
                if let failure { ContentUnavailableView("Couldn’t read backlinks", systemImage: "link", description: Text(failure)) }
                else if links == nil { ProgressView() }
            }
            .navigationTitle("Backlinks").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
        .presentationBackground(Color.basaCanvas)
        .task(id: workspace.generation) {
            do {
                let (found, named) = try await workspace.perform { vault in
                    (try vault.backlinks(pageId: pageID), try vault.unlinkedMentions(pageId: pageID, limit: 100))
                }
                links = found
                mentions = named
                failure = nil
            } catch { failure = Workspace.message(for: error) }
        }
    }

    private func row(_ id: String, title: String, icon: String?, texts: [String]) -> some View {
        Button {
            dismiss()
            workspace.open(id)
        } label: {
            HStack(alignment: .top) {
                PageMark(icon: icon)
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).foregroundStyle(.primary)
                    ForEach(texts.enumerated(), id: \.offset) { Text($0.element).font(.footnote).foregroundStyle(.secondary).lineLimit(3) }
                }
            }.frame(minHeight: 44)
        }
    }
}

/// The vault's page templates and the app's starters, to make a page or to fill the open empty one.
private struct TemplatePicker: View {
    enum Purpose: Equatable { case create(parent: String?), fill(String) }

    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    let purpose: Purpose
    @State private var templates: [PersonalTemplate] = []
    @State private var starters: [Starter] = []
    @State private var busy = false
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            CanvasList {
                if !templates.isEmpty {
                    Section("Your templates") {
                        ForEach(templates) { template in
                            choice(template.page.title.isEmpty ? String(localized: "Untitled template") : template.page.title,
                                   detail: nil) { use(template) }
                        }
                    }
                }
                Section("Starters") {
                    ForEach(starters) { starter in choice(starter.id, detail: starter.summary) { use(starter) } }
                }
            }
            .disabled(busy)
            .overlay { if busy { ProgressView() } }
            .navigationTitle(purpose.title).navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(busy) } }
            .alert("Couldn’t use this template", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }
        .presentationBackground(Color.basaCanvas)
        .interactiveDismissDisabled(busy)
        .task {
            do {
                templates = try await workspace.perform { try PersonalTemplate.list(in: $0) }.filter { $0.databaseID == nil }
                starters = try await Task.detached { try Starter.catalog() }.value
            } catch { failure = Workspace.message(for: error) }
        }
    }

    private func choice(_ title: String, detail: String?, use: @escaping () -> Void) -> some View {
        Button(action: use) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title).foregroundStyle(.primary)
                if let detail { Text(detail).font(.footnote).foregroundStyle(.secondary) }
            }.frame(minHeight: 44)
        }.accessibilityIdentifier("templatePicker.\(title)")
    }

    private func use(_ template: PersonalTemplate) {
        run(fields: { ["templateId": template.id] }) { vault, parent in
            let id = newPageID()
            try vault.apply([VaultHandle.command("page.createFromTemplate", [
                "id": id, "templateId": template.id, "parentId": parent as Any,
                "tzOffsetMinutes": TimeZone.current.secondsFromGMT() / 60,
            ])])
            return id
        }
    }

    private func use(_ starter: Starter) {
        run(fields: starter.fields) { try starter.create(in: $0, parentID: $1) }
    }

    private func run(fields: @escaping () throws -> [String: Any], create: @escaping (VaultHandle, String?) throws -> String) {
        busy = true
        Task {
            defer { busy = false }
            do {
                switch purpose {
                case let .fill(id):
                    guard let fill = workspace.fillPage else { throw EditorError(String(localized: "Open the page before filling it.")) }
                    try await fill(id, try fields())
                    dismiss()
                case let .create(parent):
                    try await workspace.flushEditor?()
                    let id = try await workspace.perform { try create($0, parent) }
                    workspace.refresh()
                    dismiss()
                    workspace.open(id)
                }
                Feedback.success()
            } catch { failure = Workspace.message(for: error) }
        }
    }
}

private extension TemplatePicker.Purpose {
    var title: String {
        switch self {
        case .create: String(localized: "New from template")
        case .fill: String(localized: "Start with a template")
        }
    }
}

/// The name, icon and color every device shows for this workspace.
struct WorkspaceAppearance: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var icon: String?
    @State private var color: String?
    @State private var choosingIcon = false
    @State private var saving = false
    /// The settings as this form read them: what a save replaces.
    @State private var base: FfiWorkspaceSettings?
    @State private var failure: String?

    /// `base` with only what the person changed.
    private func edited(_ base: FfiWorkspaceSettings) -> FfiWorkspaceSettings {
        var next = base
        let title = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if !title.isEmpty, title != base.name { next.name = title }
        if icon != base.icon { next.icon = icon }
        if color != base.color { next.color = color }
        return next
    }

    private func read() {
        base = workspace.settings
        name = workspace.settings.name ?? ""
        icon = workspace.settings.icon
        color = workspace.settings.color
    }

    var body: some View {
        let changed = base.map { edited($0) != $0 } ?? false
        NavigationStack {
            CanvasForm {
                Section("Name") {
                    TextField("Basa", text: $name).accessibilityIdentifier("workspace.name")
                }
                Section("Icon") {
                    Button { choosingIcon = true } label: {
                        LabeledContent("Icon") { Text(verbatim: icon?.isEmpty == false ? icon! : String(localized: "Default")) }
                            .foregroundStyle(.primary)
                    }
                }
                Section("Color") {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 48))], spacing: 8) {
                        swatch("automatic", .secondary)
                        ForEach(WorkspaceAccent.allCases) { swatch($0.rawValue, $0.color) }
                    }.buttonStyle(.plain)
                }
                if let failure = workspace.settingsFailure { Text(failure).foregroundStyle(.red) }
            }
            .disabled(saving || workspace.settingsFailure != nil)
            .navigationTitle("Workspace").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(saving) }
                ToolbarItem(placement: .confirmationAction) { Button("Save", action: save).disabled(saving || !changed) }
            }
            .sheet(isPresented: $choosingIcon) { IconPicker(current: icon) { icon = $0 ?? "" } }
            .alert("Couldn’t save the workspace settings", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }
        .presentationBackground(Color.basaCanvas)
        .interactiveDismissDisabled(saving)
        .holdsArrival(when: saving || changed)
        .onAppear { if base == nil { read() } }
    }

    private func swatch(_ value: String, _ tint: Color) -> some View {
        let chosen = (color ?? "automatic") == value
        return Button { color = value } label: {
            Circle().fill(tint).frame(width: 32, height: 32)
                .overlay { if chosen { Image(systemName: "checkmark").font(.caption.bold()).foregroundStyle(.white) } }
                .frame(width: 48, height: 48).contentShape(Rectangle())
        }
        .accessibilityLabel(Text(verbatim: WorkspaceAccent(rawValue: value)?.title ?? String(localized: "Automatic")))
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }

    private func save() {
        guard let base else { return }
        let next = edited(base)
        saving = true
        Task {
            defer { saving = false }
            do {
                try await workspace.storeSettings(base, as: next)
                Feedback.success()
                dismiss()
            } catch {
                Feedback.error()
                failure = Workspace.message(for: error)
                // Another device's change won: show it, so that the next save is made knowing it.
                if workspace.settings != base { read() }
            }
        }
    }
}
