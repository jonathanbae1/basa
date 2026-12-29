package dev.basa.android.folders

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FolderLayoutTest {
    @Test
    fun defaultIsEmptyAndRoundTrips() {
        val layout = resolveFolder(emptyList())
        assertTrue(layout.isDefault())
        assertEquals(emptyList<String>(), layout.encode())
        assertEquals(
            FolderSection.entries.map { it to true },
            layout.sections,
        )
        assertEquals(FolderCover.Automatic, layout.cover)
        assertTrue(layout.icon)
        assertFalse(layout.wide)
        assertFalse(layout.cards)
    }

    @Test
    fun unknownEntriesAndKnownEntriesSurviveInOrder() {
        val stored = listOf(
            "connections",
            "-tasks",
            "pages",
            "-icon",
            "cover_orbit_text_00c0ffee",
            "header_wide",
            "pages_cards",
            "goals",
            "tasks_n5",
        )
        val layout = resolveFolder(stored)
        assertFalse(layout.icon)
        assertTrue(layout.wide)
        assertTrue(layout.cards)
        assertEquals(
            FolderCover.Drawn(FolderArt(FolderScene.Orbit, FolderInk.Character, 0x00c0ffeeu)),
            layout.cover,
        )
        assertEquals(listOf("goals", "tasks_n5"), layout.unknown)
        assertEquals(stored, layout.encode())
    }

    @Test
    fun repeatedSectionCountsOnceAndMissingOnesAreShownLast() {
        val layout = resolveFolder(listOf("tasks", "-tasks"))
        assertEquals(FolderSection.Tasks to true, layout.sections[0])
        assertEquals(FolderSection.Pages to true, layout.sections[1])
        assertEquals(FolderSection.Connections to true, layout.sections[2])
    }

    @Test
    fun choosingACoverReplacesUnknownCoverAndResetKeepsOtherUnknowns() {
        val stored = listOf("cover_cave_pixel_00000001", "goals")
        var layout = resolveFolder(stored)
        assertEquals(FolderCover.Automatic, layout.cover)
        assertEquals(stored, layout.encode())

        layout = layout.setCover(FolderCover.Hidden)
        assertEquals(listOf("cover_none", "goals"), layout.encode())

        layout = resolveFolder(stored).reset()
        assertTrue(layout.isDefault())
        assertEquals(listOf("goals"), layout.encode())
    }

    @Test
    fun movingASectionSkipsHiddenOnesAndStopsAtTheEnds() {
        var layout = FolderLayout().show(FolderSection.Tasks, false)
        assertFalse(layout.canMove(FolderSection.Pages, -1))
        layout = layout.shift(FolderSection.Pages, 1)
        assertEquals(FolderSection.Pages, layout.sections[2].first)
        assertFalse(layout.canMove(FolderSection.Pages, 1))
        assertTrue(layout.canMove(FolderSection.Pages, -1))
        assertEquals(FolderSection.Connections, layout.sections[0].first)
        assertEquals(listOf(FolderSection.Connections, FolderSection.Pages), layout.visibleSections())
        assertEquals(listOf(FolderSection.Tasks), layout.hiddenSections())
        assertTrue(layout.encode().contains("-tasks"))
    }

    @Test
    fun resetKeepsUnknownsUnlikeKnownEntries() {
        val layout = resolveFolder(listOf("pages", "-icon", "header_wide", "pages_cards", "goals"))
        assertEquals(listOf("goals"), layout.reset().encode())
    }
}
