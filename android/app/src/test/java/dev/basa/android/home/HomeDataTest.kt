package dev.basa.android.home

import dev.basa.android.calendar.Agenda
import dev.basa.android.calendar.DayItem
import dev.basa.android.tasks.TaskItem
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo

class HomeDataTest {
    private val today = LocalDate.of(2026, 12, 28)
    private val zone = ZoneId.of("Asia/Seoul")

    private fun task(pageId: String, text: String, due: String?, checked: Boolean = false, index: UInt = 0u) =
        FfiTask(
            pageId = pageId,
            pageTitle = pageId,
            pageIcon = null,
            index = index,
            text = text,
            due = due,
            remindAt = null,
            tags = emptyList(),
            ownTags = emptyList(),
            pageTags = emptyList(),
            checked = checked,
        )

    private fun todo(id: String, title: String, due: String?, done: Boolean = false) =
        FfiTodo(
            id = id,
            title = title,
            notes = "",
            list = "",
            priority = 0u,
            tags = emptyList(),
            pages = emptyList(),
            due = due,
            time = null,
            reminder = null,
            repeat = "",
            subtasks = emptyList(),
            done = done,
            order = 0L,
        )

    @Test
    fun excerptReadsParagraphSkipsCodeAndTruncatesByCodePoint() {
        val doc = """
            {"type":"doc","content":[
              {"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"Heading"}]},
              {"type":"codeBlock","content":[{"type":"text","text":"let ignored = 1"}]},
              {"type":"paragraph","content":[
                {"type":"text","text":"  First   line "},
                {"type":"hardBreak"},
                {"type":"text","text":"second line  "}
              ]}
            ]}
        """.trimIndent()
        assertEquals("First line second line", docExcerpt(doc))
        val headingOnly = """{"type":"doc","content":[{"type":"heading","content":[{"type":"text","text":"Title"}]}]}"""
        assertEquals("Title", docExcerpt(headingOnly))
        val codeOnly = """{"type":"doc","content":[{"type":"codeBlock","content":[{"type":"text","text":"ignored"}]}]}"""
        assertNull(docExcerpt(codeOnly))
        val long = "가나다라마바사아자차카타파하".repeat(20)
        val out = docExcerpt("""{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"$long"}]}]}""", 6)
        assertEquals("가나다라마…", out)
        assertEquals(6, out!!.codePointCount(0, out.length))
        val emoji = "😀".repeat(200)
        val emojiOut = docExcerpt("""{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"$emoji"}]}]}""")!!
        assertEquals(140, emojiOut.codePointCount(0, emojiOut.length))
    }

    @Test
    fun mirrorCountsLocalDaysAndSkipsTrashTemplatesAndFuture() {
        val day = today.minusDays(1)
        val at = day.atStartOfDay(zone).plusHours(10).toInstant().toEpochMilli()
        val future = today.plusDays(2).atStartOfDay(zone).toInstant().toEpochMilli()
        val old = today.minusDays(HOME_MIRROR_WEEKS * 7L + 1).atStartOfDay(zone).toInstant().toEpochMilli()
        val json = """
            [
              {"id":"a","kind":"page","createdAt":$at,"updatedAt":$at,"dailyDate":"2026-12-27"},
              {"id":"b","kind":"page","createdAt":$at,"updatedAt":0,"trashedAt":1,"dailyDate":"2026-12-26"},
              {"id":"c","kind":"templates","createdAt":$at,"updatedAt":$at},
              {"id":"d","kind":"page","createdAt":$future,"updatedAt":$future,"dailyDate":"2026-12-30"},
              {"id":"e","kind":"page","createdAt":$old,"updatedAt":$old,"dailyDate":"2020-01-02"},
              {"id":"f","kind":"page","createdAt":-5,"updatedAt":-1}
            ]
        """.trimIndent()
        val mirror = parseMirrorPages(json, zone, today)
        assertEquals(1, mirror.created[day])
        assertEquals(1, mirror.edited[day])
        assertEquals(1, mirror.notes[day])
        assertEquals(at, mirror.updatedAt["a"])
        assertFalse(mirror.updatedAt.containsKey("c"))
        assertFalse(mirror.created.containsKey(today.plusDays(2)))
        assertFalse(mirror.notes.containsKey(LocalDate.of(2026, 12, 30)))
        assertEquals("a", mirror.dailyNotes[day])
        assertFalse(mirror.dailyNotes.containsKey(today.plusDays(2)))
        assertEquals(1, mirror.counts(HomeMetric.EDITED).values.sum())
    }

    @Test
    fun balanceCountsEveryOpenTaskExactlyOnce() {
        val personal = FfiPersonalTasks(
            listOf(
                todo("a", "overdue", "2026-12-27"),
                todo("b", "today", "2026-12-28"),
                todo("c", "week", "2027-01-02"),
                todo("d", "later", "2027-01-10"),
                todo("e", "undated", null),
                todo("done", "done", "2026-12-27", done = true),
            ),
            emptyList(),
        )
        val page = listOf(
            task("p", "overdue", "2026-12-26"),
            task("p", "checked", null, checked = true),
            task("p", "week", "2026-12-29"),
        )
        val counts = balanceCounts(personal, page, today)
        assertEquals(2, counts.overdue)
        assertEquals(1, counts.today)
        assertEquals(2, counts.week)
        assertEquals(1, counts.later)
        assertEquals(1, counts.undated)
        assertEquals(7, counts.open)
        assertEquals(7, counts.groupValues(combineLater = false).sum())
        assertEquals(7, counts.groupValues(combineLater = true).sum())
        assertEquals(listOf(2, 1, 2, 2), counts.groupValues(combineLater = true))
    }

    @Test
    fun laterListsExactlyWhatTheBalanceCountsAsLater() {
        val personal = FfiPersonalTasks(
            listOf(todo("six", "week", today.plusDays(6).toString()), todo("seven", "later", today.plusDays(7).toString())),
            emptyList(),
        )
        val later = laterTasks(personal, emptyList(), today)
        assertEquals(balanceCounts(personal, emptyList(), today).later, later.size)
        assertEquals(listOf("seven"), later.map { (it as dev.basa.android.tasks.TaskItem.Own).task.id })
    }

    @Test
    fun weekTalliesCountMultiDayEventsAndOverdueOnTodayOnly() {
        val yesterday = today.minusDays(1)
        val d7 = today.plusDays(7)
        val multiStart = today.minusDays(1).atStartOfDay(zone).plusHours(9).toInstant()
        val multiEnd = today.plusDays(1).atStartOfDay(zone).plusHours(10).toInstant()
        val multi = DayItem.Event("e", "Conference", "Work", multiStart, multiEnd, allDay = false)
        val dueToday = task("p", "due today", today.toString())
        val rows = mapOf(
            today to listOf(multi, DayItem.Task(TaskItem.Page(dueToday))),
            today.plusDays(1) to listOf(multi),
            d7 to listOf(DayItem.Task(TaskItem.Page(task("p", "next week", d7.toString())))),
            yesterday to emptyList(),
        )
        val agenda = Agenda(true, null, DayOfWeek.MONDAY, emptyMap(), rows)
        val personal = FfiPersonalTasks(listOf(todo("o", "late", yesterday.toString())), emptyList())
        val pageTasks = listOf(
            task("p", "late page", yesterday.toString()),
            task("p", "due today", today.toString()),
            task("p", "next week", d7.toString()),
        )
        val tallies = weekTallies(personal, pageTasks, agenda, today)
        assertEquals(7, tallies.size)
        assertEquals(1, tallies[0].events)
        assertEquals(2, tallies[0].overdue)
        assertEquals(1, tallies[0].due)
        assertEquals(1, tallies[1].events)
        assertEquals(0, tallies[1].overdue)
        assertEquals(0, tallies[6].total)
        assertEquals(5, tallies.sumOf { it.total })

        val (focusTasks, focusEvents) = focusParts(personal, pageTasks, agenda, today)
        assertTrue(focusTasks.first() is DayItem.Task && (focusTasks.first() as DayItem.Task).item.isDone().not())
        assertEquals(1, focusTasks.count { it is DayItem.Task && ((it as DayItem.Task).item as? TaskItem.Own)?.task?.id == "o" })
        assertEquals(1, focusEvents.count { it is DayItem.Event })
        val todayOnly = plannerItemsForDay(personal, pageTasks, agenda, today.plusDays(1), today)
        assertEquals(1, todayOnly.size)
        assertTrue(todayOnly.first() is DayItem.Event)
    }

    @Test
    fun outlookSkipsOngoingEventsAndOverdueTasks() {
        val ongoingStart = today.atStartOfDay(ZoneOffset.UTC).toInstant()
        val ongoingEnd = today.plusDays(2).atStartOfDay(ZoneOffset.UTC).toInstant()
        val ongoing = DayItem.Event("ongoing", "Ongoing", "Work", ongoingStart, ongoingEnd, allDay = true)
        val futureStart = today.plusDays(2).atStartOfDay(ZoneOffset.UTC).toInstant()
        val futureEnd = futureStart.plusSeconds(3600)
        val future = DayItem.Event("future", "Future", "Work", futureStart, futureEnd, allDay = false)
        val dueFuture = task("p", "due future", today.plusDays(2).toString())
        val rows = mapOf(
            today to listOf(ongoing),
            today.plusDays(1) to listOf(ongoing),
            today.plusDays(2) to listOf(ongoing, future, DayItem.Task(TaskItem.Page(dueFuture))),
            today.plusDays(3) to listOf(future),
        )
        val agenda = Agenda(true, null, DayOfWeek.MONDAY, emptyMap(), rows)
        val personal = FfiPersonalTasks(listOf(todo("late", "late", today.minusDays(1).toString())), emptyList())
        val pageTasks = listOf(dueFuture)
        val ahead = outlookAhead(personal, pageTasks, agenda, today, zone)
        assertEquals(2, ahead.size)
        assertEquals(1, ahead.count { it is DayItem.Event && it.id == "future" })
        assertTrue(ahead.any { it is DayItem.Task })
        assertFalse(ahead.any { it is DayItem.Event && it.id == "ongoing" })
    }

    @Test
    fun briefTasksPutTasksBeforeEvents() {
        val eventStart = today.atStartOfDay(zone).plusHours(9).toInstant()
        val event = DayItem.Event("e", "Event", "Work", eventStart, eventStart.plusSeconds(3600), allDay = false)
        val due = today.toString()
        val rows = mapOf(
            today to listOf(event, DayItem.Task(TaskItem.Page(task("p", "task", due)))),
        )
        val agenda = Agenda(true, null, DayOfWeek.MONDAY, emptyMap(), rows)
        val personal = FfiPersonalTasks(listOf(todo("o", "late", today.minusDays(1).toString())), emptyList())
        val items = briefTasks(personal, emptyList(), agenda, today, today)
        assertTrue(items.first() is DayItem.Task)
        assertTrue(items.any { it is DayItem.Event && it.id == "e" })
        assertTrue(items.any { it is DayItem.Task && (it.item as? TaskItem.Own)?.task?.id == "o" })
    }

    @Test
    fun briefShareReservesATaskForTomorrowWhenTodayIsFull() {
        assertEquals(4 to 2, briefShare(6, 10, 2))
        assertEquals(5 to 1, briefShare(6, 10, 1))
        assertEquals(2 to 1, briefShare(3, 10, 1))
        assertEquals(1 to 0, briefShare(3, 1, 0))
        assertEquals(0 to 2, briefShare(3, 0, 2))
    }

    @Test
    fun relativeTimeUsesRoundedBuckets() {
        val now = 1_000_000_000_000L
        assertEquals(RelativeTime.Now, relativeTimeParts(now - 10_000L, now))
        assertEquals(RelativeTime.Minutes(5), relativeTimeParts(now - 5 * 60_000L, now))
        assertEquals(RelativeTime.Hours(2), relativeTimeParts(now - 2 * 3_600_000L, now))
        assertEquals(RelativeTime.Days(3), relativeTimeParts(now - 3 * 86_400_000L, now))
        assertEquals(RelativeTime.Months(2), relativeTimeParts(now - 65 * 86_400_000L, now))
        assertNull(relativeTimeParts(0L, now))
        assertNull(relativeTimeParts(-1L, now))
    }

    @Test
    fun eventStartDayUsesUtcForAllDay() {
        val instant = Instant.parse("2026-12-27T15:00:00Z")
        assertEquals(LocalDate.of(2026, 12, 27), agendaEventStartDay(instant, true, zone))
        assertEquals(LocalDate.of(2026, 12, 28), agendaEventStartDay(instant, false, zone))
        assertNotNull(agendaEventStartDay(instant, false, ZoneOffset.UTC))
    }
}
