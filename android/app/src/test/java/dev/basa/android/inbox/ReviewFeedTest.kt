package dev.basa.android.inbox

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiAgentChange
import uniffi.basa_ffi.FfiInboxEntry
import uniffi.basa_ffi.FfiInboxState

class ReviewFeedTest {
    private fun change(
        pageId: String = "page-a",
        revision: String? = "rev-1",
        writer: String = "assistant:notes",
        tMs: ULong = 100uL,
        old: String? = "rev-0",
        kind: String = "applied",
        title: String = "Notes",
        path: String = "notes/notes.md",
    ): FfiAgentChange = FfiAgentChange(
        pageId = pageId,
        title = title,
        path = path,
        tMs = tMs,
        writer = writer,
        kind = kind,
        oldRevision = old,
        newRevision = revision,
    )

    private fun entry(key: String, state: FfiInboxState): FfiInboxEntry =
        FfiInboxEntry(key = key, state = state, changeMs = 100uL)

    @Test
    fun runRouteKeepsColonsInWriterAndParsesSwiftDecimalsInclusively() {
        val route = runRoute("assistant:notes", 100.0, 200.0)
        assertEquals("run:100.0:200.0:assistant:notes", route)
        val changes = listOf(
            change(revision = "r100", tMs = 100uL),
            change(revision = "r200", tMs = 200uL),
            change(revision = "r201", tMs = 201uL),
            change(revision = "rother", tMs = 150uL, writer = "assistant:other"),
        )
        val items = buildFeed(changes, emptyList(), route)
        assertEquals(listOf("page-a@r100", "page-a@r200"), items.map { it.key })

        // A route with plain decimal milliseconds parses the same.
        val swift = "run:1700000000000.0:1700000000000.0:Writer-1"
        val scoped = buildFeed(
            listOf(change(writer = "Writer-1", tMs = 1700000000000uL)),
            emptyList(),
            swift,
        )
        assertEquals(1, scoped.size)
    }

    @Test
    fun runRouteRejectsReversedOrNonFiniteRanges() {
        assertNull(runRoute("agent", 200.0, 100.0))
        assertNull(runRoute("agent", Double.NaN, 100.0))
        assertNull(runRoute("agent", 0.0, Double.POSITIVE_INFINITY))
        assertNull(runRoute("agent", -1.0, 100.0))
        assertNull(runRoute("", 0.0, 100.0))
        assertTrue(parseScope("run:200:100:agent") is ReviewScope.Invalid)
        assertTrue(parseScope("run:nan:100:agent") is ReviewScope.Invalid)
        assertTrue(parseScope("run:0:1") is ReviewScope.Invalid)
    }

    @Test
    fun scopeFiltersBeforeFirstByKeyDedup() {
        // Same key appears under two writers. Deduping before scoping would keep the newer entry
        // from writer B and drop the in-scope writer A entry.
        val changes = listOf(
            change(revision = "same", writer = "b", tMs = 300uL),
            change(revision = "same", writer = "a", tMs = 200uL),
        )
        val route = runRoute("a", 0.0, 250.0)!!
        val items = buildFeed(changes, emptyList(), route)
        assertEquals(1, items.size)
        assertEquals("a", items.single().change.writer)

        val page = buildFeed(changes, emptyList(), "All:page-a")
        assertEquals(1, page.size)
        assertEquals("b", page.single().change.writer)
    }

    @Test
    fun removedAndClearedNeverCountAsNeedsReviewOrEnterKeepAll() {
        val changes = listOf(
            change(revision = "unread", tMs = 400uL),
            change(revision = "cleared", tMs = 300uL),
            change(revision = "read", tMs = 200uL),
            change(revision = null, tMs = 100uL, old = "rev-0"),
        )
        val states = listOf(
            entry("page-a@cleared", FfiInboxState.CLEARED),
            entry("page-a@read", FfiInboxState.READ),
        )
        val items = buildFeed(changes, states, null)
        assertEquals(4, items.size)
        val keepAll = groupByPage(items).single().unreadKeys
        assertEquals(listOf("page-a@unread"), keepAll)
        assertEquals(1, unreadCount(changes, states))
        assertEquals(listOf(listOf("page-a@unread"), listOf("page-a@read")), listOf(
            groupByPage(items).single().items.filter { it.needsReview && it.state == FfiInboxState.UNREAD }.map { it.key },
            groupByPage(items).single().items.filter { it.state == FfiInboxState.READ }.map { it.key },
        ))
        // Removed changes have a synthetic display key and default to unread for reading, but
        // still never need review: there is no revision to keep.
        val removed = items.first { it.change.newRevision == null }
        assertEquals("page-a@removed-100", removed.key)
        assertEquals(ReviewAction.Removed, removed.action)
        assertFalse(removed.needsReview)
    }

    @Test
    fun pageRouteHonorsCapturedFilterAndMalformedRoutesNeverWiden() {
        val changes = listOf(
            change(revision = "unread", tMs = 300uL),
            change(revision = "cleared", tMs = 200uL),
            change(revision = "read", tMs = 100uL),
            change(pageId = "page-b", revision = "other", tMs = 50uL),
        )
        val states = listOf(
            entry("page-a@cleared", FfiInboxState.CLEARED),
            entry("page-a@read", FfiInboxState.READ),
        )
        assertEquals(
            listOf("page-a@unread", "page-a@read"),
            buildFeed(changes, states, "All:page-a").map { it.key },
        )
        assertEquals(listOf("page-a@unread"), buildFeed(changes, states, "Unread:page-a").map { it.key })
        assertEquals(listOf("page-a@cleared"), buildFeed(changes, states, "Cleared:page-a").map { it.key })
        assertEquals(
            listOf("page-a@unread", "page-a@cleared", "page-a@read"),
            buildFeed(changes, states, "page-a").map { it.key },
        )

        assertTrue(buildFeed(changes, states, "Nonsense:page-a").isEmpty())
        assertTrue(buildFeed(changes, states, "All:").isEmpty())
        assertTrue(buildFeed(changes, states, "run:broken").isEmpty())
        assertTrue(buildFeed(changes, states, "run:10:5:writer").isEmpty())
    }

    @Test
    fun groupsPreserveFirstAppearanceAndActionsClassify() {
        val changes = listOf(
            change(pageId = "page-a", revision = "a1", tMs = 300uL, old = null, title = ""),
            change(pageId = "page-b", revision = "b1", tMs = 250uL, kind = "merged"),
            change(pageId = "page-a", revision = "a2", tMs = 200uL),
            change(pageId = "page-b", revision = "b2", tMs = 150uL, kind = "created"),
        )
        val items = buildFeed(changes, emptyList(), null)
        val groups = groupByPage(items)
        assertEquals(listOf("page-a", "page-b"), groups.map { it.pageId })
        assertEquals(listOf("a1", "a2"), groups[0].items.map { it.change.newRevision })
        assertEquals(listOf("b1", "b2"), groups[1].items.map { it.change.newRevision })
        assertEquals(ReviewAction.Created, items[0].action)
        assertEquals("notes/notes.md", pageTitle(items[0].change))
        assertEquals(ReviewAction.Merged, items[1].action)
        assertEquals(ReviewAction.Edited, items[2].action)
        assertEquals(ReviewAction.Edited, items[3].action)
    }

    @Test
    fun missingStateDefaultsToUnreadAndFilterMatchesTheRouteNames() {
        val changes = listOf(change(revision = "new"))
        val items = buildFeed(changes, emptyList(), null)
        assertEquals(FfiInboxState.UNREAD, items.single().state)
        assertTrue(items.single().needsReview)
        assertEquals(ReviewFilter.All, ReviewFilter.fromRoute("All"))
        assertEquals(ReviewFilter.Unread, ReviewFilter.fromRoute("Unread"))
        assertEquals(ReviewFilter.Cleared, ReviewFilter.fromRoute("Cleared"))
        assertNull(ReviewFilter.fromRoute("all"))
    }
}
