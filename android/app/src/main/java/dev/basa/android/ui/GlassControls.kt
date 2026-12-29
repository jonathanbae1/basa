package dev.basa.android.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.basa.android.R

/** A round glass button with one icon. The touch target is 48 dp, the glass 44. */
@Composable
fun GlassIconButton(
    @DrawableRes icon: Int,
    label: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    tint: Color = LocalBasaColors.current.ink,
    onLongClick: (() -> Unit)? = null,
    onClick: () -> Unit,
) {
    val source = remember { MutableInteractionSource() }
    Box(
        modifier = modifier
            .size(48.dp)
            .combinedClickable(
                interactionSource = source, indication = null, enabled = enabled, role = Role.Button,
                onClick = onClick, onLongClick = onLongClick,
            ),
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.pressSwell(source, 1.10f).size(44.dp).glass(), contentAlignment = Alignment.Center) {
            Icon(
                imageVector = ImageVector.vectorResource(icon),
                contentDescription = label,
                tint = tint,
                modifier = Modifier.size(22.dp).alpha(if (enabled) 1f else 0.35f),
            )
        }
    }
}

/** Several [GlassGroupButton]s on one capsule of glass. */
@Composable
fun GlassGroup(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(modifier.glass().padding(horizontal = 2.dp), verticalAlignment = Alignment.CenterVertically, content = content)
}

@Composable
fun GlassGroupButton(@DrawableRes icon: Int, label: String, enabled: Boolean = true, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    Box(
        modifier = Modifier
            .size(width = 46.dp, height = 44.dp)
            .clip(RoundedCornerShape(CapsuleRadius))
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(icon),
            contentDescription = label,
            tint = colors.ink,
            modifier = Modifier.size(22.dp).alpha(if (enabled) 1f else 0.35f),
        )
    }
}

/** A capsule with text: glass by default, filled with the action colour when [prominent]. */
@Composable
fun GlassButton(
    text: String,
    modifier: Modifier = Modifier,
    @DrawableRes icon: Int? = null,
    prominent: Boolean = false,
    destructive: Boolean = false,
    enabled: Boolean = true,
    minHeight: Dp = 44.dp,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val source = remember { MutableInteractionSource() }
    val ink = when {
        prominent -> MaterialTheme.colorScheme.onPrimary
        destructive -> colors.danger
        else -> colors.ink
    }
    Row(
        modifier = modifier
            .pressSwell(source, 1.03f)
            .alpha(if (enabled) 1f else 0.45f)
            .glass(
                tint = if (prominent) colors.primaryAction else null,
                elevation = if (enabled) 6.dp else 0.dp,
            )
            .clickable(interactionSource = source, indication = null, enabled = enabled, role = Role.Button, onClick = onClick)
            .heightIn(min = minHeight)
            .padding(horizontal = 18.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(ImageVector.vectorResource(icon), contentDescription = null, tint = ink, modifier = Modifier.size(20.dp))
        }
        Text(
            text = text,
            style = MaterialTheme.typography.bodyLarge,
            fontWeight = FontWeight.SemiBold,
            color = ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** A search field on a capsule of glass. */
@Composable
fun GlassSearchField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    fieldModifier: Modifier = Modifier,
    clearLabel: String,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = modifier.fillMaxWidth().glass(elevation = 4.dp).heightIn(min = 48.dp).padding(start = 16.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_search),
            contentDescription = null,
            tint = colors.secondary,
            modifier = Modifier.size(20.dp),
        )
        BasicTextField(
            value = value,
            onValueChange = onValueChange,
            modifier = fieldModifier
                .weight(1f)
                .padding(horizontal = 10.dp, vertical = 12.dp),
            singleLine = true,
            textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.ink),
            cursorBrush = SolidColor(colors.accent),
            keyboardOptions = keyboardOptions,
            keyboardActions = keyboardActions,
            decorationBox = { field ->
                if (value.isEmpty()) {
                    Text(
                        text = placeholder,
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.secondary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                field()
            },
        )
        if (value.isNotEmpty()) {
            Box(
                modifier = Modifier
                    .size(44.dp)
                    .clip(RoundedCornerShape(CapsuleRadius))
                    .clickable(role = Role.Button) { onValueChange("") },
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                    contentDescription = clearLabel,
                    tint = colors.secondary,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

private val SegmentPadding = 16.dp

/**
 * A few exclusive choices on one track, with a thumb that slides to the chosen one. Segments are equally wide while
 * every label fits; otherwise each takes the room its label needs, and the track scrolls when even that is too much.
 */
@Composable
fun SegmentedControl(
    options: List<String>,
    selected: Int,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onSelect: (Int) -> Unit,
) {
    val colors = LocalBasaColors.current
    val still = LocalReduceMotion.current
    val shape = RoundedCornerShape(CapsuleRadius)
    // Segments share one line, so their text grows only as far as the usual labels still fit.
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, density.fontScale.coerceAtMost(1.3f))) {
        BoxWithConstraints(
            modifier = modifier
                .fillMaxWidth()
                .alpha(if (enabled) 1f else 0.45f)
                .clip(shape)
                .background(colors.ink.copy(alpha = if (colors.dark) 0.10f else 0.065f))
                .padding(3.dp)
                .heightIn(min = 38.dp),
        ) {
            val measurer = rememberTextMeasurer()
            val style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold)
            val needed = with(LocalDensity.current) {
                options.map { measurer.measure(it, style, maxLines = 1).size.width.toDp() + SegmentPadding }
            }
            val total = needed.fold(0.dp) { sum, width -> sum + width }
            val equal = maxWidth / options.size.coerceAtLeast(1)
            val spare = (maxWidth - total).coerceAtLeast(0.dp) / options.size.coerceAtLeast(1)
            val widths = if (needed.all { it <= equal }) needed.map { equal } else needed.map { it + spare }
            val motion: AnimationSpec<Dp> =
                if (still) snap() else spring(dampingRatio = 0.8f, stiffness = Spring.StiffnessMediumLow)
            val x by animateDpAsState(
                targetValue = widths.take(selected.coerceAtLeast(0)).fold(0.dp) { sum, width -> sum + width },
                animationSpec = motion,
                label = "segment",
            )
            val thumb by animateDpAsState(widths.getOrElse(selected) { 0.dp }, motion, label = "segment width")
            val scroll = rememberScrollState()
            val room = maxWidth
            LaunchedEffect(selected, total, room) {
                if (total <= room || selected !in options.indices) return@LaunchedEffect
                // The chosen segment comes to the middle, as far as the ends of the track allow.
                val middle = widths.take(selected).fold(0.dp) { sum, width -> sum + width } + widths[selected] / 2
                val to = with(density) { (middle - room / 2).roundToPx() }.coerceAtLeast(0)
                if (still) scroll.scrollTo(to) else scroll.animateScrollTo(to)
            }
            Box(if (total > maxWidth) Modifier.horizontalScroll(scroll) else Modifier) {
                Box(Modifier.matchParentSize()) {
                    if (selected in options.indices) {
                        Box(
                            Modifier
                                .offset { androidx.compose.ui.unit.IntOffset(x.roundToPx(), 0) }
                                .width(thumb)
                                .fillMaxHeight()
                                .shadow(2.dp, shape)
                                .background(if (colors.dark) Color.White.copy(alpha = 0.16f) else colors.card, shape),
                        )
                    }
                }
                Row(Modifier.selectableGroup(), verticalAlignment = Alignment.CenterVertically) {
                    options.forEachIndexed { index, option ->
                        Box(
                            modifier = Modifier
                                .width(widths[index])
                                .heightIn(min = 38.dp)
                                .clip(shape)
                                .selectable(selected = index == selected, enabled = enabled, role = Role.Tab, onClick = { onSelect(index) })
                                .padding(horizontal = 4.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = option,
                                style = MaterialTheme.typography.bodyMedium,
                                fontWeight = if (index == selected) FontWeight.SemiBold else FontWeight.Medium,
                                color = if (index == selected) colors.ink else colors.secondary,
                                textAlign = TextAlign.Center,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** An on/off switch with a wide capsule thumb. */
@Composable
fun BasaSwitch(checked: Boolean, onCheckedChange: ((Boolean) -> Unit)?, modifier: Modifier = Modifier, enabled: Boolean = true) {
    val colors = LocalBasaColors.current
    val still = LocalReduceMotion.current
    val source = remember { MutableInteractionSource() }
    val at by animateFloatAsState(
        targetValue = if (checked) 1f else 0f,
        animationSpec = if (still) snap() else spring(dampingRatio = 0.75f, stiffness = Spring.StiffnessMedium),
        label = "switch",
    )
    val track by animateColorAsState(
        targetValue = if (checked) colors.primaryAction else colors.ink.copy(alpha = if (colors.dark) 0.22f else 0.14f),
        label = "track",
    )
    val shape = RoundedCornerShape(CapsuleRadius)
    val toggle = if (onCheckedChange == null) {
        Modifier
    } else {
        Modifier.toggleable(
            value = checked, interactionSource = source, indication = null,
            enabled = enabled, role = Role.Switch, onValueChange = onCheckedChange,
        )
    }
    Box(modifier.then(toggle).size(width = 60.dp, height = 48.dp), contentAlignment = Alignment.Center) {
        Box(
            Modifier.size(width = 60.dp, height = 28.dp).alpha(if (enabled) 1f else 0.45f).background(track, shape).padding(2.dp),
        ) {
            Box(
                Modifier
                    .offset { androidx.compose.ui.unit.IntOffset((20.dp.toPx() * at).toInt(), 0) }
                    .pressSwell(source, 1.12f)
                    .size(width = 36.dp, height = 24.dp)
                    .shadow(2.dp, shape)
                    .background(Color.White, shape),
            )
        }
    }
}
