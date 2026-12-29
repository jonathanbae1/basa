package dev.basa.android.editor

import android.content.res.Configuration
import android.view.View
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.FlowRowScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.assistant.AssistantEditNotice
import dev.basa.android.shell.LocalShellInsets
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Visit
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.glass
import dev.basa.android.ui.surfaceCard
import java.text.DateFormat
import java.util.Date

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PageScreen(workspace: Workspace, navigator: Navigator, visit: Visit, pageId: String) {
    val colors = LocalBasaColors.current
    val services = rememberEditorServices(workspace, visit.id) { message -> workspace.notice(message) }
    val seat = remember(visit.id, pageId, services) { EditorSeat(workspace, visit, services) }
    val host = seat.host
    val density = LocalDensity.current
    val fontScale = density.fontScale
    val configuration = LocalConfiguration.current
    val localeTag = configuration.locales[0].toLanguageTag()
    // With a hardware keyboard no other one opens, so there the format bar follows the caret.
    val typing = WindowInsets.imeAnimationTarget.getBottom(density) > 0 ||
        (host.formatState.focused && configuration.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO)
    var confirmDiscard by remember { mutableStateOf(false) }
    var confirmDraft by remember { mutableStateOf(false) }

    DisposableEffect(seat) {
        workspace.attachEditor(seat)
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
        navigator.sheet == null && !navigator.navigating && typing
    val generation = host.viewGeneration

    val showBanner = failure == null && recoveryMs == null && !loading &&
        (host.conflict != null || host.saveFailure != null || commandFailure != null)

    // The page runs behind the shell's bars. A banner or the format bar stands above them and ends the page there.
    val bars = LocalShellInsets.current
    val ended = showBanner || showBar
    val covered = if (ended) 0.dp else bars.calculateBottomPadding()
    LaunchedEffect(host, bars.calculateTopPadding(), covered) {
        host.setInsets(bars.calculateTopPadding().value, covered.value)
    }

    Column(
        modifier = Modifier.fillMaxSize().background(colors.canvas)
            .padding(bottom = if (ended) bars.calculateBottomPadding() + Space.heading else 0.dp),
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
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
                        if (host.viewGeneration == attachedGeneration) seat.releaseView(view) else view.destroy()
                    },
                )
            }
            if (ended) {
                // Text fades out above the banner or the format bar, as it does behind the shell's own bars.
                Box(
                    Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(Space.group)
                        .background(Brush.verticalGradient(listOf(colors.canvas.copy(alpha = 0f), colors.canvas))),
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
                        modifier = Modifier.fillMaxSize().padding(bottom = covered),
                        contentAlignment = Alignment.BottomCenter,
                    ) {
                        AssistantEditNotice(workspace, navigator, pageId)
                    }
                }
                if (conflict == null && saveFailure == null && toast != null) {
                    Box(
                        modifier = Modifier.fillMaxSize().padding(bottom = covered)
                            .padding(horizontal = Space.screen, vertical = Space.group),
                        contentAlignment = Alignment.BottomCenter,
                    ) {
                        ToastBanner(host, toast)
                    }
                }
            }
        }
        if (showBanner) {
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
        modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState())
            .padding(horizontal = Space.screen, vertical = Space.end),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.editor_ic_draft),
            contentDescription = null,
            tint = colors.secondary,
            modifier = Modifier.size(48.dp),
        )
        Spacer(Modifier.height(Space.card))
        Text(
            text = stringResource(R.string.foundation_draft_title),
            style = MaterialTheme.typography.titleLarge,
            color = colors.ink,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(Space.heading))
        Text(
            text = stringResource(R.string.foundation_draft_message, date),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(Space.card))
        GlassButton(
            text = stringResource(R.string.foundation_draft_restore),
            prominent = true,
            minHeight = 48.dp,
            onClick = onRestore,
        )
        PlainAction(stringResource(R.string.foundation_draft_discard), destructive = true, onClick = onDiscard)
        PlainAction(stringResource(R.string.foundation_draft_later), onClick = onLater)
    }
}

@Composable
private fun SaveBanner(host: EditorHost, onDiscard: () -> Unit) {
    val colors = LocalBasaColors.current
    val conflict = host.conflict
    val failure = host.saveFailure
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = Space.screen)
            .heightIn(max = 220.dp)
            .surfaceCard()
            .verticalScroll(rememberScrollState())
            .padding(Space.card),
        verticalArrangement = Arrangement.spacedBy(Space.line),
    ) {
        if (conflict != null) {
            Text(
                text = stringResource(R.string.foundation_conflict_title),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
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
                    GlassButton(
                        text = stringResource(R.string.foundation_conflict_keep_both),
                        prominent = true,
                        minHeight = 48.dp,
                    ) { host.resolve(false) }
                    PlainAction(stringResource(R.string.foundation_conflict_use_mine)) { host.resolve(true) }
                }
            } else {
                Text(
                    text = stringResource(R.string.foundation_save_confirm),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
                ActionRow {
                    GlassButton(
                        text = stringResource(R.string.foundation_save_retry),
                        prominent = true,
                        minHeight = 48.dp,
                    ) { host.retrySave() }
                }
            }
        } else if (failure != null || host.commandFailure != null) {
            val message = failure ?: host.commandFailure
            Row(horizontalArrangement = Arrangement.spacedBy(Space.inline), verticalAlignment = Alignment.Top) {
                WarningMark(colors.warning, Modifier.padding(top = Space.line))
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
                    GlassButton(
                        text = stringResource(R.string.foundation_save_retry),
                        prominent = true,
                        minHeight = 48.dp,
                    ) { host.retrySave() }
                }
                if (host.draftLeaveReady) {
                    PlainAction(stringResource(R.string.foundation_draft_leave)) { host.leaveWithDraft() }
                }
                PlainAction(stringResource(R.string.foundation_discard), destructive = true, onClick = onDiscard)
            }
        }
    }
}

/** A banner's actions side by side, wrapping onto further lines when they do not fit. */
@Composable
private fun ActionRow(content: @Composable FlowRowScope.() -> Unit) {
    FlowRow(
        modifier = Modifier.padding(top = Space.row),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        itemVerticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

/** A text action with no padding of its own at the sides, so its words line up with the text around it. */
@Composable
private fun PlainAction(label: String, destructive: Boolean = false, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    Box(
        modifier = Modifier.clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, style = MaterialTheme.typography.labelLarge, color = if (destructive) colors.danger else colors.accent)
    }
}

@Composable
private fun ToastBanner(host: EditorHost, toast: EditorToast) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .semantics { liveRegion = LiveRegionMode.Polite }
            .glass(radius = 16.dp)
            // Taps on the notice must not reach the page under it.
            .pointerInput(Unit) {}
            .padding(horizontal = Space.card)
            .heightIn(min = 48.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (toast.error) {
            WarningMark(colors.danger)
        }
        Text(
            text = toast.message,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.ink,
            modifier = Modifier.weight(1f, fill = false).padding(vertical = Space.row),
        )
        val action = toast.actionLabel
        if (action != null) {
            PlainAction(action) { host.finishToast(true) }
        }
    }
}

@Composable
private fun WarningMark(color: androidx.compose.ui.graphics.Color, modifier: Modifier = Modifier) {
    Icon(
        imageVector = ImageVector.vectorResource(R.drawable.editor_ic_warning),
        contentDescription = null,
        tint = color,
        modifier = modifier.size(20.dp),
    )
}

private fun Modifier.blockTouches(): Modifier = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            event.changes.forEach { it.consume() }
        }
    }
}
