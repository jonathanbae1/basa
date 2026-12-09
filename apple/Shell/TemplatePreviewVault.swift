import Foundation

// New in Basa: a starter of the template gallery opened as a temporary vault, so that the preview can
// draw it as the editor draws any page. A starter is a folder in the app bundle (a root page, its rows or subpages, its row
// templates). The preview makes an empty temporary vault with its index state in a state directory of its own, so nothing of
// it reaches the user's state, vault list or tabs, and instantiates the starter in it with the same `page.createFromFolder`
// that "Use" sends. The copy therefore has what Use gives: placeholders such as `{{date-9}}` filled for the local day, the
// links between the starter's pages pointing at the copies, row templates under the vault's Templates page with their
// placeholders kept. The bundle is only read. Both directories are deleted when the preview closes or another template is
// chosen.

/// Opens a folder as a vault with its index state under `stateRoot`. The app opens the core's (`FFIVaultStore`); tests pass
/// a fake.
typealias PreviewStoreOpener = @Sendable (_ vault: URL, _ stateRoot: URL) async throws -> any VaultStore

/// A starter as a temporary vault. `close()` drops the store and deletes the directories; it can be called again.
@MainActor
final class PreviewVault {
    /// The prefix of the temporary directories, so that a leftover of a crashed run can be told apart.
    static let directoryPrefix = "basa-template-preview-"

    /// The directory that holds the copy and the state, deleted on `close()`.
    let directory: URL
    /// The temporary vault the starter was instantiated in.
    let vaultRoot: URL
    /// The state directory of the copy's index.
    let stateRoot: URL
    /// The page the preview shows first.
    let rootPage: PageID
    private(set) var store: (any VaultStore)?

    private init(directory: URL, vaultRoot: URL, stateRoot: URL, store: any VaultStore, rootPage: PageID) {
        self.directory = directory
        self.vaultRoot = vaultRoot
        self.stateRoot = stateRoot
        self.store = store
        self.rootPage = rootPage
    }

    var isOpen: Bool { store != nil }

    /// Makes an empty vault in a new directory under `parent`, opens it with `opener`, and instantiates the starter in it with
    /// `page.createFromFolder` (sent by the `PageCommands` that `commands` makes for the store, the app's own by default). Nothing is left behind when a
    /// step fails.
    /// - Parameters:
    ///   - folder: the starter's folder, `<name>/<name>.md` with its rows and templates; only read.
    ///   - name: the starter's name, the root page's file name without the extension.
    static func open(
        folder: URL, name: String, in parent: URL = FileManager.default.temporaryDirectory,
        commands: ((any VaultStore) -> PageCommands)? = nil, opener: PreviewStoreOpener
    ) async throws -> PreviewVault {
        let directory = parent.appendingPathComponent(directoryPrefix + UUID().uuidString, isDirectory: true)
        let vaultRoot = directory.appendingPathComponent("vault", isDirectory: true)
        let stateRoot = directory.appendingPathComponent("state", isDirectory: true)
        do {
            // the folder is read off the main actor: a starter is a few dozen small files
            let files = try await Task.detached(priority: .userInitiated) { () throws -> [StarterFile] in
                let files = try StarterLibrary.files(in: folder, named: name)
                try FileManager.default.createDirectory(at: stateRoot, withIntermediateDirectories: true)
                try FileManager.default.createDirectory(at: vaultRoot, withIntermediateDirectories: true)
                return files
            }.value
            let store = try await opener(vaultRoot, stateRoot)
            let root = try await (commands?(store) ?? PageCommands(store: store)).createFromFolder(files, under: nil)
            return PreviewVault(directory: directory, vaultRoot: vaultRoot, stateRoot: stateRoot, store: store, rootPage: root)
        } catch {
            try? FileManager.default.removeItem(at: directory)
            throw error
        }
    }

    /// Releases the store, then deletes the copy and its state.
    func close() async {
        store = nil
        let directory = directory
        await Task.detached(priority: .utility) { try? FileManager.default.removeItem(at: directory) }.value
    }
}
