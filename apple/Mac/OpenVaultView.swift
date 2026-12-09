import AppKit
import SwiftUI

/// The first-run welcome: the app icon, the name, one line on what a vault is, the "Open Vault…" and "New Vault…" buttons, the button
/// that opens the remembered vault again, and the last error.
///
/// Accessibility identifiers: `openvault.view`, `openvault.choose`, `openvault.new`, `openvault.reopen`, `openvault.lastPath`,
/// `openvault.error`.
struct OpenVaultView: View {
    var model: OpenVaultModel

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

#Preview("Open vault") {
    OpenVaultView(
        model: OpenVaultModel(
            picker: FixedFolderPicker(url: nil),
            opener: { _ in FakeVaultStore() },
            recentVaults: RecentVaultsStore(defaults: UserDefaults(suiteName: "basa.preview") ?? .standard)
        )
    )
    .frame(width: 320)
}
