package dev.basa.android.assistant

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.library.RevisionDiff
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.LocalBasaColors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantEdit
import uniffi.basa_ffi.FfiAssistantEditState
import uniffi.basa_ffi.FfiAssistantOperation
import dev.basa.android.shell.Route
import uniffi.basa_ffi.FfiAssistantOrigin

/** A page-level banner that opens the proposals and applied changes touching this page. */
@Composable
fun AssistantEditNotice(workspace: Workspace, navigator: Navigator, pageId: String) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val review = remember(pageId) { AssistantReview(workspace) }
    var items by remember(pageId) { mutableStateOf<List<FfiAssistantEdit>>(emptyList()) }
    var loading by remember(pageId) { mutableStateOf(false) }
    var failure by remember(pageId) { mutableStateOf<AssistantFailure?>(null) }
    var counter by remember(pageId) { mutableIntStateOf(0) }
    var visible by remember { mutableStateOf(false) }
    var selected by remember { mutableStateOf<FfiAssistantEdit?>(null) }
    var detailBusy by remember { mutableStateOf(false) }
    val assistantOpen = navigator.sheet is Sheet.Assistant

    suspend fun reload() {
        val mine = ++counter
        loading = true
        val latest = review.load(pageId)
        if (mine != counter) return
        failure = review.failure
        if (review.failure == null) items = latest
        loading = false
    }

    LaunchedEffect(pageId, workspace.generation, workspace.sharedGeneration, assistantOpen) {
        if (!assistantOpen) reload()
    }
    LaunchedEffect(visible, workspace.generation, workspace.sharedGeneration) {
        if (visible) reload()
    }

    val pending = items.count { it.pageId == pageId && it.needsReview() }
    if (pending > 0 || failure != null) {
        val label = when {
            failure != null -> stringResource(R.string.assist_edits_load_failed)
            pending == 1 -> stringResource(R.string.assist_edit_review_one)
            else -> stringResource(R.string.assist_edit_review_many, pending)
        }
        Box(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            Button(
                onClick = { visible = true },
                modifier = Modifier.heightIn(min = 48.dp),
            ) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_assistant),
                    contentDescription = null,
                    modifier = Modifier.size(18.dp),
                )
                Spacer(Modifier.width(8.dp))
                Text(label)
            }
        }
    }

    if (visible) {
        Dialog(
            onDismissRequest = {
                if (detailBusy) return@Dialog
                if (selected == null) visible = false else selected = null
            },
            properties = DialogProperties(usePlatformDefaultWidth = false),
        ) {
            Surface(Modifier.fillMaxSize(), color = colors.canvas) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .windowInsetsPadding(WindowInsets.safeDrawing),
                ) {
                    val opened = selected
                    if (opened == null) {
                        AssistantTopBar(
                            title = stringResource(R.string.assist_edits_title),
                            onBack = { visible = false },
                            backLabel = stringResource(R.string.assist_close),
                        )
                        Box(Modifier.weight(1f)) {
                            AssistantEditListContent(
                                items = items,
                                loading = loading,
                                failure = failure,
                                onReload = { scope.launch { reload() } },
                                onOpen = { selected = it },
                            )
                        }
                    } else {
                        val latest = items.firstOrNull { it.id == opened.id } ?: opened
                        AssistantEditDetailContent(
                            workspace = workspace,
                            review = review,
                            current = latest,
                            onBusyChange = { detailBusy = it },
                            onBack = { selected = null },
                            onOutcome = { success ->
                                if (success) selected = null
                                scope.launch { reload() }
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
internal fun AssistantEditListContent(
    items: List<FfiAssistantEdit>,
    loading: Boolean,
    failure: AssistantFailure?,
    onReload: () -> Unit,
    onOpen: (FfiAssistantEdit) -> Unit,
) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val message = assistantFailureMessage(context, failure)
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (loading && items.isEmpty()) {
            DelayedActivityMark(ActivityKind.Waiting)
        } else if (message != null) {
            Text(
                text = message,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.danger,
            )
            TextButton(
                onClick = onReload,
                enabled = !loading,
                modifier = Modifier.heightIn(min = 48.dp),
            ) {
                Text(stringResource(R.string.assist_edits_reload))
            }
        } else if (items.isEmpty()) {
            Text(
                text = stringResource(R.string.assist_edits_empty),
                style = MaterialTheme.typography.bodyLarge,
                color = colors.secondary,
                modifier = Modifier.padding(vertical = 24.dp),
            )
        } else {
            val pending = items.filter { it.needsReview() }
            val reviewed = items.filterNot { it.needsReview() }
            if (pending.isNotEmpty()) {
                SectionTitle(stringResource(R.string.assist_needs_review))
                for (edit in pending) {
                    AssistantEditRow(edit = edit, onOpen = onOpen)
                    HorizontalDivider(color = colors.line)
                }
            }
            if (reviewed.isNotEmpty()) {
                SectionTitle(stringResource(R.string.assist_edit_reviewed))
                for (edit in reviewed) {
                    AssistantEditRow(edit = edit, onOpen = onOpen)
                    HorizontalDivider(color = colors.line)
                }
            }
        }
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.labelLarge,
        color = LocalBasaColors.current.secondary,
        modifier = Modifier.padding(top = 12.dp, bottom = 4.dp),
    )
}

@Composable
internal fun AssistantEditRow(edit: FfiAssistantEdit, enabled: Boolean = true, onOpen: (FfiAssistantEdit) -> Unit) {
    val colors = LocalBasaColors.current
    val status = stringResource(editStatusLabel(edit))
    val origin = stringResource(
        if (edit.origin == FfiAssistantOrigin.UPKEEP) R.string.assist_edit_upkeep else R.string.assist_edit_chat,
    )
    val date = remember(edit.tMs) { assistantDate(edit.tMs) }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clickable(enabled = enabled, role = Role.Button) { onOpen(edit) }
            .padding(vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(
                imageVector = ImageVector.vectorResource(
                    if (edit.createsPage) R.drawable.foundation_ic_add else R.drawable.foundation_ic_doc,
                ),
                contentDescription = null,
                tint = colors.secondary,
                modifier = Modifier.size(18.dp),
            )
            Spacer(Modifier.width(8.dp))
            Text(
                text = edit.title,
                style = MaterialTheme.typography.titleSmall,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Text(
            text = if (edit.operation == FfiAssistantOperation.TRASH) {
                stringResource(operationLabel(edit.operation))
            } else edit.summary,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.ink,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            text = stringResource(R.string.assist_edit_status_line, status, origin, date),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
    }
}

internal fun editStatusLabel(edit: FfiAssistantEdit): Int = when (edit.state) {
    FfiAssistantEditState.PROPOSED -> R.string.assist_edit_proposed
    FfiAssistantEditState.APPLIED -> when {
        edit.operation == FfiAssistantOperation.TRASH -> R.string.assist_trashed
        edit.createsPage -> R.string.assist_edit_created
        else -> R.string.assist_edit_edited
    }
    FfiAssistantEditState.UNDONE -> R.string.assist_edit_undone
}

@Composable
internal fun AssistantEditDetailContent(
    workspace: Workspace,
    review: AssistantReview,
    current: FfiAssistantEdit,
    onBack: () -> Unit,
    onOutcome: (success: Boolean) -> Unit,
    onBusyChange: (Boolean) -> Unit = {},
) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val cramped = androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp < 360 ||
        androidx.compose.ui.platform.LocalDensity.current.fontScale >= 2f
    var busy by remember { mutableStateOf(false) }
    var loaded by remember { mutableStateOf(false) }
    var confirmUndo by remember { mutableStateOf<FfiAssistantEdit?>(null) }
    var confirmAccept by remember { mutableStateOf<FfiAssistantEdit?>(null) }
    var failureMessage by remember { mutableStateOf<String?>(null) }
    val status = stringResource(editStatusLabel(current))
    val reviewFailure = assistantFailureMessage(context, review.failure)
    val problem = current.problem
    val trash = current.operation == FfiAssistantOperation.TRASH
    val accept = if (trash) R.string.assist_op_trash else R.string.assist_edit_accept

    LaunchedEffect(current) {
        val changed = context.getString(R.string.assist_edit_changed)
        if (confirmAccept != null && confirmAccept != current) {
            confirmAccept = null
            failureMessage = changed
        }
        if (confirmUndo != null && confirmUndo != current) {
            confirmUndo = null
            failureMessage = changed
        }
    }
    LaunchedEffect(current.diff) {
        loaded = false
        withFrameNanos { }
        loaded = true
    }
    LaunchedEffect(busy) { onBusyChange(busy) }
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { onBusyChange(false) } }

    fun act(edit: FfiAssistantEdit, action: ReviewAction) {
        if (busy || review.busy) return
        busy = true
        failureMessage = null
        scope.launch {
            try {
                review.act(edit, action)
                val failed = review.failure
                if (failed != null) {
                    failureMessage = assistantFailureMessage(context, failed) ?: context.getString(R.string.assist_error_generic)
                    onOutcome(false)
                } else {
                    onOutcome(true)
                }
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (error: Throwable) {
                failureMessage = workspace.message(error)
                onOutcome(false)
            } finally {
                busy = false
            }
        }
    }

    Column(Modifier.fillMaxSize()) {
        AssistantTopBar(
            title = status,
            onBack = if (busy) null else onBack,
        )
        Column(Modifier.weight(1f).fillMaxWidth()) {
            val detail = remember(current) { editDetailText(context, current) }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                RevisionDiff(
                    diff = current.diff,
                    heading = current.title,
                    detail = detail,
                )
            }
            if (!problem.isNullOrBlank() || (reviewFailure != null && failureMessage == null) ||
                failureMessage != null
            ) {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (!problem.isNullOrBlank()) {
                        Text(
                            text = problem,
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.warning,
                        )
                    }
                    if (reviewFailure != null && failureMessage == null) {
                        Text(
                            text = reviewFailure,
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.danger,
                        )
                    }
                    if (failureMessage != null) {
                        Text(
                            text = failureMessage ?: "",
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.danger,
                        )
                    }
                }
            }
        }
        HorizontalDivider(color = colors.line)
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (busy) {
                Row(
                    modifier = Modifier.heightIn(min = 48.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    ActivityMark(ActivityKind.Writing)
                }
            } else {
                val actionsEnabled = loaded && !review.busy
                if (trash && problem != null) {
                    TextButton(onClick = { onBack(); workspace.navigator.go(Route.Trash) }) {
                        Text(stringResource(R.string.assist_open_trash))
                    }
                }
                val writesBlocked = workspace.readOnly
                if (writesBlocked) {
                    Text(
                        text = stringResource(R.string.assist_mode_read_only_device),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
                when (current.state) {
                    FfiAssistantEditState.PROPOSED -> if (cramped) {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(
                                onClick = { confirmAccept = current },
                                enabled = actionsEnabled && problem == null && !writesBlocked,
                                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                            ) { Text(stringResource(accept)) }
                            OutlinedButton(
                                onClick = { act(current, ReviewAction.DISMISS) },
                                enabled = actionsEnabled,
                                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                            ) { Text(stringResource(R.string.assist_edit_dismiss), color = colors.danger) }
                        }
                    } else {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            OutlinedButton(
                                onClick = { act(current, ReviewAction.DISMISS) },
                                enabled = actionsEnabled,
                                modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                            ) { Text(stringResource(R.string.assist_edit_dismiss), color = colors.danger) }
                            Button(
                                onClick = { confirmAccept = current },
                                enabled = actionsEnabled && problem == null && !writesBlocked,
                                modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                            ) { Text(stringResource(accept)) }
                        }
                    }
                    FfiAssistantEditState.APPLIED -> {
                        val undo: @Composable (Modifier) -> Unit = { modifier ->
                            OutlinedButton(
                                onClick = { confirmUndo = current },
                                enabled = actionsEnabled && problem == null && !writesBlocked,
                                modifier = modifier,
                            ) { Text(stringResource(if (trash) R.string.assist_restore else R.string.assist_edit_undo), color = colors.danger) }
                        }
                        val secondary: @Composable (Modifier) -> Unit = { modifier ->
                            if (!current.seen) {
                                Button(
                                    onClick = { act(current, ReviewAction.MARK_SEEN) },
                                    enabled = actionsEnabled,
                                    modifier = modifier,
                                ) { Text(stringResource(R.string.assist_edit_mark_reviewed)) }
                            } else {
                                OutlinedButton(
                                    onClick = { act(current, ReviewAction.DISMISS) },
                                    enabled = actionsEnabled,
                                    modifier = modifier,
                                ) { Text(stringResource(R.string.assist_edit_hide)) }
                            }
                        }
                        if (cramped) {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                secondary(Modifier.fillMaxWidth().heightIn(min = 48.dp))
                                undo(Modifier.fillMaxWidth().heightIn(min = 48.dp))
                            }
                        } else {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                undo(Modifier.weight(1f).heightIn(min = 48.dp))
                                secondary(Modifier.weight(1f).heightIn(min = 48.dp))
                            }
                        }
                    }
                    FfiAssistantEditState.UNDONE -> OutlinedButton(
                        onClick = { act(current, ReviewAction.DISMISS) },
                        enabled = actionsEnabled,
                        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.assist_edit_hide))
                    }
                }
            }
        }
    }

    confirmUndo?.let { target ->
        AssistDialog(
            title = stringResource(if (trash) R.string.assist_restore_title else R.string.assist_edit_undo_title),
            confirmLabel = stringResource(if (trash) R.string.assist_restore else R.string.assist_edit_undo_confirm),
            onConfirm = {
                confirmUndo = null
                if (target != current) {
                    failureMessage = context.getString(R.string.assist_edit_changed)
                } else {
                    act(target, ReviewAction.UNDO)
                }
            },
            onDismiss = { confirmUndo = null },
            destructive = !trash,
        ) {
            DisclosureText(
                stringResource(
                    if (trash) R.string.assist_restore_body else if (target.createsPage) R.string.assist_edit_undo_created_body else R.string.assist_edit_undo_edited_body,
                ),
            )
            VaultWriteNotice(workspace)
        }
    }

    confirmAccept?.let { target ->
        AssistDialog(
            title = stringResource(if (trash) R.string.assist_trash_title else R.string.assist_edit_accept_title),
            destructive = trash,
            confirmLabel = stringResource(accept),
            onConfirm = {
                confirmAccept = null
                if (target != current) {
                    failureMessage = context.getString(R.string.assist_edit_changed)
                } else {
                    act(target, ReviewAction.ACCEPT)
                }
            },
            onDismiss = { confirmAccept = null },
        ) {
            DisclosureText(target.title)
            if (trash) trashDetails(context, target).forEach { DisclosureText(it) }
            else target.sideEffects.forEach { DisclosureText(it) }
            target.warnings.forEach { DisclosureText(it) }
            if (!trash && target.summary.isNotBlank()) {
                DisclosureText(target.summary)
            }
            VaultWriteNotice(workspace)
        }
    }

    failureMessage?.let { message ->
        AlertDialog(
            onDismissRequest = { failureMessage = null },
            title = { Text(stringResource(R.string.assist_edit_update_failed)) },
            text = { Text(message) },
            confirmButton = {
                TextButton(onClick = { failureMessage = null }) {
                    Text(stringResource(R.string.assist_ok))
                }
            },
        )
    }
}

private fun trashDetails(context: android.content.Context, edit: FfiAssistantEdit): List<String> = buildList {
    edit.destination?.takeIf { it.isNotBlank() }?.let {
        add(context.getString(R.string.assist_trash_original, it))
    }
    if (edit.sideEffects.isNotEmpty()) {
        add(context.getString(R.string.assist_trash_children, edit.sideEffects.size))
        for (title in edit.sideEffects) add("• $title")
    }
}

private fun editDetailText(context: android.content.Context, edit: FfiAssistantEdit): String {
    val lines = mutableListOf<String>()
    lines += context.getString(operationLabel(edit.operation))
    lines += context.getString(editStatusLabel(edit))
    if (edit.origin == FfiAssistantOrigin.UPKEEP) {
        lines += context.getString(R.string.assist_edit_upkeep)
    } else {
        lines += context.getString(R.string.assist_edit_chat)
    }
    if (edit.operation != FfiAssistantOperation.TRASH && edit.summary.isNotBlank()) lines += edit.summary
    if (edit.operation == FfiAssistantOperation.TRASH) {
        lines += trashDetails(context, edit)
    } else {
        if (!edit.destination.isNullOrBlank()) lines += edit.destination.orEmpty()
        lines += edit.sideEffects
    }
    lines += edit.model + " · " + assistantDate(edit.tMs)
    lines += edit.warnings
    return lines.filter { it.isNotBlank() }.joinToString("\n")
}

/** Full-screen detail over a list, used where a suggestion is opened outside the changes panel. */
@Composable
internal fun AssistantEditDetailDialog(
    workspace: Workspace,
    review: AssistantReview,
    opened: FfiAssistantEdit,
    onClose: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    val current = review.items.firstOrNull { it.id == opened.id } ?: opened

    LaunchedEffect(opened.id) {
        try {
            review.load(null)
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (_: Throwable) {
            // The review state holds the failure for the screen to show.
        }
    }

    Dialog(
        onDismissRequest = { if (!busy) onClose() },
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(Modifier.fillMaxSize(), color = colors.canvas) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .windowInsetsPadding(WindowInsets.safeDrawing),
            ) {
                AssistantEditDetailContent(
                    workspace = workspace,
                    review = review,
                    current = current,
                    onBusyChange = { busy = it },
                    onBack = onClose,
                    onOutcome = { success ->
                        if (success) {
                            onClose()
                        } else {
                            scope.launch {
                                try {
                                    review.load(null)
                                } catch (cancel: CancellationException) {
                                    throw cancel
                                } catch (_: Throwable) {
                                    // Failure stays visible in the detail.
                                }
                            }
                        }
                    },
                )
            }
        }
    }
}
