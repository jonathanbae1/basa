package dev.basa.android.meetings

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalReduceMotion
import dev.basa.android.ui.PixelCell
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/** Loudness of the written sound in three bands, sampled at 50 Hz for the last five seconds. */
class MeetingMeter {
    data class Bands(val low: Float, val mid: Float, val high: Float) {
        fun max(): Float = max(low, max(mid, high))
    }

    private val lock = Any()
    private val values = Array(CAPACITY) { Bands(0f, 0f, 0f) }
    private var total = 0
    private var slow = 0f
    private var fast = 0f
    private var energyLow = 0f
    private var energyMid = 0f
    private var energyHigh = 0f
    private var filled = 0
    private var shown = Bands(0f, 0f, 0f)

    /** 16 kHz samples, in the order they were written to the file. */
    fun add(samples: ShortArray, count: Int) {
        if (count <= 0) return
        for (index in 0 until count) {
            val value = samples[index] / 32_768f
            slow += 0.111f * (value - slow)
            fast += 0.544f * (value - fast)
            val low = slow
            val mid = fast - slow
            val high = value - fast
            energyLow += low * low
            energyMid += mid * mid
            energyHigh += high * high
            filled += 1
            if (filled == WINDOW) finishWindow()
        }
    }

    private fun finishWindow() {
        val divisor = filled.toFloat()
        val meanLow = energyLow / divisor
        val meanMid = energyMid / divisor
        val meanHigh = energyHigh / divisor
        val low = level(meanLow, -52f)
        val mid = level(meanMid, -52f)
        val high = level(meanHigh, -62f)
        shown = Bands(
            shown.low + (if (low > shown.low) 0.65f else 0.16f) * (low - shown.low),
            shown.mid + (if (mid > shown.mid) 0.65f else 0.16f) * (mid - shown.mid),
            shown.high + (if (high > shown.high) 0.65f else 0.16f) * (high - shown.high),
        )
        energyLow = 0f
        energyMid = 0f
        energyHigh = 0f
        filled = 0
        synchronized(lock) {
            values[total % CAPACITY] = shown
            total += 1
        }
    }

    private fun level(mean: Float, quietest: Float): Float =
        ((10f * log10(max(mean, 1e-9f)) - quietest) / 40f).coerceIn(0f, 1f)

    /** Copies the readings oldest first and returns how many windows were ever produced. */
    fun read(out: Array<Bands>): Int = synchronized(lock) {
        for (index in out.indices) out[index] = values[(total + index) % CAPACITY]
        total
    }

    companion object {
        const val RATE = 50
        const val CAPACITY = 256
        private const val WINDOW = 320
    }
}

/**
 * Decorative waveform of written audio, newest at the trailing edge. Silence is a row of dots; it never draws
 * more than was heard. Screen readers get time and status as text elsewhere.
 */
@Composable
fun MeetingWave(
    meter: MeetingMeter?,
    paused: Boolean,
    compact: Boolean = false,
    modifier: Modifier = Modifier,
) {
    val colors = LocalBasaColors.current
    val reduceMotion = LocalReduceMotion.current
    val trace = remember { WaveTrace() }
    val opacity = if (paused) (if (colors.dark) 0.75f else 0.45f) else 1f
    val accent = if (paused) colors.muted else colors.accent
    val rest = colors.muted
    if (reduceMotion) {
        var tick by remember { mutableStateOf(0) }
        LaunchedEffect(meter, paused) {
            while (true) {
                if (!paused && meter != null) trace.advance(meter, 0.25f)
                tick += 1
                delay(250)
            }
        }
        Canvas(modifier.clearAndSetSemantics { }) {
            tick
            val height = min(size.height, if (compact) 4f else 8f)
            if (size.width <= 0f || height <= 0f) return@Canvas
            val top = (size.height - height) / 2f
            val radius = CornerRadius(height / 2f)
            drawRoundRect(color = rest.copy(alpha = 0.2f * opacity), topLeft = Offset(0f, top), size = Size(size.width, height), cornerRadius = radius)
            val level = if (paused) 0f else trace.latest
            if (level > 0.02f) {
                val width = max(height, size.width * level)
                drawRoundRect(color = accent.copy(alpha = opacity), topLeft = Offset(0f, top), size = Size(width, height), cornerRadius = radius)
            }
        }
    } else {
        var frame by remember { mutableLongStateOf(0L) }
        LaunchedEffect(meter, paused) {
            if (paused) return@LaunchedEffect
            var lastAdvance = 0L
            var lastElapsed = 0L
            while (true) {
                withFrameNanos { now ->
                    if (lastAdvance == 0L) lastAdvance = now
                    val sinceAdvance = now - lastAdvance
                    if (sinceAdvance >= 33_000_000L) {
                        val elapsed = if (lastElapsed == 0L) 0f else min(0.25f, (now - lastElapsed) / 1_000_000_000f)
                        lastElapsed = now
                        lastAdvance = now
                        trace.advance(meter, elapsed)
                        frame += 1
                    }
                }
            }
        }
        Canvas(modifier.clearAndSetSemantics { }) {
            frame
            drawMoving(trace, accent, rest, opacity, compact)
        }
    }
}

private fun DrawScope.drawMoving(
    trace: WaveTrace,
    accent: androidx.compose.ui.graphics.Color,
    rest: androidx.compose.ui.graphics.Color,
    opacity: Float,
    compact: Boolean,
) {
    val cell = (if (compact) 3f else 6f).dp.toPx()
    val columns = (size.width / cell).toInt()
    val rows = ((size.height / cell - 1f) / 2f).toInt()
    if (columns <= 0 || rows <= 0) return
    val points = 3
    val newest = (trace.playhead / points).toInt()
    val middle = ((size.height - cell) / 2f).roundToInt()
    val reach = (rows + 1).toDouble()
    for (back in 0 until columns) {
        val moment = (newest - back) * points.toDouble()
        val low = trace.level(moment, 0).toDouble()
        val mid = trace.level(moment, 1).toDouble()
        val high = trace.level(moment, 2).toDouble()
        val topBand = max(low, max(mid, high))
        val heard = topBand > 0.02
        val peak = if (heard) topBand * reach else 0.0
        val loud = if (heard) (low + mid + high) / 3.0 * reach else 0.0
        val core = loud / 2.0
        val lit = Path()
        val dim = Path()
        val x = size.width - (back + 1) * cell
        for (row in -rows..rows) {
            val distance = abs(row).toDouble()
            val level: Int
            if (distance < core || (compact && distance < peak)) {
                level = PixelCell.solid
            } else if (distance < peak) {
                level = 1 + min(5.0, (peak - distance) / max(1.0, peak - core) * 5.0).toInt()
            } else if (row == 0) {
                level = if (compact) PixelCell.solid else 1
            } else {
                continue
            }
            val place = Offset(x, middle + row * cell)
            if (distance < peak) PixelCell.add(lit, level, place, cell) else PixelCell.add(dim, level, place, cell)
        }
        val fade = (0.2 + 0.8 * min(1.0, (1.0 - back.toDouble() / columns) / 0.45)).toFloat() * opacity
        drawPath(lit, accent.copy(alpha = fade))
        drawPath(dim, rest.copy(alpha = fade))
    }
}

private class WaveTrace {
    var playhead = 0.0
        private set
    private val values = Array(MeetingMeter.CAPACITY) { MeetingMeter.Bands(0f, 0f, 0f) }
    private var count = 0

    val latest: Float
        get() = if (count == 0) 0f else values.last().max()

    fun advance(meter: MeetingMeter?, elapsedSeconds: Float) {
        if (meter == null) return
        count = meter.read(values)
        repeat(3) {
            var before = values[0]
            for (index in 1 until values.size - 1) {
                val own = values[index]
                val next = values[index + 1]
                values[index] = MeetingMeter.Bands(
                    (before.low + 2f * own.low + next.low) / 4f,
                    (before.mid + 2f * own.mid + next.mid) / 4f,
                    (before.high + 2f * own.high + next.high) / 4f,
                )
                before = own
            }
        }
        val target = (count - 6).toDouble()
        playhead += elapsedSeconds * MeetingMeter.RATE
        val behind = target - playhead
        playhead = if (abs(behind) > 25.0) target else playhead + behind * min(1.0, elapsedSeconds * 2.0)
        playhead = min(playhead, (count - 1).toDouble()).coerceAtLeast(0.0)
    }

    fun level(moment: Double, band: Int): Float {
        val lower = floor(moment)
        val index = lower.toInt() - (count - values.size)
        if (index < 0 || index >= values.size) return 0f
        val next = min(index + 1, values.size - 1)
        val part = (moment - lower).toFloat()
        val first = values[index]
        val second = values[next]
        val a = when (band) {
            0 -> first.low
            1 -> first.mid
            else -> first.high
        }
        val b = when (band) {
            0 -> second.low
            1 -> second.mid
            else -> second.high
        }
        return a * (1f - part) + b * part
    }
}
