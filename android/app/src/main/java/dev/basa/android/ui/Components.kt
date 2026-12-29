package dev.basa.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.shell.underBars
import uniffi.basa_ffi.FfiPageKind

fun Modifier.canvasBackground(): Modifier = composed {
    background(LocalBasaColors.current.canvas)
}

fun Modifier.surfaceCard(cornerRadius: Dp = 18.dp): Modifier = composed {
    val colors = LocalBasaColors.current
    val shape = RoundedCornerShape(cornerRadius)
    this
        .background(colors.card, shape)
        .border(0.5.dp, colors.ink.copy(alpha = if (colors.dark) 0.10f else 0.08f), shape)
}

@Composable
fun CanvasList(modifier: Modifier = Modifier, content: LazyListScope.() -> Unit) {
    LazyColumn(
        modifier = modifier.fillMaxSize().canvasBackground(),
        contentPadding = underBars(PaddingValues(start = Space.screen, end = Space.screen, top = Space.heading, bottom = Space.end)),
        verticalArrangement = Arrangement.spacedBy(Space.group),
        content = content,
    )
}

@Composable
fun CanvasForm(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = modifier
            .fillMaxSize()
            .canvasBackground()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = Space.screen)
            .padding(top = Space.heading, bottom = Space.end),
        verticalArrangement = Arrangement.spacedBy(Space.group),
        content = content,
    )
}

@Composable
fun FailureState(message: String, onRetry: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxSize().canvasBackground().padding(Space.screen),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            text = message,
            style = MaterialTheme.typography.bodyLarge,
            color = colors.secondary,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(Space.card))
        Button(onClick = onRetry) {
            Text(stringResource(R.string.foundation_retry))
        }
    }
}

/** An empty screen or list: always at its top, directly under the controls. */
@Composable
fun ArtworkUnavailableView(title: String, symbol: ImageVector, description: String? = null) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(vertical = Space.section),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        PixelField(symbol = symbol, modifier = Modifier.fillMaxWidth())
        Spacer(Modifier.height(Space.card))
        Text(
            text = title,
            style = MaterialTheme.typography.titleLarge,
            color = colors.ink,
            textAlign = TextAlign.Center,
        )
        if (!description.isNullOrBlank()) {
            Spacer(Modifier.height(Space.heading))
            Text(
                text = description,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
                textAlign = TextAlign.Center,
            )
        }
    }
}

@Composable
fun BasaIconButton(icon: ImageVector, label: String, enabled: Boolean = true, onClick: () -> Unit) {
    IconButton(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.size(48.dp).semantics { contentDescription = label },
    ) {
        Icon(imageVector = icon, contentDescription = null)
    }
}

@Composable
fun PageMark(icon: String?, kind: FfiPageKind, isFolder: Boolean) {
    val colors = LocalBasaColors.current
    Box(modifier = Modifier.size(24.dp), contentAlignment = Alignment.Center) {
        if (!icon.isNullOrEmpty()) {
            // The mark has a fixed size, so its emoji keeps one too: larger text would cut it off.
            val size = with(LocalDensity.current) { 17.dp.toSp() }
            Text(icon, style = MaterialTheme.typography.bodyLarge.copy(fontSize = size, lineHeight = size * 1.2f), maxLines = 1, softWrap = false)
        } else {
            val (resource, tint) = when (kind) {
                FfiPageKind.DATABASE -> R.drawable.foundation_ic_database to colors.accent
                FfiPageKind.CANVAS -> R.drawable.foundation_ic_canvas to colors.warning
                FfiPageKind.JOURNAL -> R.drawable.foundation_ic_journal to colors.sage
                FfiPageKind.TEMPLATES -> R.drawable.foundation_ic_templates to colors.secondary
                FfiPageKind.PAGE -> (if (isFolder) R.drawable.foundation_ic_folder else R.drawable.foundation_ic_doc) to colors.secondary
            }
            Icon(
                imageVector = ImageVector.vectorResource(resource),
                contentDescription = null,
                tint = tint,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
fun BasaMark(size: Dp) {
    Canvas(modifier = Modifier.size(size)) {
        val unit = this.size.minDimension / 100f
        val tile = Color(0xFF121517)
        val bone = Color(0xFFF3F1EB)
        val sage = Color(0xFF4F9A75)
        drawRoundRect(
            color = tile,
            topLeft = Offset.Zero,
            size = this.size,
            cornerRadius = CornerRadius(22.5f * unit),
        )
        drawRoundRect(
            color = Color.White.copy(alpha = 0.12f),
            topLeft = Offset.Zero,
            size = this.size,
            cornerRadius = CornerRadius(22.5f * unit),
            style = Stroke(width = 0.73f * unit),
        )
        fun slab(x: Float, y: Float, width: Float, height: Float, cut: Float, tail: Float, color: Color) {
            val path = Path().apply {
                fun mx(value: Float) = (14f + value * 0.72f) * unit
                fun my(value: Float) = (14f + value * 0.72f) * unit
                moveTo(mx(x + cut), my(y))
                lineTo(mx(x + width), my(y))
                if (tail > 0f) {
                    lineTo(mx(x + width), my(y + height - tail))
                    lineTo(mx(x + width - tail), my(y + height))
                } else {
                    lineTo(mx(x + width), my(y + height))
                }
                lineTo(mx(x), my(y + height))
                lineTo(mx(x), my(y + cut))
                close()
            }
            drawPath(path, color)
        }
        slab(16f, 9f, 68f, 26f, 20f, 0f, bone)
        slab(16f, 42f, 68f, 16f, 13f, 0f, bone)
        slab(16f, 65f, 68f, 26f, 18f, 18f, sage)
    }
}
