import Foundation

// New in Basa: Markdown files from outside the vault, brought in as pages. They arrive two ways: dropped on the sidebar
// (`SidebarDropDelegate`, `SidebarFilesDropDelegate`: onto a page row they become its subpages, elsewhere top-level pages)
// and opened with Basa from Finder (`AppState.openDocuments`). Both end in `PageActions.importMarkdown`, which sends one
// `page.createFromFolder` with `literal` for each file (`PageCommands.importMarkdown`), so the vault's write path names the
// file, keeps the frontmatter and numbers a name that is taken. A file's relative links to images or other files are not
// followed: the text is imported as it is.

/// What a file imported as a page needs to know before it is sent: whether it is Markdown, the name it gives the page and its text.
enum MarkdownImport {
    /// The file extensions of Markdown files (the document type the app declares in its Info.plist names the same two).
    static let fileExtensions: Set<String> = ["md", "markdown"]

    static func isMarkdown(_ url: URL) -> Bool {
        url.isFileURL && fileExtensions.contains(url.pathExtension.lowercased())
    }

    /// The Markdown files among `urls`, in order and each once. Other files and folders are left out.
    static func markdownFiles(in urls: [URL]) -> [URL] {
        var seen: Set<String> = []
        return urls.filter { url in
            guard isMarkdown(url), !isDirectory(url) else { return false }
            return seen.insert(url.standardizedFileURL.path).inserted
        }
    }

    /// Where a Markdown file the system asks to open stands against the open vault.
    enum Location: Equatable {
        /// A page of the vault: its file is `url`.
        case page(PageID)
        /// Not in the vault's folder, or no vault is open: the file is imported as a copy.
        case outside
        /// In the vault's folder but not a page of it (a hidden folder, the trash, a file the index skips). Importing it would
        /// copy a file the vault already holds.
        case notAPage
    }

    static func locate(_ url: URL, vaultRoot: URL?, tree: PageTree) -> Location {
        guard let vaultRoot else { return .outside }
        let root = vaultRoot.resolvingSymlinksInPath().standardizedFileURL.path
        let path = url.resolvingSymlinksInPath().standardizedFileURL.path
        guard path.hasPrefix(root + "/") else { return .outside }
        let relative = String(path.dropFirst(root.count + 1))
        let files = tree.nodes.filter(\.hasFile)
        // the file system of a vault is usually not case-sensitive, and an accent can be composed either way
        func folded(_ text: String) -> String {
            text.precomposedStringWithCanonicalMapping.folding(options: .caseInsensitive, locale: nil)
        }
        let match = files.first { $0.path == relative } ?? files.first { folded($0.path) == folded(relative) }
        return match.map { .page($0.id) } ?? .notAPage
    }

    private static func isDirectory(_ url: URL) -> Bool {
        (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true
    }

    /// The path the one file of the starter gets: the file's name without its extension and with `.md`, which the core takes
    /// as a page file of a starter (no folder, no leading dot, no backslash or control character). The core titles the page
    /// by this name unless the text has a `title:` of its own.
    static func starterPath(forStem stem: String) -> String {
        let cleaned = String(stem.unicodeScalars.map { scalar -> Character in
            scalar == "/" || scalar == "\\" || CharacterSet.controlCharacters.contains(scalar) ? "-" : Character(scalar)
        })
        let trimmed = cleaned.trimmingCharacters(in: .whitespacesAndNewlines).drop { $0 == "." }
        return (trimmed.isEmpty ? "Untitled" : String(trimmed)) + ".md"
    }

    /// The text of a Markdown file, read off the main thread.
    static func readText(of url: URL) async throws -> String {
        try await Task.detached(priority: .userInitiated) {
            let data = try Data(contentsOf: url)
            guard let text = String(data: data, encoding: .utf8) else { throw ImportError.notText(name: url.lastPathComponent) }
            return text
        }.value
    }

    /// The file URLs the items of a drop carry, in order. Items that are not files, and files that cannot be reached, are
    /// left out.
    static func fileURLs(of providers: [NSItemProvider]) async -> [URL] {
        var urls: [URL] = []
        for provider in providers where provider.canLoadObject(ofClass: URL.self) {
            let url: URL? = await withCheckedContinuation { continuation in
                _ = provider.loadObject(ofClass: URL.self) { url, _ in continuation.resume(returning: url) }
            }
            if let url, url.isFileURL { urls.append(url) }
        }
        return urls
    }

    enum ImportError: LocalizedError {
        case notText(name: String)

        var errorDescription: String? {
            switch self {
            case .notText(let name): String(localized: "“\(name)” is not a text file that Basa can read.")
            }
        }
    }
}

extension PageActions {
    /// Imports the Markdown files among `urls` as pages under `parent` (`nil`: the top level), one after the other so that
    /// names which collide are numbered in order. A file that cannot be imported does not stop the others; each failure
    /// shows in the alert of the page actions. Returns the ids of the pages made, in order.
    @discardableResult
    func importMarkdown(_ urls: [URL], under parent: PageID?) async -> [PageID] {
        var made: [PageID] = []
        var problems: [String] = []
        for url in MarkdownImport.markdownFiles(in: urls) {
            do {
                let text = try await MarkdownImport.readText(of: url)
                made.append(try await commands.importMarkdown(text, named: url.deletingPathExtension().lastPathComponent, under: parent))
            } catch let saved as SavedSubpageWithoutLink {
                made.append(saved.id)
                problems.append(saved.localizedDescription)
            } catch {
                let name = url.lastPathComponent
                let reason = Self.message(for: error)
                problems.append(String(localized: "“\(name)” could not be imported: \(reason)"))
            }
        }
        if !problems.isEmpty { failure = problems.joined(separator: "\n") }
        return made
    }

    /// Files dropped on the sidebar: each Markdown file becomes a page under `parent` and opens in its own tab.
    func importDropped(_ providers: [NSItemProvider], under parent: PageID?) async {
        let urls = await MarkdownImport.fileURLs(of: providers)
        for page in await importMarkdown(urls, under: parent) {
            tabs.newTab(.page(page))
        }
    }
}
