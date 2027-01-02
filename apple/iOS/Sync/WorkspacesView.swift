import SwiftUI
import UniformTypeIdentifiers

/// Settings > Workspaces: the open one, the others recently opened, and ways to add one.
struct WorkspacesView: View {
    @Environment(AppSession.self) private var app
    @State private var naming = false
    @State private var name = ""
    @State private var choosing = false
    @State private var failure: String?
    @State private var working = false

    var body: some View {
        CanvasForm {
            Section {
                ForEach(app.registry.recent) { entry in
                    row(entry)
                }
            } header: { Text("Recent workspaces") } footer: {
                Text("Removing a workspace from this list keeps its files.")
            }
            Section {
                Button("New workspace…", systemImage: "plus") { name = ""; naming = true }
                    .accessibilityIdentifier("workspaces.new")
                Button("Open a folder…", systemImage: "folder") { choosing = true }
                    .accessibilityIdentifier("workspaces.open")
            } footer: {
                Text("A new workspace is a folder in Basa’s Documents. Open a folder to use one from Files.")
            }
        }
        .disabled(working)
        .navigationTitle("Workspaces").navigationBarTitleDisplayMode(.inline)
        .alert("New workspace", isPresented: $naming) {
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Create") { run { try await app.createWorkspace(named: name) } }
                .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.folder]) { result in
            do {
                let url = try result.get()
                run { try await app.openFolder(url) }
            } catch { failure = error.localizedDescription }
        }
        .alert("Couldn’t open the workspace", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
            Button("OK") { failure = nil }
        } message: { Text(verbatim: failure ?? "") }
    }

    private func run(_ work: @escaping () async throws -> Void) {
        working = true
        Task {
            defer { working = false }
            do { try await work() } catch { failure = error.localizedDescription }
        }
    }

    static func name(of entry: WorkspaceEntry) -> String {
        if !entry.name.isEmpty { return entry.name }
        return entry.id == WorkspaceRegistry.defaultID ? String(localized: "Default workspace")
            : (entry.folder as NSString?)?.lastPathComponent ?? String(localized: "Workspace")
    }

    private func row(_ entry: WorkspaceEntry) -> some View {
        let current = entry.id == app.registry.current
        let removable = !current && entry.id != WorkspaceRegistry.defaultID
        return Button {
            guard !current else { return }
            Feedback.selection()
            run { await app.switchTo(entry.id) }
        } label: {
            HStack(spacing: 12) {
                SettingsIcon(entry.bookmark == nil ? "tray.full" : "folder")
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: Self.name(of: entry))
                    Text(verbatim: entry.folder.map { "Documents/\($0)" } ?? String(localized: "A folder in Files"))
                        .font(.footnote).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                }
                Spacer(minLength: 4)
                if current { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.basaAccent) }
            }.contentShape(Rectangle())
        }
        .foregroundStyle(.primary)
        .accessibilityAddTraits(current ? .isSelected : [])
        .swipeActions {
            if removable {
                Button("Remove from list", role: .destructive) { forget(entry.id) }
            }
        }
        .contextMenu {
            if removable {
                Button("Remove from list", systemImage: "minus.circle", role: .destructive) { forget(entry.id) }
            }
        }
    }

    private func forget(_ id: String) {
        do { try app.forgetWorkspace(id) } catch { failure = error.localizedDescription }
    }
}
