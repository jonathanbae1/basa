import AppKit

/// Asks for a vault folder with an `NSOpenPanel`, and for a new vault's place and name with an `NSSavePanel`. Returns `nil`
/// when the user cancels.
struct MacFolderPicker: VaultFolderPicking {
    @MainActor func pickFolder() async -> URL? {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.canCreateDirectories = false
        panel.title = "Open Vault"
        panel.message = "Choose the folder of your vault."
        panel.prompt = "Open"
        let response = await panel.begin()
        return response == .OK ? panel.url : nil
    }

    /// The panel has the name field and the folder choice, with New Folder for a parent that does not exist yet. A name the
    /// vault cannot have (`NewVaultFolder`) is answered inside the panel, which stays open.
    @MainActor func pickNewVaultFolder() async -> URL? {
        let panel = NSSavePanel()
        let delegate = NewVaultPanelDelegate()
        panel.delegate = delegate
        panel.title = "New Vault"
        panel.message = "Choose where the new vault goes, and name its folder."
        panel.prompt = "Create"
        panel.nameFieldLabel = "Vault Name:"
        panel.nameFieldStringValue = "Vault"
        panel.canCreateDirectories = true
        panel.showsTagField = false
        panel.allowedContentTypes = []
        panel.allowsOtherFileTypes = true
        let response = await panel.begin()
        withExtendedLifetime(delegate) {}
        return response == .OK ? panel.url : nil
    }
}

private final class NewVaultPanelDelegate: NSObject, NSOpenSavePanelDelegate {
    func panel(_ sender: Any, validate url: URL) throws {
        try NewVaultFolder.check(url)
    }
}
