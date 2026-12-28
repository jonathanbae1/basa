package dev.basa.android.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.round

enum class ActivityKind { Writing, Checking, Transfer, Listening, Waiting, Thinking }

@Composable
fun ActivityMark(kind: ActivityKind, modifier: Modifier = Modifier) {
    val reduceMotion = LocalReduceMotion.current
    val colors = LocalBasaColors.current
    var t by remember(kind, reduceMotion) { mutableFloatStateOf(0.36f) }
    LaunchedEffect(kind, reduceMotion) {
        if (reduceMotion) {
            t = 0.36f
            return@LaunchedEffect
        }
        val period = if (kind == ActivityKind.Thinking) 1.44 else 1.6
        val start = withFrameNanos { it }
        while (true) {
            withFrameNanos { now ->
                val elapsed = (now - start) / 1_000_000_000.0
                t = ((elapsed / period) % 1.0).toFloat()
            }
        }
    }
    val density = LocalDensity.current
    val side = with(density) { 19.sp.toDp() }
    Canvas(modifier.size(side).clearAndSetSemantics {}) {
        val ink = colors.ink
        val unit = size.minDimension
        if (kind == ActivityKind.Thinking) {
            val cell = unit / 9f
            fun block(x: Float, y: Float, w: Float = 1f, h: Float = 1f) {
                drawRect(ink.copy(alpha = 0.85f), Offset(x * cell, y * cell), Size(w * cell, h * cell))
            }
            val outline = listOf(
                floatArrayOf(1f, 0f, 7f, 1f), floatArrayOf(0f, 1f, 1f, 5f), floatArrayOf(8f, 1f, 1f, 5f),
                floatArrayOf(1f, 6f, 1f, 1f), floatArrayOf(4f, 6f, 4f, 1f), floatArrayOf(1f, 7f, 1f, 1f),
                floatArrayOf(3f, 7f, 1f, 1f), floatArrayOf(1f, 8f, 2f, 1f),
            )
            for (part in outline) block(part[0], part[1], part[2], part[3])
            val dots = thinkingDots(t.toDouble())
            for ((index, dot) in dots.withIndex()) {
                drawRect(ink.copy(alpha = dot.second.toFloat()), Offset((2 + 2 * index) * cell, dot.first * cell), Size(cell, cell))
            }
            return@Canvas
        }
        withTransform({ scale(unit / 20f, unit / 20f, pivot = Offset.Zero) }) {
            fun pulse(p: Double): Float = ((1 - cos(p * 2 * PI)) / 2).toFloat()
            fun bar(x: Float, y: Float, w: Float, h: Float, alpha: Float = 1f) {
                drawRoundRect(
                    color = ink.copy(alpha = alpha),
                    topLeft = Offset(x, y),
                    size = Size(w, h),
                    cornerRadius = CornerRadius(min(w, h) / 2f),
                )
            }
            val tt = t.toDouble()
            when (kind) {
                ActivityKind.Thinking -> Unit
                ActivityKind.Writing -> {
                    for (i in 0 until 3) {
                        val y = 3f + i * 6f
                        val split = 3f + 4f * pulse(tt + i / 3.0)
                        val inkAlpha = if (i == 2) 1f else 0.55f
                        bar(1f, y, split, 2f, inkAlpha)
                        bar(split + 3f, y, 4.5f, 2f, inkAlpha)
                        if (i == 2) bar(split + 9f, y - 1.5f, 1.5f, 5f)
                        else bar(split + 9.5f, y, 9.5f - split, 2f, inkAlpha)
                    }
                }
                ActivityKind.Listening -> {
                    for (i in 0 until 5) {
                        val height = 3f + (14f - 4f * abs(i - 2f)) * pulse(tt * 2 - i / 6.0)
                        bar(1f + 3.9f * i, 10f - height / 2f, 2.2f, height)
                    }
                }
                ActivityKind.Waiting -> {
                    drawOval(
                        color = ink,
                        topLeft = Offset(6f, 6f),
                        size = Size(8f, 8f),
                        style = Stroke(width = 1.5f),
                    )
                    val y = 16f * pulse(tt)
                    bar(8f, y, 4f, 4f)
                    bar(9f, 17f - y, 2f, 2f, 0.6f)
                }
                ActivityKind.Checking, ActivityKind.Transfer -> {
                    drawOval(
                        color = ink.copy(alpha = 0.24f),
                        topLeft = Offset(3f, 3f),
                        size = Size(14f, 14f),
                        style = Stroke(width = 1.6f),
                    )
                    bar(8f, if (kind == ActivityKind.Checking) 8f else 4f + 8f * pulse(tt), 4f, 4f)
                    drawArc(
                        color = ink,
                        startAngle = (tt * 360).toFloat(),
                        sweepAngle = 0.42f * 360f,
                        useCenter = false,
                        topLeft = Offset(3f, 3f),
                        size = Size(14f, 14f),
                        style = Stroke(width = 1.6f, cap = StrokeCap.Round),
                    )
                }
            }
        }
    }
}

private fun thinkingDots(t: Double): List<Pair<Float, Float>> {
    return when ((t * 6).toInt()) {
        0 -> listOf(2f to 1f, 3f to 0.3f, 3f to 0.3f)
        1 -> listOf(3f to 0.55f, 2f to 1f, 3f to 0.3f)
        2 -> listOf(3f to 0.3f, 3f to 0.55f, 2f to 1f)
        3 -> listOf(3f to 0.3f, 3f to 0.3f, 3f to 0.55f)
        else -> listOf(3f to 0.32f, 3f to 0.32f, 3f to 0.32f)
    }
}

@Composable
fun DelayedActivityMark(kind: ActivityKind = ActivityKind.Waiting, label: String? = null, delayMs: Long = 150L) {
    var shown by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(delayMs) {
        delay(delayMs)
        shown = 1f
    }
    val alpha by animateFloatAsState(if (shown > 0f) 1f else 0f, animationSpec = tween(200), label = "activity-mark")
    Row(
        modifier = Modifier
            .graphicsLayer { this.alpha = alpha }
            .then(if (shown > 0f) Modifier else Modifier.clearAndSetSemantics {}),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ActivityMark(kind)
        if (!label.isNullOrEmpty()) {
            Spacer(Modifier.width(8.dp))
            Text(label, style = MaterialTheme.typography.bodyMedium, color = LocalBasaColors.current.secondary)
        }
    }
}
