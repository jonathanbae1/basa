package dev.basa.android.shell

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ProvidableCompositionLocal
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** The room the shell's bars take at the top and bottom of a screen that draws under them. */
val LocalShellInsets: ProvidableCompositionLocal<PaddingValues> = staticCompositionLocalOf { PaddingValues(0.dp) }

/** The content padding of a list that scrolls under the bars: [padding] plus the room for the bars. */
@Composable
fun underBars(padding: PaddingValues, top: Boolean = true, bottom: Boolean = true): PaddingValues {
    val direction = LocalLayoutDirection.current
    val bars = LocalShellInsets.current
    return PaddingValues(
        start = padding.calculateStartPadding(direction),
        end = padding.calculateEndPadding(direction),
        top = padding.calculateTopPadding() + if (top) bars.calculateTopPadding() else 0.dp,
        bottom = padding.calculateBottomPadding() + if (bottom) bars.calculateBottomPadding() else 0.dp,
    )
}

/** Height of the top bar's buttons and title, below the status bar. */
internal val TopBarHeight: Dp = 56.dp

/** Screens that take [LocalShellInsets] into their own scrolling content. The others are laid out between the bars. */
internal fun Route.drawsUnderBars(): Boolean = when (this) {
    Route.Home, Route.Tasks, Route.Inbox, Route.Search, Route.Templates,
    Route.Trash, Route.Files, Route.Tags, Route.Meetings, is Route.Tag,
    -> true
    Route.Calendar, is Route.Graph, is Route.Page, is Route.History, is Route.Run -> false
}
