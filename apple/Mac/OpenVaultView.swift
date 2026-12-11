import AppKit
import SwiftUI

/// The first-run welcome: the app icon, the name, one line on what a vault is, the "Open Vault…" and "New Vault…" buttons, the button
/// that opens the remembered vault again, and the last error.
///
/// Accessibility identifiers: `openvault.view`, `openvault.choose`, `openvault.new`, `openvault.importNotion`,
/// `openvault.reopen`, `openvault.lastPath`, `openvault.error`.
struct OpenVaultView: View {
    var model: OpenVaultModel
    var onImportNotion: () -> Void

    var body: some View {
        VStack(spacing: 8) {
            Image(nsImage: NSApplication.shared.applicationIconImage)
                .resizable()
                .frame(width: 96, height: 96)
                .accessibilityHidden(true)

            Text("Basa")
                .font(.largeTitle.weight(.semibold))
                .padding(.top, 4)

            Text("A vault is a folder of Markdown pages.")
                .foregroundStyle(.secondary)

            Button {
                Task { await model.chooseAndOpen() }
            } label: {
                Text("Open Vault…")
                    .frame(minWidth: 120)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("openvault.choose")
            .disabled(model.isOpening)
            .padding(.top, 20)

            Button("New Vault…") {
                Task {
                    guard let url = await model.pickNewVault() else { return }
                    await model.create(at: url)
                }
            }
            .controlSize(.large)
            .accessibilityIdentifier("openvault.new")
            .disabled(model.isOpening)

            Button("Import from Notion…", action: onImportNotion)
                .controlSize(.large)
                .accessibilityIdentifier("openvault.importNotion")
                .disabled(model.isOpening)

            if let last = model.lastPath {
                VStack(spacing: 2) {
                    Button("Reopen \(URL(fileURLWithPath: last).lastPathComponent)") {
                        Task { await model.reopenLast() }
                    }
                    .linkButtonStyle()
                    .accessibilityIdentifier("openvault.reopen")
                    .disabled(model.isOpening)

                    Text(last)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .accessibilityIdentifier("openvault.lastPath")
                }
                .padding(.top, 12)
            }

            if let message = model.errorMessage {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .multilineTextAlignment(.center)
                    .padding(.top, 8)
                    .accessibilityIdentifier("openvault.error")
            }
        }
        .frame(maxWidth: 360)
        .padding(32)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("openvault.view")
    }
}

struct NotionImportSheet: View {
    var model: OpenVaultModel
    @Environment(\.dismiss) private var dismiss
    @State private var source: URL?
    @State private var operation: Operation?
    @State private var problem: String?
    @State private var notes: [String]?

    private enum Operation {
        case choosingExport, choosingDestination, importing
    }

    private var busy: Bool { operation != nil }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let notes {
                Text("Vault created").font(.headline)
                ScrollView {
                    Text(notes.joined(separator: "\n\n"))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
                .frame(maxHeight: 160)
                .accessibilityIdentifier("notionImport.result")
                HStack {
                    Spacer()
                    Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
                }
            } else {
                exportInstructions
                HStack {
                    Button("Choose Export…") {
                        Task { await chooseExport() }
                    }
                    .accessibilityIdentifier("notionImport.choose")
                    if let source {
                        Text(source.lastPathComponent)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .accessibilityIdentifier("notionImport.source")
                    }
                }
                .disabled(busy)
                if let problem {
                    Text(problem)
                        .foregroundStyle(.red)
                        .textSelection(.enabled)
                        .accessibilityIdentifier("notionImport.error")
                }
                HStack {
                    if operation == .importing {
                        ProgressView("Importing…")
                            .controlSize(.small)
                            .accessibilityIdentifier("notionImport.progress")
                    }
                    Spacer()
                    Button("Cancel") { dismiss() }
                        .keyboardShortcut(.cancelAction)
                        .disabled(busy)
                        .accessibilityIdentifier("notionImport.cancel")
                    Button("Create Vault…") {
                        guard let source else { return }
                        Task { await createVault(from: source) }
                    }
                    .keyboardShortcut(.defaultAction)
                    .disabled(source == nil || busy)
                    .accessibilityIdentifier("notionImport.create")
                }
            }
        }
        .padding(24)
        .frame(width: 444)
        .interactiveDismissDisabled(busy)
        .onDisappear { operation = nil }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("notionImport.sheet")
    }

    private var exportInstructions: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Import from Notion").font(.headline)
            Text("In Notion, open the page and choose **••• → Export → Markdown & CSV**. Turn on **Include subpages** if you want them, then click **Export**.")
            Text("Choose the downloaded ZIP without unzipping it, or select the folder you already unzipped. Basa will create a new vault in a folder you name.")
                .foregroundStyle(.secondary)
            if let helpURL = URL(string: "https://www.notion.com/help/export-your-content") {
                Link("Notion export help", destination: helpURL)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func chooseExport() async {
        guard !busy else { return }
        operation = .choosingExport
        defer { operation = nil }
        guard let picked = await MacFolderPicker().pickNotionExport(), operation == .choosingExport else { return }
        source = picked
        problem = nil
    }

    private func createVault(from source: URL) async {
        guard !busy else { return }
        operation = .choosingDestination
        defer { operation = nil }
        guard let target = await MacFolderPicker().pickNewVaultFolder(requiresUnusedName: true),
              operation == .choosingDestination else { return }
        operation = .importing
        problem = nil
        do {
            var findings = try await FFIVaultStore.importNotion(source: source, target: target, activeVault: model.store?.vaultRoot)
            if !(await model.open(path: target.path)) {
                findings.insert(String(localized: "The imported vault is saved at \(target.path). Use Open Vault… to open it later."), at: 0)
                if let reason = model.errorMessage { findings.insert(reason, at: 1) }
            }
            if findings.isEmpty { dismiss() } else { notes = findings }
        } catch {
            problem = error.localizedDescription
        }
    }
}

#Preview("Open vault") {
    OpenVaultView(
        model: OpenVaultModel(
            picker: FixedFolderPicker(url: nil),
            opener: { _ in FakeVaultStore() },
            recentVaults: RecentVaultsStore(defaults: UserDefaults(suiteName: "basa.preview") ?? .standard)
        ),
        onImportNotion: {}
    )
    .frame(width: 320)
}
