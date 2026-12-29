package dev.basa.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import kotlinx.coroutines.launch

/**
 * A bottom sheet. Back, a tap outside and a swipe down hide a Material sheet before it asks whether it may close, so a
 * refusal has to bring it back: otherwise an invisible sheet stays over the app and takes every tap. This one returns
 * while it is [locked], and asks before it drops [unsaved] edits. [content] gets the same guarded way out for its own
 * close button.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BasaSheet(
    onClose: () -> Unit,
    locked: Boolean = false,
    unsaved: Boolean = false,
    fullHeight: Boolean = true,
    discardMessage: String = stringResource(R.string.foundation_discard_body),
    content: @Composable ColumnScope.(close: () -> Unit) -> Unit,
) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = fullHeight)
    var asking by rememberSaveable { mutableStateOf(false) }

    // Material keeps the first dismiss callback it was given for swipes, so the callback has to read current values.
    val nowLocked by rememberUpdatedState(locked)
    val nowUnsaved by rememberUpdatedState(unsaved)
    val nowClose by rememberUpdatedState(onClose)

    fun requestClose() {
        if (nowLocked) return
        if (nowUnsaved) asking = true else nowClose()
    }

    ModalBottomSheet(
        onDismissRequest = {
            if (nowLocked || nowUnsaved) scope.launch { state.show() }
            requestClose()
        },
        sheetState = state,
        shape = RoundedCornerShape(topStart = 32.dp, topEnd = 32.dp),
        containerColor = colors.canvas,
        contentColor = colors.ink,
        tonalElevation = 0.dp,
        scrimColor = androidx.compose.ui.graphics.Color.Black.copy(alpha = 0.36f),
        dragHandle = {
            Box(
                Modifier
                    .padding(top = 8.dp, bottom = 4.dp)
                    .size(width = 36.dp, height = 5.dp)
                    .background(colors.ink.copy(alpha = 0.20f), RoundedCornerShape(CapsuleRadius)),
            )
        },
    ) {
        // A sheet is its own window: the bars' backdrop is not behind it.
        CompositionLocalProvider(LocalGlassBackdrop provides null) { content(::requestClose) }
    }

    if (asking) {
        AlertDialog(
            onDismissRequest = { asking = false },
            containerColor = colors.elevated,
            title = { Text(stringResource(R.string.foundation_discard_title)) },
            text = { Text(discardMessage) },
            confirmButton = {
                TextButton(onClick = {
                    asking = false
                    onClose()
                }) { Text(stringResource(R.string.foundation_discard_changes), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = { asking = false }) { Text(stringResource(R.string.foundation_keep_editing)) }
            },
        )
    }
}

/** The bar of a sheet: a round close button, a centred title and one confirming action, or other buttons in [trailing]. */
@Composable
fun SheetHeader(
    title: String,
    closeLabel: String,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
    closeEnabled: Boolean = true,
    confirm: String? = null,
    confirmEnabled: Boolean = true,
    onConfirm: () -> Unit = {},
    trailing: @Composable (() -> Unit)? = null,
) {
    Box(modifier.fillMaxWidth().padding(start = Space.screen - 2.dp, end = Space.screen, bottom = Space.group)) {
        GlassIconButton(
            icon = R.drawable.foundation_ic_close,
            label = closeLabel,
            modifier = Modifier.align(Alignment.CenterStart),
            enabled = closeEnabled,
            onClick = onClose,
        )
        Text(
            text = title,
            modifier = Modifier.align(Alignment.Center).padding(horizontal = 96.dp).semantics { heading() },
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            color = LocalBasaColors.current.ink,
            textAlign = TextAlign.Center,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (confirm != null) {
            GlassButton(
                text = confirm,
                modifier = Modifier.align(Alignment.CenterEnd),
                prominent = true,
                enabled = confirmEnabled,
                onClick = onConfirm,
            )
        } else if (trailing != null) {
            // The 44 dp glass of an icon button ends 2 dp inside its touch target; the glass belongs on the margin.
            Box(Modifier.align(Alignment.CenterEnd).offset(x = 2.dp)) { trailing() }
        }
    }
}
