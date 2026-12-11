import SwiftUI

// New in Basa: the Templates route, the gallery. "In this vault" lists the templates under the vault's
// Templates page (a template of a database is listed under that database), "Starters" the pages and databases the app ships,
// by category. A card opens the template picker (`TemplatePickerView`) on that template: a large sheet that draws it read-only,
// as the editor does; "Use this template" there makes the page, database or row and shows it.
//
// The screen is under the shared header ("Edit templates" is its icon), and the two sections are card grids whose
// card shows Use while the pointer is on it. Use makes the page where the gallery was opened for (`AppState.useGalleryChoice`)
// without the preview; the card itself opens the preview. The first read of the vault's templates shows `ScreenSkeleton`.
//
// Accessibility identifiers: `templates.view`, `templates.header`, `templates.count`, `templates.empty`, `templates.error`,
// `templates.edit`, `templates.card.<pageID>`, `templates.use.card.<pageID>`, `templates.starter.<name>`,
// `templates.use.starter.<name>`; the picker's are in TemplatePickerView.swift.

struct TemplatesView: View {
    var state: AppState
    var models: ShellModels
    @State private var picker: TemplatePickerModel

    private static let columnWidth: CGFloat = 960

    init(state: AppState, models: ShellModels) {
        self.state = state
        self.models = models
        _picker = State(initialValue: TemplatePickerModel(
            templates: models.templates, store: models.store, onUse: { [weak state] in state?.useGalleryChoice($0) }
        ))
    }

    var body: some View {
        let model = models.templates
        Group {
            if model.isLoaded {
                VStack(spacing: 0) {
                    ScreenHeader(
                        title: String(localized: "Templates"), systemImage: Route.templates.systemImage,
                        count: model.index.all.isEmpty ? nil : model.index.all.count, identifier: "templates"
                    ) {
                        if let page = model.index.templatesPage {
                            ScreenIconButton(title: String(localized: "Edit templates"), systemImage: "square.and.pencil", identifier: "templates.edit") {
                                state.tabs.open(page)
                            }
                        }
                    }
                    .frame(maxWidth: Self.columnWidth)
                    .padding(.horizontal, 28)
                    .padding(.top, 20)
                    .padding(.bottom, 12)
                    ScrollView {
                        VStack(alignment: .leading, spacing: 28) {
                            if let message = model.errorMessage {
                                Text(message)
                                    .font(.caption)
                                    .foregroundStyle(.red)
                                    .accessibilityIdentifier("templates.error")
                            }
                            vaultSection(model)
                            startersSection(model)
                        }
                        .frame(maxWidth: Self.columnWidth, alignment: .leading)
                        .padding(.horizontal, 28)
                        .padding(.bottom, 24)
                        .frame(maxWidth: .infinity)
                    }
                }
            } else {
                ScreenSkeleton()
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("templates.view")
        .task {
            // the editor of the picker loads while the gallery is read
            picker.prepare()
            await model.reload()
        }
        .onDisappear { Task { await picker.shutdown() } }
        // `use` and `reload` clear the selection too, so the picker follows the model, not only its own clicks
        .onChange(of: model.selection) { picker.refresh() }
        .sheet(isPresented: Binding(get: { model.selection != nil }, set: { if !$0 { picker.select(nil) } })) {
            TemplatePickerView(picker: picker)
        }
    }

    @ViewBuilder private func vaultSection(_ model: TemplatesModel) -> some View {
        section(String(localized: "In this vault")) {
            if model.index.all.isEmpty {
                CollectionEmptyState(
                    systemImage: Route.templates.systemImage,
                    message: String(localized: "No templates yet. Choose Save as Template in a page's menu, or start from a starter below.")
                )
                .accessibilityIdentifier("templates.empty")
            } else {
                VStack(alignment: .leading, spacing: 20) {
                    if !model.index.pageTemplates.isEmpty {
                        grid(model.index.pageTemplates.map { card(for: $0, in: model, isDefault: false) })
                    }
                    ForEach(model.index.databases) { group in
                        VStack(alignment: .leading, spacing: 8) {
                            HStack(spacing: 6) {
                                PageRefIcon(icon: group.icon)
                                Text("Rows of \(group.title.isEmpty ? "Untitled" : group.title)")
                                    .font(.system(size: 13, weight: .medium))
                            }
                            grid(group.templates.map { card(for: $0, in: model, isDefault: $0.id == group.defaultTemplate) })
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private func startersSection(_ model: TemplatesModel) -> some View {
        section(String(localized: "Starters")) {
            VStack(alignment: .leading, spacing: 20) {
                ForEach(StarterCategories.groups(model.starters), id: \.category) { group in
                    VStack(alignment: .leading, spacing: 8) {
                        Text(group.category)
                            .font(.system(size: 13, weight: .medium))
                        grid(group.starters.map { starter in
                            TemplateCard(
                                icon: starter.icon, title: starter.title, summary: starter.summary,
                                badge: starter.isDatabase ? String(localized: "Database") : String(localized: "Page"), identifier: "templates.starter.\(starter.id)",
                                useIdentifier: "templates.use.starter.\(starter.id)",
                                action: { picker.select(.starter(starter.id)) },
                                use: { state.useGalleryChoice(.starter(starter.id)) }
                            )
                        })
                    }
                }
            }
        }
    }

    private func card(for template: VaultTemplate, in model: TemplatesModel, isDefault: Bool) -> TemplateCard {
        TemplateCard(
            icon: template.icon, title: template.displayTitle,
            summary: template.summary.isEmpty ? String(localized: "Empty template") : template.summary,
            badge: isDefault ? String(localized: "Default") : (template.isDatabase ? String(localized: "Database") : nil), identifier: "templates.card.\(template.id)",
            useIdentifier: "templates.use.card.\(template.id)",
            action: { picker.select(.vault(template.id)) },
            use: { state.useGalleryChoice(.vault(template.id)) }
        )
    }

    private func grid(_ cards: [TemplateCard]) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 200, maximum: 320), spacing: 12)], spacing: 12) {
            ForEach(cards) { $0 }
        }
    }

    private func section(_ title: String, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
            content()
        }
    }
}

/// A template or a starter as a card: its icon, its title, a badge, and the first line of what it holds. While the pointer is
/// on it the badge gives way to Use; the card itself opens the preview.
private struct TemplateCard: View, Identifiable {
    var icon: String?
    var title: String
    var summary: String
    var badge: String?
    var identifier: String
    var useIdentifier: String
    /// Opens the preview.
    var action: () -> Void
    /// Makes the page, database or row without the preview.
    var use: () -> Void

    var id: String { identifier }

    @Environment(\.vaultAccent) private var accent
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered = false
    @FocusState private var useFocused: Bool

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Button(action: action) {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        PageRefIcon(icon: icon, width: 28)
                            .font(.title2)
                        Spacer(minLength: 0)
                        if let badge, !hovered {
                            Text(badge)
                                .font(.caption2.weight(.medium))
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Color.primary.opacity(0.06), in: Capsule())
                        }
                    }
                    Text(title)
                        .font(.system(size: 13, weight: .medium))
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)
                    Text(summary)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(3)
                        .multilineTextAlignment(.leading)
                    Spacer(minLength: 0)
                }
                .padding(12)
                .frame(maxWidth: .infinity, minHeight: 124, alignment: .topLeading)
                .background(Color.primary.opacity(hovered ? 0.07 : 0.04), in: RoundedRectangle(cornerRadius: 10))
                .overlay(
                    RoundedRectangle(cornerRadius: 10)
                        .strokeBorder(hovered ? accent.opacity(0.55) : Color.primary.opacity(0.08))
                )
                .contentShape(RoundedRectangle(cornerRadius: 10))
            }
            .ringButton(cornerRadius: CardRadius.card)
            .accessibilityLabel(title)
            .accessibilityIdentifier(identifier)
            Button(action: use) {
                Text("Use")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 3)
                    .background(accent, in: Capsule())
            }
            .ringButton(cornerRadius: 12)
            .padding(10)
            .opacity(hovered || useFocused ? 1 : 0)
            .allowsHitTesting(hovered)
            .focused($useFocused)
            .help("Make a page from “\(title)” now")
            .accessibilityLabel("Use \(title)")
            .accessibilityIdentifier(useIdentifier)
        }
        .onHover { hovered = $0 }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: hovered)
    }
}
