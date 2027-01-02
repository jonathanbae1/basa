package dev.basa.android.calendar

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.tasks.TaskFilter
import dev.basa.android.tasks.TaskItem
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal data class TimedBlock(
    val event: DayItem.Event,
    val lane: Int,
    val lanes: Int,
    val cluster: Int,
    val startMinutes: Float,
    val endMinutes: Float,
)

internal fun layoutTimed(
    events: List<DayItem.Event>,
    day: LocalDate,
    zone: ZoneId,
): Pair<List<TimedBlock>, List<List<DayItem.Event>>> {
    val dayStart = day.atStartOfDay(zone).toInstant().toEpochMilli()
    val dayEnd = day.plusDays(1).atStartOfDay(zone).toInstant().toEpochMilli()
    fun wallMinutes(ms: Long): Float {
        val time = Instant.ofEpochMilli(ms).atZone(zone).toLocalTime()
        return time.hour * 60f + time.minute + time.second / 60f
    }
    val intervals = events.mapIndexedNotNull { index, event ->
        val eventStart = event.start.toEpochMilli()
        val eventEnd = maxOf(event.end.toEpochMilli(), eventStart)
        if (eventStart >= dayEnd) return@mapIndexedNotNull null
        if (eventStart < dayStart && eventEnd <= dayStart) return@mapIndexedNotNull null
        val startMinutes = (if (eventStart <= dayStart) 0f else wallMinutes(eventStart)).coerceIn(0f, 24f * 60f)
        val rawEndMinutes = if (eventEnd >= dayEnd) 24f * 60f else wallMinutes(eventEnd)
        val minEnd = minOf(startMinutes + 30f, 24f * 60f)
        val endMinutes = maxOf(rawEndMinutes, minEnd).coerceAtMost(24f * 60f)
        Triple(index, event, startMinutes to endMinutes)
    }.sortedWith(compareBy<Triple<Int, DayItem.Event, Pair<Float, Float>>> { it.third.first }.thenBy { it.third.second }.thenBy { it.first })

    val blocks = ArrayList<TimedBlock>()
    val clusters = ArrayList<List<DayItem.Event>>()
    var index = 0
    while (index < intervals.size) {
        val clusterStart = index
        var clusterEnd = intervals[index].third.second
        index++
        while (index < intervals.size && intervals[index].third.first < clusterEnd) {
            clusterEnd = maxOf(clusterEnd, intervals[index].third.second)
            index++
        }
        val clusterItems = intervals.subList(clusterStart, index)
        val laneEnds = ArrayList<Float>()
        val placed = ArrayList<Triple<DayItem.Event, Int, Pair<Float, Float>>>()
        for (item in clusterItems) {
            val start = item.third.first
            var lane = laneEnds.indexOfFirst { it <= start }
            if (lane < 0) {
                lane = laneEnds.size
                laneEnds.add(item.third.second)
            } else {
                laneEnds[lane] = maxOf(laneEnds[lane], item.third.second)
            }
            placed.add(Triple(item.second, lane, item.third))
        }
        val clusterIndex = clusters.size
        clusters.add(clusterItems.map { it.second })
        for (item in placed) {
            blocks.add(TimedBlock(item.first, item.second, laneEnds.size, clusterIndex, item.third.first, item.third.second))
        }
    }
    return blocks to clusters
}

internal fun resolveMovedWall(
    original: Instant,
    dayDelta: Int,
    minuteDelta: Int,
    zone: ZoneId,
): Instant? {
    val local = LocalDateTime.ofInstant(original, zone).plusDays(dayDelta.toLong()).plusMinutes(minuteDelta.toLong())
    val offsets = zone.rules.getValidOffsets(local)
    if (offsets.isEmpty() || offsets.size > 1) return null
    return local.atOffset(offsets.first()).toInstant()
}

@Composable
internal fun Timeline(
    workspace: Workspace,
    navigator: Navigator,
    days: List<LocalDate>,
    agenda: Agenda,
    hideTasks: Boolean,
    onEditEvent: (CalendarEvent) -> Unit,
    onSlotCreate: (LocalDate, LocalTime) -> Unit,
    onSlotTask: (LocalDate, LocalTime) -> Unit,
) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val store = workspace.calendar
    val zone = ZoneId.systemDefault()
    val locale = Locale.getDefault()
    val density = LocalDensity.current
    val halfHour = 32.dp
    val hourHeight = 64.dp
    val totalHeight = hourHeight * 24
    val gutter = 44.dp
    val today = LocalDate.now()
    val timeFormatter = remember(locale) { DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale) }
    val dayPattern = stringResource(R.string.tasks_date_pattern_month_day)
    val dayFormatter = remember(locale, dayPattern) { DateTimeFormatter.ofPattern(dayPattern, locale) }

    var slotTap by remember { mutableStateOf<Pair<LocalDate, LocalTime>?>(null) }
    var overflow by remember { mutableStateOf<List<DayItem.Event>?>(null) }
    var dragPreview by remember { mutableStateOf<String?>(null) }
    var refreshKey by remember { mutableStateOf(0) }

    val nowMinute by produceState(initialValue = LocalTime.now()) {
        while (true) {
            val now = LocalTime.now()
            value = now
            val wait = 60_000L - (now.second * 1000L + now.nano / 1_000_000L)
            delay(wait.coerceAtLeast(1_000L))
        }
    }

    fun visible(day: LocalDate): List<DayItem> {
        val items = agenda.items(day)
        return if (hideTasks) items.filterNot { it is DayItem.Task } else items
    }

    val stripDays = remember(agenda, days, hideTasks, refreshKey) {
        days.mapNotNull { day ->
            val items = visible(day).filter {
                it is DayItem.Page || it is DayItem.Task || (it is DayItem.Event && it.allDay)
            }
            if (items.isEmpty()) null else day to items
        }
    }

    fun dayLabel(day: LocalDate): String =
        day.format(if (day.year == today.year) dayFormatter else DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale))

    fun commitMove(original: CalendarEvent, targetStart: Instant) {
        val duration = (original.end.toEpochMilli() - original.start.toEpochMilli()).coerceAtLeast(60_000L)
        val draft = draftFromEvent(original).copy(
            start = targetStart,
            end = Instant.ofEpochMilli(targetStart.toEpochMilli() + duration),
            wallIssue = null,
        )
        scope.launch {
            try {
                store.save(original, draft)
            } catch (error: CancellationException) {
                throw error
            } catch (error: CalendarException) {
                workspace.notice(workspace.application.getString(R.string.tasks_calendar_move_failed))
            } catch (error: Throwable) {
                workspace.notice(workspace.message(error))
            }
        }
    }

    fun commitResize(original: CalendarEvent, targetEnd: Instant) {
        if (targetEnd <= original.start) return
        val draft = draftFromEvent(original).copy(end = targetEnd, wallIssue = null)
        scope.launch {
            try {
                store.save(original, draft)
            } catch (error: CancellationException) {
                throw error
            } catch (error: CalendarException) {
                workspace.notice(workspace.application.getString(R.string.tasks_calendar_move_failed))
            } catch (error: Throwable) {
                workspace.notice(workspace.message(error))
            }
        }
    }

    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.group)) {
        if (stripDays.isNotEmpty()) {
            Column(
                Modifier.fillMaxWidth().surfaceCard().padding(start = Space.card, end = Space.card, top = Space.card),
                verticalArrangement = Arrangement.spacedBy(Space.line),
            ) {
                Text(
                    text = stringResource(R.string.tasks_calendar_all_day),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                for ((day, items) in stripDays) {
                    if (days.size > 1) {
                        Text(
                            text = dayLabel(day),
                            style = MaterialTheme.typography.titleSmall,
                            color = colors.ink,
                        )
                    }
                    for (item in items) {
                        DayItemRow(workspace, navigator, item)
                    }
                }
            }
        }

        Row(Modifier.fillMaxWidth().height(totalHeight)) {
            Column(Modifier.width(gutter)) {
                for (hour in 0 until 24) {
                    Box(Modifier.fillMaxWidth().height(hourHeight)) {
                        Text(
                            text = "%02d:00".format(hour),
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.muted,
                            // Centred on the hour's line.
                            modifier = Modifier.graphicsLayer { translationY = -size.height / 2f },
                        )
                    }
                }
            }
            BoxWithConstraints(Modifier.weight(1f).fillMaxHeight()) {
                val gridWidth = maxWidth
                val colWidth = gridWidth / days.size
                val colWidthPx = with(density) { colWidth.toPx() }
                val halfHourPx = with(density) { halfHour.toPx() }
                val hourPx = with(density) { hourHeight.toPx() }

                fun slotAt(offset: Offset): Pair<LocalDate, LocalTime>? {
                    if (colWidthPx <= 0f) return null
                    val column = (offset.x / colWidthPx).toInt().coerceIn(0, days.lastIndex)
                    val slot = (offset.y / halfHourPx).toInt().coerceIn(0, 47)
                    return days[column] to LocalTime.of(slot / 2, (slot % 2) * 30)
                }

                Box(
                    Modifier
                        .fillMaxSize()
                        .pointerInput(days) {
                            detectTapGestures { offset ->
                                slotAt(offset)?.let { slotTap = it }
                            }
                        },
                ) {
                    Canvas(Modifier.fillMaxSize()) {
                        val dayCount = days.size
                        val hairline = 0.5.dp.toPx()
                        val halfHourLine = colors.line.copy(alpha = colors.line.alpha / 2f)
                        for (i in 0..48) {
                            val y = i * size.height / 48f
                            drawLine(
                                color = if (i % 2 == 0) colors.line else halfHourLine,
                                start = Offset(0f, y),
                                end = Offset(size.width, y),
                                strokeWidth = hairline,
                            )
                        }
                        if (dayCount > 1) {
                            for (i in 1 until dayCount) {
                                val x = size.width * i / dayCount
                                drawLine(
                                    color = colors.line,
                                    start = Offset(x, 0f),
                                    end = Offset(x, size.height),
                                    strokeWidth = hairline,
                                )
                            }
                        }
                    }

                    if (today in days) {
                        val todayIndex = days.indexOf(today)
                        val minute = nowMinute.hour * 60 + nowMinute.minute
                        val y = halfHour * (minute / 30f)
                        Box(
                            Modifier
                                .offset(x = colWidth * todayIndex, y = y)
                                .width(colWidth)
                                .height(2.dp)
                                .background(colors.danger),
                        )
                    }

                    for ((dayIndex, day) in days.withIndex()) {
                        val timed = visible(day).filterIsInstance<DayItem.Event>().filter { !it.allDay }
                        val (blocks, clusters) = remember(timed, day, zone) { layoutTimed(timed, day, zone) }
                        val maxVisibleLanes = 2
                        for (block in blocks) {
                            val visibleLanes = if (block.lanes > maxVisibleLanes) 3 else block.lanes.coerceAtLeast(1)
                            if (block.lanes > maxVisibleLanes && block.lane >= maxVisibleLanes) continue
                            val laneWidth = colWidth / visibleLanes
                            val height = (halfHour * ((block.endMinutes - block.startMinutes) / 30f))
                                .coerceAtLeast(22.dp)
                                .coerceAtMost(totalHeight)
                            val top = (halfHour * (block.startMinutes / 30f))
                                .coerceIn(0.dp, totalHeight - height)
                            val original = store.original(block.event.id)
                            val rgb = if (original != null) {
                                Color(0xFF000000L or (store.colorOf(original.calendarID).toLong() and 0xFFFFFFL))
                            } else {
                                colors.accent
                            }
                            val title = block.event.title.ifBlank { stringResource(R.string.tasks_calendar_no_title) }
                            val timeText = block.event.start.atZone(zone).toLocalTime().format(timeFormatter)
                            val description = stringResource(R.string.tasks_calendar_event) + " " + title + ", " + timeText
                            val endsLabel = stringResource(R.string.tasks_event_ends)

                            Box(
                                modifier = Modifier
                                    .offset(x = colWidth * dayIndex + laneWidth * block.lane, y = top)
                                    .width(laneWidth - Space.line)
                                    .height(height)
                                    .background(colors.elevated, RoundedCornerShape(6.dp))
                                    .semantics { contentDescription = description }
                                    .pointerInput(block.event.id, original?.editable, days, colWidthPx, halfHourPx) {
                                        if (original?.editable != true) return@pointerInput
                                        var totalX = 0f
                                        var totalY = 0f
                                        detectDragGesturesAfterLongPress(
                                            onDragStart = {
                                                totalX = 0f
                                                totalY = 0f
                                            },
                                            onDrag = { change, amount ->
                                                change.consume()
                                                totalX += amount.x
                                                totalY += amount.y
                                                val dd = (totalX / colWidthPx).toInt()
                                                val dm = ((totalY / halfHourPx) * 30f).roundToInt()
                                                val targetDay = day.plusDays(dd.toLong())
                                                val targetTime = block.event.start.atZone(zone).toLocalTime().plusMinutes(dm.toLong())
                                                dragPreview = dayLabel(targetDay) + " " + targetTime.format(timeFormatter)
                                            },
                                            onDragEnd = {
                                                val dd = (totalX / colWidthPx).toInt()
                                                val dm = ((totalY / halfHourPx) * 30f).roundToInt()
                                                dragPreview = null
                                                if (dd != 0 || dm != 0) {
                                                    val target = resolveMovedWall(original.start, dd, dm, zone)
                                                    if (target != null) {
                                                        commitMove(original, target)
                                                    } else {
                                                        workspace.notice(workspace.application.getString(R.string.tasks_calendar_move_failed))
                                                    }
                                                    refreshKey++
                                                }
                                            },
                                            onDragCancel = { dragPreview = null },
                                        )
                                    }
                                    .clickable(onClickLabel = stringResource(R.string.tasks_calendar_event)) {
                                        if (original != null) onEditEvent(original)
                                        else workspace.notice(workspace.application.getString(R.string.tasks_event_stale))
                                    },
                            ) {
                                Row(Modifier.fillMaxSize()) {
                                    Box(
                                        Modifier
                                            .width(4.dp)
                                            .fillMaxHeight()
                                            .background(rgb, RoundedCornerShape(topStart = 6.dp, bottomStart = 6.dp)),
                                    )
                                    Text(
                                        text = title,
                                        style = MaterialTheme.typography.labelSmall,
                                        color = colors.ink,
                                        maxLines = 2,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.padding(Space.line),
                                    )
                                }
                                if (original != null && original.editable && original.end > original.start && height >= 28.dp) {
                                    Box(
                                        modifier = Modifier
                                            .align(Alignment.BottomCenter)
                                            .fillMaxWidth()
                                            .height(14.dp)
                                            .pointerInput(block.event.id, original) {
                                                var totalY = 0f
                                                detectDragGestures(
                                                    onDragStart = { totalY = 0f },
                                                    onDrag = { change, amount ->
                                                        change.consume()
                                                        totalY += amount.y
                                                        val dm = ((totalY / halfHourPx) * 30f).roundToInt()
                                                        val targetEnd = resolveMovedWall(original.end, 0, dm, zone)
                                                        if (targetEnd != null && targetEnd > original.start) {
                                                            dragPreview = endsLabel + " " + targetEnd.atZone(zone).toLocalTime().format(timeFormatter)
                                                        }
                                                    },
                                                    onDragEnd = {
                                                        val dm = ((totalY / halfHourPx) * 30f).roundToInt()
                                                        dragPreview = null
                                                        val targetEnd = resolveMovedWall(original.end, 0, dm, zone)
                                                        if (dm != 0 && targetEnd != null && targetEnd > original.start) {
                                                            commitResize(original, targetEnd)
                                                        } else if (dm != 0) {
                                                            workspace.notice(workspace.application.getString(R.string.tasks_event_end_after_start))
                                                        }
                                                        refreshKey++
                                                    },
                                                    onDragCancel = { dragPreview = null },
                                                )
                                            }
                                            .background(colors.accent.copy(alpha = 0.18f), RoundedCornerShape(bottomStart = 6.dp, bottomEnd = 6.dp)),
                                    )
                                }
                            }
                        }
                        for ((clusterIndex, clusterEvents) in clusters.withIndex()) {
                            val blocksIn = blocks.filter { it.cluster == clusterIndex }
                            if ((blocksIn.maxOfOrNull { it.lanes } ?: 1) <= maxVisibleLanes) continue
                            val hiddenCount = blocksIn.count { it.lane >= maxVisibleLanes }
                            if (hiddenCount == 0) continue
                            val firstHidden = blocksIn.filter { it.lane >= maxVisibleLanes }.minByOrNull { it.startMinutes } ?: continue
                            val sparseLanes = 3
                            val laneWidth = colWidth / sparseLanes
                            val top = (halfHour * (firstHidden.startMinutes / 30f)).coerceAtLeast(0.dp)
                            val label = stringResource(R.string.tasks_calendar_more_count, hiddenCount)
                            Surface(
                                modifier = Modifier
                                    .offset(x = colWidth * dayIndex + laneWidth * maxVisibleLanes, y = top)
                                    .width(laneWidth - Space.line)
                                    .heightIn(min = 24.dp)
                                    .clickable { overflow = clusterEvents },
                                shape = RoundedCornerShape(6.dp),
                                color = colors.sidebar,
                                tonalElevation = 0.dp,
                            ) {
                                Text(
                                    text = label,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = colors.ink,
                                    maxLines = 1,
                                    modifier = Modifier.padding(Space.line),
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    dragPreview?.let { preview ->
        Popup(alignment = Alignment.TopCenter, properties = PopupProperties(focusable = false)) {
            Surface(shape = RoundedCornerShape(10.dp), color = colors.ink, tonalElevation = 4.dp) {
                Text(
                    text = stringResource(R.string.tasks_calendar_drag_preview, preview),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.canvas,
                    modifier = Modifier.padding(horizontal = Space.row, vertical = Space.heading),
                )
            }
        }
    }

    slotTap?.let { (day, time) ->
        val timeText = time.format(timeFormatter)
        val dayText = day.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale))
        val canAddEvent = store.connected && store.failure == null && store.calendars.any { it.editable }
        AlertDialog(
            onDismissRequest = { slotTap = null },
            title = { Text(day.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.FULL).withLocale(locale))) },
            text = { Text(stringResource(R.string.tasks_calendar_empty_slot_hint) + " · " + dayText + " " + timeText) },
            confirmButton = {
                TextButton(
                    enabled = canAddEvent,
                    onClick = {
                        slotTap = null
                        onSlotCreate(day, time)
                    },
                ) {
                    Text(stringResource(R.string.tasks_calendar_new_event))
                }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = {
                        slotTap = null
                        onSlotTask(day, time)
                    }) {
                        Text(stringResource(R.string.tasks_calendar_new_task))
                    }
                    TextButton(onClick = { slotTap = null }) {
                        Text(stringResource(R.string.foundation_cancel))
                    }
                }
            },
        )
    }

    overflow?.let { events ->
        AlertDialog(
            onDismissRequest = { overflow = null },
            title = { Text(stringResource(R.string.tasks_calendar_overflow_title)) },
            text = {
                Column(
                    Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                ) {
                    for (event in events) {
                        DayItemRow(workspace, navigator, event)
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { overflow = null }) {
                    Text(stringResource(R.string.foundation_close))
                }
            },
        )
    }
}
