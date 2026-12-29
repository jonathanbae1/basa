package dev.basa.android.tasks

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo

class TaskItemsTest {
    private fun own(
        id: String,
        title: String = id,
        due: String? = null,
        list: String = "",
        tags: List<String> = emptyList(),
        done: Boolean = false,
        order: Long = 0,
        priority: UByte = 0u,
    ) = FfiTodo(
        id = id,
        title = title,
        notes = "",
        list = list,
        priority = priority,
        tags = tags,
        pages = emptyList(),
        due = due,
        time = null,
        reminder = null,
        repeat = "",
        subtasks = emptyList(),
        done = done,
        order = order,
    )

    private fun page(
        pageId: String,
        index: UInt,
        text: String,
        due: String? = null,
        ownTags: List<String> = emptyList(),
        pageTags: List<String> = emptyList(),
    ): FfiTask {
        val seen = LinkedHashSet<String>()
        for (tag in ownTags + pageTags) seen.add(tag.lowercase())
        val tags = LinkedHashSet<String>()
        for (tag in ownTags + pageTags) {
            val key = tag.lowercase()
            if (key in seen && tags.none { it.lowercase() == key }) tags.add(tag)
        }
        return FfiTask(
            pageId = pageId,
            pageTitle = "Page $pageId",
            pageIcon = null,
            index = index,
            text = text,
            due = due,
            remindAt = null,
            tags = tags.toList(),
            ownTags = ownTags,
            pageTags = pageTags,
            checked = false,
        )
    }

    @Test
    fun todayIncludesOverdue() {
        val today = "2026-12-28"
        val filter = TaskFilter(scope = TaskScope.Today)
        val overdue = TaskItem.Own(own("overdue", due = "2026-12-27"))
        val dueToday = TaskItem.Own(own("today", due = today))
        val future = TaskItem.Own(own("future", due = "2026-12-29"))
        val undated = TaskItem.Own(own("undated"))

        assertTrue(filter.includes(overdue, today))
        assertTrue(filter.includes(dueToday, today))
        assertFalse(filter.includes(future, today))
        assertFalse(filter.includes(undated, today))
        assertFalse(
            TaskFilter(scope = TaskScope.Today).includes(
                TaskItem.Own(own("done", due = "2026-12-27", done = true)),
                today,
            ),
        )
    }

    @Test
    fun inheritedTagsDoNotDuplicateSections() {
        val today = "2026-12-28"
        val first = TaskItem.Page(page("a", 0u, "one", ownTags = listOf("Work"), pageTags = listOf("work", "Home")))
        val second = TaskItem.Page(page("b", 0u, "two", pageTags = listOf("WORK")))
        val third = TaskItem.Own(own("c", tags = listOf("home")))
        val items = arrange(listOf(first, second, third), TaskOrder.Manual)
        val sections = sections(items, TaskGrouping.Tag, TaskOrder.Title, TaskScope.Open, today)

        assertEquals(2, sections.size)
        val work = sections.first { it.key == "tag:work" }
        assertEquals("Work", work.label)
        assertEquals(2, work.items.size)
        val home = sections.first { it.key == "tag:home" }
        assertEquals(1, home.items.size)
    }

    @Test
    fun filteredMovePreservesHiddenSlots() {
        val all = listOf(
            own("a", order = 0),
            own("hidden-1", order = 1),
            own("b", order = 2),
            own("hidden-2", order = 3),
            own("c", order = 5),
        )
        val visible = listOf(all[0], all[2], all[4])
        val (before, after) = moveOwnSlots(visible, 0, 1)!!
        assertEquals(listOf("a", "b", "c"), before.map { it.id })
        val byId = after.associateBy { it.id }
        assertEquals(listOf("b", "a", "c"), after.map { it.id })
        assertEquals(0L, byId.getValue("b").order)
        assertEquals(2L, byId.getValue("a").order)
        assertEquals(5L, byId.getValue("c").order)
        val places = after.map { it.order }
        assertEquals(places.sorted(), places)
        assertEquals(places.distinct().size, places.size)
        assertEquals(1L, all.first { it.id == "hidden-1" }.order)
        assertEquals(3L, all.first { it.id == "hidden-2" }.order)
    }

    @Test
    fun filteredMoveFixesEqualSlots() {
        val visible = listOf(own("a", order = 1), own("b", order = 1), own("c", order = 4))
        val (_, after) = moveOwnSlots(visible, 2, 0)!!
        assertEquals(listOf("c", "a", "b"), after.map { it.id })
        assertEquals(listOf(1L, 2L, 4L), after.map { it.order })
    }

    @Test
    fun parseTagsTrimsDropsDuplicatesAndKeepsFirstSpelling() {
        assertEquals(listOf("work", "home", "urgent"), parseTags("#work, home  #home, ,work, urgent"))
    }
}
