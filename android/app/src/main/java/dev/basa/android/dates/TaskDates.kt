package dev.basa.android.dates

import dev.basa.android.app.Workspace
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeParseException
import uniffi.basa_ffi.FfiQuickDue
import uniffi.basa_ffi.quickDue
import uniffi.basa_ffi.readTaskWhen
import uniffi.basa_ffi.taskInstant
import uniffi.basa_ffi.trailingTaskTime

enum class DateSlot { Due, PageDue, Reminder, Start, End, Property }
data class DateRequest(
    val slot: DateSlot,
    val day: String?,
    val time: String?,
    val anchorDay: String?,
    val anchorTime: String?,
    val reminderMs: Long?,
    val zone: ZoneId,
    val anchorZone: ZoneId = zone,
)
data class DatePick(
    val day: String?,
    val time: String?,
    val instantMs: Long?,
    val durationMinutes: Int?,
)

private val DAY_FORMAT: DateTimeFormatter = DateTimeFormatter.ofPattern("uuuu-MM-dd")
private val TIME_FORMAT: DateTimeFormatter = DateTimeFormatter.ofPattern("HH:mm")

/**
 * Reads the whole date field. A clock alone stays on the anchor day, or becomes its next occurrence when there is
 * none. Day-only input keeps the field's current time; removing a time is a separate choice.
 */
suspend fun readPick(workspace: Workspace, request: DateRequest, text: String, nowMs: Long): DatePick? {
    val trimmed = text.trim()
    if (trimmed.isEmpty()) return null
    val now = localNow(request.zone, nowMs)
    val anchorDay = when (request.slot) {
        DateSlot.Reminder, DateSlot.End -> request.anchorDay ?: request.day
        else -> request.day
    }
    val endAfter = if (request.slot == DateSlot.End) request.anchorTime else null
    return workspace.perform {
        val parsed = readTaskWhen(trimmed, anchorDay, now, endAfter) ?: return@perform null
        when (request.slot) {
            DateSlot.Due -> {
                val time = parsed.time ?: request.time
                val instant = time?.let { taskInstant(parsed.day, it, false) }
                if (time != null && instant == null) return@perform null
                DatePick(parsed.day, time, instant, null)
            }
            DateSlot.PageDue -> {
                val time = parsed.time ?: request.time
                if (time == null) return@perform DatePick(parsed.day, null, null, null)
                val instant = taskInstant(parsed.day, time, false) ?: return@perform null
                val unchanged = parsed.day == request.day && time == request.time
                if (!unchanged && instant <= nowMs) return@perform null
                DatePick(parsed.day, time, instant, null)
            }
            DateSlot.Reminder -> {
                val existing = reminderDayTime(request)
                val time = parsed.time
                    ?: existing.second
                    ?: request.time
                    ?: request.anchorTime
                    ?: "09:00"
                val instant = taskInstant(parsed.day, time, false) ?: return@perform null
                val unchanged = parsed.day == existing.first && time == existing.second
                if (!unchanged && instant <= nowMs) return@perform null
                val ms = if (unchanged) request.reminderMs ?: instant else instant
                DatePick(parsed.day, time, ms, null)
            }
            DateSlot.Start -> {
                val time = parsed.time ?: request.time
                if (time == null) {
                    DatePick(parsed.day, null, null, null)
                } else {
                    val wall = resolveWall(parsed.day, time, request.zone)
                    if (wall !is Wall.At) {
                        if (parsed.day == request.day && time == request.time) {
                            DatePick(parsed.day, time, null, null)
                        } else {
                            null
                        }
                    } else {
                        DatePick(parsed.day, time, wall.ms, null)
                    }
                }
            }
            DateSlot.End -> {
                val day = parsed.day
                val time = parsed.time ?: request.time
                val startDay = request.anchorDay ?: request.day
                val startTime = request.anchorTime
                if (startDay != null && day < startDay) return@perform null
                if (time == null) {
                    if (startDay != null && day < startDay) null else DatePick(day, null, null, null)
                } else {
                    if (startDay != null && time != null && day == startDay && startTime != null && time <= startTime) {
                        return@perform null
                    }
                    val wall = resolveWall(day, time, request.zone)
                    if (wall !is Wall.At) {
                        if (day == request.day && time == request.time) {
                            DatePick(day, time, null, null)
                        } else {
                            null
                        }
                    } else {
                        if (startDay != null && startTime != null) {
                            val startMs = resolveWall(startDay, startTime, request.anchorZone)
                            if (startMs is Wall.At && wall.ms <= startMs.ms) return@perform null
                        }
                        DatePick(day, time, wall.ms, null)
                    }
                }
            }
            DateSlot.Property -> {
                if (parsed.time != null) return@perform null
                DatePick(parsed.day, null, null, null)
            }
        }
    }
}

/** The date at one end of a quick entry, or null when the text is all title. */
suspend fun quickPick(workspace: Workspace, text: String, nowMs: Long): FfiQuickDue? {
    val trimmed = text.trim()
    if (trimmed.isEmpty()) return null
    val zone = ZoneId.systemDefault()
    val today = Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate().format(DAY_FORMAT)
    val now = localNow(zone, nowMs)
    return workspace.perform {
        quickDue(trimmed, today) ?: trailingTaskTime(trimmed, now)
    }
}

internal fun localNow(zone: ZoneId, nowMs: Long): String {
    val time = Instant.ofEpochMilli(nowMs).atZone(zone)
    return "${time.toLocalDate().format(DAY_FORMAT)} ${time.toLocalTime().format(TIME_FORMAT)}"
}

/** The reminder's local day and clock in the request's zone. */
internal fun reminderDayTime(request: DateRequest): Pair<String?, String?> {
    val ms = request.reminderMs ?: return null to null
    val time = Instant.ofEpochMilli(ms).atZone(request.zone)
    return time.toLocalDate().format(DAY_FORMAT) to time.toLocalTime().format(TIME_FORMAT)
}

internal fun initialDayTime(request: DateRequest): Pair<String?, String?> {
    if (request.slot == DateSlot.Reminder) {
        val reminder = reminderDayTime(request)
        val day = reminder.first ?: request.day
        val time = reminder.second ?: request.time ?: request.anchorTime ?: "09:00"
        return day to time
    }
    if (request.slot == DateSlot.Property) return request.day to null
    return request.day to request.time
}

/** Turns a direct day/time/duration choice into the same validated result as typed text. */
internal suspend fun selectionPick(
    workspace: Workspace,
    request: DateRequest,
    day: String?,
    time: String?,
    durationMinutes: Int?,
): DatePick? {
    val now = System.currentTimeMillis()
    if (durationMinutes != null) {
        if (request.slot != DateSlot.End) return null
        val startDay = request.anchorDay ?: request.day ?: return null
        val startTime = request.anchorTime ?: return null
        if (resolveWall(startDay, startTime, request.anchorZone) !is Wall.At) return null
        if (durationMinutes <= 0) return null
        return DatePick(null, null, null, durationMinutes)
    }
    if (day == null) {
        if (request.slot in setOf(DateSlot.Due, DateSlot.PageDue, DateSlot.Reminder, DateSlot.Property)) {
            return DatePick(null, null, null, null)
        }
        return null
    }
    val text = if (time != null) "$day $time" else day
    val copy = request.copy(day = day, time = time)
    return readPick(workspace, copy, text, now)
}

/** Whether a time chip can be offered on `day`; passed task clocks are skipped. */
internal suspend fun timeChipAllowed(
    workspace: Workspace,
    request: DateRequest,
    day: String,
    time: String,
    nowMs: Long,
): Boolean {
    return when (request.slot) {
        DateSlot.Due, DateSlot.PageDue, DateSlot.Reminder -> workspace.perform {
            val instant = taskInstant(day, time, false) ?: return@perform false
            instant > nowMs
        }
        DateSlot.End -> {
            val startDay = request.anchorDay ?: request.day
            val startTime = request.anchorTime
            if (startDay != null && startTime != null && day == startDay && time <= startTime) false
            else resolveWall(day, time, request.zone) is Wall.At
        }
        DateSlot.Start, DateSlot.Property -> resolveWall(day, time, request.zone) is Wall.At
    }
}

internal sealed interface Wall {
    data class At(val ms: Long) : Wall
    data object Gap : Wall
    data object Fold : Wall
}

internal fun resolveWall(day: String, time: String, zone: ZoneId): Wall {
    val date = try {
        LocalDate.parse(day, DAY_FORMAT)
    } catch (_: DateTimeParseException) {
        return Wall.Gap
    }
    val clock = try {
        LocalTime.parse(time, TIME_FORMAT)
    } catch (_: DateTimeParseException) {
        return Wall.Gap
    }
    val local = LocalDateTime.of(date, clock)
    return when (zone.rules.getValidOffsets(local).size) {
        1 -> Wall.At(ZonedDateTime.ofLocal(local, zone, null).toInstant().toEpochMilli())
        0 -> Wall.Gap
        else -> Wall.Fold
    }
}

internal fun parseDay(day: String?): LocalDate? {
    if (day == null) return null
    return try {
        LocalDate.parse(day, DAY_FORMAT)
    } catch (_: DateTimeParseException) {
        null
    }
}
