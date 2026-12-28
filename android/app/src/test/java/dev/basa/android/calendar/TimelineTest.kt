package dev.basa.android.calendar

import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TimelineTest {
    private fun event(start: java.time.Instant, end: java.time.Instant) =
        DayItem.Event("1/1@0", "Event", "Personal", start, end, allDay = false)

    @Test
    fun lateNightEventStaysInsideTheDayInsteadOfCrashing() {
        val zone = ZoneOffset.UTC
        val day = LocalDate.of(2026, 12, 28)
        val start = LocalDateTime.of(day, java.time.LocalTime.of(23, 50)).toInstant(zone)
        val end = LocalDateTime.of(day, java.time.LocalTime.of(23, 59)).toInstant(zone)
        val point = event(start, start)
        val (blocks, _) = layoutTimed(listOf(event(start, end), point), day, zone)
        assertEquals(2, blocks.size)
        for (block in blocks) {
            assertEquals(1430f, block.startMinutes, 0.001f)
            assertEquals(1440f, block.endMinutes, 0.001f)
            assertTrue(block.endMinutes > block.startMinutes)
        }

        val afterMidnight = LocalDateTime.of(day.plusDays(1), java.time.LocalTime.of(0, 30)).toInstant(zone)
        val (crossing, _) = layoutTimed(listOf(event(start, afterMidnight)), day, zone)
        assertEquals(1430f, crossing.single().startMinutes, 0.001f)
        assertEquals(1440f, crossing.single().endMinutes, 0.001f)
    }

    @Test
    fun earlyMorningEventStartingBeforeTheDayStartsAtMidnight() {
        val zone = ZoneId.of("Asia/Seoul")
        val day = LocalDate.of(2026, 12, 28)
        val start = LocalDateTime.of(day.minusDays(1), java.time.LocalTime.of(23, 0)).atZone(zone).toInstant()
        val end = LocalDateTime.of(day, java.time.LocalTime.of(0, 30)).atZone(zone).toInstant()
        val (blocks, _) = layoutTimed(listOf(event(start, end)), day, zone)
        assertEquals(0f, blocks.single().startMinutes, 0.001f)
        assertEquals(30f, blocks.single().endMinutes, 0.001f)
    }

    @Test
    fun fallBackDayPlacesEventsByWallClock() {
        val zone = ZoneId.of("America/New_York")
        val day = LocalDate.of(2026, 11, 1)
        // 01:30 happens twice on this day; the later offset is still 01:30 on the wall clock.
        val start = LocalDateTime.of(2026, 11, 1, 1, 30).atOffset(ZoneOffset.ofHours(-5)).toInstant()
        val end = LocalDateTime.of(2026, 11, 1, 2, 30).atOffset(ZoneOffset.ofHours(-5)).toInstant()
        val (blocks, _) = layoutTimed(listOf(event(start, end)), day, zone)
        assertEquals(90f, blocks.single().startMinutes, 0.001f)
        assertEquals(150f, blocks.single().endMinutes, 0.001f)
    }
}
