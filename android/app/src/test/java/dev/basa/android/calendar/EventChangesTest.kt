package dev.basa.android.calendar

import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EventChangesTest {
    private val utc = ZoneOffset.UTC
    private val day = LocalDate.of(2026, 12, 28)
    private val begin = LocalDateTime.of(day, java.time.LocalTime.of(9, 0)).toInstant(utc)
    private val finish = LocalDateTime.of(day, java.time.LocalTime.of(10, 0)).toInstant(utc)

    private fun raw(
        eventId: String = "42",
        beginMs: Long = begin.toEpochMilli(),
        endMs: Long = finish.toEpochMilli(),
        allDay: Boolean = false,
        rrule: String? = null,
        rdate: String? = null,
        originalId: String? = null,
        originalInstanceTime: Long? = null,
        title: String = "Event",
    ) = CalendarOccurrence(
        calendarId = "7",
        eventId = eventId,
        begin = beginMs,
        end = endMs,
        allDay = allDay,
        title = title,
        location = "",
        description = "",
        eventTimezone = if (allDay) "UTC" else "UTC",
        eventEndTimezone = if (allDay) "UTC" else "UTC",
        rrule = rrule,
        rdate = rdate,
        originalId = originalId,
        originalInstanceTime = originalInstanceTime,
        status = 1,
        organizer = null,
        guestsCanModify = null,
    )

    private fun projected(
        raw: CalendarOccurrence,
        recurring: Boolean = raw.recurring || raw.detached,
        detached: Boolean = raw.detached,
    ) = CalendarEvent(
        eventID = raw.eventId,
        calendarID = raw.calendarId,
        occurrence = if (raw.hasOccurrence) Instant.ofEpochMilli(raw.originalBegin) else null,
        title = raw.title.orEmpty(),
        location = raw.location.orEmpty(),
        notes = raw.description.orEmpty(),
        start = Instant.ofEpochMilli(raw.begin),
        end = Instant.ofEpochMilli(raw.end),
        allDay = raw.allDay,
        editable = true,
        timeZone = raw.eventTimezone,
        endTimeZone = raw.eventEndTimezone,
        recurring = recurring,
        detached = detached,
        calendarName = "Personal",
    )

    @Test
    fun movingOneRecurringOccurrenceKeepsOriginalBeginAndNeverUpdatesMaster() {
        val masterOccurrence = raw(rrule = "FREQ=DAILY")
        val event = projected(masterOccurrence)
        assertEquals(Instant.ofEpochMilli(begin.toEpochMilli()), event.occurrence)
        val movedStart = begin.plusSeconds(86_400)
        val movedEnd = movedStart.plusSeconds(3_600)
        val draft = draftFromEvent(event).copy(start = movedStart, end = movedEnd)

        val change = planEventChange(event, masterOccurrence, draft, draftZone(draft))

        assertEquals(ChangeKind.InsertException, change.kind)
        assertEquals("42", change.eventId)
        assertEquals("7", change.calendarId)
        assertEquals(begin.toEpochMilli(), change.originalInstanceTime)
        assertEquals(begin.toEpochMilli(), change.values["originalInstanceTime"])
        assertEquals(movedStart.toEpochMilli(), change.values["dtstart"])
        assertEquals("PT3600S", change.values["duration"])
        assertEquals(0, change.values["allDay"])
        assertEquals("Event", change.values["title"])
        assertNull(change.values["dtend"])
        assertNull(change.values["calendar_id"])
        assertNull(change.values["rrule"])
        assertNull(change.values["rdate"])
        assertNull(change.values["original_id"])
        assertEquals("UTC", change.values["eventTimezone"])
    }

    @Test
    fun movingAnAllDayOccurrenceKeepsUtcMidnightsAndDurationDays() {
        val firstDay = LocalDate.of(2026, 12, 28)
        val lastDay = LocalDate.of(2026, 12, 30)
        val occurrence = raw(
            beginMs = utcMidnightMs(firstDay),
            endMs = utcMidnightMs(lastDay),
            allDay = true,
            rrule = "FREQ=WEEKLY",
        )
        val event = projected(occurrence)
        val movedFirst = LocalDate.of(2027, 1, 4)
        val draft = draftFromEvent(event).copy(
            start = utcMidnight(movedFirst),
            end = utcMidnight(movedFirst.plusDays(2)),
            allDay = true,
        )
        val change = planEventChange(event, occurrence, draft, utc)
        assertEquals(ChangeKind.InsertException, change.kind)
        assertEquals(utcMidnight(movedFirst).toEpochMilli(), change.values["dtstart"])
        assertEquals("P2D", change.values["duration"])
        assertEquals(1, change.values["allDay"])
        assertEquals("UTC", change.values["eventTimezone"])
        assertNull(change.values["dtend"])
    }

    @Test
    fun detachedExceptionUpdatesItsOwnRowAndCancelsByStatus() {
        val originalBegin = begin.toEpochMilli()
        val movedStart = begin.plusSeconds(3_600)
        val exception = raw(
            eventId = "99",
            beginMs = movedStart.toEpochMilli(),
            endMs = movedStart.plusSeconds(3_600).toEpochMilli(),
            originalId = "42",
            originalInstanceTime = originalBegin,
        )
        val event = projected(exception)
        val draft = draftFromEvent(event).copy(title = "Renamed")
        val edit = planEventChange(event, exception, draft, utc)
        assertEquals(ChangeKind.UpdateException, edit.kind)
        assertEquals("99", edit.eventId)
        assertEquals(mapOf("title" to "Renamed"), edit.values)

        val removal = planEventRemoval(exception)
        assertEquals(ChangeKind.CancelException, removal.kind)
        assertEquals("99", removal.eventId)
        assertEquals(2, removal.values["eventStatus"])
        assertEquals(movedStart.toEpochMilli(), removal.originalInstanceTime)
    }

    @Test
    fun movingAnAlreadyMovedOccurrenceWritesAnEndAndNoDuration() {
        val exception = raw(eventId = "99", originalId = "42", originalInstanceTime = begin.toEpochMilli())
        val event = projected(exception)
        val start = begin.plusSeconds(7_200)
        val draft = draftFromEvent(event).copy(start = start, end = start.plusSeconds(1_800))

        val edit = planEventChange(event, exception, draft, draftZone(draft))

        assertEquals(ChangeKind.UpdateException, edit.kind)
        assertEquals(start.plusSeconds(1_800).toEpochMilli(), edit.values["dtend"])
        assertTrue("duration" in edit.values && edit.values["duration"] == null)
    }

    @Test
    fun removingARecurringOccurrenceCancelsOnlyThatOccurrence() {
        val occurrence = raw(rrule = "FREQ=DAILY")
        val removal = planEventRemoval(occurrence)
        assertEquals(ChangeKind.CancelOccurrence, removal.kind)
        assertEquals("42", removal.eventId)
        assertEquals(begin.toEpochMilli(), removal.originalInstanceTime)
        assertEquals(2, removal.values["eventStatus"])
        assertEquals(begin.toEpochMilli(), removal.values["dtstart"])
        assertEquals("PT3600S", removal.values["duration"])
        assertNull(removal.values["dtend"])
        assertNull(removal.values["calendar_id"])
        assertNull(removal.values["rrule"])
    }

    @Test
    fun removingANonSeriesEventTargetsItsOwnRow() {
        val occurrence = raw()
        val removal = planEventRemoval(occurrence)
        assertEquals(ChangeKind.Delete, removal.kind)
        assertEquals("42", removal.eventId)
        assertEquals("7", removal.calendarId)
        assertTrue(removal.values.isEmpty())

        val event = projected(occurrence)
        val draft = draftFromEvent(event).copy(title = "Renamed")
        val edit = planEventChange(event, occurrence, draft, utc)
        assertEquals(ChangeKind.Update, edit.kind)
        assertEquals("42", edit.eventId)
        assertEquals("Renamed", edit.values["title"])
        assertNull(edit.values["dtstart"])
        assertNull(edit.values["eventTimezone"])
    }

    @Test
    fun editedTimesWriteOnlyChangedFieldsAndClearDurationForTimedUpdate() {
        val occurrence = raw()
        val event = projected(occurrence)
        val newEnd = finish.plusSeconds(1_800)
        val draft = draftFromEvent(event).copy(end = newEnd)
        val edit = planEventChange(event, occurrence, draft, draftZone(draft))
        assertEquals(ChangeKind.Update, edit.kind)
        assertEquals(begin.toEpochMilli(), edit.values["dtstart"])
        assertEquals(newEnd.toEpochMilli(), edit.values["dtend"])
        assertTrue(edit.values.containsKey("duration"))
        assertNull(edit.values["duration"])
        assertFalse(edit.values.containsKey("eventTimezone"))
        assertFalse(edit.values.containsKey("eventEndTimezone"))
    }

    @Test
    fun separateEventEndZoneIsPreservedAndUsedForExceptions() {
        val startZone = "America/New_York"
        val endZone = "Europe/London"
        val occurrence = raw(rrule = "FREQ=WEEKLY").copy(
            eventTimezone = startZone,
            eventEndTimezone = endZone,
        )
        val event = projected(occurrence)
        assertEquals(startZone, event.timeZone)
        assertEquals(endZone, event.endTimeZone)
        val draft = draftFromEvent(event)
        assertEquals(ZoneId.of(startZone), draftZone(draft))
        assertEquals(ZoneId.of(endZone), draftEndZone(draft))

        // Moving both endpoints in their own zones keeps the stored zone columns untouched.
        val movedStart = event.start.plusSeconds(3_600)
        val movedEnd = event.end.plusSeconds(3_600)
        val moved = draft.copy(start = movedStart, end = movedEnd)
        val change = planEventChange(event, occurrence, moved, draftZone(moved), draftEndZone(moved))
        assertEquals(ChangeKind.InsertException, change.kind)
        assertEquals(startZone, change.values["eventTimezone"])
        assertEquals(endZone, change.values["eventEndTimezone"])
        assertEquals(movedEnd.toEpochMilli(), movedStart.toEpochMilli() + 3_600_000L)

        // An ordinary event update does not rewrite zones that did not change.
        val single = raw().copy(eventTimezone = startZone, eventEndTimezone = endZone)
        val singleEvent = projected(single)
        val edited = draftFromEvent(singleEvent).copy(end = singleEvent.end.plusSeconds(1_800))
        val update = planEventChange(singleEvent, single, edited, draftZone(edited), draftEndZone(edited))
        assertEquals(ChangeKind.Update, update.kind)
        assertFalse(update.values.containsKey("eventTimezone"))
        assertFalse(update.values.containsKey("eventEndTimezone"))

        // A missing end zone falls back to the start zone.
        val fallback = draftFromEvent(singleEvent.copy(endTimeZone = null))
        assertEquals(ZoneId.of(startZone), draftEndZone(fallback))
    }

    @Test
    fun datedValuePreservesShapeSuffixAndRefusesUnsupportedShapes() {
        val first = LocalDate.of(2026, 12, 28)
        val last = LocalDate.of(2026, 12, 30)
        val movedFirst = LocalDate.of(2027, 1, 4)
        val movedLast = LocalDate.of(2027, 1, 6)
        assertEquals(
            "2027-01-04T09:30/2027-01-06T10:00",
            movedDatedValue("2026-12-28T09:30/2026-12-30T10:00", movedFirst, movedLast),
        )
        assertEquals("2027-01-04", movedDatedValue("2026-12-28", movedFirst, movedFirst))
        assertEquals(
            "2027-01-04/2027-01-06",
            movedDatedValue("2026-12-28/2026-12-30", movedFirst, movedLast),
        )
        assertNull(movedDatedValue("2026-12-28/2026-12-29/2026-12-30", movedFirst, movedLast))
        assertNull(movedDatedValue("2026-12-28 09:30", movedFirst, movedFirst))
        assertNull(movedDatedValue("not-a-date", movedFirst, movedFirst))
        assertNull(movedDatedValue("2026-12-30/2026-12-28", movedFirst, movedLast))
    }

    @Test
    fun titleEditKeepsFoldInstantAndZoneUntouched() {
        val foldZone = ZoneId.of("America/New_York")
        // 2026-11-01 01:30 happens twice in New York; the later offset is the stored fold instant.
        val laterOffset = java.time.LocalDateTime.of(2026, 11, 1, 1, 30)
            .atOffset(java.time.ZoneOffset.ofHours(-5))
        val occurrence = CalendarOccurrence(
            calendarId = "7", eventId = "42", begin = laterOffset.toInstant().toEpochMilli(),
            end = laterOffset.plusHours(1).toInstant().toEpochMilli(), allDay = false,
            title = "Event", location = null, description = null,
            eventTimezone = "America/New_York", eventEndTimezone = "America/New_York",
            rrule = null, rdate = null, originalId = null, originalInstanceTime = null,
            status = 1, organizer = null, guestsCanModify = null,
        )
        val event = projected(occurrence)
        val draft = draftFromEvent(event).copy(title = "Renamed")
        assertEquals(event.start, draft.start)
        val change = planEventChange(event, occurrence, draft, foldZone)
        assertEquals(mapOf("title" to "Renamed"), change.values)
        assertFalse(change.values.containsKey("dtstart"))
        assertFalse(change.values.containsKey("eventTimezone"))
    }

    @Test
    fun dragRejectsNonexistentAndAmbiguousWallTimes() {
        val newYork = ZoneId.of("America/New_York")
        val beforeGap = java.time.LocalDateTime.of(2026, 3, 8, 1, 30).atZone(newYork).toInstant()
        assertNull(resolveMovedWall(beforeGap, 0, 60, newYork))
        val beforeFold = java.time.LocalDateTime.of(2026, 11, 1, 0, 30).atZone(newYork).toInstant()
        assertNull(resolveMovedWall(beforeFold, 0, 60, newYork))
        val laterFold = java.time.LocalDateTime.of(2026, 11, 1, 1, 30)
            .atOffset(java.time.ZoneOffset.ofHours(-5)).toInstant()
        assertNull(resolveMovedWall(laterFold, 0, 15, newYork))
        assertEquals(laterFold.plusSeconds(3_600), resolveMovedWall(laterFold, 0, 60, newYork))
        val moved = resolveMovedWall(beforeFold, 1, 0, newYork)
        assertNotNull(moved)
    }

    @Test
    fun repeatingEventWithoutSyncIdRefusesSingleOccurrenceWrites() {
        val masterNoSync = raw(rrule = "FREQ=WEEKLY")
        assertTrue(needsSeriesSyncId(masterNoSync))
        assertFalse(needsSeriesSyncId(masterNoSync.copy(syncId = "sync-1")))

        val exception = raw(originalId = "42", originalInstanceTime = begin.toEpochMilli())
        assertTrue(needsSeriesSyncId(exception))
        assertFalse(needsSeriesSyncId(exception.copy(originalSyncId = "sync-1")))

        assertFalse(needsSeriesSyncId(raw()))
        assertFalse(needsSeriesSyncId(exception.copy(syncId = "exception-sync")))
    }

    @Test
    fun allDayEndDisplaysItsInclusiveLastDate() {
        val first = LocalDate.of(2026, 12, 28)
        assertEquals(LocalDate.of(2026, 12, 28), allDayLastDate(utcMidnight(first), utcMidnight(first.plusDays(1))))
        assertEquals(LocalDate.of(2026, 12, 29), allDayLastDate(utcMidnight(first), utcMidnight(first.plusDays(2))))
        assertEquals(LocalDate.of(2026, 12, 28), allDayLastDate(utcMidnight(first), utcMidnight(first)))
    }

    @Test
    fun suggestionBuildsAllDayAndTimedDrafts() {
        val allDay = EventDraft.fromSuggestion(
            uniffi.basa_ffi.FfiAssistantEvent(title = "Trip", start = "2026-12-28", end = "2026-12-30", calendar = "Personal"),
        )
        assertTrue(allDay.allDay)
        assertEquals(utcMidnight(LocalDate.of(2026, 12, 28)), allDay.start)
        assertEquals(utcMidnight(LocalDate.of(2026, 12, 30)), allDay.end)
        assertNull(allDay.wallIssue)
        assertNotNull(allDay.title)

        val timed = EventDraft.fromSuggestion(
            uniffi.basa_ffi.FfiAssistantEvent(title = "Meeting", start = "2026-12-28T09:30", end = "2026-12-28T10:30", calendar = ""),
        )
        assertFalse(timed.allDay)
        assertTrue(timed.end > timed.start)
    }
}
