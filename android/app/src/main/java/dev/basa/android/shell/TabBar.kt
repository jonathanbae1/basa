package dev.basa.android.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.lerp
import androidx.compose.ui.unit.sp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.CapsuleRadius
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalReduceMotion
import dev.basa.android.ui.ScrollChrome
import dev.basa.android.ui.Space
import dev.basa.android.ui.glass
import dev.basa.android.ui.pressSwell
import kotlin.math.roundToInt

private enum class TabItem(val tab: Tab, @DrawableRes val icon: Int, @StringRes val label: Int) {
    HOME(Tab.Home, R.drawable.foundation_ic_home, R.string.foundation_tab_home),
    TASKS(Tab.Tasks, R.drawable.foundation_ic_tasks, R.string.foundation_tab_tasks),
    INBOX(Tab.Inbox, R.drawable.foundation_ic_inbox, R.string.foundation_tab_inbox),
}

/** The tab bar shrinks while the user reads down and returns as soon as they scroll back. */
@Stable
class TabBarScroll(private val slop: Float) : NestedScrollConnection {
    /** The open page's own scrolling. Its web view does not take part in nested scrolling, so it decides itself. */
    var page: ScrollChrome? by mutableStateOf(null)
    private var folded by mutableStateOf(false)
    val compact: Boolean get() = page?.compact ?: folded
    private var travel = 0f

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        val y = consumed.y
        if (y == 0f) {
            // The list has reached its top and cannot scroll further back.
            if (available.y > 0f) expand()
            return Offset.Zero
        }
        if ((y < 0f) != (travel < 0f)) travel = 0f
        travel += y
        if (travel < -slop) folded = true else if (travel > slop / 2) folded = false
        return Offset.Zero
    }

    fun expand() {
        page?.expand()
        folded = false
        travel = 0f
    }
}

internal val TabBarHeight: Dp = 60.dp

/** Home, Tasks and Inbox on one capsule of glass, with Search on its own beside it. */
@Composable
fun TabBar(workspace: Workspace, navigator: Navigator, scroll: TabBarScroll, modifier: Modifier = Modifier) {
    val still = LocalReduceMotion.current
    val touch = LocalConfiguration.current
    val tabs = TabItem.entries
    val selected = tabs.indexOfFirst { it.tab == navigator.tab }
    val shrink by animateFloatAsState(
        targetValue = if (scroll.compact) 1f else 0f,
        animationSpec = if (still) snap() else spring(dampingRatio = 0.82f, stiffness = Spring.StiffnessMediumLow),
        label = "compact",
    )
    // The bar's text does not grow without limit: the label stays under its icon, as in the system's own bars.
    val density = LocalDensity.current
    val capped = Density(density.density, density.fontScale.coerceAtMost(1.15f))
    val full = ((touch.screenWidthDp.dp - Space.screen * 2 - TabBarHeight - Space.inline - 8.dp) / tabs.size).coerceAtMost(96.dp)

    CompositionLocalProvider(LocalDensity provides capped) {
        Row(
            modifier = modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = Space.screen).padding(bottom = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Tabs(workspace, navigator, scroll, tabs, selected, full, shrink)
            SearchTab(navigator, scroll)
        }
    }
}

@Composable
private fun Tabs(
    workspace: Workspace,
    navigator: Navigator,
    scroll: TabBarScroll,
    tabs: List<TabItem>,
    selected: Int,
    full: Dp,
    shrink: Float,
) {
    val colors = LocalBasaColors.current
    val still = LocalReduceMotion.current
    val kept = selected.coerceAtLeast(0)
    var drag by remember { mutableStateOf<Float?>(null) }
    var pull by remember { mutableFloatStateOf(0f) }
    val at by animateFloatAsState(
        targetValue = drag ?: kept.toFloat(),
        animationSpec = if (still || drag != null) snap() else spring(dampingRatio = 0.72f, stiffness = Spring.StiffnessMediumLow),
        label = "tab",
    )
    val lift by animateFloatAsState(if (drag != null && !still) 1.12f else 1f, label = "lift")
    val onSelect by rememberUpdatedState { index: Int ->
        scroll.expand()
        navigator.select(tabs[index].tab)
    }

    Box(
        Modifier
            .glass()
            .padding(4.dp)
            .then(
                if (shrink > 0f || selected < 0) {
                    Modifier
                } else {
                    // The selection can be dragged from tab to tab.
                    Modifier.pointerInput(selected, full) {
                        detectHorizontalDragGestures(
                            onDragStart = { start ->
                                pull = start.x / full.toPx() - 0.5f
                                drag = pull.coerceIn(0f, tabs.lastIndex.toFloat())
                            },
                            onHorizontalDrag = { change, amount ->
                                change.consume()
                                pull += amount / full.toPx()
                                drag = pull.coerceIn(0f, tabs.lastIndex.toFloat())
                            },
                            onDragEnd = {
                                val target = drag?.roundToInt()
                                drag = null
                                if (target != null && target != selected) onSelect(target)
                            },
                            onDragCancel = { drag = null },
                        )
                    }
                },
            ),
    ) {
        val height = TabBarHeight - 8.dp
        if (selected >= 0) {
            Box(
                Modifier
                    .offset { androidx.compose.ui.unit.IntOffset((full.toPx() * at * (1f - shrink)).roundToInt(), 0) }
                    .graphicsLayer {
                        scaleX = lift
                        scaleY = lift
                    }
                    .size(width = lerp(full, height, shrink), height = height)
                    .background(colors.ink.copy(alpha = if (colors.dark) 0.13f else 0.075f), RoundedCornerShape(CapsuleRadius)),
            )
        }
        Row(Modifier.selectableGroup(), verticalAlignment = Alignment.CenterVertically) {
            tabs.forEachIndexed { index, item ->
                val width = lerp(full, if (index == kept) height else 0.dp, shrink)
                if (width > 1.dp) {
                    val unread = if (item == TabItem.INBOX && workspace.inboxReady) workspace.unreadInbox else 0
                    Tab(
                        item = item,
                        selected = index == selected,
                        unread = unread,
                        modifier = Modifier.width(width).height(height),
                        fade = if (index == kept) 1f else 1f - shrink,
                        label = 1f - shrink,
                        onClick = { if (scroll.compact) scroll.expand() else onSelect(index) },
                    )
                }
            }
        }
    }
}

@Composable
private fun Tab(
    item: TabItem,
    selected: Boolean,
    unread: Int,
    modifier: Modifier,
    fade: Float,
    label: Float,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val source = remember { MutableInteractionSource() }
    val tint by animateColorAsState(if (selected) colors.accent else colors.ink, label = "tint")
    val name = stringResource(item.label)
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(CapsuleRadius))
            .selectable(selected = selected, interactionSource = source, indication = null, role = Role.Tab, onClick = onClick)
            .graphicsLayer { alpha = fade },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Box(Modifier.pressSwell(source, 1.15f)) {
            Icon(ImageVector.vectorResource(item.icon), contentDescription = null, tint = tint, modifier = Modifier.size(24.dp))
            if (unread > 0) UnreadBadge(unread, Modifier.align(Alignment.TopEnd).offset(x = 9.dp, y = (-5).dp))
        }
        if (label > 0.05f) {
            Text(
                text = name,
                modifier = Modifier.height(15.dp * label).graphicsLayer { alpha = label },
                style = TextStyle(fontSize = 11.sp, lineHeight = 14.sp),
                fontFamily = androidx.compose.material3.MaterialTheme.typography.bodySmall.fontFamily,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                color = tint,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        } else {
            Box(Modifier.semantics { contentDescription = name })
        }
    }
}

@Composable
private fun UnreadBadge(count: Int, modifier: Modifier) {
    val colors = LocalBasaColors.current
    Box(
        modifier = modifier
            .heightIn(min = 16.dp)
            .background(colors.danger, RoundedCornerShape(CapsuleRadius))
            .padding(horizontal = 5.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = if (count > 99) "99+" else count.toString(),
            style = TextStyle(fontSize = 10.sp, lineHeight = 12.sp),
            fontWeight = FontWeight.Bold,
            color = Color.White,
        )
    }
}

@Composable
private fun SearchTab(navigator: Navigator, scroll: TabBarScroll) {
    val colors = LocalBasaColors.current
    val source = remember { MutableInteractionSource() }
    val selected = navigator.tab == Tab.Search
    val tint by animateColorAsState(if (selected) colors.accent else colors.ink, label = "search")
    val name = stringResource(R.string.foundation_tab_search)
    Box(
        modifier = Modifier
            .pressSwell(source)
            .size(TabBarHeight)
            .glass()
            .clip(CircleShape)
            .selectable(selected = selected, interactionSource = source, indication = null, role = Role.Tab) {
                scroll.expand()
                navigator.select(Tab.Search)
            },
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_search),
            contentDescription = name,
            tint = tint,
            modifier = Modifier.size(25.dp),
        )
    }
}
