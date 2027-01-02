import SwiftUI

/// The links between pages. The core lays the graph out; this draws it and moves the view over it.
struct ShellGraph: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// The page the graph is drawn around; nil shows the whole vault.
    let focus: String?
    @AppStorage("graph.orphans") private var orphans = true
    @AppStorage("graph.tags") private var tags = false
    @AppStorage("graph.hierarchy") private var hierarchy = false
    @AppStorage("graph.depth") private var depth = 1
    @State private var scene: GraphScene?
    @State private var scale: CGFloat = 1
    @State private var offset = CGSize.zero
    @State private var startScale: CGFloat?
    @State private var startOffset: CGSize?
    @State private var selected: String?
    @State private var query = ""
    @State private var searching = false
    @State private var size = CGSize.zero

    var body: some View {
        VStack(spacing: 0) {
            toolbar
            ZStack(alignment: .bottom) {
                if let scene {
                    if scene.nodes.isEmpty {
                        ArtworkUnavailableView("Nothing to draw", systemImage: "point.3.connected.trianglepath.dotted",
                                               description: Text("Link pages to each other to see them here."))
                    } else { canvas(scene) }
                } else { DelayedActivityMark(.waiting).frame(maxWidth: .infinity, maxHeight: .infinity) }
                if let node = scene?.nodes.first(where: { $0.id == selected }) { card(node) }
            }
        }
        .task(id: Request(focus: focus, orphans: orphans, tags: tags, hierarchy: hierarchy, depth: depth, generation: workspace.generation)) {
            let options = FfiGraphOptions(orphans: orphans, tags: tags, hierarchy: hierarchy, focus: focus, depth: UInt32(depth))
            do {
                let next = try await workspace.perform { GraphScene($0.graph(options: options)) }
                guard !Task.isCancelled else { return }
                scene = next
                if !next.nodes.contains(where: { $0.id == selected }) { selected = nil }
            } catch { workspace.report(error) }
        }
    }

    private struct Request: Equatable {
        let focus: String?, orphans: Bool, tags: Bool, hierarchy: Bool, depth: Int, generation: UInt64
    }

    private var toolbar: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                if let focus {
                    Text("Around \(workspace.title(of: focus))").font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                    Spacer(minLength: 8)
                    Button("Show all") { workspace.go(.graph(nil)) }.font(.subheadline.weight(.medium)).frame(minHeight: 44)
                } else {
                    Text(verbatim: scene.map { String(localized: "\($0.nodes.count) pages · \($0.links.count) links") } ?? " ")
                        .font(.subheadline).foregroundStyle(.secondary).monospacedDigit()
                    Spacer(minLength: 8)
                }
                Button {
                    searching.toggle()
                    if !searching { query = "" }
                } label: { ShellSymbol(searching ? "xmark" : "magnifyingglass") }
                    .accessibilityLabel(searching ? "Close search" : "Find a page")
                Button { fit() } label: { ShellSymbol("arrow.up.left.and.down.right.magnifyingglass") }
                    .accessibilityLabel("Fit the graph")
                Menu {
                    Toggle("Pages with no links", isOn: $orphans)
                    Toggle("Tags", isOn: $tags)
                    Toggle("Subpages", isOn: $hierarchy)
                    if focus != nil { Picker("Distance", selection: $depth) { ForEach(1..<5) { Text("\($0)").tag($0) } } }
                } label: { ShellSymbol("line.3.horizontal.decrease") }.accessibilityLabel("Filter the graph")
            }
            if searching {
                TextField("Find a page", text: $query).textFieldStyle(.roundedBorder).autocorrectionDisabled()
                    .submitLabel(.search).onSubmit(showFirstMatch).padding(.bottom, 6)
            }
        }
        .buttonStyle(.plain).padding(.leading, 20).padding(.trailing, 12)
    }

    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func canvas(_ scene: GraphScene) -> some View {
        let term = term, selected = selected
        let near = selected.flatMap { scene.neighbors[$0] }
        return Canvas { context, size in
            let place = transform(scene, in: size)
            var lines = Path(), strong = Path()
            for link in scene.links {
                let from = scene.nodes[link.from], to = scene.nodes[link.to]
                let bright = from.id == selected || to.id == selected
                func add(_ path: inout Path) {
                    path.move(to: place(from.point))
                    path.addLine(to: place(to.point))
                }
                if bright { add(&strong) } else { add(&lines) }
            }
            context.stroke(lines, with: .color(.secondary.opacity(selected == nil ? 0.35 : 0.14)), lineWidth: 1)
            context.stroke(strong, with: .color(Color.basaAccent.opacity(0.8)), lineWidth: 1.5)
            let labelled = scale > 1.6 || scene.nodes.count <= 40
            for node in scene.nodes {
                let center = place(node.point)
                guard center.x > -60, center.x < size.width + 60, center.y > -30, center.y < size.height + 30 else { continue }
                let found = !term.isEmpty && node.label.localizedStandardContains(term)
                let lit = found || (term.isEmpty && (selected == nil || node.id == selected || near?.contains(node.id) == true))
                let radius = node.radius * (node.id == selected || node.id == focus ? 1.5 : 1)
                context.fill(Path(ellipseIn: CGRect(x: center.x - radius, y: center.y - radius, width: radius * 2, height: radius * 2)),
                             with: .color(node.color.opacity(lit ? 1 : 0.2)))
                if found || node.id == selected || (lit && (labelled || near != nil)) {
                    context.draw(Text(node.label).font(.caption2).foregroundStyle(.primary), at: CGPoint(x: center.x, y: center.y + radius + 9))
                }
            }
        }
        .contentShape(Rectangle())
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
        .gesture(DragGesture(minimumDistance: 6).onChanged { drag in
            let start = startOffset ?? offset
            startOffset = start
            offset = CGSize(width: start.width + drag.translation.width, height: start.height + drag.translation.height)
        }.onEnded { _ in startOffset = nil })
        .simultaneousGesture(MagnifyGesture().onChanged { pinch in
            let start = startScale ?? scale
            startScale = start
            zoom(to: start * pinch.magnification, around: pinch.startLocation)
        }.onEnded { _ in startScale = nil })
        .simultaneousGesture(SpatialTapGesture(count: 1).onEnded { tap in
            let hit = node(at: tap.location, in: scene)
            if hit?.id != selected { Feedback.selection() }
            self.selected = hit?.id
        })
        .accessibilityRepresentation {
            List(scene.nodes) { node in
                Button(node.label) { open(node) }.accessibilityValue("\(node.degree) links")
            }
        }
        .accessibilityIdentifier("graph.canvas")
    }

    /// Fits the layout in the view at scale 1, then applies the person's zoom and pan.
    private func transform(_ scene: GraphScene, in size: CGSize) -> (CGPoint) -> CGPoint {
        let fit = min((size.width / 2 - 36) / max(scene.extent.width, 1), (size.height / 2 - 48) / max(scene.extent.height, 1), 2.5)
        let k = max(fit, 0.01) * scale
        return { CGPoint(x: size.width / 2 + offset.width + $0.x * k, y: size.height / 2 + offset.height + $0.y * k) }
    }

    private func zoom(to value: CGFloat, around point: CGPoint) {
        let next = min(12, max(0.4, value)), ratio = next / scale
        let x = point.x - size.width / 2, y = point.y - size.height / 2
        offset = CGSize(width: x - (x - offset.width) * ratio, height: y - (y - offset.height) * ratio)
        scale = next
    }

    private func fit() {
        withAnimation(reduceMotion ? nil : .snappy(duration: 0.24)) {
            scale = 1
            offset = .zero
        }
    }

    private func node(at point: CGPoint, in scene: GraphScene) -> GraphScene.Node? {
        let place = transform(scene, in: size)
        // A finger covers more than a dot: take the nearest within a touch's reach.
        return scene.nodes.map { node in (node, hypot(place(node.point).x - point.x, place(node.point).y - point.y)) }
            .filter { $0.1 <= max(22, $0.0.radius) }.min { $0.1 < $1.1 }?.0
    }

    private func showFirstMatch() {
        guard let scene, let node = scene.nodes.first(where: { $0.label.localizedStandardContains(term) }) else { return }
        selected = node.id
        scale = max(scale, 2)
        let place = transform(scene, in: size)(node.point)
        offset.width += size.width / 2 - place.x
        offset.height += size.height / 2 - place.y
    }

    private func open(_ node: GraphScene.Node) {
        if let page = node.pageID { workspace.open(page) } else { workspace.go(.tag(String(node.id.drop { $0 == "#" }))) }
    }

    private func card(_ node: GraphScene.Node) -> some View {
        HStack(spacing: 4) {
            VStack(alignment: .leading, spacing: 2) {
                Text(node.label).font(.headline).lineLimit(2)
                Text(node.degree == 1 ? "1 link" : "\(node.degree) links").font(.footnote).foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            if let page = node.pageID, page != focus {
                Button { workspace.go(.graph(page)) } label: { ShellSymbol("scope") }.accessibilityLabel("Show the graph around this page")
            }
            Button("Open") { open(node) }.buttonStyle(.borderedProminent).accessibilityIdentifier("graph.open")
        }
        .padding(.leading, 16).padding(.trailing, 10).padding(.vertical, 8)
        .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 20))
        .padding(.horizontal, 20).padding(.bottom, 12)
    }
}

/// The graph in the shape it is drawn from: links as positions in `nodes`, every point finite.
private struct GraphScene: Sendable {
    struct Node: Identifiable, Sendable {
        let id: String
        let label: String
        let pageID: String?
        let degree: UInt32
        let point: CGPoint
        let color: Color
        var radius: CGFloat { 4 + min(CGFloat(degree).squareRoot() * 1.5, 6) }
    }
    struct Link: Sendable { let from: Int, to: Int }

    let nodes: [Node]
    let links: [Link]
    let neighbors: [String: Set<String>]
    /// Half the width and height of the layout around its origin.
    let extent: CGSize

    init(_ graph: FfiGraph) {
        let palette: [Color] = [.blue, .green, .orange, Color(.graphOlive), .pink, .teal, Color(.graphSlate), .brown, Color(.graphPine), .red]
        // Pages under one top-level page share a color, given in the order the groups appear.
        var groups: [String: Int] = [:]
        nodes = graph.nodes.filter { $0.x.isFinite && $0.y.isFinite }.map { node in
            let group = groups[node.group] ?? groups.count
            groups[node.group] = group
            return Node(id: node.id, label: node.label, pageID: node.pageId, degree: node.degree, point: CGPoint(x: node.x, y: node.y),
                        color: node.kind == .tag ? .gray : palette[group % palette.count])
        }
        let index = Dictionary(uniqueKeysWithValues: nodes.enumerated().map { ($0.element.id, $0.offset) })
        links = graph.links.compactMap { link in
            guard let from = index[link.source], let to = index[link.target] else { return nil }
            return Link(from: from, to: to)
        }
        var near: [String: Set<String>] = [:]
        for link in graph.links {
            near[link.source, default: []].insert(link.target)
            near[link.target, default: []].insert(link.source)
        }
        neighbors = near
        extent = nodes.reduce(into: CGSize.zero) { size, node in
            size.width = max(size.width, abs(node.point.x))
            size.height = max(size.height, abs(node.point.y))
        }
    }
}
