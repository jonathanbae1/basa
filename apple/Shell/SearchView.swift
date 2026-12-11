import SwiftUI

// New in Basa: the ⌘P palette, centred over the window. With an empty query it lists the pages opened
// last (Recent) and under them the "Go to" entries; a query lists the core's search results (`SearchModel`, which debounces
// the query and keeps the results in the order the core returned them: the same ranking agents get from `search_pages`),
// then a row that creates a page with that title, then the "Go to" entries whose title holds the query; a query that
// starts with ">" lists all the commands (⌘⇧P opens it so). The "Go to" entries open Today's note, Graph, Templates, Tags
// and Trash (Home, Tasks, Inbox and Calendar after ">"). ↑ and ↓ move the highlight, Return opens the highlighted row,
// ⌘Return opens a page in a new tab, Escape or a click outside closes the palette.
//
// Accessibility identifiers: `search.view` (the palette), `search.field`, `search.results` (the list),
// `search.result.<pageID>` (label: the page title; value: the ancestor path and the snippet), `search.empty` (shown for
// a completed search without results), `search.error`, `palette.recent.<pageID>`, `palette.command.<id>`,
// `palette.create`.

/// A command the palette lists after ">".
struct PaletteCommand: Identifiable {
    var id: String
    var title: String
    var systemImage: String
    var shortcut: String?
    /// A "Go to …" entry: it opens a screen, and the palette lists it without ">" too, when the query matches its title.
    var goTo = false
    /// A "Go to …" entry the palette lists under Recent while the query is empty.
    var listedByDefault = false
    var run: () -> Void
}

struct SearchPalette: View {
    var state: AppState
    var models: ShellModels
    var request: PaletteRequest
    var commands: [PaletteCommand]

    @State private var query = ""
    @State private var highlight = 0
    @FocusState private var fieldFocused: Bool
    @Environment(\.vaultAccent) private var accent

    private enum Item: Identifiable {
        case recent(PageNode)
        case hit(SearchHit)
        case create(String)
        case command(PaletteCommand)

        var id: String {
            switch self {
            case .recent(let node): "recent." + node.id
            case .hit(let hit): "hit." + hit.pageID
            case .create(let title): "create." + title
            case .command(let command): "command." + command.id
            }
        }
    }

    private var search: SearchModel { models.search }
    private var isCommandMode: Bool { query.hasPrefix(">") }

    private var items: [Item] {
        if isCommandMode {
            let wanted = SearchPalette.folded(query.dropFirst().trimmingCharacters(in: .whitespaces))
            return commands
                .filter { wanted.isEmpty || SearchPalette.folded($0.title).contains(wanted) }
                .map(Item.command)
        }
        let trimmed = query.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty {
            return models.sidebar.recentPages.map(Item.recent) + commands.filter { $0.goTo && $0.listedByDefault }.map(Item.command)
        }
        // a "#tag" query filters by tag (the core's query syntax); it names no page to create and no screen to go to
        if trimmed.hasPrefix("#") { return search.results.map(Item.hit) }
        let wanted = SearchPalette.folded(trimmed)
        let screens = commands.filter { $0.goTo && SearchPalette.folded($0.title).contains(wanted) }
        // the row that creates a page stays the first of the rows that are not found pages, so Return on a title that
        // matches no page still creates it
        return search.results.map(Item.hit) + [.create(trimmed)] + screens.map(Item.command)
    }

    var body: some View {
        let rows = items
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: isCommandMode ? "chevron.right.2" : "magnifyingglass")
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
                TextField(isCommandMode ? "Run a command" : "Search pages, or > for commands", text: $query)
                    .textFieldStyle(.plain)
                    .font(.system(size: 16))
                    .autocorrectionDisabled()
                    .focused($fieldFocused)
                    .accessibilityIdentifier("search.field")
                    .onKeyPress(.downArrow) { move(1, count: rows.count) }
                    .onKeyPress(.upArrow) { move(-1, count: rows.count) }
                    .onKeyPress(.escape) { close(); return .handled }
                    .onKeyPress(.return, phases: .down) { press in
                        guard rows.indices.contains(highlight) else { return .handled }
                        activate(rows[highlight], inNewTab: press.modifiers.contains(.command))
                        return .handled
                    }
            }
            .padding(.horizontal, 14)
            .frame(height: 48)

            Divider()

            if let message = search.errorMessage, !isCommandMode {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .padding(8)
                    .accessibilityIdentifier("search.error")
            }

            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 1) {
                        if !isCommandMode, search.hasNoResults {
                            Text("No pages found")
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .accessibilityIdentifier("search.empty")
                        }
                        ForEach(Array(rows.enumerated()), id: \.element.id) { index, item in
                            if let title = sectionTitle(at: index, in: rows) {
                                Text(title)
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(.secondary)
                                    .padding(.horizontal, 10)
                                    .padding(.top, index == 0 ? 6 : 10)
                                    .padding(.bottom, 2)
                            }
                            row(item, highlighted: index == highlight)
                                .id(item.id)
                                .onTapGesture { activate(item, inNewTab: PlatformInput.commandHeld) }
                                .onHover { if $0 { highlight = index } }
                        }
                    }
                    .padding(6)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("search.results")
                }
                .frame(maxHeight: 380)
                .onChange(of: highlight) { if rows.indices.contains(highlight) { proxy.scrollTo(rows[highlight].id) } }
            }
        }
        .frame(width: 620)
        .fixedSize(horizontal: false, vertical: true)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Color.primary.opacity(0.1)))
        .shadow(color: .black.opacity(0.25), radius: 24, y: 10)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("search.view")
        // The panel is inserted by a transition, and a focus request made while it is being inserted is dropped: the
        // default focus covers the first frame, and the task asks again once the view is in the hierarchy.
        .defaultFocus($fieldFocused, true)
        .onAppear { query = request.query }
        .task {
            await Task.yield()
            fieldFocused = true
        }
        .onChange(of: request) {
            query = request.query
            fieldFocused = true
        }
        // Escape closes the palette wherever the focus is inside it, not only from the field
        .onEscape { close() }
        .onChange(of: query) {
            highlight = 0
            search.setQuery(isCommandMode ? "" : query.trimmingCharacters(in: .whitespaces))
        }
        .onDisappear { search.setQuery("") }
    }

    /// The title above the row at `index` when it starts a group: Recent, the commands, or the "Go to" entries.
    private func sectionTitle(at index: Int, in rows: [Item]) -> String? {
        if isCommandMode { return index == 0 ? String(localized: "Commands") : nil }
        switch rows[index] {
        case .recent: return index == 0 ? String(localized: "Recent") : nil
        case .command(let command) where command.goTo:
            if index > 0, case .command(let before) = rows[index - 1], before.goTo { return nil }
            return String(localized: "Go to")
        default: return nil
        }
    }

    @ViewBuilder private func row(_ item: Item, highlighted: Bool) -> some View {
        Group {
            switch item {
            case .recent(let node):
                HStack(spacing: 8) {
                    PageNodeIcon(node: node)
                    Text(models.sidebar.displayTitle(of: node)).lineLimit(1)
                    Spacer(minLength: 0)
                }
                .frame(height: 30)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(models.sidebar.displayTitle(of: node))
                .accessibilityIdentifier("palette.recent.\(node.id)")
            case .hit(let hit):
                SearchResultRow(hit: hit)
                    .padding(.vertical, 5)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(hit.title)
                    .accessibilityValue(SearchResultRow.summary(of: hit))
                    .accessibilityIdentifier("search.result.\(hit.pageID)")
            case .create(let title):
                HStack(spacing: 8) {
                    Image(systemName: "plus").foregroundStyle(.secondary).frame(width: 18)
                    Text("Create page “\(title)”").lineLimit(1)
                    Spacer(minLength: 0)
                }
                .frame(height: 30)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Create page \(title)")
                .accessibilityIdentifier("palette.create")
            case .command(let command):
                HStack(spacing: 8) {
                    Image(systemName: command.systemImage).foregroundStyle(.secondary).frame(width: 18)
                    Text(command.title)
                    Spacer(minLength: 0)
                    if let shortcut = command.shortcut {
                        Text(shortcut).font(.caption).foregroundStyle(.tertiary)
                    }
                }
                .frame(height: 30)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(command.title)
                .accessibilityIdentifier("palette.command.\(command.id)")
            }
        }
        .padding(.horizontal, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(rowBackground(isSelected: highlighted, hovered: false, accent: accent))
        .contentShape(Rectangle())
    }

    private func move(_ delta: Int, count: Int) -> KeyPress.Result {
        guard count > 0 else { return .handled }
        highlight = min(max(highlight + delta, 0), count - 1)
        return .handled
    }

    private func activate(_ item: Item, inNewTab: Bool) {
        close()
        switch item {
        case .recent(let node): open(node.id, inNewTab: inNewTab)
        case .hit(let hit): open(hit.pageID, inNewTab: inNewTab)
        case .create(let title): state.createPage(title: title, inNewTab: inNewTab)
        case .command(let command): command.run()
        }
    }

    private func open(_ id: PageID, inNewTab: Bool) {
        if inNewTab { state.tabs.newTab(.page(id)) } else { state.navigation.select(id) }
    }

    private func close() {
        state.palette = nil
    }

    /// Lowercased, without diacritics, for matching command titles.
    static func folded(_ text: some StringProtocol) -> String {
        String(text).folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
    }
}

struct SearchResultRow: View {
    var hit: SearchHit

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 4) {
                PageRefIcon(icon: hit.icon, width: 16)
                Text(hit.title).fontWeight(.medium).lineLimit(1)
            }
            if !hit.path.isEmpty {
                Text(hit.path.joined(separator: " › "))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            if let snippet = hit.snippet {
                Text(Self.attributed(snippet))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    static func attributed(_ snippet: SearchSnippet) -> AttributedString {
        var match = AttributedString(snippet.match)
        match.inlinePresentationIntent = .stronglyEmphasized
        return AttributedString(snippet.before) + match + AttributedString(snippet.after)
    }

    static func summary(of hit: SearchHit) -> String {
        var parts: [String] = []
        if !hit.path.isEmpty { parts.append(hit.path.joined(separator: " › ")) }
        if let snippet = hit.snippet { parts.append(snippet.before + snippet.match + snippet.after) }
        return parts.joined(separator: " · ")
    }
}
