package dev.basa.android.home

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiPageNode

class PageTreeTest {
    private fun node(
        id: String,
        parent: String?,
        title: String,
        depth: UInt,
        folder: Boolean = false,
    ) = FfiPageNode(
        id = id,
        parentId = parent,
        path = "$id.md",
        title = title,
        icon = null,
        kind = FfiPageKind.PAGE,
        depth = depth,
        hasFile = !folder,
        isFolder = folder,
    )

    private fun tree(): List<FfiPageNode> = listOf(
        node("root", null, "Root", 0u, folder = true),
        node("a", "root", "Project 10", 1u),
        node("a1", "a", "Child A1", 2u),
        node("a2", "a", "Child A2", 2u),
        node("a2x", "a2", "Grandchild", 3u),
        node("b", "root", "Project 2", 1u),
        node("c", null, "Solo", 0u),
        node("c1", "c", "Solo child", 1u),
    )

    @Test
    fun ancestorsDescendantsAndBelowFollowPreorder() {
        val tree = PageTree(tree())
        assertEquals(listOf("root", "a", "a2"), tree.ancestors("a2x").map { it.id })
        assertEquals(emptyList<String>(), tree.ancestors("root").map { it.id })
        assertEquals(emptyList<String>(), tree.ancestors("missing"))
        assertEquals(listOf("a1", "a2", "a2x"), tree.descendants("a").map { it.id })
        assertEquals(listOf("a2x"), tree.descendants("a2").map { it.id })
        assertEquals(emptyList<String>(), tree.descendants("a1"))
        assertEquals(3, tree.below("a"))
        assertEquals(1, tree.below("a2"))
        assertEquals(0, tree.below("missing"))
        assertTrue(tree.hasChildren("a"))
        assertFalse(tree.hasChildren("a1"))
        assertEquals("Root / Project 10 / Child A2", tree.pathOf("a2x"))
    }

    @Test
    fun orderedKeepsFavoriteAndRecentOrderAndDropsStale() {
        val tree = PageTree(tree())
        assertEquals(listOf("b", "a2", "root"), tree.ordered(listOf("b", "a2", "missing", "root")).map { it.id })
        assertEquals(emptyList<String>(), tree.ordered(emptyList()))
    }

    @Test
    fun alphabeticalSortsNaturallyWithinSiblingGroupsAndPreservesSubtrees() {
        val sorted = PageTree(tree()).alphabetical()
        assertEquals(listOf("root", "b", "a", "a1", "a2", "a2x", "c", "c1"), sorted.map { it.id })
        // Natural numeric order puts Project 2 before Project 10.
        assertEquals(listOf("Root", "Project 2", "Project 10", "Child A1", "Child A2", "Grandchild", "Solo", "Solo child"), sorted.map { it.title })
        val tree = PageTree(sorted)
        assertEquals(listOf("a1", "a2", "a2x"), tree.descendants("a").map { it.id })
    }

    @Test
    fun alphabeticalWorksOnFocusedSubtreeDepth() {
        val focused = listOf(
            node("folder", "outside", "Folder", 3u, folder = true),
            node("x", "folder", "B", 4u),
            node("y", "folder", "A", 4u),
            node("y1", "y", "2", 5u),
        )
        val sorted = PageTree(focused).alphabetical()
        assertEquals(listOf("folder", "y", "y1", "x"), sorted.map { it.id })
        val tree = PageTree(focused)
        assertEquals(1, tree.below("y"))
        assertTrue(tree.descendants("folder").map { it.id }.containsAll(listOf("y", "y1", "x")))
    }
}
