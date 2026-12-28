package dev.basa.android.meetings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.LocalBasaColors
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private data class DetailInfo(val title: String, val dateMs: Long?, val hasTime: Boolean)

private enum class DetailTab { Summary, Transcript }

@Composable
internal fun meetingSectionTitle(title: String): String = when (title) {
    "Summary" -> stringResource(R.string.meetings_review_summary)
    "Decisions" -> stringResource(R.string.meetings_review_decisions)
    "Actions" -> stringResource(R.string.meetings_review_actions)
    "Open questions" -> stringResource(R.string.meetings_review_questions)
    "Notes" -> stringResource(R.string.meetings_notes_section)
    else -> title
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MeetingDetail(
    workspace: Workspace,
    navigator: Navigator,
    id: String,
    find: String,
    onClose: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val locale = Locale.getDefault()
    val zone = ZoneId.systemDefault()
    val listState = rememberLazyListState()

    val removedLabel = stringResource(R.string.meetings_transcript_removed)
    val unavailableLabel = stringResource(R.string.meetings_source_unavailable)
    val changedLabel = stringResource(R.string.meetings_corrections_changed)
    val unsupportedLabel = stringResource(R.string.meetings_corrections_unsupported)
    val readOnlyLabel = stringResource(R.string.meetings_corrections_readonly)
    val mergedLabel = stringResource(R.string.meetings_corrections_merged)
    val refusedLabel = stringResource(R.string.meetings_corrections_refused)
    val nameLineLabel = stringResource(R.string.meetings_speaker_one_line)
    val saveFailedLabel = stringResource(R.string.meetings_save_failed)

    var content by remember(id) { mutableStateOf<MeetingContent?>(null) }
    var info by remember(id) { mutableStateOf<DetailInfo?>(null) }
    var failure by remember(id) { mutableStateOf<String?>(null) }
    var query by remember(id) { mutableStateOf(find) }
    var tab by remember(id) { mutableStateOf(if (find.isEmpty()) DetailTab.Summary else DetailTab.Transcript) }
    var revision by remember(id) { mutableStateOf("") }
    var editing by remember(id) { mutableStateOf<TurnDraft?>(null) }
    var lastUndo by remember(id) { mutableStateOf<Undo?>(null) }
    var saving by remember(id) { mutableStateOf(false) }
    var editFailure by remember(id) { mutableStateOf<String?>(null) }
    var editNeedsPage by remember(id) { mutableStateOf(false) }
    var highlighted by remember(id) { mutableStateOf<MeetingContent.Source?>(null) }
    var loadKey by remember(id) { mutableIntStateOf(0) }
    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { value -> value != SheetValue.Hidden || !saving },
    )

    fun editLabel(error: MeetingEditException): String = when (error) {
        is MeetingEditException.Changed -> changedLabel
        is MeetingEditException.Unsupported -> unsupportedLabel
        is MeetingEditException.ReadOnly -> readOnlyLabel
        is MeetingEditException.Merged -> mergedLabel
        is MeetingEditException.InvalidName -> nameLineLabel
        is MeetingEditException.Refused -> error.detail?.takeIf { it.isNotBlank() } ?: refusedLabel
    }

    suspend fun load() {
        val loaded = try {
            workspace.perform { vault ->
                val page = vault.readPage(id)
                val meta = vault.meetingPages().firstOrNull { it.id == id }
                val parsed = parseMeeting(page.docJson)
                val title = meta?.title ?: page.title
                val stamp = meta?.startedMs ?: stampInTitle(title)
                val date = stamp ?: meta?.createdMs
                Triple(parsed, page.revision, DetailInfo(title, date, stamp != null))
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            content = null
            failure = workspace.message(error)
            return
        }
        val (next, currentRevision, meta) = loaded
        revision = currentRevision
        if (lastUndo?.revision != currentRevision) lastUndo = null
        val selected = highlighted
        if (selected != null && next?.target(id, selected.clock, selected.href) == null) {
            highlighted = null
            editFailure = unavailableLabel
        }
        if (next == null) {
            content = null
            info = meta
            failure = removedLabel
            return
        }
        if (content == null) {
            val term = query.trim()
            if (term.isNotEmpty() && next.transcript.none { it.text.contains(term, ignoreCase = true) }) {
                query = ""
                tab = DetailTab.Summary
            }
            if (next.sections.isEmpty()) tab = DetailTab.Transcript
        }
        failure = null
        info = meta
        content = next
    }

    LaunchedEffect(id, workspace.generation, loadKey) {
        load()
    }

    fun applyEdit(index: Int, change: Change) {
        val draft = editing ?: return
        editing = null
        saving = true
        scope.launch {
            try {
                lastUndo = workspace.perform { vault -> correct(vault, id, draft.revision, index, change) }
                query = ""
                highlighted = null
                try {
                    workspace.settle()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: MeetingEditException) {
                editNeedsPage = error is MeetingEditException.Unsupported
                editFailure = editLabel(error)
                try {
                    workspace.settle()
                } catch (cancel: CancellationException) {
                    throw cancel
                } catch (settleError: Throwable) {
                    workspace.report(settleError)
                }
            } catch (_: Throwable) {
                editFailure = saveFailedLabel
            }
            load()
            saving = false
        }
    }

    fun applyUndo() {
        val current = lastUndo ?: return
        saving = true
        scope.launch {
            try {
                workspace.perform { vault -> undo(vault, id, current) }
                lastUndo = null
                query = ""
                highlighted = null
                try {
                    workspace.settle()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: MeetingEditException) {
                editNeedsPage = error is MeetingEditException.Unsupported
                editFailure = editLabel(error)
                try {
                    workspace.settle()
                } catch (cancel: CancellationException) {
                    throw cancel
                } catch (settleError: Throwable) {
                    workspace.report(settleError)
                }
            } catch (_: Throwable) {
                editFailure = saveFailedLabel
            }
            load()
            saving = false
        }
    }

    fun showSource(source: MeetingContent.Source) {
        scope.launch {
            load()
            val current = content
            if (current == null || current.target(id, source.clock, source.href) == null) {
                editFailure = unavailableLabel
                return@launch
            }
            query = ""
            tab = DetailTab.Transcript
            highlighted = source
        }
    }

    fun close() {
        if (!saving) onClose()
    }

    ModalBottomSheet(
        onDismissRequest = { close() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(modifier = Modifier.fillMaxWidth().fillMaxHeight()) {
            androidx.activity.compose.BackHandler { close() }
            Row(
                modifier = Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.meetings_detail_title),
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                if (saving) {
                    CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                }
                IconButton(onClick = { close() }, enabled = !saving) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                        contentDescription = stringResource(R.string.meetings_close),
                        tint = colors.ink,
                    )
                }
            }
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (lastUndo != null) {
                    TextButton(onClick = { applyUndo() }, enabled = !saving) {
                        Text(stringResource(R.string.meetings_undo_edit))
                    }
                }
                TextButton(
                    onClick = {
                        onClose()
                        navigator.open(id)
                    },
                    enabled = !saving,
                ) {
                    Text(stringResource(R.string.meetings_open_page))
                }
            }
            val current = content
            val currentInfo = info
            if (current != null) {
                val target = highlighted?.let { current.target(id, it.clock, it.href) }
                val term = query.trim()
                val visibleLines = if (tab == DetailTab.Transcript) {
                    current.transcript.withIndex().filter { (_, line) ->
                        term.isEmpty() || line.text.contains(term, ignoreCase = true) ||
                            line.speaker?.contains(term, ignoreCase = true) == true
                    }
                } else {
                    emptyList()
                }
                LaunchedEffect(highlighted, tab, current) {
                    if (tab == DetailTab.Transcript && target != null) {
                        val position = visibleLines.indexOfFirst { it.index == target }
                        if (position >= 0) listState.animateScrollToItem(2 + position)
                    }
                }
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxWidth().weight(1f),
                    contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 24.dp),
                ) {
                    item(key = "header") {
                        DetailHeader(
                            info = currentInfo,
                            content = current,
                            tab = tab,
                            onTab = { next ->
                                tab = next
                                if (next == DetailTab.Summary) highlighted = null
                            },
                        )
                    }
                    if (tab == DetailTab.Summary) {
                        if (current.sections.isEmpty()) {
                            item(key = "no-summary") {
                                Text(
                                    text = stringResource(R.string.meetings_no_summary),
                                    color = colors.secondary,
                                    style = MaterialTheme.typography.bodyMedium,
                                    modifier = Modifier.padding(vertical = 16.dp),
                                )
                            }
                        }
                        for ((sectionIndex, section) in current.sections.withIndex()) {
                            item(key = "section-$sectionIndex") {
                                Text(
                                    text = meetingSectionTitle(section.title),
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.SemiBold,
                                    color = colors.ink,
                                    modifier = Modifier.padding(top = if (sectionIndex == 0) 8.dp else 24.dp, bottom = 8.dp),
                                )
                            }
                            for ((itemIndex, item) in section.items.withIndex()) {
                                item(key = "item-$sectionIndex-$itemIndex") {
                                    SummaryItemRow(
                                        item = item,
                                        content = current,
                                        pageId = id,
                                        onSource = { source -> showSource(source) },
                                    )
                                }
                            }
                        }
                    } else {
                        item(key = "search") {
                            OutlinedTextField(
                                value = query,
                                onValueChange = { query = it },
                                singleLine = true,
                                shape = RoundedCornerShape(50),
                                placeholder = { Text(stringResource(R.string.meetings_search_transcript)) },
                                leadingIcon = {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_search),
                                        contentDescription = null,
                                        tint = colors.secondary,
                                    )
                                },
                                trailingIcon = {
                                    if (query.isNotEmpty()) {
                                        IconButton(onClick = { query = "" }) {
                                            Icon(
                                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                                                contentDescription = stringResource(R.string.meetings_clear_search),
                                                tint = colors.secondary,
                                            )
                                        }
                                    }
                                },
                                modifier = Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 8.dp),
                            )
                        }
                        if (visibleLines.isEmpty()) {
                            item(key = "empty-transcript") {
                                Text(
                                    text = stringResource(
                                        if (current.transcript.isEmpty()) {
                                            R.string.meetings_source_unavailable
                                        } else {
                                            R.string.meetings_no_transcript_match
                                        },
                                    ),
                                    color = colors.secondary,
                                    style = MaterialTheme.typography.bodyMedium,
                                    modifier = Modifier.padding(vertical = 24.dp),
                                )
                            }
                        }
                        for ((listIndex, entry) in visibleLines.withIndex()) {
                            val (index, line) = entry
                            item(key = "turn-$index") {
                                TurnRow(
                                    index = index,
                                    line = line,
                                    highlighted = target == index,
                                    enabled = !saving,
                                    onEdit = {
                                        editing = TurnDraft(index, revision, current)
                                    },
                                )
                                if (listIndex != visibleLines.lastIndex) {
                                    HorizontalDivider(color = colors.line)
                                }
                            }
                        }
                    }
                }
            } else if (failure != null) {
                Column(
                    modifier = Modifier.fillMaxWidth().weight(1f).padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    Text(
                        text = stringResource(R.string.meetings_cant_read),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink,
                    )
                    Spacer(Modifier.height(8.dp))
                    Text(
                        text = failure.orEmpty(),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                        textAlign = TextAlign.Center,
                    )
                    Spacer(Modifier.height(16.dp))
                    TextButton(onClick = { loadKey += 1 }) {
                        Text(stringResource(R.string.foundation_retry))
                    }
                }
            } else {
                Box(
                    modifier = Modifier.fillMaxWidth().weight(1f),
                    contentAlignment = Alignment.Center,
                ) {
                    DelayedActivityMark()
                }
            }
        }
    }

    editing?.let { draft ->
        TurnEditor(
            draft = draft,
            onSave = { change ->
                val index = draft.id
                applyEdit(index, change)
            },
            onCancel = { editing = null },
        )
    }

    editFailure?.let { message ->
        AlertDialog(
            onDismissRequest = {
                editFailure = null
                editNeedsPage = false
            },
            title = { Text(stringResource(R.string.meetings_detail_title)) },
            text = { Text(message) },
            confirmButton = {
                if (editNeedsPage) {
                    TextButton(onClick = {
                        editFailure = null
                        editNeedsPage = false
                        onClose()
                        navigator.open(id)
                    }) {
                        Text(stringResource(R.string.meetings_open_page))
                    }
                } else {
                    TextButton(onClick = { editFailure = null }) {
                        Text(stringResource(R.string.foundation_close))
                    }
                }
            },
            dismissButton = {
                if (editNeedsPage) {
                    TextButton(onClick = {
                        editFailure = null
                        editNeedsPage = false
                    }) {
                        Text(stringResource(R.string.foundation_cancel))
                    }
                }
            },
        )
    }
}

@Composable
private fun DetailHeader(
    info: DetailInfo?,
    content: MeetingContent,
    tab: DetailTab,
    onTab: (DetailTab) -> Unit,
) {
    val colors = LocalBasaColors.current
    val locale = LocalConfiguration.current.locales[0]
    val zone = ZoneId.systemDefault()
    val dateFormat = remember(locale) { DateTimeFormatter.ofLocalizedDate(FormatStyle.LONG).withLocale(locale) }
    Column(modifier = Modifier.fillMaxWidth().padding(bottom = 12.dp)) {
        if (info != null) {
            SelectionContainer {
                Text(
                    text = info.title,
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                )
            }
            val dateText = info.dateMs?.let { millis ->
                val at = Instant.ofEpochMilli(millis).atZone(zone)
                at.format(dateFormat) + if (info.hasTime) " " + formatMeetingTime(millis, locale) else ""
            }
            val parts = buildList {
                if (dateText != null) add(dateText)
                add(stringResource(R.string.meetings_about_min, content.minutes))
            }.joinToString(" · ")
            Text(
                text = parts,
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
        if (content.speakers.isNotEmpty()) {
            Text(
                text = content.speakers.joinToString(", "),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(top = 4.dp),
            )
        }
        Row(
            modifier = Modifier.fillMaxWidth().padding(top = 16.dp, bottom = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TabOption(
                label = stringResource(R.string.meetings_tab_summary),
                selected = tab == DetailTab.Summary,
                onClick = { onTab(DetailTab.Summary) },
                modifier = Modifier.weight(1f),
            )
            TabOption(
                label = stringResource(R.string.meetings_tab_transcript),
                selected = tab == DetailTab.Transcript,
                onClick = { onTab(DetailTab.Transcript) },
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun TabOption(label: String, selected: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalBasaColors.current
    Row(
        modifier = modifier
            .selectable(selected = selected, role = Role.Tab, onClick = onClick)
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        RadioButton(selected = selected, onClick = null)
        Spacer(Modifier.width(6.dp))
        Text(
            text = label,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            color = if (selected) colors.ink else colors.secondary,
        )
    }
}

@Composable
private fun SummaryItemRow(
    item: MeetingContent.Item,
    content: MeetingContent,
    pageId: String,
    onSource: (MeetingContent.Source) -> Unit,
) {
    val colors = LocalBasaColors.current
    val doneLabel = stringResource(R.string.meetings_done)
    val openLabel = stringResource(R.string.meetings_open_task)
    Row(
        modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
        verticalAlignment = Alignment.Top,
    ) {
        if (item.done != null) {
            Checkbox(
                checked = item.done,
                onCheckedChange = null,
                modifier = Modifier
                    .size(36.dp)
                    .semantics { contentDescription = if (item.done) doneLabel else openLabel },
            )
            Spacer(Modifier.width(6.dp))
        }
        Column(Modifier.weight(1f)) {
            SelectionContainer {
                Text(
                    text = item.text,
                    style = MaterialTheme.typography.bodyLarge,
                    color = if (item.done == true) colors.secondary else colors.ink,
                )
            }
            for (source in item.sources) {
                if (content.target(pageId, source.clock, source.href) != null) {
                    val description = stringResource(R.string.meetings_show_transcript_at, source.clock)
                    TextButton(
                        onClick = { onSource(source) },
                        modifier = Modifier.semantics { contentDescription = description },
                    ) {
                        Text(
                            text = source.clock,
                            fontFamily = FontFamily.Monospace,
                        )
                    }
                } else {
                    Text(
                        text = stringResource(R.string.meetings_source_unavailable),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                        modifier = Modifier.padding(vertical = 4.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun TurnRow(
    index: Int,
    line: MeetingContent.Line,
    highlighted: Boolean,
    enabled: Boolean,
    onEdit: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val unknown = stringResource(R.string.meetings_unknown_speaker)
    val editDescription = stringResource(R.string.meetings_edit_turn, line.clock)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 6.dp)
            .background(
                if (highlighted) colors.accent.copy(alpha = 0.14f) else colors.canvas,
                RoundedCornerShape(10.dp),
            )
            .padding(horizontal = 6.dp, vertical = 8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = line.speaker ?: unknown,
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = line.clock,
                style = MaterialTheme.typography.bodySmall,
                fontFamily = FontFamily.Monospace,
                color = colors.secondary,
            )
            TextButton(
                onClick = onEdit,
                enabled = enabled,
                modifier = Modifier.semantics { contentDescription = editDescription },
            ) {
                Text(stringResource(R.string.meetings_edit))
            }
        }
        SelectionContainer {
            Text(
                text = line.text,
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
            )
        }
    }
}
