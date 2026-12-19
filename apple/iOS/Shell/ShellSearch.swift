import SwiftUI

struct ShellSearch: View {
    @Environment(Workspace.self) private var workspace
    @State private var query = ""
    @State private var hits: [FfiSearchHit]?
    @State private var limit: UInt32 = 40
    @State private var more = false
    @Environment(\.dynamicTypeSize) private var typeSize
    @FocusState private var focused: Bool
    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("Search pages and text", text: $query)
                        .focused($focused).submitLabel(.search).autocorrectionDisabled()
                        .onSubmit { focused = false }
                        .frame(minHeight: 44)
                        .textInputAutocapitalization(.never).accessibilityIdentifier("search.field")
                    if !query.isEmpty {
                        Button { query = ""; focused = true } label: { ShellSymbol("xmark.circle.fill").foregroundStyle(.secondary) }
                            .accessibilityLabel("Clear search").accessibilityIdentifier("search.clear")
                    }
                }.padding(.leading, 14).frame(minHeight: 46)
                    .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 16))
                if focused {
                    Button { focused = false } label: {
                        if typeSize.isAccessibilitySize { ShellSymbol("keyboard.chevron.compact.down") }
                        else { Text("Done").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
                    }.accessibilityLabel("Done")
                }
            }.padding(.horizontal, 16).padding(.vertical, 8)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if term.isEmpty {
                        let recent = workspace.pages.ordered(by: workspace.recent)
                        if recent.isEmpty {
                            searchMessage("Search by title or by a phrase from your notes.")
                        } else {
                            ShellHeading("Recently opened")
                            ForEach(recent, id: \.id) { page in ShellPageLink(page: page, prefix: "search.recent") }
                        }
                    } else if let hits {
                        if hits.isEmpty { searchMessage("No matching pages") }
                        ForEach(hits, id: \.pageId) { hit in
                            Button { workspace.open(hit.pageId) } label: {
                                result(title: hit.title, icon: hit.icon, path: hit.path, snippet: hit.snippet)
                            }.accessibilityIdentifier("search.result.\(hit.pageId)")
                            Divider().padding(.leading, 38)
                        }
                        if more {
                            Button { more = false; limit += 40 } label: {
                                Text("Show more").frame(maxWidth: .infinity, minHeight: 48).contentShape(Rectangle())
                            }.foregroundStyle(.tint)
                        }
                    } else {
                        ProgressView().frame(maxWidth: .infinity).padding()
                    }
                }.buttonStyle(.plain).padding(.horizontal, 20)
            }.scrollDismissesKeyboard(.interactively)
        }
        .onAppear { focused = true }
        .onChange(of: term) { hits = nil; limit = 40 }
        .task(id: Request(term: term, generation: workspace.generation, limit: limit)) {
            let text = term, count = limit
            guard !text.isEmpty else { return }
            do {
                if hits == nil { try await Task.sleep(for: .milliseconds(160)) }
                var matches = try await workspace.perform { $0.search(query: text, limit: count + 1) }
                try Task.checkCancellation()
                more = matches.count > Int(count)
                if more { matches.removeLast() }
                hits = matches
            } catch is CancellationError { return }
            catch { workspace.report(error) }
        }
    }

    private struct Request: Equatable {
        let term: String
        let generation: UInt64
        let limit: UInt32
    }
}

private func searchMessage(_ message: LocalizedStringKey) -> some View {
    Text(message).foregroundStyle(.secondary).multilineTextAlignment(.center)
        .frame(maxWidth: .infinity).padding(.vertical, 28)
}

private func result(title: String, icon: String?, path: [String], snippet: FfiSnippet? = nil) -> some View {
    HStack(alignment: .top, spacing: 12) {
        PageMark(icon: icon)
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.body.weight(.medium)).lineLimit(2)
            if let snippet,
               (snippet.before + snippet.matched + snippet.after)
                .trimmingCharacters(in: .whitespacesAndNewlines) != title {
                Text("\(snippet.before)\(Text(snippet.matched).bold().foregroundStyle(.primary))\(snippet.after)")
                    .font(.subheadline).foregroundStyle(.secondary).lineLimit(3)
            }
            if !path.isEmpty {
                Text(path.joined(separator: " › ")).font(.caption).foregroundStyle(.secondary)
                    .lineLimit(1).truncationMode(.head)
            }
        }
    }.padding(.vertical, 12).frame(maxWidth: .infinity, minHeight: 48, alignment: .leading).contentShape(Rectangle())
}

struct ShellTags: View {
    @Environment(Workspace.self) private var workspace
    @State private var tags: [FfiTag]?
    @State private var filter = ""
    @State private var selected: String?
    @State private var pages: [FfiPageRef]?

    init(tag: String? = nil) {
        _selected = State(initialValue: tag)
    }

    var body: some View {
        VStack(spacing: 0) {
            if let selected {
                Button { self.selected = nil; pages = nil } label: {
                    HStack {
                        Label("All tags", systemImage: "chevron.backward")
                        Spacer()
                        Text("#\(selected)").foregroundStyle(.primary).font(.headline).lineLimit(2)
                    }.frame(minHeight: 44).contentShape(Rectangle())
                }.accessibilityIdentifier("tags.all")
            } else if let tags, !tags.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("Filter tags", text: $filter).autocorrectionDisabled()
                        .textInputAutocapitalization(.never).frame(minHeight: 44)
                        .accessibilityIdentifier("tags.filter")
                    if !filter.isEmpty {
                        Button { filter = "" } label: { ShellSymbol("xmark.circle.fill").foregroundStyle(.secondary) }
                            .accessibilityLabel("Clear filter")
                    }
                }.padding(.leading, 14).frame(minHeight: 46)
                    .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 16))
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if selected != nil {
                        if let pages {
                            if pages.isEmpty { searchMessage("No pages with this tag") }
                            ForEach(pages, id: \.id) { page in
                                Button { workspace.open(page.id) } label: {
                                    result(title: page.title, icon: page.icon, path: page.path)
                                }.accessibilityIdentifier("tags.page.\(page.id)")
                            }
                        } else { ProgressView().frame(maxWidth: .infinity).padding() }
                    } else if let tags {
                        let matches = filter.isEmpty ? tags : tags.filter { "#\($0.name)".localizedStandardContains(filter) }
                        if tags.isEmpty {
                            searchMessage("Add a tag to a page to find related notes here.")
                        } else if matches.isEmpty { searchMessage("No matching tags") }
                        ForEach(matches, id: \.name) { tag in
                            Button {
                                selected = tag.name
                            } label: {
                                HStack(spacing: 12) {
                                    Image(systemName: "number").foregroundStyle(.secondary)
                                    Text(tag.name)
                                    Spacer()
                                    Text(tag.count, format: .number).foregroundStyle(.secondary).monospacedDigit()
                                    Image(systemName: "chevron.forward").font(.caption).foregroundStyle(.tertiary)
                                }.frame(minHeight: 52).contentShape(Rectangle())
                            }.accessibilityIdentifier("tags.tag.\(tag.name)")
                        }
                    } else { ProgressView().frame(maxWidth: .infinity).padding() }
                }.buttonStyle(.plain)
            }.scrollDismissesKeyboard(.interactively)
        }.padding(.horizontal, 20).padding(.top, 8)
        .task(id: workspace.generation) {
            do {
                let values = try await workspace.perform { $0.tags() }
                if !Task.isCancelled { tags = values }
            } catch { if !Task.isCancelled { workspace.report(error) } }
        }
        .task(id: Selection(tag: selected, generation: workspace.generation)) {
            guard let tag = selected else { return }
            do {
                let values = try await workspace.perform { $0.pagesWithTag(tag: tag) }
                if !Task.isCancelled { pages = values }
            } catch { if !Task.isCancelled { workspace.report(error) } }
        }
    }

    private struct Selection: Equatable {
        let tag: String?
        let generation: UInt64
    }
}
