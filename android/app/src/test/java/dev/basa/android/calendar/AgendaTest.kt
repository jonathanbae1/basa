package dev.basa.android.calendar

import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AgendaTest {
    private fun raw(
        calendarId: String = "7",
        eventId: String = "42",
        begin: Long,
        end: Long,
        allDay: Boolean,
        title: String = "Event",
        rrule: String? = null,
        originalId: String? = null,
        originalInstanceTime: Long? = null,
    ) = CalendarOccurrence(
        calendarId = calendarId,
        eventId = eventId,
        begin = begin,
        end = end,
        allDay = allDay,
        title = title,
        location = null,
        description = null,
        eventTimezone = "UTC",
        eventEndTimezone = "UTC",
        rrule = rrule,
        rdate = null,
        originalId = originalId,
        originalInstanceTime = originalInstanceTime,
        status = 1,
        organizer = null,
        guestsCanModify = null,
    )

    private fun source(editable: Boolean = true) = CalendarSourceRow(
        source = CalendarSource(id = "7", title = "Personal", account = "me@example.com", color = 0x336699u, editable = editable),
        accessLevel = 500,
        ownerAccount = "me@example.com",
        visible = true,
        primary = true,
    )

    @Test
    fun utcAllDayRangeAcrossDstStaysOnUtcCivilDays() {
        val losAngeles = ZoneId.of("America/Los_Angeles")
        val first = LocalDate.of(2026, 3, 8)
        val lastExclusive = LocalDate.of(2026, 3, 10)
        val occurrence = raw(
            begin = utcMidnightMs(first),
            end = utcMidnightMs(lastExclusive),
            allDay = true,
            title = "Trip",
        )

        assertTrue(occurrence.overlaps(LocalDate.of(2026, 3, 8), LocalDate.of(2026, 3, 12), losAngeles))
        assertFalse(occurrence.overlaps(LocalDate.of(2026, 3, 10), LocalDate.of(2026, 3, 12), losAngeles))
        assertTrue(occurrence.overlaps(LocalDate.of(2026, 3, 9), LocalDate.of(2026, 3, 10), losAngeles))

        val days = eventDays(
            Instant.ofEpochMilli(occurrence.begin),
            Instant.ofEpochMilli(occurrence.end),
            allDay = true,
            first = LocalDate.of(2026, 3, 7),
            endExclusive = LocalDate.of(2026, 3, 12),
            zone = losAngeles,
        )
        assertEquals(listOf(LocalDate.of(2026, 3, 8), LocalDate.of(2026, 3, 9)), days)

        // The same UTC days hold in a zone far east of the device's own offset.
        val kiritimati = ZoneId.of("Pacific/Kiritimati")
        val eastDays = eventDays(
            Instant.ofEpochMilli(occurrence.begin),
            Instant.ofEpochMilli(occurrence.end),
            allDay = true,
            first = LocalDate.of(2026, 3, 7),
            endExclusive = LocalDate.of(2026, 3, 12),
            zone = kiritimati,
        )
        assertEquals(days, eastDays)

        val events = eventsForWindow(
            occurrences = listOf(occurrence),
            sources = mapOf("7" to source()),
            hidden = emptySet(),
            first = LocalDate.of(2026, 3, 7),
            endExclusive = LocalDate.of(2026, 3, 12),
            zone = losAngeles,
            hasWrite = true,
        )
        assertEquals(1, events.size)
        assertEquals(Instant.ofEpochMilli(utcMidnightMs(first)), events.single().start)
        assertEquals(Instant.ofEpochMilli(utcMidnightMs(lastExclusive)), events.single().end)
    }

    @Test
    fun timedOverlapExcludesMidnightExclusiveEnds() {
        val berlin = ZoneId.of("Europe/Berlin")
        val dec28 = LocalDate.of(2026, 12, 28)
        val dec29 = LocalDate.of(2026, 12, 29)
        val dec30 = LocalDate.of(2026, 12, 30)
        fun instant(day: LocalDate, hour: Int, minute: Int = 0) =
            LocalDateTime.of(day, java.time.LocalTime.of(hour, minute)).atZone(berlin).toInstant()

        val lateNight = raw(
            begin = instant(dec28, 23).toEpochMilli(),
            end = instant(dec29, 0).toEpochMilli(),
            allDay = false,
            title = "Late",
        )
        assertTrue(lateNight.overlaps(dec28, dec29, berlin))
        assertFalse(lateNight.overlaps(dec29, dec30, berlin))
        assertEquals(
            listOf(dec28),
            eventDays(
                Instant.ofEpochMilli(lateNight.begin),
                Instant.ofEpochMilli(lateNight.end),
                allDay = false,
                first = dec28,
                endExclusive = dec30,
                zone = berlin,
            ),
        )

        val early = raw(
            begin = instant(dec29, 0).toEpochMilli(),
            end = instant(dec29, 1).toEpochMilli(),
            allDay = false,
            title = "Early",
        )
        assertFalse(early.overlaps(dec28, dec29, berlin))
        assertTrue(early.overlaps(dec29, dec30, berlin))
        assertEquals(
            listOf(dec29),
            eventDays(
                Instant.ofEpochMilli(early.begin),
                Instant.ofEpochMilli(early.end),
                allDay = false,
                first = dec28,
                endExclusive = dec30,
                zone = berlin,
            ),
        )

        val crossing = raw(
            eventId = "44",
            begin = instant(dec28, 23).toEpochMilli(),
            end = instant(dec29, 0, 1).toEpochMilli(),
            allDay = false,
            title = "Crossing",
        )
        assertEquals(
            listOf(dec28, dec29),
            eventDays(
                Instant.ofEpochMilli(crossing.begin),
                Instant.ofEpochMilli(crossing.end),
                allDay = false,
                first = dec28,
                endExclusive = dec30,
                zone = berlin,
            ),
        )

        val events = eventsForWindow(
            occurrences = listOf(lateNight, early, crossing),
            sources = mapOf("7" to source()),
            hidden = emptySet(),
            first = dec28,
            endExclusive = dec30,
            zone = berlin,
            hasWrite = true,
        )
        assertEquals(3, events.size)
    }

    @Test
    fun deletedAndCanceledOccurrencesAreHidden() {
        val zone = ZoneId.of("UTC")
        val day = LocalDate.of(2026, 12, 28)
        val begin = day.atStartOfDay(zone).toInstant().toEpochMilli()
        val canceled = raw(begin = begin, end = begin + 3_600_000L, allDay = false).copy(status = 2)
        val hidden = raw(eventId = "43", begin = begin, end = begin + 3_600_000L, allDay = false)
        val events = eventsForWindow(
            occurrences = listOf(canceled, hidden),
            sources = mapOf("7" to source()),
            hidden = setOf("7"),
            first = day,
            endExclusive = day.plusDays(1),
            zone = zone,
            hasWrite = true,
        )
        assertTrue(events.isEmpty())
        val visible = eventsForWindow(
            occurrences = listOf(canceled, hidden),
            sources = mapOf("7" to source()),
            hidden = emptySet(),
            first = day,
            endExclusive = day.plusDays(1),
            zone = zone,
            hasWrite = true,
        )
        assertEquals(1, visible.size)
        assertEquals("43", visible.single().eventID)
    }

    @Test
    fun rowsOrderAllDayPagesTimedAndTasks() {
        val zone = ZoneOffset.UTC
        val day = LocalDate.of(2026, 12, 28)
        val allDay = CalendarEvent(
            eventID = "1", calendarID = "7", occurrence = null, title = "All day", location = "", notes = "",
            start = utcMidnight(day), end = utcMidnight(day.plusDays(1)), allDay = true, editable = true,
            calendarName = "Personal",
        )
        val timed = CalendarEvent(
            eventID = "2", calendarID = "7", occurrence = null, title = "Meeting", location = "", notes = "",
            start = Instant.parse("2026-12-28T09:00:00Z"), end = Instant.parse("2026-12-28T10:00:00Z"),
            allDay = false, editable = true, calendarName = "Personal",
        )
        val task = uniffi.basa_ffi.FfiTask(
            pageId = "p1", pageTitle = "Page", pageIcon = null, index = 0u, text = "Task", due = "2026-12-28",
            remindAt = "13:00", tags = emptyList(), ownTags = emptyList(), pageTags = emptyList(), checked = false,
        )
        val vault = AgendaVault(
            notes = mapOf(day to "daily1", day.plusDays(3) to "outside"),
            pages = listOf(DatedPage("p2", "prop", "Dated", day, day, "r", "2026-12-28")),
            tasks = listOf(task),
        )
        val (rows, notes) = buildAgendaRows(
            first = day,
            endExclusive = day.plusDays(2),
            events = listOf(allDay, timed),
            vault = vault,
            personal = emptyList(),
            hideTasks = false,
            zone = zone,
            taskMoment = { _, _ -> Instant.parse("2026-12-28T13:00:00Z").toEpochMilli() },
        )
        val items = rows[day].orEmpty()
        assertEquals(4, items.size)
        assertTrue(items[0] is DayItem.Event && (items[0] as DayItem.Event).allDay)
        assertTrue(items[1] is DayItem.Page)
        assertTrue(items[2] is DayItem.Event && !(items[2] as DayItem.Event).allDay)
        assertTrue(items[3] is DayItem.Task)
        assertEquals(mapOf(day to "daily1"), notes)
    }
}
