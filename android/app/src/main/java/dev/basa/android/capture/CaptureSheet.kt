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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.assistant.VaultWriteNotice
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.feedback
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.util.Locale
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
    var confirmDiscard by remember { mutableStateOf(false) }
    var showPicker by rememberSaveable { mutableStateOf(false) }
    var pendingSlot by remember { mutableStateOf<Int?>(null) }
    var confirmSave by remember { mutableStateOf(false) }
    var repicked by remember { mutableStateOf(false) }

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
        confirmDiscard = false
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
                    return@launch
                }
            }
            navigator.dismiss()
        }
    }

    fun requestClose() {
        if (saving) return
        if (isQueued || delivered) {
            navigator.dismiss()
            return
        }
        if (dirty) confirmDiscard = true else close()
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

    LaunchedEffect(Unit) {
        if (!draft.incoming && draft.originalText.isEmpty() && draft.text.isEmpty()) {
            runCatching { focusRequester.requestFocus() }
        }
    }

    BackHandler(enabled = true) {
        if (saving) return@BackHandler
        if (showPicker) showPicker = false else requestClose()
    }

    HoldArrival(navigator, dirty = dirty || saving)

    Surface(
        modifier = Modifier.fillMaxSize().onPreviewKeyEvent { event ->
            if (event.type == KeyEventType.KeyDown && event.isCtrlPressed &&
                (event.key == Key.Enter || event.key == Key.NumPadEnter)
            ) {
                if (canSave) confirmSave = true
                true
            } else {
                false
            }
        },
        color = colors.canvas,
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .imePadding(),
        ) {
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
            } else {
                CaptureTopBar(
                    title = stringResource(
                        if (draft.incoming) R.string.assist_capture_share_title else R.string.assist_quick_capture,
                    ),
                    saving = saving,
                    cancelLabel = stringResource(if (isQueued || delivered) R.string.assist_close else R.string.assist_cancel),
                    saveEnabled = canSave,
                    showSave = !isQueued && !delivered && !unavailable,
                    onCancel = { if (isQueued || delivered) navigator.dismiss() else requestClose() },
                    onSave = { if (canSave) confirmSave = true },
                )
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 20.dp, vertical = 12.dp)
                        .navigationBarsPadding(),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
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
                        KindPicker(
                            task = task,
                            enabled = !saving && !receiving,
                            onChange = {
                                if (it != task) view.feedback(Feedback.Selection)
                                editedTask = it
                            },
                        )
                        if (!draft.incoming) {
                            DestinationRow(
                                parentMissing = parentMissing,
                                parent = parentNode,
                                enabled = !saving,
                                onClick = { showPicker = true },
                            )
                            if (parentMissing) {
                                Text(
                                    text = stringResource(R.string.assist_missing_parent),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.warning,
                                )
                            }
                            if (!hasText && draft.slots.isEmpty()) {
                                OutlinedButton(
                                    onClick = {
                                        view.feedback(Feedback.Selection)
                                        navigator.dismiss()
                                        workspace.newPage(parent)
                                    },
                                    enabled = !saving && !parentMissing,
                                    modifier = Modifier.fillMaxWidth(),
                                ) {
                                    Text(stringResource(R.string.assist_new_page))
                                }
                            }
                        }
                        if (receiving) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                LinearProgressIndicator(modifier = Modifier.weight(1f))
                                Text(
                                    text = stringResource(R.string.assist_capture_receiving),
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = colors.secondary,
                                )
                            }
                        }
                        if (draft.slots.isNotEmpty()) {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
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
                        OutlinedTextField(
                            value = text,
                            onValueChange = { editedText = it },
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 180.dp)
                                .focusRequester(focusRequester)
                                .onPreviewKeyEvent { event ->
                                    if (event.type == KeyEventType.KeyDown && event.isCtrlPressed &&
                                        (event.key == Key.Enter || event.key == Key.NumPadEnter)
                                    ) {
                                        if (canSave) confirmSave = true
                                        true
                                    } else {
                                        false
                                    }
                                },
                            enabled = !saving,
                            label = { Text(stringResource(if (task) R.string.assist_task_text else R.string.assist_note_text)) },
                            placeholder = { Text(stringResource(if (task) R.string.assist_new_task else R.string.assist_new_note)) },
                            minLines = 6,
                        )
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
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(stringResource(R.string.assist_save_to, placeName))
                    VaultWriteNotice(workspace, mentionPartialFiles = draft.slots.isNotEmpty() || draft.incoming)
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

    if (confirmDiscard) {
        AlertDialog(
            onDismissRequest = { if (!saving) confirmDiscard = false },
            title = { Text(stringResource(R.string.assist_discard_changes)) },
            text = {
                if (draft.incoming) {
                    Text(stringResource(R.string.assist_discard_share_body))
                }
            },
            confirmButton = {
                TextButton(onClick = ::discardAndClose, enabled = !saving) {
                    Text(stringResource(R.string.assist_discard), color = colors.danger)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmDiscard = false }, enabled = !saving) {
                    Text(stringResource(R.string.assist_keep_editing))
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
private fun CaptureTopBar(
    title: String,
    saving: Boolean,
    cancelLabel: String,
    saveEnabled: Boolean,
    showSave: Boolean,
    onCancel: () -> Unit,
    onSave: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .statusBarsPadding()
            .padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TextButton(onClick = onCancel, enabled = !saving, modifier = Modifier.heightIn(min = 48.dp)) {
            Text(cancelLabel)
        }
        Text(
            text = title,
            modifier = Modifier.weight(1f).padding(horizontal = 8.dp),
            style = MaterialTheme.typography.titleMedium,
            color = colors.ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (showSave) {
            if (saving) {
                Row(
                    modifier = Modifier.padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    LinearProgressIndicator(modifier = Modifier.width(40.dp))
                    Text(
                        text = stringResource(R.string.assist_saving),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                }
            } else {
                Button(
                    onClick = onSave,
                    enabled = saveEnabled,
                    modifier = Modifier.padding(end = 4.dp).heightIn(min = 48.dp),
                ) {
                    Text(stringResource(R.string.assist_save))
                }
            }
        }
    }
}

@Composable
private fun KindPicker(task: Boolean, enabled: Boolean, onChange: (Boolean) -> Unit) {
    val configuration = LocalConfiguration.current
    val fontScale = LocalDensity.current.fontScale
    val cramped = configuration.screenWidthDp < 360 || fontScale >= 2f
    val label = stringResource(R.string.assist_capture_as)
    if (cramped) {
        var open by remember { mutableStateOf(false) }
        Box {
            OutlinedButton(onClick = { open = true }, enabled = enabled, modifier = Modifier.fillMaxWidth()) {
                Text(
                    text = label + ": " + stringResource(if (task) R.string.assist_task else R.string.assist_note),
                )
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.assist_note)) },
                    onClick = { open = false; if (task) onChange(false) },
                )
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.assist_task)) },
                    onClick = { open = false; if (!task) onChange(true) },
                )
            }
        }
    } else {
        Text(label, style = MaterialTheme.typography.labelLarge, color = LocalBasaColors.current.secondary)
        SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
            SegmentedButton(
                selected = !task,
                onClick = { if (task) onChange(false) },
                enabled = enabled,
                shape = SegmentedButtonDefaults.itemShape(index = 0, count = 2),
            ) {
                Text(stringResource(R.string.assist_note))
            }
            SegmentedButton(
                selected = task,
                onClick = { if (!task) onChange(true) },
                enabled = enabled,
                shape = SegmentedButtonDefaults.itemShape(index = 1, count = 2),
            ) {
                Text(stringResource(R.string.assist_task))
            }
        }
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
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = "$label, $name" },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
        Spacer(Modifier.width(10.dp))
        if (parentMissing) {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                contentDescription = null,
                tint = colors.warning,
                modifier = Modifier.size(18.dp),
            )
            Spacer(Modifier.width(6.dp))
        } else if (parent != null) {
            PageMark(icon = parent.icon, kind = parent.kind, isFolder = parent.isFolder)
            Spacer(Modifier.width(6.dp))
        } else {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_home),
                contentDescription = null,
                tint = colors.secondary,
                modifier = Modifier.size(18.dp),
            )
            Spacer(Modifier.width(6.dp))
        }
        Text(
            text = name,
            style = MaterialTheme.typography.bodyLarge,
            color = if (parentMissing) colors.warning else colors.ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Text("›", style = MaterialTheme.typography.titleMedium, color = colors.muted)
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
    Column(
        modifier = Modifier
            .fillMaxSize()
            .navigationBarsPadding()
            .imePadding(),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = onBack, modifier = Modifier.size(48.dp)) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                    contentDescription = stringResource(R.string.assist_back),
                )
            }
            Text(
                text = stringResource(R.string.assist_save_in),
                style = MaterialTheme.typography.titleMedium,
                color = colors.ink,
                modifier = Modifier.padding(start = 4.dp),
            )
        }
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            singleLine = true,
            placeholder = { Text(stringResource(R.string.assist_search_pages)) },
            leadingIcon = {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_search),
                    contentDescription = null,
                )
            },
        )
        LazyColumn(Modifier.fillMaxSize()) {
            if (!searching) {
                item(key = "\u0000root") {
                    PickerRow(checked = parent == null, indentDp = 0, onClick = { onPick(null) }) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_home),
                            contentDescription = null,
                            modifier = Modifier.size(20.dp),
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.assist_top_level), style = MaterialTheme.typography.bodyLarge)
                    }
                }
                if (recent.isNotEmpty()) {
                    item(key = "\u0000recent-header") {
                        SectionHeader(stringResource(R.string.assist_recent))
                    }
                    items(recent, key = { "recent:" + it.id }) { node ->
                        PickerRow(checked = parent == node.id, indentDp = 0, onClick = { onPick(node.id) }) {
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
            items(pages, key = { it.id }) { node ->
                PickerRow(
                    checked = parent == node.id,
                    indentDp = if (searching) 0 else minOf(node.depth.toInt(), 4) * 12,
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
                        modifier = Modifier.padding(horizontal = 20.dp, vertical = 16.dp),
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
        style = MaterialTheme.typography.labelLarge,
        color = LocalBasaColors.current.secondary,
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp),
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
        modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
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
            IconButton(onClick = onRemove, enabled = enabled, modifier = Modifier.size(48.dp)) {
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
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val uri = slot.uri
                if (uri != null) {
                    TextButton(
                        onClick = { onRetry(uri) },
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.assist_capture_retry_copy, slot.displayName))
                    }
                }
                TextButton(
                    onClick = onReselect,
                    modifier = Modifier.heightIn(min = 48.dp),
                ) {
                    Text(stringResource(R.string.assist_capture_reselect, slot.displayName))
                }
            }
        }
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
