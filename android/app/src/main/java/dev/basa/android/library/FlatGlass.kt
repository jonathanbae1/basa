package dev.basa.android.library

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import dev.basa.android.ui.LocalGlassBackdrop

/** For glass controls that are part of a screen's content: they must not sample the layer they are drawn into. */
@Composable
internal fun FlatGlass(content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalGlassBackdrop provides null, content = content)
}
