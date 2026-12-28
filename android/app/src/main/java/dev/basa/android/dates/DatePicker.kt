package dev.basa.android.dates

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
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

@OptIn(ExperimentalLayoutApi::class, ExperimentalFoundationApi::class)
@Composable
fun DatePicker(workspace: Workspace, request: DateRequest, onPick: (DatePick) -> Unit, onCancel: () -> Unit) {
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

    Column(
        modifier = Modifier.fillMaxWidth().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        OutlinedTextField(
            value = text,
            onValueChange = { value ->
                text = value
                if (value.isNotBlank()) selectionError = false
            },
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.tasks_date_field_label)) },
            placeholder = { Text(stringResource(R.string.tasks_date_field_hint)) },
            singleLine = true,
            enabled = !busy,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { commit() }),
        )
        Text(
            text = previewText,
            color = if (previewIsError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        )
        if (request.slot == DateSlot.Property) {
            Text(
                text = stringResource(R.string.tasks_date_property_date_only),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val tomorrow = today.plusDays(1)
            val nextWeek = today.plusDays(7)
            FilterChip(
                selected = effectiveDay == today,
                onClick = { selectDay(today) },
                label = { Text(stringResource(R.string.tasks_date_today)) },
                enabled = !busy,
            )
            FilterChip(
                selected = effectiveDay == tomorrow,
                onClick = { selectDay(tomorrow) },
                label = { Text(stringResource(R.string.tasks_date_tomorrow)) },
                enabled = !busy,
            )
            FilterChip(
                selected = effectiveDay == nextWeek,
                onClick = { selectDay(nextWeek) },
                label = { Text(stringResource(R.string.tasks_date_next_week)) },
                enabled = !busy,
            )
        }
        if (hasTime) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((labelRes, value) in TIME_CHIPS) {
                    val allowed = value in allowedTimes || value == effectiveTime
                    FilterChip(
                        selected = effectiveDuration == null && effectiveTime == value,
                        onClick = { selectTime(value) },
                        label = { Text(stringResource(labelRes)) },
                        enabled = !busy && effectiveDay != null && (allowed || value == effectiveTime),
                    )
                }
                if (hasNoTimeChoice) {
                    FilterChip(
                        selected = effectiveTime == null && effectiveDuration == null,
                        onClick = { selectTime(null) },
                        label = { Text(stringResource(R.string.tasks_date_no_time)) },
                        enabled = !busy,
                    )
                }
            }
        }
        if (request.slot == DateSlot.End && request.anchorTime != null) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (minutes in DURATION_CHIPS) {
                    FilterChip(
                        selected = effectiveDuration == minutes,
                        onClick = { selectDuration(minutes) },
                        label = { Text(stringResource(R.string.tasks_date_duration, minutes)) },
                        enabled = !busy,
                    )
                }
            }
        }
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            TextButton(onClick = { month = month.minusMonths(1) }, enabled = !busy) {
                Text(stringResource(R.string.tasks_date_previous_month))
            }
            Text(
                text = month.format(DateTimeFormatter.ofPattern(stringResource(R.string.tasks_date_pattern_month_year), locale)),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
            TextButton(onClick = { month = month.plusMonths(1) }, enabled = !busy) {
                Text(stringResource(R.string.tasks_date_next_month))
            }
        }
        MonthGrid(
            days = monthDays(month),
            selected = effectiveDay ?: today,
            today = today,
            onSelect = { selectDay(it) },
            onHold = null,
            marks = {},
        )
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            if (removable) {
                TextButton(
                    onClick = { onPick(DatePick(null, null, null, null)) },
                    enabled = !busy,
                ) {
                    Text(stringResource(R.string.tasks_date_remove))
                }
            } else {
                TextButton(onClick = onCancel, enabled = !busy) {
                    Text(stringResource(R.string.tasks_date_cancel))
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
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
