import Foundation
import SwiftUI

// New in Basa: opening a vault folder. The folder picker is a protocol; the Mac implementation
// (an `NSOpenPanel`) lives in apple/Mac and is written with the Mac app target. The vaults that opened are kept
// in UserDefaults, newest first. The model that uses both is `OpenVaultModel` in ShellModels.swift. A new vault is a new
// (or empty) folder: `NewVaultFolder` makes it, and opening it writes nothing more into it (FORMAT ST-4).

/// Asks the user for a vault folder. Returns `nil` when they cancel.
protocol VaultFolderPicking {
    @MainActor func pickFolder() async -> URL?
    /// Asks where a new vault goes and what its folder is called: the folder's URL, which need not exist yet. `nil` when they
    /// cancel, and on a platform that makes no vaults.
    @MainActor func pickNewVaultFolder() async -> URL?
}

/// A picker that returns a fixed answer, for previews and tests.
struct FixedFolderPicker: VaultFolderPicking {
    var url: URL?
    var newVaultURL: URL?

    @MainActor func pickFolder() async -> URL? { url }
    @MainActor func pickNewVaultFolder() async -> URL? { newVaultURL }
}

/// What a new vault's folder may be: one that does not exist yet (it is made), or an empty one. Anything else already holds
/// something of the user's, and Open Vault… is the way to use it.
enum NewVaultFolder {
    enum Refusal: LocalizedError, Equatable {
        case notEmpty(name: String)
        case isFile(name: String)
        case parentMissing(path: String)
        case invalidName

        var errorDescription: String? {
            switch self {
            case .notEmpty(let name):
                String(localized: "The folder “\(name)” is not empty, so it cannot be a new vault. Choose a new or empty folder, or use Open Vault… to open the pages it holds.")
            case .isFile(let name):
                String(localized: "“\(name)” is a file, not a folder. Choose another name for the new vault.")
            case .parentMissing(let path):
                String(localized: "The folder \(path) does not exist, so the new vault cannot be made in it.")
            case .invalidName:
                String(localized: "Name the new vault with a folder name: not empty, and without a slash or a colon.")
            }
        }
    }

    /// Throws what is wrong with `url` as a new vault's folder; makes nothing.
    static func check(_ url: URL, fileManager: FileManager = .default) throws {
        let name = url.lastPathComponent
        guard !name.isEmpty, name != ".", name != "..", !name.contains(":"), !name.contains("/") else { throw Refusal.invalidName }
        var isDirectory: ObjCBool = false
        if fileManager.fileExists(atPath: url.path, isDirectory: &isDirectory) {
            guard isDirectory.boolValue else { throw Refusal.isFile(name: name) }
            // Finder leaves `.DS_Store` in a folder it has shown: that alone is still an empty folder
            let entries = try fileManager.contentsOfDirectory(atPath: url.path).filter { $0 != ".DS_Store" }
            guard entries.isEmpty else { throw Refusal.notEmpty(name: name) }
        } else {
            let parent = url.deletingLastPathComponent().path
            var parentIsDirectory: ObjCBool = false
            guard fileManager.fileExists(atPath: parent, isDirectory: &parentIsDirectory), parentIsDirectory.boolValue else {
                throw Refusal.parentMissing(path: parent)
            }
        }
    }

    /// Makes the folder when it does not exist (after `check`). Returns whether it made it, so that a vault that then fails to
    /// open can take its empty folder away again.
    static func prepare(_ url: URL, fileManager: FileManager = .default) throws -> Bool {
        try check(url, fileManager: fileManager)
        guard !fileManager.fileExists(atPath: url.path) else { return false }
        try fileManager.createDirectory(at: url, withIntermediateDirectories: false)
        return true
    }
}

/// A vault of the vault menu's list: its folder, its name, and, when another vault in the list has the same name, where it
/// is.
struct RecentVaultItem: Identifiable, Equatable {
    let path: String
    let name: String
    /// The vault's parent folder with the home folder written `~`; set only for a name that more than one vault has.
    let location: String?

    var id: String { path }
    var title: String { location.map { "\(name) (\($0))" } ?? name }

    /// The items for `paths`, in order. A name that another of `paths` or the open vault (`current`) also has gets its
    /// location.
    static func items(_ paths: [String], alongside current: String? = nil, home: String = NSHomeDirectory()) -> [RecentVaultItem] {
        func name(_ path: String) -> String { URL(fileURLWithPath: path).lastPathComponent }
        var counts: [String: Int] = [:]
        for path in paths + (current.map { [$0] } ?? []) { counts[name(path), default: 0] += 1 }
        return paths.map { path in
            let repeated = counts[name(path), default: 0] > 1
            return RecentVaultItem(path: path, name: name(path), location: repeated ? abbreviatedParent(of: path, home: home) : nil)
        }
    }

    static func abbreviatedParent(of path: String, home: String) -> String {
        let parent = (path as NSString).deletingLastPathComponent
        if parent == home { return "~" }
        if parent.hasPrefix(home + "/") { return "~" + parent.dropFirst(home.count) }
        return parent
    }
}

/// The vaults that opened, newest first, in UserDefaults: paths only, not security-scoped bookmarks. The first is the
/// one the welcome window offers to reopen; the vault menu of the sidebar header lists them all.
struct RecentVaultsStore {
    static let defaultKey = "basa.recentVaultPaths"
    static let limit = 8

    private let defaults: UserDefaults
    private let key: String

    init(defaults: UserDefaults = .standard, key: String = RecentVaultsStore.defaultKey) {
        self.defaults = defaults
        self.key = key
    }

    init(launch: ShellLaunch, key: String = RecentVaultsStore.defaultKey) {
        self.init(defaults: Self.defaults(for: launch), key: key)
    }

    /// The defaults a launch keeps its vault settings in: the user's, except a probe, capture or test launch, which
    /// uses one fixed suite (a suite per launch would leave a preferences file behind each time).
    static func defaults(for launch: ShellLaunch) -> UserDefaults {
        launch.isolatesVaultRecents ? UserDefaults(suiteName: "dev.basa.mac.probe")! : .standard
    }

    var paths: [String] {
        (defaults.stringArray(forKey: key) ?? []).filter { !$0.isEmpty }
    }

    /// Puts `path` first, without a second entry for it, and keeps the newest `limit`.
    func remember(_ path: String) {
        let rest = paths.filter { $0 != path }
        defaults.set(Array(([path] + rest).prefix(Self.limit)), forKey: key)
    }

    func forget(_ path: String) {
        defaults.set(paths.filter { $0 != path }, forKey: key)
    }

    /// Forgets the vaults whose folder is gone and returns them.
    @discardableResult
    func prune(isFolder: (String) -> Bool = RecentVaultsStore.isFolder) -> [String] {
        let all = paths
        let gone = all.filter { !isFolder($0) }
        if !gone.isEmpty { defaults.set(all.filter { !gone.contains($0) }, forKey: key) }
        return gone
    }

    static func isFolder(_ path: String) -> Bool {
        var isDirectory: ObjCBool = false
        return FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory) && isDirectory.boolValue
    }
}
