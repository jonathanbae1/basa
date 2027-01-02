import SwiftUI
import UniformTypeIdentifiers

/// Settings > Color theme: Default, the bundled themes by palette, and the ones imported on this iPhone.
struct ThemeSettings: View {
    @Environment(Workspace.self) private var workspace
    @State private var importing = false
    @State private var warnings: [String] = []
    @State private var failure: String?
    @State private var removing: ColorTheme?

    private var themes: ThemeStore { .shared }

    var body: some View {
        CanvasForm {
            Section {
                row(nil)
            } footer: { Text("A theme sets the appearance it was made for. It is a setting of this iPhone, not of a workspace.") }
            ForEach(families, id: \.name) { family in
                Section(family.name) { ForEach(family.themes) { row($0) } }
            }
            if !themes.imported.isEmpty {
                Section("Imported") {
                    ForEach(themes.imported) { theme in
                        row(theme)
                            .swipeActions { Button("Remove", role: .destructive) { removing = theme } }
                            .contextMenu { Button("Remove theme", systemImage: "trash", role: .destructive) { removing = theme } }
                    }
                }
            }
            Section {
                Button("Import a theme…", systemImage: "square.and.arrow.down") { importing = true }
                    .accessibilityIdentifier("themes.import")
            } footer: {
                if !warnings.isEmpty {
                    Text("This theme was imported, but some text is hard to read: \(warnings.joined(separator: " · "))")
                } else if let problem = themes.failure {
                    Text(verbatim: problem)
                } else {
                    Text("A theme is a JSON file in Basa’s theme format.")
                }
            }
        }
        .navigationTitle("Color theme").navigationBarTitleDisplayMode(.inline)
        .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
            do { try load(result.get()) } catch { failure = error.localizedDescription }
        }
        .confirmationDialog("Remove this theme?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                            titleVisibility: .visible, presenting: removing) { theme in
            Button("Remove theme", role: .destructive) {
                do {
                    try themes.remove(theme.id)
                    warnings = []
                    workspace.preferencesChanged?()
                } catch { failure = error.localizedDescription }
            }
        } message: { Text(verbatim: $0.name) }
        .alert("Couldn’t use this theme", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
            Button("OK") { failure = nil }
        } message: { Text(verbatim: failure ?? "") }
    }

    private var families: [(name: String, themes: [ColorTheme])] {
        var result: [(name: String, themes: [ColorTheme])] = []
        for theme in themes.bundled {
            if result.last?.name == theme.family { result[result.count - 1].themes.append(theme) }
            else { result.append((theme.family, [theme])) }
        }
        return result
    }

    private func load(_ url: URL) throws {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        warnings = try themes.importTheme(Data(contentsOf: url))
        workspace.preferencesChanged?()
        Feedback.success()
    }

    private func row(_ theme: ColorTheme?) -> some View {
        let selected = themes.active?.id == theme?.id
        return Button {
            guard !selected else { return }
            Feedback.selection()
            warnings = []
            themes.select(theme?.id)
            workspace.preferencesChanged?()
        } label: {
            HStack(spacing: 12) {
                ThemeSwatch(theme: theme)
                if let theme { Text(verbatim: theme.name) } else { Text("Default") }
                Spacer(minLength: 4)
                if selected { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.basaAccent) }
            }.contentShape(Rectangle())
        }
        .foregroundStyle(.primary)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("themes.\(theme?.id ?? "default")")
    }
}

/// The page, sidebar and accent of a theme.
private struct ThemeSwatch: View {
    let theme: ColorTheme?

    var body: some View {
        HStack(spacing: 0) {
            color(theme?.shellColor("sidebar"), UIColor(resource: .sidebar)).frame(width: 12)
            ZStack {
                color(theme?.token("surface-page"), UIColor(resource: .canvas))
                Circle().fill(color(theme?.token("accent"), UIColor(named: "AccentColor") ?? .tintColor))
                    .frame(width: 12, height: 12)
            }
        }
        .frame(width: 44, height: 30)
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Color.primary.opacity(0.15), lineWidth: 0.5) }
        .accessibilityHidden(true)
    }

    private func color(_ value: UInt32?, _ fallback: UIColor) -> Color {
        Color(uiColor: value.map { UIColor(rgba: $0) } ?? fallback)
    }
}
