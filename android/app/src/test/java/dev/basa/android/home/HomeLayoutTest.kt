package dev.basa.android.home

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HomeLayoutTest {
    private fun visible(layout: HomeLayout): List<String> = layout.visible.map { it.id }

    @Test
    fun untouchedWorkspacesStartWithNotebookCanvas() {
        val layout = resolveHome(emptyList())
        assertEquals(listOf("daily", "continue", "pinned", "brief", "balance", "rhythm"), visible(layout))
        assertEquals(HomeTemplate.NOTEBOOK, layout.template)
        val balance = layout.options(HomeSection.BALANCE)
        assertEquals(HomePlace.MIDDLE, balance.place)
        assertTrue(balance.bars)
        assertTrue(layout.options(HomeSection.RHYTHM).bars)
        assertEquals(HomePlace.RIGHT, layout.options(HomeSection.CONTINUE).place)
        assertEquals(5, layout.options(HomeSection.CONTINUE).limit)
        assertEquals(HomePlace.FULL, layout.options(HomeSection.PINNED).place)
        assertEquals(emptyList<String>(), layout.encode())
    }

    @Test
    fun templateSwitchKeepsFutureTokensAndHidesOmittedDefaults() {
        val stored = listOf("future", "pages_bars_futurestyle", "gone", "-today")
        for (template in HomeTemplate.values()) {
            val switched = resolveHome(stored).using(template)
            assertEquals(template, switched.template)
            assertTrue(switched.encode().contains("future"))
            assertTrue(switched.encode().contains("gone"))
            assertTrue(switched.encode().contains("pages_futurestyle"))
            assertEquals(template, HomeTemplate.current(switched.encode()))
            assertTrue(switched.valid())
        }
        val desk = resolveHome(emptyList()).using(HomeTemplate.DESK)
        assertEquals(listOf("focus", "continue", "outlook", "pinned", "pages"), visible(desk))
        assertEquals(3, desk.options(HomeSection.OUTLOOK).limit)
        assertEquals(HomePlace.RIGHT, desk.options(HomeSection.CONTINUE).place)
        val horizon = resolveHome(emptyList()).using(HomeTemplate.HORIZON)
        assertEquals(listOf("board", "continue", "pages", "pinned", "balance"), visible(horizon))
        assertEquals(HomePlace.LEFT, horizon.options(HomeSection.CONTINUE).place)
        assertTrue(horizon.options(HomeSection.BALANCE).bars)
        assertFalse(horizon.encode() == emptyList<String>())
    }

    @Test
    fun savedOrderWinsAndMissingSectionsFollow() {
        val stored = listOf("-today", "tasks")
        val layout = resolveHome(stored)
        assertEquals(stored, layout.encode())
        val sections = layout.entries.map { it.section.id }
        assertEquals(
            listOf(
                "today", "tasks", "continue", "week", "upcoming", "pinned", "pages",
                "activity", "onThisDay", "balance", "daily", "brief", "rhythm", "focus", "outlook", "board",
            ),
            sections,
        )
        assertFalse(layout.entries.first().shown)
        assertNull(HomeTemplate.current(layout.encode()))
    }

    @Test
    fun unknownAndRepeatedIdsAreIgnoredButPreservedOnSave() {
        val stored = listOf("gone", "pinned", "-pinned", "-", "today_full")
        val layout = resolveHome(stored)
        val entries = layout.entries
        assertEquals(HomeSection.PINNED, entries.first().section)
        assertTrue(entries.first().shown)
        assertEquals(1, entries.count { it.section == HomeSection.PINNED })
        assertEquals(stored, layout.encode())
        assertFalse(layout.valid())
    }

    @Test
    fun reorderingKeepsOptionsAndEntriesOfOtherBuilds() {
        val stored = listOf("-future", "tasks", "tasks_n12", "gone")
        val toggled = resolveHome(stored).toggled(HomeSection.TASKS)
        val saved = toggled.encode()
        assertEquals(listOf("-tasks", "continue"), saved.take(2))
        assertEquals(listOf("-future", "tasks_n12", "gone"), saved.takeLast(3))
        assertEquals(saved, resolveHome(saved).encode())
    }

    @Test
    fun optionsRoundTripAndDefaultsAreNotStored() {
        val stored = listOf("pages", "pages_bars_later", "today")
        val chosen = resolveHome(stored).options(HomeSection.PAGES).copy(
            place = HomePlace.FULL,
            metric = HomeMetric.NOTES,
        )
        assertTrue(resolveHome(stored).options(HomeSection.PAGES).bars)
        assertEquals(
            listOf("pages", "today", "pages_full_bars_notes_later"),
            HomeLayoutCodec.configure(stored, HomeSection.PAGES, chosen),
        )
        val configured = resolveHome(stored).configured(HomeSection.PAGES, chosen)
        assertEquals(chosen, resolveHome(configured.encode()).options(HomeSection.PAGES))
        assertTrue(configured.encode().contains("pages_full_bars_notes_later"))
        assertTrue(configured.encode().contains("pages_bars_later") == false)

        val narrow = resolveHome(emptyList()).options(HomeSection.CONTINUE).copy(place = HomePlace.LEFT)
        val changed = resolveHome(emptyList()).configured(HomeSection.CONTINUE, narrow).encode()
        assertEquals(narrow, resolveHome(changed).options(HomeSection.CONTINUE))
        assertEquals(visible(resolveHome(emptyList())), visible(resolveHome(changed)))
    }

    @Test
    fun optionsASectionDoesNotOfferAreIgnored() {
        val stored = listOf("today_bars_notes_n7_n", "week_n12")
        assertEquals(HomeSection.TODAY.defaults, resolveHome(stored).options(HomeSection.TODAY))
        assertEquals(HomeSection.WEEK.defaults, resolveHome(stored).options(HomeSection.WEEK))
        assertTrue(resolveHome(stored).encode().contains("today_bars_notes_n7_n"))
    }

    @Test
    fun moveTargetsNearestVisibleSameColumnOrFullWidth() {
        val layout = resolveHome(listOf("continue"))
        val place = { section: HomeSection -> layout.options(section).place }
        assertEquals(HomeSection.UPCOMING, layout.neighbour(HomeSection.TODAY, true, place))
        assertEquals(HomeSection.CONTINUE, layout.neighbour(HomeSection.TODAY, false, place))
        assertNull(layout.neighbour(HomeSection.TASKS, true, place))
        assertEquals(HomeSection.TODAY, layout.neighbour(HomeSection.CONTINUE, true, place))
        val hidden = layout.withShown(HomeSection.UPCOMING, false)
        val hiddenPlace = { section: HomeSection -> hidden.options(section).place }
        assertEquals(HomeSection.TASKS, hidden.neighbour(HomeSection.TODAY, true, hiddenPlace))
        val single = layout.neighbour(HomeSection.TODAY, true) { HomePlace.FULL }
        assertEquals(HomeSection.WEEK, single)
    }

    @Test
    fun movedSectionTakesTargetPlaceAndRotatesInterveningEntries() {
        val layout = resolveHome(listOf("continue"))
        val moved = layout.moved(HomeSection.CONTINUE, HomeSection.WEEK)
        val order = moved.entries.map { it.section.id }
        assertEquals(listOf("today", "week", "continue"), order.take(3))
        val back = moved.moved(HomeSection.CONTINUE, HomeSection.TODAY)
        assertEquals(layout.entries.map { it.section.id }, back.entries.map { it.section.id })
    }

    @Test
    fun resetReturnsEmptyUnlessUnknownsMustSurvive() {
        val custom = resolveHome(listOf("-today", "tasks"))
        assertEquals(emptyList<String>(), custom.reset().encode())
        assertEquals(visible(resolveHome(emptyList())), visible(custom.reset()))

        val withUnknown = resolveHome(listOf("-today", "future", "tasks_n12_futurepick", "pages_bars_futurestyle"))
        val reset = withUnknown.reset()
        assertEquals(HomeTemplate.NOTEBOOK, reset.template)
        val saved = reset.encode()
        assertTrue(saved.contains("future"))
        assertTrue(saved.contains("tasks_futurepick"))
        assertTrue(saved.contains("pages_futurestyle"))
        assertTrue(reset.valid())
    }

    @Test
    fun validLayoutRefusesInvalidButPreservesUnknowns() {
        assertTrue(HomeLayoutCodec.valid(emptyList()))
        assertFalse(HomeLayoutCodec.valid(listOf("-")))
        assertFalse(HomeLayoutCodec.valid(listOf("bad-id")))
        assertFalse(HomeLayoutCodec.valid(listOf("tasks", "-tasks")))
        assertFalse(HomeLayoutCodec.valid(List(33) { "id$it" }))
        assertFalse(HomeLayoutCodec.valid(listOf("a".repeat(65))))
        assertTrue(HomeLayoutCodec.valid(listOf("-tasks", "tasks_n12", "template_desk")))

        val invalid = resolveHome(listOf("bad-id"))
        assertFalse(invalid.valid())
        assertEquals(listOf("bad-id"), invalid.encode())
    }

    @Test
    fun explicitLimitIsOnlyReportedWhenConfigured() {
        assertNull(resolveHome(emptyList()).explicitLimit(HomeSection.TASKS))
        val configured = resolveHome(listOf("tasks_n3"))
        assertEquals(3, configured.explicitLimit(HomeSection.TASKS))
        assertEquals(3, configured.options(HomeSection.TASKS).limit)
    }

    @Test
    fun noOpStaysByteForByteUnchanged() {
        val stored = listOf("tasks", "tasks_n12", "future")
        val layout = resolveHome(stored)
        assertEquals(stored, layout.encode())
        val roundTrip = layout.toggled(HomeSection.TASKS).toggled(HomeSection.TASKS)
        assertEquals(stored, roundTrip.encode())
    }
}
