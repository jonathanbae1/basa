package dev.basa.android.library

import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiPageKind

class PagePickerTest {
    private fun page(
        id: String,
        parentId: String?,
        title: String,
        depth: Int,
        kind: FfiPageKind = FfiPageKind.PAGE,
        isFolder: Boolean = false,
    ) = PickerPage(
        id = id,
        parentId = parentId,
        title = title,
        path = if (parentId == null) "$title.md" else "Parent/$title.md",
        depth = depth,
        kind = kind,
        isFolder = isFolder,
        icon = null,
    )

    @Test
    fun childMatchingSearchStaysExcludedUnderSelectedParent() {
        val pages = listOf(
            page("a", null, "Parent", 0),
            page("b", "a", "Beta", 1),
            page("c", "b", "Gamma", 2),
            page("d", "a", "Delta", 1),
            page("e", null, "Beta outside", 0),
        )
        val moving = setOf("a")

        val beta = moveDestinations(pages, moving, "beta", Locale.ROOT)
        assertEquals(listOf("e"), beta.map { it.id })

        val gamma = moveDestinations(pages, moving, "gamma", Locale.ROOT)
        assertTrue(gamma.isEmpty())

        val all = moveDestinations(pages, moving, "", Locale.ROOT)
        assertEquals(listOf("e"), all.map { it.id })
    }

    @Test
    fun folderSelectionKeepsOnlyFolderDestinationsAndDropsCanvasAndDatabase() {
        val pages = listOf(
            page("moving", null, "Move me", 0, isFolder = true),
            page("child", "moving", "Child folder", 1, isFolder = true),
            page("folder", null, "Other folder", 0, isFolder = true),
            page("note", null, "Note", 0),
            page("canvas", null, "Canvas", 0, kind = FfiPageKind.CANVAS, isFolder = true),
            page("db", null, "Database", 0, kind = FfiPageKind.DATABASE, isFolder = true),
        )

        val destinations = moveDestinations(pages, setOf("moving"), "", Locale.ROOT)
        assertEquals(listOf("folder"), destinations.map { it.id })
    }

    @Test
    fun databaseRowHasNoDestination() {
        val pages = listOf(
            page("db", null, "Table", 0, kind = FfiPageKind.DATABASE),
            page("row", "db", "Row", 1),
            page("folder", null, "Folder", 0, isFolder = true),
        )
        val moving = setOf("row")
        assertTrue(movingDatabaseRow(pages, moving))
        assertTrue(moveDestinations(pages, moving, "", Locale.ROOT).isEmpty())
        assertFalse(movingDatabaseRow(pages, setOf("folder")))
    }

    @Test
    fun mixedRootsStillAllowTopLevel() {
        val pages = listOf(
            page("root", null, "Root", 0),
            page("one", "p1", "One", 1),
            page("one-sibling", "p1", "Sibling", 1),
            page("two", "p2", "Two", 1),
            page("other-root", null, "Other root", 0),
        )

        val mixedParents = moveParent(pages, listOf("one", "two"), currentKnown = false, current = null)
        assertFalse(mixedParents.known)

        val mixedRootLevel = moveParent(pages, listOf("root", "one"), currentKnown = false, current = null)
        assertFalse(mixedRootLevel.known)

        val sharedParent = moveParent(pages, listOf("one", "one-sibling"), currentKnown = false, current = null)
        assertTrue(sharedParent.known)
        assertEquals("p1", sharedParent.id)

        val allRoots = moveParent(pages, listOf("root", "other-root"), currentKnown = false, current = null)
        assertTrue(allRoots.known)
        assertEquals(null, allRoots.id)

        val singleRoot = moveParent(pages, listOf("root"), currentKnown = false, current = null)
        assertTrue(singleRoot.known)
        assertEquals(null, singleRoot.id)
    }

    @Test
    fun explicitCurrentDistinguishesKnownRootFromUnknownAndMixed() {
        val pages = listOf(page("p", "parent", "Page", 1))

        val explicitRoot = moveParent(pages, emptyList(), currentKnown = true, current = null)
        assertTrue(explicitRoot.known)
        assertEquals(null, explicitRoot.id)

        val explicitParent = moveParent(pages, emptyList(), currentKnown = true, current = "parent")
        assertTrue(explicitParent.known)
        assertEquals("parent", explicitParent.id)

        val unknown = moveParent(pages, emptyList(), currentKnown = false, current = null)
        assertFalse(unknown.known)
    }

    @Test
    fun genericPickerExcludesIdsBeforeSearch() {
        val pages = listOf(page("a", null, "Alpha", 0), page("b", null, "Alpine", 0))
        val result = pickPages(pages, setOf("a"), "al", Locale.ROOT)
        assertEquals(listOf("b"), result.map { it.id })
    }

    @Test
    fun propertiesReadSchemaOptionsBooleansAndNestedValues() {
        val mirror = """
            [
              {"id":"db","path":"DB.md","kind":"database","database":{"properties":[
                {"id":"status","name":"Status","type":"select","options":[{"id":"todo","name":"To do","color":"red"}]},
                {"id":"flag","name":"Flag","type":"checkbox","options":[]},
                {"id":"count","name":"Count","type":"number","options":[]},
                {"id":"tags","name":"Labels","type":"multiSelect","options":[{"id":"a","name":"Alpha","color":"x"}]}
              ],"views":[]}},
              {"id":"row","path":"DB/Row.md","parent":"db","tags":["one","two"],
               "properties":{"status":"todo","flag":true,"count":0,"tags":["a","unknown"],
                             "extra":{"b":2,"a":"z"},"empty":null,"list":[1,false,"a"]},
               "hideTasks":true,"createdAt":1700000000000.0,"updatedAt":1700000001000.0,"revision":"abc"}
            ]
        """.trimIndent()

        val details = parsePageProperties(mirror, "row", "Yes", "No") ?: error("missing details")
        assertEquals("DB/Row.md", details.path)
        assertEquals(listOf("one", "two"), details.tags)
        assertEquals("abc", details.revision)
        assertTrue(details.hideTasks)
        assertEquals(
            listOf("count", "extra", "flag", "list", "status", "tags"),
            details.fields.map { it.key },
        )
        assertEquals("Count", details.fields.first { it.key == "count" }.name)
        assertEquals("0", details.fields.first { it.key == "count" }.value)
        assertEquals("a: z, b: 2", details.fields.first { it.key == "extra" }.value)
        assertEquals("Yes", details.fields.first { it.key == "flag" }.value)
        assertEquals("1, No, a", details.fields.first { it.key == "list" }.value)
        assertEquals("To do", details.fields.first { it.key == "status" }.value)
        assertEquals("Labels", details.fields.first { it.key == "tags" }.name)
        assertEquals("Alpha, unknown", details.fields.first { it.key == "tags" }.value)
        assertEquals(null, parsePageProperties(mirror, "missing", "Yes", "No"))
    }
}
