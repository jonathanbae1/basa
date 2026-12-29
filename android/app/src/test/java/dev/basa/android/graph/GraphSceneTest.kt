package dev.basa.android.graph

import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiGraph
import uniffi.basa_ffi.FfiGraphLink
import uniffi.basa_ffi.FfiGraphLinkKind
import uniffi.basa_ffi.FfiGraphNode
import uniffi.basa_ffi.FfiGraphNodeKind

class GraphSceneTest {
    private fun node(
        id: String,
        label: String = id,
        kind: FfiGraphNodeKind = FfiGraphNodeKind.PAGE,
        pageId: String? = if (kind == FfiGraphNodeKind.PAGE) id else null,
        degree: UInt = 0u,
        group: String = "root",
        x: Double = 0.0,
        y: Double = 0.0,
    ) = FfiGraphNode(
        id = id,
        label = label,
        kind = kind,
        pageId = pageId,
        degree = degree,
        group = group,
        x = x,
        y = y,
    )

    private fun link(source: String, target: String, kind: FfiGraphLinkKind = FfiGraphLinkKind.LINK) =
        FfiGraphLink(source = source, target = target, kind = kind)

    @Test
    fun buildSceneDropsNonfiniteAndMissingEndpoints() {
        val graph = FfiGraph(
            nodes = listOf(
                node("a", x = 3.0, y = -2.0, group = "g1"),
                node("bad", x = Double.NaN, y = 1.0, group = "g2"),
                node("bad2", x = 1.0, y = Double.POSITIVE_INFINITY, group = "g3"),
                node("b", x = -4.0, y = 5.0, group = "g1"),
                node("#tag", kind = FfiGraphNodeKind.TAG, label = "tag", x = 2.0, y = 2.0, group = "g2"),
            ),
            links = listOf(
                link("a", "b"),
                link("a", "bad"),
                link("bad", "b"),
                link("a", "ghost"),
                link("b", "#tag", FfiGraphLinkKind.TAG),
            ),
        )

        val scene = buildScene(graph)

        assertEquals(listOf("a", "b", "#tag"), scene.nodes.map { it.id })
        assertEquals(mapOf("a" to 0, "b" to 1, "#tag" to 2), scene.index)
        assertEquals(listOf(GraphScene.Link(0, 1), GraphScene.Link(1, 2)), scene.links)
        assertEquals(setOf("b"), scene.neighbors["a"])
        assertEquals(setOf("a", "#tag"), scene.neighbors["b"])
        assertEquals(setOf("b"), scene.neighbors["#tag"])
        assertEquals(4.0, scene.extentX, 0.0)
        assertEquals(5.0, scene.extentY, 0.0)
        assertEquals(2, scene.pageCount)
        assertEquals(1, scene.tagCount)
    }

    @Test
    fun buildSceneColorsGroupsInFirstSeenOrderAndLeavesTagsNeutral() {
        val nodes = (0 until 12).map { i ->
            node("p$i", group = if (i == 0) "g0" else if (i == 1) "g1" else "g0", x = i.toDouble(), y = 0.0)
        } + node("#t", kind = FfiGraphNodeKind.TAG, label = "t", group = "g9", x = 0.0, y = 0.0)
        val scene = buildScene(FfiGraph(nodes = nodes, links = emptyList()))

        assertEquals(0, scene.node("p0")?.colorIndex)
        assertEquals(1, scene.node("p1")?.colorIndex)
        assertEquals(0, scene.node("p2")?.colorIndex)
        assertNull(scene.node("#t")?.colorIndex)
        assertTrue(scene.node("#t")?.isTag == true)
        assertEquals(0, scene.nodes[0].colorIndex)
        val tenth = buildScene(
            FfiGraph(
                nodes = (0 until 11).map { i -> node("g$i", group = "group$i") },
                links = emptyList(),
            ),
        )
        assertEquals(0, tenth.nodes[10].colorIndex)
        assertEquals(9, tenth.nodes[9].colorIndex)
    }

    @Test
    fun radiusGrowsWithDegreeAndCaps() {
        val scene = buildScene(
            FfiGraph(
                nodes = listOf(
                    node("zero", degree = 0u),
                    node("one", degree = 1u),
                    node("many", degree = 1000u),
                ),
                links = emptyList(),
            ),
        )
        assertEquals(4.0, scene.node("zero")!!.radius, 1e-9)
        assertEquals(5.5, scene.node("one")!!.radius, 1e-9)
        assertEquals(10.0, scene.node("many")!!.radius, 1e-9)
    }

    @Test
    fun matchMaskAndFirstMatchTrimAndIgnoreCase() {
        val scene = buildScene(
            FfiGraph(
                nodes = listOf(
                    node("a", label = "Alpha"),
                    node("b", label = "beta"),
                    node("c", label = "Alphabet"),
                ),
                links = emptyList(),
            ),
        )
        assertNull(scene.matchMask("   "))
        assertNull(scene.firstMatch(" "))
        val mask = scene.matchMask("  ALP ")!!
        assertTrue(mask[0])
        assertFalse(mask[1])
        assertTrue(mask[2])
        assertEquals("c", scene.firstMatch(" alphabet ")?.id)
        assertEquals("a", scene.firstMatch("ALPHA")?.id)
        assertNull(scene.firstMatch("missing"))
    }

    @Test
    fun fitAndTransformFollowTheDocumentedFormula() {
        val scene = buildScene(
            FfiGraph(
                nodes = listOf(node("a", x = 100.0, y = 50.0), node("b", x = -100.0, y = -50.0)),
                links = emptyList(),
            ),
        )
        assertEquals(2.5, graphFit(scene, 2000.0, 2000.0), 1e-9)
        assertEquals(0.01, graphFit(scene, 10.0, 10.0), 1e-9)
        val expected = minOf((400.0 / 2 - 36.0) / 100.0, (300.0 / 2 - 48.0) / 50.0)
        assertEquals(expected, graphFit(scene, 400.0, 300.0), 1e-9)

        val transform = scene.transform(400.0, 300.0, GraphView(scale = 1.5, panX = 10.0, panY = -4.0))
        val point = transform.toScreen(100.0, 50.0)
        assertEquals(200.0 + 10.0 + 100.0 * expected * 1.5, point.x, 1e-9)
        assertEquals(150.0 - 4.0 + 50.0 * expected * 1.5, point.y, 1e-9)
    }

    @Test
    fun zoomAroundKeepsTheWorldPointUnderTheCentroidStill() {
        val scene = buildScene(
            FfiGraph(
                nodes = listOf(node("a", x = 40.0, y = -30.0), node("b", x = -80.0, y = 60.0)),
                links = emptyList(),
            ),
        )
        val width = 360.0
        val height = 640.0
        val view = GraphView(scale = 1.2, panX = 25.0, panY = -40.0)
        val before = scene.transform(width, height, view)
        val centroidScreen = GraphPoint(120.0, 300.0)
        val centroidX = centroidScreen.x - width / 2.0
        val centroidY = centroidScreen.y - height / 2.0
        // The world point currently under the centroid:
        val worldX = (centroidX - view.panX) / before.zoom
        val worldY = (centroidY - view.panY) / before.zoom

        val zoomed = zoomAround(view, centroidX, centroidY, 1.8)
        val after = scene.transform(width, height, zoomed)
        val anchored = after.toScreen(worldX, worldY)
        assertEquals(centroidScreen.x, anchored.x, 1e-6)
        assertEquals(centroidScreen.y, anchored.y, 1e-6)
        assertEquals(1.2 * 1.8, zoomed.scale, 1e-9)

        // Pan delta shifts the result by exactly that much.
        val panned = zoomAround(zoomed, centroidX, centroidY, 1.0, deltaX = 12.0, deltaY = -7.0)
        val pannedPoint = scene.transform(width, height, panned).toScreen(worldX, worldY)
        assertEquals(centroidScreen.x + 12.0, pannedPoint.x, 1e-6)
        assertEquals(centroidScreen.y - 7.0, pannedPoint.y, 1e-6)
    }

    @Test
    fun zoomClampsToRangeAndIgnoresBadInput() {
        val start = GraphView(scale = 1.0)
        assertEquals(12.0, zoomAround(start, 0.0, 0.0, 100.0).scale, 0.0)
        assertEquals(0.4, zoomAround(start, 0.0, 0.0, 0.001).scale, 0.0)
        assertEquals(start, zoomAround(start, 0.0, 0.0, Double.NaN))
        assertEquals(start, zoomAround(start, 0.0, 0.0, 0.0))
        assertEquals(12.0, zoomAround(GraphView(scale = 11.0), 0.0, 0.0, 2.0).scale, 0.0)
    }

    @Test
    fun nearestHitUsesTheRenderedTransformAndPicksTheClosestNode() {
        val scene = buildScene(
            FfiGraph(
                nodes = listOf(
                    node("a", x = 0.0, y = 0.0),
                    node("b", x = 20.0, y = 0.0),
                    node("c", x = -120.0, y = 0.0),
                ),
                links = emptyList(),
            ),
        )
        val view = GraphView(scale = 1.6, panX = 15.0, panY = -10.0)
        val transform = scene.transform(400.0, 600.0, view)
        val a = transform.toScreen(scene.node("a")!!)
        val b = transform.toScreen(scene.node("b")!!)

        // A tap just inside the radius of the nearest dot hits it.
        assertEquals("a", scene.nearest(transform, a.x + 8.0, a.y + 6.0)?.id)
        // Between the two dots the closer one wins.
        val between = GraphPoint((a.x + b.x) / 2.0 + 0.5, a.y)
        assertEquals("b", scene.nearest(transform, between.x, between.y)?.id)
        // Far from every dot clears the selection.
        assertNull(scene.nearest(transform, a.x + 200.0, a.y + 200.0))
        // Within 24 dp of the exact centre still hits, and past it misses.
        assertEquals("a", scene.nearest(transform, a.x - 23.0, a.y)?.id)
        assertNull(scene.nearest(transform, a.x - 24.5, a.y))
    }

    @Test
    fun pinchAroundANodeKeepsItsHitAtTheSameScreenPoint() {
        val scene = buildScene(
            FfiGraph(
                nodes = listOf(node("a", x = 30.0, y = 20.0), node("b", x = -50.0, y = -40.0)),
                links = listOf(link("a", "b")),
            ),
        )
        val width = 360.0
        val height = 640.0
        val start = GraphView(scale = 1.0, panX = 10.0, panY = -5.0)
        val screenA = scene.transform(width, height, start).toScreen(scene.node("a")!!)
        val centroidX = screenA.x - width / 2.0
        val centroidY = screenA.y - height / 2.0

        val pinched = zoomAround(start, centroidX, centroidY, 1.7)
        val after = scene.transform(width, height, pinched)
        assertEquals("a", scene.nearest(after, screenA.x, screenA.y)?.id)
        val screenAfter = after.toScreen(scene.node("a")!!)
        assertEquals(screenA.x, screenAfter.x, 1e-6)
        assertEquals(screenA.y, screenAfter.y, 1e-6)
    }

    @Test
    fun foldKeepsTheWorldPointAtTheCentre() {
        val scene = buildScene(
            FfiGraph(
                nodes = listOf(node("a", x = 90.0, y = 40.0), node("b", x = -60.0, y = -20.0)),
                links = emptyList(),
            ),
        )
        val view = GraphView(scale = 1.4, panX = 33.0, panY = -21.0)
        val oldFit = graphFit(scene, 400.0, 600.0)
        val newFit = graphFit(scene, 700.0, 500.0)
        val resized = GraphView(view.scale, view.panX * newFit / oldFit, view.panY * newFit / oldFit)
        val oldCenterWorld = GraphPoint(-view.panX / (oldFit * view.scale), -view.panY / (oldFit * view.scale))
        val after = scene.transform(700.0, 500.0, resized).toScreen(oldCenterWorld.x, oldCenterWorld.y)
        assertEquals(350.0, after.x, 1e-6)
        assertEquals(250.0, after.y, 1e-6)
        assertNotNull(scene.node("a"))
        assertTrue(abs(newFit - oldFit) > 1e-9)
    }
}
