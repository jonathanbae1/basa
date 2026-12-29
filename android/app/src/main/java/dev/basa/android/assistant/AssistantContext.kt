package dev.basa.android.assistant

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.capture.PagePicker
import dev.basa.android.capture.PageStock
import dev.basa.android.settings.SettingsGroup
import dev.basa.android.settings.SettingsSelectableRow
import dev.basa.android.settings.SettingsToggleRow
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.FfiAssistantEvent

internal enum class CalendarProblem { Denied, Unavailable }

/** The seven-day calendar window loaded only after an explicit opt-in. */
internal class AssistantCalendar(private val workspace: Workspace) {
    var loading by mutableStateOf(false)
        private set
    var events by mutableStateOf<List<FfiAssistantEvent>>(emptyList())
        private set
    var problem by mutableStateOf<CalendarProblem?>(null)
        private set
    var truncated by mutableStateOf(false)
        private set
    var loaded by mutableStateOf(false)
        private set
    var sourceGeneration: Long? by mutableStateOf(null)
        private set
    private var generation = 0

    val fresh: Boolean get() = loaded && sourceGeneration == workspace.calendar.generation

    suspend fun load() {
        if (loading) return
        val mine = ++generation
        val startedAt = workspace.calendar.generation
        loading = true
        problem = null
        try {
            val all = withContext(Dispatchers.IO) { workspace.calendar.assistantEvents() }
            if (mine != generation) return
            val ordered = all.sortedWith(compareBy({ it.start }, { it.end }, { it.title }))
            truncated = ordered.size > 100
            events = ordered.take(100)
            sourceGeneration = startedAt
            loaded = true
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (error: Throwable) {
            if (mine != generation) return
            events = emptyList()
            sourceGeneration = null
            loaded = false
            problem = if (error is SecurityException) CalendarProblem.Denied else CalendarProblem.Unavailable
        } finally {
            if (mine == generation) loading = false
        }
    }

    fun clear() {
        generation++
        loading = false
        events = emptyList()
        problem = null
        truncated = false
        sourceGeneration = null
        loaded = false
    }
}

/** The composer's access label for the effective mode. */
internal fun accessLabel(current: AssistantConversation): Int = when (current.editMode) {
    AssistantEditMode.ANSWERS -> R.string.assist_read_only
    AssistantEditMode.REVIEW -> R.string.assist_suggests
    AssistantEditMode.SAVE_TEXT -> R.string.assist_access_direct
}

/**
 * Page access, workspace search, connected pages and the one-send calendar opt-in, all in one
 * place before a request is confirmed.
 */
@Composable
internal fun AssistantContextDialog(
    session: AssistantSession,
    workspace: Workspace,
    calendar: AssistantCalendar,
    once: Boolean,
    onOnceChange: (Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val current = session.current
    val scope = rememberCoroutineScope()
    var picking by remember { mutableStateOf(false) }
    var limitReached by remember { mutableStateOf(false) }
    val busy = session.busy || session.saving
    val directAllowed = !current.pageOrigin && !workspace.readOnly && !current.foreign
    val calendarGeneration = workspace.calendar.generation

    LaunchedEffect(current.includeCalendar, current.searchWorkspace, calendarGeneration, calendar.loading) {
        if (!current.includeCalendar || !current.searchWorkspace) {
            calendar.clear()
        } else if (!calendar.loading && calendar.problem == null &&
            (!calendar.loaded || calendar.sourceGeneration != calendarGeneration)
        ) {
            calendar.load()
        }
    }

    Dialog(
        onDismissRequest = { if (picking) picking = false else onDismiss() },
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(Modifier.fillMaxSize(), color = colors.canvas) {
            // A dialog is its own window: the screen's glass backdrop is not behind it.
            CompositionLocalProvider(LocalGlassBackdrop provides null) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .windowInsetsPadding(WindowInsets.safeDrawing)
                        .padding(top = Space.group),
                ) {
                    if (picking) {
                        AssistantTopBar(
                            title = stringResource(R.string.assist_connection_picker_title),
                            onBack = { picking = false },
                            backLabel = stringResource(R.string.assist_back),
                        )
                        if (limitReached || current.connections.size >= 6) {
                            Text(
                                text = stringResource(R.string.assist_connection_limit),
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.warning,
                                modifier = Modifier.padding(start = Space.screen, end = Space.screen, bottom = Space.group),
                            )
                        }
                        PagePicker(
                            w = workspace,
                            selected = current.connections.toSet(),
                            allowRoot = false,
                            onPick = { id ->
                                if (id != null && id !in current.connections) {
                                    if (session.addConnection(id)) {
                                        limitReached = false
                                    } else {
                                        limitReached = true
                                    }
                                }
                            },
                        )
                    } else {
                        SheetHeader(
                            title = stringResource(R.string.assist_mode_title),
                            closeLabel = stringResource(R.string.assist_close),
                            onClose = onDismiss,
                        )
                        Column(
                            modifier = Modifier
                                .weight(1f)
                                .fillMaxWidth()
                                .verticalScroll(rememberScrollState())
                                .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
                            verticalArrangement = Arrangement.spacedBy(Space.section),
                        ) {
                            Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                                SettingsGroup {
                                    SettingsSelectableRow(
                                        title = stringResource(R.string.assist_mode_answers),
                                        summary = stringResource(R.string.assist_mode_answers_detail),
                                        selected = current.editMode == AssistantEditMode.ANSWERS,
                                        enabled = !busy && !current.foreign,
                                        onClick = {
                                            session.setEditMode(AssistantEditMode.ANSWERS)
                                            onOnceChange(false)
                                        },
                                    )
                                    SettingsSelectableRow(
                                        title = stringResource(R.string.assist_mode_review),
                                        summary = stringResource(R.string.assist_mode_review_detail),
                                        selected = current.editMode == AssistantEditMode.REVIEW,
                                        enabled = !busy && !current.foreign,
                                        onClick = {
                                            session.setEditMode(AssistantEditMode.REVIEW)
                                            onOnceChange(false)
                                        },
                                    )
                                    SettingsSelectableRow(
                                        title = stringResource(R.string.assist_mode_save_once),
                                        summary = stringResource(R.string.assist_mode_save_once_detail),
                                        selected = current.editMode == AssistantEditMode.SAVE_TEXT && once,
                                        enabled = !busy && !current.foreign && directAllowed,
                                        onClick = {
                                            session.setEditMode(AssistantEditMode.SAVE_TEXT, once = true)
                                            onOnceChange(true)
                                        },
                                    )
                                    SettingsSelectableRow(
                                        title = stringResource(R.string.assist_mode_save_chat),
                                        summary = stringResource(R.string.assist_mode_save_chat_detail),
                                        selected = current.editMode == AssistantEditMode.SAVE_TEXT && !once,
                                        enabled = !busy && !current.foreign && directAllowed,
                                        onClick = {
                                            session.setEditMode(AssistantEditMode.SAVE_TEXT, once = false)
                                            onOnceChange(false)
                                        },
                                    )
                                }
                                if (current.pageOrigin) {
                                    Text(
                                        text = stringResource(R.string.assist_mode_page_origin),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = colors.secondary,
                                    )
                                }
                                if (workspace.readOnly) {
                                    Text(
                                        text = stringResource(R.string.assist_mode_read_only_device),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = colors.secondary,
                                    )
                                }
                                if (current.foreign) {
                                    Text(
                                        text = stringResource(R.string.assist_foreign_notice, current.model)
                                            .let { if (current.model.isBlank()) stringResource(R.string.assist_past_foreign) else it },
                                        style = MaterialTheme.typography.bodySmall,
                                        color = colors.warning,
                                    )
                                }
                            }
                            SettingsGroup {
                                SettingsToggleRow(
                                    title = stringResource(R.string.assist_workspace_search),
                                    checked = current.searchWorkspace,
                                    enabled = !busy && !current.foreign,
                                    onChange = { checked ->
                                        current.searchWorkspace = checked
                                        if (!checked) calendar.clear()
                                    },
                                )
                                current.pageId?.let { pageId ->
                                    val node = workspace.page(pageId)
                                    SettingsToggleRow(
                                        title = stringResource(
                                            R.string.assist_include_page,
                                            node?.title ?: stringResource(R.string.assist_unavailable_source),
                                        ),
                                        checked = current.includePage,
                                        enabled = !busy && !current.foreign && node != null,
                                        onChange = { checked ->
                                            current.includePage = checked
                                            if (checked) current.pendingOpenPage = null
                                        },
                                    )
                                }
                            }
                            Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(
                                        text = stringResource(R.string.assist_connected_pages),
                                        style = MaterialTheme.typography.titleMedium,
                                        fontWeight = FontWeight.SemiBold,
                                        color = colors.ink,
                                        modifier = Modifier.weight(1f).semantics { heading() },
                                    )
                                    TextButton(
                                        onClick = { picking = true },
                                        enabled = !busy && !current.foreign,
                                        contentPadding = PaddingValues(start = Space.inline),
                                    ) {
                                        Text(stringResource(R.string.assist_connect_pages))
                                    }
                                }
                                if (limitReached && current.connections.size >= 6) {
                                    Text(
                                        text = stringResource(R.string.assist_connection_limit),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = colors.warning,
                                    )
                                }
                                val openDraft = current.pendingOpenPage?.takeIf { it != current.pageId }
                                if (openDraft != null || current.pendingPages.isNotEmpty() || current.connections.isNotEmpty()) {
                                    SettingsGroup {
                                        if (openDraft != null) {
                                            DraftReference(
                                                title = workspace.page(openDraft)?.title,
                                                enabled = !busy,
                                                onRemove = { current.pendingOpenPage = null },
                                            )
                                        }
                                        for (id in current.pendingPages) {
                                            val node = workspace.page(id)
                                            DraftReference(
                                                title = node?.title,
                                                enabled = !busy,
                                                onRemove = { current.pendingPages = current.pendingPages - id },
                                                onAdd = {
                                                    if (session.addConnection(id)) {
                                                        current.pendingPages = current.pendingPages - id
                                                    } else {
                                                        limitReached = true
                                                    }
                                                }.takeIf { node != null && !current.foreign },
                                            )
                                        }
                                        val missing = current.connections.filter { workspace.page(it) == null }
                                        for (id in missing) {
                                            Row(
                                                modifier = Modifier.fillMaxWidth()
                                                    .padding(horizontal = Space.card, vertical = Space.row),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                // The mark and gap of the page rows below, so that the text lines up.
                                                Icon(
                                                    imageVector = ImageVector.vectorResource(R.drawable.settings_ic_warning),
                                                    contentDescription = null,
                                                    tint = colors.danger,
                                                    modifier = Modifier.padding(end = Space.heading).size(24.dp),
                                                )
                                                Text(
                                                    text = stringResource(R.string.assist_connection_missing, id),
                                                    style = MaterialTheme.typography.bodyMedium,
                                                    color = colors.danger,
                                                    modifier = Modifier.weight(1f),
                                                )
                                                TextButton(
                                                    onClick = { session.removeConnection(id) },
                                                    enabled = !busy,
                                                    contentPadding = PaddingValues(start = Space.inline),
                                                ) {
                                                    Text(stringResource(R.string.assist_remove))
                                                }
                                            }
                                        }
                                        for (id in current.connections) {
                                            val node = workspace.page(id) ?: continue
                                            Row(
                                                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
                                                    .padding(start = Space.card, end = Space.line),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                PageStock(
                                                    node,
                                                    showPath = true,
                                                    modifier = Modifier.weight(1f).padding(vertical = Space.row),
                                                )
                                                val removeLabel = stringResource(R.string.assist_remove_connection, node.title)
                                                IconButton(
                                                    onClick = { session.removeConnection(id) },
                                                    enabled = !busy,
                                                    modifier = Modifier.size(48.dp).semantics { contentDescription = removeLabel },
                                                ) {
                                                    Icon(
                                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                                                        contentDescription = null,
                                                        tint = colors.secondary,
                                                        modifier = Modifier.size(20.dp),
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                                Text(
                                    text = stringResource(R.string.assist_connect_pages_hint),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.secondary,
                                )
                            }
                            SettingsGroup(footer = stringResource(R.string.assist_earlier_detail)) {
                                SettingsToggleRow(
                                    title = stringResource(R.string.assist_earlier),
                                    checked = current.useEarlier,
                                    enabled = !busy && !current.foreign,
                                    onChange = { current.useEarlier = it },
                                )
                            }
                            MemoryControls(session)
                            if (current.searchWorkspace) {
                                SettingsGroup(footer = stringResource(R.string.assist_calendar_detail)) {
                                    SettingsToggleRow(
                                        title = stringResource(R.string.assist_calendar_opt_in),
                                        checked = current.includeCalendar,
                                        enabled = !busy && !current.foreign,
                                        onChange = { checked ->
                                            current.includeCalendar = checked
                                            if (checked) {
                                                scope.launch { calendar.load() }
                                            } else {
                                                calendar.clear()
                                            }
                                        },
                                    )
                                    if (current.includeCalendar) {
                                        Column(
                                            modifier = Modifier.fillMaxWidth()
                                                .padding(horizontal = Space.card, vertical = Space.row),
                                            verticalArrangement = Arrangement.spacedBy(Space.heading),
                                        ) {
                                            CalendarPreview(
                                                calendar = calendar,
                                                onRemove = {
                                                    current.includeCalendar = false
                                                    calendar.clear()
                                                },
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** A page an earlier draft was attached to. It is not sent until the person connects it again. */
@Composable
private fun DraftReference(title: String?, enabled: Boolean, onRemove: () -> Unit, onAdd: (() -> Unit)? = null) {
    Column(
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.card, vertical = Space.row),
        verticalArrangement = Arrangement.spacedBy(Space.line),
    ) {
        Text(
            text = stringResource(
                R.string.assist_draft_reference,
                title ?: stringResource(R.string.assist_unavailable_source),
            ),
            style = MaterialTheme.typography.bodyMedium,
            color = LocalBasaColors.current.secondary,
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.card)) {
            if (onAdd != null) {
                TextButton(onClick = onAdd, enabled = enabled, contentPadding = PaddingValues()) {
                    Text(stringResource(R.string.assist_reference_add))
                }
            }
            TextButton(onClick = onRemove, enabled = enabled, contentPadding = PaddingValues()) {
                Text(stringResource(R.string.assist_reference_remove))
            }
        }
    }
}

@Composable
private fun CalendarPreview(calendar: AssistantCalendar, onRemove: () -> Unit) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    when {
        calendar.loading -> DelayedActivityMark(ActivityKind.Waiting, label = stringResource(R.string.assist_calendar_loading))
        calendar.problem != null -> {
            val problem = calendar.problem
            Text(
                text = stringResource(
                    if (problem == CalendarProblem.Denied) R.string.assist_calendar_denied else R.string.assist_calendar_unavailable,
                ),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.danger,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(Space.card)) {
                TextButton(onClick = { scope.launch { calendar.load() } }, contentPadding = PaddingValues()) {
                    Text(stringResource(R.string.assist_retry))
                }
                TextButton(onClick = onRemove, contentPadding = PaddingValues()) {
                    Text(stringResource(R.string.assist_calendar_remove))
                }
            }
        }
        calendar.loaded -> {
            Text(
                text = stringResource(R.string.assist_calendar_events, calendar.events.size),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.ink,
            )
            if (calendar.truncated) {
                Text(
                    text = stringResource(R.string.assist_calendar_truncated),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }
            if (calendar.events.isEmpty()) {
                Text(
                    text = stringResource(R.string.assist_confirm_calendar_none),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            } else {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 200.dp)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(Space.line),
                ) {
                    for (event in calendar.events) {
                        Text(
                            text = stringResource(
                                R.string.assist_calendar_row,
                                event.title,
                                event.start,
                                event.end,
                                event.calendar,
                            ),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    }
                }
            }
        }
    }
}
