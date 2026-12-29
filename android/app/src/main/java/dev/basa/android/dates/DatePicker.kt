package dev.basa.android.dates

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import java.time.LocalDate
import java.time.LocalTime
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiQuickDue

private val TIME_CHIPS = listOf(
    R.string.tasks_date_time_0900 to "09:00",
    R.string.tasks_date_time_1300 to "13:00",
    R.string.tasks_date_time_1800 to "18:00",
)
private val DURATION_CHIPS = listOf(30, 60, 90, 120)

/**
 * Picks a day and, where the slot has one, a time. With [header] it is a whole sheet: close and confirm sit in the
 * sheet's bar and the rest scrolls. Without, it is a block inside a form or sheet that has its own.
 */
@OptIn(ExperimentalLayoutApi::class, ExperimentalFoundationApi::class)
@Composable
fun DatePicker(
    workspace: Workspace,
    request: DateRequest,
    onPick: (DatePick) -> Unit,
    onCancel: () -> Unit,
    header: Boolean = false,
    note: String? = null,
) {
    val locale = LocalConfiguration.current.locales[0] ?: Locale.getDefault()
    val initial = remember(request) { initialDayTime(request) }
    val removable = request.slot in setOf(DateSlot.Due, DateSlot.PageDue, DateSlot.Reminder, DateSlot.Property)
    val hasTime = request.slot != DateSlot.Property
    val hasNoTimeChoice = request.slot == DateSlot.Due || request.slot == DateSlot.PageDue
    val keepsTime = request.slot == DateSlot.Due || request.slot == DateSlot.PageDue ||
        request.slot == DateSlot.Start || request.slot == DateSlot.End
    val scope = rememberCoroutineScope()

    var text by remember(request) { mutableStateOf("") }
    var selectedDay by remember(request) { mutableStateOf(initial.first) }
    var selectedTime by remember(request) { mutableStateOf(initial.second) }
    var durationMinutes by remember(request) { mutableIntStateOf(0) }
    var textResult by remember(request) { mutableStateOf<DatePick?>(null) }
    var textError by remember(request) { mutableStateOf(false) }
    var parsing by remember(request) { mutableStateOf(false) }
    var selectionResult by remember(request) { mutableStateOf<DatePick?>(null) }
    var selectionError by remember(request) { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }

    var minuteKey by remember { mutableLongStateOf(System.currentTimeMillis() / 60_000) }
    LaunchedEffect(Unit) {
        while (true) {
            val now = System.currentTimeMillis()
            val next = (now / 60_000 + 1) * 60_000 + 50
            delay((next - now).coerceAtLeast(200))
            minuteKey = System.currentTimeMillis() / 60_000
        }
    }

    val today = remember(minuteKey, request.zone) { LocalDate.now(request.zone) }
    val textBlank = text.isBlank()
    val parsedDay = parseDay(textResult?.day)
    val effectiveDay = if (textBlank) parseDay(selectedDay) else parsedDay
    val effectiveTime = if (textBlank) selectedTime else textResult?.time
    val effectiveDuration = if (textBlank) durationMinutes.takeIf { it > 0 } else null

    var month by remember(request) {
        mutableStateOf(YearMonth.from(parseDay(initial.first) ?: LocalDate.now(request.zone)))
    }

    LaunchedEffect(parsedDay, request) {
        if (parsedDay != null) month = YearMonth.from(parsedDay)
    }

    LaunchedEffect(text, request, minuteKey) {
        if (text.isBlank()) {
            parsing = false
            textResult = null
            textError = false
            return@LaunchedEffect
        }
        parsing = true
        val now = System.currentTimeMillis()
        val result = try {
            readPick(workspace, request, text, now)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            null
        }
        textResult = result
        textError = result == null
        parsing = false
    }

    LaunchedEffect(selectedDay, selectedTime, durationMinutes, request, minuteKey, textBlank) {
        if (!textBlank) return@LaunchedEffect
        val duration = durationMinutes.takeIf { it > 0 }
        if (duration == null && selectedDay == null) {
            selectionResult = null
            selectionError = false
            return@LaunchedEffect
        }
        val result = try {
            selectionPick(workspace, request, if (duration != null) null else selectedDay, selectedTime, duration)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            null
        }
        selectionResult = result
        selectionError = result == null
    }

    var allowedTimes by remember { mutableStateOf(TIME_CHIPS.map { it.second }.toSet()) }
    LaunchedEffect(effectiveDay, request, minuteKey) {
        val day = effectiveDay?.format(DateTimeFormatter.ISO_LOCAL_DATE)
        if (day == null || !hasTime) {
            allowedTimes = emptySet()
            return@LaunchedEffect
        }
        val allowed = mutableSetOf<String>()
        try {
            for ((_, time) in TIME_CHIPS) {
                if (timeChipAllowed(workspace, request, day, time, System.currentTimeMillis())) allowed.add(time)
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            allowed.clear()
        }
        allowedTimes = allowed
    }

    fun clearText() {
        text = ""
        textResult = null
        textError = false
        parsing = false
    }

    fun adoptTextTime() {
        if (text.isNotBlank()) {
            val result = textResult
            if (result != null && keepsTime) selectedTime = result.time
            clearText()
        }
    }

    fun adoptTextDay() {
        if (text.isNotBlank()) {
            val result = textResult
            if (result != null) selectedDay = result.day
            clearText()
        }
    }

    fun selectDay(date: LocalDate) {
        adoptTextTime()
        selectedDay = date.format(DateTimeFormatter.ISO_LOCAL_DATE)
        if (!hasTime) selectedTime = null
        durationMinutes = 0
    }

    fun selectTime(time: String?) {
        adoptTextDay()
        selectedTime = time
        durationMinutes = 0
    }

    fun selectDuration(minutes: Int) {
        if (text.isNotBlank()) {
            val result = textResult
            if (result != null && keepsTime) selectedTime = result.time
            clearText()
        }
        durationMinutes = minutes
    }

    fun commit() {
        if (busy) return
        busy = true
        scope.launch {
            try {
                val now = System.currentTimeMillis()
                val pick: DatePick?
                if (text.isNotBlank()) {
                    pick = try {
                        readPick(workspace, request, text, now)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                        null
                    }
                    if (pick == null) {
                        textError = true
                        parsing = false
                        return@launch
                    }
                } else {
                    val duration = durationMinutes.takeIf { it > 0 }
                    if (selectedDay == null && duration == null) {
                        if (removable) {
                            onPick(DatePick(null, null, null, null))
                            return@launch
                        }
                        selectionError = true
                        return@launch
                    }
                    pick = try {
                        selectionPick(
                            workspace,
                            request,
                            if (duration != null) null else selectedDay,
                            selectedTime,
                            duration,
                        )
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                        null
                    }
                    if (pick == null) {
                        selectionError = true
                        selectionResult = null
                        return@launch
                    }
                }
                onPick(pick)
            } finally {
                busy = false
            }
        }
    }

    val title = stringResource(
        when (request.slot) {
            DateSlot.Due -> R.string.tasks_date_due_title
            DateSlot.PageDue -> R.string.tasks_date_page_due_title
            DateSlot.Reminder -> R.string.tasks_date_reminder_title
            DateSlot.Start -> R.string.tasks_date_start_title
            DateSlot.End -> R.string.tasks_date_end_title
            DateSlot.Property -> R.string.tasks_date_property_title
        },
    )
    val previewText: String
    val previewIsError: Boolean
    val showParser = text.isNotBlank()
    when {
        showParser && parsing -> {
            previewText = stringResource(R.string.tasks_date_preview_loading)
            previewIsError = false
        }
        showParser && textError -> {
            previewText = stringResource(R.string.tasks_date_invalid)
            previewIsError = true
        }
        showParser && textResult != null -> {
            previewText = pickSummary(textResult!!, locale)
            previewIsError = false
        }
        !showParser && selectionError -> {
            previewText = stringResource(
                when (request.slot) {
                    DateSlot.Reminder -> R.string.tasks_date_reminder_need_future
                    DateSlot.End -> R.string.tasks_date_end_after_start
                    DateSlot.Property -> R.string.tasks_date_property_date_only
                    else -> R.string.tasks_date_invalid_time
                },
            )
            previewIsError = true
        }
        !showParser && selectionResult != null -> {
            previewText = pickSummary(selectionResult!!, locale)
            previewIsError = false
        }
        else -> {
            previewText = stringResource(R.string.tasks_date_preview_empty)
            previewIsError = false
        }
    }

    val colors = LocalBasaColors.current
    val side = if (header) Space.screen else Space.card
    val inset = Modifier.fillMaxWidth().padding(horizontal = side)
    // Text and icon buttons carry their own inset around the glyph.
    val buttons = Modifier.fillMaxWidth().padding(horizontal = side - Space.inline)
    Column(modifier = Modifier.fillMaxWidth()) {
        if (header) {
            SheetHeader(
                title = title,
                closeLabel = stringResource(R.string.tasks_date_cancel),
                onClose = onCancel,
                closeEnabled = !busy,
                confirm = stringResource(R.string.tasks_date_done),
                confirmEnabled = !busy,
                onConfirm = { commit() },
            )
        }
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .then(if (header) Modifier.verticalScroll(rememberScrollState()) else Modifier)
                // A sheet's bar brings the room above; inline, the block is one row of its card.
                .padding(top = if (header) 0.dp else Space.row, bottom = if (header) Space.end else Space.row),
            verticalArrangement = Arrangement.spacedBy(Space.heading),
        ) {
            if (!header) {
                Text(
                    text = title,
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                    modifier = inset,
                )
            }
            BasaTextField(
                value = text,
                onValueChange = { value ->
                    text = value
                    if (value.isNotBlank()) selectionError = false
                },
                modifier = inset,
                label = { Text(stringResource(R.string.tasks_date_field_label)) },
                placeholder = { Text(stringResource(R.string.tasks_date_field_hint)) },
                singleLine = true,
                enabled = !busy,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { commit() }),
            )
            Text(
                text = previewText,
                color = if (previewIsError) colors.danger else colors.secondary,
                style = MaterialTheme.typography.bodyMedium,
                modifier = inset.semantics { liveRegion = LiveRegionMode.Polite },
            )
            if (request.slot == DateSlot.Property) {
                Text(
                    text = stringResource(R.string.tasks_date_property_date_only),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    modifier = inset,
                )
            }
            if (note != null) {
                Text(text = note, style = MaterialTheme.typography.bodySmall, color = colors.secondary, modifier = inset)
            }
            // No spacing between the groups: the chips' own targets already part them.
            Column(modifier = inset) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.heading)) {
                    val tomorrow = today.plusDays(1)
                    val nextWeek = today.plusDays(7)
                    DateChip(stringResource(R.string.tasks_date_today), effectiveDay == today, !busy) { selectDay(today) }
                    DateChip(stringResource(R.string.tasks_date_tomorrow), effectiveDay == tomorrow, !busy) {
                        selectDay(tomorrow)
                    }
                    DateChip(stringResource(R.string.tasks_date_next_week), effectiveDay == nextWeek, !busy) {
                        selectDay(nextWeek)
                    }
                }
                if (hasTime) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.heading)) {
                        for ((labelRes, value) in TIME_CHIPS) {
                            val allowed = value in allowedTimes || value == effectiveTime
                            DateChip(
                                text = stringResource(labelRes),
                                selected = effectiveDuration == null && effectiveTime == value,
                                enabled = !busy && effectiveDay != null && (allowed || value == effectiveTime),
                            ) { selectTime(value) }
                        }
                        if (hasNoTimeChoice) {
                            DateChip(
                                text = stringResource(R.string.tasks_date_no_time),
                                selected = effectiveTime == null && effectiveDuration == null,
                                enabled = !busy,
                            ) { selectTime(null) }
                        }
                    }
                }
                if (request.slot == DateSlot.End && request.anchorTime != null) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.heading)) {
                        for (minutes in DURATION_CHIPS) {
                            DateChip(
                                text = stringResource(R.string.tasks_date_duration, minutes),
                                selected = effectiveDuration == minutes,
                                enabled = !busy,
                            ) { selectDuration(minutes) }
                        }
                    }
                }
            }
            Row(modifier = buttons, verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { month = month.minusMonths(1) }, enabled = !busy) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                        contentDescription = stringResource(R.string.tasks_date_previous_month),
                    )
                }
                Text(
                    text = month.format(DateTimeFormatter.ofPattern(stringResource(R.string.tasks_date_pattern_month_year), locale)),
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
                )
                IconButton(onClick = { month = month.plusMonths(1) }, enabled = !busy) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.library_ic_chevron_right),
                        contentDescription = stringResource(R.string.tasks_date_next_month),
                    )
                }
            }
            // Edge to edge: seven 48 dp days need the width, and each number already sits well inside its cell.
            MonthGrid(
                days = monthDays(month),
                selected = effectiveDay ?: today,
                today = today,
                onSelect = { selectDay(it) },
                onHold = null,
                marks = {},
            )
            if (removable || !header) {
                Row(modifier = buttons, horizontalArrangement = Arrangement.SpaceBetween) {
                    if (removable) {
                        TextButton(
                            onClick = { onPick(DatePick(null, null, null, null)) },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.tasks_date_remove), color = colors.danger)
                        }
                    } else {
                        TextButton(onClick = onCancel, enabled = !busy) {
                            Text(stringResource(R.string.tasks_date_cancel))
                        }
                    }
                    if (!header) {
                        Row {
                            if (removable) {
                                TextButton(onClick = onCancel, enabled = !busy) {
                                    Text(stringResource(R.string.tasks_date_cancel))
                                }
                            }
                            TextButton(onClick = { commit() }, enabled = !busy) {
                                Text(stringResource(R.string.tasks_date_done))
                            }
                        }
                    }
                }
            }
        }
    }
}

/** A quick choice in a capsule, tinted when chosen. The capsule is smaller than its 48 dp target. */
@Composable
fun DateChip(text: String, selected: Boolean, enabled: Boolean = true, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    Box(
        modifier = Modifier
            .heightIn(min = 48.dp)
            .alpha(if (enabled) 1f else 0.4f)
            .clip(CircleShape)
            .selectable(selected = selected, enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = text,
            style = MaterialTheme.typography.bodyMedium,
            color = if (selected) colors.accent else colors.ink,
            modifier = Modifier
                .background(
                    if (selected) colors.accent.copy(alpha = 0.16f) else colors.ink.copy(alpha = 0.065f),
                    CircleShape,
                )
                .padding(horizontal = Space.inline, vertical = Space.heading),
        )
    }
}

/** Locale-dependent labels for a date/time in the picker preview. */
@Composable
private fun pickSummary(pick: DatePick, locale: Locale): String {
    val pattern = stringResource(R.string.tasks_date_pattern_full)
    val day = parseDay(pick.day)?.format(DateTimeFormatter.ofPattern(pattern, locale))
    val time = pick.time?.let {
        runCatching { LocalTime.parse(it) }.getOrNull()
            ?.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale))
    }
    return when {
        pick.durationMinutes != null -> stringResource(R.string.tasks_date_duration, pick.durationMinutes)
        day != null && time != null -> stringResource(R.string.tasks_due_at_time, day, time)
        day != null -> day
        else -> ""
    }
}

private fun monthDays(month: YearMonth): List<LocalDate> {
    val first = month.atDay(1)
    val start = first.minusDays((first.dayOfWeek.value - 1).toLong())
    val last = month.atEndOfMonth()
    val end = last.plusDays((7 - last.dayOfWeek.value).toLong())
    val days = ArrayList<LocalDate>((end.toEpochDay() - start.toEpochDay() + 1).toInt())
    var day = start
    while (!day.isAfter(end)) {
        days.add(day)
        day = day.plusDays(1)
    }
    return days
}
