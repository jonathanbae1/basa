package dev.basa.android.graph

import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt
import uniffi.basa_ffi.FfiGraph
import uniffi.basa_ffi.FfiGraphNodeKind

internal class GraphScene(
    val nodes: List<Node>,
    val links: List<Link>,
    val neighbors: Map<String, Set<String>>,
    val extentX: Double,
    val extentY: Double,
    val index: Map<String, Int>,
) {
    val pageCount: Int get() = nodes.count { !it.isTag }
    val tagCount: Int get() = nodes.size - pageCount

    class Node(
        val id: String,
        val label: String,
        val pageId: String?,
        val degree: UInt,
        val x: Double,
        val y: Double,
        val isTag: Boolean,
        val colorIndex: Int?,
    ) {
        val radius: Double = 4.0 + min(1.5 * sqrt(degree.toDouble()), 6.0)
    }

    data class Link(val from: Int, val to: Int)

    fun node(id: String?): Node? = id?.let { index[it] }?.let { nodes[it] }

    fun matchMask(term: String): BooleanArray? {
        val trimmed = term.trim()
        if (trimmed.isEmpty()) return null
        return BooleanArray(nodes.size) { nodes[it].label.contains(trimmed, ignoreCase = true) }
    }

    fun firstMatch(term: String): Node? {
        val trimmed = term.trim()
        if (trimmed.isEmpty()) return null
        return nodes.firstOrNull { it.label.contains(trimmed, ignoreCase = true) }
    }
}

internal fun buildScene(graph: FfiGraph): GraphScene {
    // Pages under one top-level page share a color, numbered in first-seen order.
    val groups = HashMap<String, Int>()
    val nodes = ArrayList<GraphScene.Node>(graph.nodes.size)
    for (node in graph.nodes) {
        if (!node.x.isFinite() || !node.y.isFinite()) continue
        val group = groups.getOrPut(node.group) { groups.size }
        val isTag = node.kind == FfiGraphNodeKind.TAG
        nodes += GraphScene.Node(
            id = node.id,
            label = node.label,
            pageId = node.pageId,
            degree = node.degree,
            x = node.x,
            y = node.y,
            isTag = isTag,
            colorIndex = if (isTag) null else group % 10,
        )
    }
    val index = HashMap<String, Int>(nodes.size)
    nodes.forEachIndexed { i, node -> index.putIfAbsent(node.id, i) }
    val links = ArrayList<GraphScene.Link>(graph.links.size)
    val neighbors = HashMap<String, MutableSet<String>>()
    for (link in graph.links) {
        val from = index[link.source] ?: continue
        val to = index[link.target] ?: continue
        links += GraphScene.Link(from, to)
        neighbors.getOrPut(nodes[from].id) { LinkedHashSet() }.add(nodes[to].id)
        neighbors.getOrPut(nodes[to].id) { LinkedHashSet() }.add(nodes[from].id)
    }
    val extentX = nodes.maxOfOrNull { abs(it.x) } ?: 0.0
    val extentY = nodes.maxOfOrNull { abs(it.y) } ?: 0.0
    return GraphScene(nodes, links, neighbors, extentX, extentY, index)
}

internal data class GraphView(val scale: Double = 1.0, val panX: Double = 0.0, val panY: Double = 0.0)

internal data class GraphPoint(val x: Double, val y: Double)

internal class GraphTransform(
    val widthDp: Double,
    val heightDp: Double,
    val fit: Double,
    val scale: Double,
    val panX: Double,
    val panY: Double,
) {
    val zoom: Double = fit * scale

    fun toScreen(x: Double, y: Double): GraphPoint =
        GraphPoint(widthDp / 2.0 + panX + x * zoom, heightDp / 2.0 + panY + y * zoom)

    fun toScreen(node: GraphScene.Node): GraphPoint = toScreen(node.x, node.y)
}

internal fun graphFit(scene: GraphScene, widthDp: Double, heightDp: Double): Double {
    val fit = min(
        (widthDp / 2.0 - 36.0) / max(scene.extentX, 1.0),
        (heightDp / 2.0 - 48.0) / max(scene.extentY, 1.0),
    )
    return fit.coerceIn(0.01, 2.5)
}

internal fun GraphScene.transform(widthDp: Double, heightDp: Double, view: GraphView): GraphTransform =
    GraphTransform(widthDp, heightDp, graphFit(this, widthDp, heightDp), view.scale, view.panX, view.panY)

internal fun zoomAround(
    view: GraphView,
    centroidX: Double,
    centroidY: Double,
    zoom: Double,
    deltaX: Double = 0.0,
    deltaY: Double = 0.0,
): GraphView {
    if (!zoom.isFinite() || zoom <= 0.0) return view
    val next = (view.scale * zoom).coerceIn(0.4, 12.0)
    val ratio = next / view.scale
    val panX = centroidX - (centroidX - view.panX) * ratio + deltaX
    val panY = centroidY - (centroidY - view.panY) * ratio + deltaY
    if (!panX.isFinite() || !panY.isFinite()) return view
    return GraphView(next, panX, panY)
}

internal const val GRAPH_TAP_RADIUS_DP = 24.0

internal fun GraphScene.nearest(transform: GraphTransform, xDp: Double, yDp: Double): GraphScene.Node? {
    var best: GraphScene.Node? = null
    var bestDistance = Double.POSITIVE_INFINITY
    for (node in nodes) {
        val point = transform.toScreen(node)
        val dx = point.x - xDp
        val dy = point.y - yDp
        val distance = sqrt(dx * dx + dy * dy)
        if (distance <= GRAPH_TAP_RADIUS_DP && distance < bestDistance) {
            best = node
            bestDistance = distance
        }
    }
    return best
}
