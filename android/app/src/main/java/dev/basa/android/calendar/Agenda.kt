package dev.basa.android.calendar

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.dates.DatePick
import dev.basa.android.dates.DatePicker
import dev.basa.android.dates.DateRequest
import dev.basa.android.dates.DateSlot
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.tasks.TaskActions
import dev.basa.android.tasks.TaskCheck
import dev.basa.android.tasks.TaskFilter
import dev.basa.android.tasks.TaskItem
import dev.basa.android.tasks.TodoEditor
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.Space
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.WeekFields
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo
import uniffi.basa_ffi.taskInstant

sealed interface DayItem {
    data class Event(val id: String, val title: String, val calendar: String, val start: Instant, val end: Instant, val allDay: Boolean) : DayItem
    data class Page(val pageId: String, val propertyId: String, val title: String, val first: LocalDate, val last: LocalDate) : DayItem
    data class Task(val item: TaskItem) : DayItem
}

class Agenda(val connected: Boolean, val failure: String?, val weekStart: DayOfWeek, val notes: Map<LocalDate, String>, private val rows: Map<LocalDate, List<DayItem>>) {
    fun items(day: LocalDate): List<DayItem> = rows[day].orEmpty()
}

internal data class DatedPage(
    val pageId: String,
    val propertyId: String,
    val title: String,
    val first: LocalDate,
    val last: LocalDate,
    val revision: String?,
    val value: String,
)

internal data class AgendaVault(
    val notes: Map<LocalDate, String>,
    val pages: List<DatedPage>,
    val tasks: List<FfiTask>,
)

/** Reads the vault mirror: daily notes, database date columns and open dated tasks. */
internal fun parseAgendaVault(mirrorJson: String, tasks: List<FfiTask>): AgendaVault {
    val records = runCatching { JSONArray(mirrorJson) }.getOrNull() ?: return AgendaVault(emptyMap(), emptyList(), emptyList())
    val dateColumns = HashMap<String, List<String>>()
    val notes = LinkedHashMap<LocalDate, String>()
    val live = ArrayList<JSONObject>()
    for (i in 0 until records.length()) {
        val record = records.optJSONObject(i) ?: continue
        if (record.has("trashedAt") && !record.isNull("trashedAt")) continue
        live.add(record)
        val id = record.optString("id", "")
        if (id.isEmpty()) continue
        if (record.has("dailyDate") && !record.isNull("dailyDate")) {
            val day = runCatching { LocalDate.parse(record.optString("dailyDate")) }.getOrNull()
            if (day != null) notes[day] = id
        }
        val database = record.optJSONObject("database") ?: continue
        val properties = database.optJSONArray("properties") ?: JSONArray()
        val columns = ArrayList<String>()
        for (j in 0 until properties.length()) {
            val column = properties.optJSONObject(j) ?: continue
            if (column.optString("type") == "date") {
                val columnId = column.optString("id")
                if (columnId.isNotEmpty()) columns.add(columnId)
            }
        }
        dateColumns[id] = columns
    }
    val pages = ArrayList<DatedPage>()
    for (record in live) {
        if (record.has("dailyDate") && !record.isNull("dailyDate")) continue
        val id = record.optString("id", "")
        val parent = if (!record.has("parent") || record.isNull("parent")) null else record.optString("parent").takeIf { it.isNotEmpty() }
        val columns = parent?.let { dateColumns[it] } ?: continue
        val properties = record.optJSONObject("properties") ?: continue
        val title = record.optString("title", "")
        val revision = if (record.has("revision") && !record.isNull("revision")) record.optString("revision") else null
        for (column in columns) {
            val value = properties.opt(column) as? String ?: continue
            val parts = value.split("/")
            val first = runCatching { LocalDate.parse(parts.first().take(10)) }.getOrNull() ?: continue
            val second = parts.getOrNull(1)?.take(10)?.let { runCatching { LocalDate.parse(it) }.getOrNull() }
            val last = if (parts.size > 1 && second != null) maxOf(first, second) else first
            pages.add(DatedPage(id, column, title, first, last, revision, value))
        }
    }
    pages.sortWith(compareBy<DatedPage> { it.first }.thenBy { it.title }.thenBy { it.pageId }.thenBy { it.propertyId })
    val openTasks = tasks
        .filter { !it.checked && it.due != null }
        .sortedWith(compareBy<FfiTask> { it.due ?: "" }.thenBy { it.remindAt ?: "~" })
    return AgendaVault(notes, pages, openTasks)
}

private data class Positioned(val rank: Int, val at: Long, val order: Int, val item: DayItem)

internal fun buildAgendaRows(
    first: LocalDate,
    endExclusive: LocalDate,
    events: List<CalendarEvent>,
    vault: AgendaVault,
    personal: List<FfiTodo>,
    hideTasks: Boolean,
    zone: ZoneId,
    taskMoment: (String, String?) -> Long?,
): Pair<Map<LocalDate, List<DayItem>>, Map<LocalDate, String>> {
    val rows = HashMap<LocalDate, ArrayList<Positioned>>()
    fun add(day: LocalDate, rank: Int, at: Long, order: Int, item: DayItem) {
        if (day < first || day >= endExclusive) return
        rows.getOrPut(day) { ArrayList() }.add(Positioned(rank, at, order, item))
    }
    events.forEachIndexed { index, event ->
        val item = DayItem.Event(event.id, event.title, event.calendarName, event.start, event.end, event.allDay)
        for (day in eventDays(event.start, event.end, event.allDay, first, endExclusive, zone)) {
            if (event.allDay) {
                add(day, 0, 0L, index, item)
            } else {
                val dayStart = day.atStartOfDay(zone).toInstant().toEpochMilli()
                add(day, 2, maxOf(event.start.toEpochMilli(), dayStart), index, item)
            }
        }
    }
    var pageOrder = 0
    for (page in vault.pages) {
        if (page.last < first || page.first >= endExclusive) continue
        val item = DayItem.Page(page.pageId, page.propertyId, page.title, page.first, page.last)
        var day = maxOf(page.first, first)
        val lastDay = minOf(page.last, endExclusive.minusDays(1))
        while (day <= lastDay) {
            add(day, 1, 0L, pageOrder, item)
            day = day.plusDays(1)
        }
        pageOrder++
    }
    if (!hideTasks) {
        var taskOrder = 0
        for (task in vault.tasks) {
            val due = task.due ?: continue
            val day = runCatching { LocalDate.parse(due) }.getOrNull() ?: continue
            if (day < first || day >= endExclusive) continue
            val item = DayItem.Task(TaskItem.Page(task))
            val time = task.remindAt
            if (time != null) add(day, 2, taskMoment(due, time) ?: Long.MAX_VALUE, 100_000 + taskOrder, item)
            else add(day, 3, 0L, 100_000 + taskOrder, item)
            taskOrder++
        }
        for (todo in personal) {
            if (todo.done) continue
            val due = todo.due ?: continue
            val day = runCatching { LocalDate.parse(due) }.getOrNull() ?: continue
            if (day < first || day >= endExclusive) continue
            val item = DayItem.Task(TaskItem.Own(todo))
            if (todo.time != null) add(day, 2, taskMoment(due, todo.time) ?: Long.MAX_VALUE, 200_000 + taskOrder, item)
            else add(day, 3, 0L, 200_000 + taskOrder, item)
            taskOrder++
        }
    }
    val out = HashMap<LocalDate, List<DayItem>>()
    for ((day, list) in rows) {
        out[day] = list.sortedWith(compareBy<Positioned> { it.rank }.thenBy { it.at }.thenBy { it.order }).map { it.item }
    }
    val notes = vault.notes.filterKeys { it >= first && it < endExclusive }
    return out to notes
}

suspend fun agenda(workspace: Workspace, first: LocalDate, endExclusive: LocalDate): Agenda {
    val zone = ZoneId.systemDefault()
    val weekStart = WeekFields.of(Locale.getDefault()).firstDayOfWeek
    val store = workspace.calendar
    val events = store.events(first, endExclusive)
    val vault = workspace.perform { handle ->
        parseAgendaVault(handle.mirrorJson(), handle.tasks())
    }
    val personal = workspace.personal.tasks
    val moments = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
        val keys = LinkedHashSet<Pair<String, String>>()
        for (task in vault.tasks) {
            val due = task.due
            val time = task.remindAt
            if (due != null && time != null) keys.add(due to time)
        }
        for (todo in personal) {
            val due = todo.due
            val time = todo.time
            if (!todo.done && due != null && time != null) keys.add(due to time)
        }
        keys.associateWith { (day, time) -> taskInstant(day, time, true) }
    }
    val (rows, notes) = buildAgendaRows(
        first = first,
        endExclusive = endExclusive,
        events = events,
        vault = vault,
        personal = personal,
        hideTasks = false,
        zone = zone,
    ) { day, time ->
        if (time.isNullOrBlank()) null else moments[day to time]
    }
    return Agenda(
        connected = store.connected,
        failure = store.failure?.let { workspace.application.getString(it.messageRes) },
        weekStart = weekStart,
        notes = notes,
        rows = rows,
    )
}

internal fun eventColor(workspace: Workspace, item: DayItem.Event): Color {
    val original = workspace.calendar.original(item.id)
    val calendarId = original?.calendarID ?: item.id.substringBefore('/')
    val rgb = workspace.calendar.colorOf(calendarId).toLong() and 0xFFFFFFL
    return Color(0xFF000000L or rgb)
}

internal fun formatTimeShort(time: LocalTime, locale: Locale = Locale.getDefault()): String =
    time.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale))

internal fun formatClock(text: String?, locale: Locale = Locale.getDefault()): String? {
    val value = text ?: return null
    val time = runCatching { LocalTime.parse(value) }.getOrNull() ?: return null
    return formatTimeShort(time, locale)
}

internal fun taskTitle(item: TaskItem): String = when (item) {
    is TaskItem.Page -> item.task.text
    is TaskItem.Own -> item.task.title
}

internal fun taskPlace(item: TaskItem): String? = when (item) {
    is TaskItem.Page -> item.task.pageTitle.takeIf { it.isNotBlank() && it != item.task.text }
    is TaskItem.Own -> item.task.list.ifBlank { null }
}

internal fun taskTime(item: TaskItem): LocalTime? = when (item) {
    is TaskItem.Page -> item.task.remindAt?.let { runCatching { LocalTime.parse(it) }.getOrNull() }
    is TaskItem.Own -> item.task.time?.let { runCatching { LocalTime.parse(it) }.getOrNull() }
}

@Composable
fun DayItemRow(workspace: Workspace, navigator: Navigator, item: DayItem) {
    val colors = LocalBasaColors.current
    var editingEvent by remember { mutableStateOf<CalendarEvent?>(null) }
    var editingTodo by remember { mutableStateOf<FfiTodo?>(null) }
    var moving by remember { mutableStateOf(false) }
    when (item) {
        is DayItem.Event -> {
            val store = workspace.calendar
            val original = store.original(item.id)
            val title = item.title.ifBlank { stringResource(R.string.tasks_calendar_no_title) }
            val detail = original?.location?.takeIf { it.isNotBlank() }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .combinedClickable(
                        onClickLabel = stringResource(R.string.tasks_calendar_event),
                        onClick = {
                            val current = store.original(item.id)
                            if (current != null) {
                                editingEvent = current
                            } else {
                                workspace.notice(workspace.application.getString(R.string.tasks_event_stale))
                                workspace.calendar.resume()
                            }
                        },
                        onLongClick = { if (original?.editable == true) moving = true },
                    )
                    .padding(vertical = Space.row),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.width(48.dp), contentAlignment = Alignment.Center) {
                    Box(
                        Modifier
                            .width(4.dp)
                            .heightIn(min = 28.dp, max = 40.dp)
                            .background(eventColor(workspace, item), RoundedCornerShape(2.dp))
                            .semantics { contentDescription = item.calendar },
                    )
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                    Text(
                        text = title,
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.ink,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (detail != null) {
                        Text(
                            text = detail,
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                Spacer(Modifier.width(Space.inline))
                Text(
                    text = if (item.allDay) stringResource(R.string.tasks_calendar_all_day)
                    else formatTimeShort(item.start.atZone(ZoneId.systemDefault()).toLocalTime()),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
            if (moving && original != null) {
                MoveItemSheet(workspace, item, onClose = { moving = false })
            }
            editingEvent?.let { event ->
                EventEditor(
                    workspace = workspace,
                    original = event,
                    initial = draftFromEvent(event),
                    onClose = { editingEvent = null },
                )
            }
        }
        is DayItem.Page -> {
            val page = workspace.page(item.pageId)
            val title = item.title.ifBlank { stringResource(R.string.tasks_calendar_untitled) }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .combinedClickable(
                        onClickLabel = stringResource(R.string.tasks_calendar_page),
                        onClick = { navigator.open(item.pageId) },
                        onLongClick = { moving = true },
                    )
                    .padding(vertical = Space.row),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.width(48.dp), contentAlignment = Alignment.Center) {
                    if (page != null) {
                        PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
                    } else {
                        PageMark(icon = null, kind = uniffi.basa_ffi.FfiPageKind.PAGE, isFolder = false)
                    }
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                    Text(
                        text = title,
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.ink,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (item.first != item.last) {
                        val locale = Locale.getDefault()
                        val pattern = stringResource(R.string.tasks_date_pattern_month_day)
                        val formatter = DateTimeFormatter.ofPattern(pattern, locale)
                        Text(
                            text = "${item.first.format(formatter)} – ${item.last.format(formatter)}",
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                            maxLines = 1,
                        )
                    }
                }
            }
            if (moving) DatedPageSheet(workspace, item, onClose = { moving = false })
        }
        is DayItem.Task -> {
            val title = taskTitle(item.item).ifBlank { stringResource(R.string.tasks_untitled) }
            val place = taskPlace(item.item)
            val time = taskTime(item.item)?.let { formatTimeShort(it) }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TaskCheck(workspace, item.item)
                Row(
                    modifier = Modifier
                        .weight(1f)
                        .combinedClickable(
                            onClickLabel = stringResource(R.string.tasks_calendar_task),
                            onClick = {
                                when (val task = item.item) {
                                    is TaskItem.Page -> navigator.open(task.task)
                                    is TaskItem.Own -> editingTodo = task.task
                                }
                            },
                            onLongClick = { moving = true },
                        )
                        .padding(vertical = Space.row),
                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                        Text(
                            text = title,
                            style = MaterialTheme.typography.bodyLarge,
                            color = colors.ink,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (place != null) {
                            Text(
                                text = place,
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.secondary,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                    if (time != null) {
                        Text(
                            text = time,
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                    }
                }
            }
            if (moving) MoveItemSheet(workspace, item, onClose = { moving = false })
            editingTodo?.let { todo ->
                TodoEditor(workspace, navigator, original = todo, isNew = false, onClose = { editingTodo = null })
            }
        }
    }
}

@Composable
private fun MoveItemSheet(workspace: Workspace, item: DayItem, onClose: () -> Unit) {
    val store = workspace.calendar
    val scope = rememberCoroutineScope()
    val locale = Locale.getDefault()
    val zone = ZoneId.systemDefault()
    val request = remember(item, store.generation) {
        val eventZone = if (item is DayItem.Event) {
            store.original(item.id)?.let { draftZone(draftFromEvent(it)) } ?: zone
        } else {
            zone
        }
        moveRequest(item, eventZone)
    }
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    val onPick: (DatePick) -> Unit = onPick@{ pick ->
        if (busy) return@onPick
        busy = true
        failure = null
        scope.launch {
            try {
                when (item) {
                    is DayItem.Page -> Unit
                    is DayItem.Event -> {
                        val original = store.original(item.id) ?: throw CalendarException(CalendarFailure.Changed)
                        val eventZone = draftZone(draftFromEvent(original))
                        val draft = moveEventDraft(original, pick, eventZone)
                            ?: throw CalendarException(CalendarFailure.Changed)
                        store.save(original, draft)
                    }

                    is DayItem.Task -> {
                        workspace.taskActions.move(item.item, pick.day, pick.time)
                    }
                }
                onClose()
            } catch (error: CancellationException) {
                throw error
            } catch (error: CalendarException) {
                failure = workspace.application.getString(error.failure.messageRes)
            } catch (error: Throwable) {
                failure = workspace.message(error)
            } finally {
                busy = false
            }
        }
    }
    BasaSheet(onClose = onClose, locked = busy) {
        // The picker brings a card's padding of its own; this makes up the screen margin around it.
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .imePadding()
                .padding(start = Space.screen - Space.card, end = Space.screen - Space.card, bottom = Space.end - Space.card),
        ) {
            failure?.let {
                Text(
                    text = it,
                    modifier = Modifier.padding(horizontal = Space.card),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.error,
                )
            }
            DatePicker(workspace, request, onPick, onCancel = { if (!busy) onClose() })
        }
    }
}

private fun moveRequest(item: DayItem, zone: ZoneId): DateRequest = when (item) {
    is DayItem.Event -> {
        if (item.allDay) {
            DateRequest(
                slot = DateSlot.Start,
                day = utcDate(item.start.toEpochMilli()).toString(),
                time = null,
                anchorDay = null,
                anchorTime = null,
                reminderMs = null,
                zone = zone,
            )
        } else {
            val local = item.start.atZone(zone).toLocalDateTime()
            DateRequest(
                slot = DateSlot.Start,
                day = local.toLocalDate().toString(),
                time = "%02d:%02d".format(local.hour, local.minute),
                anchorDay = null,
                anchorTime = null,
                reminderMs = null,
                zone = zone,
            )
        }
    }
    is DayItem.Page -> DateRequest(
        slot = DateSlot.Property,
        day = item.first.toString(),
        time = null,
        anchorDay = null,
        anchorTime = null,
        reminderMs = null,
        zone = zone,
    )
    is DayItem.Task -> {
        val due = when (val task = item.item) {
            is TaskItem.Page -> task.task.due
            is TaskItem.Own -> task.task.due
        }
        val time = when (val task = item.item) {
            is TaskItem.Page -> task.task.remindAt
            is TaskItem.Own -> task.task.time
        }
        DateRequest(
            slot = DateSlot.Due,
            day = due,
            time = time,
            anchorDay = null,
            anchorTime = null,
            reminderMs = null,
            zone = zone,
        )
    }
}
