package dev.basa.android.inbox

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiAgentChange
import uniffi.basa_ffi.FfiReviewId
import uniffi.basa_ffi.FfiReviewItem
import uniffi.basa_ffi.FfiReviewMarkResult
import uniffi.basa_ffi.FfiReviewAction
import uniffi.basa_ffi.FfiAssistantOperation
import uniffi.basa_ffi.FfiAssistantOrigin
import uniffi.basa_ffi.FfiAssistantEditState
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

    private fun FfiAgentChange.row(mark: FfiInboxState = FfiInboxState.UNREAD) = FfiReviewItem(
        id = FfiReviewId.JournalChange("$pageId@$newRevision"), pageId = pageId, tMs = tMs,
        title = title, path = path, writer = writer, mark = mark, change = this, action = null,
    )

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
        val items = buildFeed(changes.map { it.row() }, route)
        assertEquals(listOf("page-a@r100", "page-a@r200"), items.map { (it.id as FfiReviewId.JournalChange).key })

        // A route with plain decimal milliseconds parses the same.
        val swift = "run:1700000000000.0:1700000000000.0:Writer-1"
        val scoped = buildFeed(
            listOf(change(writer = "Writer-1", tMs = 1700000000000uL).row()),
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
        val items = buildFeed(changes.map { it.row() }, route)
        assertEquals(1, items.size)
        assertEquals("a", items.single().row.writer)

        val page = buildFeed(changes.map { it.row() }, "All:page-a")
        assertEquals(1, page.size)
        assertEquals("b", page.single().row.writer)
    }

    @Test
    fun mixedKeepAllRetainsTaggedIdentitiesAndNeverGroupsUnrelatedTasks() {
        fun action(id: String, page: String?, operation: FfiAssistantOperation) = FfiReviewItem(
            id = FfiReviewId.AssistantAction(id), pageId = page, tMs = 20uL, title = "Notes", path = null,
            writer = "basa-agent", mark = FfiInboxState.UNREAD, change = null,
            action = FfiReviewAction(
                editId = id, operation = operation, origin = FfiAssistantOrigin.CONVERSATION,
                state = FfiAssistantEditState.APPLIED, summary = "Done", destination = null,
                createsPage = false, warnings = emptyList(), needsAttention = false,
            ),
        )
        val journal = change().row()
        val trash = action("page-a@rev-1", "page-a", FfiAssistantOperation.TRASH)
        val task = action("task", null, FfiAssistantOperation.PERSONAL_TASK)
        val rows = listOf(journal, trash, task, task.copy(id = FfiReviewId.AssistantAction("other"), mark = FfiInboxState.CLEARED))
        val groups = groupByPage(buildFeed(rows, null))
        assertEquals(3, groups.size)
        assertEquals(listOf(journal.id, trash.id), groups.first().unreadKeys)
        assertEquals(listOf(task.id), groups[1].unreadKeys)
        assertTrue(groups.last().unreadKeys.isEmpty())
        assertEquals(3, unreadCount(rows))
    }

    @Test
    fun undoClearRestoresOnlyChangedItemsToTheirExactPreviousMarks() {
        val revision = FfiReviewId.JournalChange("notes@r1")
        val trash = FfiReviewId.AssistantAction("trash")
        val task = FfiReviewId.AssistantAction("task")
        val failure = FfiReviewId.AssistantAction("unavailable")
        val groups = clearedGroups(listOf(
            FfiReviewMarkResult(revision, FfiInboxState.UNREAD, null),
            FfiReviewMarkResult(trash, FfiInboxState.READ, null),
            FfiReviewMarkResult(task, FfiInboxState.CLEARED, null),
            FfiReviewMarkResult(failure, FfiInboxState.UNREAD, "not found"),
        ))
        assertEquals(mapOf(FfiInboxState.UNREAD to listOf(revision), FfiInboxState.READ to listOf(trash)), groups)
    }

    @Test
    fun pageRouteHonorsCapturedFilterAndMalformedRoutesNeverWiden() {
        val changes = listOf(
            change(revision = "unread", tMs = 300uL),
            change(revision = "cleared", tMs = 200uL),
            change(revision = "read", tMs = 100uL),
            change(pageId = "page-b", revision = "other", tMs = 50uL),
        )
        val feed = changes.map { it.row(when (it.newRevision) {
            "cleared" -> FfiInboxState.CLEARED
            "read" -> FfiInboxState.READ
            else -> FfiInboxState.UNREAD
        }) }
        assertEquals(
            listOf("page-a@unread", "page-a@read"),
            buildFeed(feed, "All:page-a").map { (it.id as FfiReviewId.JournalChange).key },
        )
        assertEquals(listOf("page-a@unread"), buildFeed(feed, "Unread:page-a").map { (it.id as FfiReviewId.JournalChange).key })
        assertEquals(listOf("page-a@cleared"), buildFeed(feed, "Cleared:page-a").map { (it.id as FfiReviewId.JournalChange).key })
        assertEquals(
            listOf("page-a@unread", "page-a@cleared", "page-a@read"),
            buildFeed(feed, "page-a").map { (it.id as FfiReviewId.JournalChange).key },
        )

        assertTrue(buildFeed(feed, "Nonsense:page-a").isEmpty())
        assertTrue(buildFeed(feed, "All:").isEmpty())
        assertTrue(buildFeed(feed, "run:broken").isEmpty())
        assertTrue(buildFeed(feed, "run:10:5:writer").isEmpty())
    }

    @Test
    fun groupsPreserveFirstAppearanceAndActionsClassify() {
        val changes = listOf(
            change(pageId = "page-a", revision = "a1", tMs = 300uL, old = null, title = ""),
            change(pageId = "page-b", revision = "b1", tMs = 250uL, kind = "merged"),
            change(pageId = "page-a", revision = "a2", tMs = 200uL),
            change(pageId = "page-b", revision = "b2", tMs = 150uL, kind = "created"),
        )
        val items = buildFeed(changes.map { it.row() }, null)
        val groups = groupByPage(items)
        assertEquals(listOf("page-a", "page-b"), groups.map { it.pageId })
        assertEquals(listOf("a1", "a2"), groups[0].items.map { it.row.change?.newRevision })
        assertEquals(listOf("b1", "b2"), groups[1].items.map { it.row.change?.newRevision })
        assertEquals(ReviewAction.Created, actionOf(requireNotNull(items[0].row.change)))
        assertEquals("notes/notes.md", items[0].title)
        assertEquals(ReviewAction.Merged, actionOf(requireNotNull(items[1].row.change)))
        assertEquals(ReviewAction.Edited, actionOf(requireNotNull(items[2].row.change)))
        assertEquals(ReviewAction.Edited, actionOf(requireNotNull(items[3].row.change)))
    }

    @Test
    fun missingStateDefaultsToUnreadAndFilterMatchesTheRouteNames() {
        val changes = listOf(change(revision = "new"))
        val items = buildFeed(changes.map { it.row() }, null)
        assertEquals(FfiInboxState.UNREAD, items.single().state)
        assertTrue(items.single().needsReview)
        assertEquals(ReviewFilter.All, ReviewFilter.fromRoute("All"))
        assertEquals(ReviewFilter.Unread, ReviewFilter.fromRoute("Unread"))
        assertEquals(ReviewFilter.Cleared, ReviewFilter.fromRoute("Cleared"))
        assertNull(ReviewFilter.fromRoute("all"))
    }
}
