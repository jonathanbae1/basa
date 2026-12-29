package dev.basa.android.tasks

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiSubtask
import uniffi.basa_ffi.FfiTodo

class TaskChangesTest {
    private fun todo(
        id: String = "t1",
        title: String = "Review",
        list: String = "Work",
        done: Boolean = false,
        due: String? = "2026-12-28",
        time: String? = "15:00",
        reminder: Long? = 1000L,
        repeat: String = "weekly",
        subtasks: List<FfiSubtask> = listOf(FfiSubtask("one", true), FfiSubtask("two", false)),
        tags: List<String> = listOf("work"),
    ) = FfiTodo(
        id = id,
        title = title,
        notes = "notes",
        list = list,
        priority = 2u,
        tags = tags,
        pages = listOf("p1"),
        due = due,
        time = time,
        reminder = reminder,
        repeat = repeat,
        subtasks = subtasks,
        done = done,
        order = 3L,
    )

    @Test
    fun undoRestoresFullRepeatingBeforeImage() {
        val before = todo()
        val after = todo(
            due = "2027-01-04",
            reminder = 2000L,
            subtasks = listOf(FfiSubtask("one", false), FfiSubtask("two", false)),
            done = false,
        )
        val (saveBefore, saveAfter) = completionSwap(before, after)

        assertEquals(listOf(after), saveBefore.tasks)
        assertEquals(listOf(before), saveAfter.tasks)
        assertTrue(saveBefore.lists.isEmpty())
        assertTrue(saveAfter.lists.isEmpty())
        val restored = saveAfter.tasks.single()
        assertEquals("2026-12-28", restored.due)
        assertEquals(1000L, restored.reminder)
        assertEquals(before.subtasks, restored.subtasks)
        assertEquals("weekly", restored.repeat)
        assertEquals(before.tags, restored.tags)
        assertEquals(before.pages, restored.pages)
        assertEquals(before.priority, restored.priority)
        assertEquals(before.order, restored.order)
        assertFalse(restored.done)
    }

    @Test
    fun renameIncludesCompletedRows() {
        val open = todo(id = "open", title = "Open", done = false)
        val done = todo(id = "done", title = "Done", done = true)
        val other = todo(id = "other", list = "Home", done = false)
        val (before, after) = listRename(listOf(open, done, other), listOf("Work", "Home"), "Work", "Job")

        assertEquals(listOf(open, done), before.tasks)
        assertEquals(listOf("Work", "Home"), before.lists)
        assertEquals(listOf("open", "done"), after.tasks.map { it.id })
        assertTrue(after.tasks.all { it.list == "Job" })
        assertTrue(after.tasks[1].done)
        assertEquals(listOf("Job", "Home"), after.lists)
        assertFalse(after.tasks.any { it.id == "other" })
    }

    @Test
    fun removingAListMovesCompletedRowsToInbox() {
        val open = todo(id = "open", done = false)
        val done = todo(id = "done", done = true)
        val (before, after) = listRemoval(listOf(open, done), listOf("Work", "Home"), "Work")

        assertEquals(listOf(open, done), before.tasks)
        assertEquals(listOf("", ""), after.tasks.map { it.list })
        assertTrue(after.tasks[1].done)
        assertEquals(listOf("Home"), after.lists)
    }
}
