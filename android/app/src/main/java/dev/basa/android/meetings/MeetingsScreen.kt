package dev.basa.android.meetings

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.library.PageMenu
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet
import dev.basa.android.shell.underBars
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiSnippet

/** Every meeting in the vault, and the recordings on this device that have no note yet. */
@Composable
fun MeetingsScreen(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val session = workspace.meetings
    val history = session.history
    val scope = rememberCoroutineScope()
    var query by remember { mutableStateOf("") }
    val term = query.trim()
    var hits by remember { mutableStateOf<Map<String, FfiSnippet?>?>(null) }
    var searchError by remember { mutableStateOf(false) }
    var searchAttempt by remember { mutableIntStateOf(0) }
    var searching by remember { mutableStateOf(false) }
    var refreshKey by remember { mutableIntStateOf(0) }
    var opened by remember { mutableStateOf<MeetingNote?>(null) }
    var deleting by remember { mutableStateOf<Draft?>(null) }
    var languageTarget by remember { mutableStateOf<Draft?>(null) }

    LaunchedEffect(session) { session.prepare() }
    LaunchedEffect(workspace.generation, refreshKey) { history.refresh(workspace) }
    LaunchedEffect(term, workspace.generation, searchAttempt) {
        if (term.isEmpty()) {
            hits = null
            searchError = false
            searching = false
            return@LaunchedEffect
        }
        hits = null
        searchError = false
        searching = true
        try {
            delay(120)
            hits = session.history.find(workspace, term)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            hits = null
            searchError = true
        }
        searching = false
    }

    val waitingAll = session.waiting
    val waiting = if (term.isEmpty()) waitingAll else waitingAll.filter { draft ->
        draft.title.contains(term, ignoreCase = true) ||
            draft.digest?.summary?.contains(term, ignoreCase = true) == true ||
            draft.lines?.any { it.text.contains(term, ignoreCase = true) } == true
    }
    val savedNotes = if (term.isEmpty()) history.notes else history.notes.filter { hits?.containsKey(it.id) == true }

    val today = LocalDate.now()
    val zone = ZoneId.systemDefault()
    val locale = LocalConfiguration.current.locales[0]
    val todayLabel = stringResource(R.string.meetings_today)
    val yesterdayLabel = stringResource(R.string.meetings_yesterday)
    val monthYear = remember(locale) { DateTimeFormatter.ofPattern("MMMM yyyy", locale) }
    val periods = remember(savedNotes, todayLabel, yesterdayLabel, monthYear) {
        val list = mutableListOf<Pair<String, MutableList<MeetingNote>>>()
        for (note in savedNotes) {
            val date = Instant.ofEpochMilli(note.dateMs).atZone(zone).toLocalDate()
            val name = when (date) {
                today -> todayLabel
                today.minusDays(1) -> yesterdayLabel
                else -> date.format(monthYear)
            }
            if (list.lastOrNull()?.first == name) list.last().second += note else list += name to mutableListOf(note)
        }
        list
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize().background(colors.canvas),
        contentPadding = underBars(
            PaddingValues(start = Space.screen, end = Space.screen, top = Space.heading, bottom = Space.end),
        ),
    ) {
        if (!session.isActive) {
            item {
                RecordCard(
                    unavailable = session.languagesLoaded && session.languages.isEmpty(),
                    onClick = { navigator.show(Sheet.Meeting) },
                )
            }
        }
        if (session.waiting.isNotEmpty() || history.notes.isNotEmpty() || term.isNotEmpty()) {
            item {
                // The field is part of what the bars' glass samples, so it must not sample that itself.
                CompositionLocalProvider(LocalGlassBackdrop provides null) {
                    GlassSearchField(
                        value = query,
                        onValueChange = { query = it },
                        placeholder = stringResource(R.string.meetings_search_hint),
                        clearLabel = stringResource(R.string.meetings_clear_search),
                        modifier = Modifier.padding(top = if (session.isActive) 0.dp else Space.group),
                    )
                }
            }
        }
        if (waiting.isNotEmpty()) {
            item { SectionHeading(stringResource(R.string.meetings_not_saved_yet)) }
            items(waiting.size, key = { "pending-${waiting[it].id}" }) { index ->
                val draft = waiting[index]
                PendingRow(
                    workspace = workspace,
                    draft = draft,
                    enabled = !session.busy && !session.isActive,
                    hasLanguages = session.languages.isNotEmpty(),
                    onOpen = {
                        session.open(draft.id)
                        navigator.show(Sheet.Meeting)
                    },
                    onChooseLanguage = { languageTarget = draft },
                    onDelete = { deleting = draft },
                )
                if (index != waiting.lastIndex) RowDivider()
            }
            if (session.isActive) {
                item {
                    Footnote(
                        stringResource(R.string.meetings_finish_current),
                        modifier = Modifier.padding(top = Space.heading),
                    )
                }
            }
        }
        for ((name, notes) in periods) {
            item(key = "period-$name") { SectionHeading(name) }
            items(notes.size, key = { "note-${notes[it].id}" }) { index ->
                val note = notes[index]
                SavedMeetingRow(
                    workspace = workspace,
                    navigator = navigator,
                    note = note,
                    snippet = if (term.isEmpty()) null else hits?.get(note.id),
                    onOpen = { opened = note },
                )
                if (index != notes.lastIndex) RowDivider()
            }
        }
        if (waiting.isEmpty() && periods.isEmpty() && !history.loaded && history.failure == null && !searching) {
            item {
                Box(Modifier.fillMaxWidth().padding(top = Space.section), contentAlignment = Alignment.Center) {
                    DelayedActivityMark()
                }
            }
        } else if (history.failure != null && savedNotes.isEmpty()) {
            item {
                LoadFailed(history.failure ?: stringResource(R.string.meetings_load_failed)) { refreshKey += 1 }
            }
        } else if (searchError && term.isNotEmpty() && hits == null) {
            item {
                LoadFailed(stringResource(R.string.meetings_load_failed)) { searchAttempt += 1 }
            }
        } else if (waiting.isEmpty() && periods.isEmpty()) {
            if (!term.isEmpty()) {
                if (searching || hits == null) {
                    item {
                        Box(Modifier.fillMaxWidth().padding(top = Space.section), contentAlignment = Alignment.Center) {
                            DelayedActivityMark()
                        }
                    }
                } else {
                    item {
                        Text(
                            text = stringResource(R.string.meetings_no_match),
                            color = colors.secondary,
                            modifier = Modifier.fillMaxWidth().padding(top = Space.section),
                            textAlign = TextAlign.Center,
                        )
                    }
                }
            } else {
                item {
                    ArtworkUnavailableView(
                        title = stringResource(R.string.meetings_empty_title),
                        symbol = ImageVector.vectorResource(R.drawable.meetings_ic_waveform),
                        description = stringResource(R.string.meetings_empty_body),
                    )
                }
            }
        }
        if (history.unreadable > 0) {
            item {
                Text(
                    text = if (history.unreadable == 1) {
                        stringResource(R.string.meetings_unreadable_one)
                    } else {
                        stringResource(R.string.meetings_unreadable_many, history.unreadable)
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    modifier = Modifier.padding(top = Space.section),
                )
            }
        }
    }

    deleting?.let { draft ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(stringResource(R.string.meetings_delete_recording_title)) },
            text = { Text(stringResource(R.string.meetings_delete_recording_message)) },
            confirmButton = {
                TextButton(onClick = {
                    session.delete(draft.id)
                    deleting = null
                }) {
                    Text(stringResource(R.string.meetings_delete_recording), color = colors.danger)
                }
            },
            dismissButton = {
                TextButton(onClick = { deleting = null }) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            },
        )
    }
    languageTarget?.let { draft ->
        LanguageDialog(
            selected = draft.language.ifBlank { session.language },
            languages = session.languages,
            onChoose = { tag ->
                session.setDraftLanguage(draft.id, tag)
                languageTarget = null
            },
            onDismiss = { languageTarget = null },
        )
    }
    opened?.let { note ->
        MeetingDetail(
            workspace = workspace,
            navigator = navigator,
            id = note.id,
            find = term,
            onClose = { opened = null },
        )
    }
    if (navigator.sheet != Sheet.Meeting) {
        MeetingNoticeHost(session)
    }
}

@Composable
private fun LoadFailed(message: String, onRetry: () -> Unit) {
    Column(
        modifier = Modifier.fillMaxWidth().padding(top = Space.section),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.group),
    ) {
        Text(text = message, color = LocalBasaColors.current.secondary, textAlign = TextAlign.Center)
        CompositionLocalProvider(LocalGlassBackdrop provides null) {
            GlassButton(text = stringResource(R.string.foundation_retry), onClick = onRetry)
        }
    }
}

@Composable
private fun RecordCard(unavailable: Boolean, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .surfaceCard()
            .clip(RoundedCornerShape(18.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .padding(Space.card),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.meetings_ic_waveform),
            contentDescription = null,
            tint = colors.accent,
            modifier = Modifier.size(24.dp),
        )
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
            Text(
                text = stringResource(R.string.meetings_record_a_meeting),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
            )
            Text(
                text = stringResource(
                    if (unavailable) R.string.meetings_on_device_unavailable else R.string.meetings_audio_stays_short,
                ),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
        }
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.library_ic_chevron_right),
            contentDescription = null,
            tint = colors.muted,
            modifier = Modifier.size(18.dp),
        )
    }
}

@Composable
private fun SectionHeading(text: String) {
    SectionTitle(text, modifier = Modifier.padding(top = Space.section, bottom = Space.heading))
}

@Composable
private fun PendingRow(
    workspace: Workspace,
    draft: Draft,
    enabled: Boolean,
    hasLanguages: Boolean,
    onOpen: () -> Unit,
    onChooseLanguage: () -> Unit,
    onDelete: () -> Unit,
) {
    val colors = LocalBasaColors.current
    var menuOpen by remember(draft.id) { mutableStateOf(false) }
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .clickable(enabled = enabled, role = Role.Button, onClick = onOpen)
                .heightIn(min = 48.dp)
                .padding(vertical = Space.row),
            verticalArrangement = Arrangement.spacedBy(Space.line),
        ) {
            Text(
                text = draft.title,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight.Medium,
                color = if (enabled) colors.ink else colors.muted,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            val stage = when {
                draft.lines == null -> stringResource(R.string.meetings_pending_only_local)
                draft.digest == null -> stringResource(R.string.meetings_pending_transcript_ready)
                else -> stringResource(R.string.meetings_pending_review_ready)
            }
            Text(
                text = "${meetingClock(draft.frames)} · $stage",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
        }
        // The dots, not the target around them, sit on the edge.
        Box(Modifier.offset(x = Space.inline)) {
            IconButton(onClick = { menuOpen = true }) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                    contentDescription = stringResource(R.string.meetings_pending_actions, draft.title),
                    tint = colors.secondary,
                )
            }
            BasaDropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                if (draft.lines == null && hasLanguages) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.meetings_setup_language)) },
                        onClick = {
                            menuOpen = false
                            onChooseLanguage()
                        },
                    )
                }
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.meetings_delete_recording), color = colors.danger) },
                    onClick = {
                        menuOpen = false
                        onDelete()
                    },
                )
            }
        }
    }
}

@Composable
private fun SavedMeetingRow(
    workspace: Workspace,
    navigator: Navigator,
    note: MeetingNote,
    snippet: FfiSnippet?,
    onOpen: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val locale = LocalConfiguration.current.locales[0]
    val zone = ZoneId.systemDefault()
    val today = LocalDate.now()
    val date = Instant.ofEpochMilli(note.dateMs).atZone(zone)
    val dayFormat = remember(locale) { DateTimeFormatter.ofPattern("MMM d", locale) }
    val facts = buildList {
        if (!date.toLocalDate().let { it == today || it == today.minusDays(1) }) {
            add(date.format(dayFormat))
        }
        if (note.hasTime) add(formatMeetingTime(note.dateMs, locale))
        add(stringResource(R.string.meetings_about_min, note.minutes))
        if (note.openActions > 0) {
            add(
                if (note.openActions == 1) stringResource(R.string.meetings_open_action_one)
                else stringResource(R.string.meetings_open_actions_many, note.openActions),
            )
        }
    }.joinToString(" · ")
    var menuOpen by remember(note.id) { mutableStateOf(false) }
    SwipeActionsRow(
        key = note.id,
        onMove = { navigator.show(Sheet.Move(listOf(note.id))) },
        onTrash = { navigator.show(Sheet.Trash(listOf(note.id))) },
    ) {
        Box(Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .combinedClickable(
                        role = Role.Button,
                        onClick = onOpen,
                        onLongClick = { menuOpen = true },
                    )
                    .padding(vertical = Space.row),
            ) {
                Row(verticalAlignment = Alignment.Top) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                        Text(
                            text = note.title,
                            style = MaterialTheme.typography.bodyLarge,
                            fontWeight = FontWeight.Medium,
                            color = colors.ink,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val styled = if (snippet != null) {
                            buildAnnotatedString {
                                append(snippet.before)
                                withStyle(SpanStyle(fontWeight = FontWeight.SemiBold, color = colors.ink)) {
                                    append(snippet.matched)
                                }
                                append(snippet.after)
                            }
                        } else {
                            AnnotatedString(note.preview)
                        }
                        Text(
                            text = styled,
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(text = facts, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                    }
                    IconButton(onClick = { menuOpen = true }, modifier = Modifier.offset(x = Space.inline, y = -Space.inline)) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                            contentDescription = stringResource(R.string.foundation_accessibility_more),
                            tint = colors.secondary,
                        )
                    }
                }
            }
            BasaDropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                PageMenu(
                    workspace = workspace,
                    navigator = navigator,
                    pageId = note.id,
                    onDismiss = { menuOpen = false },
                )
            }
        }
    }
}

/** Swipe left to reveal Move and Trash; the row never deletes or moves on its own. */
@Composable
internal fun SwipeActionsRow(
    key: Any,
    onMove: (() -> Unit)?,
    onTrash: (() -> Unit)?,
    content: @Composable () -> Unit,
) {
    val colors = LocalBasaColors.current
    val density = LocalDensity.current
    val actionWidth = 168.dp
    val actionWidthPx = with(density) { actionWidth.toPx() }
    val offset = remember(key) { Animatable(0f) }
    var drag by remember(key) { mutableFloatStateOf(0f) }
    val scope = rememberCoroutineScope()
    Box(modifier = Modifier.fillMaxWidth()) {
        if (onMove != null || onTrash != null) {
            Row(
                modifier = Modifier
                    .align(Alignment.CenterEnd)
                    .width(actionWidth)
                    .height(IntrinsicSize.Min),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (onMove != null) {
                    TextButton(
                        onClick = {
                            scope.launch { offset.snapTo(0f) }
                            drag = 0f
                            onMove()
                        },
                        modifier = Modifier.weight(1f).fillMaxHeight(),
                        contentPadding = PaddingValues(horizontal = Space.heading),
                    ) {
                        Text(
                            text = stringResource(R.string.meetings_move_to),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.ink,
                            textAlign = TextAlign.Center,
                            maxLines = 2,
                        )
                    }
                }
                if (onTrash != null) {
                    TextButton(
                        onClick = {
                            scope.launch { offset.snapTo(0f) }
                            drag = 0f
                            onTrash()
                        },
                        modifier = Modifier.weight(1f).fillMaxHeight(),
                        contentPadding = PaddingValues(horizontal = Space.heading),
                    ) {
                        Text(
                            text = stringResource(R.string.meetings_move_to_trash),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.danger,
                            textAlign = TextAlign.Center,
                            maxLines = 2,
                        )
                    }
                }
            }
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .graphicsLayer { translationX = offset.value + drag }
                .background(colors.canvas)
                .pointerInput(key) {
                    detectHorizontalDragGestures(
                        onHorizontalDrag = { change, dragAmount ->
                            change.consume()
                            val total = (offset.value + drag + dragAmount).coerceIn(-actionWidthPx, 0f)
                            drag = total - offset.value
                        },
                        onDragEnd = {
                            val total = (offset.value + drag).coerceIn(-actionWidthPx, 0f)
                            val target = if (total <= -actionWidthPx / 2f) -actionWidthPx else 0f
                            scope.launch {
                                offset.snapTo(total)
                                drag = 0f
                                offset.animateTo(target)
                            }
                        },
                        onDragCancel = {
                            val total = (offset.value + drag).coerceIn(-actionWidthPx, 0f)
                            scope.launch {
                                offset.snapTo(total)
                                drag = 0f
                                offset.animateTo(0f)
                            }
                        },
                    )
                },
        ) {
            content()
        }
    }
}
