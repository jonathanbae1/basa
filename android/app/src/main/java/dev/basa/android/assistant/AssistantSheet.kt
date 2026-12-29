package dev.basa.android.assistant

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.text.input.TextFieldValue
import dev.basa.android.shell.Route
import kotlinx.coroutines.delay
import uniffi.basa_ffi.AssistantTurnEventKind
import uniffi.basa_ffi.FfiAssistantOutcome
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.AssistantNotebookMascot
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalReduceMotion
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.feedback
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantEdit
import uniffi.basa_ffi.FfiPageRef

private sealed interface AssistPanel {
    data object Chat : AssistPanel
    data object Settings : AssistPanel
    data object Changes : AssistPanel
    data class Edit(val edit: FfiAssistantEdit) : AssistPanel
    data object Upkeep : AssistPanel
    data object Past : AssistPanel
}

private enum class SaveTarget { Current, All }

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun AssistantSheet(workspace: Workspace, navigator: Navigator) {
    val session = workspace.assistant
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val view = LocalView.current
    val reduceMotion = LocalReduceMotion.current
    val current = session.current
    val scrollState = rememberScrollState()
    val focusRequester = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current

    var panel by remember { mutableStateOf<AssistPanel>(AssistPanel.Chat) }
    var initialLoad by remember { mutableStateOf(true) }
    var menuOpen by remember { mutableStateOf(false) }
    var confirmNew by remember { mutableStateOf(false) }
    var saveTarget by remember { mutableStateOf<SaveTarget?>(null) }
    var contextOpen by remember { mutableStateOf(false) }
    var onceMode by remember { mutableStateOf(false) }
    var replaceNext by remember { mutableStateOf(false) }
    var pendingSend by remember { mutableStateOf<Sent?>(null) }
    var pendingOnce by remember { mutableStateOf(false) }
    var pendingCalendar by remember { mutableStateOf(false) }
    var hasSavedKey by remember { mutableStateOf<Boolean?>(null) }
    var confirmInsert by remember { mutableStateOf<AssistantExchange?>(null) }
    var editBusy by remember { mutableStateOf(false) }
    var insertFailure by remember { mutableStateOf<String?>(null) }
    var focusRequest by remember { mutableIntStateOf(0) }
    val calendar = remember(workspace) { AssistantCalendar(workspace) }

    val busy = session.busy
    val saving = session.saving
    val loading = initialLoad || (session.loading && session.config == null)
    val provider = session.provider
    val foreign = current.foreign

    suspend fun safeLoadReview() {
        try {
            session.review.load(null)
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (_: Throwable) {
            // The review state keeps the failure for the changes list to show.
        }
    }

    LaunchedEffect(Unit) {
        try {
            session.load()
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (error: Throwable) {
            workspace.report(error)
        }
        safeLoadReview()
        initialLoad = false
    }
    LaunchedEffect(workspace.generation, workspace.sharedGeneration) {
        safeLoadReview()
    }
    LaunchedEffect(panel) {
        if (panel == AssistPanel.Changes || panel is AssistPanel.Edit) safeLoadReview()
    }
    LaunchedEffect(current.id) {
        onceMode = false
        replaceNext = false
        insertFailure = null
        pendingSend = null
        if (current.pagePrompt == "" && current.draft.isEmpty() && !session.busy) focusRequest++
    }
    LaunchedEffect(focusRequest) {
        if (focusRequest > 0) {
            withFrameNanos { }
            runCatching { focusRequester.requestFocus() }
        }
    }
    var follow by remember(current.id) { mutableStateOf(true) }
    LaunchedEffect(scrollState, current.id) {
        snapshotFlow { scrollState.value to scrollState.maxValue }.collectLatest { (offset, end) ->
            if (scrollState.isScrollInProgress) follow = end - offset <= 24
            if (follow && !scrollState.isScrollInProgress && end in 1 until Int.MAX_VALUE && offset < end) {
                scrollState.scrollTo(end)
            }
        }
    }
    DisposableEffect(current.id) { onDispose { session.queueFlush(current) } }
    LaunchedEffect(current.id, current.field, current.replyTo, current.connections, current.pendingPages, current.pendingOpenPage, current.includePage) {
        if (current.field.composition == null) {
            delay(250L)
            session.queueFlush(current)
        }
    }
    LaunchedEffect(current.editMode) {
        if (current.editMode != AssistantEditMode.SAVE_TEXT) onceMode = false
    }
    LaunchedEffect(current.draft) {
        if (current.draft.isEmpty()) replaceNext = false
    }
    val calendarGeneration = workspace.calendar.generation
    val controls = current.controlState()
    LaunchedEffect(current.includeCalendar, current.searchWorkspace) {
        if (!current.includeCalendar || !current.searchWorkspace) calendar.clear()
    }
    LaunchedEffect(current.includeCalendar, current.searchWorkspace, panel, calendar.loading, calendarGeneration) {
        if (panel == AssistPanel.Chat && current.searchWorkspace && current.includeCalendar &&
            !calendar.loading && calendar.problem == null &&
            (!calendar.loaded || calendar.sourceGeneration != calendarGeneration)
        ) {
            calendar.load()
        }
    }
    LaunchedEffect(pendingSend) {
        val sent = pendingSend ?: return@LaunchedEffect
        hasSavedKey = try {
            session.settings.hasSavedKey(sent.config.baseUrl)
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (_: Throwable) {
            null
        }
    }
    LaunchedEffect(pendingSend, workspace.generation, calendarGeneration, current.id, session.provider, controls) {
        val sent = pendingSend ?: return@LaunchedEffect
        if (current.id != sent.conversationId || session.provider != sent.config ||
            workspace.generation != sent.generation || controls != sent.controls ||
            (sent.calendarGeneration != null && calendarGeneration != sent.calendarGeneration)
        ) {
            pendingSend = null
            session.failure = AssistantFailure(AssistantFailureKind.STALE_CONFIG)
        }
    }

    fun startPreview(replaceLast: Boolean) {
        if (busy || saving || foreign || provider == null) return
        if (current.field.composition != null || (!replaceLast && current.draft.trim().isEmpty())) return
        val validation = session.validationFailure()
        if (validation != null) {
            session.failure = validation
            return
        }
        val calendarOn = current.searchWorkspace && current.includeCalendar
        val askAgain = replaceLast && current.draft.isBlank()
        val calendarIncluded = calendarOn && !askAgain
        if (calendarIncluded) {
            if (calendar.loading) return
            if (calendar.problem != null) return
            if (!calendar.fresh) {
                scope.launch { calendar.load() }
                return
            }
        }
        val events = if (calendarOn) calendar.events else emptyList()
        val once = onceMode
        val hadCalendar = calendarIncluded
        val generationSent = if (calendarIncluded) workspace.calendar.generation else null
        scope.launch {
            try {
                val sent = session.preview(events, replaceLast, generationSent)
                pendingOnce = once && sent.editMode == AssistantEditMode.SAVE_TEXT
                pendingCalendar = hadCalendar || sent.events.isNotEmpty()
                pendingSend = sent
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (error: AssistantInputException) {
                session.failure = error.failure
            } catch (error: Throwable) {
                session.failure = AssistantFailure(AssistantFailureKind.GENERIC, workspace.message(error))
            }
        }
    }

    fun confirmPendingSend() {
        val sent = pendingSend ?: return
        pendingSend = null
        focusManager.clearFocus()
        follow = true
        session.send(sent)
        insertFailure = null
    }

    fun insertAnswer(exchange: AssistantExchange) {
        val editorPage = workspace.editorPageId ?: return
        if (workspace.readOnly) return
        scope.launch {
            try {
                val inserted = workspace.insertMarkdown(editorPage, exchange.answer)
                if (inserted) {
                    insertFailure = null
                    view.feedback(Feedback.Success)
                } else {
                    insertFailure = context.getString(R.string.assist_insert_failed)
                }
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (error: Throwable) {
                insertFailure = context.getString(R.string.assist_insert_failed) + "\n" + workspace.message(error)
            }
        }
    }

    HoldArrival(navigator, dirty = current.draft.isNotEmpty() || busy || saving)

    BackHandler(enabled = true) {
        when (val open = panel) {
            AssistPanel.Chat -> navigator.dismiss()
            is AssistPanel.Edit -> if (!editBusy) panel = AssistPanel.Changes
            AssistPanel.Settings -> if (!busy && !saving) panel = AssistPanel.Chat
            else -> panel = AssistPanel.Chat
        }
    }

    when (val shown = panel) {
        AssistPanel.Settings -> AssistantSettings(workspace, onBack = { panel = AssistPanel.Chat })
        else -> {
            Surface(Modifier.fillMaxSize(), color = colors.canvas) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .windowInsetsPadding(WindowInsets.safeDrawing),
                ) {
                    if (shown == AssistPanel.Chat) {
                        val optionsLabel = stringResource(R.string.assist_options)
                        AssistantTopBar(
                            title = stringResource(R.string.assist_title),
                            subtitle = provider?.model,
                            onBack = { navigator.dismiss() },
                            backLabel = stringResource(R.string.assist_close),
                        ) {
                            Box {
                                IconButton(
                                    onClick = { menuOpen = true },
                                    enabled = !busy && !saving && !loading,
                                    modifier = Modifier.size(48.dp).semantics {
                                        contentDescription = optionsLabel
                                    },
                                ) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                                        contentDescription = null,
                                    )
                                }
                                DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                                if (workspace.readOnly) {
                                    DropdownMenuItem(
                                        text = {
                                            Text(
                                                text = stringResource(R.string.assist_mode_read_only_device),
                                                style = MaterialTheme.typography.bodySmall,
                                            )
                                        },
                                        enabled = false,
                                        onClick = {},
                                    )
                                }
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.assist_new_conversation)) },
                                    enabled = current.worthKeeping || current.pageOrigin,
                                    onClick = {
                                        menuOpen = false
                                        confirmNew = true
                                    },
                                )
                                if (session.earlier.isNotEmpty()) {
                                    DropdownMenuItem(
                                        text = { Text(stringResource(R.string.assist_previous_conversation)) },
                                        onClick = {
                                            menuOpen = false
                                            panel = AssistPanel.Past
                                        },
                                    )
                                }
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.assist_save_conversation)) },
                                    enabled = current.unsaved && !foreign && !workspace.readOnly,
                                    onClick = {
                                        menuOpen = false
                                        saveTarget = SaveTarget.Current
                                    },
                                )
                                if (session.earlier.any { it.unsaved }) {
                                    DropdownMenuItem(
                                        text = { Text(stringResource(R.string.assist_save_all)) },
                                        enabled = true,
                                        onClick = {
                                            menuOpen = false
                                            saveTarget = SaveTarget.All
                                        },
                                    )
                                }
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.assist_file_into_topics)) },
                                    enabled = current.exchanges.isNotEmpty() && current.draft.isEmpty() && !foreign,
                                    onClick = {
                                        menuOpen = false
                                        session.setEditMode(AssistantEditMode.REVIEW)
                                        current.draft = context.getString(R.string.assist_file_request)
                                        current.filing = true
                                        replaceNext = false
                                        focusRequest++
                                    },
                                )
                                HorizontalDivider()
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.assist_changes)) },
                                    onClick = {
                                        menuOpen = false
                                        panel = AssistPanel.Changes
                                    },
                                )
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.assist_upkeep)) },
                                    onClick = {
                                        menuOpen = false
                                        panel = AssistPanel.Upkeep
                                    },
                                )
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.assist_settings)) },
                                    onClick = {
                                        menuOpen = false
                                        panel = AssistPanel.Settings
                                    },
                                )
                                }
                            }
                        }
                        if (loading) {
                            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                DelayedActivityMark(ActivityKind.Waiting, label = stringResource(R.string.assist_loading))
                            }
                        } else if (provider != null) {
                            Column(Modifier.fillMaxSize()) {
                                Column(
                                    modifier = Modifier
                                        .weight(1f)
                                        .fillMaxWidth()
                                        .verticalScroll(scrollState)
                                        .padding(horizontal = 20.dp, vertical = 12.dp),
                                    verticalArrangement = Arrangement.spacedBy(16.dp),
                                ) {
                                    val pending = session.review.items.count { it.needsReview() }
                                    if (pending > 0) {
                                        Row(
                                            modifier = Modifier
                                                .fillMaxWidth()
                                                .surfaceCard(14.dp)
                                                .clickable(enabled = !busy && !saving, role = Role.Button) {
                                                    panel = AssistPanel.Changes
                                                }
                                                .padding(horizontal = 14.dp, vertical = 12.dp),
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            Icon(
                                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_doc),
                                                contentDescription = null,
                                                tint = colors.secondary,
                                                modifier = Modifier.size(20.dp),
                                            )
                                            Spacer(Modifier.width(10.dp))
                                            Text(
                                                text = stringResource(R.string.assist_needs_review),
                                                style = MaterialTheme.typography.bodyLarge,
                                                color = colors.ink,
                                                modifier = Modifier.weight(1f),
                                            )
                                            Text(
                                                text = pending.toString(),
                                                style = MaterialTheme.typography.bodyMedium,
                                                color = colors.secondary,
                                            )
                                        }
                                    }
                                    if (current.exchanges.isEmpty() && !busy) {
                                        if (foreign) {
                                            ForeignNotice(current, onNew = { confirmNew = true })
                                        } else {
                                            Introduction(
                                                pageOrigin = current.pageOrigin,
                                                editMode = current.editMode,
                                                searchWorkspace = current.searchWorkspace,
                                                page = workspace.page(current.pageId),
                                                includePage = current.includePage,
                                                draftEmpty = current.draft.isEmpty(),
                                                enabled = !busy && !saving,
                                                onSuggestion = { text ->
                                                    current.draft = text
                                                    current.filing = false
                                                    replaceNext = false
                                                    view.feedback(Feedback.Selection)
                                                    focusRequest++
                                                },
                                            )
                                        }
                                    }
                                    val lastExchange = current.exchanges.lastOrNull()
                                    val canInsert = !workspace.readOnly && !busy && !saving && !foreign &&
                                        workspace.editorPageId?.let { editorId ->
                                            workspace.page(editorId) != null &&
                                                (current.pageId == null || current.pageId == editorId)
                                        } == true
                                    val canReplace = !busy && !saving && !foreign && provider != null &&
                                        session.canReplace() && current.draft.isBlank()
                                    for (exchange in current.exchanges) {
                                        val isLast = exchange.id == lastExchange?.id
                                        ExchangeBlock(
                                            workspace = workspace,
                                            session = session,
                                            exchange = exchange,
                                            reviewItems = session.review.items,
                                            isLast = isLast,
                                            canAskAgain = isLast && canReplace,
                                            canEditQuestion = isLast && canReplace,
                                            canInsert = isLast && canInsert && exchange.answer.isNotBlank(),
                                            onOpenEdit = { edit -> panel = AssistPanel.Edit(edit) },
                                            onOpenPage = { id ->
                                                navigator.dismiss()
                                                navigator.open(id)
                                            },
                                            onScope = { contextOpen = true },
                                            onAskAgain = { startPreview(replaceLast = true) },
                                            onEditQuestion = {
                                                if (session.editLastQuestion()) {
                                                    replaceNext = true
                                                    focusRequest++
                                                }
                                            },
                                            onInsert = { confirmInsert = exchange },
                                        )
                                    }
                                    session.submitted?.takeIf { it.conversationId == current.id }?.let { sent ->
                                        QuestionBubble(sent.prompt)
                                        if (!session.stopping && session.provisional.isNotEmpty()) {
                                            // The provisional string is never parsed as markup or linked.
                                            Text(session.provisional, style = MaterialTheme.typography.bodyLarge, color = colors.ink)
                                        }
                                        ActivityFold(session.liveSteps, emptyList())
                                    }
                                    if (foreign && current.draft.isNotEmpty()) {
                                        DisclosureHeading(stringResource(R.string.assist_draft_label))
                                        SelectionContainer { DisclosureText(current.draft) }
                                    }
                                    current.savedPageId?.let { savedId ->
                                        if (workspace.page(savedId) != null) {
                                            Row(
                                                modifier = Modifier
                                                    .fillMaxWidth()
                                                    .surfaceCard(14.dp)
                                                    .clickable(role = Role.Button) {
                                                        navigator.dismiss()
                                                        navigator.open(savedId)
                                                    }
                                                    .padding(horizontal = 14.dp, vertical = 12.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                Icon(
                                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_doc),
                                                    contentDescription = null,
                                                    tint = colors.secondary,
                                                    modifier = Modifier.size(20.dp),
                                                )
                                                Spacer(Modifier.width(10.dp))
                                                Text(
                                                    text = stringResource(R.string.assist_open_saved),
                                                    style = MaterialTheme.typography.bodyLarge,
                                                    color = colors.ink,
                                                )
                                            }
                                        }
                                    }
                                    val selection = current.selection
                                    if (!selection.isNullOrEmpty() && current.includePage) {
                                        AttachedSelection(
                                            selection = selection,
                                            pageOrigin = current.pageOrigin,
                                            includeSelection = current.includeSelection,
                                            enabled = !busy && !saving,
                                            onIncludeChange = { current.includeSelection = it },
                                        )
                                    }
                                    session.historyFailure?.let { historyFailure ->
                                        assistantFailureMessage(context, historyFailure)?.let { message ->
                                            Text(message, color = colors.warning, style = MaterialTheme.typography.bodyMedium)
                                        }
                                    }
                                    session.review.failure?.let { reviewFailure ->
                                        val reviewMessage = assistantFailureMessage(context, reviewFailure)
                                        if (reviewMessage != null) {
                                            Row(
                                                modifier = Modifier.fillMaxWidth(),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                Text(
                                                    text = reviewMessage,
                                                    style = MaterialTheme.typography.bodyMedium,
                                                    color = colors.danger,
                                                    modifier = Modifier.weight(1f),
                                                )
                                                if (!busy && !saving) {
                                                    TextButton(
                                                        onClick = { scope.launch { safeLoadReview() } },
                                                        modifier = Modifier.heightIn(min = 48.dp),
                                                    ) {
                                                        Text(stringResource(R.string.assist_retry))
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    session.failure?.let { failure ->
                                        val message = assistantFailureMessage(context, failure)
                                        if (message != null) {
                                            Row(
                                                modifier = Modifier.fillMaxWidth(),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                Text(
                                                    text = message,
                                                    style = MaterialTheme.typography.bodyMedium,
                                                    color = colors.danger,
                                                    modifier = Modifier.weight(1f),
                                                )
                                                if (!busy && !saving && !foreign && provider != null &&
                                                    (current.draft.isNotBlank() || replaceNext)
                                                ) {
                                                    TextButton(
                                                        onClick = { startPreview(replaceNext) },
                                                        modifier = Modifier.heightIn(min = 48.dp),
                                                    ) {
                                                        Text(stringResource(R.string.assist_retry_send))
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    insertFailure?.let { message ->
                                        Text(
                                            text = message,
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = colors.danger,
                                        )
                                    }
                                    if (saving) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                                        ) {
                                            ActivityMark(ActivityKind.Writing)
                                            Text(
                                                text = stringResource(R.string.assist_saving_conversation),
                                                style = MaterialTheme.typography.bodyMedium,
                                                color = colors.secondary,
                                            )
                                        }
                                    }
                                }
                                if (!follow) {
                                    TextButton(onClick = {
                                        scope.launch {
                                            if (reduceMotion) scrollState.scrollTo(scrollState.maxValue)
                                            else scrollState.animateScrollTo(scrollState.maxValue)
                                            follow = true
                                        }
                                    }) { Text(stringResource(R.string.assist_latest)) }
                                }
                                if (!foreign) {
                                    Composer(
                                        workspace = workspace,
                                        session = session,
                                        current = current,
                                        focusRequester = focusRequester,
                                        busy = busy,
                                        saving = saving,
                                        provider = provider,
                                        calendar = calendar,
                                        replaceNext = replaceNext,
                                        canSend = !busy && !saving && current.field.composition == null && current.draft.trim().isNotEmpty() &&
                                            session.validationFailure() == null && !calendarBlocking(current, calendar),
                                        onDraftChange = { value ->
                                            current.field = value
                                            if (current.filing && value.text != context.getString(R.string.assist_file_request)) {
                                                current.filing = false
                                            }
                                        },
                                        onSend = { startPreview(replaceNext) },
                                        onStop = { session.stop() },
                                        onKeepAsNew = { replaceNext = false },
                                        onOpenContext = { contextOpen = true },
                                    )
                                }
                            }
                        } else {
                            Setup(
                                failure = settingsProblemMessageOrNull(context, session)
                                    ?: assistantFailureMessage(context, session.failure),
                                onChoose = { panel = AssistPanel.Settings },
                            )
                        }
                    } else if (shown == AssistPanel.Changes) {
                        AssistantTopBar(
                            title = stringResource(R.string.assist_edits_title),
                            onBack = { panel = AssistPanel.Chat },
                            backLabel = stringResource(R.string.assist_back),
                        )
                        Box(Modifier.weight(1f)) {
                            AssistantEditListContent(
                                items = session.review.items,
                                loading = session.review.loading,
                                failure = session.review.failure,
                                onReload = { scope.launch { safeLoadReview() } },
                                onOpen = { edit -> panel = AssistPanel.Edit(edit) },
                            )
                        }
                    } else if (shown is AssistPanel.Edit) {
                        val latest = session.review.items.firstOrNull { it.id == shown.edit.id } ?: shown.edit
                        AssistantEditDetailContent(
                            workspace = workspace,
                            review = session.review,
                            current = latest,
                            onBusyChange = { editBusy = it },
                            onBack = { panel = AssistPanel.Changes },
                            onOutcome = { success ->
                                if (success) {
                                    panel = AssistPanel.Changes
                                }
                                scope.launch { safeLoadReview() }
                            },
                        )
                    } else if (shown == AssistPanel.Upkeep) {
                        AssistantTopBar(
                            title = stringResource(R.string.assist_upkeep),
                            onBack = { panel = AssistPanel.Chat },
                            backLabel = stringResource(R.string.assist_back),
                        )
                        Box(Modifier.weight(1f)) {
                            AssistantUpkeep(workspace, current.pageId)
                        }
                    } else if (shown == AssistPanel.Past) {
                        AssistantTopBar(
                            title = stringResource(R.string.assist_past_title),
                            onBack = { panel = AssistPanel.Chat },
                            backLabel = stringResource(R.string.assist_back),
                        )
                        Box(Modifier.weight(1f)) {
                            AssistantPast(session) {
                                panel = AssistPanel.Chat
                                onceMode = false
                                replaceNext = false
                            }
                        }
                    }
                }
            }
        }
    }

    if (contextOpen) {
        AssistantContextDialog(
            session = session,
            workspace = workspace,
            calendar = calendar,
            once = onceMode,
            onOnceChange = { onceMode = it },
            onDismiss = { contextOpen = false },
        )
    }

    if (confirmNew) {
        AssistDialog(
            title = stringResource(R.string.assist_start_new_title),
            confirmLabel = stringResource(R.string.assist_start_new_conversation),
            onConfirm = {
                confirmNew = false
                session.newChat()
                panel = AssistPanel.Chat
                onceMode = false
                replaceNext = false
                insertFailure = null
                pendingSend = null
            },
            onDismiss = { confirmNew = false },
        ) {
            DisclosureText(stringResource(R.string.assist_start_new_body))
        }
    }

    saveTarget?.let { target ->
        var ready by remember(target) { mutableStateOf(false) }
        AssistDialog(
            title = stringResource(R.string.assist_confirm_save_title),
            confirmEnabled = ready,
            confirmLabel = stringResource(R.string.assist_save),
            onConfirm = {
                saveTarget = null
                scope.launch {
                    session.save(all = target == SaveTarget.All)
                    if (session.failure == null) view.feedback(Feedback.Success)
                }
            },
            onDismiss = { saveTarget = null },
        ) {
            FilingDisclosure(session, target == SaveTarget.All) { ready = it }
            DisclosureText(
                stringResource(
                    if (target == SaveTarget.All) R.string.assist_confirm_save_all_body else R.string.assist_confirm_save_body,
                ),
            )
            VaultWriteNotice(workspace)
        }
    }

    confirmInsert?.let { exchange ->
        val editorPage = workspace.editorPageId
        AssistDialog(
            title = stringResource(R.string.assist_insert_title),
            confirmLabel = stringResource(R.string.assist_insert_confirm),
            onConfirm = {
                confirmInsert = null
                insertAnswer(exchange)
            },
            onDismiss = { confirmInsert = null },
        ) {
            if (editorPage != null) {
                DisclosureText(workspace.page(editorPage)?.title ?: editorPage)
            }
            DisclosureText(stringResource(R.string.assist_insert_cursor))
            VaultWriteNotice(workspace)
        }
    }

    pendingSend?.let { sent ->
        AssistantSendConsent(
            workspace = workspace,
            sent = sent,
            once = pendingOnce,
            hadCalendar = pendingCalendar,
            hasSavedKey = hasSavedKey,
            onDismiss = { pendingSend = null },
            onConfirm = ::confirmPendingSend,
        )
    }
}

private fun settingsProblemMessageOrNull(context: android.content.Context, session: AssistantSession): String? {
    val problem = session.settingsProblem ?: return null
    return settingsProblemMessage(context, problem, session.settingsProblemDetail)
}

private fun calendarBlocking(current: AssistantConversation, calendar: AssistantCalendar): Boolean {
    if (!current.searchWorkspace || !current.includeCalendar) return false
    return calendar.loading || calendar.problem != null || !calendar.fresh
}

@Composable
private fun Setup(failure: String?, onChoose: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        AssistantNotebookMascot()
        Text(
            text = stringResource(R.string.assist_connect_model),
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
            color = colors.ink,
        )
        Text(
            text = stringResource(R.string.assist_setup_body),
            style = MaterialTheme.typography.bodyLarge,
            color = colors.secondary,
        )
        if (failure != null) {
            Text(
                text = failure,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.danger,
            )
        }
        Button(
            onClick = onChoose,
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
        ) {
            Text(stringResource(R.string.assist_choose_model))
        }
    }
}

@Composable
private fun ForeignNotice(current: AssistantConversation, onNew: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().surfaceCard(14.dp).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            text = stringResource(R.string.assist_foreign_notice, current.model.ifBlank { stringResource(R.string.assist_past_foreign) }),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.warning,
        )
        TextButton(
            onClick = onNew,
            modifier = Modifier.heightIn(min = 48.dp),
        ) {
            Text(stringResource(R.string.assist_new_conversation))
        }
    }
}

@Composable
private fun Introduction(
    pageOrigin: Boolean,
    editMode: AssistantEditMode,
    searchWorkspace: Boolean,
    page: uniffi.basa_ffi.FfiPageNode?,
    includePage: Boolean,
    draftEmpty: Boolean,
    enabled: Boolean,
    onSuggestion: (String) -> Unit,
) {
    val colors = LocalBasaColors.current
    val pageAttached = page != null && includePage
    val suggestions = if (pageAttached) {
        listOf(
            R.string.assist_summarize_page,
            R.string.assist_open_items_page,
            R.string.assist_correct_page,
        )
    } else {
        listOf(
            R.string.assist_week_question,
            R.string.assist_open_questions,
            R.string.assist_link_ideas,
        )
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        AssistantNotebookMascot()
        Text(
            text = stringResource(
                if (pageOrigin) R.string.assist_review_request else R.string.assist_ask_notes,
            ),
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
            color = colors.ink,
        )
        Text(
            text = stringResource(
                when {
                    pageOrigin -> R.string.assist_intro_page_origin
                    editMode == AssistantEditMode.SAVE_TEXT -> R.string.assist_intro_direct
                    editMode == AssistantEditMode.REVIEW -> R.string.assist_intro_review
                    searchWorkspace -> R.string.assist_intro_workspace
                    else -> R.string.assist_intro_provided
                },
            ),
            style = MaterialTheme.typography.bodyLarge,
            color = colors.secondary,
        )
        if (!pageOrigin && draftEmpty) {
            Column(
                modifier = Modifier.fillMaxWidth().surfaceCard(14.dp),
            ) {
                for (res in suggestions) {
                    val text = stringResource(res)
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 48.dp)
                            .clickable(enabled = enabled, role = Role.Button) { onSuggestion(text) }
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_assistant),
                            contentDescription = null,
                            tint = colors.secondary,
                            modifier = Modifier.size(18.dp),
                        )
                        Spacer(Modifier.width(10.dp))
                        Text(
                            text = text,
                            style = MaterialTheme.typography.bodyLarge,
                            color = if (enabled) colors.ink else colors.muted,
                        )
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ExchangeBlock(
    workspace: Workspace,
    session: AssistantSession,
    exchange: AssistantExchange,
    reviewItems: List<FfiAssistantEdit>,
    isLast: Boolean,
    canAskAgain: Boolean,
    canEditQuestion: Boolean,
    canInsert: Boolean,
    onOpenEdit: (FfiAssistantEdit) -> Unit,
    onOpenPage: (String) -> Unit,
    onScope: () -> Unit,
    onAskAgain: () -> Unit,
    onEditQuestion: () -> Unit,
    onInsert: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val styled = remember(exchange.id, exchange.answer) { assistantText(exchange.answer) }
    var pagesOpen by rememberSaveable(exchange.id) { mutableStateOf(false) }
    var remembering by remember(exchange.id) { mutableStateOf(false) }
    val draftNotices = exchange.drafts.map { event ->
        stringResource(R.string.assist_calendar_draft, event.title, event.start, event.end, event.calendar)
    }
    val allNotices = exchange.notices + draftNotices
    val uncertainText = if (exchange.uncertain) stringResource(R.string.assist_uncertain) else null

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        QuestionBubble(exchange.prompt)
        if (exchange.answer.isNotBlank()) {
            SelectionContainer { Text(styled, style = MaterialTheme.typography.bodyLarge, color = colors.ink) }
        }
        when (exchange.outcome) {
            FfiAssistantOutcome.NEEDS_SCOPE -> if (isLast && !session.current.foreign) {
                TextButton(enabled = !session.busy && !session.saving, onClick = {
                    session.current.replyTo = exchange.id
                    onScope()
                }) { Text(stringResource(R.string.assist_scope_choice)) }
            }
            FfiAssistantOutcome.NO_MATCH -> if (exchange.answer.isBlank()) DisclosureText(stringResource(R.string.assist_no_match))
            FfiAssistantOutcome.NEEDS_CLARIFICATION -> if (exchange.answer.isBlank()) DisclosureText(stringResource(R.string.assist_clarify))
            FfiAssistantOutcome.FAILED -> Text(
                stringResource(if (exchange.interrupted) R.string.assist_interrupted else R.string.assist_failed),
                color = if (exchange.interrupted) colors.warning else colors.danger,
            )
            else -> Unit
        }
        for (source in exchange.citations.distinctBy { it.id }) {
            PageLinkRow(workspace, source, enabled = !session.busy && !session.saving) { onOpenPage(source.id) }
        }
        for (notice in allNotices) {
            if (notice.isNotBlank()) {
                Text(
                    text = notice,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }
        }
        if (uncertainText != null) {
            Text(
                text = uncertainText,
                style = MaterialTheme.typography.bodySmall,
                color = colors.warning,
            )
        }
        val chat = session.current
        val context = exchange.context
        val permitted = !chat.foreign && (context.scope != uniffi.basa_ffi.FfiAssistantScope.WORKSPACE || chat.searchWorkspace) &&
            (context.pageId == null || (context.pageId == chat.pageId && chat.includePage) || context.pageId in chat.connections) &&
            chat.connections.containsAll(context.addedPageIds)
        if (permitted) ActivityFold(exchange.steps, exchange.lookups)
        val changed = exchange.editIds.mapNotNull { id -> reviewItems.firstOrNull { it.id == id } }
        if (exchange.pages.isNotEmpty()) {
            Row(
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
                    .clickable(role = Role.Button) { pagesOpen = !pagesOpen }
                    .padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.assist_pages_read, exchange.pages.size),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = if (pagesOpen) "▾" else "▸",
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }
            if (pagesOpen) {
                for (page in exchange.pages) {
                    PageLinkRow(workspace, page, enabled = !session.busy && !session.saving) { onOpenPage(page.id) }
                }
            }
        }
        if (!session.current.foreign && !exchange.shownOnly && !session.busy && !session.saving) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                TextButton(onClick = { session.current.replyTo = exchange.id }) {
                    Text(stringResource(R.string.assist_reply))
                }
                if (exchange.answer.isNotBlank()) {
                    TextButton(onClick = { remembering = true }) { Text(stringResource(R.string.assist_remember)) }
                }
            }
            if (exchange.answer.isNotBlank()) {
                if (remembering) {
                    AssistDialog(title = stringResource(R.string.assist_remember),
                        confirmLabel = stringResource(R.string.assist_close),
                        onConfirm = { remembering = false }, onDismiss = { remembering = false }) {
                        MemoryControls(session, exchange) { remembering = false }
                    }
                }
            }
        }
        if (isLast && (canAskAgain || canEditQuestion || canInsert)) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                if (canAskAgain || canEditQuestion) {
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        if (canAskAgain) {
                            TextButton(
                                onClick = onAskAgain,
                                modifier = Modifier.heightIn(min = 48.dp),
                            ) {
                                Text(stringResource(R.string.assist_ask_again))
                            }
                        }
                        if (canEditQuestion) {
                            TextButton(
                                onClick = onEditQuestion,
                                modifier = Modifier.heightIn(min = 48.dp),
                            ) {
                                Text(stringResource(R.string.assist_edit_question))
                            }
                        }
                    }
                }
                if (canInsert) {
                    TextButton(
                        onClick = onInsert,
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.assist_insert_cursor))
                    }
                }
            }
        }
        // Keep the decision at the reading edge, above the pinned composer.
        if (changed.isNotEmpty()) {
            Column(
                modifier = Modifier.fillMaxWidth().surfaceCard(14.dp).padding(horizontal = 12.dp, vertical = 4.dp),
            ) {
                for ((index, edit) in changed.withIndex()) {
                    if (index > 0) HorizontalDivider(color = colors.line)
                    AssistantEditRow(edit, enabled = !session.busy && !session.saving, onOpen = onOpenEdit)
                }
                if (changed.any { it.state == uniffi.basa_ffi.FfiAssistantEditState.APPLIED }) {
                    TextButton(onClick = { workspace.navigator.dismiss(); workspace.navigator.go(Route.Inbox) }) {
                        Text(stringResource(R.string.assist_view_inbox))
                    }
                }
            }
        }
    }
}

@Composable
private fun PageLinkRow(
    workspace: Workspace,
    page: FfiPageRef,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val node = workspace.page(page.id)
    val current = workspace.assistant.current
    val allowed = !current.foreign && (current.searchWorkspace ||
        (current.includePage && current.pageId == page.id) || page.id in current.connections ||
        workspace.ancestors(page.id).any { it.id in current.connections })
    var live by remember(page.id, allowed, workspace.generation) { mutableStateOf<FfiPageRef?>(null) }
    LaunchedEffect(page.id, allowed, workspace.generation) {
        if (!allowed) return@LaunchedEffect
        try {
            live = workspace.perform { it.assistantPageRef(page.id) }
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (error: Throwable) {
            workspace.report(error)
        }
    }
    val clickable = enabled && live != null
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clickable(enabled = clickable, role = Role.Button, onClick = onClick)
            .padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (live != null && node != null) {
            PageMark(icon = node.icon, kind = node.kind, isFolder = node.isFolder)
        } else {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_doc),
                contentDescription = null,
                tint = colors.muted,
                modifier = Modifier.size(20.dp),
            )
        }
        Spacer(Modifier.width(8.dp))
        Text(
            text = when {
                live == null -> stringResource(R.string.assist_unavailable_source)
                live?.updatedAt != page.updatedAt -> stringResource(R.string.assist_changed_source, page.title)
                else -> page.title.ifBlank { live?.title.orEmpty() }
            },
            style = MaterialTheme.typography.bodyLarge,
            color = if (clickable) colors.ink else colors.muted,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun AttachedSelection(
    selection: String,
    pageOrigin: Boolean,
    includeSelection: Boolean,
    enabled: Boolean,
    onIncludeChange: (Boolean) -> Unit,
) {
    val colors = LocalBasaColors.current
    var expanded by rememberSaveable { mutableStateOf(false) }
    Column(
        modifier = Modifier.fillMaxWidth().surfaceCard(14.dp).padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .toggleable(
                    value = includeSelection,
                    enabled = enabled,
                    role = Role.Checkbox,
                    onValueChange = onIncludeChange,
                ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Checkbox(
                checked = includeSelection,
                onCheckedChange = null,
                enabled = enabled,
            )
            Spacer(Modifier.width(4.dp))
            Text(
                text = stringResource(
                    if (pageOrigin) R.string.assist_include_attached else R.string.assist_include_selected,
                ),
                style = MaterialTheme.typography.bodyLarge,
                color = if (enabled) colors.ink else colors.muted,
            )
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 44.dp)
                .clickable(role = Role.Button) { expanded = !expanded }
                .padding(vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = selection,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
                maxLines = if (expanded) Int.MAX_VALUE else 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = if (expanded) "▾" else "▸",
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }
        if (expanded) {
            SelectionContainer {
                Text(
                    text = selection,
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.ink,
                )
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Composer(
    workspace: Workspace,
    session: AssistantSession,
    current: AssistantConversation,
    focusRequester: FocusRequester,
    busy: Boolean,
    saving: Boolean,
    provider: FfiAssistantConfig,
    calendar: AssistantCalendar,
    replaceNext: Boolean,
    canSend: Boolean,
    onDraftChange: (TextFieldValue) -> Unit,
    onSend: () -> Unit,
    onStop: () -> Unit,
    onKeepAsNew: () -> Unit,
    onOpenContext: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val page = workspace.page(current.pageId)
    val accessName = stringResource(R.string.assist_access)
    val accessValue = stringResource(accessLabel(current))
    val validation = if (!busy && !saving) session.validationFailure() else null
    val validationMessage = assistantFailureMessage(context, validation)
    val calendarMessage = when {
        !current.searchWorkspace || !current.includeCalendar -> null
        calendar.loading -> stringResource(R.string.assist_calendar_loading)
        calendar.problem == CalendarProblem.Denied -> stringResource(R.string.assist_calendar_denied)
        calendar.problem == CalendarProblem.Unavailable -> stringResource(R.string.assist_calendar_unavailable)
        !calendar.fresh -> stringResource(R.string.assist_calendar_loading)
        else -> null
    }
    val compact = LocalConfiguration.current.screenHeightDp < 600 || LocalDensity.current.fontScale > 1.3f
    val scope = when {
        current.searchWorkspace -> stringResource(R.string.assist_workspace_search)
        current.includePage && page != null -> page.title
        else -> stringResource(R.string.assist_scope_none)
    }
    val summary = listOfNotNull(
        stringResource(R.string.assist_scope_summary, scope, current.connections.size),
        stringResource(R.string.assist_include_selected).takeIf { current.includeSelection && current.selection != null },
        stringResource(R.string.assist_earlier).takeIf { current.useEarlier },
        stringResource(R.string.assist_draft_label).takeIf { current.pendingOpenPage != null || current.pendingPages.isNotEmpty() },
    ).joinToString(" · ")
    val reply = current.exchanges.firstOrNull { it.id == current.replyTo }
    val phase = if (session.stopping) stringResource(R.string.assist_stopping)
        else assistantProgressText(context, session.progress, R.string.assist_connecting)
    Surface(modifier = Modifier.fillMaxWidth(), color = colors.canvas) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            if (!busy) {
                val note = validationMessage ?: calendarMessage
                if (note != null) Text(note, color = colors.warning, style = MaterialTheme.typography.bodySmall)
                if (page == null && current.pageId != null && current.includePage) {
                    TextButton(onClick = { current.includePage = false }) { Text(stringResource(R.string.assist_remove_page)) }
                }
                if (reply != null || replaceNext) {
                    TextButton(onClick = { current.replyTo = null; onKeepAsNew() }) {
                        Text(if (reply != null) stringResource(R.string.assist_reply_chip, reply.prompt) +
                            " · " + stringResource(R.string.assist_reference_remove)
                        else stringResource(R.string.assist_replace_pending) + " · " + stringResource(R.string.assist_keep_new_message),
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = current.field,
                    onValueChange = onDraftChange,
                    modifier = Modifier.weight(1f).focusRequester(focusRequester)
                        .onFocusChanged { if (!it.isFocused) session.queueFlush(current) }
                        .onPreviewKeyEvent { event ->
                            if (event.key != Key.Enter || event.isShiftPressed || current.field.composition != null) false
                            else {
                                if (event.type == KeyEventType.KeyDown && canSend) onSend()
                                true
                            }
                        },
                    enabled = !saving,
                    placeholder = { Text(stringResource(R.string.assist_message_hint), maxLines = 1) },
                    maxLines = if (compact || busy) 2 else 5,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Default),
                    textStyle = MaterialTheme.typography.bodyLarge,
                )
                if (busy) {
                    TextButton(onClick = onStop, enabled = !session.stopping, modifier = Modifier.heightIn(min = 48.dp)) {
                        Text(stringResource(R.string.assist_stop))
                    }
                } else {
                    Button(onClick = onSend, enabled = canSend, modifier = Modifier.heightIn(min = 48.dp)) {
                        Text(stringResource(R.string.assist_send))
                    }
                }
            }
            Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (busy) {
                    if (!LocalReduceMotion.current) ActivityMark(if (session.stopping) ActivityKind.Waiting else ActivityKind.Thinking)
                    Text(phase, color = colors.secondary, style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                } else {
                    Column(Modifier.weight(1f)) {
                        Text(provider.model, color = colors.secondary, style = MaterialTheme.typography.bodySmall,
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(summary, color = colors.ink, style = MaterialTheme.typography.bodySmall,
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    OutlinedButton(onClick = onOpenContext, enabled = !saving,
                        modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = "$accessName, $accessValue, $summary" }) {
                        Text(accessValue, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

@Composable
private fun QuestionBubble(prompt: String) {
    val colors = LocalBasaColors.current
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        Box(Modifier.fillMaxWidth(0.85f), contentAlignment = Alignment.CenterEnd) {
            SelectionContainer {
                Text(prompt, style = MaterialTheme.typography.bodyLarge, color = colors.ink,
                    modifier = Modifier.background(colors.card, RoundedCornerShape(18.dp))
                        .padding(horizontal = 16.dp, vertical = 12.dp))
            }
        }
    }
}

@Composable
private fun ActivityFold(steps: List<uniffi.basa_ffi.AssistantTurnEvent>, lookups: List<String>) {
    val colors = LocalBasaColors.current
    val events = remember(steps) { steps.filter { it.kind == AssistantTurnEventKind.TOOL_STARTED ||
        it.kind == AssistantTurnEventKind.TOOL_FINISHED || it.kind == AssistantTurnEventKind.TOOL_ERROR } }
    if (events.isEmpty() && lookups.isEmpty()) return
    val counts = remember(events) { activityCounts(events) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    val hint = stringResource(if (expanded) R.string.assist_activity_less else R.string.assist_activity_more)
    val summary = if (events.isEmpty()) stringResource(R.string.assist_lookups, lookups.size)
    else listOfNotNull(
        if (counts.searches > 0) stringResource(R.string.assist_search_count, counts.searches) else null,
        if (counts.reads > 0) stringResource(R.string.assist_read_count, counts.reads) else null,
        if (counts.other > 0) stringResource(R.string.assist_activity, counts.other) else null,
        if (counts.errors > 0) stringResource(R.string.assist_error_count, counts.errors) else null,
    ).joinToString(" · ").ifEmpty { hint }
    TextButton(onClick = { expanded = !expanded }, modifier = Modifier.heightIn(min = 48.dp)) {
        Text(summary, color = if (counts.errors == 0) colors.secondary else colors.warning)
        Text(if (expanded) " ▾" else " ▸", modifier = Modifier.semantics { contentDescription = hint })
    }
    if (expanded) {
        for (event in events) Text(event.text, style = MaterialTheme.typography.bodySmall,
            color = if (event.kind == AssistantTurnEventKind.TOOL_ERROR) colors.warning else colors.secondary)
        if (events.isEmpty()) for (lookup in lookups) Text(lookup, style = MaterialTheme.typography.bodySmall)
    }
}
