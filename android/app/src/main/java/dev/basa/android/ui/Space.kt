package dev.basa.android.ui

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** Every gap and padding between elements is one of these, named for what it separates. */
object Space {
    /** From the side of the screen or sheet to everything on it. */
    val screen: Dp = 20.dp

    /** Above a section heading. The heading sits [heading] above what it names. */
    val section: Dp = 28.dp
    val heading: Dp = 8.dp

    /** Between neighbouring cards or groups of one section. */
    val group: Dp = 12.dp

    /** From the edge of a card to what is in it, on all sides. Rows in a card bring their own [row] above and below. */
    val card: Dp = 16.dp
    val row: Dp = 12.dp

    /** Between an icon and its text, or two controls side by side. */
    val inline: Dp = 12.dp

    /** Between a title and the detail under it. */
    val line: Dp = 2.dp

    /** Below the last element of a scrolling screen, above the bars. */
    val end: Dp = 24.dp
}
