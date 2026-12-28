package dev.basa.android.editor

import android.view.View
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.assistant.AssistantEditNotice
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Visit
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.LocalBasaColors
import java.text.DateFormat
import java.util.Date

@Composable
fun PageScreen(workspace: Workspace, navigator: Navigator, visit: Visit, pageId: String) {
    val colors = LocalBasaColors.current
    val services = rememberEditorServices(workspace, visit.id) { message -> workspace.notice(message) }
    val seat = remember(visit.id, pageId, services) { EditorSeat(workspace, visit, services) }
    val host = seat.host
    val density = LocalDensity.current
    val fontScale = density.fontScale
    val localeTag = LocalConfiguration.current.locales[0].toLanguageTag()
    val imeVisible = WindowInsets.ime.getBottom(density) > 0
    var confirmDiscard by remember { mutableStateOf(false) }
    var confirmDraft by remember { mutableStateOf(false) }

    DisposableEffect(seat) {
        workspace.attachEditor(host)
        onDispose { seat.release() }
    }
    LaunchedEffect(fontScale, localeTag, colors.dark) {
        host.updateAppearance()
    }

    val failure = host.failure
    val recoveryMs = host.recoveryMs
    val loading = host.loading
    val commandFailure = host.commandFailure
    val dialog = host.dialog
    val overlay = failure != null || recoveryMs != null || loading
    val blocked = overlay || host.inputHeld || navigator.navigating || navigator.sheet != null || dialog != null
    val showBar = dialog == null && failure == null && recoveryMs == null && !loading && !host.inputHeld &&
        navigator.sheet == null && !navigator.navigating &&
        (host.formatState.focused || imeVisible)
    val generation = host.viewGeneration

    Column(modifier = Modifier.fillMaxSize().background(colors.canvas)) {
        Box(modifier = Modifier.fillMaxWidth().weight(1f)) {
            key(generation) {
                val attachedGeneration = generation
                AndroidView(
                    modifier = Modifier.fillMaxSize(),
                    factory = { viewContext ->
                        EditorWebView(viewContext, host, services).also { seat.attachView(it) }
                    },
                    update = { view ->
                        view.importantForAccessibility = if (blocked) {
                            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
                        } else {
                            View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
                        }
                    },
                    onRelease = { view ->
                        if (host.viewGeneration == attachedGeneration) seat.release()
                        view.destroy()
                    },
                )
            }
            EditorMediaLayer(services, Modifier.fillMaxSize())
            if (host.inputHeld || navigator.navigating || navigator.sheet != null || dialog != null) {
                Box(Modifier.matchParentSize().blockTouches())
            }

            if (failure != null) {
                Box(Modifier.matchParentSize().background(colors.canvas).blockTouches())
                FailureState(failure, { host.retry() })
            } else if (recoveryMs != null) {
                RecoveryDecision(
                    recoveryMs = recoveryMs,
                    onRestore = { host.recover(true) },
                    onDiscard = { confirmDraft = true },
                    onLater = { host.dismissRecovery() },
                )
            } else if (loading) {
                Box(
                    modifier = Modifier.matchParentSize().background(colors.canvas).blockTouches(),
                    contentAlignment = Alignment.Center,
                ) {
                    DelayedActivityMark(
                        kind = ActivityKind.Writing,
                        label = stringResource(R.string.foundation_editor_loading),
                    )
                }
            } else {
                val conflict = host.conflict
                val saveFailure = host.saveFailure
                val toast = host.toast
                if (conflict == null && saveFailure == null && host.commandFailure == null && toast == null) {
                    Box(
                        modifier = Modifier.fillMaxSize().padding(bottom = 8.dp),
                        contentAlignment = Alignment.BottomCenter,
                    ) {
                        AssistantEditNotice(workspace, navigator, pageId)
                    }
                }
                if (conflict == null && saveFailure == null && toast != null) {
                    Box(
                        modifier = Modifier.fillMaxSize().padding(horizontal = 12.dp, vertical = 8.dp),
                        contentAlignment = Alignment.BottomCenter,
                    ) {
                        ToastBanner(host, toast)
                    }
                }
            }
        }
        if (failure == null && recoveryMs == null && !loading &&
            (host.conflict != null || host.saveFailure != null || commandFailure != null)
        ) {
            SaveBanner(host, onDiscard = { confirmDiscard = true })
        }
        if (showBar) {
            FormatBar(host)
        }
    }

    EditorDialogs(host)

    if (confirmDiscard) {
        AlertDialog(
            onDismissRequest = { confirmDiscard = false },
            title = { Text(stringResource(R.string.foundation_discard)) },
            text = { Text(host.saveFailure ?: host.commandFailure ?: stringResource(R.string.foundation_save_failed)) },
            confirmButton = {
                TextButton(onClick = {
                    confirmDiscard = false
                    host.discardEdits()
                }) {
                    Text(stringResource(R.string.foundation_discard), color = colors.danger)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmDiscard = false }) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            },
        )
    }
    if (confirmDraft) {
        AlertDialog(
            onDismissRequest = { confirmDraft = false },
            title = { Text(stringResource(R.string.foundation_draft_discard)) },
            text = { Text(stringResource(R.string.foundation_draft_title)) },
            confirmButton = {
                TextButton(onClick = {
                    confirmDraft = false
                    host.recover(false)
                }) {
                    Text(stringResource(R.string.foundation_draft_discard), color = colors.danger)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmDraft = false }) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            },
        )
    }
}

@Composable
fun WarmEditor(workspace: Workspace) {
    // Cold first load: the page owns the only web view for its visit, with no standby view held.
}

@Composable
private fun RecoveryDecision(
    recoveryMs: Long,
    onRestore: () -> Unit,
    onDiscard: () -> Unit,
    onLater: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val locale = LocalConfiguration.current.locales[0]
    val date = remember(recoveryMs, locale) {
        DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, locale).format(Date(recoveryMs))
    }
    Box(
        modifier = Modifier.fillMaxSize().background(colors.canvas).blockTouches(),
    )
    Column(
        modifier = Modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            text = stringResource(R.string.foundation_draft_title),
            style = MaterialTheme.typography.titleLarge,
            color = colors.ink,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            text = stringResource(R.string.foundation_draft_message, date),
            style = MaterialTheme.typography.bodyLarge,
            color = colors.secondary,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(16.dp))
        Button(onClick = onRestore) {
            Text(stringResource(R.string.foundation_draft_restore))
        }
        TextButton(onClick = onDiscard) {
            Text(stringResource(R.string.foundation_draft_discard), color = colors.danger)
        }
        TextButton(onClick = onLater) {
            Text(stringResource(R.string.foundation_draft_later))
        }
    }
}

@Composable
private fun SaveBanner(host: EditorHost, onDiscard: () -> Unit) {
    val colors = LocalBasaColors.current
    val conflict = host.conflict
    val failure = host.saveFailure
    Surface(color = colors.elevated, tonalElevation = 2.dp, shadowElevation = 2.dp) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 220.dp)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (conflict != null) {
                Text(
                    text = stringResource(R.string.foundation_conflict_title),
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.ink,
                )
                if (conflict.saved) {
                    Text(
                        text = stringResource(R.string.foundation_conflict_message) + " " +
                            stringResource(R.string.foundation_conflict_file) + ": " + conflict.file,
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                    ActionRow {
                        Button(onClick = { host.resolve(false) }) {
                            Text(stringResource(R.string.foundation_conflict_keep_both))
                        }
                        Button(onClick = { host.resolve(true) }) {
                            Text(stringResource(R.string.foundation_conflict_use_mine))
                        }
                    }
                } else {
                    Text(
                        text = stringResource(R.string.foundation_save_confirm),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                    ActionRow {
                        Button(onClick = { host.retrySave() }) {
                            Text(stringResource(R.string.foundation_save_retry))
                        }
                    }
                }
            } else if (failure != null || host.commandFailure != null) {
                val message = failure ?: host.commandFailure
                Row(verticalAlignment = Alignment.Top) {
                    WarningMark(colors.warning, Modifier.padding(top = 2.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = message.orEmpty(),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.ink,
                        modifier = Modifier.weight(1f),
                    )
                }
                if (host.keptDraft) {
                    Text(
                        text = stringResource(R.string.foundation_draft_title),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
                ActionRow {
                    if (failure != null) {
                        Button(onClick = { host.retrySave() }) {
                            Text(stringResource(R.string.foundation_save_retry))
                        }
                    }
                    if (host.draftLeaveReady) {
                        OutlinedButton(onClick = { host.leaveWithDraft() }) {
                            Text(stringResource(R.string.foundation_draft_leave))
                        }
                    }
                    OutlinedButton(onClick = onDiscard) {
                        Text(stringResource(R.string.foundation_discard))
                    }
                }
            }
        }
    }
}

@Composable
private fun ActionRow(content: @Composable () -> Unit) {
    Row(
        modifier = Modifier.horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        content()
    }
}

@Composable
private fun ToastBanner(host: EditorHost, toast: EditorToast) {
    val colors = LocalBasaColors.current
    Surface(
        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        color = colors.elevated,
        shape = RoundedCornerShape(16.dp),
        tonalElevation = 3.dp,
        shadowElevation = 4.dp,
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp).heightIn(min = 48.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (toast.error) {
                WarningMark(colors.danger, Modifier.size(20.dp))
                Spacer(Modifier.width(8.dp))
            }
            Text(
                text = toast.message,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.ink,
                modifier = Modifier.weight(1f, fill = false),
            )
            val action = toast.actionLabel
            if (action != null) {
                TextButton(onClick = { host.finishToast(true) }) {
                    Text(action)
                }
            }
        }
    }
}

@Composable
private fun WarningMark(color: androidx.compose.ui.graphics.Color, modifier: Modifier = Modifier) {
    Canvas(modifier = modifier.size(20.dp)) {
        val path = Path().apply {
            moveTo(size.width * 0.5f, size.height * 0.12f)
            lineTo(size.width * 0.92f, size.height * 0.88f)
            lineTo(size.width * 0.08f, size.height * 0.88f)
            close()
        }
        drawPath(path, color = color, style = Stroke(width = 1.8.dp.toPx()))
        drawLine(
            color = color,
            start = Offset(size.width * 0.5f, size.height * 0.36f),
            end = Offset(size.width * 0.5f, size.height * 0.62f),
            strokeWidth = 1.8.dp.toPx(),
        )
        drawCircle(color = color, radius = 1.2.dp.toPx(), center = Offset(size.width * 0.5f, size.height * 0.75f))
    }
}

private fun Modifier.blockTouches(): Modifier = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            event.changes.forEach { it.consume() }
        }
    }
}
