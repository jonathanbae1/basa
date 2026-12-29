package dev.basa.android.calendar

import android.content.res.Configuration
import android.provider.CalendarContract
import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.ripple
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.dates.MonthGrid
import dev.basa.android.shell.Navigator
import dev.basa.android.tasks.TaskFilter
import dev.basa.android.tasks.TodoEditor
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SegmentedControl
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import java.time.DayOfWeek
import java.time.Duration
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import java.time.temporal.WeekFields
import java.util.Locale
import kotlin.math.abs
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiTodo

private enum class CalendarMode(val titleRes: Int) {
    Month(R.string.tasks_calendar_month),
    Week(R.string.tasks_calendar_week),
    Day(R.string.tasks_calendar_day),
    Agenda(R.string.tasks_calendar_agenda),
}

private data class NewEventRequest(val day: LocalDate, val time: LocalTime?)

private data class TodoRequest(val todo: FfiTodo, val isNew: Boolean)

private fun visibleDays(
    mode: CalendarMode,
    selected: LocalDate,
    today: LocalDate,
    weekStart: DayOfWeek,
): List<LocalDate> = when (mode) {
    CalendarMode.Month -> {
        val monthStart = selected.withDayOfMonth(1)
        val offset = (monthStart.dayOfWeek.value - weekStart.value + 7) % 7
        val gridStart = monthStart.minusDays(offset.toLong())
        val monthEnd = selected.withDayOfMonth(selected.lengthOfMonth())
        val total = ChronoUnit.DAYS.between(gridStart, monthEnd) + 1
        val weeks = ((total + 6) / 7).toInt()
        (0 until weeks * 7).map { gridStart.plusDays(it.toLong()) }
    }
    CalendarMode.Week -> {
        val offset = (selected.dayOfWeek.value - weekStart.value + 7) % 7
        val start = selected.minusDays(offset.toLong())
        (0 until 7).map { start.plusDays(it.toLong()) }
    }
    CalendarMode.Day -> listOf(selected)
    CalendarMode.Agenda -> (0 until 60).map { today.plusDays(it.toLong()) }
}

/** The shown period, in its short form when the long one does not fit on one line. */
@Composable
private fun CalendarTitle(long: String, short: String, modifier: Modifier) {
    val style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.Bold)
    val measurer = rememberTextMeasurer()
    BoxWithConstraints(modifier) {
        val fits = measurer.measure(long, style, softWrap = false, maxLines = 1).size.width <= constraints.maxWidth
        Text(
            text = if (fits) long else short,
            style = style,
            color = LocalBasaColors.current.ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.semantics { heading() },
        )
    }
}

/** A header icon only as wide as its glyph, so glyphs sit one gap apart; its touch target overlaps the gaps. */
@Composable
private fun HeaderIcon(@DrawableRes icon: Int, label: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Box(
        modifier = modifier
            .size(width = 22.dp, height = 48.dp)
            .clickable(
                interactionSource = null,
                indication = ripple(bounded = false, radius = 24.dp),
                role = Role.Button,
                onClick = onClick,
            ),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(icon),
            contentDescription = label,
            tint = LocalBasaColors.current.ink,
            modifier = Modifier.size(22.dp),
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CalendarScreen(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val store = workspace.calendar
    val prefs = workspace.taskPrefs
    val scope = rememberCoroutineScope()
    val locale = Locale.getDefault()
    val configuration = LocalConfiguration.current
    val density = LocalDensity.current
    val largeText = configuration.fontScale >= 1.5f

    var today by remember { mutableStateOf(LocalDate.now()) }
    LaunchedEffect(Unit) {
        while (true) {
            val now = ZonedDateTime.now()
            val nextMidnight = now.toLocalDate().plusDays(1).atStartOfDay(now.zone)
            val wait = Duration.between(now, nextMidnight).toMillis().coerceAtLeast(1_000L)
            delay(wait)
            today = LocalDate.now()
        }
    }

    var selectedText by rememberSaveable { mutableStateOf((navigator.calendarDay ?: LocalDate.now()).toString()) }
    val selected = runCatching { LocalDate.parse(selectedText) }.getOrDefault(today)
    LaunchedEffect(navigator.calendarDay) {
        navigator.calendarDay?.let {
            selectedText = it.toString()
            navigator.calendarDay = null
        }
    }

    var modeName by rememberSaveable { mutableStateOf(prefs.getString(KEY_MODE, CalendarMode.Month.name) ?: CalendarMode.Month.name) }
    val mode = runCatching { CalendarMode.valueOf(modeName) }.getOrDefault(CalendarMode.Month)

    var hideTasks by rememberSaveable { mutableStateOf(prefs.getBoolean(KEY_HIDE_TASKS, false)) }

    val weekStart = WeekFields.of(locale).firstDayOfWeek
    val days = remember(mode, selected, today, weekStart) { visibleDays(mode, selected, today, weekStart) }
    val first = days.first()
    val endExclusive = days.last().plusDays(1)

    var agenda by remember(workspace) { mutableStateOf<Agenda?>(null) }
    var loading by remember { mutableStateOf(true) }
    var loadFailure by remember { mutableStateOf<String?>(null) }
    var reloadKey by remember { mutableStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    val zoneId = ZoneId.systemDefault().id
    val generation = workspace.generation
    val sharedGeneration = workspace.sharedGeneration
    val storeGeneration = store.generation
    val personal = workspace.personal

    LaunchedEffect(
        workspace, first, endExclusive, generation, sharedGeneration, storeGeneration,
        personal, reloadKey, zoneId, today,
    ) {
        loading = true
        try {
            val next = agenda(workspace, first, endExclusive)
            agenda = next
            loadFailure = null
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            if (agenda == null) loadFailure = workspace.message(error) else workspace.report(error)
        } finally {
            loading = false
        }
    }

    var eventRequest by remember { mutableStateOf<NewEventRequest?>(null) }
    var editingEvent by remember { mutableStateOf<CalendarEvent?>(null) }
    var todoRequest by remember { mutableStateOf<TodoRequest?>(null) }
    var showSources by remember { mutableStateOf(false) }
    var holdDay by remember { mutableStateOf<LocalDate?>(null) }
    var addMenu by remember { mutableStateOf(false) }
    var discardHold by remember { mutableStateOf(false) }

    fun refresh() {
        if (refreshing) return
        refreshing = true
        scope.launch {
            try {
                workspace.sync.synchronize()
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                workspace.notice(workspace.application.getString(R.string.tasks_calendar_refresh_failed))
            } finally {
                refreshing = false
                reloadKey++
            }
        }
    }

    fun startNewEvent(day: LocalDate, time: LocalTime? = null) {
        val targets = store.calendars.filter { it.editable }
        if (!store.connected || store.failure != null || targets.isEmpty()) return
        eventRequest = NewEventRequest(day, time)
    }

    fun startNewTask(day: LocalDate, time: LocalTime? = null) {
        scope.launch {
            try {
                val draft = workspace.taskActions.draft(
                    title = "",
                    day = day.toString(),
                    time = time?.let { "%02d:%02d".format(it.hour, it.minute) },
                    filter = TaskFilter(),
                )
                todoRequest = TodoRequest(draft, true)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    fun page(step: Int) {
        val next = when (mode) {
            CalendarMode.Month -> selected.plusMonths(step.toLong())
            CalendarMode.Week -> selected.plusWeeks(step.toLong())
            CalendarMode.Day -> selected.plusDays(step.toLong())
            CalendarMode.Agenda -> selected
        }
        selectedText = next.toString()
    }

    val canAddEvents = store.connected && store.failure == null && store.calendars.any { it.editable }
    val dayPattern = stringResource(R.string.tasks_date_pattern_full)
    val monthPattern = stringResource(R.string.tasks_date_pattern_month_year)
    val dayFormatter = remember(locale, dayPattern) { DateTimeFormatter.ofPattern(dayPattern, locale) }
    val monthYearFormatter = remember(locale, monthPattern) { DateTimeFormatter.ofPattern(monthPattern, locale) }
    val fullDateFormatter = remember(locale) { DateTimeFormatter.ofLocalizedDate(FormatStyle.FULL).withLocale(locale) }
    val shortMonthPattern = stringResource(R.string.tasks_date_pattern_month_year_short)
    val shortMonthFormatter = remember(locale, shortMonthPattern) { DateTimeFormatter.ofPattern(shortMonthPattern, locale) }
    val shortDateFormatter = remember(locale) { DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale) }

    if (agenda == null && loading) {
        Column(
            modifier = Modifier.fillMaxSize().canvasBackground(),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            CircularProgressIndicator()
            Spacer(Modifier.size(Space.group))
            Text(
                text = stringResource(R.string.tasks_calendar_loading),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
        }
    } else if (agenda == null && loadFailure != null) {
        FailureState(message = loadFailure!!, onRetry = { reloadKey++ })
    } else {
        val current = agenda!!
        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = { refresh() },
            modifier = Modifier.fillMaxSize().canvasBackground(),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(start = Space.screen, end = Space.screen, top = Space.heading, bottom = Space.end),
                verticalArrangement = Arrangement.spacedBy(Space.group),
            ) {
                val heading = when (mode) {
                    CalendarMode.Agenda -> today.format(monthYearFormatter)
                    CalendarMode.Day -> selected.format(fullDateFormatter)
                    else -> selected.format(monthYearFormatter)
                }
                val shortHeading = when (mode) {
                    CalendarMode.Agenda -> today.format(shortMonthFormatter)
                    CalendarMode.Day -> selected.format(shortDateFormatter)
                    else -> selected.format(shortMonthFormatter)
                }
                val controls: @Composable () -> Unit = {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(Space.inline),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (mode != CalendarMode.Agenda) {
                            HeaderIcon(
                                icon = R.drawable.library_ic_chevron_right,
                                label = stringResource(R.string.tasks_calendar_previous),
                                modifier = Modifier.rotate(180f),
                            ) { page(-1) }
                            Text(
                                text = stringResource(R.string.tasks_calendar_today),
                                style = MaterialTheme.typography.bodyMedium,
                                fontWeight = FontWeight.Medium,
                                color = colors.ink,
                                modifier = Modifier.clickable(role = Role.Button) { selectedText = today.toString() },
                            )
                            HeaderIcon(
                                icon = R.drawable.library_ic_chevron_right,
                                label = stringResource(R.string.tasks_calendar_next),
                            ) { page(1) }
                        }
                        Box {
                            HeaderIcon(
                                icon = R.drawable.foundation_ic_add,
                                label = stringResource(R.string.tasks_calendar_add),
                            ) { addMenu = true }
                            BasaDropdownMenu(expanded = addMenu, onDismissRequest = { addMenu = false }) {
                                val newDay = if (mode == CalendarMode.Agenda) today else selected
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.tasks_calendar_new_event)) },
                                    enabled = canAddEvents,
                                    onClick = {
                                        addMenu = false
                                        startNewEvent(newDay)
                                    },
                                )
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.tasks_calendar_new_task)) },
                                    onClick = {
                                        addMenu = false
                                        startNewTask(newDay)
                                    },
                                )
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            stringResource(
                                                if (newDay == today) R.string.tasks_calendar_open_daily else R.string.tasks_calendar_daily_note,
                                            ),
                                        )
                                    },
                                    onClick = {
                                        addMenu = false
                                        workspace.dailyNote(newDay.toString())
                                    },
                                )
                                HorizontalDivider()
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            stringResource(
                                                if (hideTasks) R.string.tasks_calendar_show_tasks else R.string.tasks_calendar_hide_tasks,
                                            ),
                                        )
                                    },
                                    onClick = {
                                        addMenu = false
                                        val next = !hideTasks
                                        hideTasks = next
                                        prefs.edit().putBoolean(KEY_HIDE_TASKS, next).apply()
                                    },
                                )
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.tasks_calendar_sources)) },
                                    onClick = {
                                        addMenu = false
                                        showSources = true
                                    },
                                )
                            }
                        }
                    }
                }
                if (configuration.fontScale < 1.3f) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(Space.inline),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        CalendarTitle(heading, shortHeading, Modifier.weight(1f))
                        controls()
                    }
                } else {
                    // Only large text puts the controls on a row of their own.
                    Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                        CalendarTitle(heading, shortHeading, Modifier.fillMaxWidth())
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) { controls() }
                    }
                }

                SegmentedControl(
                    options = CalendarMode.entries.map { stringResource(it.titleRes) },
                    selected = mode.ordinal,
                ) { index ->
                    val item = CalendarMode.entries[index]
                    modeName = item.name
                    prefs.edit().putString(KEY_MODE, item.name).apply()
                }

                CalendarConnectionCard(workspace)

                val visibleItems: (LocalDate) -> List<DayItem> = { day ->
                    val all = current.items(day)
                    if (hideTasks) all.filterNot { it is DayItem.Task } else all
                }

                val swipe = Modifier.pointerInput(mode, selected) {
                    var totalX = 0f
                    var totalY = 0f
                    detectDragGestures(
                        onDragStart = {
                            totalX = 0f
                            totalY = 0f
                        },
                        onDrag = { _, amount ->
                            totalX += amount.x
                            totalY += amount.y
                        },
                        onDragEnd = {
                            val threshold = 60.dp.toPx()
                            if (abs(totalX) > threshold && abs(totalX) > abs(totalY) * 1.6f) {
                                page(if (totalX < 0) 1 else -1)
                            }
                        },
                    )
                }

                val marks: @Composable (LocalDate) -> Unit = { day ->
                    val items = visibleItems(day)
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.line), verticalAlignment = Alignment.CenterVertically) {
                        for (item in items.take(3)) {
                            val color = when (item) {
                                is DayItem.Event -> eventColor(workspace, item)
                                is DayItem.Page -> colors.accent
                                is DayItem.Task -> colors.secondary
                            }
                            Box(Modifier.size(5.dp).background(color, CircleShape))
                        }
                    }
                }

                when (mode) {
                    CalendarMode.Month -> {
                        Box(swipe) {
                            MonthGrid(
                                days = days,
                                selected = selected,
                                today = today,
                                onSelect = { selectedText = it.toString() },
                                onHold = { holdDay = it },
                                marks = marks,
                            )
                            BasaDropdownMenu(
                                expanded = holdDay != null,
                                onDismissRequest = { holdDay = null },
                            ) {
                                val day = holdDay
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.tasks_calendar_new_event)) },
                                    enabled = canAddEvents,
                                    onClick = {
                                        holdDay = null
                                        if (day != null) {
                                            selectedText = day.toString()
                                            startNewEvent(day)
                                        }
                                    },
                                )
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.tasks_calendar_daily_note)) },
                                    onClick = {
                                        holdDay = null
                                        if (day != null) workspace.dailyNote(day.toString())
                                    },
                                )
                            }
                        }
                        DaySection(
                            workspace = workspace,
                            navigator = navigator,
                            day = selected,
                            items = visibleItems(selected),
                            dayFormatter = dayFormatter,
                            fullDateFormatter = fullDateFormatter,
                        )
                    }
                    CalendarMode.Week -> {
                        Box(swipe) {
                            MonthGrid(
                                days = days,
                                selected = selected,
                                today = today,
                                onSelect = { selectedText = it.toString() },
                                onHold = { holdDay = it },
                                marks = marks,
                            )
                            BasaDropdownMenu(
                                expanded = holdDay != null,
                                onDismissRequest = { holdDay = null },
                            ) {
                                val day = holdDay
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.tasks_calendar_new_event)) },
                                    enabled = canAddEvents,
                                    onClick = {
                                        holdDay = null
                                        if (day != null) {
                                            selectedText = day.toString()
                                            startNewEvent(day)
                                        }
                                    },
                                )
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.tasks_calendar_daily_note)) },
                                    onClick = {
                                        holdDay = null
                                        if (day != null) workspace.dailyNote(day.toString())
                                    },
                                )
                            }
                        }
                        val anyItems = days.any { visibleItems(it).isNotEmpty() }
                        if (!anyItems) {
                            Text(
                                text = stringResource(R.string.tasks_calendar_empty_week),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.secondary,
                            )
                        }
                        if (largeText) {
                            for (day in days) {
                                DaySection(
                                    workspace = workspace,
                                    navigator = navigator,
                                    day = day,
                                    items = visibleItems(day),
                                    dayFormatter = dayFormatter,
                                    fullDateFormatter = fullDateFormatter,
                                )
                            }
                        } else {
                            Timeline(
                                workspace = workspace,
                                navigator = navigator,
                                days = days,
                                agenda = current,
                                hideTasks = hideTasks,
                                onEditEvent = { editingEvent = it },
                                onSlotCreate = { day, time -> startNewEvent(day, time) },
                                onSlotTask = { day, time -> startNewTask(day, time) },
                            )
                        }
                    }
                    CalendarMode.Day -> {
                        if (largeText) {
                            DaySection(
                                workspace = workspace,
                                navigator = navigator,
                                day = selected,
                                items = visibleItems(selected),
                                dayFormatter = dayFormatter,
                                fullDateFormatter = fullDateFormatter,
                            )
                        } else {
                            Timeline(
                                workspace = workspace,
                                navigator = navigator,
                                days = days,
                                agenda = current,
                                hideTasks = hideTasks,
                                onEditEvent = { editingEvent = it },
                                onSlotCreate = { day, time -> startNewEvent(day, time) },
                                onSlotTask = { day, time -> startNewTask(day, time) },
                            )
                        }
                    }
                    CalendarMode.Agenda -> {
                        val busy = days.filter { visibleItems(it).isNotEmpty() }
                        if (busy.isEmpty()) {
                            ArtworkUnavailableView(
                                title = stringResource(R.string.tasks_calendar_empty_agenda),
                                symbol = ImageVector.vectorResource(R.drawable.foundation_ic_calendar),
                            )
                        } else {
                            for (day in busy) {
                                DaySection(
                                    workspace = workspace,
                                    navigator = navigator,
                                    day = day,
                                    items = visibleItems(day),
                                    dayFormatter = dayFormatter,
                                    fullDateFormatter = fullDateFormatter,
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    eventRequest?.let { request ->
        val zone = ZoneId.systemDefault()
        val initial = remember(request) {
            val preferred = store.preferredCalendar?.takeIf { id -> store.calendars.any { it.editable && it.id == id } }
                ?: store.calendars.firstOrNull { it.editable }?.id
            newEventDraft(request.day, request.time, zone, preferred ?: "")
        }
        EventEditor(
            workspace = workspace,
            original = null,
            initial = initial,
            onClose = { eventRequest = null },
        )
    }

    editingEvent?.let { event ->
        EventEditor(
            workspace = workspace,
            original = event,
            initial = draftFromEvent(event),
            onClose = { editingEvent = null },
        )
    }

    todoRequest?.let { request ->
        TodoEditor(
            workspace = workspace,
            navigator = navigator,
            original = request.todo,
            isNew = request.isNew,
            onClose = { todoRequest = null },
        )
    }

    if (showSources) {
        BasaSheet(onClose = { showSources = false }) { close ->
            SheetHeader(
                title = stringResource(R.string.tasks_calendar_sources),
                closeLabel = stringResource(R.string.tasks_event_close),
                onClose = close,
            )
            CalendarSourceRows(workspace)
        }
    }
}

@Composable
private fun DaySection(
    workspace: Workspace,
    navigator: Navigator,
    day: LocalDate,
    items: List<DayItem>,
    dayFormatter: DateTimeFormatter,
    fullDateFormatter: DateTimeFormatter,
) {
    val colors = LocalBasaColors.current
    // With the parent's group gap this puts a section gap above the heading.
    Column(Modifier.fillMaxWidth().padding(top = Space.section - Space.group)) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(Space.inline),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = day.format(dayFormatter),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
                modifier = Modifier.weight(1f).semantics {
                    heading()
                    contentDescription = day.format(fullDateFormatter)
                },
            )
            // Plain text, so its 48 dp touch target adds no space around the heading row.
            Text(
                text = stringResource(R.string.tasks_calendar_daily_note),
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.Medium,
                color = colors.accent,
                modifier = Modifier.clickable(role = Role.Button) { workspace.dailyNote(day.toString()) },
            )
        }
        if (items.isEmpty()) {
            Text(
                text = stringResource(R.string.tasks_calendar_empty_day),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
                modifier = Modifier.padding(top = Space.heading),
            )
        }
        for (item in items) {
            DayItemRow(workspace, navigator, item)
        }
    }
}

private const val KEY_MODE = "calendar.mode"
private const val KEY_HIDE_TASKS = "calendar.hide_tasks"
