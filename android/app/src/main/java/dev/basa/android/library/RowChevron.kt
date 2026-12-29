package dev.basa.android.library

import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.ui.LocalBasaColors

/** The chevron at the end of a row, with its drawn stroke rather than its box on the row's edge. */
@Composable
internal fun RowChevron(modifier: Modifier = Modifier) {
    Icon(
        imageVector = ImageVector.vectorResource(R.drawable.library_ic_chevron_right),
        contentDescription = null,
        tint = LocalBasaColors.current.muted,
        // The stroke ends 9 of the drawing's 24 units short of its box.
        modifier = Modifier.offset(x = SIZE * 9 / 24).size(SIZE).then(modifier),
    )
}

private val SIZE = 18.dp
