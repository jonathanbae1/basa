package dev.basa.android.capture

import android.content.Context
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.assistant.VaultWriteNotice
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassIconButton
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.SegmentedControl
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.feedback
import dev.basa.android.ui.surfaceCard
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.VaultException

@Composable
fun CaptureSheet(workspace: Workspace, navigator: Navigator, id: String) {
    val draftFlow = remember(id) { CaptureQueue.draft(id) }
    val draft by draftFlow.collectAsState()
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val view = LocalView.current
    val focusRequester = remember { FocusRequester() }

    var editedText by rememberSaveable(id) { mutableStateOf<String?>(null) }
    var editedTask by rememberSaveable(id) { mutableStateOf<Boolean?>(null) }
    var parentChosen by rememberSaveable(id) { mutableStateOf(false) }
    var parentId by rememberSaveable(id) { mutableStateOf<String?>(null) }
    var saving by remember { mutableStateOf(false) }
    var queued by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var showPicker by rememberSaveable { mutableStateOf(false) }
    var pendingSlot by remember { mutableStateOf<Int?>(null) }
    var confirmSave by remember { mutableStateOf(false) }
    var repicked by remember { mutableStateOf(false) }
    var reopened by remember { mutableIntStateOf(0) }

    val text = editedText ?: draft.text
    val task = editedTask ?: draft.task
    val parent = if (parentChosen) parentId else draft.parentId
    val parentNode = workspace.page(parent)
    val parentMissing = (parent != null && parentNode == null && workspace.pages.isNotEmpty()) ||
        (draft.problem == CaptureProblem.MissingParent && !repicked)
    val hasText = text.any { !it.isWhitespace() }
    val receiving = draft.stage == CaptureStage.Receiving ||
        draft.slots.any { it.stage == CaptureSlotStage.Waiting || it.stage == CaptureSlotStage.Copying }
    val slotsReady = draft.slots.all { it.stage == CaptureSlotStage.Ready }
    val isQueued = queued || draft.stage == CaptureStage.Ready
    val delivered = draft.stage == CaptureStage.Delivered
    val unavailable = draft.problem == CaptureProblem.Unavailable
    val canSave = !saving && !receiving && slotsReady && !isQueued && !delivered &&
        (hasText || draft.slots.isNotEmpty()) && !parentMissing && !unavailable
    val dirty = text != draft.originalText || task != draft.task ||
        (parentChosen && parentId != draft.parentId) || draft.incoming || draft.slots.isNotEmpty()

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val slot = pendingSlot
        pendingSlot = null
        if (uri != null && slot != null) {
            scope.launch {
                try {
                    CaptureQueue.replace(id, slot, uri)
                } catch (cancel: CancellationException) {
                    throw cancel
                } catch (failure: Throwable) {
                    workspace.report(failure)
                }
            }
        }
    }

    fun discardAndClose() {
        if (saving) return
        scope.launch {
            try {
                CaptureQueue.discard(id)
                navigator.dismiss()
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (failure: Throwable) {
                error = workspace.message(failure)
            }
        }
    }

    fun close() {
        if (saving) return
        scope.launch {
            if (draft.stage == CaptureStage.Draft && text.isBlank() && draft.slots.isEmpty() && !draft.incoming) {
                try {
                    CaptureQueue.discard(id)
                } catch (cancel: CancellationException) {
                    throw cancel
                } catch (failure: Throwable) {
                    workspace.report(failure)
                    // A swipe has already hidden the sheet, so it has to be shown anew.
                    reopened += 1
                    return@launch
                }
            }
            navigator.dismiss()
        }
    }

    fun submit() {
        if (saving || !canSave) return
        val confirmedText = text
        val confirmedTask = task
        val confirmedParent = parent
        val place = confirmedParent?.let { workspace.page(it)?.title }
            ?: context.getString(R.string.assist_top_level)
        saving = true
        error = null
        scope.launch {
            try {
                val deliveredId = CaptureQueue.save(workspace, id, confirmedText, confirmedTask, confirmedParent)
                if (deliveredId.isNotEmpty()) {
                    view.feedback(Feedback.Success)
                    try {
                        workspace.refresh()
                    } catch (cancel: CancellationException) {
                        throw cancel
                    } catch (failure: Throwable) {
                        workspace.report(failure)
                    }
                    navigator.dismiss()
                    workspace.captureSaved(deliveredId, place)
                } else {
                    saving = false
                    queued = true
                }
            } catch (cancel: CancellationException) {
                saving = false
                throw cancel
            } catch (failure: Throwable) {
                saving = false
                error = captureFailure(context, failure)
                if (failure is VaultException.PageNotFound) {
                    repicked = false
                    try {
                        workspace.refresh()
                    } catch (cancel: CancellationException) {
                        throw cancel
                    } catch (refreshFailure: Throwable) {
                        workspace.report(refreshFailure)
                    }
                }
            }
        }
    }

    HoldArrival(navigator, dirty = dirty || saving)

    key(reopened) {
        BasaSheet(
            onClose = {
                when {
                    isQueued || delivered -> navigator.dismiss()
                    dirty -> discardAndClose()
                    else -> close()
                }
            },
            locked = saving,
            unsaved = dirty && !isQueued && !delivered,
            discardMessage = stringResource(
                if (draft.incoming) R.string.assist_discard_share_body else R.string.foundation_discard_body,
            ),
        ) { requestClose ->
            Column(
                modifier = Modifier.fillMaxWidth().fillMaxHeight().imePadding().onPreviewKeyEvent { event ->
                    if (event.type == KeyEventType.KeyDown && event.isCtrlPressed &&
                        (event.key == Key.Enter || event.key == Key.NumPadEnter)
                    ) {
                        if (canSave) confirmSave = true
                        true
                    } else {
                        false
                    }
                },
            ) {
                BackHandler {
                    if (saving) return@BackHandler
                    if (showPicker) showPicker = false else requestClose()
                }
                if (showPicker) {
                    DestinationPicker(
                        workspace = workspace,
                        parent = parent,
                        onBack = { showPicker = false },
                        onPick = { picked ->
                            if (picked != parent) view.feedback(Feedback.Selection)
                            parentChosen = true
                            parentId = picked
                            repicked = true
                            showPicker = false
                        },
                    )
                    return@Column
                }
                SheetHeader(
                    title = stringResource(
                        if (draft.incoming) R.string.assist_capture_share_title else R.string.assist_quick_capture,
                    ),
                    closeLabel = stringResource(
                        if (isQueued || delivered) R.string.assist_close else R.string.assist_cancel,
                    ),
                    onClose = requestClose,
                    closeEnabled = !saving,
                    confirm = if (!isQueued && !delivered && !unavailable) {
                        stringResource(if (saving) R.string.assist_saving else R.string.assist_save)
                    } else {
                        null
                    },
                    confirmEnabled = canSave,
                    onConfirm = { if (canSave) confirmSave = true },
                )
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = Space.screen)
                        .padding(bottom = Space.end),
                    verticalArrangement = Arrangement.spacedBy(Space.group),
                ) {
                    if (unavailable) {
                        Text(
                            text = stringResource(assistProblemText(CaptureProblem.Unavailable)),
                            style = MaterialTheme.typography.bodyLarge,
                            color = colors.danger,
                        )
                        return@Column
                    }
                    if (delivered || isQueued) {
                        Text(
                            text = stringResource(
                                if (delivered) R.string.assist_capture_delivered else R.string.assist_capture_queued,
                            ),
                            style = MaterialTheme.typography.bodyLarge,
                            color = colors.secondary,
                        )
                        Text(
                            text = text,
                            style = MaterialTheme.typography.bodyLarge,
                            color = colors.ink,
                        )
                    } else {
                        val kindLabel = stringResource(R.string.assist_capture_as)
                        SegmentedControl(
                            options = listOf(
                                stringResource(R.string.assist_note),
                                stringResource(R.string.assist_task),
                            ),
                            selected = if (task) 1 else 0,
                            modifier = Modifier.semantics { contentDescription = kindLabel },
                            enabled = !saving && !receiving,
                        ) { index ->
                            if ((index == 1) == task) return@SegmentedControl
                            view.feedback(Feedback.Selection)
                            editedTask = index == 1
                        }
                        if (!draft.incoming) {
                            Column {
                                // The new page moves under the destination when the two do not fit side by side.
                                @OptIn(ExperimentalLayoutApi::class)
                                FlowRow(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    DestinationRow(
                                        parentMissing = parentMissing,
                                        parent = parentNode,
                                        enabled = !saving,
                                        onClick = { showPicker = true },
                                    )
                                    if (!hasText && draft.slots.isEmpty()) {
                                        NewPageButton(enabled = !saving && !parentMissing) {
                                            view.feedback(Feedback.Selection)
                                            navigator.dismiss()
                                            workspace.newPage(parent)
                                        }
                                    }
                                }
                                HorizontalDivider(thickness = 0.5.dp, color = colors.line)
                            }
                            if (parentMissing) {
                                Text(
                                    text = stringResource(R.string.assist_missing_parent),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.warning,
                                )
                            }
                        }
                        if (receiving) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(Space.inline),
                            ) {
                                LinearProgressIndicator(modifier = Modifier.weight(1f))
                                Text(
                                    text = stringResource(R.string.assist_capture_receiving),
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = colors.secondary,
                                )
                            }
                        }
                        if (draft.slots.isNotEmpty()) {
                            Column(verticalArrangement = Arrangement.spacedBy(Space.group)) {
                                for (slot in draft.slots) {
                                    SlotRow(
                                        slot = slot,
                                        enabled = !saving && !isQueued,
                                        onRemove = {
                                            scope.launch {
                                                try {
                                                    CaptureQueue.remove(id, slot.index)
                                                } catch (cancel: CancellationException) {
                                                    throw cancel
                                                } catch (failure: Throwable) {
                                                    workspace.report(failure)
                                                }
                                            }
                                        },
                                        onRetry = { uri ->
                                            scope.launch {
                                                try {
                                                    CaptureQueue.replace(id, slot.index, uri)
                                                } catch (cancel: CancellationException) {
                                                    throw cancel
                                                } catch (failure: Throwable) {
                                                    workspace.report(failure)
                                                }
                                            }
                                        },
                                        onReselect = {
                                            pendingSlot = slot.index
                                            picker.launch(arrayOf("*/*"))
                                        },
                                    )
                                }
                            }
                        }
                        draft.problem?.let { problem ->
                            if (problem != CaptureProblem.Unavailable) {
                                Text(
                                    text = stringResource(assistProblemText(problem)),
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = colors.danger,
                                )
                            }
                        }
                        if (!slotsReady && !receiving) {
                            Text(
                                text = stringResource(R.string.assist_capture_incomplete),
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.warning,
                            )
                        }
                        val textLabel = stringResource(if (task) R.string.assist_task_text else R.string.assist_note_text)
                        val placeholder = stringResource(if (task) R.string.assist_new_task else R.string.assist_new_note)
                        BasicTextField(
                            value = text,
                            onValueChange = { editedText = it },
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 240.dp)
                                .focusRequester(focusRequester)
                                .semantics { contentDescription = textLabel },
                            enabled = !saving,
                            textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.ink),
                            cursorBrush = SolidColor(colors.accent),
                            decorationBox = { field ->
                                if (text.isEmpty()) {
                                    Text(
                                        text = placeholder,
                                        style = MaterialTheme.typography.bodyLarge,
                                        color = colors.secondary,
                                    )
                                }
                                field()
                            },
                        )
                        // Asked here so that the field is in the sheet's window when the focus is requested.
                        LaunchedEffect(Unit) {
                            if (!draft.incoming && draft.originalText.isEmpty() && draft.text.isEmpty()) {
                                runCatching { focusRequester.requestFocus() }
                            }
                        }
                    }
                }
            }
        }
    }

    if (confirmSave) {
        val placeName = parent?.let { workspace.page(it)?.title } ?: stringResource(R.string.assist_top_level)
        AlertDialog(
            onDismissRequest = { if (!saving) confirmSave = false },
            title = { Text(stringResource(R.string.assist_capture_save_title)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                    Text(stringResource(R.string.assist_save_to, placeName))
                    VaultWriteNotice(workspace, mentionPartialFiles = draft.slots.isNotEmpty())
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmSave = false
                        submit()
                    },
                    enabled = !saving,
                ) {
                    Text(stringResource(R.string.assist_save), color = colors.accent)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmSave = false }, enabled = !saving) {
                    Text(stringResource(R.string.assist_cancel))
                }
            },
        )
    }

    error?.let { message ->
        AlertDialog(
            onDismissRequest = { error = null },
            title = { Text(stringResource(R.string.assist_capture_failed_title)) },
            text = { Text(message) },
            confirmButton = {
                TextButton(onClick = {
                    error = null
                    runCatching { focusRequester.requestFocus() }
                }) {
                    Text(stringResource(R.string.assist_keep_editing))
                }
            },
        )
    }
}

@Composable
private fun NewPageButton(enabled: Boolean, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .alpha(if (enabled) 1f else 0.45f)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .heightIn(min = 48.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_new_page),
            contentDescription = null,
            tint = colors.accent,
            modifier = Modifier.size(20.dp),
        )
        Text(stringResource(R.string.assist_new_page), style = MaterialTheme.typography.bodyLarge, color = colors.accent)
    }
}

@Composable
private fun DestinationRow(
    parentMissing: Boolean,
    parent: uniffi.basa_ffi.FfiPageNode?,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val name = parent?.title ?: stringResource(R.string.assist_top_level)
    val label = stringResource(R.string.assist_save_in)
    Row(
        modifier = Modifier
            .heightIn(min = 48.dp)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = "$label, $name" },
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, color = colors.secondary)
        if (parentMissing) {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                contentDescription = null,
                tint = colors.warning,
                modifier = Modifier.size(20.dp),
            )
        } else if (parent != null) {
            PageMark(icon = parent.icon, kind = parent.kind, isFolder = parent.isFolder)
        } else {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_home),
                contentDescription = null,
                tint = colors.secondary,
                modifier = Modifier.size(20.dp),
            )
        }
        Text(
            text = name,
            style = MaterialTheme.typography.bodyLarge,
            color = if (parentMissing) colors.warning else colors.ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false),
        )
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.library_ic_chevron_right),
            contentDescription = null,
            tint = colors.muted,
            modifier = Modifier.size(20.dp),
        )
    }
}

@Composable
private fun DestinationPicker(
    workspace: Workspace,
    parent: String?,
    onBack: () -> Unit,
    onPick: (String?) -> Unit,
) {
    val colors = LocalBasaColors.current
    var query by rememberSaveable { mutableStateOf("") }
    val term = query.trim()
    val searching = term.isNotEmpty()
    val pages = remember(workspace.pages, term) {
        if (!searching) workspace.pages
        else workspace.pages.filter { it.title.contains(term, ignoreCase = true) }
    }
    val recent = remember(workspace.pages, workspace.recent, searching) {
        if (searching) emptyList()
        else workspace.recent.mapNotNull { id -> workspace.page(id) }.take(5)
    }
    Column(modifier = Modifier.fillMaxSize()) {
        // The same bar as the sheet's, with the way back where its close button is.
        Box(Modifier.fillMaxWidth().padding(start = Space.screen - 2.dp, end = Space.screen, bottom = Space.group)) {
            GlassIconButton(
                icon = R.drawable.foundation_ic_back,
                label = stringResource(R.string.assist_back),
                modifier = Modifier.align(Alignment.CenterStart),
                onClick = onBack,
            )
            Text(
                text = stringResource(R.string.assist_save_in),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
                textAlign = TextAlign.Center,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.align(Alignment.Center).padding(horizontal = 48.dp).semantics { heading() },
            )
        }
        GlassSearchField(
            value = query,
            onValueChange = { query = it },
            placeholder = stringResource(R.string.assist_search_pages),
            clearLabel = stringResource(R.string.meetings_clear_search),
            modifier = Modifier.padding(horizontal = Space.screen).padding(bottom = Space.group),
        )
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = Space.screen, end = Space.screen, bottom = Space.end),
        ) {
            if (!searching) {
                item(key = "\u0000root") {
                    RootRow(checked = parent == null, onClick = { onPick(null) })
                }
                if (recent.isNotEmpty()) {
                    item(key = "\u0000recent-header") {
                        SectionHeader(stringResource(R.string.assist_recent))
                    }
                    itemsIndexed(recent, key = { _, node -> "recent:" + node.id }) { index, node ->
                        PickerRow(
                            checked = parent == node.id,
                            indentDp = 0,
                            modifier = Modifier.groupedRow(first = index == 0, last = index == recent.lastIndex),
                            onClick = { onPick(node.id) },
                        ) {
                            PageStock(node, showPath = true)
                        }
                    }
                }
                if (pages.isNotEmpty()) {
                    item(key = "\u0000all-header") {
                        SectionHeader(stringResource(R.string.assist_all_pages))
                    }
                }
            }
            itemsIndexed(pages, key = { _, node -> node.id }) { index, node ->
                PickerRow(
                    checked = parent == node.id,
                    indentDp = if (searching) 0 else minOf(node.depth.toInt(), 4) * 12,
                    modifier = Modifier.groupedRow(first = index == 0, last = index == pages.lastIndex),
                    onClick = { onPick(node.id) },
                ) {
                    PageStock(node, showPath = searching)
                }
            }
            if (pages.isEmpty() && searching) {
                item(key = "\u0000empty") {
                    Text(
                        text = stringResource(R.string.assist_no_matching_pages),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                        modifier = Modifier.padding(top = Space.section),
                    )
                }
            }
        }
    }
}

@Composable
private fun SectionHeader(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.titleMedium,
        fontWeight = FontWeight.SemiBold,
        color = LocalBasaColors.current.ink,
        modifier = Modifier.padding(top = Space.section, bottom = Space.heading).semantics { heading() },
    )
}

@Composable
private fun SlotRow(
    slot: CaptureSlot,
    enabled: Boolean,
    onRemove: () -> Unit,
    onRetry: (Uri) -> Unit,
    onReselect: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().surfaceCard().padding(Space.card),
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(Space.inline),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                Text(
                    text = slot.displayName,
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                val detail = when (slot.stage) {
                    CaptureSlotStage.Copying, CaptureSlotStage.Waiting -> {
                        val total = slot.totalBytes
                        if (total != null && total > 0L) {
                            stringResource(
                                R.string.assist_capture_attachment_size,
                                formatBytes(slot.bytes),
                                formatBytes(total),
                            )
                        } else {
                            stringResource(R.string.assist_capture_copying, slot.displayName)
                        }
                    }
                    CaptureSlotStage.Ready -> {
                        val total = slot.totalBytes
                        if (total != null && total > 0L && total != slot.bytes) {
                            stringResource(
                                R.string.assist_capture_attachment_size,
                                formatBytes(slot.bytes),
                                formatBytes(total),
                            )
                        } else {
                            formatBytes(slot.bytes)
                        }
                    }
                    CaptureSlotStage.Failed -> slot.problem?.let { stringResource(assistProblemText(it)) }
                        ?: stringResource(R.string.assist_capture_delivery_failed)
                }
                Text(
                    text = detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (slot.stage == CaptureSlotStage.Failed) colors.danger else colors.secondary,
                )
            }
            // The cross, not the target around it, sits on the card's edge.
            IconButton(onClick = onRemove, enabled = enabled, modifier = Modifier.offset(x = Space.inline)) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                    contentDescription = stringResource(R.string.assist_capture_remove_file, slot.displayName),
                )
            }
        }
        if (slot.stage == CaptureSlotStage.Copying || slot.stage == CaptureSlotStage.Waiting) {
            if (slot.totalBytes != null && slot.totalBytes > 0L) {
                LinearProgressIndicator(
                    progress = { slot.progress.coerceIn(0f, 1f) },
                    modifier = Modifier.fillMaxWidth(),
                )
            } else {
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }
        }
        if (slot.stage == CaptureSlotStage.Failed && enabled) {
            Column {
                val uri = slot.uri
                if (uri != null) {
                    SlotAction(stringResource(R.string.assist_capture_retry_copy, slot.displayName)) { onRetry(uri) }
                }
                SlotAction(stringResource(R.string.assist_capture_reselect, slot.displayName), onReselect)
            }
        }
    }
}

@Composable
private fun SlotAction(text: String, onClick: () -> Unit) {
    Box(
        modifier = Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Text(text, style = MaterialTheme.typography.bodyLarge, color = LocalBasaColors.current.accent)
    }
}

internal fun formatBytes(bytes: Long): String = when {
    bytes >= 1_048_576L -> String.format(Locale.getDefault(), "%.1f MB", bytes / 1_048_576.0)
    bytes >= 1024L -> String.format(Locale.getDefault(), "%.1f KB", bytes / 1024.0)
    else -> "$bytes B"
}

internal fun captureFailure(context: Context, error: Throwable): String = when (error) {
    is VaultException.PageNotFound -> context.getString(R.string.assist_capture_missing_parent)
    is VaultException.InvalidArgument -> context.getString(R.string.assist_capture_invalid_text)
    else -> {
        val raw = error.message
        when {
            raw == "Unavailable" -> context.getString(R.string.assist_capture_unavailable)
            raw.isNullOrBlank() || raw == "Not open" -> context.getString(R.string.assist_capture_storage_failed)
            else -> raw
        }
    }
}

internal fun assistProblemText(problem: CaptureProblem): Int = when (problem) {
    CaptureProblem.Unsupported -> R.string.assist_problem_unsupported
    CaptureProblem.LostAccess -> R.string.assist_problem_lost_access
    CaptureProblem.Interrupted -> R.string.assist_problem_interrupted
    CaptureProblem.TooLarge -> R.string.assist_problem_too_large
    CaptureProblem.TooManyParts -> R.string.assist_problem_too_many_parts
    CaptureProblem.NoSpace -> R.string.assist_problem_no_space
    CaptureProblem.Unreadable -> R.string.assist_problem_unreadable
    CaptureProblem.MissingParent -> R.string.assist_problem_missing_parent
    CaptureProblem.DeliveryFailed -> R.string.assist_problem_delivery_failed
    CaptureProblem.StorageFailed -> R.string.assist_problem_storage_failed
    CaptureProblem.Unavailable -> R.string.assist_problem_unavailable
}
