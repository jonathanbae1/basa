package dev.basa.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.round
import kotlin.math.sin

object PixelCell {
    const val solid = 7
    private val shapes: List<List<FloatArray>> = listOf(
        emptyList(),
        listOf(floatArrayOf(2f, 2f, 1f, 1f)),
        listOf(floatArrayOf(2f, 1f, 1f, 1f), floatArrayOf(2f, 3f, 1f, 1f)),
        listOf(floatArrayOf(1f, 2f, 3f, 1f)),
        listOf(floatArrayOf(1f, 1f, 3f, 1f), floatArrayOf(1f, 3f, 3f, 1f)),
        listOf(floatArrayOf(1f, 2f, 3f, 1f), floatArrayOf(2f, 1f, 1f, 1f), floatArrayOf(2f, 3f, 1f, 1f)),
        listOf(
            floatArrayOf(1f, 0f, 1f, 5f), floatArrayOf(3f, 0f, 1f, 5f),
            floatArrayOf(0f, 1f, 1f, 1f), floatArrayOf(2f, 1f, 1f, 1f), floatArrayOf(4f, 1f, 1f, 1f),
            floatArrayOf(0f, 3f, 1f, 1f), floatArrayOf(2f, 3f, 1f, 1f), floatArrayOf(4f, 3f, 1f, 1f),
        ),
        listOf(floatArrayOf(0f, 0f, 5f, 5f)),
    )

    fun add(path: Path, level: Int, origin: Offset, side: Float) {
        val parts = shapes[level.coerceIn(0, shapes.lastIndex)]
        val cell = side / 6f
        for (part in parts) {
            val left = origin.x + part[0] * cell
            val top = origin.y + part[1] * cell
            path.addRect(androidx.compose.ui.geometry.Rect(left, top, left + part[2] * cell, top + part[3] * cell))
        }
    }
}

@Composable
private fun ambientElapsed(active: Boolean): Float? {
    if (!active || LocalReduceMotion.current) return null
    var elapsed by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(active) {
        val start = withFrameNanos { it }
        var last = 0f
        while (true) {
            withFrameNanos { now ->
                val seconds = (now - start) / 1_000_000_000f
                if (seconds - last >= 0.15f) {
                    last = seconds
                    elapsed = seconds
                }
            }
        }
    }
    return elapsed
}

@Composable
fun PixelField(symbol: ImageVector? = null, modifier: Modifier = Modifier, ripple: Boolean = false) {
    val colors = LocalBasaColors.current
    val elapsed = ambientElapsed(active = true)
    val stream = if (symbol == null) 0 else {
        val sum = symbol.name.toByteArray(Charsets.UTF_8).sumOf { it.toInt() and 0xFF }
        1 + sum % (Grid.streams.size - 1)
    }
    Box(
        modifier = modifier.fillMaxWidth().height((17 * 6).dp).clipToBounds().clearAndSetSemantics {},
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val side = 6.dp.toPx()
            val rows = Grid.rows
            val cols = Grid.cols
            val left = round((size.width - cols * side) / 2f)
            val first = max(0, floor(-left / side).toInt())
            val last = min(cols, kotlin.math.ceil((size.width - left) / side).toInt().coerceAtMost(cols))
            val drift = elapsed?.let { Grid.Drift(it.toDouble()) }
            val sagePath = Path()
            val upperPath = Path()
            val brightPath = Path()
            val dimPath = Path()
            for (row in 0 until rows) {
                for (col in first until max(first, last)) {
                    val at = Offset(left + col * side, row * side)
                    if (symbol == null && Grid.slab(col, row) != null) {
                        if (Grid.slab(col, row) == true) PixelCell.add(sagePath, PixelCell.solid, at, side)
                        else PixelCell.add(upperPath, PixelCell.solid, at, side)
                    } else if (symbol != null || !Grid.besideSlab(col, row)) {
                        val (level, isBright) = Grid.current(col, row, stream, drift, ripple)
                        if (isBright) PixelCell.add(brightPath, level, at, side)
                        else PixelCell.add(dimPath, level, at, side)
                    }
                }
            }
            drawPath(sagePath, colors.sage)
            drawPath(upperPath, colors.ink)
            drawPath(brightPath, colors.sage.copy(alpha = 0.85f))
            drawPath(dimPath, colors.secondary)
        }
        if (symbol != null) {
            Icon(
                imageVector = symbol,
                contentDescription = null,
                tint = colors.ink,
                modifier = Modifier.size(30.dp),
            )
        }
    }
}

@Composable
fun HomeSkyStamp(hour: Int, modifier: Modifier = Modifier) {
    val colors = LocalBasaColors.current
    val elapsed = ambientElapsed(active = true)
    val sky = Sky.forHour(hour)
    val density = LocalDensity.current
    val side = with(density) { 54.dp.toPx() }
    Canvas(modifier.size(54.dp).clearAndSetSemantics {}) {
        val cell = side / 9f
        for ((y, line) in sky.art.withIndex()) {
            for ((x, mark) in line.withIndex()) {
                val cellValue = sky.cell(x, y, mark, elapsed?.toDouble(), colors) ?: continue
                val path = Path()
                PixelCell.add(path, cellValue.first, Offset(x * cell, y * cell), cell)
                drawPath(path, cellValue.second)
            }
        }
    }
}

@Composable
fun AssistantNotebookMascot(modifier: Modifier = Modifier) {
    val colors = LocalBasaColors.current
    val elapsed = ambientElapsed(active = true)
    val coverAlpha = if (colors.dark) 0.42f else 0.25f
    Canvas(modifier.size(60.dp, 48.dp).clearAndSetSemantics {}) {
        val density = this
        val cell = size.width / 20f
        val blink = elapsed?.let { ((it.toDouble() % 5.1) in 4.75..<4.93) } ?: false
        val sparkWave = elapsed?.let { breath(it.toDouble(), 3.6) }
        val hasArms = sparkWave?.let { it >= 0.08 } ?: true
        val sparkScale = sparkWave?.let { if (hasArms) 0.72f + 0.68f * it.toFloat() else 0.65f } ?: 1f
        val ink = Path()
        val cover = Path()
        val bookmark = Path()
        val sparkle = Path()
        for ((y, line) in notebookStamp.withIndex()) {
            for ((x, mark) in line.withIndex()) {
                val rect = androidx.compose.ui.geometry.Rect(x * cell, y * cell, (x + 1) * cell, (y + 1) * cell)
                if (blink && y == 7 && (x == 6 || x == 11)) {
                    cover.addRect(rect)
                } else if (y <= 2 && x >= 16) {
                    if (mark == '+' && (hasArms || (x == 17 && y == 1))) sparkle.addRect(rect)
                } else {
                    when (mark) {
                        '#' -> ink.addRect(rect)
                        '+' -> cover.addRect(rect)
                        ':' -> bookmark.addRect(rect)
                    }
                }
            }
        }
        drawPath(ink, colors.ink)
        drawPath(cover, colors.accent.copy(alpha = coverAlpha))
        drawPath(bookmark, colors.accent)
        drawPath(sparkle, colors.accent.copy(alpha = min(0.85f, coverAlpha * sparkScale)))
    }
}

private val notebookStamp = listOf(
    "                 +  ",
    "   ##########   +++ ",
    "  #..........#   +  ",
    " #.###########      ",
    " #:#+++++++##+#     ",
    " #:#+++++++##+#     ",
    " #:#++++++++++#     ",
    " #:#++#++++#++#     ",
    " #:#++#++++#++#     ",
    " #:#++++++++++#     ",
    " #:#++++##++++#     ",
    " #:#++++++++++#     ",
    "  ############      ",
    "     #     #        ",
    "    ##     ##       ",
    "                    ",
)

private fun breath(elapsed: Double, period: Double, offset: Double = 0.0): Double =
    (1 - cos((elapsed / period + offset) * 2 * Math.PI)) / 2

private enum class Sky {
    Morning, Afternoon, Night;

    val art: List<String>
        get() = when (this) {
            Morning -> listOf(
                "....#....", ".#.....#.", ".........", "#..###..#", "..#####..",
                ".#######.", "+++++++++", ".+++++++.", "...+++...",
            )
            Afternoon -> listOf(
                "....#....", ".#.....#.", "...###...", "..#####..", "#.#####.#",
                "..#####..", "...###...", ".#.....#.", "....#....",
            )
            Night -> listOf(
                "...##..+.", "..##.....", ".###...+.", ".###.....", ".####....",
                ".#####..#", "..######.", "...####..", ".........",
            )
        }

    fun cell(x: Int, y: Int, mark: Char, elapsed: Double?, colors: BasaColors): Pair<Int, Color>? {
        val isLit = mark == '#'
        if (!isLit && mark != '+') return null
        fun muted(alpha: Double): Color = colors.secondary.copy(alpha = min(1.0, alpha / 0.6).toFloat())
        if (elapsed == null) return if (isLit) PixelCell.solid to colors.accent else 5 to muted(0.6)
        return when (this) {
            Night -> if (isLit) {
                PixelCell.solid to colors.accent
            } else {
                val glow = if (y == 0) breath(elapsed, 4.2) else breath(elapsed, 5.4, 0.42)
                when {
                    glow < 0.14 -> 1 to muted(0.45)
                    glow < 0.58 -> 5 to muted(0.62)
                    else -> 5 to colors.accent.copy(alpha = 0.78f)
                }
            }
            Morning -> if (isLit) {
                if (y > 1 && x != 0 && x != 8) {
                    PixelCell.solid to colors.accent
                } else {
                    val glow = breath(elapsed, 4.4, if (y == 1) 0.5 else 0.0)
                    PixelCell.solid to colors.accent.copy(alpha = (0.68 + 0.32 * glow).toFloat())
                }
            } else {
                val glow = (sin(x * 0.7 + y * 1.1 - elapsed * 1.15) + 1) / 2
                val level = if (glow < 0.32) 3 else if (glow < 0.66) 4 else 5
                level to muted(0.45 + 0.25 * glow)
            }
            Afternoon -> {
                val isCardinal = (x == 4 && (y == 0 || y == 8)) || (y == 4 && (x == 0 || x == 8))
                val isDiagonal = (x == 1 || x == 7) && (y == 1 || y == 7)
                if (isCardinal || isDiagonal) {
                    val glow = breath(elapsed, 4.8, if (isDiagonal) 0.5 else 0.0)
                    PixelCell.solid to colors.accent.copy(alpha = (0.62 + 0.38 * glow).toFloat())
                } else {
                    PixelCell.solid to colors.accent
                }
            }
        }
    }

    companion object {
        fun forHour(hour: Int): Sky = when (hour) {
            in 5..<12 -> Morning
            in 12..<18 -> Afternoon
            else -> Night
        }
    }
}

private object Grid {
        const val side = 6f
        const val cols = 100
        const val rows = 17
        val streams: List<Pair<Float, Float>> = listOf(
            4f to 5f, 32f to 0f, 24f to 9f, 18f to 1f, 18f to 3f, 34f to 5f, 22f to 2f,
        )

        class Drift(elapsed: Double) {
            val x: Float = ((elapsed * 0.11).mod(1024.0)).toFloat()
            val y: Float = (sin(elapsed * 0.32) * 0.06).toFloat()
            val phase: Float = (elapsed * 1.4).toFloat()
        }

        fun slab(col: Int, row: Int): Boolean? {
            val x = col - (cols - 13) / 2
            val y = row - (rows - 15) / 2
            if (x !in 0 until 13) return null
            val tiers = arrayOf(intArrayOf(0, 5, 4, 0), intArrayOf(6, 9, 2, 0), intArrayOf(10, 15, 3, 3))
            val index = tiers.indexOfFirst { tier ->
                val (top, end, cut, tail) = tier
                y in top until end && x + y - top >= cut && 12 - x + end - 1 - y >= tail
            }
            return if (index < 0) null else index == 2
        }

        fun besideSlab(col: Int, row: Int): Boolean =
            col - (cols - 13) / 2 in -1..13 && row - (rows - 15) / 2 in -1..15

        fun current(col: Int, row: Int, stream: Int, drift: Drift?, ripples: Boolean): Pair<Int, Boolean> {
            val (left, top) = streams[stream]
            val qx = col * 0.045f + left - (drift?.x ?: 0f)
            val qy = row * 0.12f + top + (drift?.y ?: 0f)
            val bend = noise(qx * 0.8f, qy * 0.8f)
            var n = noise(qx + bend * 2.2f, qy + bend * 2.2f) * 0.65f +
                noise(qx * 2.7f - bend, qy * 2.7f - bend) * 0.35f
            val x = col + 0.5f - cols / 2f
            val y = row + 0.5f - rows / 2f
            val distance = hypot(x / 5.5f, y / 5.5f)
            val room = if (stream == 0) 1f else smooth((distance - 0.75f) / 0.7f)
            if (ripples && drift != null) {
                n = min(1f, max(0f, n + sin((distance * 3.2 - drift.phase).toDouble()).toFloat() * 0.032f * room))
            }
            val fade = smooth((cols / 2f - abs(x)) / 30f) * smooth((rows / 2f - abs(y)) / 5.5f)
            val level = min(6f, max(0f, (n - 0.33f) * 17f * room * fade))
            return level.toInt() to (n > 0.64f)
        }

        private fun smooth(value: Float): Float {
            val v = min(1f, max(0f, value))
            return v * v * (3 - 2 * v)
        }

        private fun noise(x: Float, y: Float): Float {
            fun fraction(v: Float): Float = v - floor(v)
            fun hash(cellX: Float, cellY: Float): Float {
                val a = fraction(cellX * 123.34f)
                val b = fraction(cellY * 456.21f)
                val d = a * (a + 45.32f) + b * (b + 45.32f)
                return fraction((a + d) * (b + d))
            }
            fun mix(a: Float, b: Float, t: Float): Float = a + (b - a) * t
            val i = floor(x)
            val j = floor(y)
            val u = smooth(x - i)
            val v = smooth(y - j)
            return mix(
                mix(hash(i, j), hash(i + 1, j), u),
                mix(hash(i, j + 1), hash(i + 1, j + 1), u),
                v,
            )
        }
}
