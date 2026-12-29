package dev.basa.android.graph

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableDoubleState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.graphColors
import kotlin.math.max

@Stable
internal class GraphViewport(
    private val scaleState: MutableDoubleState,
    private val panXState: MutableDoubleState,
    private val panYState: MutableDoubleState,
) {
    var widthDp: Double = 0.0
        private set
    var heightDp: Double = 0.0
        private set

    val scale: Double get() = scaleState.doubleValue
    val panX: Double get() = panXState.doubleValue
    val panY: Double get() = panYState.doubleValue
    val view: GraphView get() = GraphView(scale, panX, panY)

    fun update(next: GraphView) {
        if (!next.scale.isFinite() || !next.panX.isFinite() || !next.panY.isFinite()) return
        scaleState.doubleValue = next.scale
        panXState.doubleValue = next.panX
        panYState.doubleValue = next.panY
    }

    fun reset() = update(GraphView())

    fun zoom(factor: Double) {
        update(zoomAround(view, 0.0, 0.0, factor))
    }

    fun centerOn(scene: GraphScene, node: GraphScene.Node) {
        val nextScale = max(scale, 2.0).coerceIn(0.4, 12.0)
        val fit = graphFit(scene, widthDp, heightDp)
        update(GraphView(nextScale, -node.x * fit * nextScale, -node.y * fit * nextScale))
    }

    fun setSize(scene: GraphScene?, width: Double, height: Double) {
        if (width <= 0.0 || height <= 0.0) return
        if (width == widthDp && height == heightDp) return
        val oldFit = if (scene != null && widthDp > 0.0 && heightDp > 0.0) graphFit(scene, widthDp, heightDp) else 0.0
        widthDp = width
        heightDp = height
        if (scene != null && oldFit > 0.0) {
            // Keep the same world point at the view centre when a fold changes the fit.
            val newFit = graphFit(scene, width, height)
            if (newFit > 0.0 && newFit != oldFit) {
                val ratio = newFit / oldFit
                update(GraphView(scale, panX * ratio, panY * ratio))
            }
        }
    }
}

@Composable
internal fun rememberGraphViewport(): GraphViewport {
    val scale = rememberSaveable { mutableDoubleStateOf(1.0) }
    val panX = rememberSaveable { mutableDoubleStateOf(0.0) }
    val panY = rememberSaveable { mutableDoubleStateOf(0.0) }
    return remember(scale, panX, panY) { GraphViewport(scale, panX, panY) }
}

@Composable
internal fun GraphCanvas(
    scene: GraphScene,
    selectedId: String?,
    focusId: String?,
    matchMask: BooleanArray?,
    termActive: Boolean,
    viewport: GraphViewport,
    onSelect: (String?) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalBasaColors.current
    val palette = graphColors()
    val densityPx = LocalDensity.current.density
    val labelStyle = MaterialTheme.typography.labelSmall
    val measurer = rememberTextMeasurer(cacheSize = 256)
    val labelCache = remember(measurer, labelStyle, colors.ink) {
        LabelCache(measurer, labelStyle.copy(color = colors.ink))
    }
    val batches = remember(scene, selectedId) { buildBatches(scene, selectedId) }
    val plan = remember(scene, selectedId, matchMask, termActive) {
        buildLabelPlan(scene, selectedId, matchMask, termActive)
    }
    val labelRects = remember(scene) { FloatArray(scene.nodes.size * 4) }
    val centers = remember(scene) { FloatArray(scene.nodes.size * 2) }
    val ordinaryPath = remember { Path() }
    val strongPath = remember { Path() }
    val tapState = remember { TapState() }
    val latestScene by rememberUpdatedState(scene)
    val latestOnSelect by rememberUpdatedState(onSelect)
    val latestDensity by rememberUpdatedState(densityPx)
    val compact = scene.nodes.size <= 40
    val selectedIndex = selectedId?.let { scene.index[it] } ?: -1

    Canvas(
        modifier = modifier
            .fillMaxSize()
            .clipToBounds()
            .onSizeChanged { size ->
                if (size.width > 0 && size.height > 0) {
                    viewport.setSize(
                        latestScene,
                        size.width / densityPx.toDouble(),
                        size.height / densityPx.toDouble(),
                    )
                }
            }
            .pointerInput(Unit) {
                detectTapGestures(
                    onPress = { tapState.moved = false },
                    onTap = { position ->
                        if (!tapState.moved) {
                            val width = viewport.widthDp
                            val height = viewport.heightDp
                            if (width > 0.0 && height > 0.0) {
                                val transform = latestScene.transform(width, height, viewport.view)
                                val hit = latestScene.nearest(
                                    transform,
                                    position.x / latestDensity.toDouble(),
                                    position.y / latestDensity.toDouble(),
                                )
                                latestOnSelect(hit?.id)
                            }
                        }
                    },
                )
            }
            .pointerInput(Unit) {
                detectTransformGestures(panZoomLock = false) { centroid, pan, zoom, _ ->
                    if (pan != Offset.Zero || zoom != 1f) {
                        tapState.moved = true
                        val cx = centroid.x / latestDensity.toDouble() - viewport.widthDp / 2.0
                        val cy = centroid.y / latestDensity.toDouble() - viewport.heightDp / 2.0
                        viewport.update(
                            zoomAround(
                                viewport.view,
                                cx,
                                cy,
                                zoom.toDouble(),
                                pan.x / latestDensity.toDouble(),
                                pan.y / latestDensity.toDouble(),
                            ),
                        )
                    }
                }
            },
    ) {
        val view = viewport.view
        val transform = scene.transform(viewport.widthDp, viewport.heightDp, view)
        val d = density
        val zoomPx = (transform.zoom * d).toFloat()
        val ox = size.width / 2f + (transform.panX * d).toFloat()
        val oy = size.height / 2f + (transform.panY * d).toFloat()
        val ordinary = batches.first
        val strong = batches.second

        fun segments(batch: SegmentBatch, path: Path) {
            path.reset()
            val w = batch.world
            var i = 0
            while (i + 3 < w.size) {
                path.moveTo(ox + w[i] * zoomPx, oy + w[i + 1] * zoomPx)
                path.lineTo(ox + w[i + 2] * zoomPx, oy + w[i + 3] * zoomPx)
                i += 4
            }
        }

        segments(ordinary, ordinaryPath)
        drawPath(
            ordinaryPath,
            colors.secondary.copy(alpha = if (selectedId == null) 0.35f else 0.14f),
            style = Stroke(width = 1f * d),
        )
        if (strong.world.isNotEmpty()) {
            segments(strong, strongPath)
            drawPath(strongPath, colors.accent.copy(alpha = 0.8f), style = Stroke(width = 1.5f * d))
        }

        val nodes = scene.nodes
        for (i in nodes.indices) {
            val node = nodes[i]
            val point = transform.toScreen(node)
            val sx = (point.x * d).toFloat()
            val sy = (point.y * d).toFloat()
            centers[i * 2] = sx
            centers[i * 2 + 1] = sy
            if (point.x < -60.0 || point.x > transform.widthDp + 60.0 ||
                point.y < -30.0 || point.y > transform.heightDp + 30.0
            ) {
                continue
            }
            val boosted = i == selectedIndex || node.id == focusId
            val radius = node.radius * if (boosted) 1.5 else 1.0
            val color = if (node.isTag) colors.muted else palette[(node.colorIndex ?: 0) % palette.size]
            drawCircle(
                color = color.copy(alpha = if (plan.lit[i]) 1f else 0.2f),
                radius = (radius * d).toFloat(),
                center = Offset(sx, sy),
            )
        }

        val labelled = view.scale > 1.6 || compact
        var placed = 0
        for (idx in plan.order) {
            val always = plan.always[idx]
            val near = plan.near[idx]
            val zoomOnly = plan.zoom[idx]
            if (!(always || near || (zoomOnly && labelled))) continue
            val node = nodes[idx]
            val sx = centers[idx * 2]
            val sy = centers[idx * 2 + 1]
            if (sx < -60f * d || sx > transform.widthDp.toFloat() * d + 60f * d ||
                sy < -30f * d || sy > transform.heightDp.toFloat() * d + 30f * d
            ) {
                continue
            }
            val layout = labelCache.layout(node.label)
            val w = layout.size.width.toFloat()
            val h = layout.size.height.toFloat()
            val boosted = idx == selectedIndex || node.id == focusId
            val radius = node.radius * if (boosted) 1.5 else 1.0
            val left = sx - w / 2f
            val top = sy + (radius * d).toFloat() + 6f * d
            var collides = false
            for (p in 0 until placed) {
                val base = p * 4
                if (left < labelRects[base + 2] && labelRects[base] < left + w &&
                    top < labelRects[base + 3] && labelRects[base + 1] < top + h
                ) {
                    collides = true
                    break
                }
            }
            if (collides) continue
            val base = placed * 4
            labelRects[base] = left
            labelRects[base + 1] = top
            labelRects[base + 2] = left + w
            labelRects[base + 3] = top + h
            placed++
            drawText(layout, topLeft = Offset(left, top))
        }
    }
}

private class TapState {
    var moved: Boolean = false
}

private class LabelCache(private val measurer: TextMeasurer, private val style: TextStyle) {
    private val entries = object : LinkedHashMap<String, TextLayoutResult>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, TextLayoutResult>?): Boolean = size > 512
    }

    fun layout(label: String): TextLayoutResult = entries.getOrPut(label) {
        measurer.measure(AnnotatedString(label), style, softWrap = false, maxLines = 1)
    }
}

private class SegmentBatch(val world: FloatArray)

private fun buildBatches(scene: GraphScene, selectedId: String?): Pair<SegmentBatch, SegmentBatch> {
    val selected = selectedId?.let { scene.index[it] }
    val plain = ArrayList<Float>(scene.links.size * 4)
    val strong = ArrayList<Float>()
    for (link in scene.links) {
        val a = scene.nodes[link.from]
        val b = scene.nodes[link.to]
        val bright = selected != null && (link.from == selected || link.to == selected)
        val target = if (bright) strong else plain
        target.add(a.x.toFloat())
        target.add(a.y.toFloat())
        target.add(b.x.toFloat())
        target.add(b.y.toFloat())
    }
    return SegmentBatch(plain.toFloatArray()) to SegmentBatch(strong.toFloatArray())
}

private class LabelPlan(
    val order: IntArray,
    val lit: BooleanArray,
    val always: BooleanArray,
    val near: BooleanArray,
    val zoom: BooleanArray,
)

private fun buildLabelPlan(
    scene: GraphScene,
    selectedId: String?,
    matchMask: BooleanArray?,
    termActive: Boolean,
): LabelPlan {
    val n = scene.nodes.size
    val selected = selectedId?.let { scene.index[it] } ?: -1
    val neighborIds = selectedId?.let { scene.neighbors[it] }.orEmpty()
    val lit = BooleanArray(n)
    val always = BooleanArray(n)
    val near = BooleanArray(n)
    val zoom = BooleanArray(n)
    val priorities = IntArray(n)
    for (i in 0 until n) {
        val node = scene.nodes[i]
        val found = matchMask?.getOrNull(i) == true
        val isSelected = i == selected
        val isNear = neighborIds.contains(node.id)
        lit[i] = when {
            found -> true
            termActive -> false
            else -> selected < 0 || isSelected || isNear
        }
        always[i] = found || isSelected
        near[i] = !always[i] && lit[i] && isNear
        zoom[i] = !always[i] && !near[i] && lit[i]
        priorities[i] = when {
            isSelected -> 0
            found -> 1
            near[i] -> 2
            else -> 3
        }
    }
    val order = (0 until n).sortedBy { priorities[it] }.toIntArray()
    return LabelPlan(order, lit, always, near, zoom)
}
