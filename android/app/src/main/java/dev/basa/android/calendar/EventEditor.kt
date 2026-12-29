package dev.basa.android.calendar

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.provider.CalendarContract
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.dates.DatePick
import dev.basa.android.dates.DatePicker
import dev.basa.android.dates.DateRequest
import dev.basa.android.dates.DateSlot
import dev.basa.android.shell.HoldArrival
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.BasaSwitch
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiAssistantEvent

internal fun allDayLastDate(start: Instant, end: Instant): LocalDate {
    val first = utcDate(start.toEpochMilli())
    return utcDate(end.toEpochMilli()).minusDays(1).let { if (it < first) first else it }
}

internal fun draftFromEvent(event: CalendarEvent): EventDraft = EventDraft(
    calendarID = event.calendarID,
    title = event.title,
    location = event.location,
    notes = event.notes,
    start = event.start,
    end = when {
        event.end > event.start -> event.end
        event.allDay -> event.start.plusSeconds(86_400)
        else -> event.start.plusSeconds(3_600)
    },
    allDay = event.allDay,
    timeZone = if (event.allDay) null else event.timeZone,
    endTimeZone = if (event.allDay) null else event.endTimeZone,
)

internal fun newEventDraft(
    day: LocalDate,
    time: LocalTime? = null,
    zone: ZoneId = ZoneId.systemDefault(),
    calendarId: String = "",
): EventDraft {
    val hour = if (day == LocalDate.now(zone)) minOf(java.time.ZonedDateTime.now(zone).hour + 1, 23) else 9
    val local = if (time != null) LocalDateTime.of(day, time) else LocalDateTime.of(day, LocalTime.of(hour, 0))
    val start = local.atZone(zone).toInstant()
    return EventDraft(
        calendarID = calendarId,
        start = start,
        end = start.plusSeconds(3_600),
        allDay = false,
        timeZone = zone.id,
        endTimeZone = zone.id,
    )
}

private fun parseClock(text: String?): LocalTime? =
    text?.let { runCatching { LocalTime.parse(it) }.getOrNull() }

/** Preserves the original instant when a fold wall time was left unchanged. */
internal fun resolvePick(
    pick: DatePick,
    day: LocalDate,
    time: LocalTime,
    existing: Instant?,
    existingDay: LocalDate?,
    existingTime: LocalTime?,
): Instant? {
    if (pick.instantMs != null) return Instant.ofEpochMilli(pick.instantMs)
    if (existing != null && existingDay == day && existingTime != null &&
        existingTime.truncatedTo(ChronoUnit.MINUTES) == time.truncatedTo(ChronoUnit.MINUTES)
    ) {
        return existing
    }
    return null
}

/** Builds a moved draft for an event from a picked day and time, keeping its duration. */
internal fun moveEventDraft(original: CalendarEvent, pick: DatePick, zone: ZoneId): EventDraft? {
    val dayText = pick.day ?: return null
    val day = runCatching { LocalDate.parse(dayText) }.getOrNull() ?: return null
    val draft = draftFromEvent(original)
    if (original.allDay) {
        val first = utcDate(original.start.toEpochMilli())
        val endExclusive = utcDate(original.end.toEpochMilli()).let { if (it > first) it else first.plusDays(1) }
        val days = ChronoUnit.DAYS.between(first, endExclusive).coerceAtLeast(1)
        return draft.copy(
            start = utcMidnight(day),
            end = utcMidnight(day.plusDays(days)),
            allDay = true,
            timeZone = null,
            endTimeZone = null,
            wallIssue = null,
        )
    }
    val existingDay = original.start.atZone(zone).toLocalDate()
    val existingTime = original.start.atZone(zone).toLocalTime()
    val time = parseClock(pick.time) ?: existingTime
    val instant = resolvePick(pick, day, time, original.start, existingDay, existingTime) ?: return null
    val duration = (original.end.toEpochMilli() - original.start.toEpochMilli()).coerceAtLeast(60_000L)
    return draft.copy(
        start = instant,
        end = Instant.ofEpochMilli(instant.toEpochMilli() + duration),
        wallIssue = null,
    )
}

internal data class DatedEndpoint(val day: LocalDate, val suffix: String)

internal fun parseDatedEndpoint(part: String): DatedEndpoint? {
    if (part.length < 10) return null
    val day = runCatching { LocalDate.parse(part.substring(0, 10)) }.getOrNull() ?: return null
    val suffix = part.substring(10)
    if (suffix.isNotEmpty() && !suffix.matches(Regex("T\\d{2}:\\d{2}(:\\d{2})?"))) return null
    return DatedEndpoint(day, suffix)
}

/** Rewrites a dated page property, preserving one-date or range shape and any clock suffix. */
internal fun movedDatedValue(raw: String, newFirst: LocalDate, newLast: LocalDate): String? {
    val parts = raw.split("/")
    if (parts.isEmpty() || parts.size > 2) return null
    val first = parseDatedEndpoint(parts[0]) ?: return null
    val second = parts.getOrNull(1)?.let { parseDatedEndpoint(it) ?: return null }
    if (second != null && second.day < first.day) return null
    val last = if (newLast < newFirst) newFirst else newLast
    return if (second == null) {
        newFirst.toString() + first.suffix
    } else {
        newFirst.toString() + first.suffix + "/" + last.toString() + second.suffix
    }
}

internal suspend fun datedPageFor(
    workspace: Workspace,
    pageId: String,
    propertyId: String,
    expectedFirst: LocalDate,
    expectedLast: LocalDate,
): DatedPage? {
    val mirror = workspace.perform { it.mirrorJson() }
    val records = runCatching { JSONArray(mirror) }.getOrNull() ?: return null
    for (i in 0 until records.length()) {
        val record = records.optJSONObject(i) ?: continue
        if (record.optString("id") != pageId) continue
        if (record.has("trashedAt") && !record.isNull("trashedAt")) return null
        val properties = record.optJSONObject("properties") ?: return null
        val value = properties.opt(propertyId) as? String ?: return null
        val parts = value.split("/")
        val first = runCatching { LocalDate.parse(parts.first().take(10)) }.getOrNull() ?: return null
        val second = parts.getOrNull(1)?.take(10)?.let { runCatching { LocalDate.parse(it) }.getOrNull() }
        val last = if (parts.size > 1 && second != null) maxOf(first, second) else first
        if (first != expectedFirst || last != expectedLast) return null
        val revision = if (record.has("revision") && !record.isNull("revision")) record.optString("revision") else null
        val title = record.optString("title", "")
        return DatedPage(pageId, propertyId, title, first, last, revision, value)
    }
    return null
}

@Composable
fun SuggestedEventEditor(workspace: Workspace, event: FfiAssistantEvent, onClose: () -> Unit) {
    val store = workspace.calendar
    val draft = remember(event) { EventDraft.fromSuggestion(event) }
    val match = remember(event.calendar, store.calendars) {
        store.calendars.firstOrNull { it.editable && it.title == event.calendar }?.id
    }
    val initial = remember(draft, match) { draft.copy(calendarID = match ?: "") }
    EventEditor(workspace = workspace, original = null, initial = initial, onClose = onClose, assistant = true)
}

@Composable
fun EventEditor(
    workspace: Workspace,
    original: CalendarEvent?,
    initial: EventDraft,
    onClose: () -> Unit,
    assistant: Boolean = false,
) {
    val store = workspace.calendar
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var draft by remember(initial, original) { mutableStateOf(initial) }
    var saving by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var confirmDelete by remember { mutableStateOf(false) }
    var activeSlot by remember { mutableStateOf<DateSlot?>(null) }
    var calendarMenu by remember { mutableStateOf(false) }

    val unsafeOccurrence = original?.rawSnapshot?.let { needsSeriesSyncId(it) } == true
    val editable = (original?.editable ?: true) && !unsafeOccurrence
    val targets = store.calendars.filter { it.editable }
    val zone = draftZone(draft)
    val endZone = draftEndZone(draft)
    val systemZone = ZoneId.systemDefault()
    val dirty = draft.title != initial.title || draft.location != initial.location ||
        draft.notes != initial.notes || draft.start != initial.start || draft.end != initial.end ||
        draft.allDay != initial.allDay || draft.wallIssue != initial.wallIssue ||
        draft.timeZone != initial.timeZone || draft.endTimeZone != initial.endTimeZone

    LaunchedEffect(store.calendars, original) {
        if (original == null && draft.calendarID.isEmpty()) {
            val pick = store.preferredCalendar?.takeIf { id -> targets.any { it.id == id } } ?: targets.firstOrNull()?.id
            if (pick != null) draft = draft.copy(calendarID = pick)
        }
    }

    HoldArrival(workspace.navigator, saving || dirty)

    val titleOk = draft.title.trim().isNotEmpty()
    val calendarOk = original != null || targets.any { it.id == draft.calendarID }
    val datesOk = if (draft.allDay) draft.end > draft.start else draft.end > draft.start
    val valid = editable && titleOk && calendarOk && datesOk && draft.wallIssue == null && !saving

    fun save() {
        if (!valid) return
        saving = true
        failure = null
        val event = draft.copy(title = draft.title.trim(), wallIssue = null)
        scope.launch {
            try {
                store.save(original, event)
                onClose()
            } catch (error: CancellationException) {
                throw error
            } catch (error: CalendarException) {
                failure = workspace.application.getString(error.failure.messageRes)
            } catch (error: Throwable) {
                failure = workspace.message(error)
            } finally {
                saving = false
            }
        }
    }

    fun delete() {
        val current = original ?: return
        saving = true
        failure = null
        scope.launch {
            try {
                store.remove(current)
                onClose()
            } catch (error: CancellationException) {
                throw error
            } catch (error: CalendarException) {
                failure = workspace.application.getString(error.failure.messageRes)
            } catch (error: Throwable) {
                failure = workspace.message(error)
            } finally {
                saving = false
            }
        }
    }

    fun toggleAllDay(next: Boolean) {
        if (draft.allDay == next) return
        activeSlot = null
        if (next) {
            val device = ZoneId.systemDefault()
            val startDay = draft.start.atZone(device).toLocalDate()
            val endDay = if (draft.end > draft.start) draft.end.minusNanos(1).atZone(device).toLocalDate() else startDay
            val first = minOf(startDay, endDay)
            val last = maxOf(startDay, endDay)
            draft = draft.copy(
                allDay = true,
                start = utcMidnight(first),
                end = utcMidnight(last.plusDays(1)),
                timeZone = null,
                endTimeZone = null,
                wallIssue = null,
            )
        } else {
            val device = ZoneId.systemDefault()
            val first = utcDate(draft.start.toEpochMilli())
            val start = first.atTime(9, 0).atZone(device).toInstant()
            draft = draft.copy(
                allDay = false,
                start = start,
                end = start.plusSeconds(3_600),
                timeZone = device.id,
                endTimeZone = device.id,
                wallIssue = null,
            )
        }
    }

    fun applyStart(pick: DatePick) {
        val day = pick.day?.let { runCatching { LocalDate.parse(it) }.getOrNull() } ?: return
        if (draft.allDay) {
            val first = utcDate(draft.start.toEpochMilli())
            val endDate = utcDate(draft.end.toEpochMilli())
            val days = ChronoUnit.DAYS.between(first, endDate).coerceAtLeast(1)
            draft = draft.copy(
                start = utcMidnight(day),
                end = utcMidnight(day.plusDays(days)),
                allDay = true,
                timeZone = null,
                endTimeZone = null,
                wallIssue = null,
            )
            return
        }
        val existingDay = draft.start.atZone(zone).toLocalDate()
        val existingTime = draft.start.atZone(zone).toLocalTime()
        val time = parseClock(pick.time) ?: existingTime
        val instant = resolvePick(pick, day, time, draft.start, existingDay, existingTime) ?: return
        val duration = (draft.end.toEpochMilli() - draft.start.toEpochMilli()).coerceAtLeast(60_000L)
        draft = draft.copy(
            start = instant,
            end = Instant.ofEpochMilli(instant.toEpochMilli() + duration),
            wallIssue = null,
        )
    }

    fun applyEnd(pick: DatePick) {
        activeSlot = null
        val duration = pick.durationMinutes
        if (duration != null) {
            draft = draft.copy(end = draft.start.plusSeconds(duration.toLong() * 60L), wallIssue = null)
            return
        }
        val day = pick.day?.let { runCatching { LocalDate.parse(it) }.getOrNull() } ?: return
        if (draft.allDay) {
            val first = utcDate(draft.start.toEpochMilli())
            val last = if (day < first) first else day
            draft = draft.copy(
                end = utcMidnight(last.plusDays(1)),
                allDay = true,
                timeZone = null,
                endTimeZone = null,
                wallIssue = null,
            )
            return
        }
        val existingDay = draft.end.atZone(endZone).toLocalDate()
        val existingTime = draft.end.atZone(endZone).toLocalTime()
        val time = parseClock(pick.time) ?: existingTime
        val instant = resolvePick(pick, day, time, draft.end, existingDay, existingTime) ?: return
        draft = draft.copy(end = instant, wallIssue = null)
    }

    fun startRequest(): DateRequest = if (draft.allDay) {
        val day = utcDate(draft.start.toEpochMilli())
        DateRequest(DateSlot.Start, day.toString(), null, null, null, null, systemZone)
    } else {
        val local = draft.start.atZone(zone).toLocalDateTime()
        DateRequest(
            DateSlot.Start,
            local.toLocalDate().toString(),
            "%02d:%02d".format(local.hour, local.minute),
            null,
            null,
            null,
            zone,
        )
    }

    fun endRequest(): DateRequest = if (draft.allDay) {
        val first = utcDate(draft.start.toEpochMilli())
        val last = allDayLastDate(draft.start, draft.end)
        DateRequest(DateSlot.End, last.toString(), null, first.toString(), null, null, systemZone)
    } else {
        val startLocal = draft.start.atZone(zone).toLocalDateTime()
        val endLocal = draft.end.atZone(endZone).toLocalDateTime()
        DateRequest(
            DateSlot.End,
            endLocal.toLocalDate().toString(),
            "%02d:%02d".format(endLocal.hour, endLocal.minute),
            startLocal.toLocalDate().toString(),
            "%02d:%02d".format(startLocal.hour, startLocal.minute),
            null,
            endZone,
            zone,
        )
    }

    val locale = Locale.getDefault()
    val dateOnly = remember(locale) { DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale) }
    val dateTime = remember(locale) { DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT).withLocale(locale) }
    fun formatInstant(instant: Instant, allDay: Boolean, endpointZone: ZoneId): String =
        if (allDay) instant.atZone(ZoneOffset.UTC).toLocalDate().format(dateOnly)
        else instant.atZone(endpointZone).toLocalDateTime().format(dateTime)

    fun formatEnd(): String =
        if (draft.allDay) allDayLastDate(draft.start, draft.end).format(dateOnly)
        else formatInstant(draft.end, false, endZone)

    val selectedCalendar = targets.firstOrNull { it.id == draft.calendarID }
    val destinationName = selectedCalendar?.let { source ->
        if (source.account.isEmpty()) source.title else "${source.title} · ${source.account}"
    } ?: original?.calendarName.orEmpty()

    BasaSheet(onClose = onClose, locked = saving, unsaved = dirty) { close ->
        Column(Modifier.fillMaxSize()) {
            val progress: @Composable () -> Unit = {
                Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                }
            }
            SheetHeader(
                title = stringResource(
                    when {
                        original == null -> R.string.tasks_event_new_title
                        editable -> R.string.tasks_event_edit_title
                        else -> R.string.tasks_calendar_event
                    },
                ),
                closeLabel = stringResource(if (editable) R.string.tasks_event_cancel else R.string.tasks_event_close),
                onClose = close,
                closeEnabled = !saving,
                confirm = if (editable && !saving) stringResource(R.string.tasks_event_save) else null,
                confirmEnabled = valid,
                onConfirm = { save() },
                trailing = progress.takeIf { saving },
            )
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .verticalScroll(rememberScrollState())
                    .imePadding()
                    .navigationBarsPadding()
                    .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
                verticalArrangement = Arrangement.spacedBy(Space.group),
            ) {
                if (assistant) {
                    Column(
                        Modifier.fillMaxWidth().surfaceCard().padding(Space.card),
                        verticalArrangement = Arrangement.spacedBy(Space.line),
                    ) {
                        Text(
                            text = stringResource(R.string.tasks_event_assistant_title),
                            style = MaterialTheme.typography.titleSmall,
                            color = colors.ink,
                        )
                        Text(
                            text = stringResource(R.string.tasks_event_assistant_body),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    }
                }

                FormCard {
                    BasaTextField(
                        value = draft.title,
                        onValueChange = { draft = draft.copy(title = it) },
                        label = { Text(stringResource(R.string.tasks_event_title_label)) },
                        isError = draft.title.trim().isEmpty(),
                        supportingText = if (draft.title.trim().isEmpty()) {
                            { Text(stringResource(R.string.tasks_event_title_required)) }
                        } else null,
                        singleLine = true,
                        enabled = editable && !saving,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    FormDivider()
                    BasaTextField(
                        value = draft.location,
                        onValueChange = { draft = draft.copy(location = it) },
                        label = { Text(stringResource(R.string.tasks_event_location)) },
                        singleLine = true,
                        enabled = editable && !saving,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }

                val enabled = editable && !saving
                val valueColor = if (enabled) colors.ink else colors.secondary
                FormGroup {
                    FormCard {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .padding(horizontal = Space.card, vertical = Space.line),
                            horizontalArrangement = Arrangement.spacedBy(Space.inline),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                text = stringResource(R.string.tasks_event_all_day),
                                style = MaterialTheme.typography.bodyLarge,
                                color = colors.ink,
                                modifier = Modifier.weight(1f),
                            )
                            BasaSwitch(
                                checked = draft.allDay,
                                onCheckedChange = { toggleAllDay(it) },
                                enabled = enabled,
                            )
                        }
                        FormDivider()
                        FormRow(
                            label = stringResource(R.string.tasks_event_starts),
                            enabled = enabled,
                            onClick = { activeSlot = if (activeSlot == DateSlot.Start) null else DateSlot.Start },
                        ) {
                            EndpointTime(
                                text = formatInstant(draft.start, draft.allDay, zone),
                                zoneLabel = if (!draft.allDay && zone.id != systemZone.id) {
                                    stringResource(R.string.tasks_event_time_zone, zone.id)
                                } else null,
                                color = valueColor,
                            )
                        }
                        if (activeSlot == DateSlot.Start) {
                            DatePicker(workspace, startRequest(), onPick = { applyStart(it) }, onCancel = { activeSlot = null })
                        }
                        FormDivider()
                        FormRow(
                            label = stringResource(R.string.tasks_event_ends),
                            enabled = enabled,
                            onClick = { activeSlot = if (activeSlot == DateSlot.End) null else DateSlot.End },
                        ) {
                            EndpointTime(
                                text = formatEnd(),
                                zoneLabel = if (!draft.allDay && endZone.id != systemZone.id) {
                                    stringResource(R.string.tasks_event_time_zone, endZone.id)
                                } else null,
                                color = valueColor,
                            )
                        }
                        if (activeSlot == DateSlot.End) {
                            DatePicker(workspace, endRequest(), onPick = { applyEnd(it) }, onCancel = { activeSlot = null })
                        }
                    }

                    if (original?.occurrence != null) {
                        FormNote(stringResource(R.string.tasks_event_this_occurrence))
                    }
                    if (!datesOk) {
                        FormNote(stringResource(R.string.tasks_event_end_after_start), error = true)
                    }
                    when (draft.wallIssue) {
                        WallIssue.Gap -> FormNote(stringResource(R.string.tasks_event_invalid_wall_time), error = true)
                        WallIssue.Fold -> FormNote(stringResource(R.string.tasks_event_ambiguous_wall_time), error = true)
                        null -> Unit
                    }
                }

                val calendarLabel = stringResource(R.string.tasks_event_calendar)
                FormGroup {
                    FormCard {
                        if (original == null) {
                            if (targets.isEmpty()) {
                                FormRow(label = calendarLabel) {
                                    Text(
                                        text = stringResource(R.string.tasks_event_no_writable_calendar),
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = MaterialTheme.colorScheme.error,
                                        textAlign = TextAlign.End,
                                    )
                                }
                            } else {
                                Box {
                                    FormRow(label = calendarLabel, enabled = enabled, onClick = { calendarMenu = true }) {
                                        Text(
                                            text = destinationName.ifEmpty { stringResource(R.string.tasks_event_choose_calendar) },
                                            style = MaterialTheme.typography.bodyLarge,
                                            color = colors.secondary,
                                            textAlign = TextAlign.End,
                                        )
                                    }
                                    BasaDropdownMenu(expanded = calendarMenu, onDismissRequest = { calendarMenu = false }) {
                                        for (source in targets) {
                                            DropdownMenuItem(
                                                text = {
                                                    Text(if (source.account.isEmpty()) source.title else "${source.title} · ${source.account}")
                                                },
                                                onClick = {
                                                    calendarMenu = false
                                                    draft = draft.copy(calendarID = source.id)
                                                },
                                            )
                                        }
                                    }
                                }
                            }
                        } else {
                            FormRow(label = calendarLabel) {
                                Text(
                                    text = destinationName.ifEmpty { stringResource(R.string.tasks_calendar_untitled) },
                                    style = MaterialTheme.typography.bodyLarge,
                                    color = colors.secondary,
                                    textAlign = TextAlign.End,
                                )
                            }
                            if (unsafeOccurrence || editable) {
                                FormDivider()
                                FormAction(
                                    text = stringResource(R.string.tasks_event_open_in_calendar),
                                    color = colors.accent,
                                    enabled = !saving,
                                ) {
                                    if (!openInCalendar(context, original, viewOnly = unsafeOccurrence)) {
                                        failure = workspace.application.getString(R.string.tasks_event_transfer_unavailable)
                                    }
                                }
                            }
                        }
                    }
                    if (unsafeOccurrence) {
                        FormNote(stringResource(R.string.tasks_event_series_unsafe))
                    } else if (!editable) {
                        FormNote(stringResource(R.string.tasks_event_read_only))
                    } else if (original != null) {
                        FormNote(stringResource(R.string.tasks_event_transfer_body))
                    } else if (selectedCalendar != null) {
                        FormNote(stringResource(R.string.tasks_event_save_destination, destinationName))
                    }
                }

                FormCard {
                    BasaTextField(
                        value = draft.notes,
                        onValueChange = { draft = draft.copy(notes = it) },
                        label = { Text(stringResource(R.string.tasks_event_notes)) },
                        minLines = 3,
                        maxLines = 8,
                        enabled = enabled,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }

                failure?.let { FormNote(it, error = true) }

                if (original != null && editable) {
                    FormCard {
                        FormAction(
                            text = stringResource(
                                if (original.occurrence != null) R.string.tasks_event_delete_occurrence else R.string.tasks_event_delete,
                            ),
                            color = colors.danger,
                            enabled = !saving,
                        ) { confirmDelete = true }
                    }
                }
            }
        }
    }

    if (confirmDelete && original != null) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text(stringResource(R.string.tasks_event_delete_confirm_title)) },
            text = {
                Text(
                    stringResource(
                        if (original.occurrence != null) R.string.tasks_event_delete_occurrence_confirm_body
                        else R.string.tasks_event_delete_confirm_body,
                    ),
                )
            },
            confirmButton = {
                TextButton(onClick = { confirmDelete = false; delete() }) {
                    Text(
                        stringResource(
                            if (original.occurrence != null) R.string.tasks_event_delete_occurrence else R.string.tasks_event_delete,
                        ),
                        color = colors.danger,
                    )
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmDelete = false }) {
                    Text(stringResource(R.string.tasks_event_cancel))
                }
            },
        )
    }
}

/** A card with the notes that belong to it. */
@Composable
private fun FormGroup(content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.heading), content = content)
}

/** One group of a form: rows on a card, parted by [FormDivider]. */
@Composable
private fun FormCard(content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth().surfaceCard().clip(RoundedCornerShape(18.dp)), content = content)
}

@Composable
private fun FormDivider() {
    HorizontalDivider(Modifier.padding(start = Space.card), thickness = 0.5.dp, color = LocalBasaColors.current.line)
}

/** A label with its value at the far end, tappable when [onClick] is given. */
@Composable
private fun FormRow(label: String, enabled: Boolean = true, onClick: (() -> Unit)? = null, value: @Composable () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(enabled = enabled, role = Role.Button, onClick = onClick) else Modifier)
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.card, vertical = Space.row),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, color = LocalBasaColors.current.ink)
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) { value() }
    }
}

/** A row that does something. */
@Composable
private fun FormAction(text: String, color: Color, enabled: Boolean, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.card, vertical = Space.row),
        contentAlignment = Alignment.CenterStart,
    ) {
        Text(text, style = MaterialTheme.typography.bodyLarge, color = if (enabled) color else color.copy(alpha = 0.45f))
    }
}

/** A line under a card. */
@Composable
private fun FormNote(text: String, error: Boolean = false) {
    Text(
        text = text,
        modifier = Modifier.padding(horizontal = Space.card),
        style = MaterialTheme.typography.bodySmall,
        color = if (error) MaterialTheme.colorScheme.error else LocalBasaColors.current.secondary,
    )
}

@Composable
private fun EndpointTime(text: String, zoneLabel: String?, color: Color) {
    Column(horizontalAlignment = Alignment.End) {
        Text(text, style = MaterialTheme.typography.bodyLarge, color = color, textAlign = TextAlign.End)
        if (zoneLabel != null) {
            Text(
                text = zoneLabel,
                style = MaterialTheme.typography.labelSmall,
                color = LocalBasaColors.current.secondary,
            )
        }
    }
}

internal fun openInCalendar(context: Context, event: CalendarEvent, viewOnly: Boolean = false): Boolean {
    val uri = CalendarContract.Events.CONTENT_URI.buildUpon().appendPath(event.eventID).build()
    val intent = Intent(if (viewOnly) Intent.ACTION_VIEW else Intent.ACTION_EDIT)
        .setData(uri)
        .putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, event.start.toEpochMilli())
        .putExtra(CalendarContract.EXTRA_EVENT_END_TIME, event.end.toEpochMilli())
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    return try {
        context.startActivity(intent)
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        false
    }
}

@Composable
internal fun DatedPageSheet(workspace: Workspace, item: DayItem.Page, onClose: () -> Unit) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val zone = ZoneId.systemDefault()
    var page by remember { mutableStateOf<DatedPage?>(null) }
    var loading by remember { mutableStateOf(true) }
    var saving by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var newFirst by remember { mutableStateOf(item.first) }
    var newLast by remember { mutableStateOf(item.last) }
    var range by remember { mutableStateOf(item.first != item.last) }
    var active by remember { mutableStateOf<DateSlot?>(null) }

    LaunchedEffect(item.pageId, item.propertyId) {
        try {
            val fresh = datedPageFor(workspace, item.pageId, item.propertyId, item.first, item.last)
            if (fresh == null) {
                failure = workspace.application.getString(R.string.tasks_event_stale)
            } else {
                page = fresh
                newFirst = fresh.first
                newLast = fresh.last
                range = fresh.value.contains("/")
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            failure = workspace.message(error)
        } finally {
            loading = false
        }
    }

    val dirty = page != null && (newFirst != page!!.first || newLast != page!!.last)
    HoldArrival(workspace.navigator, saving || dirty)

    fun save() {
        if (saving) return
        val current = page ?: return
        val value = movedDatedValue(current.value, newFirst, newLast)
        val revision = current.revision
        if (value == null || revision == null) {
            failure = workspace.application.getString(R.string.tasks_calendar_move_failed)
            return
        }
        saving = true
        failure = null
        scope.launch {
            try {
                workspace.execute(
                    listOf(
                        command(
                            "page.setProperties",
                            JSONObject().put("id", current.pageId).put("values", JSONObject().put(current.propertyId, value)),
                        ),
                    ),
                    mapOf(current.pageId to revision),
                )
                onClose()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                failure = workspace.message(error)
            } finally {
                saving = false
            }
        }
    }

    fun clearProperty() {
        if (saving) return
        val current = page ?: return
        val revision = current.revision
        if (revision == null) {
            failure = workspace.application.getString(R.string.tasks_calendar_move_failed)
            return
        }
        saving = true
        failure = null
        scope.launch {
            try {
                workspace.execute(
                    listOf(
                        command(
                            "page.setProperties",
                            JSONObject().put("id", current.pageId)
                                .put("values", JSONObject().put(current.propertyId, JSONObject.NULL)),
                        ),
                    ),
                    mapOf(current.pageId to revision),
                )
                onClose()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                failure = workspace.message(error)
            } finally {
                saving = false
            }
        }
    }

    BasaSheet(onClose = onClose, locked = saving, unsaved = dirty) { close ->
        SheetHeader(
            title = item.title.ifBlank { stringResource(R.string.tasks_calendar_untitled) },
            closeLabel = stringResource(R.string.tasks_event_cancel),
            onClose = close,
            closeEnabled = !saving,
            confirm = stringResource(R.string.tasks_event_save),
            confirmEnabled = page != null && !saving,
            onConfirm = { save() },
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .imePadding()
                .navigationBarsPadding()
                .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            if (loading) {
                Text(
                    text = stringResource(R.string.tasks_calendar_loading),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
            val locale = Locale.getDefault()
            val dateOnly = remember(locale) { DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale) }
            val enabled = page != null && !saving
            val valueColor = if (enabled) colors.ink else colors.secondary
            FormCard {
                FormRow(
                    label = stringResource(R.string.tasks_date_start_title),
                    enabled = enabled,
                    onClick = { active = if (active == DateSlot.Property) null else DateSlot.Property },
                ) {
                    Text(newFirst.format(dateOnly), style = MaterialTheme.typography.bodyLarge, color = valueColor)
                }
                if (active == DateSlot.Property) {
                    val request = DateRequest(
                        slot = DateSlot.Property,
                        day = newFirst.toString(),
                        time = null,
                        anchorDay = null,
                        anchorTime = null,
                        reminderMs = null,
                        zone = zone,
                    )
                    DatePicker(
                        workspace,
                        request,
                        onPick = { pick ->
                            val picked = pick.day?.let { runCatching { LocalDate.parse(it) }.getOrNull() }
                            if (picked == null) {
                                active = null
                                clearProperty()
                            } else {
                                val delta = ChronoUnit.DAYS.between(newFirst, picked)
                                val spanLast = if (range) newLast.plusDays(delta) else picked
                                newFirst = picked
                                newLast = if (spanLast < picked) picked else spanLast
                                active = null
                            }
                        },
                        onCancel = { active = null },
                    )
                }
                if (range) {
                    FormDivider()
                    FormRow(
                        label = stringResource(R.string.tasks_date_end_title),
                        enabled = enabled,
                        onClick = { active = if (active == DateSlot.End) null else DateSlot.End },
                    ) {
                        Text(newLast.format(dateOnly), style = MaterialTheme.typography.bodyLarge, color = valueColor)
                    }
                    if (active == DateSlot.End) {
                        val request = DateRequest(
                            slot = DateSlot.End,
                            day = newLast.toString(),
                            time = null,
                            anchorDay = newFirst.toString(),
                            anchorTime = null,
                            reminderMs = null,
                            zone = zone,
                        )
                        DatePicker(
                            workspace,
                            request,
                            onPick = { pick ->
                                val picked = pick.day?.let { runCatching { LocalDate.parse(it) }.getOrNull() }
                                if (picked != null) newLast = if (picked < newFirst) newFirst else picked
                                active = null
                            },
                            onCancel = { active = null },
                        )
                    }
                }
            }
            failure?.let { FormNote(it, error = true) }
        }
    }
}
