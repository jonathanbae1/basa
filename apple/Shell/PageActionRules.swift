import Foundation

// New in Basa: the pure rules behind the page actions, kept apart from the views and the store so
// that each can be tested on its own: when a page New page made is trashed on leaving, where a favorite lands when it
// is dragged, and which pages Move To… offers.

// MARK: - A page New page made, never written to

/// The conditions, all of which must hold for a page to go to the Trash when it is left. They are read from
/// the core's bytes after the page's leave succeeded, so a pending title, property or child creation has settled and
/// keeps the page.
enum UnusedNewPage {
    /// The title New page gives a page.
    static let defaultTitle = "Untitled"
    /// The only frontmatter keys a page nothing was written to carries: the core's `id:` and `order:`, and the `title:` that
    /// `page.create` writes when the file name differs from the title (`Untitled 2.md`). `shouldTrash` requires the title the
    /// core reads to be the default, so a `title:` key here can only hold the default.
    static let bareKeys: Set<String> = ["id", "order", "title"]

    /// What is known about the page at the moment its leave succeeded.
    struct Facts: Equatable {
        var kind: PageKind
        /// The kind of the page's parent, `nil` for a top-level page; a row of a database has a database parent.
        var parentKind: PageKind?
        var childCount: Int
        /// The title the core reads now.
        var title: String
        /// The page file's text, as the core read it.
        var fileText: String
    }

    /// True when the page is a plain page that is not a row of a database, has no children, its title is still the default,
    /// its frontmatter has no keys beyond `id` and `order`, and its body is empty. A file whose frontmatter cannot be read
    /// as a closed block keeps the page.
    static func shouldTrash(_ facts: Facts) -> Bool {
        guard facts.kind == .page, facts.parentKind != .database, facts.childCount == 0,
              facts.title == defaultTitle,
              let parts = split(facts.fileText)
        else { return false }
        return parts.keys.allSatisfy(bareKeys.contains) && parts.body.allSatisfy(\.isWhitespace)
    }

    /// The top-level keys of the frontmatter and the body after it. A text with no frontmatter has no keys; a block that
    /// is never closed returns `nil`. A line that is not a plain `key:` at column 0 (a comment, a line without a colon) is
    /// reported as a key of its own text, so it is never mistaken for `id` or `order`.
    static func split(_ text: String) -> (keys: [String], body: String)? {
        var lines = text.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
        if lines.first == "\u{FEFF}---" { lines[0] = "---" }
        guard lines.first.map(isFence) == true else { return ([], text) }
        guard let close = lines.dropFirst().firstIndex(where: isFence) else { return nil }
        var keys: [String] = []
        for line in lines[1..<close] {
            guard let first = line.first, !first.isWhitespace, first != "-" else { continue }
            guard first != "#", let colon = line.firstIndex(of: ":") else {
                keys.append(String(line))
                continue
            }
            keys.append(unquoted(line[..<colon]))
        }
        return (keys, lines[(close + 1)...].joined(separator: "\n"))
    }

    private static func isFence(_ line: Substring) -> Bool {
        line.hasPrefix("---") && line.dropFirst(3).allSatisfy { $0 == " " || $0 == "\t" }
    }

    private static func unquoted(_ key: Substring) -> String {
        let trimmed = key.trimmingCharacters(in: .whitespaces)
        guard trimmed.count >= 2, let quote = trimmed.first, quote == "\"" || quote == "'", trimmed.last == quote else {
            return trimmed
        }
        return String(trimmed.dropFirst().dropLast())
    }
}

// MARK: - Dragging a favorite

enum FavoriteOrder {
    /// The index a dragged favorite is sent to when it is dropped on `target`: the position `target` has now, so a favorite
    /// dragged down lands where the target was and one dragged up lands before it. `nil` when either is not a favorite or
    /// they are the same page.
    static func dropIndex(moving: PageID, onto target: PageID, in order: [PageID]) -> Int? {
        guard moving != target, order.contains(moving) else { return nil }
        return order.firstIndex(of: target)
    }
}

// MARK: - Move To…

enum MoveTargets {
    /// `id` and every page below it in `tree`.
    static func subtree(of id: PageID, in tree: PageTree) -> Set<PageID> {
        var found: Set<PageID> = [id]
        var pending = [id]
        while let next = pending.popLast() {
            for child in tree.children(of: next) where found.insert(child.id).inserted { pending.append(child.id) }
        }
        return found
    }

    /// The pages page `moving` can be moved under, in tree order: every page except itself and its subtree, filtered by the
    /// query (a substring of the title, ignoring case and diacritics; an empty query keeps every page). The core refuses a
    /// database, or a row of one, as the new parent, and the sheet shows its message.
    static func candidates(in tree: PageTree, moving: PageID, query: String) -> [PageNode] {
        let excluded = subtree(of: moving, in: tree)
        let needle = fold(query)
        return tree.nodes.filter { node in
            !excluded.contains(node.id) && (needle.isEmpty || fold(node.title).contains(needle))
        }
    }

    /// Whether the "Top level" row belongs in the list: always for an empty query, otherwise when it matches.
    static func offersTopLevel(query: String, label: String = String(localized: "Top level")) -> Bool {
        let needle = fold(query)
        return needle.isEmpty || fold(label).contains(needle)
    }

    private static func fold(_ text: String) -> String {
        text.trimmingCharacters(in: .whitespacesAndNewlines)
            .folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
    }
}
