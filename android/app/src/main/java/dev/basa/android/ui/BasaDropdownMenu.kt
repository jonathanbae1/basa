package dev.basa.android.ui

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.dp

/** Keeps a dropdown short enough to open beside its anchor instead of over the status bar. */
@Composable
fun BasaDropdownMenu(
    expanded: Boolean,
    onDismissRequest: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = LocalBasaColors.current
    val configuration = LocalConfiguration.current
    val maxHeight = (configuration.screenHeightDp.dp * 0.5f).coerceIn(240.dp, 420.dp)
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = onDismissRequest,
        modifier = modifier.widthIn(min = 200.dp).heightIn(max = maxHeight),
        shape = RoundedCornerShape(22.dp),
        containerColor = colors.elevated,
        tonalElevation = 0.dp,
        shadowElevation = 12.dp,
        border = BorderStroke(0.5.dp, colors.line),
        content = content,
    )
}
