package dev.basa.android.ui

import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.RenderEffect
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.os.Build
import android.view.View
import androidx.annotation.RequiresApi
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ProvidableCompositionLocal
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.addOutline
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.ceil

/** The part of the screen that glass above it looks through. */
@Stable
class GlassBackdrop internal constructor(internal val layer: GraphicsLayer, internal val window: View) {
    internal var coordinates: LayoutCoordinates? by mutableStateOf(null)
}

/** The backdrop of the bars. Null where glass must not sample what is below it: over the editor's WebView and in sheets. */
val LocalGlassBackdrop: ProvidableCompositionLocal<GlassBackdrop?> = staticCompositionLocalOf { null }

@Composable
fun rememberGlassBackdrop(): GlassBackdrop {
    val layer = rememberGraphicsLayer()
    val window = LocalView.current
    return remember(layer, window) { GlassBackdrop(layer, window) }
}

/** Records what this element draws, for glass that lies over it. The glass itself must be a sibling, never a child. */
fun Modifier.glassSource(backdrop: GlassBackdrop): Modifier = this
    .onGloballyPositioned { backdrop.coordinates = it }
    .drawWithContent {
        backdrop.layer.record { this@drawWithContent.drawContent() }
        drawLayer(backdrop.layer)
    }

/** Larger than half of any control, so the shape is always a capsule. */
val CapsuleRadius: Dp = 1000.dp

/**
 * Glass: what is behind it blurred, bent along the rim, tinted for contrast and edged with light. Android 12 has no
 * runtime shaders, so there the rim does not bend. Without a backdrop it is a nearly opaque pane.
 */
@Composable
fun Modifier.glass(
    radius: Dp = CapsuleRadius,
    tint: Color? = null,
    elevation: Dp = 10.dp,
    backdrop: GlassBackdrop? = LocalGlassBackdrop.current,
): Modifier {
    // A dialog inherits the backdrop of the screen below it, but positions cannot be compared across two windows.
    val window = LocalView.current
    @Suppress("NAME_SHADOWING")
    val backdrop = backdrop?.takeIf { it.window === window }
    val colors = LocalBasaColors.current
    val shape = remember(radius) { RoundedCornerShape(radius) }
    val pane = rememberGraphicsLayer()
    var place by remember { mutableStateOf(Offset.Zero) }
    val fill = tint ?: colors.elevated.copy(
        alpha = when {
            backdrop == null -> 0.96f
            colors.dark -> 0.66f
            else -> 0.70f
        },
    )
    val shade = Color.Black.copy(alpha = if (colors.dark) 0.50f else 0.22f)
    val canvas = colors.canvas
    val dark = colors.dark
    return this
        .onGloballyPositioned { own ->
            val source = backdrop?.coordinates
            if (source != null && source.isAttached && own.isAttached) place = source.localPositionOf(own, Offset.Zero)
        }
        .shadow(elevation, shape, clip = false, ambientColor = shade, spotColor = shade)
        .drawWithCache {
            val path = Path().apply { addOutline(shape.createOutline(size, layoutDirection, this@drawWithCache)) }
            val bleed = BLEED.toPx()
            val effect = backdrop?.let {
                glassEffect(
                    size = size,
                    bleed = bleed,
                    corner = minOf(radius.toPx(), size.minDimension / 2f),
                    blur = BLUR.toPx(),
                    depth = minOf(RIM.toPx(), size.minDimension / 2f),
                    bend = BEND.toPx(),
                ).asComposeRenderEffect()
            }
            val rim = Brush.verticalGradient(
                0f to Color.White.copy(alpha = if (dark) 0.30f else 0.90f),
                0.45f to Color.White.copy(alpha = if (dark) 0.06f else 0.25f),
                1f to Color.White.copy(alpha = if (dark) 0.16f else 0.60f),
            )
            val edge = Color.Black.copy(alpha = if (dark) 0.30f else 0.07f)
            val hairline = Stroke(0.5.dp.toPx())
            val highlight = Stroke(2.dp.toPx())
            val paneSize = IntSize(ceil(size.width + 2 * bleed).toInt(), ceil(size.height + 2 * bleed).toInt())
            onDrawBehind {
                clipPath(path) {
                    if (backdrop != null && backdrop.coordinates != null) {
                        val at = place
                        pane.renderEffect = effect
                        pane.record(size = paneSize) {
                            drawRect(canvas)
                            translate(bleed - at.x, bleed - at.y) { drawLayer(backdrop.layer) }
                        }
                        translate(-bleed, -bleed) { drawLayer(pane) }
                    }
                    drawPath(path, fill)
                    // Half of the stroke falls outside the clip, which leaves a one-pixel-wide inner rim.
                    drawPath(path, rim, style = highlight)
                }
                drawPath(path, edge, style = hairline)
            }
        }
        .clip(shape)
}

/** A pressed piece of glass swells a little and springs back. */
@Composable
fun Modifier.pressSwell(source: InteractionSource, to: Float = 1.07f): Modifier {
    if (LocalReduceMotion.current) return this
    val pressed by source.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) to else 1f,
        animationSpec = spring(dampingRatio = 0.55f, stiffness = Spring.StiffnessMediumLow),
        label = "press",
    )
    return graphicsLayer {
        scaleX = scale
        scaleY = scale
    }
}

private val BLEED = 24.dp
private val BLUR = 7.dp
private val RIM = 16.dp
private val BEND = 18.dp

private fun glassEffect(size: Size, bleed: Float, corner: Float, blur: Float, depth: Float, bend: Float): RenderEffect {
    val vivid = RenderEffect.createColorFilterEffect(ColorMatrixColorFilter(ColorMatrix().apply { setSaturation(1.5f) }))
    val soft = RenderEffect.createBlurEffect(blur, blur, vivid, Shader.TileMode.CLAMP)
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return soft
    return RenderEffect.createChainEffect(lens(size, bleed, corner, depth, bend), soft)
}

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
private fun lens(size: Size, bleed: Float, corner: Float, depth: Float, bend: Float): RenderEffect {
    val shader = RuntimeShader(LENS)
    shader.setFloatUniform("half_size", size.width / 2f, size.height / 2f)
    shader.setFloatUniform("bleed", bleed)
    shader.setFloatUniform("corner", corner)
    shader.setFloatUniform("depth", depth)
    shader.setFloatUniform("bend", bend)
    return RenderEffect.createRuntimeShaderEffect(shader, "content")
}

/** Within `depth` of the rim a pixel is taken from further inside the pane, the more the closer it is to the edge. */
private const val LENS = """
uniform shader content;
uniform float2 half_size;
uniform float bleed;
uniform float corner;
uniform float depth;
uniform float bend;

float edge(float2 p) {
    float2 q = abs(p) - half_size + corner;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - corner;
}

half4 main(float2 at) {
    float2 p = at - bleed - half_size;
    float inside = -edge(p);
    if (inside <= 0.0 || inside >= depth) return content.eval(at);
    float2 step = float2(1.0, 0.0);
    float2 slope = float2(edge(p + step.xy) - edge(p - step.xy), edge(p + step.yx) - edge(p - step.yx));
    float2 outward = slope / max(length(slope), 0.001);
    float near = 1.0 - inside / depth;
    return content.eval(at - outward * bend * near * near);
}
"""
