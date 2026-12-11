import Foundation
import Observation

// New in Basa: the model of the template gallery. A template is a page under the vault's Templates
// page; one with a `templateFor` key belongs to that database and makes a row of it. The gallery also offers the starters
// the app ships as folders (`Resources/Starters/<name>/`: a root page, its sample rows or subpages, its row templates and a
// `starter.json` with the category, summary and order), which are copied into the vault when used.
//
// The model reads the index the core sends the editor (`VaultStore.mirrorJSON`) for the templates, their databases and their
// `kind`, and the Markdown of each template for its preview line. Using a template or a starter is one command batch through
// `PageCommands` (`page.createFromTemplate`, `page.createFromFolder`); the core fills `{{title}}`, `{{date}}` and `{{time}}`.

/// What the gallery can use.
enum TemplateChoice: Hashable, Sendable {
    /// A template page of the vault.
    case vault(PageID)
    /// A starter of the app, named by its folder.
    case starter(String)
}

extension TemplateChoice: Identifiable {
    var id: String {
        switch self {
        case .vault(let id): "vault:" + id
        case .starter(let name): "starter:" + name
        }
    }
}

/// A template page of the vault.
struct VaultTemplate: Identifiable, Equatable, Sendable {
    var id: PageID
    var title: String
    var icon: String?
    /// A template that is itself a database makes a database.
    var isDatabase: Bool
    /// The database whose rows it makes; `nil` for a template of a page.
    var templateFor: PageID?
    /// The first line of its text, for its card.
    var summary = ""

    /// The name its card and preview show. A template made with New template has no title, and the vault files it as
    /// "Untitled" (or "Untitled 2" …); both read as "Untitled template", as the editor's New ▾ menu names it.
    var displayTitle: String {
        let trimmed = title.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty || trimmed.range(of: #"^Untitled( \d+)?$"#, options: .regularExpression) != nil {
            return String(localized: "Untitled template")
        }
        return title
    }
}

/// The templates that make rows of one database.
struct DatabaseTemplates: Identifiable, Equatable, Sendable {
    var id: PageID
    var title: String
    var icon: String?
    /// The template New uses in that database, when it has one (`defaultTemplate` of the database).
    var defaultTemplate: PageID?
    var templates: [VaultTemplate]
}

/// The templates of a vault, from the index mirror.
struct TemplateIndex: Equatable, Sendable {
    /// The Templates page; `nil` until the first template is saved.
    var templatesPage: PageID?
    /// The templates of pages, in the order of the Templates page.
    var pageTemplates: [VaultTemplate] = []
    /// The templates of databases, grouped by database in the order the first of each appears.
    var databases: [DatabaseTemplates] = []

    var all: [VaultTemplate] { pageTemplates + databases.flatMap(\.templates) }

    func template(_ id: PageID) -> VaultTemplate? { all.first { $0.id == id } }

    /// The database a template makes rows of, when that database is still in the vault.
    func database(of template: VaultTemplate) -> DatabaseTemplates? {
        template.templateFor.flatMap { id in databases.first { $0.id == id } }
    }

    /// Reads the `VaultStore.mirrorJSON()` array. A page in the trash counts for nothing; a template of a database that is
    /// gone, or in the trash, is a template of a page.
    static func parse(mirrorJSON: String) throws -> TemplateIndex {
        guard let entries = try JSONSerialization.jsonObject(with: Data(mirrorJSON.utf8)) as? [[String: Any]] else {
            throw CocoaError(.coderReadCorrupt)
        }
        let live = entries.filter { ($0["trashedAt"] as? NSNumber) == nil }
        func string(_ entry: [String: Any], _ key: String) -> String? {
            (entry[key] as? String).flatMap { $0.isEmpty ? nil : $0 }
        }
        func parent(_ entry: [String: Any]) -> String? { string(entry, "parent") }
        guard let root = live.first(where: { string($0, "kind") == "templates" && parent($0) == nil }),
              let rootID = string(root, "id") else { return TemplateIndex() }
        let databases = Dictionary(
            live.filter { string($0, "kind") == "database" }.compactMap { entry in string(entry, "id").map { ($0, entry) } },
            uniquingKeysWith: { first, _ in first }
        )
        var index = TemplateIndex(templatesPage: rootID)
        for entry in live where parent(entry) == rootID {
            guard let id = string(entry, "id") else { continue }
            let extra = entry["extra"] as? [String: Any]
            let templateFor = (extra?["templateFor"] as? String).flatMap { databases[$0] == nil ? nil : $0 }
            let template = VaultTemplate(
                id: id, title: string(entry, "title") ?? "", icon: string(entry, "icon"),
                isDatabase: string(entry, "kind") == "database", templateFor: templateFor
            )
            guard let database = templateFor.flatMap({ databases[$0] }) else {
                index.pageTemplates.append(template)
                continue
            }
            if let at = index.databases.firstIndex(where: { $0.id == templateFor }) {
                index.databases[at].templates.append(template)
            } else {
                let definition = database["database"] as? [String: Any]
                index.databases.append(DatabaseTemplates(
                    id: templateFor ?? "", title: string(database, "title") ?? "", icon: string(database, "icon"),
                    defaultTemplate: definition?["defaultTemplate"] as? String, templates: [template]
                ))
            }
        }
        return index
    }
}

/// A page of a starter: its path inside the starter's folder and its text, as `page.createFromFolder` takes it.
struct StarterFile: Equatable, Sendable {
    var path: String
    var text: String
}

/// A starter of the app: a folder with a root page, its rows or subpages and its row templates, copied into the vault when
/// used (`Resources/Starters/<name>/`, spec/BRIDGE.md `page.createFromFolder`).
struct TemplateStarter: Identifiable, Equatable, Sendable {
    struct Entry: Equatable, Sendable {
        var name: String
        var kind: String
    }

    /// The folder's name, which is also the name of its root page file without the extension.
    var id: String
    var title: String
    var icon: String?
    var isDatabase: Bool
    /// The starter's folder in the app bundle (`Resources/Starters/<name>`): its root page, rows, subpages and row templates.
    var folder = URL(fileURLWithPath: "/")
    /// The gallery section: Personal, Work, School, Creative or Home (`starter.json`).
    var category = ""
    /// One line for its card (`starter.json`); a starter read without one has the database's description or the first line of
    /// the text.
    var summary: String
    /// The properties and views of a database, in file order, for the preview.
    var properties: [Entry] = []
    var views: [Entry] = []
    /// The text of the root page under the frontmatter, for the preview of a page.
    var body: String
    /// The whole root page file.
    var text: String
}

enum StarterLibrary {
    /// What `starter.json` next to a starter's root page holds.
    private struct Meta: Decodable {
        var category: String
        var summary: String
        var order: Int
    }

    /// The starters in the app's resources (`Starters`); empty when the folder is not there.
    static func bundled(in bundle: Bundle = .main) -> [TemplateStarter] {
        guard let directory = bundle.url(forResource: "Starters", withExtension: nil) else { return [] }
        return load(directory: directory)
    }

    /// Every folder of `directory` that is a starter: a root page `<name>/<name>.md` and a `starter.json`, in the order
    /// `starter.json` gives (then by title). A folder that lacks either, or whose `starter.json` is unreadable, is not listed.
    static func load(directory: URL) -> [TemplateStarter] {
        let folders = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: [.isDirectoryKey])) ?? []
        var loaded: [(order: Int, starter: TemplateStarter)] = []
        for folder in folders where (try? folder.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true {
            let name = folder.lastPathComponent
            guard let text = try? String(contentsOf: folder.appendingPathComponent("\(name).md"), encoding: .utf8),
                  let data = try? Data(contentsOf: folder.appendingPathComponent("starter.json")),
                  let meta = try? JSONDecoder().decode(Meta.self, from: data),
                  var starter = parse(name: name, text: text) else { continue }
            starter.folder = folder
            starter.category = meta.category
            starter.summary = meta.summary
            loaded.append((meta.order, starter))
        }
        return loaded.sorted { a, b in
            a.order != b.order ? a.order < b.order : a.starter.title.localizedStandardCompare(b.starter.title) == .orderedAscending
        }.map(\.starter)
    }

    /// The pages of a starter's folder with their paths inside it, as `page.createFromFolder` takes them: every `.md` file
    /// below it, sorted by path; `starter.json` is not a page. Fails when the folder has no root page named `name`.
    static func files(in folder: URL, named name: String) throws -> [StarterFile] {
        let base = folder
        guard FileManager.default.fileExists(atPath: base.appendingPathComponent("\(name).md").path),
              let walker = FileManager.default.enumerator(at: base, includingPropertiesForKeys: [.isRegularFileKey], options: [.skipsHiddenFiles])
        else {
            throw VaultStoreError.invalidArgument(name: "starter", message: String(localized: "The starter “\(name)” is not in the app."))
        }
        var files: [StarterFile] = []
        for case let url as URL in walker where url.pathExtension == "md" {
            // the last `level` components of the path are the path inside the folder (the enumerator's own paths may be
            // spelled differently from `folder`: a temporary folder is under /var, which is /private/var)
            let path = url.pathComponents.suffix(walker.level).joined(separator: "/")
            files.append(StarterFile(path: path, text: try String(contentsOf: url, encoding: .utf8)))
        }
        return files.sorted { $0.path < $1.path }
    }

    /// Reads a starter's root page the way the files are written: top-level `title`, `icon` and `kind`, and under
    /// `database:` its `description` and the `name` and `type` of each item of `properties` and `views`, an item being a
    /// block mapping (`- id: x` with `name:` and `type:` below it) or a flow mapping (`- {id: x, name: "X", type: text}`).
    static func parse(name: String, text: String) -> TemplateStarter? {
        let lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        var front: [String] = []
        var body = lines[...]
        if lines.first == "---", let end = lines.dropFirst().firstIndex(of: "---") {
            front = Array(lines[1..<end])
            body = lines[(end + 1)...]
        }
        var title: String?
        var icon: String?
        var isDatabase = false
        var description: String?
        var section: String?
        var properties: [TemplateStarter.Entry] = []
        var views: [TemplateStarter.Entry] = []
        for line in front {
            if !line.hasPrefix(" ") {
                section = nil
                if let value = value(of: "title", in: line) { title = value }
                if let value = value(of: "icon", in: line) { icon = value }
                if value(of: "kind", in: line) == "database" { isDatabase = true }
            } else if line.hasPrefix("  ") && !line.hasPrefix("   ") {
                section = nil
                if let value = value(of: "description", in: String(line.dropFirst(2))) { description = value }
                if line.hasPrefix("  properties:") { section = "properties" }
                if line.hasPrefix("  views:") { section = "views" }
            } else if let section {
                let item = line.trimmingCharacters(in: .whitespaces)
                let startsItem = line.hasPrefix("    - ") || line.hasPrefix("    -\t")
                if startsItem {
                    if section == "properties" { properties.append(.init(name: "", kind: "")) } else { views.append(.init(name: "", kind: "")) }
                }
                let at = section == "properties" ? properties.count - 1 : views.count - 1
                guard at >= 0 else { continue }
                let field = item.hasPrefix("- ") ? String(item.dropFirst(2)) : item
                var read: [String: String] = [:]
                // a flow mapping that is an item itself; one deeper (an option of a select) is not a property or a view
                if startsItem && field.hasPrefix("{") {
                    read = flowFields(field).mapValues(decode)
                } else {
                    read["name"] = value(of: "name", in: field)
                    read["type"] = value(of: "type", in: field)
                }
                if let value = read["name"] {
                    if section == "properties" { properties[at].name = value } else { views[at].name = value }
                }
                if let value = read["type"] {
                    if section == "properties" { properties[at].kind = value } else { views[at].kind = value }
                }
            }
        }
        let bodyText = body.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        // a title with a placeholder (`Week of {{date}}`) names the page it makes, not the starter: the card has the folder's name
        let resolvedTitle = title.flatMap { $0.contains("{{") ? nil : $0 } ?? name
        guard !resolvedTitle.isEmpty else { return nil }
        return TemplateStarter(
            id: name, title: resolvedTitle, icon: icon, isDatabase: isDatabase,
            summary: description ?? TemplateText.summary(of: bodyText),
            properties: properties.filter { !$0.name.isEmpty }, views: views.filter { !$0.name.isEmpty },
            body: bodyText, text: text
        )
    }

    /// The value of `key: value` in a frontmatter line, without the quotes of a double- or single-quoted scalar.
    private static func value(of key: String, in line: String) -> String? {
        guard line.hasPrefix(key + ":") else { return nil }
        let raw = line.dropFirst(key.count + 1).trimmingCharacters(in: .whitespaces)
        return raw.isEmpty ? nil : decode(raw)
    }

    /// A scalar as written, without the quotes of a double- or single-quoted one.
    private static func decode(_ raw: String) -> String {
        if raw.hasPrefix("\""), raw.hasSuffix("\""), raw.count >= 2,
           let decoded = try? JSONSerialization.jsonObject(with: Data(raw.utf8), options: .fragmentsAllowed) as? String {
            return decoded
        }
        if raw.hasPrefix("'"), raw.hasSuffix("'"), raw.count >= 2 {
            return String(raw.dropFirst().dropLast()).replacingOccurrences(of: "''", with: "'")
        }
        return raw
    }

    /// The top-level `key: value` pairs of a flow mapping (`{id: a, name: "B, C", options: [{x: 1}]}`), values as written:
    /// commas inside quotes, brackets and braces do not separate pairs.
    private static func flowFields(_ text: String) -> [String: String] {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        guard trimmed.hasPrefix("{"), trimmed.hasSuffix("}") else { return [:] }
        var fields: [String: String] = [:]
        var current = ""
        var depth = 0
        var quote: Character?
        var escaped = false
        func flush() {
            if let colon = current.firstIndex(of: ":") {
                let key = current[..<colon].trimmingCharacters(in: .whitespaces)
                fields[key] = current[current.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            }
            current = ""
        }
        for character in trimmed.dropFirst().dropLast() {
            if let open = quote {
                current.append(character)
                if escaped { escaped = false } else if character == "\\" && open == "\"" { escaped = true } else if character == open { quote = nil }
                continue
            }
            switch character {
            case "\"", "'": quote = character; current.append(character)
            case "{", "[": depth += 1; current.append(character)
            case "}", "]": depth -= 1; current.append(character)
            case "," where depth == 0: flush()
            default: current.append(character)
            }
        }
        flush()
        return fields
    }
}

/// What a card and a preview show of a template's text.
enum TemplateText {
    /// The first line that says something: not blank, not a heading, with its list and task marks and emphasis removed;
    /// at most `limit` characters.
    static func summary(of markdown: String, limit: Int = 120) -> String {
        for line in markdown.components(separatedBy: "\n") {
            let text = plain(line)
            if text.isEmpty || line.trimmingCharacters(in: .whitespaces).hasPrefix("#") { continue }
            return text.count > limit ? String(text.prefix(limit - 1)) + "…" : text
        }
        return ""
    }

    /// A line of Markdown as a line of the preview: headings keep their text, a task shows its box, a bullet its dot.
    static func plain(_ line: String) -> String {
        var text = line.trimmingCharacters(in: .whitespaces)
        for prefix in ["- [ ] ", "* [ ] "] where text.hasPrefix(prefix) { return "☐ " + clean(String(text.dropFirst(prefix.count))) }
        for prefix in ["- [x] ", "- [X] ", "* [x] "] where text.hasPrefix(prefix) { return "☑ " + clean(String(text.dropFirst(prefix.count))) }
        if ["-", "*", "- [ ]", "* [ ]", "- [x]", "- [X]", "* [x]"].contains(text) { return "" }
        if text.hasPrefix("- ") || text.hasPrefix("* ") { text = "• " + String(text.dropFirst(2)) }
        while text.hasPrefix("#") { text.removeFirst() }
        return clean(text)
    }

    private static func clean(_ text: String) -> String {
        text.replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "__", with: "")
            .trimmingCharacters(in: .whitespaces)
    }

    /// The lines of a preview: Markdown lines turned by `plain`, headings marked, blank runs dropped, at most `limit` lines.
    static func previewLines(of markdown: String, limit: Int = 24) -> [PreviewLine] {
        var lines: [PreviewLine] = []
        for raw in markdown.components(separatedBy: "\n") {
            let trimmed = raw.trimmingCharacters(in: .whitespaces)
            let text = plain(raw)
            if text.isEmpty { continue }
            lines.append(PreviewLine(text: text, isHeading: trimmed.hasPrefix("#")))
            if lines.count == limit { break }
        }
        return lines
    }

    struct PreviewLine: Equatable, Sendable, Identifiable {
        var text: String
        var isHeading: Bool
        var id: String { (isHeading ? "h:" : "t:") + text }
    }
}

@MainActor @Observable
final class TemplatesModel {
    @ObservationIgnored private let readIndex: @Sendable () async throws -> String
    @ObservationIgnored private let readMarkdown: @Sendable (PageID) async throws -> String
    @ObservationIgnored private let commands: PageCommands
    @ObservationIgnored private var generation = 0

    /// The templates of the vault; empty until `reload` has read them.
    private(set) var index = TemplateIndex()
    /// The starters of the app, in gallery order.
    let starters: [TemplateStarter]
    private(set) var isLoaded = false
    private(set) var errorMessage: String?
    /// The card whose preview is open.
    var selection: TemplateChoice?
    /// A template or starter is being used.
    private(set) var isUsing = false
    /// The Markdown of the vault templates, for their previews.
    private(set) var bodies: [PageID: String] = [:]

    init(store: any VaultStore, commands: PageCommands, starters: [TemplateStarter]) {
        readIndex = { try await store.mirrorJSON() }
        readMarkdown = { try await store.pageMarkdown(pageID: $0) }
        self.commands = commands
        self.starters = starters
    }

    /// For tests: the index and the Markdown come from closures.
    init(
        index: @escaping @Sendable () async throws -> String, markdown: @escaping @Sendable (PageID) async throws -> String,
        commands: PageCommands, starters: [TemplateStarter]
    ) {
        readIndex = index
        readMarkdown = markdown
        self.commands = commands
        self.starters = starters
    }

    /// Reads the templates of the vault and the first line of each. A read that finishes after a newer one began is dropped.
    func reload() async {
        generation += 1
        let mine = generation
        do {
            var read = try TemplateIndex.parse(mirrorJSON: try await readIndex())
            var texts: [PageID: String] = [:]
            for template in read.all {
                texts[template.id] = (try? await readMarkdown(template.id)) ?? ""
            }
            guard mine == generation else { return }
            func fill(_ template: inout VaultTemplate) { template.summary = TemplateText.summary(of: texts[template.id] ?? "") }
            for at in read.pageTemplates.indices { fill(&read.pageTemplates[at]) }
            for group in read.databases.indices {
                for at in read.databases[group].templates.indices { fill(&read.databases[group].templates[at]) }
            }
            index = read
            bodies = texts
            isLoaded = true
            errorMessage = nil
            if case .vault(let id)? = selection, read.template(id) == nil { selection = nil }
        } catch {
            guard mine == generation else { return }
            errorMessage = error.localizedDescription
            isLoaded = true
        }
    }

    var selectedStarter: TemplateStarter? {
        if case .starter(let id)? = selection { starters.first { $0.id == id } } else { nil }
    }

    var selectedTemplate: VaultTemplate? {
        if case .vault(let id)? = selection { index.template(id) } else { nil }
    }

    /// The title of the open preview.
    var selectedTitle: String? {
        selectedStarter?.title ?? selectedTemplate.map { $0.title.isEmpty ? String(localized: "Untitled") : $0.title }
    }

    /// Where a choice is made: a template of a database makes a row of it, everything else a page under `parent` (`nil`: the
    /// top level).
    func parent(for choice: TemplateChoice, default parent: PageID? = nil) -> PageID? {
        guard case .vault(let id) = choice, let template = index.template(id) else { return parent }
        return index.database(of: template)?.id ?? parent
    }

    /// The files of the starter named `name`, read off the main actor: a starter is a few dozen small files.
    private func files(ofStarter name: String) async throws -> [StarterFile] {
        guard let starter = starters.first(where: { $0.id == name }) else {
            throw VaultStoreError.invalidArgument(name: "starter", message: String(localized: "The starter “\(name)” is not in the app."))
        }
        let folder = starter.folder
        return try await Task.detached(priority: .userInitiated) { try StarterLibrary.files(in: folder, named: name) }.value
    }

    /// Makes the page, database or row the choice describes, under `parent` (`nil`: the top level; a template of a database
    /// always makes a row of that database), and returns its id; `nil` with `errorMessage` set when the core refused.
    func use(_ choice: TemplateChoice, under parent: PageID? = nil) async -> PageID? {
        guard !isUsing else { return nil }
        isUsing = true
        defer { isUsing = false }
        do {
            let id: PageID
            switch choice {
            case .vault(let template):
                id = try await commands.createFromTemplate(template, under: self.parent(for: choice, default: parent))
            case .starter(let name):
                id = try await commands.createFromFolder(try await files(ofStarter: name), under: parent)
            }
            errorMessage = nil
            selection = nil
            return id
        } catch let saved as SavedSubpageWithoutLink {
            errorMessage = saved.localizedDescription
            selection = nil
            return saved.id
        } catch {
            errorMessage = PageActions.message(for: error)
            return nil
        }
    }

    /// Fills the empty page `page` with the template or starter the choice names (`page.applyTemplate`): the page keeps its
    /// id and its place. True when it was done; false with `errorMessage` set when the core refused.
    func apply(_ choice: TemplateChoice, to page: PageID) async -> Bool {
        guard !isUsing else { return false }
        isUsing = true
        defer { isUsing = false }
        do {
            switch choice {
            case .vault(let template):
                try await commands.applyTemplate(template, to: page)
            case .starter(let name):
                try await commands.applyFolder(try await files(ofStarter: name), to: page)
            }
            errorMessage = nil
            selection = nil
            return true
        } catch {
            errorMessage = PageActions.message(for: error)
            return false
        }
    }
}

/// The palette's commands for starting something new.
enum TemplatePaletteCommands {
    @MainActor
    static func make(state: AppState) -> [PaletteCommand] {
        [
            PaletteCommand(id: "newDatabase", title: String(localized: "New Database"), systemImage: AppState.NewItem.database.systemImage, shortcut: nil) {
                state.perform(.database)
            },
            PaletteCommand(id: "newFromTemplate", title: String(localized: "New Page from Template"), systemImage: AppState.NewItem.fromTemplate.systemImage,
                           shortcut: nil) {
                state.perform(.fromTemplate)
            },
        ]
    }
}
