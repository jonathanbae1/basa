import SwiftUI
#if os(macOS)
import AppKit
#endif

// New in Basa: the graph view, shown in the main window's detail column. It draws the nodes and links
// of `GraphModel.snapshot` at the positions the core's layout gave them (layout units around the origin) in a SwiftUI
// `Canvas`, with pan, zoom, an orphans toggle (off by default; the choice is kept in UserDefaults) and a local graph
// toggle (the page shown last and its neighbours). Nodes are coloured by `GraphModel.colorGroups`. Hovering a node
// highlights its links and shows its label; the page shown last and its neighbours are labeled as well, and a label that
// would overlap one already drawn is left out.
//
// The `Canvas` draw closure counts the nodes it fills and the links it strokes and hands the counts to
// `GraphDrawStats`. Nothing is culled by the viewport, so a node or link outside the visible area is still
// drawn and counted; the counts are the core's counts unless a node has a non-finite position or a link
// names a node the snapshot lacks. The visible label `\(n) nodes · \(m) links` shows the drawn counts.
//
// The graph fills the window. The shared header floats over it at the top (the node count is its count) with the
// toolbar as its actions in a rounded capsule: All or Local, find (the pages whose name holds what is typed stay lit, the
// others dim; Return opens the first), filter (the orphans toggle), zoom out, zoom in and fit. A small legend floats at the
// bottom left, with the counts. The placeholder shows until the first read ends, for a graph that has nothing yet.
//
// Accessibility identifiers: `graph.view`, `graph.header`, `graph.count`, `graph.canvas` (value: the drawn counts),
// `graph.counts` (the label), `graph.scope` (All or Local), `graph.find`, `graph.findField`, `graph.filter`, `graph.orphans`
// (the toggle in the filter), `graph.zoomIn`, `graph.zoomOut`, `graph.resetView`, `graph.legend`, `graph.error`.

/// The map between layout units and view points. The layout is fitted into the view with a margin, then the
/// user's zoom and pan are applied around the view's center.
struct GraphTransform: Sendable {
    var size: CGSize
    var extent: CGSize
    var scale: CGFloat
    var offset: CGSize

    static let margin: CGFloat = 32

    /// Points per layout unit.
    var pointsPerUnit: CGFloat {
        let availableWidth = max(size.width / 2 - Self.margin, 1)
        let availableHeight = max(size.height / 2 - Self.margin, 1)
        let fitX = extent.width > 0 ? availableWidth / extent.width : .infinity
        let fitY = extent.height > 0 ? availableHeight / extent.height : .infinity
        let fit = min(fitX, fitY)
        return (fit.isFinite ? fit : 1) * scale
    }

    func point(x: Double, y: Double) -> CGPoint {
        let k = pointsPerUnit
        return CGPoint(
            x: size.width / 2 + offset.width + CGFloat(x) * k,
            y: size.height / 2 + offset.height + CGFloat(y) * k
        )
    }

    static func zoomFactor(scrollDelta: CGFloat, precise: Bool) -> CGFloat {
        precise ? exp(scrollDelta * 0.01) : pow(1.25, scrollDelta)
    }

    @MainActor func zoomed(by factor: CGFloat, anchoredAt anchor: CGPoint) -> GraphTransform {
        var result = self
        result.scale = min(GraphModel.maxScale, max(GraphModel.minScale, scale * factor))
        let ratio = result.scale / scale
        let center = CGPoint(x: size.width / 2, y: size.height / 2)
        result.offset = CGSize(
            width: anchor.x - center.x - (anchor.x - center.x - offset.width) * ratio,
            height: anchor.y - center.y - (anchor.y - center.y - offset.height) * ratio
        )
        return result
    }
}

struct GraphView: View {
    var model: GraphModel

    @Environment(\.vaultAccent) private var accent

    @GestureState private var dragDelta = CGSize.zero
    @GestureState private var pinch: CGFloat = 1
    /// The id of the node under the pointer.
    @State private var hoveredNodeID: String?
    /// The first read of the graph has ended.
    @State private var loaded = false
    /// The find field is open, and what it holds.
    @State private var finding = false
    @State private var query = ""
    @State private var showFilter = false
    @FocusState private var findFocused: Bool

    var body: some View {
        Group {
            if !loaded, model.snapshot.nodes.isEmpty, model.errorMessage == nil {
                ScreenSkeleton()
            } else {
                graph
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("graph.view")
        .task {
            await model.reload()
            loaded = true
        }
    }

    private var graph: some View {
        GeometryReader { proxy in
            let transform = currentTransform(size: proxy.size)
            canvas(transform: transform)
                .gesture(panGesture)
                #if os(macOS)
                .background(GraphZoomInput { factor, anchor in
                    let before = currentTransform(size: proxy.size)
                    let after = before.zoomed(by: factor, anchoredAt: anchor)
                    model.zoom(by: after.scale / before.scale)
                    model.pan(by: CGSize(
                        width: after.offset.width - before.offset.width,
                        height: after.offset.height - before.offset.height
                    ))
                })
                #else
                .simultaneousGesture(zoomGesture)
                #endif
                .simultaneousGesture(
                    SpatialTapGesture().onEnded { tap in
                        if let node = node(at: tap.location, transform: transform) {
                            model.select(node: node)
                        }
                    }
                )
        }
        .clipped()
        .overlay(alignment: .top) {
            VStack(alignment: .leading, spacing: 6) {
                ScreenHeader(
                    title: String(localized: "Graph"), systemImage: Route.graph.systemImage, count: model.snapshot.nodes.count, identifier: "graph"
                ) { toolbar }
                if let message = model.errorMessage {
                    Text(message)
                        .font(.caption)
                        .foregroundStyle(.red)
                        .accessibilityIdentifier("graph.error")
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 12)
        }
        .overlay(alignment: .bottomLeading) { legend.padding(16) }
    }

    /// The floating toolbar: a rounded capsule over the canvas.
    private var toolbar: some View {
        HStack(spacing: 2) {
            Picker("Scope", selection: Binding(get: { model.isLocal }, set: { local in Task { await model.setLocal(local) } })) {
                Text("All").tag(false)
                Text("Local").tag(true)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .controlSize(.small)
            .fixedSize()
            .padding(.horizontal, 4)
            .disabled(model.navigation.lastPageID == nil && !model.isLocal)
            .help("All pages, or only the page shown last and the pages linked to it")
            .accessibilityLabel("Scope")
            .accessibilityIdentifier("graph.scope")
            if finding {
                HStack(spacing: 4) {
                    TextField("Find a page", text: $query)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .frame(width: 140)
                        .focused($findFocused)
                        .onAppear { findFocused = true }
                        .onSubmit(openFirstMatch)
                        .onExitCommand(perform: closeFind)
                        .accessibilityIdentifier("graph.findField")
                    if let matches {
                        Text("\(matches.count)")
                            .font(.system(size: 11))
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(Color.primary.opacity(0.06), in: Capsule())
            }
            ScreenIconButton(title: String(localized: "Find"), systemImage: "magnifyingglass", identifier: "graph.find") {
                if finding { closeFind() } else { finding = true }
            }
            ScreenIconButton(title: String(localized: "Filter"), systemImage: "line.3.horizontal.decrease", identifier: "graph.filter") {
                showFilter.toggle()
            }
            .popover(isPresented: $showFilter, arrowEdge: .bottom) {
                Toggle("Show pages with no links", isOn: orphansBinding)
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .padding(14)
                    .accessibilityIdentifier("graph.orphans")
            }
            ScreenIconButton(title: String(localized: "Zoom out"), systemImage: "minus.magnifyingglass", identifier: "graph.zoomOut") {
                model.zoom(by: 0.8)
            }
            ScreenIconButton(title: String(localized: "Zoom in"), systemImage: "plus.magnifyingglass", identifier: "graph.zoomIn") {
                model.zoom(by: 1.25)
            }
            ScreenIconButton(
                title: String(localized: "Fit to window"), systemImage: "arrow.up.left.and.down.right.magnifyingglass", identifier: "graph.resetView"
            ) {
                model.resetViewport()
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 3)
        .background(.regularMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(Color.primary.opacity(0.1)))
        .shadow(color: .black.opacity(0.08), radius: 6, y: 2)
    }

    /// What the colours and lines mean, drawn from what the graph on the screen holds, and the drawn counts.
    private var legend: some View {
        let nodes = model.snapshot.nodes
        let hasTags = nodes.contains { $0.kind == .tag }
        let hasChildren = model.snapshot.links.contains { $0.kind == .child }
        return HStack(spacing: 12) {
            legendItem(String(localized: "Page")) { Circle().fill(Self.palette[0]).frame(width: 8, height: 8) }
            if hasTags {
                legendItem(String(localized: "Tag")) { Circle().fill(Self.tagColor).frame(width: 8, height: 8) }
            }
            if model.navigation.lastPageID != nil {
                legendItem(String(localized: "Current page")) { Circle().strokeBorder(Color.primary, lineWidth: 2).frame(width: 9, height: 9) }
            }
            legendItem(String(localized: "Link")) { Rectangle().fill(Color.secondary.opacity(0.6)).frame(width: 14, height: 1) }
            if hasChildren {
                legendItem(String(localized: "Parent and child")) {
                    Path { path in
                        path.move(to: .zero)
                        path.addLine(to: CGPoint(x: 14, y: 0))
                    }
                    .stroke(Color.secondary.opacity(0.6), style: StrokeStyle(lineWidth: 1, dash: [3, 2]))
                    .frame(width: 14, height: 1)
                }
            }
            GraphCountsLabel(stats: model.stats)
        }
        .font(.system(size: 11))
        .foregroundStyle(.secondary)
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.regularMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(Color.primary.opacity(0.1)))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("graph.legend")
    }

    private func legendItem(_ title: String, @ViewBuilder mark: () -> some View) -> some View {
        HStack(spacing: 5) {
            mark()
            Text(title)
        }
    }

    /// The nodes whose name holds what the find field has; `nil` while it is closed or empty.
    private var matches: Set<String>? {
        let needle = query.trimmingCharacters(in: .whitespaces)
        guard finding, !needle.isEmpty else { return nil }
        return Set(model.snapshot.nodes.filter { $0.label.localizedCaseInsensitiveContains(needle) }.map(\.id))
    }

    private func closeFind() {
        finding = false
        query = ""
    }

    /// Return in the find field opens the first page it found.
    private func openFirstMatch() {
        guard let matches, let node = model.snapshot.nodes.first(where: { matches.contains($0.id) && $0.pageID != nil }) else { return }
        model.select(node: node)
    }

    private var orphansBinding: Binding<Bool> {
        Binding(
            get: { model.showOrphans },
            set: { show in
                UserDefaults.standard.set(show, forKey: GraphModel.orphansKey)
                Task { await model.setOrphans(show) }
            }
        )
    }

    private func currentTransform(size: CGSize) -> GraphTransform {
        GraphTransform(
            size: size,
            extent: model.extent,
            scale: min(GraphModel.maxScale, max(GraphModel.minScale, model.scale * pinch)),
            offset: CGSize(width: model.offset.width + dragDelta.width, height: model.offset.height + dragDelta.height)
        )
    }

    private func canvas(transform: GraphTransform) -> some View {
        // Everything the draw closure reads is captured here as a value, so the closure does not touch the
        // model while SwiftUI renders.
        let nodes = model.snapshot.nodes
        let links = model.snapshot.links
        let groups = model.colorGroups
        let selected = model.navigation.lastPageID
        let matches = self.matches
        let hovered = hoveredNodeID
        let accent = accent
        let stats = model.stats
        return Canvas { context, _ in
            let result = GraphView.draw(
                nodes: nodes, links: links, groups: groups, selected: selected, hovered: hovered, matches: matches, accent: accent,
                transform: transform, in: &context
            )
            stats.record(nodes: result.nodes, links: result.links)
        }
        .onContinuousHover { phase in
            switch phase {
            case .active(let location):
                let id = node(at: location, transform: transform)?.id
                if id != hoveredNodeID { hoveredNodeID = id }
            case .ended:
                hoveredNodeID = nil
            }
        }
        .accessibilityElement()
        .accessibilityLabel("Graph")
        .accessibilityValue("\(nodes.count) nodes, \(links.count) links")
        .accessibilityIdentifier("graph.canvas")
    }

    private var panGesture: some Gesture {
        DragGesture(minimumDistance: 4)
            .updating($dragDelta) { value, state, _ in state = value.translation }
            .onEnded { value in model.pan(by: value.translation) }
    }

    private var zoomGesture: some Gesture {
        MagnifyGesture()
            .updating($pinch) { value, state, _ in state = value.magnification }
            .onEnded { value in model.zoom(by: value.magnification) }
    }

    /// The node under `location`, the front-most one when circles overlap.
    private func node(at location: CGPoint, transform: GraphTransform) -> GraphNode? {
        for node in model.snapshot.nodes.reversed() where node.x.isFinite && node.y.isFinite {
            let center = transform.point(x: node.x, y: node.y)
            let radius = max(Self.radius(of: node), 8)
            if hypot(center.x - location.x, center.y - location.y) <= radius { return node }
        }
        return nil
    }

    // MARK: Drawing

    static func radius(of node: GraphNode) -> CGFloat {
        4 + min(6, CGFloat(node.degree).squareRoot() * 1.5)
    }

    /// The node colors: violets and indigos around the brand accent (hue 247°), so that the top-level groups stay
    /// apart by hue and lightness while the graph keeps one color family.
    private static let palette: [Color] = [
        Color(hue: 247 / 360, saturation: 0.62, brightness: 0.94),
        Color(hue: 228 / 360, saturation: 0.55, brightness: 0.92),
        Color(hue: 266 / 360, saturation: 0.55, brightness: 0.92),
        Color(hue: 285 / 360, saturation: 0.50, brightness: 0.90),
        Color(hue: 214 / 360, saturation: 0.50, brightness: 0.90),
        Color(hue: 305 / 360, saturation: 0.45, brightness: 0.88),
        Color(hue: 238 / 360, saturation: 0.75, brightness: 0.82),
        Color(hue: 258 / 360, saturation: 0.35, brightness: 0.98),
    ]

    /// Tag nodes and their links stand out from the pages with a magenta violet.
    private static let tagColor = Color(hue: 320 / 360, saturation: 0.55, brightness: 0.92)

    /// A stable color per top-level group. `hashValue` is randomized per process, so the bytes are summed.
    static func color(forGroup group: String, kind: GraphNodeKind) -> Color {
        if kind == .tag { return tagColor }
        let sum = group.utf8.reduce(0) { ($0 &* 31 &+ Int($1)) % 360 }
        return palette[sum % palette.count]
    }

    /// Draws the graph and returns how many nodes and links it drew. A node counts when its circle is filled,
    /// a link when its line is stroked; neither is skipped for being outside the view. The hovered node's links are
    /// highlighted. Labels are drawn after every circle, in order of importance (the hovered node, the selected page,
    /// its neighbours, then the best-linked pages), and a label that would overlap one already drawn is left out. Every
    /// node is a candidate when the graph is small or zoomed in; otherwise the hovered node, the selected page with its
    /// neighbours and the eight best-linked pages are.
    static func draw(
        nodes: [GraphNode],
        links: [GraphLink],
        groups: [String: String],
        selected: PageID?,
        hovered: String?,
        matches: Set<String>? = nil,
        accent: Color,
        transform: GraphTransform,
        in context: inout GraphicsContext
    ) -> (nodes: Int, links: Int) {
        var positions: [String: CGPoint] = [:]
        positions.reserveCapacity(nodes.count)
        for node in nodes where node.x.isFinite && node.y.isFinite {
            positions[node.id] = transform.point(x: node.x, y: node.y)
        }

        let selectedIDs = Set(nodes.filter { $0.pageID != nil && $0.pageID == selected }.map(\.id))
        var neighbours: Set<String> = []
        for link in links {
            if selectedIDs.contains(link.source) { neighbours.insert(link.target) }
            if selectedIDs.contains(link.target) { neighbours.insert(link.source) }
        }

        var linksDrawn = 0
        for link in links {
            guard let from = positions[link.source], let to = positions[link.target] else { continue }
            var path = Path()
            path.move(to: from)
            path.addLine(to: to)
            if let hovered, link.source == hovered || link.target == hovered {
                context.stroke(path, with: .color(accent), lineWidth: 2)
            } else {
                switch link.kind {
                case .link:
                    context.stroke(path, with: .color(.secondary.opacity(0.6)), lineWidth: 1)
                case .child:
                    context.stroke(path, with: .color(.secondary.opacity(0.4)), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                case .tag:
                    context.stroke(path, with: .color(tagColor.opacity(0.5)), lineWidth: 1)
                }
            }
            linksDrawn += 1
        }

        var nodesDrawn = 0
        for node in nodes {
            guard let center = positions[node.id] else { continue }
            let radius = radius(of: node)
            let circle = Path(ellipseIn: CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2))
            let fill = color(forGroup: groups[node.id] ?? node.group, kind: node.kind)
            // while the find field holds something, the pages that do not match dim and the ones that do get a ring
            let found = matches?.contains(node.id) ?? true
            context.fill(circle, with: .color(found ? fill : fill.opacity(0.2)))
            if matches != nil, found {
                context.stroke(circle.strokedPath(StrokeStyle(lineWidth: 1)), with: .color(accent), lineWidth: 2)
            }
            if let pageID = node.pageID, pageID == selected {
                context.stroke(circle.strokedPath(StrokeStyle(lineWidth: 1)), with: .color(.primary), lineWidth: 2)
            }
            nodesDrawn += 1
        }

        // every node is a candidate only when zoomed in or the graph is small, so 50 names do not hide the shape
        let showAll = nodes.count <= 20 || transform.scale >= 1.5
        let bestLinked = Set(nodes.filter { $0.degree > 1 }.sorted { $0.degree > $1.degree }.prefix(8).map(\.id))
        func rank(_ node: GraphNode) -> Int {
            if node.id == hovered { return 0 }
            if matches?.contains(node.id) == true { return 1 }
            if selectedIDs.contains(node.id) { return 1 }
            if neighbours.contains(node.id) { return 2 }
            return 3
        }
        let candidates = nodes
            .filter {
                positions[$0.id] != nil && (matches == nil ? (showAll || rank($0) < 3 || bestLinked.contains($0.id)) : rank($0) < 2)
            }
            .sorted { (rank($0), -$0.degree) < (rank($1), -$1.degree) }
        var placed: [CGRect] = []
        for node in candidates {
            guard let center = positions[node.id] else { continue }
            let emphasized = rank(node) < 2
            let label = context.resolve(Text(node.label).font(emphasized ? .caption.weight(.semibold) : .caption2))
            let size = label.measure(in: CGSize(width: 240, height: 40))
            let at = CGPoint(x: center.x, y: center.y + radius(of: node) + 7)
            let frame = CGRect(x: at.x - size.width / 2, y: at.y - size.height / 2, width: size.width, height: size.height)
            // the hovered node's label is always drawn; any other gives way to one already placed
            if rank(node) > 0, placed.contains(where: { $0.insetBy(dx: -3, dy: -1).intersects(frame) }) { continue }
            placed.append(frame)
            context.draw(label, at: at, anchor: .center)
        }
        return (nodesDrawn, linksDrawn)
    }
}

#if os(macOS)
/// Observes only events over the canvas without becoming the hit-test target for taps or drags.
private struct GraphZoomInput: NSViewRepresentable {
    var zoom: (CGFloat, CGPoint) -> Void

    func makeNSView(context: Context) -> InputView {
        InputView()
    }

    func updateNSView(_ view: InputView, context: Context) {
        view.zoom = zoom
    }

    final class InputView: NSView {
        var zoom: (CGFloat, CGPoint) -> Void = { _, _ in }
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor); self.monitor = nil }
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .magnify]) { [weak self] event in
                guard let self, event.window === self.window else { return event }
                let point = self.convert(event.locationInWindow, from: nil)
                guard self.bounds.contains(point) else { return event }
                let anchor = CGPoint(x: point.x, y: self.isFlipped ? point.y : self.bounds.height - point.y)
                let factor: CGFloat
                if event.type == .magnify {
                    factor = max(0.01, 1 + event.magnification)
                } else {
                    factor = GraphTransform.zoomFactor(
                        scrollDelta: event.scrollingDeltaY, precise: event.hasPreciseScrollingDeltas
                    )
                }
                self.zoom(factor, anchor)
                return nil
            }
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        deinit {
            if let monitor { NSEvent.removeMonitor(monitor) }
        }
    }
}
#endif

/// The visible `\(n) nodes · \(m) links` text, from the counts the draw closure recorded.
private struct GraphCountsLabel: View {
    var stats: GraphDrawStats

    var body: some View {
        Text("\(stats.nodesDrawn) nodes · \(stats.linksDrawn) links")
            .font(.caption2)
            .foregroundStyle(.secondary)
            .monospacedDigit()
            .accessibilityIdentifier("graph.counts")
    }
}

#Preview("Graph") {
    GraphView(model: GraphModel(store: FakeVaultStore(), tabs: Tabs()))
        .frame(width: 420, height: 360)
}
