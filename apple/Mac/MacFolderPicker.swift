import AppKit
import UniformTypeIdentifiers

/// Asks for a vault folder with an `NSOpenPanel`, and for a new vault's place and name with an `NSSavePanel`. Returns `nil`
/// when the user cancels.
struct MacFolderPicker: VaultFolderPicking {
    @MainActor func pickFolder() async -> URL? {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.canCreateDirectories = false
        panel.title = String(localized: "Open Vault")
        panel.message = String(localized: "Choose the folder of your vault.")
        panel.prompt = String(localized: "Open")
        let response = await panel.begin()
        return response == .OK ? panel.url : nil
    }

    /// The panel has the name field and the folder choice, with New Folder for a parent that does not exist yet. A name the
    /// vault cannot have (`NewVaultFolder`) is answered inside the panel, which stays open.
    @MainActor func pickNewVaultFolder() async -> URL? {
        await pickNewVaultFolder(requiresUnusedName: false)
    }

    @MainActor func pickNewVaultFolder(requiresUnusedName: Bool) async -> URL? {
        let panel = NSSavePanel()
        let delegate = NewVaultPanelDelegate(requiresUnusedName: requiresUnusedName)
        panel.delegate = delegate
        panel.title = String(localized: "New Vault")
        panel.message = requiresUnusedName
            ? String(localized: "Choose a location and a new folder name for the imported vault.")
            : String(localized: "Choose where the new vault goes, and name its folder.")
        panel.prompt = String(localized: "Create")
        panel.nameFieldLabel = String(localized: "Vault Name:")
        panel.nameFieldStringValue = "Vault"
        panel.canCreateDirectories = !requiresUnusedName
        panel.showsTagField = false
        panel.allowedContentTypes = []
        panel.allowsOtherFileTypes = true
        let response = await panel.begin()
        withExtendedLifetime(delegate) {}
        return response == .OK ? panel.url : nil
    }

    @MainActor func pickNotionExport() async -> URL? {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = true
        panel.allowsMultipleSelection = false
        panel.canCreateDirectories = false
        panel.allowedContentTypes = [.zip]
        panel.title = String(localized: "Choose Notion Export")
        panel.message = String(localized: "Choose the ZIP downloaded from Notion, or the folder it unzipped to.")
        panel.prompt = String(localized: "Choose Export")
        let response = await panel.begin()
        return response == .OK ? panel.url : nil
    }
}

private final class NewVaultPanelDelegate: NSObject, NSOpenSavePanelDelegate {
    let requiresUnusedName: Bool

    init(requiresUnusedName: Bool) {
        self.requiresUnusedName = requiresUnusedName
    }

    func panel(_ sender: Any, validate url: URL) throws {
        if requiresUnusedName, FileManager.default.fileExists(atPath: url.path) {
            throw VaultStoreError.writeRefused(
                message: String(localized: "“\(url.lastPathComponent)” already exists. Choose a new vault name.")
            )
        }
        try NewVaultFolder.check(url)
    }
}
