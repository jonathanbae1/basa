package dev.basa.android.calendar

import androidx.annotation.StringRes
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.CalendarContract
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.R
import dev.basa.android.app.Workspace
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.FfiAssistantEvent

/** One calendar the person can read, copied out of the device provider. */
data class CalendarSource(
    val id: String,
    val title: String,
    val account: String,
    val color: UInt,
    val editable: Boolean,
)

/** One occurrence of a device event. Provider rows are kept privately by [CalendarStore]. */
data class CalendarEvent(
    val eventID: String,
    val calendarID: String,
    val occurrence: Instant?,
    val title: String,
    val location: String,
    val notes: String,
    val start: Instant,
    val end: Instant,
    val allDay: Boolean,
    val editable: Boolean,
    val timeZone: String? = null,
    val endTimeZone: String? = null,
    val recurring: Boolean = occurrence != null,
    val detached: Boolean = false,
    val calendarName: String = "",
) {
    internal var rawSnapshot: CalendarOccurrence? = null

    val id: String get() = "$calendarID/$eventID@${(occurrence ?: start).toEpochMilli()}"
}

enum class WallIssue { Gap, Fold }

/** The event being edited. All-day bounds are UTC midnights with an exclusive end. */
data class EventDraft(
    val calendarID: String = "",
    val title: String = "",
    val location: String = "",
    val notes: String = "",
    val start: Instant,
    val end: Instant,
    val allDay: Boolean = false,
    val timeZone: String? = null,
    val endTimeZone: String? = null,
    val wallIssue: WallIssue? = null,
) {
    companion object {
        private val local = DateTimeFormatter.ofPattern("uuuu-MM-dd'T'HH:mm")

        /** A suggestion is reviewed in the editor and never written directly. */
        fun fromSuggestion(event: FfiAssistantEvent): EventDraft {
            val zone = ZoneId.systemDefault()
            val dateOnly = event.start.length == 10 && event.end.length == 10
            if (dateOnly) {
                val first = runCatching { LocalDate.parse(event.start) }.getOrNull()
                val end = runCatching { LocalDate.parse(event.end) }.getOrNull()
                if (first != null && end != null) {
                    val lastExclusive = if (end > first) end else first.plusDays(1)
                    return EventDraft(
                        title = event.title,
                        start = utcMidnight(first),
                        end = utcMidnight(lastExclusive),
                        allDay = true,
                    )
                }
            } else {
                val start = parseLocal(event.start)
                val end = parseLocal(event.end)
                if (start != null && end != null) {
                    val startResolved = resolveWall(start.toLocalDate(), start.toLocalTime(), zone)
                    val endResolved = resolveWall(end.toLocalDate(), end.toLocalTime(), zone)
                    val issue = when {
                        startResolved == null || endResolved == null -> WallIssue.Gap
                        startResolved.second || endResolved.second -> WallIssue.Fold
                        else -> null
                    }
                    val startInstant = startResolved?.first ?: start.atZone(zone).toInstant()
                    val endInstant = endResolved?.first ?: end.atZone(zone).toInstant()
                    return EventDraft(
                        title = event.title,
                        start = startInstant,
                        end = if (endInstant > startInstant) endInstant else startInstant.plusSeconds(3600),
                        timeZone = zone.id,
                        endTimeZone = zone.id,
                        wallIssue = issue,
                    )
                }
            }
            val now = java.time.ZonedDateTime.now(zone).plusHours(1).withMinute(0).withSecond(0).withNano(0)
            return EventDraft(
                title = event.title,
                start = now.toInstant(),
                end = now.plusHours(1).toInstant(),
                timeZone = zone.id,
                endTimeZone = zone.id,
            )
        }

        private fun parseLocal(text: String): java.time.LocalDateTime? {
            if (text.length != 16 || text[10] != 'T') return null
            return runCatching { java.time.LocalDateTime.parse(text, local) }.getOrNull()
        }

        /** Returns the instant and whether the wall time happens twice; null when it does not exist. */
        private fun resolveWall(day: LocalDate, time: java.time.LocalTime, zone: ZoneId): Pair<Instant, Boolean>? {
            val wall = java.time.LocalDateTime.of(day, time)
            val offsets = zone.rules.getValidOffsets(wall)
            if (offsets.isEmpty()) return null
            return wall.atOffset(offsets.first()).toInstant() to (offsets.size > 1)
        }
    }
}

enum class CalendarFailure(@StringRes val messageRes: Int, val inSettings: Boolean = false) {
    Denied(R.string.tasks_calendar_permission_denied, true),
    Restricted(R.string.tasks_calendar_permission_restricted, true),
    WriteOnly(R.string.tasks_calendar_access_denied, true),
    NoProvider(R.string.tasks_calendar_no_provider),
    NoCalendars(R.string.tasks_calendar_no_accounts),
    Reload(R.string.tasks_calendar_failure),
    AccessDenied(R.string.tasks_calendar_access_denied),
    Changed(R.string.tasks_event_stale),
    ReadOnly(R.string.tasks_event_read_only),
    SingleOccurrenceUnsupported(R.string.tasks_event_series_unsafe),
    Dates(R.string.tasks_event_end_after_start),
    Title(R.string.tasks_event_title_required),
    Save(R.string.tasks_event_save_failed),
    Delete(R.string.tasks_event_delete_failed),
    InvalidWall(R.string.tasks_event_invalid_wall_time),
    AmbiguousWall(R.string.tasks_event_ambiguous_wall_time),
    Disconnected(R.string.tasks_calendar_access_denied),
}

class CalendarException(val failure: CalendarFailure) : Exception()

/** The connection to this device's calendars. Off until the person connects it. */
class CalendarStore(workspace: Workspace) {
    private val workspace = workspace
    private val context: Context get() = workspace.application
    private val prefs get() = workspace.taskPrefs
    private val provider = CalendarProvider(context)

    var connected: Boolean by mutableStateOf(prefs.getBoolean(KEY_CONNECTED, false))
        private set
    var hidden: Set<String> by mutableStateOf(prefs.getStringSet(KEY_HIDDEN, emptySet())?.toSet() ?: emptySet())
        private set
    var calendars: List<CalendarSource> by mutableStateOf(emptyList())
        private set
    var preferredCalendar: String? by mutableStateOf(null)
        private set
    var failure: CalendarFailure? by mutableStateOf(null)
        private set
    var connecting: Boolean by mutableStateOf(false)
        private set
    var generation: Long by mutableStateOf(0L)
        private set

    @Volatile private var sources: Map<String, CalendarSourceRow> = emptyMap()
    @Volatile private var originals: Map<String, CalendarOccurrence> = emptyMap()
    @Volatile private var eventsById: Map<String, CalendarEvent> = emptyMap()
    private var observer: ContentObserver? = null
    private var resuming = false

    private data class LoadedState(
        val failure: CalendarFailure?,
        val rows: List<CalendarSourceRow>?,
        val preferred: String?,
    )

    private data class LoadedEvents(
        val failure: CalendarFailure?,
        val rows: List<CalendarSourceRow>?,
        val preferred: String?,
        val pairs: List<Pair<CalendarOccurrence, CalendarEvent>>,
    ) {
        val events: List<CalendarEvent> get() = pairs.map { it.second }
    }

    init {
        if (connected && provider.hasReadPermission()) registerObserver()
    }

    /** Foreground resume: recheck access, calendars and observers, then reload visible events. */
    fun resume() {
        if (resuming) return
        if (!connected && failure == null) return
        resuming = true
        workspace.scope.launch {
            try {
                val state = withContext(Dispatchers.IO) { loadState() }
                withContext(Dispatchers.Main.immediate) {
                    if (!connected && state.failure == null && state.rows != null) {
                        connected = true
                        prefs.edit().putBoolean(KEY_CONNECTED, true).apply()
                    }
                    if (connected) {
                        applyState(state)
                        generation++
                    } else if (state.failure != null) {
                        failure = state.failure
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                withContext(Dispatchers.Main.immediate) {
                    if (connected) {
                        failure = CalendarFailure.Reload
                        generation++
                    }
                }
            } finally {
                resuming = false
            }
        }
    }

    /** Re-reads calendars without invalidating the visible event list. */
    suspend fun refreshSources() {
        if (!connected) return
        val state = try {
            withContext(Dispatchers.IO) { loadState() }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            LoadedState(CalendarFailure.Reload, null, null)
        }
        withContext(Dispatchers.Main.immediate) { applyState(state) }
    }

    /** Only the Connect action asks for access; reading never opens the system prompt. */
    suspend fun connect() {
        if (connecting) return
        withContext(Dispatchers.Main.immediate) { connecting = true }
        try {
            val state = withContext(Dispatchers.IO) { loadState() }
            withContext(Dispatchers.Main.immediate) {
                val refused = state.failure == CalendarFailure.Denied ||
                    state.failure == CalendarFailure.WriteOnly ||
                    state.failure == CalendarFailure.Restricted
                if (refused) {
                    connected = false
                    failure = state.failure
                    calendars = emptyList()
                    sources = emptyMap()
                    preferredCalendar = null
                    prefs.edit().putBoolean(KEY_CONNECTED, false).apply()
                    unregisterObserver()
                    generation++
                } else {
                    connected = true
                    prefs.edit().putBoolean(KEY_CONNECTED, true).apply()
                    applyState(state)
                    if (state.failure == null) registerObserver()
                    generation++
                }
            }
        } finally {
            withContext(NonCancellable) { withContext(Dispatchers.Main.immediate) { connecting = false } }
        }
    }

    fun permissionRefused(restricted: Boolean) {
        connecting = false
        connected = false
        calendars = emptyList()
        sources = emptyMap()
        preferredCalendar = null
        failure = when {
            restricted -> CalendarFailure.Restricted
            provider.hasWritePermission() -> CalendarFailure.WriteOnly
            else -> CalendarFailure.Denied
        }
        prefs.edit().putBoolean(KEY_CONNECTED, false).apply()
        unregisterObserver()
        generation++
    }

    fun disconnect() {
        connected = false
        calendars = emptyList()
        preferredCalendar = null
        failure = null
        sources = emptyMap()
        originals = emptyMap()
        eventsById = emptyMap()
        prefs.edit().putBoolean(KEY_CONNECTED, false).apply()
        unregisterObserver()
        generation++
    }

    fun setHidden(id: String, hide: Boolean) {
        val next = if (hide) hidden + id else hidden - id
        if (next == hidden) return
        hidden = next
        prefs.edit().putStringSet(KEY_HIDDEN, next).apply()
        generation++
    }

    fun original(id: String): CalendarEvent? = eventsById[id]

    fun colorOf(calendarId: String): UInt =
        sources[calendarId]?.source?.color ?: 0x808080u

    suspend fun events(first: LocalDate, endExclusive: LocalDate): List<CalendarEvent> {
        if (!connected || endExclusive <= first) return emptyList()
        val zone = ZoneId.systemDefault()
        val loaded = try {
            withContext(Dispatchers.IO) { loadEvents(first, endExclusive, zone) }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            LoadedEvents(CalendarFailure.Reload, null, null, emptyList())
        }
        withContext(Dispatchers.Main.immediate) {
            if (loaded.rows != null) {
                calendars = loaded.rows.map { it.source }
                sources = loaded.rows.associateBy { it.source.id }
                preferredCalendar = loaded.preferred
            }
            if (loaded.failure != null) failure = loaded.failure else if (loaded.rows != null) failure = null
            when (loaded.failure) {
                CalendarFailure.Denied, CalendarFailure.WriteOnly -> unregisterObserver()
                null -> registerObserver()
                else -> Unit
            }
            if (loaded.rows != null) {
                originals = originals + loaded.pairs.associate { it.second.id to it.first }
                eventsById = eventsById + loaded.pairs.associate { it.second.id to it.second }
            }
        }
        return loaded.events
    }

    suspend fun save(original: CalendarEvent?, draft: EventDraft) {
        val normalized = normalizeDraft(draft)
        if (original != null && normalized.calendarID != original.calendarID) {
            throw CalendarException(CalendarFailure.Changed)
        }
        val stored = original?.let { it.rawSnapshot ?: originals[it.id] }
        val zone = draftZone(normalized)
        val endZone = draftEndZone(normalized)
        try {
            withContext(Dispatchers.IO) { provider.saveEvent(original, stored, normalized, zone, endZone) }
            invalidate()
        } catch (error: CancellationException) {
            throw error
        } catch (error: CalendarException) {
            invalidate()
            throw error
        } catch (error: Throwable) {
            invalidate()
            throw wrap(error, CalendarFailure.Save)
        }
    }

    suspend fun remove(original: CalendarEvent) {
        val stored = original.rawSnapshot ?: originals[original.id]
        try {
            withContext(Dispatchers.IO) { provider.removeEvent(original, stored) }
            invalidate()
        } catch (error: CancellationException) {
            throw error
        } catch (error: CalendarException) {
            invalidate()
            throw error
        } catch (error: Throwable) {
            invalidate()
            throw wrap(error, CalendarFailure.Delete)
        }
    }

    /** Visible events of the next seven local days, after the person explicitly attached them. */
    suspend fun assistantEvents(): List<FfiAssistantEvent> {
        if (!connected) throw CalendarException(CalendarFailure.Disconnected)
        val zone = ZoneId.systemDefault()
        val today = LocalDate.now(zone)
        val end = today.plusDays(7)
        val loaded = try {
            withContext(Dispatchers.IO) { loadEvents(today, end, zone) }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw wrap(error, CalendarFailure.Reload)
        }
        withContext(Dispatchers.Main.immediate) {
            if (loaded.rows != null) {
                calendars = loaded.rows.map { it.source }
                sources = loaded.rows.associateBy { it.source.id }
                preferredCalendar = loaded.preferred
            }
            if (loaded.failure != null) failure = loaded.failure
        }
        loaded.failure?.let { throw CalendarException(it) }
        val formatter = DateTimeFormatter.ofPattern("uuuu-MM-dd'T'HH:mm")
        val fallbackTitle = context.getString(R.string.tasks_calendar_no_title)
        return loaded.events.map { event ->
            val (start, finish) = if (event.allDay) {
                val first = utcDate(event.start.toEpochMilli())
                var lastExclusive = utcDate(event.end.toEpochMilli())
                if (lastExclusive <= first) lastExclusive = first.plusDays(1)
                first.toString() to lastExclusive.toString()
            } else {
                val startLocal = event.start.atZone(zone).toLocalDateTime().truncatedTo(ChronoUnit.MINUTES)
                var endLocal = event.end.atZone(zone).toLocalDateTime().truncatedTo(ChronoUnit.MINUTES)
                if (!endLocal.isAfter(startLocal)) endLocal = startLocal.plusMinutes(1)
                startLocal.format(formatter) to endLocal.format(formatter)
            }
            FfiAssistantEvent(
                title = event.title.trim().ifEmpty { fallbackTitle },
                start = start,
                end = finish,
                calendar = event.calendarName,
            )
        }.sortedWith(compareBy<FfiAssistantEvent> { it.start }.thenBy { it.end }.thenBy { it.title })
    }

    private suspend fun invalidate() {
        withContext(Dispatchers.Main.immediate) { generation++ }
    }

    private fun wrap(error: Throwable, fallback: CalendarFailure): CalendarException = when (error) {
        is CalendarException -> error
        is SecurityException -> CalendarException(CalendarFailure.AccessDenied)
        else -> CalendarException(fallback)
    }

    private fun normalizeDraft(draft: EventDraft): EventDraft {
        val title = draft.title.trim()
        if (title.isEmpty()) throw CalendarException(CalendarFailure.Title)
        when (draft.wallIssue) {
            WallIssue.Gap -> throw CalendarException(CalendarFailure.InvalidWall)
            WallIssue.Fold -> throw CalendarException(CalendarFailure.AmbiguousWall)
            null -> Unit
        }
        val base = draft.copy(title = title)
        if (base.allDay) {
            val first = utcDate(base.start.toEpochMilli())
            val end = utcDate(base.end.toEpochMilli())
            if (end <= first) throw CalendarException(CalendarFailure.Dates)
            return base.copy(start = utcMidnight(first), end = utcMidnight(end), timeZone = null, endTimeZone = null)
        }
        if (base.end <= base.start) throw CalendarException(CalendarFailure.Dates)
        return base
    }

    private fun loadState(): LoadedState {
        if (!provider.hasReadPermission()) {
            return LoadedState(
                if (provider.hasWritePermission()) CalendarFailure.WriteOnly else CalendarFailure.Denied,
                null,
                null,
            )
        }
        if (!provider.available()) return LoadedState(CalendarFailure.NoProvider, null, null)
        val rows = provider.readSources() ?: return LoadedState(CalendarFailure.Reload, null, null)
        val preferred = rows.firstOrNull { it.primary && it.source.editable }?.source?.id
            ?: rows.firstOrNull { it.primary }?.source?.id
        return LoadedState(if (rows.isEmpty()) CalendarFailure.NoCalendars else null, rows, preferred)
    }

    private fun loadEvents(first: LocalDate, endExclusive: LocalDate, zone: ZoneId): LoadedEvents {
        val hasWrite = provider.hasWritePermission()
        if (!provider.hasReadPermission()) {
            return LoadedEvents(
                if (hasWrite) CalendarFailure.WriteOnly else CalendarFailure.Denied,
                null,
                null,
                emptyList(),
            )
        }
        if (!provider.available()) return LoadedEvents(CalendarFailure.NoProvider, null, null, emptyList())
        val rows = try {
            provider.readSources()
        } catch (_: SecurityException) {
            return LoadedEvents(CalendarFailure.AccessDenied, null, null, emptyList())
        } ?: return LoadedEvents(CalendarFailure.Reload, null, null, emptyList())
        val failure = if (rows.isEmpty()) CalendarFailure.NoCalendars else null
        val preferred = rows.firstOrNull { it.primary && it.source.editable }?.source?.id
            ?: rows.firstOrNull { it.primary }?.source?.id
        val sourceMap = rows.associateBy { it.source.id }
        val visible = rows.filter { it.source.id !in hidden }.map { it.source.id }.toSet()
        if (visible.isEmpty()) return LoadedEvents(failure, rows, preferred, emptyList())
        val zoneStart = first.atStartOfDay(zone).toInstant().toEpochMilli()
        val zoneEnd = endExclusive.atStartOfDay(zone).toInstant().toEpochMilli()
        val startMs = minOf(zoneStart, utcMidnightMs(first))
        val endMs = maxOf(zoneEnd, utcMidnightMs(endExclusive))
        val occurrences = try {
            provider.readOccurrences(visible, startMs, endMs)
        } catch (_: SecurityException) {
            return LoadedEvents(CalendarFailure.AccessDenied, rows, preferred, emptyList())
        } ?: return LoadedEvents(CalendarFailure.Reload, rows, preferred, emptyList())
        val projected = eventsForWindow(occurrences, sourceMap, hidden, first, endExclusive, zone, hasWrite)
        val rawById = occurrences.associateBy { it.id }
        val pairs = projected.mapNotNull { event -> rawById[event.id]?.let { it to event } }
        return LoadedEvents(failure, rows, preferred, pairs)
    }

    private fun applyState(state: LoadedState) {
        failure = state.failure
        if (state.rows != null) {
            calendars = state.rows.map { it.source }
            sources = state.rows.associateBy { it.source.id }
            preferredCalendar = state.preferred
        } else if (state.failure != null) {
            calendars = emptyList()
            sources = emptyMap()
            preferredCalendar = null
        }
        when {
            state.rows != null && state.failure == null -> registerObserver()
            state.rows == null -> unregisterObserver()
            else -> Unit
        }
    }

    private fun registerObserver() {
        if (observer != null || !provider.hasReadPermission()) return
        val contentObserver = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean, uri: Uri?) {
                generation++
            }
        }
        try {
            context.contentResolver.registerContentObserver(CalendarContract.CONTENT_URI, true, contentObserver)
            observer = contentObserver
        } catch (_: SecurityException) {
            // Without read access the provider sends no changes; resume retries after a grant.
        }
    }

    private fun unregisterObserver() {
        observer?.let { runCatching { context.contentResolver.unregisterContentObserver(it) } }
        observer = null
    }

    private companion object {
        const val KEY_CONNECTED = "calendar.connected"
        const val KEY_HIDDEN = "calendar.hidden"
    }
}

internal fun draftZone(draft: EventDraft): ZoneId = draft.timeZone
    ?.takeIf { it.isNotBlank() }
    ?.let { runCatching { ZoneId.of(it) }.getOrNull() }
    ?: ZoneId.systemDefault()

internal fun draftEndZone(draft: EventDraft): ZoneId = draft.endTimeZone
    ?.takeIf { it.isNotBlank() }
    ?.let { runCatching { ZoneId.of(it) }.getOrNull() }
    ?: draftZone(draft)
