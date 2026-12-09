import Foundation

/// The iPhone's one vault: `Documents/Vault` in the app's container, made on the first launch and shown in the Files app.
/// iOS may move the container when the app is updated, so the vault is found by this place inside the container every
/// launch, never by an absolute path remembered from an earlier one.
struct ContainerVault: VaultFolderPicking {
    static let name = "Vault"

    static var url: URL {
        URL.documentsDirectory.appending(path: name, directoryHint: .isDirectory)
    }

    /// The vault's folder, made when it is missing. A folder that cannot be made is still returned, so that opening it
    /// fails and says why on the screen (a `nil` would read as a cancelled choice and show nothing).
    @MainActor func pickFolder() async -> URL? {
        do {
            try FileManager.default.createDirectory(at: Self.url, withIntermediateDirectories: true)
        } catch {
            NSLog("Basa: cannot make the vault folder %@: %@", Self.url.path, String(describing: error))
        }
        return Self.url
    }

    /// The iPhone has the one vault: there is no way to make another.
    @MainActor func pickNewVaultFolder() async -> URL? { nil }
}
