package dev.basa.android.inbox

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.assistant.AssistantEditDetailDialog
import dev.basa.android.library.LoadRevisionDiff
import dev.basa.android.library.libraryDate
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassIconButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.feedback
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantEdit
import uniffi.basa_ffi.FfiInboxState
import uniffi.basa_ffi.FfiRevertOutcome
import uniffi.basa_ffi.FfiReviewDetail
import uniffi.basa_ffi.FfiReviewId

internal suspend fun markInbox(workspace: Workspace, keys: List<FfiReviewId>, state: FfiInboxState) {
    if (keys.isEmpty()) return
    val results = workspace.perform { it.reviewMark(keys, state) }
    workspace.reloadInbox()
    val errors = results.mapNotNull { it.error }
    val previous = if (state == FfiInboxState.CLEARED) clearedGroups(results) else emptyMap()
    if (previous.isNotEmpty()) {
        val message = (listOf(workspace.application.getString(R.string.inbox_cleared)) + errors).joinToString(" · ")
        workspace.notice(message, workspace.application.getString(R.string.assist_edit_undo), 10000L) {
            workspace.scope.launch {
                for ((prior, entries) in previous) {
                    retryMark(workspace, entries, prior, R.string.inbox_review_failed)
                }
            }
        }
    } else if (errors.isNotEmpty()) {
        error(errors.joinToString("\n"))
    }
    workspace.scheduleSync()
}

private data class PendingMark(
    val state: FfiInboxState,
    val outcome: FfiRevertOutcome?,
    val key: FfiReviewId,
)

@Composable
internal fun ChangeReader(
    workspace: Workspace,
    navigator: Navigator,
    item: ReviewItem,
    onDismiss: () -> Unit,
    onReviewed: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val change = item.row.change
    if (change == null) {
        val review = workspace.assistant.review
        var opened by remember(item.id) { mutableStateOf<FfiAssistantEdit?>(null) }
        LaunchedEffect(item.row) {
            try {
                val detail = workspace.perform { it.reviewDetail(item.id) } as FfiReviewDetail.AssistantAction
                review.update(detail.edit)
                opened = detail.edit
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (error: Throwable) {
                workspace.report(error)
                onDismiss()
            }
        }
        opened?.let { AssistantEditDetailDialog(workspace, review, it, onDismiss) }
        return
    }
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val stacked = LocalDensity.current.fontScale >= 1.3f
    var busy by remember { mutableStateOf(false) }
    var loaded by remember { mutableStateOf(false) }
    var confirmRevert by remember { mutableStateOf(false) }
    var failureTitle by remember { mutableStateOf<Int?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var pendingMark by remember { mutableStateOf<PendingMark?>(null) }
    var menuOpen by remember { mutableStateOf(false) }
    val available = workspace.page(change.pageId) != null

    fun offerUndo(outcome: FfiRevertOutcome, key: FfiReviewId) {
        val message = workspace.application.getString(R.string.inbox_reverted)
        val label = workspace.application.getString(R.string.inbox_undo_revert)
        workspace.notice(message, label, 10000L) {
            workspace.scope.launch { undoRevert(workspace, change.pageId, key, outcome) }
        }
    }

    fun retryPending() {
        val pending = pendingMark ?: return
        if (busy) return
        busy = true
        failure = null
        scope.launch {
            try {
                markInbox(workspace, listOf(pending.key), pending.state)
                pendingMark = null
                busy = false
                onReviewed()
                onDismiss()
                pending.outcome?.let { offerUndo(it, pending.key) }
            } catch (error: CancellationException) {
                busy = false
                throw error
            } catch (error: Throwable) {
                busy = false
                failureTitle = if (pending.outcome != null) {
                    R.string.inbox_reverted_mark_failed
                } else {
                    R.string.inbox_review_failed
                }
                failure = workspace.message(error)
            }
        }
    }

    fun review(state: FfiInboxState, revert: Boolean = false) {
        if (busy) return
        if (pendingMark != null) {
            retryPending()
            return
        }
        val newRevision = change.newRevision ?: return
        busy = true
        failure = null
        scope.launch {
            var outcome: FfiRevertOutcome? = null
            if (revert) {
                val oldRevision = change.oldRevision
                if (oldRevision == null) {
                    busy = false
                    return@launch
                }
                try {
                    outcome = workspace.pageAction {
                        workspace.perform { it.revertChange(change.pageId, oldRevision, newRevision) }
                    }
                    workspace.refresh()
                    view.feedback(Feedback.Success)
                } catch (error: CancellationException) {
                    busy = false
                    throw error
                } catch (error: Throwable) {
                    busy = false
                    failureTitle = R.string.inbox_review_failed
                    failure = workspace.message(error)
                    return@launch
                }
            }
            try {
                markInbox(workspace, listOf(item.id), state)
                if (!revert) view.feedback(Feedback.Selection)
                busy = false
                onReviewed()
                onDismiss()
                outcome?.let { offerUndo(it, item.id) }
            } catch (error: CancellationException) {
                busy = false
                throw error
            } catch (error: Throwable) {
                busy = false
                if (outcome != null) {
                    pendingMark = PendingMark(state, outcome, item.id)
                    failureTitle = R.string.inbox_reverted_mark_failed
                } else {
                    failureTitle = R.string.inbox_review_failed
                }
                failure = workspace.message(error)
            }
        }
    }

    BasaSheet(onClose = onDismiss, locked = busy) { close ->
        Column(Modifier.fillMaxSize()) {
            val more: @Composable () -> Unit = {
                GlassIconButton(
                    icon = R.drawable.foundation_ic_more,
                    label = stringResource(R.string.foundation_accessibility_more),
                    enabled = !busy && pendingMark == null,
                ) { menuOpen = true }
                BasaDropdownMenu(
                    expanded = menuOpen && pendingMark == null,
                    onDismissRequest = { menuOpen = false },
                ) {
                    if (available) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.inbox_open_page)) },
                            onClick = {
                                menuOpen = false
                                onDismiss()
                                navigator.open(change.pageId)
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.inbox_page_history)) },
                            onClick = {
                                menuOpen = false
                                onDismiss()
                                navigator.go(Route.History(change.pageId))
                            },
                        )
                    } else {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.inbox_open_trash)) },
                            onClick = {
                                menuOpen = false
                                onDismiss()
                                navigator.go(Route.Trash)
                            },
                        )
                    }
                    if (change.newRevision != null) {
                        if (!item.needsReview) {
                            DropdownMenuItem(
                                text = { Text(stringResource(R.string.inbox_mark_unread)) },
                                onClick = {
                                    menuOpen = false
                                    review(FfiInboxState.UNREAD)
                                },
                            )
                        }
                        if (item.state != FfiInboxState.CLEARED) {
                            DropdownMenuItem(
                                text = { Text(stringResource(R.string.inbox_clear_from_inbox)) },
                                onClick = {
                                    menuOpen = false
                                    review(FfiInboxState.CLEARED)
                                },
                            )
                        }
                    }
                }
            }
            SheetHeader(
                title = stringResource(R.string.inbox_review_title),
                closeLabel = stringResource(R.string.library_close),
                onClose = close,
                closeEnabled = !busy,
                trailing = more.takeIf { change.newRevision != null || available },
            )
            Box(Modifier.weight(1f).fillMaxWidth()) {
                if (change.newRevision != null) {
                    val actionText = inboxActionLabel(actionOf(change))
                    val detail = stringResource(
                        R.string.inbox_action_by,
                        actionText,
                        change.writer,
                    ) + " · " + libraryDate(change.tMs)
                    LoadRevisionDiff(
                        workspace = workspace,
                        pageId = change.pageId,
                        from = change.oldRevision,
                        to = change.newRevision,
                        snapshot = false,
                        heading = item.title,
                        detail = detail,
                        onLoaded = { loaded = it },
                    )
                } else {
                    RemovedChange(change = change, onOpenTrash = {
                        onDismiss()
                        navigator.go(Route.Trash)
                    })
                }
            }
            val revertible = change.newRevision != null && change.oldRevision != null &&
                available && pendingMark == null
            if (pendingMark != null || item.needsReview || revertible || busy) {
                val bar = Modifier
                    .fillMaxWidth()
                    .navigationBarsPadding()
                    .padding(horizontal = Space.screen, vertical = Space.group)
                val progress: @Composable () -> Unit = {
                    CircularProgressIndicator(
                        modifier = Modifier.size(24.dp),
                        strokeWidth = 2.dp,
                        color = colors.accent,
                    )
                }
                val revert: @Composable (Modifier) -> Unit = { modifier ->
                    GlassButton(
                        text = stringResource(R.string.inbox_revert),
                        modifier = modifier,
                        destructive = true,
                        enabled = loaded && !busy,
                    ) { confirmRevert = true }
                }
                val keep: @Composable (Modifier) -> Unit = { modifier ->
                    GlassButton(
                        text = stringResource(R.string.inbox_keep),
                        modifier = modifier,
                        prominent = true,
                        enabled = !busy,
                    ) { review(FfiInboxState.READ) }
                }
                if (pendingMark != null) {
                    Row(
                        modifier = bar,
                        horizontalArrangement = Arrangement.spacedBy(Space.inline),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (busy) progress()
                        GlassButton(
                            text = stringResource(R.string.inbox_retry_mark),
                            modifier = Modifier.weight(1f),
                            prominent = true,
                            enabled = !busy,
                        ) { retryPending() }
                    }
                } else if (stacked) {
                    Column(
                        modifier = bar,
                        verticalArrangement = Arrangement.spacedBy(Space.inline),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        if (revertible) revert(Modifier.fillMaxWidth())
                        if (busy) progress()
                        if (item.needsReview) keep(Modifier.fillMaxWidth())
                    }
                } else {
                    Row(
                        modifier = bar,
                        horizontalArrangement = Arrangement.spacedBy(Space.inline),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (revertible) revert(Modifier)
                        Box(Modifier.weight(1f))
                        if (busy) progress()
                        if (item.needsReview) keep(Modifier)
                    }
                }
            }
        }
    }

    if (confirmRevert) {
        AlertDialog(
            onDismissRequest = { confirmRevert = false },
            title = { Text(stringResource(R.string.inbox_revert_confirm_title)) },
            text = { Text(stringResource(R.string.inbox_revert_confirm_message)) },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmRevert = false
                        review(FfiInboxState.READ, revert = true)
                    },
                ) {
                    Text(
                        text = stringResource(R.string.inbox_revert_confirm_action),
                        color = colors.danger,
                    )
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmRevert = false }) {
                    Text(stringResource(R.string.library_cancel))
                }
            },
        )
    }

    val message = failure
    if (message != null) {
        AlertDialog(
            onDismissRequest = { failure = null },
            title = {
                Text(
                    stringResource(failureTitle ?: R.string.inbox_review_failed),
                )
            },
            text = { Text(message) },
            confirmButton = {
                TextButton(onClick = { failure = null }) {
                    Text(stringResource(R.string.foundation_ok))
                }
            },
        )
    }
}

@Composable
private fun RemovedChange(change: uniffi.basa_ffi.FfiAgentChange, onOpenTrash: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxSize().canvasBackground().padding(Space.screen),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.group, Alignment.CenterVertically),
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_trash),
            contentDescription = null,
            tint = colors.muted,
            modifier = Modifier.size(32.dp),
        )
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.line),
        ) {
            Text(
                text = stringResource(R.string.inbox_removed_title),
                style = MaterialTheme.typography.titleLarge,
                color = colors.ink,
                textAlign = TextAlign.Center,
            )
            SelectionContainer {
                Text(
                    text = stringResource(
                        R.string.inbox_removed_detail,
                        change.path,
                        change.writer,
                        libraryDate(change.tMs),
                    ),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                    textAlign = TextAlign.Center,
                )
            }
        }
        GlassButton(text = stringResource(R.string.inbox_open_trash), onClick = onOpenTrash)
    }
}

private suspend fun undoRevert(
    workspace: Workspace,
    pageId: String,
    key: FfiReviewId,
    outcome: FfiRevertOutcome,
) {
    val failedPrefix = workspace.application.getString(R.string.inbox_undo_revert_failed)
    try {
        workspace.pageAction {
            workspace.perform { it.revertChange(pageId, outcome.against, outcome.revision) }
        }
        workspace.refresh()
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        workspace.notice("$failedPrefix · ${workspace.message(error)}", durationMs = 8000L)
        return
    }
    retryMark(workspace, listOf(key), FfiInboxState.UNREAD, R.string.inbox_undo_reverted_mark_failed)
}

private suspend fun retryMark(
    workspace: Workspace,
    keys: List<FfiReviewId>,
    state: FfiInboxState,
    failureRes: Int,
) {
    try {
        markInbox(workspace, keys, state)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        val message = workspace.application.getString(failureRes) + " · " + workspace.message(error)
        val retryLabel = workspace.application.getString(R.string.inbox_retry_mark)
        workspace.notice(message, retryLabel, 10000L) {
            workspace.scope.launch { retryMark(workspace, keys, state, failureRes) }
        }
    }
}

