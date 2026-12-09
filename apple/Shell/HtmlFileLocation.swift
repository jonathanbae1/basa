import Foundation

// Paths of the vault's `.html` files, for the route and the viewer (Mac/HtmlFileView.swift).

/// Where an `.html` file of the vault is and what it is called, for the route and its viewer.
enum HtmlFileLocation {
    /// Whether `path` names an `.html` or `.htm` file below the vault root that the viewer may show: relative, without `.` or
    /// `..` parts, and not one of the vault's own files (a hidden folder, a note).
    static func isOpenable(_ path: String) -> Bool {
        let parts = path.split(separator: "/", omittingEmptySubsequences: false)
        guard let name = parts.last, !parts.contains(where: { $0.isEmpty || $0 == "." || $0 == ".." || $0.contains("\0") }) else { return false }
        return ["html", "htm"].contains((String(name) as NSString).pathExtension.lowercased()) && !BasaSchemeHandler.isVaultInternal(path)
    }

    /// The file on disk, or `nil` when `path` cannot be opened or the file is not there (a symlink that leaves the vault
    /// counts as not there).
    static func resolve(_ path: String, in vaultRoot: URL?) -> URL? {
        guard isOpenable(path), let vaultRoot else { return nil }
        return BasaSchemeHandler.safeFileURL(root: vaultRoot, relative: path)
    }

    /// The file name, which is what the tab and the window call the route.
    static func name(of path: String) -> String {
        String(path.split(separator: "/").last ?? Substring(path))
    }

    /// The vault-relative folder of the file; `""` for the vault itself.
    static func folder(of path: String) -> String {
        path.split(separator: "/").dropLast().joined(separator: "/")
    }
}
