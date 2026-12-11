import SwiftUI

// New in Basa: the tabs of the toolbar row. The selected tab
// shows the location of its route: the parents of its page, grey, each opening its page in this tab, then the page in
// semibold. The other tabs show an icon and a name, and only an icon when the strip is crowded; their tooltip is the
// path. The sizes and the collapsing of a long path are the pure `TabLayout` and `TabPath`, so they are tested without
// a window.
//
// A tab that opens grows in from zero width and fades in, and a tab that closes shrinks and fades out while its neighbours
// slide over (`TabMotion`, `TabStripDisplay`; none with Reduce Motion).
//
// Accessibility identifiers: `tabs.strip`, `tabs.tab.<index>` (label: the title; the selected tab has the selected
// trait), `tabs.close.<index>`, `tabs.new`, and in the selected tab `toolbar.crumb.<pageID>` (a parent; `toolbar.crumb.tags`
// on a tag), `toolbar.crumb.more` (the "…" menu) and `toolbar.crumb.current`.

/// The location a tab shows: the parents of its route, top-level first, and the route's own title.
struct TabPath: Equatable {
    struct Crumb: Equatable, Identifiable {
        /// The page ID of a parent page, `tags` for the Tags route that holds a tag.
        var id: String
        var title: String
        /// Where the crumb leads: its page, or the list that holds the route.
        var route: Route
    }

    enum Item: Equatable {
        case crumb(Crumb)
        /// The parents the "…" menu holds.
        case more([Crumb])
        case current
    }

    var parents: [Crumb]
    var title: String

    /// What a page of the tree is called and where it sits, for `make`.
    typealias Lookup = (PageID) -> (title: String, parent: PageID?)?

    static func make(route: Route, lookup: Lookup) -> TabPath {
        switch route {
        case .page(let id):
            var parents: [Crumb] = []
            var seen: Set<PageID> = [id]
            var parent = lookup(id)?.parent
            while let current = parent, seen.insert(current).inserted, let node = lookup(current) {
                parents.insert(Crumb(id: current, title: node.title, route: .page(current)), at: 0)
                parent = node.parent
            }
            return TabPath(parents: parents, title: lookup(id).map(\.title) ?? String(localized: "Untitled"))
        case .tag(let name):
            return TabPath(parents: [Crumb(id: "tags", title: String(localized: "Tags"), route: .tags)], title: "#" + name)
        case .home, .graph, .tasks, .tags, .trash, .calendar, .inbox, .templates, .files, .htmlFile:
            return TabPath(parents: [], title: route.title ?? "")
        }
    }

    /// What the selected tab draws, left to right. More than two parents give first, "…", last; a narrow tab (`compact`)
    /// puts every parent in the "…" menu.
    func items(compact: Bool) -> [Item] {
        if compact, !parents.isEmpty {
            return [.more(parents), .current]
        }
        if parents.count > 2, let first = parents.first, let last = parents.last {
            return [.crumb(first), .more(Array(parents.dropFirst().dropLast())), .crumb(last), .current]
        }
        return parents.map(Item.crumb) + [.current]
    }

    /// The tooltip of a tab that is not selected: "Job Applications / Interviews / Quiz Notes".
    var tooltip: String {
        (parents.map(\.title) + [title]).joined(separator: " / ")
    }
}

/// How the tabs share the width of the strip.
enum TabLayout {
    static let selectedMin: CGFloat = 160
    static let otherMin: CGFloat = 100
    static let otherMax: CGFloat = 180
    static let iconOnlyWidth: CGFloat = 32
    static let spacing: CGFloat = 2

    struct Result: Equatable {
        /// One width per tab, in tab order.
        var widths: [CGFloat]
        /// The tabs other than the selected one show their icon only.
        var iconOnly: Bool
        var contentWidth: CGFloat
        /// The tabs are wider than the strip, which scrolls.
        var scrolls: Bool
    }

    /// The selected tab takes its natural width, at least 160 pt and at most half the strip, or more while the others
    /// keep 100 pt; the others share the rest, 100 to 180 pt each. When 100 pt does not fit they shrink to icons, and the
    /// selected tab may then take what they leave. When even the icons do not fit the strip scrolls.
    static func layout(count: Int, selected: Int, selectedNatural: CGFloat, available: CGFloat) -> Result {
        guard count > 0 else { return Result(widths: [], iconOnly: false, contentWidth: 0, scrolls: false) }
        let selected = min(max(selected, 0), count - 1)
        let others = CGFloat(count - 1)
        let gaps = spacing * others
        let wanted = max(selectedNatural, selectedMin)
        var selectedWidth: CGFloat
        var otherWidth: CGFloat = 0
        var iconOnly = false
        if count == 1 {
            selectedWidth = min(wanted, max(available, selectedMin))
        } else {
            // half the strip, or more while the others keep their 100 pt floor
            selectedWidth = min(wanted, max(selectedMin, available / 2, available - gaps - otherMin * others))
            let share = (available - gaps - selectedWidth) / others
            if share >= otherMin {
                otherWidth = min(share, otherMax)
            } else {
                iconOnly = true
                otherWidth = iconOnlyWidth
                selectedWidth = min(wanted, max(selectedMin, available - gaps - otherWidth * others))
            }
        }
        var widths = [CGFloat](repeating: otherWidth, count: count)
        widths[selected] = selectedWidth
        let content = widths.reduce(0, +) + gaps
        return Result(widths: widths, iconOnly: iconOnly, contentWidth: content, scrolls: content > available + 0.5)
    }

    // MARK: Natural width of the selected tab

    static let font = NSFont.systemFont(ofSize: 12.5)
    static let boldFont = NSFont.systemFont(ofSize: 12.5, weight: .semibold)
    static let crumbMax: CGFloat = 140
    static let currentMax: CGFloat = 280
    /// The gap between the parts of a tab, its padding, the icon, the "…" menu and the close button.
    static let partSpacing: CGFloat = 5
    static let leadingPadding: CGFloat = 8
    static let trailingPadding: CGFloat = 4
    static let iconWidth: CGFloat = 18
    static let moreWidth: CGFloat = 14
    static let closeWidth: CGFloat = 16

    static func textWidth(_ text: String, bold: Bool = false) -> CGFloat {
        ceil((text as NSString).size(withAttributes: [.font: bold ? boldFont : font]).width)
    }

    static func crumbWidth(_ crumb: TabPath.Crumb) -> CGFloat { min(textWidth(crumb.title), crumbMax) }
    static func currentWidth(_ title: String) -> CGFloat { min(textWidth(title, bold: true), currentMax) }
    static var separatorWidth: CGFloat { textWidth("›") }

    /// The width the selected tab needs to show its path in full (every parent that the standard form shows).
    static func naturalWidth(of path: TabPath, closable: Bool) -> CGFloat {
        var parts: [CGFloat] = [iconWidth]
        for item in path.items(compact: false) {
            switch item {
            case .crumb(let crumb): parts += [crumbWidth(crumb), separatorWidth]
            case .more: parts += [moreWidth, separatorWidth]
            case .current: parts.append(currentWidth(path.title))
            }
        }
        if closable { parts.append(closeWidth) }
        // a little slack: the title is the part that truncates, and it must not for want of a point
        return ceil(parts.reduce(0, +) + partSpacing * CGFloat(parts.count - 1) + leadingPadding + trailingPadding + 6)
    }
}

/// How a tab opening or closing moves. The size animates and the neighbours follow in the same transaction; with Reduce
/// Motion on there is no animation at all: a tab appears and goes at once.
enum TabMotion {
    static let duration: Double = 0.18

    static func animation(reduceMotion: Bool) -> Animation? {
        reduceMotion ? nil : .easeOut(duration: duration)
    }

    /// How long a closing tab stays in the strip: its animation, and a little over for the frame that ends it.
    static let lingerDuration: Duration = .milliseconds(Int(duration * 1000) + 50)
}

/// The tabs the strip draws: the window's tabs, and the tabs that are closing, which have left `Tabs` but stay at their
/// place until they have shrunk. A tab that opens is `entering` until its view has appeared at zero width, then `steady`,
/// which is what makes it grow: the view's width is a function of the phase. Pure, so the state machine is tested
/// without a window.
struct TabStripDisplay<Element: Identifiable> {
    enum Phase: Equatable {
        /// Just added: drawn at zero width until `settle`.
        case entering
        case steady
        /// No longer one of the window's tabs: shrinking, until `remove`.
        case leaving
    }

    struct Entry: Identifiable {
        var element: Element
        var phase: Phase
        var id: Element.ID { element.id }
    }

    private(set) var entries: [Entry] = []

    /// Makes the entries follow `elements`. A new element is `entering`; an element that is gone becomes `leaving` and
    /// keeps its place after the element that preceded it. Without `animated` a new element is `steady` and a gone one is
    /// dropped at once. Calling it again with the same elements changes nothing.
    mutating func reconcile(with elements: [Element], animated: Bool) {
        let old = entries
        let known = Dictionary(old.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var result = elements.map { element in
            Entry(element: element, phase: known[element.id].map { $0.phase == .leaving ? .steady : $0.phase }
                  ?? (animated ? .entering : .steady))
        }
        if animated {
            let present = Set(elements.map(\.id))
            var position = 0
            for entry in old {
                if present.contains(entry.id) {
                    position = (result.firstIndex { $0.id == entry.id } ?? position - 1) + 1
                } else {
                    result.insert(Entry(element: entry.element, phase: .leaving), at: position)
                    position += 1
                }
            }
        }
        entries = result
    }

    /// An entering tab has appeared: it grows from here.
    mutating func settle(_ id: Element.ID) {
        guard let index = entries.firstIndex(where: { $0.id == id }), entries[index].phase == .entering else { return }
        entries[index].phase = .steady
    }

    /// A closing tab has finished shrinking.
    mutating func remove(_ id: Element.ID) {
        entries.removeAll { $0.id == id && $0.phase == .leaving }
    }

    var leavingIDs: [Element.ID] { entries.filter { $0.phase == .leaving }.map(\.id) }

    /// Per entry, whether the gap between tabs comes before it: when it and an earlier entry take room. Tabs at zero width
    /// bring no gap, so the gaps grow and go with the tabs instead of jumping when a closing tab is removed.
    var gapsBefore: [Bool] {
        var seen = false
        return entries.map { entry in
            defer { if entry.phase == .steady { seen = true } }
            return entry.phase == .steady && seen
        }
    }
}

/// A tab's width, laid out at every step of an animation: `.frame(width:)` moves a view from its old frame to its new one
/// while its content stays laid out at the new size, so a tab whose width animates would show its content in the final
/// layout inside a moving frame (and a clipped one, empty at the start). Here the body runs with each interpolated width,
/// so the tab truncates its text as it narrows and the tabs after it follow.
private struct AnimatedWidth: ViewModifier, Animatable {
    var width: CGFloat

    var animatableData: CGFloat {
        get { width }
        set { width = newValue }
    }

    func body(content: Content) -> some View {
        content.frame(width: max(width, 0), alignment: .leading).clipped()
    }
}

/// What a tab shows, kept for a tab that is closing: it has left `Tabs`, and its look is the one it had.
private struct TabLook {
    var path: TabPath
    var node: PageNode?
    var route: Route
    var isSelected: Bool
    var canClose: Bool
    var iconOnly: Bool
    var compact: Bool
}

/// The strip's `TabStripDisplay` and the looks of the tabs that close. A reference type that the body brings up to date,
/// not observed: what it holds follows the window's tabs, and the views that change it (a tab that appeared, a tab that
/// finished closing) say so with `TabStrip.tick`.
@MainActor
private final class TabStripMotion {
    private(set) var display = TabStripDisplay<BrowserTab>()
    private var looks: [UUID: TabLook] = [:]
    private var started = false
    private var scheduled: Set<UUID> = []

    /// The tabs open when the strip is first drawn do not animate.
    func reconcile(with tabs: [BrowserTab], animated: Bool) {
        display.reconcile(with: tabs, animated: animated && started)
        started = true
    }

    func look(of id: UUID) -> TabLook? { looks[id] }

    /// Keeps the looks of the tabs in `current`, and of those that are closing, which only this holds.
    func remember(_ current: [UUID: TabLook]) {
        var kept = current
        for id in display.leavingIDs where kept[id] == nil { kept[id] = looks[id] }
        looks = kept
    }

    func settle(_ id: UUID) { display.settle(id) }

    func remove(_ id: UUID) {
        display.remove(id)
        scheduled.remove(id)
        looks[id] = nil
    }

    /// The closing tabs that have no removal waiting yet.
    func newlyLeaving() -> [UUID] {
        let fresh = display.leavingIDs.filter { !scheduled.contains($0) }
        scheduled.formUnion(fresh)
        return fresh
    }
}

/// The tabs of the toolbar row and the New Tab button after them. It takes the width its parent gives it.
///
/// A tab that opens grows from zero width and fades in; a tab that closes shrinks and fades out while the tabs after it
/// slide over, in `TabMotion.duration`. The strip lays its tabs out for the tabs the window has, so the width of the row
/// (`ToolbarMetrics.rowWidth`, a toolbar item's fixed width) does not change with the animation, and nothing here touches
/// the detail column, so the web views of the pages stay as they are.
struct TabStrip: View {
    var tabs: Tabs
    var sidebar: SidebarModel

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var width: CGFloat = 0
    @State private var motion = TabStripMotion()
    /// Changes when `motion` does, outside a change of the window's tabs.
    @State private var tick = 0

    /// The New Tab button and its gap.
    private static let plusSlot: CGFloat = 30

    var body: some View {
        let _ = tick
        let tabList = tabs.tabs
        let ids = tabList.map(\.id)
        let selectedIndex = tabs.selectedIndex
        let closable = tabList.count > 1
        let paths = tabList.map { path(of: $0) }
        let natural = TabLayout.naturalWidth(of: paths[selectedIndex], closable: closable)
        let available = max((width > 0 ? width : 600) - Self.plusSlot, 0)
        let layout = TabLayout.layout(count: tabList.count, selected: selectedIndex, selectedNatural: natural,
                                      available: available)
        let looks = Dictionary(uniqueKeysWithValues: tabList.enumerated().map { index, tab in
            (tab.id, TabLook(
                path: paths[index], node: tab.navigation.selectedID.flatMap { sidebar.tree.node($0) },
                route: tab.navigation.route, isSelected: tab.id == tabs.selectedID, canClose: closable,
                iconOnly: tab.id != tabs.selectedID && layout.iconOnly,
                compact: tab.id == tabs.selectedID && layout.widths[index] < natural - 0.5))
        })
        let _ = motion.reconcile(with: tabList, animated: !reduceMotion)
        let entries = motion.display.entries
        let gaps = motion.display.gapsBefore
        let drawn: [(entry: TabStripDisplay<BrowserTab>.Entry, look: TabLook, width: CGFloat, index: Int?, gap: Bool)] =
            entries.enumerated().compactMap { position, entry in
                guard let look = looks[entry.id] ?? motion.look(of: entry.id) else { return nil }
                let index = ids.firstIndex(of: entry.id)
                return (entry, look, entry.phase == .steady ? index.map { layout.widths[$0] } ?? 0 : 0, index, gaps[position])
            }
        let _ = motion.remember(looks)
        let row = HStack(spacing: 0) {
            ForEach(drawn, id: \.entry.id) { item in
                let tab = item.entry.element
                let shown = item.entry.phase == .steady
                TabButton(
                    path: item.look.path, node: item.look.node, route: item.look.route,
                    isSelected: item.look.isSelected, canClose: item.look.canClose,
                    iconOnly: item.look.iconOnly, compact: item.look.compact, index: item.index,
                    onSelect: { tabs.select(tab.id) },
                    onClose: { Task { await tabs.close(tab.id) } },
                    onNavigate: { tab.navigation.show($0) }
                )
                // what a tab shows changes at once (its path becoming a title, its text becoming an icon); only its width moves
                .transaction { $0.animation = nil }
                .modifier(AnimatedWidth(width: item.width))
                .opacity(shown ? 1 : 0)
                .padding(.leading, item.gap ? TabLayout.spacing : 0)
                .allowsHitTesting(item.entry.phase != .leaving)
                .id(tab.id)
                .onAppear {
                    guard item.entry.phase == .entering else { return }
                    // after the frame that drew it at zero width has been committed: from there it grows
                    Task { @MainActor in
                        withAnimation(TabMotion.animation(reduceMotion: reduceMotion)) {
                            motion.settle(tab.id)
                            tick += 1
                        }
                    }
                }
            }
        }
        HStack(spacing: 0) {
            if layout.scrolls {
                ScrollViewReader { proxy in
                    ScrollView(.horizontal) { row }
                        .scrollIndicators(.hidden)
                        .frame(width: min(layout.contentWidth, available))
                        .onChange(of: tabs.selectedID) { proxy.scrollTo(tabs.selectedID) }
                        .onAppear { proxy.scrollTo(tabs.selectedID) }
                }
            } else {
                // the tabs fit, so there is nothing to scroll: they are laid out by the row itself, whose sizes the
                // animation moves (inside a scroll view they did not follow it)
                row
            }
            Button { tabs.newTab() } label: {
                Image(systemName: "plus")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(.secondary)
            }
            .toolbarIconButton()
            .padding(.leading, 4)
            .help("New Tab")
            .accessibilityLabel("New Tab")
            .accessibilityIdentifier("tabs.new")
            Spacer(minLength: 0)
        }
        // a tab that opened or closed: every size in this render, the tabs' widths and the strip's, takes the animation; a
        // window resize does not change the tabs, so it does not animate
        .animation(TabMotion.animation(reduceMotion: reduceMotion), value: ids)
        // `minWidth: 0` lets the row shrink the strip: its tabs are sized from the width it measures, so without it the
        // last measured width would be the least the strip could take
        .frame(minWidth: 0, maxWidth: .infinity)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .onChange(of: ids) {
            for id in motion.newlyLeaving() {
                Task {
                    try? await Task.sleep(for: TabMotion.lingerDuration)
                    motion.remove(id)
                    tick += 1
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("tabs.strip")
    }

    private func path(of tab: BrowserTab) -> TabPath {
        TabPath.make(route: tab.navigation.route) { id in
            sidebar.tree.node(id).map { node in
                let title = sidebar.displayTitle(of: node)
                return (title.isEmpty ? String(localized: "Untitled") : title, node.parentID)
            }
        }
    }
}

private struct TabButton: View {
    var path: TabPath
    var node: PageNode?
    var route: Route
    var isSelected: Bool
    var canClose: Bool
    /// An unselected tab in a crowded strip: the icon alone.
    var iconOnly: Bool
    /// The selected tab is narrower than its path: every parent goes into the "…" menu.
    var compact: Bool
    /// The tab's place among the window's tabs; `nil` for a tab that is closing.
    var index: Int?
    var onSelect: () -> Void
    var onClose: () -> Void
    var onNavigate: (Route) -> Void

    @Environment(\.vaultAccent) private var accent
    @State private var hovered = false

    var body: some View {
        HStack(spacing: TabLayout.partSpacing) {
            if iconOnly {
                Spacer(minLength: 0)
                icon
                Spacer(minLength: 0)
            } else {
                icon
                if isSelected {
                    location
                } else {
                    Text(path.title)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer(minLength: 0)
                }
                if canClose, isSelected || hovered {
                    Button(action: onClose) {
                        Image(systemName: "xmark")
                            .font(.system(size: 9, weight: .semibold))
                            .frame(width: TabLayout.closeWidth, height: TabLayout.closeWidth)
                            .contentShape(Rectangle())
                    }
                    .hoverRowButton()
                    .help("Close Tab")
                    .accessibilityLabel("Close \(path.title)")
                    .accessibilityIdentifier("tabs.close.\(index ?? -1)")
                }
            }
        }
        .font(.system(size: 12.5))
        .padding(.leading, iconOnly ? 0 : TabLayout.leadingPadding)
        .padding(.trailing, iconOnly ? 0 : TabLayout.trailingPadding)
        .frame(height: 28)
        .background(rowBackground(isSelected: isSelected, hovered: hovered, accent: accent))
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .onTapGesture(perform: onSelect)
        .help(isSelected ? "" : path.tooltip)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(path.title)
        .accessibilityHint(isSelected ? "" : path.tooltip)
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        .accessibilityHidden(index == nil)
        .accessibilityIdentifier("tabs.tab.\(index ?? -1)")
    }

    @ViewBuilder private var icon: some View {
        if let node {
            PageNodeIcon(node: node)
        } else {
            Image(systemName: route.systemImage)
                .foregroundStyle(.secondary)
                .frame(width: TabLayout.iconWidth)
        }
    }

    /// The parents, grey, each a button that opens its page in this tab, then the route's own title in semibold.
    @ViewBuilder private var location: some View {
        ForEach(Array(path.items(compact: compact).enumerated()), id: \.offset) { _, item in
            switch item {
            case .crumb(let crumb):
                CrumbButton(crumb: crumb) { onNavigate(crumb.route) }
                separator
            case .more(let crumbs):
                moreMenu(crumbs)
                separator
            case .current:
                Text(path.title)
                    .fontWeight(.semibold)
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(path.title)
                    .accessibilityIdentifier("toolbar.crumb.current")
                Spacer(minLength: 0)
            }
        }
    }

    private func moreMenu(_ crumbs: [TabPath.Crumb]) -> some View {
        Menu {
            ForEach(crumbs) { crumb in
                Button(crumb.title) { onNavigate(crumb.route) }
            }
        } label: {
            Text("…").foregroundStyle(.secondary)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(crumbs.map(\.title).joined(separator: " / "))
        .accessibilityIdentifier("toolbar.crumb.more")
    }

    private var separator: some View {
        Text("›").foregroundStyle(.tertiary).fixedSize().accessibilityHidden(true)
    }
}

/// A parent of the selected tab's page: grey, dark on hover.
private struct CrumbButton: View {
    var crumb: TabPath.Crumb
    var action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            Text(crumb.title)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: TabLayout.crumbMax, alignment: .leading)
                .fixedSize(horizontal: true, vertical: false)
        }
        .buttonStyle(.plain)
        .foregroundStyle(hovered ? .primary : .secondary)
        .onHover { hovered = $0 }
        .help(crumb.title)
        .accessibilityLabel(crumb.title)
        .accessibilityIdentifier("toolbar.crumb.\(crumb.id)")
    }
}
