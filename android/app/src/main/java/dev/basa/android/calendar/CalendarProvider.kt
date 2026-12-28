package dev.basa.android.calendar

import android.Manifest
import android.content.ContentProviderOperation
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.database.Cursor
import android.net.Uri
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import androidx.core.content.ContextCompat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.temporal.ChronoUnit
import kotlin.math.abs

internal data class CalendarSourceRow(
    val source: CalendarSource,
    val accessLevel: Int,
    val ownerAccount: String?,
    val visible: Boolean,
    val primary: Boolean,
)

/** One provider occurrence row, kept complete for stale checks. */
internal data class CalendarOccurrence(
    val calendarId: String,
    val eventId: String,
    val begin: Long,
    val end: Long,
    val allDay: Boolean,
    val title: String?,
    val location: String?,
    val description: String?,
    val eventTimezone: String?,
    val eventEndTimezone: String?,
    val rrule: String?,
    val rdate: String?,
    val originalId: String?,
    val originalInstanceTime: Long?,
    val status: Int?,
    val organizer: String?,
    val guestsCanModify: Int?,
    val syncId: String? = null,
    val originalSyncId: String? = null,
) {
    val originalBegin: Long get() = originalInstanceTime ?: begin
    val recurring: Boolean get() = !rrule.isNullOrBlank() || !rdate.isNullOrBlank()
    val detached: Boolean get() = !originalId.isNullOrBlank()
    val hasOccurrence: Boolean get() = recurring || detached || originalInstanceTime != null
    val id: String get() = "$calendarId/$eventId@$originalBegin"
}

/** A series without a provider sync id loses its other occurrences when an exception is written. */
internal fun needsSeriesSyncId(raw: CalendarOccurrence): Boolean =
    raw.hasOccurrence && raw.syncId.isNullOrBlank() && raw.originalSyncId.isNullOrBlank()

internal enum class ChangeKind { Insert, Update, Delete, InsertException, UpdateException, CancelException, CancelOccurrence }

internal data class ProviderChange(
    val kind: ChangeKind,
    val eventId: String? = null,
    val calendarId: String? = null,
    val originalInstanceTime: Long? = null,
    val values: Map<String, Any?> = emptyMap(),
)

internal fun utcDate(ms: Long): LocalDate = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
internal fun utcMidnight(day: LocalDate): Instant = day.atStartOfDay(ZoneOffset.UTC).toInstant()
internal fun utcMidnightMs(day: LocalDate): Long = utcMidnight(day).toEpochMilli()

internal fun CalendarOccurrence.allDayBounds(): Pair<LocalDate, LocalDate> {
    val first = utcDate(begin)
    val endDate = utcDate(end)
    return first to if (endDate > first) endDate else first.plusDays(1)
}

internal fun CalendarOccurrence.overlaps(first: LocalDate, endExclusive: LocalDate, zone: ZoneId): Boolean {
    if (allDay) {
        val (a, b) = allDayBounds()
        return a < endExclusive && b > first
    }
    val windowStart = first.atStartOfDay(zone).toInstant().toEpochMilli()
    val windowEnd = endExclusive.atStartOfDay(zone).toInstant().toEpochMilli()
    val finish = maxOf(end, begin)
    return if (finish == begin) begin >= windowStart && begin < windowEnd
    else begin < windowEnd && finish > windowStart
}

/** Civil days of a day range that the event touches, clipped to the window. */
internal fun eventDays(
    start: Instant,
    end: Instant,
    allDay: Boolean,
    first: LocalDate,
    endExclusive: LocalDate,
    zone: ZoneId,
): List<LocalDate> {
    if (allDay) {
        val a = start.atZone(ZoneOffset.UTC).toLocalDate()
        val rawEnd = end.atZone(ZoneOffset.UTC).toLocalDate()
        val b = if (rawEnd > a) rawEnd else a.plusDays(1)
        val lo = maxOf(a, first)
        val hi = minOf(b, endExclusive)
        if (lo >= hi) return emptyList()
        val out = ArrayList<LocalDate>()
        var day = lo
        while (day < hi) {
            out.add(day)
            day = day.plusDays(1)
        }
        return out
    }
    val point = end <= start
    val beginDay = start.atZone(zone).toLocalDate()
    val lastDay = if (point) beginDay else end.minusNanos(1).atZone(zone).toLocalDate()
    val lo = maxOf(beginDay, first)
    val hi = minOf(lastDay, endExclusive.minusDays(1))
    if (lo > hi) return emptyList()
    val out = ArrayList<LocalDate>()
    var day = lo
    while (day <= hi) {
        val dayStart = day.atStartOfDay(zone).toInstant()
        val dayEnd = day.plusDays(1).atStartOfDay(zone).toInstant()
        val touched = if (point) start >= dayStart && start < dayEnd else start < dayEnd && end > dayStart
        if (touched) out.add(day)
        day = day.plusDays(1)
    }
    return out
}

internal fun eventEditable(row: CalendarSourceRow, raw: CalendarOccurrence, hasWrite: Boolean): Boolean {
    if (!hasWrite || row.accessLevel < Calendars.CAL_ACCESS_CONTRIBUTOR) return false
    if (row.accessLevel >= Calendars.CAL_ACCESS_OWNER) return true
    val organizer = raw.organizer?.takeIf { it.isNotBlank() } ?: return true
    if (row.ownerAccount != null && organizer.equals(row.ownerAccount, ignoreCase = true)) return true
    return raw.guestsCanModify == 1
}

internal fun eventsForWindow(
    occurrences: List<CalendarOccurrence>,
    sources: Map<String, CalendarSourceRow>,
    hidden: Set<String>,
    first: LocalDate,
    endExclusive: LocalDate,
    zone: ZoneId,
    hasWrite: Boolean,
): List<CalendarEvent> {
    val out = LinkedHashMap<String, CalendarEvent>()
    for (raw in occurrences) {
        if (raw.status == Events.STATUS_CANCELED) continue
        val row = sources[raw.calendarId] ?: continue
        if (!row.visible || row.source.id in hidden) continue
        if (row.accessLevel < Calendars.CAL_ACCESS_READ) continue
        if (!raw.overlaps(first, endExclusive, zone)) continue
        val event = CalendarEvent(
            eventID = raw.eventId,
            calendarID = raw.calendarId,
            occurrence = if (raw.hasOccurrence) Instant.ofEpochMilli(raw.originalBegin) else null,
            title = raw.title.orEmpty(),
            location = raw.location.orEmpty(),
            notes = raw.description.orEmpty(),
            start = Instant.ofEpochMilli(raw.begin),
            end = Instant.ofEpochMilli(raw.end),
            allDay = raw.allDay,
            editable = eventEditable(row, raw, hasWrite),
            timeZone = raw.eventTimezone,
            endTimeZone = raw.eventEndTimezone,
            recurring = raw.recurring || raw.detached,
            detached = raw.detached,
            calendarName = row.source.title,
        )
        event.rawSnapshot = raw
        out[event.id] = event
    }
    return out.values.sortedWith(
        compareBy<CalendarEvent> { if (it.allDay) 0 else 1 }
            .thenBy { it.start }
            .thenBy { it.title }
            .thenBy { it.id },
    )
}

internal fun newEventValues(
    calendarId: String,
    draft: EventDraft,
    zone: ZoneId,
    endZone: ZoneId = zone,
): Map<String, Any?> {
    val values = LinkedHashMap<String, Any?>()
    values[Events.CALENDAR_ID] = calendarId
    values[Events.TITLE] = draft.title.trim()
    values[Events.EVENT_LOCATION] = draft.location.ifEmpty { null }
    values[Events.DESCRIPTION] = draft.notes.ifEmpty { null }
    if (draft.allDay) {
        values[Events.DTSTART] = draft.start.toEpochMilli()
        values[Events.DTEND] = draft.end.toEpochMilli()
        values[Events.ALL_DAY] = 1
        values[Events.EVENT_TIMEZONE] = "UTC"
        values[Events.EVENT_END_TIMEZONE] = "UTC"
    } else {
        values[Events.DTSTART] = draft.start.toEpochMilli()
        values[Events.DTEND] = draft.end.toEpochMilli()
        values[Events.ALL_DAY] = 0
        values[Events.EVENT_TIMEZONE] = zone.id
        values[Events.EVENT_END_TIMEZONE] = endZone.id
    }
    return values
}

internal fun changedEventValues(
    original: CalendarEvent,
    draft: EventDraft,
    zone: ZoneId,
    endZone: ZoneId = zone,
    useDuration: Boolean = false,
): Map<String, Any?> {
    val values = LinkedHashMap<String, Any?>()
    val title = draft.title.trim()
    if (title != original.title) values[Events.TITLE] = title
    if (draft.location != original.location) values[Events.EVENT_LOCATION] = draft.location.ifEmpty { null }
    if (draft.notes != original.notes) values[Events.DESCRIPTION] = draft.notes.ifEmpty { null }
    val timeChanged = draft.allDay != original.allDay || draft.start != original.start || draft.end != original.end
    if (timeChanged) {
        if (draft.allDay) {
            val first = utcDate(draft.start.toEpochMilli())
            val endDate = utcDate(draft.end.toEpochMilli())
            val days = ChronoUnit.DAYS.between(first, endDate).coerceAtLeast(1).toInt()
            values[Events.DTSTART] = utcMidnightMs(first)
            if (useDuration) {
                values[Events.DURATION] = "P${days}D"
            } else {
                values[Events.DTEND] = utcMidnightMs(first.plusDays(days.toLong()))
                values[Events.DURATION] = null
            }
            values[Events.ALL_DAY] = 1
            values[Events.EVENT_TIMEZONE] = "UTC"
            values[Events.EVENT_END_TIMEZONE] = "UTC"
        } else {
            val seconds = ((draft.end.toEpochMilli() - draft.start.toEpochMilli()) / 1000L).coerceAtLeast(1L)
            values[Events.DTSTART] = draft.start.toEpochMilli()
            if (useDuration) {
                values[Events.DURATION] = "PT${seconds}S"
            } else {
                values[Events.DTEND] = draft.end.toEpochMilli()
                values[Events.DURATION] = null
            }
            values[Events.ALL_DAY] = 0
            val allDayChanged = draft.allDay != original.allDay
            val startChanged = allDayChanged || draft.start != original.start
            val endChanged = allDayChanged || draft.end != original.end
            if (startChanged && (allDayChanged || draft.timeZone != original.timeZone || original.timeZone.isNullOrBlank())) {
                values[Events.EVENT_TIMEZONE] = zone.id
            }
            if (endChanged && (allDayChanged || draft.endTimeZone != original.endTimeZone || original.endTimeZone.isNullOrBlank())) {
                values[Events.EVENT_END_TIMEZONE] = endZone.id
            }
        }
    }
    return values
}

/** Values for a single-occurrence exception: no DTEND, calendar or recurrence fields. */
internal fun exceptionInsertValues(
    raw: CalendarOccurrence,
    draft: EventDraft,
    zone: ZoneId,
    endZone: ZoneId = zone,
): Map<String, Any?> {
    val values = LinkedHashMap<String, Any?>()
    values[Events.ORIGINAL_INSTANCE_TIME] = raw.originalBegin
    values[Events.TITLE] = draft.title.trim()
    values[Events.EVENT_LOCATION] = draft.location.ifEmpty { null }
    values[Events.DESCRIPTION] = draft.notes.ifEmpty { null }
    if (draft.allDay) {
        val first = utcDate(draft.start.toEpochMilli())
        val endDate = utcDate(draft.end.toEpochMilli()).let { if (it > first) it else first.plusDays(1) }
        val days = ChronoUnit.DAYS.between(first, endDate).coerceAtLeast(1L)
        values[Events.DTSTART] = utcMidnightMs(first)
        values[Events.DURATION] = "P${days}D"
        values[Events.ALL_DAY] = 1
        values[Events.EVENT_TIMEZONE] = "UTC"
        values[Events.EVENT_END_TIMEZONE] = "UTC"
    } else {
        val seconds = ((draft.end.toEpochMilli() - draft.start.toEpochMilli()) / 1000L).coerceAtLeast(1L)
        values[Events.DTSTART] = draft.start.toEpochMilli()
        values[Events.DURATION] = "PT${seconds}S"
        values[Events.ALL_DAY] = 0
        values[Events.EVENT_TIMEZONE] = zone.id
        values[Events.EVENT_END_TIMEZONE] = endZone.id
    }
    return values
}

/** A cancellation exception hides one occurrence without changing its neighbours. */
internal fun cancelOccurrenceValues(raw: CalendarOccurrence): Map<String, Any?> {
    val values = LinkedHashMap<String, Any?>()
    values[Events.ORIGINAL_INSTANCE_TIME] = raw.originalBegin
    values[Events.STATUS] = Events.STATUS_CANCELED
    values[Events.DTSTART] = raw.begin
    values[Events.ALL_DAY] = if (raw.allDay) 1 else 0
    if (raw.allDay) {
        val first = utcDate(raw.begin)
        val endDate = utcDate(raw.end).let { if (it > first) it else first.plusDays(1) }
        val days = ChronoUnit.DAYS.between(first, endDate).coerceAtLeast(1L)
        values[Events.DURATION] = "P${days}D"
        values[Events.EVENT_TIMEZONE] = "UTC"
        values[Events.EVENT_END_TIMEZONE] = "UTC"
    } else {
        val seconds = ((raw.end - raw.begin) / 1000L).coerceAtLeast(1L)
        values[Events.DURATION] = "PT${seconds}S"
        val startZone = raw.eventTimezone?.takeIf { it.isNotBlank() } ?: ZoneId.systemDefault().id
        values[Events.EVENT_TIMEZONE] = startZone
        values[Events.EVENT_END_TIMEZONE] = raw.eventEndTimezone?.takeIf { it.isNotBlank() } ?: startZone
    }
    return values
}

internal fun planEventChange(
    original: CalendarEvent,
    raw: CalendarOccurrence,
    draft: EventDraft,
    zone: ZoneId,
    endZone: ZoneId = zone,
): ProviderChange = when {
    raw.detached -> ProviderChange(
        kind = ChangeKind.UpdateException,
        eventId = raw.eventId,
        calendarId = raw.calendarId,
        values = changedEventValues(original, draft, zone, endZone, useDuration = true),
    )
    raw.recurring -> ProviderChange(
        kind = ChangeKind.InsertException,
        eventId = raw.eventId,
        calendarId = raw.calendarId,
        originalInstanceTime = raw.originalBegin,
        values = exceptionInsertValues(raw, draft, zone, endZone),
    )
    else -> ProviderChange(
        kind = ChangeKind.Update,
        eventId = raw.eventId,
        calendarId = raw.calendarId,
        values = changedEventValues(original, draft, zone, endZone, useDuration = false),
    )
}

internal fun planEventRemoval(raw: CalendarOccurrence): ProviderChange = when {
    raw.detached -> ProviderChange(
        kind = ChangeKind.CancelException,
        eventId = raw.eventId,
        calendarId = raw.calendarId,
        originalInstanceTime = raw.begin,
        values = mapOf(Events.STATUS to Events.STATUS_CANCELED),
    )
    raw.recurring -> ProviderChange(
        kind = ChangeKind.CancelOccurrence,
        eventId = raw.eventId,
        calendarId = raw.calendarId,
        originalInstanceTime = raw.originalBegin,
        values = cancelOccurrenceValues(raw),
    )
    else -> ProviderChange(
        kind = ChangeKind.Delete,
        eventId = raw.eventId,
        calendarId = raw.calendarId,
    )
}

internal fun Map<String, Any?>.toContentValues(): ContentValues {
    val values = ContentValues(size)
    for ((key, value) in this) {
        when (value) {
            null -> values.putNull(key)
            is String -> values.put(key, value)
            is Long -> values.put(key, value)
            is Int -> values.put(key, value)
            is Boolean -> values.put(key, if (value) 1 else 0)
        }
    }
    return values
}

internal class CalendarProvider(private val context: Context) {
    private val resolver: ContentResolver get() = context.contentResolver

    fun hasReadPermission(): Boolean = granted(Manifest.permission.READ_CALENDAR)
    fun hasWritePermission(): Boolean = granted(Manifest.permission.WRITE_CALENDAR)

    private fun granted(permission: String): Boolean =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    fun available(): Boolean = runCatching {
        context.packageManager.resolveContentProvider(CalendarContract.AUTHORITY, 0) != null
    }.getOrDefault(false)

    fun readSources(): List<CalendarSourceRow>? {
        val hasWrite = hasWritePermission()
        val projection = arrayOf(
            Calendars._ID,
            Calendars.CALENDAR_DISPLAY_NAME,
            Calendars.ACCOUNT_NAME,
            Calendars.CALENDAR_COLOR,
            Calendars.VISIBLE,
            Calendars.CALENDAR_ACCESS_LEVEL,
            Calendars.IS_PRIMARY,
            Calendars.OWNER_ACCOUNT,
        )
        val cursor = try {
            resolver.query(Calendars.CONTENT_URI, projection, null, null, null)
        } catch (_: SecurityException) {
            return null
        } catch (_: IllegalArgumentException) {
            return null
        } ?: return null
        return cursor.use { c ->
            val rows = ArrayList<CalendarSourceRow>()
            val indexId = c.getColumnIndexOrThrow(Calendars._ID)
            val indexTitle = c.getColumnIndexOrThrow(Calendars.CALENDAR_DISPLAY_NAME)
            val indexAccount = c.getColumnIndexOrThrow(Calendars.ACCOUNT_NAME)
            val indexColor = c.getColumnIndexOrThrow(Calendars.CALENDAR_COLOR)
            val indexVisible = c.getColumnIndexOrThrow(Calendars.VISIBLE)
            val indexAccess = c.getColumnIndexOrThrow(Calendars.CALENDAR_ACCESS_LEVEL)
            val indexPrimary = c.getColumnIndexOrThrow(Calendars.IS_PRIMARY)
            val indexOwner = c.getColumnIndexOrThrow(Calendars.OWNER_ACCOUNT)
            while (c.moveToNext()) {
                val access = c.getInt(indexAccess)
                if (access < Calendars.CAL_ACCESS_READ) continue
                if (c.getInt(indexVisible) == 0) continue
                val id = c.getString(indexId) ?: continue
                val rawColor = (c.getInt(indexColor).toLong() and 0xFFFFFFL).let { if (it == 0L) 0x808080L else it }
                val editable = hasWrite && access >= Calendars.CAL_ACCESS_CONTRIBUTOR
                val source = CalendarSource(
                    id = id,
                    title = c.getString(indexTitle) ?: "",
                    account = c.getString(indexAccount) ?: "",
                    color = rawColor.toUInt(),
                    editable = editable,
                )
                rows.add(
                    CalendarSourceRow(
                        source = source,
                        accessLevel = access,
                        ownerAccount = if (c.isNull(indexOwner)) null else c.getString(indexOwner),
                        visible = true,
                        primary = c.getInt(indexPrimary) == 1,
                    ),
                )
            }
            rows.sortWith(compareBy<CalendarSourceRow> { it.source.account }.thenBy { it.source.title }.thenBy { it.source.id })
            rows
        }
    }

    fun readOccurrences(calendarIds: Set<String>, windowStart: Long, windowEnd: Long): List<CalendarOccurrence>? {
        if (calendarIds.isEmpty()) return emptyList()
        val ids = calendarIds.toList()
        val projection = arrayOf(
            Instances.CALENDAR_ID,
            Instances.EVENT_ID,
            Instances.BEGIN,
            Instances.END,
            Instances.ALL_DAY,
            Instances.TITLE,
            Instances.EVENT_LOCATION,
            Instances.DESCRIPTION,
            Instances.EVENT_TIMEZONE,
            Instances.EVENT_END_TIMEZONE,
            Instances.RRULE,
            Instances.RDATE,
            Instances.ORIGINAL_ID,
            Instances.ORIGINAL_INSTANCE_TIME,
            Instances.STATUS,
            Events._SYNC_ID,
            Events.ORIGINAL_SYNC_ID,
        )
        val selection = "${Instances.CALENDAR_ID} IN (${ids.joinToString(",") { "?" }})"
        val uri = Instances.CONTENT_URI.buildUpon()
            .appendPath(windowStart.toString())
            .appendPath(windowEnd.toString())
            .build()
        val cursor = resolver.query(uri, projection, selection, ids.toTypedArray(), null) ?: return null
        return cursor.use { c ->
            val rows = ArrayList<CalendarOccurrence>()
            while (c.moveToNext()) {
                rows.add(readOccurrence(c))
            }
            rows
        }
    }

    private fun readOccurrence(c: Cursor): CalendarOccurrence {
        fun str(column: String): String? {
            val i = c.getColumnIndexOrThrow(column)
            return if (c.isNull(i)) null else c.getString(i)
        }
        fun long(column: String): Long? {
            val i = c.getColumnIndexOrThrow(column)
            return if (c.isNull(i)) null else c.getLong(i)
        }
        fun int(column: String): Int? {
            val i = c.getColumnIndexOrThrow(column)
            return if (c.isNull(i)) null else c.getInt(i)
        }
        return CalendarOccurrence(
            calendarId = c.getString(c.getColumnIndexOrThrow(Instances.CALENDAR_ID)) ?: "",
            eventId = c.getString(c.getColumnIndexOrThrow(Instances.EVENT_ID)) ?: "",
            begin = c.getLong(c.getColumnIndexOrThrow(Instances.BEGIN)),
            end = c.getLong(c.getColumnIndexOrThrow(Instances.END)),
            allDay = c.getInt(c.getColumnIndexOrThrow(Instances.ALL_DAY)) == 1,
            title = str(Instances.TITLE),
            location = str(Instances.EVENT_LOCATION),
            description = str(Instances.DESCRIPTION),
            eventTimezone = str(Instances.EVENT_TIMEZONE),
            eventEndTimezone = str(Instances.EVENT_END_TIMEZONE),
            rrule = str(Instances.RRULE),
            rdate = str(Instances.RDATE),
            originalId = str(Instances.ORIGINAL_ID),
            originalInstanceTime = long(Instances.ORIGINAL_INSTANCE_TIME),
            status = int(Instances.STATUS),
            organizer = null,
            guestsCanModify = null,
            syncId = str(Events._SYNC_ID),
            originalSyncId = str(Events.ORIGINAL_SYNC_ID),
        )
    }

    private class EventRowGuard(
        val selection: String,
        val args: Array<String>,
        val organizer: String?,
        val guestsCanModify: Int?,
    )

    fun saveEvent(
        original: CalendarEvent?,
        storedRaw: CalendarOccurrence?,
        draft: EventDraft,
        zone: ZoneId,
        endZone: ZoneId = zone,
    ) {
        if (!hasWritePermission()) throw CalendarException(CalendarFailure.AccessDenied)
        val rows = readSources() ?: throw CalendarException(
            if (hasReadPermission()) CalendarFailure.NoProvider else CalendarFailure.AccessDenied,
        )
        val targetRow = rows.firstOrNull { it.source.id == draft.calendarID } ?: throw CalendarException(CalendarFailure.Changed)
        if (!targetRow.source.editable) throw CalendarException(CalendarFailure.ReadOnly)
        if (original == null) {
            val inserted = try {
                resolver.insert(Events.CONTENT_URI, newEventValues(draft.calendarID, draft, zone, endZone).toContentValues())
            } catch (_: SecurityException) {
                throw CalendarException(CalendarFailure.AccessDenied)
            } ?: throw CalendarException(CalendarFailure.Save)
            val id = inserted.lastPathSegment ?: throw CalendarException(CalendarFailure.Save)
            verifyOccurrence(draft.calendarID, id, draft.start.toEpochMilli(), draft.end.toEpochMilli())
            return
        }
        if (draft.calendarID != original.calendarID) throw CalendarException(CalendarFailure.Changed)
        if (storedRaw == null) throw CalendarException(CalendarFailure.Changed)
        val sourceRow = rows.firstOrNull { it.source.id == original.calendarID } ?: throw CalendarException(CalendarFailure.Changed)
        if (!sourceRow.source.editable) throw CalendarException(CalendarFailure.ReadOnly)
        val fresh = freshOccurrences(original.calendarID, original.start.toEpochMilli())
        val raw = fresh.firstOrNull { it == storedRaw } ?: throw CalendarException(CalendarFailure.Changed)
        if (needsSeriesSyncId(raw)) throw CalendarException(CalendarFailure.SingleOccurrenceUnsupported)
        val guard = readEventGuard(raw.calendarId, raw.eventId) ?: throw CalendarException(CalendarFailure.Changed)
        if (!eventEditable(sourceRow, raw.copy(organizer = guard.organizer, guestsCanModify = guard.guestsCanModify), true)) {
            throw CalendarException(CalendarFailure.ReadOnly)
        }
        val change = planEventChange(original, raw, draft, zone, endZone)
        if (change.values.isEmpty()) return
        executeChange(change, draft, guard)
    }

    fun removeEvent(original: CalendarEvent, storedRaw: CalendarOccurrence?) {
        if (!hasWritePermission()) throw CalendarException(CalendarFailure.AccessDenied)
        val rows = readSources() ?: throw CalendarException(
            if (hasReadPermission()) CalendarFailure.NoProvider else CalendarFailure.AccessDenied,
        )
        val sourceRow = rows.firstOrNull { it.source.id == original.calendarID } ?: throw CalendarException(CalendarFailure.Changed)
        if (!sourceRow.source.editable) throw CalendarException(CalendarFailure.ReadOnly)
        if (storedRaw == null) throw CalendarException(CalendarFailure.Changed)
        val fresh = freshOccurrences(original.calendarID, original.start.toEpochMilli())
        val raw = fresh.firstOrNull { it == storedRaw } ?: throw CalendarException(CalendarFailure.Changed)
        if (needsSeriesSyncId(raw)) throw CalendarException(CalendarFailure.SingleOccurrenceUnsupported)
        val guard = readEventGuard(raw.calendarId, raw.eventId) ?: throw CalendarException(CalendarFailure.Changed)
        if (!eventEditable(sourceRow, raw.copy(organizer = guard.organizer, guestsCanModify = guard.guestsCanModify), true)) {
            throw CalendarException(CalendarFailure.ReadOnly)
        }
        executeChange(planEventRemoval(raw), null, guard)
    }

    private fun readEventGuard(calendarId: String, eventId: String): EventRowGuard? {
        val columns = arrayOf(
            Events._ID,
            Events.CALENDAR_ID,
            Events.DTSTART,
            Events.DTEND,
            Events.DURATION,
            Events.ALL_DAY,
            Events.TITLE,
            Events.EVENT_LOCATION,
            Events.DESCRIPTION,
            Events.EVENT_TIMEZONE,
            Events.EVENT_END_TIMEZONE,
            Events.RRULE,
            Events.RDATE,
            Events.ORIGINAL_ID,
            Events.ORIGINAL_INSTANCE_TIME,
            Events.STATUS,
            Events.ORGANIZER,
            Events.GUESTS_CAN_MODIFY,
        )
        val cursor = resolver.query(
            Events.CONTENT_URI,
            columns,
            "${Events._ID}=? AND ${Events.CALENDAR_ID}=?",
            arrayOf(eventId, calendarId),
            null,
        ) ?: return null
        return cursor.use { c ->
            if (c.count != 1 || !c.moveToFirst()) return@use null
            val clauses = ArrayList<String>(columns.size)
            val args = ArrayList<String>(columns.size)
            for (i in columns.indices) {
                if (c.isNull(i)) {
                    clauses.add("${columns[i]} IS NULL")
                } else {
                    clauses.add("${columns[i]} = ?")
                    args.add(c.getString(i))
                }
            }
            val organizerIndex = c.getColumnIndexOrThrow(Events.ORGANIZER)
            val guestsIndex = c.getColumnIndexOrThrow(Events.GUESTS_CAN_MODIFY)
            EventRowGuard(
                selection = clauses.joinToString(" AND "),
                args = args.toTypedArray(),
                organizer = if (c.isNull(organizerIndex)) null else c.getString(organizerIndex),
                guestsCanModify = if (c.isNull(guestsIndex)) null else c.getInt(guestsIndex),
            )
        }
    }

    private fun freshOccurrences(calendarId: String, aroundMs: Long): List<CalendarOccurrence> =
        readOccurrences(setOf(calendarId), aroundMs - DAY_MS, aroundMs + DAY_MS)
            ?: throw CalendarException(CalendarFailure.Reload)

    private fun executeChange(change: ProviderChange, draft: EventDraft?, guard: EventRowGuard) {
        when (change.kind) {
            ChangeKind.Update -> {
                updateRow(change, guard)
                val current = draft ?: throw CalendarException(CalendarFailure.Save)
                verifyOccurrence(change.calendarId!!, change.eventId!!, current.start.toEpochMilli(), current.end.toEpochMilli())
            }
            ChangeKind.UpdateException -> {
                updateRow(change, guard)
                val current = draft ?: throw CalendarException(CalendarFailure.Save)
                verifyOccurrence(change.calendarId!!, change.eventId!!, current.start.toEpochMilli(), current.end.toEpochMilli())
            }
            ChangeKind.Delete -> {
                val op = ContentProviderOperation.newDelete(Events.CONTENT_URI)
                    .withSelection(guard.selection, guard.args)
                    .withExpectedCount(1)
                    .build()
                applyBatch(listOf(op), CalendarFailure.Delete)
                if (eventRowExists(change.calendarId!!, change.eventId!!)) {
                    throw CalendarException(CalendarFailure.Delete)
                }
            }
            ChangeKind.CancelException -> {
                updateRow(change, guard)
                ensureOccurrenceGone(
                    change.calendarId!!,
                    change.eventId!!,
                    change.originalInstanceTime ?: throw CalendarException(CalendarFailure.Delete),
                )
            }
            ChangeKind.InsertException -> {
                val calendarId = change.calendarId!!
                val masterId = change.eventId!!
                val current = draft ?: throw CalendarException(CalendarFailure.Save)
                val inserted = insertException(calendarId, masterId, change.values, guard, CalendarFailure.Save)
                verifyExceptionInserted(
                    calendarId = calendarId,
                    masterId = masterId,
                    exceptionId = inserted.lastPathSegment,
                    originalBegin = change.originalInstanceTime,
                    expectedBegin = current.start.toEpochMilli(),
                    expectedEnd = current.end.toEpochMilli(),
                )
            }
            ChangeKind.CancelOccurrence -> {
                val calendarId = change.calendarId!!
                val masterId = change.eventId!!
                val originalBegin = change.originalInstanceTime ?: throw CalendarException(CalendarFailure.Changed)
                val inserted = insertException(calendarId, masterId, change.values, guard, CalendarFailure.Delete)
                verifyOccurrenceGone(calendarId, masterId, inserted.lastPathSegment, originalBegin)
            }
            ChangeKind.Insert -> Unit
        }
    }

    private fun insertException(
        calendarId: String,
        masterId: String,
        values: Map<String, Any?>,
        guard: EventRowGuard,
        failure: CalendarFailure,
    ): Uri {
        val asserted = ContentProviderOperation.newAssertQuery(Events.CONTENT_URI)
            .withSelection(guard.selection, guard.args)
            .withExpectedCount(1)
            .build()
        val inserted = ContentProviderOperation.newInsert(
            Events.CONTENT_EXCEPTION_URI.buildUpon().appendPath(masterId).build(),
        ).withValues(values.toContentValues()).build()
        val results = try {
            resolver.applyBatch(CalendarContract.AUTHORITY, arrayListOf(asserted, inserted))
        } catch (_: SecurityException) {
            throw CalendarException(CalendarFailure.AccessDenied)
        } catch (_: Exception) {
            throw CalendarException(failure)
        }
        return results.getOrNull(1)?.uri ?: throw CalendarException(failure)
    }

    private fun updateRow(change: ProviderChange, guard: EventRowGuard) {
        val op = ContentProviderOperation.newUpdate(Events.CONTENT_URI)
            .withValues(change.values.toContentValues())
            .withSelection(guard.selection, guard.args)
            .withExpectedCount(1)
            .build()
        applyBatch(listOf(op), CalendarFailure.Save)
    }

    private fun applyBatch(operations: List<ContentProviderOperation>, failure: CalendarFailure) {
        val results = try {
            resolver.applyBatch(CalendarContract.AUTHORITY, ArrayList(operations)) ?: throw CalendarException(failure)
        } catch (error: CalendarException) {
            throw error
        } catch (_: SecurityException) {
            throw CalendarException(CalendarFailure.AccessDenied)
        } catch (_: Exception) {
            throw CalendarException(failure)
        }
        if (results.any { it.count != 1 }) throw CalendarException(failure)
    }

    private fun eventRowExists(calendarId: String, eventId: String): Boolean {
        val cursor = resolver.query(
            Events.CONTENT_URI,
            arrayOf(Events._ID),
            "${Events._ID}=? AND ${Events.CALENDAR_ID}=?",
            arrayOf(eventId, calendarId),
            null,
        ) ?: return false
        return cursor.use { it.count == 1 }
    }

    private fun verifyOccurrence(calendarId: String, eventId: String, expectedBegin: Long, expectedEnd: Long) {
        val rows = try {
            readOccurrences(setOf(calendarId), expectedBegin - DAY_MS, maxOf(expectedEnd, expectedBegin) + DAY_MS)
        } catch (_: SecurityException) {
            throw CalendarException(CalendarFailure.AccessDenied)
        } ?: throw CalendarException(CalendarFailure.Save)
        val found = rows.any { raw ->
            raw.calendarId == calendarId &&
                raw.eventId == eventId &&
                raw.status != Events.STATUS_CANCELED &&
                abs(raw.begin - expectedBegin) <= TOLERANCE_MS &&
                abs(raw.end - expectedEnd) <= TOLERANCE_MS
        }
        if (!found) throw CalendarException(CalendarFailure.Save)
    }

    private fun verifyExceptionInserted(
        calendarId: String,
        masterId: String,
        exceptionId: String?,
        originalBegin: Long?,
        expectedBegin: Long,
        expectedEnd: Long,
    ) {
        val rows = try {
            readOccurrences(setOf(calendarId), expectedBegin - DAY_MS, maxOf(expectedEnd, expectedBegin) + DAY_MS)
        } catch (_: SecurityException) {
            throw CalendarException(CalendarFailure.AccessDenied)
        } ?: throw CalendarException(CalendarFailure.Save)
        val found = rows.any { raw ->
            raw.calendarId == calendarId &&
                raw.status != Events.STATUS_CANCELED &&
                abs(raw.begin - expectedBegin) <= TOLERANCE_MS &&
                abs(raw.end - expectedEnd) <= TOLERANCE_MS &&
                (
                    (exceptionId != null && raw.eventId == exceptionId) ||
                        (raw.originalId == masterId && originalBegin != null && raw.originalInstanceTime == originalBegin)
                    )
        }
        if (!found) throw CalendarException(CalendarFailure.Save)
    }

    private fun verifyOccurrenceGone(calendarId: String, masterId: String, exceptionId: String?, originalBegin: Long) {
        val rows = try {
            readOccurrences(setOf(calendarId), originalBegin - DAY_MS, originalBegin + DAY_MS)
        } catch (_: SecurityException) {
            throw CalendarException(CalendarFailure.AccessDenied)
        } ?: throw CalendarException(CalendarFailure.Delete)
        val remaining = rows.any { raw ->
            raw.calendarId == calendarId &&
                raw.status != Events.STATUS_CANCELED &&
                raw.begin == originalBegin &&
                (
                    (exceptionId != null && raw.eventId == exceptionId) ||
                        (raw.eventId == masterId && raw.originalId == null)
                    )
        }
        if (remaining) throw CalendarException(CalendarFailure.Delete)
    }

    private fun ensureOccurrenceGone(calendarId: String, exceptionId: String, beginMs: Long) {
        val rows = readOccurrences(setOf(calendarId), beginMs - DAY_MS, beginMs + DAY_MS).orEmpty()
        val visible = rows.any {
            it.calendarId == calendarId &&
                it.eventId == exceptionId &&
                it.status != Events.STATUS_CANCELED &&
                abs(it.begin - beginMs) <= TOLERANCE_MS
        }
        if (visible) throw CalendarException(CalendarFailure.Delete)
    }

    private companion object {
        const val DAY_MS = 86_400_000L
        const val TOLERANCE_MS = 1_000L
    }
}
