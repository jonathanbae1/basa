import SwiftUI

struct ShellSearch: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var hits: [FfiSearchHit]?
    @State private var limit: UInt32 = 40
    @State private var more = false
    @FocusState private var focused: Bool

    private var term: String {
        workspace.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        @Bindable var workspace = workspace
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("Search pages and text", text: $workspace.searchQuery)
                        .focused($focused).submitLabel(.search).autocorrectionDisabled()
                        .onSubmit { focused = false }
                        .frame(minHeight: 44)
                        .textInputAutocapitalization(.never)
                        .accessibilityIdentifier("search.field")
                    if !workspace.searchQuery.isEmpty {
                        Button {
                            Feedback.selection()
                            workspace.searchQuery = ""
                            focused = true
                        } label: {
                            ShellSymbol("xmark.circle.fill").foregroundStyle(.secondary)
                        }
                        .accessibilityLabel("Clear search")
                        .accessibilityIdentifier("search.clear")
                    }
                }
                .padding(.leading, 14)
                .padding(.trailing, workspace.searchQuery.isEmpty ? 14 : 2)
                .frame(minHeight: 46)
                .glassEffect(.regular.interactive(), in: .capsule)
                if focused {
                    Button {
                        Feedback.snap()
                        focused = false
                    } label: {
                        if typeSize.isAccessibilitySize {
                            ShellSymbol("keyboard.chevron.compact.down")
                        } else {
                            Text("Done")
                                .font(.body.weight(.medium))
                                .padding(.horizontal, 12)
                                .frame(minWidth: 44, minHeight: 44)
                                .contentShape(Capsule())
                        }
                    }
                    .glassEffect(.regular.interactive(), in: .capsule)
                    .accessibilityLabel("Done")
                    .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
                }
            }
            .animation(reduceMotion ? .easeOut(duration: 0.14) : .snappy(duration: 0.22), value: focused)
            .padding(.horizontal, 20)
            .padding(.top, 4)
            .padding(.bottom, 8)
            if let folder = workspace.page(workspace.focusedFolder) {
                Button { workspace.focus(on: nil) } label: {
                    Label("Only in \(folder.title)", systemImage: "xmark.circle.fill").font(.subheadline.weight(.medium)).lineLimit(1)
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10)).foregroundStyle(.tint).padding(.horizontal, 20)
                .accessibilityHint("Searches all pages")
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if term.isEmpty {
                        let recent = workspace.pages.ordered(by: workspace.recent)
                        if recent.isEmpty {
                            ArtworkUnavailableView("Search your notes", systemImage: "magnifyingglass",
                                                   description: Text("Search by title or by a phrase from your notes."))
                                .frame(maxWidth: .infinity).padding(.vertical, 24)
                        } else {
                            ShellHeading(String(localized: "Recently opened"))
                            ForEach(recent, id: \.id) { page in
                                ShellPageLink(page: page, prefix: "search.recent")
                                if page.id != recent.last?.id {
                                    Divider().padding(.leading, 38)
                                }
                            }
                        }
                    } else if let hits {
                        if hits.isEmpty {
                            ArtworkUnavailableView("No matching pages", systemImage: "magnifyingglass")
                                .frame(maxWidth: .infinity).padding(.vertical, 24)
                        } else {
                            Text(more ? "\(hits.count)+ matches" : hits.count == 1 ? "1 match" : "\(hits.count) matches")
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(.secondary)
                                .monospacedDigit()
                                .padding(.top, 8)
                                .padding(.bottom, 4)
                            ForEach(hits, id: \.pageId) { hit in
                                Button {
                                    Feedback.selection()
                                    focused = false
                                    workspace.open(hit.pageId)
                                } label: {
                                    result(title: hit.title, icon: hit.icon, path: hit.path, snippet: hit.snippet)
                                }
                                .accessibilityIdentifier("search.result.\(hit.pageId)")
                                if hit.pageId != hits.last?.pageId {
                                    Divider().padding(.leading, 38)
                                }
                            }
                            if more {
                                Button {
                                    Feedback.selection()
                                    more = false
                                    limit += 40
                                } label: {
                                    Text("Show more")
                                        .font(.body.weight(.medium))
                                        .frame(maxWidth: .infinity, minHeight: 48)
                                        .contentShape(Rectangle())
                                }
                                .foregroundStyle(.tint)
                                .padding(.top, 6)
                            }
                        }
                    } else {
                        DelayedActivityMark(.waiting).frame(maxWidth: .infinity).padding(.vertical, 28)
                    }
                }
                .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
                .padding(.horizontal, 20)
                .padding(.bottom, 28)
                // A page listed both in the results and in Recently opened must not keep the row it had, snippet and all.
                .id(term.isEmpty)
            }
            .scrollEdgeEffectStyle(.soft, for: .all)
            .scrollDismissesKeyboard(.interactively)
        }
        .onChange(of: workspace.route) {
            if workspace.route != .search { focused = false }
        }
        .onChange(of: term) {
            hits = nil
            limit = 40
            more = false
        }
        .task(id: Request(term: term, generation: workspace.generation, limit: limit, folder: workspace.focusedFolder)) {
            let text = term, count = limit
            guard !text.isEmpty else {
                hits = nil
                more = false
                return
            }
            do {
                if hits == nil { try await Task.sleep(for: .milliseconds(120)) }
                var matches: [FfiSearchHit]
                if let folder = workspace.focusedFolder, workspace.page(folder) != nil {
                    let inside = Set(workspace.pages.descendants(of: folder).map(\.id)).union([folder])
                    // The search does not know the folder: read far enough for hits outside it.
                    let all = try await workspace.perform { $0.search(query: text, limit: UInt32(max(1_000, Int(count) * 10))) }
                    matches = Array(all.filter { inside.contains($0.pageId) }.prefix(Int(count) + 1))
                } else {
                    matches = try await workspace.perform { $0.search(query: text, limit: count + 1) }
                }
                try Task.checkCancellation()
                more = matches.count > Int(count)
                if more { matches.removeLast() }
                withAnimation(reduceMotion ? nil : .easeOut(duration: 0.14)) {
                    hits = matches
                }
            } catch is CancellationError { return }
            catch { workspace.report(error) }
        }
    }

    private struct Request: Equatable {
        let term: String
        let generation: UInt64
        let limit: UInt32
        let folder: String?
    }
}

private func searchMessage(_ message: LocalizedStringKey) -> some View {
    Text(message).foregroundStyle(.secondary).multilineTextAlignment(.center)
        .frame(maxWidth: .infinity).padding(.vertical, 32)
}

private func result(title: String, icon: String?, path: [String], snippet: FfiSnippet? = nil) -> some View {
    HStack(alignment: .top, spacing: 12) {
        PageMark(icon: icon).padding(.top, 2)
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.body.weight(.medium)).lineLimit(2)
            if let snippet,
               (snippet.before + snippet.matched + snippet.after)
                .trimmingCharacters(in: .whitespacesAndNewlines) != title {
                Text("\(snippet.before)\(Text(snippet.matched).bold().foregroundStyle(.primary))\(snippet.after)")
                    .font(.subheadline).foregroundStyle(.secondary).lineLimit(3)
            }
            if !path.isEmpty {
                Text(path.joined(separator: " › ")).font(.caption).foregroundStyle(.tertiary)
                    .lineLimit(1).truncationMode(.head)
            }
        }
        Spacer(minLength: 0)
        Image(systemName: "chevron.forward").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary).padding(.top, 5)
    }.padding(.vertical, 12).frame(maxWidth: .infinity, minHeight: 48, alignment: .leading).contentShape(Rectangle())
}

struct ShellTags: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let tag: String?
    @State private var tags: [FfiTag]?
    @State private var filter = ""
    @State private var pages: [FfiPageRef]?

    init(tag: String? = nil) {
        self.tag = tag
    }

    var body: some View {
        VStack(spacing: 0) {
            if tag == nil, let tags, !tags.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("Filter tags", text: $filter).autocorrectionDisabled()
                        .textInputAutocapitalization(.never).frame(minHeight: 44)
                        .accessibilityIdentifier("tags.filter")
                    if !filter.isEmpty {
                        Button {
                            Feedback.selection()
                            filter = ""
                        } label: {
                            ShellSymbol("xmark.circle.fill").foregroundStyle(.secondary)
                        }
                        .accessibilityLabel("Clear filter")
                    }
                }
                .padding(.leading, 14)
                .padding(.trailing, filter.isEmpty ? 14 : 2)
                .frame(minHeight: 46)
                .glassEffect(.regular.interactive(), in: .capsule)
                .padding(.horizontal, 20)
                .padding(.top, 4)
                .padding(.bottom, 8)
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if tag != nil {
                        if let pages {
                            if pages.isEmpty {
                                searchMessage("No pages with this tag")
                            } else {
                                ForEach(pages, id: \.id) { page in
                                    Button {
                                        Feedback.selection()
                                        workspace.open(page.id)
                                    } label: {
                                        result(title: page.title, icon: page.icon, path: page.path)
                                    }
                                    .accessibilityIdentifier("tags.page.\(page.id)")
                                    if page.id != pages.last?.id {
                                        Divider().padding(.leading, 38)
                                    }
                                }
                            }
                        } else { DelayedActivityMark(.waiting).frame(maxWidth: .infinity).padding(.vertical, 28) }
                    } else if let tags {
                        let matches = filter.isEmpty ? tags : tags.filter { "#\($0.name)".localizedStandardContains(filter) }
                        if tags.isEmpty {
                            searchMessage("Add a tag to a page to find related notes here.")
                        } else if matches.isEmpty {
                            searchMessage("No matching tags")
                        } else {
                            ForEach(matches, id: \.name) { item in
                                Button {
                                    Feedback.selection()
                                    workspace.go(.tag(item.name))
                                } label: {
                                    HStack(spacing: 12) {
                                        Image(systemName: "number")
                                            .font(.subheadline.weight(.semibold))
                                            .foregroundStyle(.teal)
                                            .frame(width: 24)
                                        Text(item.name).font(.body.weight(.medium))
                                        Spacer()
                                        Text(item.count, format: .number)
                                            .font(.subheadline)
                                            .foregroundStyle(.secondary)
                                            .monospacedDigit()
                                        Image(systemName: "chevron.forward")
                                            .font(.caption2.weight(.semibold))
                                            .foregroundStyle(.tertiary)
                                    }
                                    .frame(minHeight: 50)
                                    .contentShape(Rectangle())
                                }
                                .accessibilityIdentifier("tags.tag.\(item.name)")
                                if item.name != matches.last?.name {
                                    Divider().padding(.leading, 36)
                                }
                            }
                        }
                    } else { DelayedActivityMark(.waiting).frame(maxWidth: .infinity).padding(.vertical, 28) }
                }
                .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
                .padding(.horizontal, 20)
                .padding(.bottom, 28)
            }
            .scrollEdgeEffectStyle(.soft, for: .all)
            .scrollDismissesKeyboard(.interactively)
        }
        .task(id: workspace.generation) {
            guard tag == nil else { return }
            do {
                let values = try await workspace.perform { $0.tags() }
                if !Task.isCancelled {
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.14)) {
                        tags = values
                    }
                }
            } catch { if !Task.isCancelled { workspace.report(error) } }
        }
        .task(id: Selection(tag: tag, generation: workspace.generation)) {
            guard let tag else { pages = nil; return }
            do {
                let values = try await workspace.perform { $0.pagesWithTag(tag: tag) }
                if !Task.isCancelled {
                    withAnimation(reduceMotion ? nil : .easeOut(duration: 0.14)) {
                        pages = values
                    }
                }
            } catch { if !Task.isCancelled { workspace.report(error) } }
        }
    }

    private struct Selection: Equatable {
        let tag: String?
        let generation: UInt64
    }
}
