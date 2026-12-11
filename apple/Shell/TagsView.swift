import SwiftUI
import Observation

@MainActor @Observable
final class TagsModel {
    private let store: any VaultStore
    private var tagsRead = 0
    private var pagesRead = 0
    private(set) var activeTag: String?
    private(set) var tags: [TagSummary] = []
    private(set) var pages: [PageRef] = []
    private(set) var tagsLoaded = false
    private(set) var pagesLoaded = false
    private(set) var tagsError: String?
    private(set) var pagesError: String?

    init(store: any VaultStore) { self.store = store }

    static func sorted(_ tags: [TagSummary]) -> [TagSummary] {
        tags.sorted { lhs, rhs in
            if lhs.count != rhs.count { return lhs.count > rhs.count }
            let order = lhs.name.caseInsensitiveCompare(rhs.name)
            return order == .orderedSame ? lhs.name < rhs.name : order == .orderedAscending
        }
    }

    func reload() async {
        async let overview: Void = reloadTags()
        if let activeTag { await show(activeTag) }
        await overview
    }

    func reloadTags() async {
        tagsRead += 1
        let read = tagsRead
        do {
            let result = try await store.tags()
            guard read == tagsRead, !Task.isCancelled else { return }
            tags = Self.sorted(result)
            tagsLoaded = true
            tagsError = nil
        } catch {
            if read == tagsRead, !Task.isCancelled { tagsError = error.localizedDescription }
        }
    }

    func show(_ tag: String) async {
        pagesRead += 1
        let read = pagesRead
        if activeTag != tag {
            activeTag = tag
            pages = []
            pagesLoaded = false
            pagesError = nil
        }
        do {
            let result = try await store.pages(withTag: tag)
            guard read == pagesRead, !Task.isCancelled else { return }
            pages = result
            pagesLoaded = true
            pagesError = nil
        } catch {
            if read == pagesRead, !Task.isCancelled { pagesError = error.localizedDescription }
        }
    }
}

// New in Basa: one screen for the tags. On the Mac the tags with their page counts are the list on the left and the
// pages of the chosen tag the list on the right; on the iPhone the same two lists are two screens, `Route.tags` the tags
// and `Route.tag(name)` the pages of one. The route says which tag is chosen (`Route.selectedTag`), so a `#tag` in a page,
// the probe's `tag:<name>` key and a stored tab all land here with that tag chosen, and Back returns to the tag before it.
//
// Accessibility identifiers: `tags.view`, `tags.header`, `tags.count`, `tags.chip.<name>` (a tag of the list),
// `tags.detail` (the heading of the chosen tag's pages), `tags.page.<pageID>`, `tags.empty`.

struct TagsView: View {
    let state: AppState
    let models: ShellModels
    /// The chosen tag, from the route (`Route.selectedTag`); `nil` shows the tags alone.
    var selected: String?

    private static var margin: CGFloat { PlatformMetrics.isTouch ? 16 : 28 }

    var body: some View {
        let model = models.tags
        Group {
            if model.tagsError == nil, !model.tagsLoaded {
                ScreenSkeleton()
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    ScreenHeader(title: String(localized: "Tags"), systemImage: "number", count: model.tagsLoaded ? model.tags.count : nil, identifier: "tags")
                        .padding(.horizontal, Self.margin)
                        .padding(.top, 20)
                        .padding(.bottom, 12)
                    if let error = model.tagsError {
                        CollectionEmptyState(systemImage: "exclamationmark.triangle", message: error)
                            .padding(.horizontal, Self.margin)
                    } else if model.tags.isEmpty {
                        CollectionEmptyState(systemImage: "number", message: String(localized: "No tagged pages yet."))
                            .padding(.horizontal, Self.margin)
                            .accessibilityIdentifier("tags.empty")
                    } else if PlatformMetrics.isTouch {
                        if let selected { pages(of: selected, model: model) } else { tagList(model) }
                    } else {
                        HStack(alignment: .top, spacing: 0) {
                            tagList(model).frame(width: 252)
                            Divider()
                            if let selected {
                                pages(of: selected, model: model)
                            } else {
                                chooseATag
                            }
                        }
                    }
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("tags.view")
        .task { await model.reloadTags() }
        .task(id: selected) {
            if let selected { await model.show(selected) }
        }
    }

    private func tagList(_ model: TagsModel) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 2) {
                ForEach(model.tags) { tag in
                    TagRow(tag: tag, isSelected: selected?.caseInsensitiveCompare(tag.name) == .orderedSame) {
                        state.tabs.open(route: .tag(tag.name))
                    }
                }
            }
            .padding(.horizontal, Self.margin - 8)
            .padding(.bottom, 16)
        }
    }

    private var chooseATag: some View {
        VStack(spacing: 8) {
            Image(systemName: "number").font(.system(size: 28, weight: .light))
            Text("Choose a tag to see its pages.")
        }
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .combine)
    }

    private func pages(of tag: String, model: TagsModel) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text("#\(tag)")
                    .font(.system(size: 15, weight: .semibold))
                    .lineLimit(1)
                    .accessibilityAddTraits(.isHeader)
                if model.activeTag == tag, model.pagesLoaded {
                    Text("\(model.pages.count) pages")
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, Self.margin)
            .padding(.bottom, 8)
            .accessibilityIdentifier("tags.detail")
            if let error = model.pagesError, model.activeTag == tag {
                CollectionEmptyState(systemImage: "exclamationmark.triangle", message: error)
                    .padding(.horizontal, Self.margin)
            } else if model.activeTag != tag || !model.pagesLoaded {
                TagPagesSkeleton().padding(.horizontal, Self.margin)
            } else if model.pages.isEmpty {
                CollectionEmptyState(systemImage: "number", message: String(localized: "No pages with #\(tag)."))
                    .padding(.horizontal, Self.margin)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(model.pages) { page in
                            TagPageRow(page: page) { state.tabs.open(page.id) }
                        }
                    }
                    .padding(.horizontal, Self.margin - 8)
                    .padding(.bottom, 16)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

/// A tag of the list: its name and its page count. The chosen tag has the accent fill, the one under the pointer the grey one.
private struct TagRow: View {
    let tag: TagSummary
    let isSelected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text("#\(tag.name)").lineLimit(1)
                Spacer(minLength: 8)
                Text(tag.count, format: .number)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .touchTarget()
            .contentShape(Rectangle())
        }
        .hoverRowButton(isSelected: isSelected)
        .accessibilityLabel("#\(tag.name), " + String(localized: "\(tag.count) pages"))
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .accessibilityIdentifier("tags.chip.\(tag.name)")
    }
}

/// A page of the chosen tag: its icon, its title and the pages above it.
private struct TagPageRow: View {
    let page: PageRef
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                PageRefIcon(icon: page.icon)
                VStack(alignment: .leading, spacing: 2) {
                    Text(page.title)
                    if !page.path.isEmpty {
                        Text(page.path.joined(separator: " / "))
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .touchTarget()
            .contentShape(Rectangle())
        }
        .hoverRowButton()
        .accessibilityIdentifier("tags.page.\(page.id)")
    }
}

/// The pages of a tag while they are read: the placeholder's grey, in rows of the pages' height.
private struct TagPagesSkeleton: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach(0..<4, id: \.self) { index in
                RoundedRectangle(cornerRadius: 4).fill(SkeletonStyle.fill).frame(height: 12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .scaleEffect(x: SkeletonStyle.share(index), anchor: .leading)
            }
        }
        .padding(.top, 6)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

struct CollectionPage<Header: View, Content: View>: View {
    let title: String
    let subtitle: String
    let identifier: String
    @ViewBuilder let header: () -> Header
    @ViewBuilder let content: () -> Content

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 8) {
                    Text(title).font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
                    Text(subtitle).foregroundStyle(.secondary)
                    header()
                }
                content()
            }
            .frame(maxWidth: 788, alignment: .leading)
            .padding(.horizontal, PlatformMetrics.isTouch ? 16 : 28)
            .padding(.vertical, 24)
            .frame(maxWidth: .infinity)
        }
        .accessibilityIdentifier(identifier)
    }
}

extension CollectionPage where Header == EmptyView {
    init(title: String, subtitle: String, identifier: String, @ViewBuilder content: @escaping () -> Content) {
        self.init(title: title, subtitle: subtitle, identifier: identifier, header: { EmptyView() }, content: content)
    }
}

struct CollectionEmptyState: View {
    let systemImage: String
    let message: String

    var body: some View {
        Label(message, systemImage: systemImage)
            .foregroundStyle(.secondary)
            .padding(.vertical, 12)
    }
}

struct PageRefIcon: View {
    let icon: String?
    var width: CGFloat = 18

    @ViewBuilder private var glyph: some View {
        if let icon = PageIcon.own(icon) {
            Text(verbatim: icon)
        } else {
            Image(systemName: "doc.text").foregroundStyle(.secondary)
        }
    }

    var body: some View {
        glyph.frame(width: width).accessibilityHidden(true)
    }
}

extension SidebarModel {
    func parentPath(of pageID: PageID) -> String {
        var ancestor = tree.node(pageID)?.parentID
        var titles: [String] = []
        while let id = ancestor, let node = tree.node(id) {
            titles.append(displayTitle(of: node))
            ancestor = node.parentID
        }
        return titles.reversed().joined(separator: " / ")
    }
}
