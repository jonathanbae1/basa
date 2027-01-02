package dev.basa.android.shell

import dev.basa.android.tasks.TaskFilter
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NavigatorTest {
    @Test
    fun refusedFlushKeepsVisitTabFutureAndView() = runBlocking {
        val machine = NavMachine(initialTab = Tab.Home)
        val pageVisit = machine.commitPushPage("page-one", "needle", "block-two", fresh = false)
        val view = NavView(scrollTop = 180f, selectionFrom = 3, selectionTo = 9)
        machine.putView(pageVisit.id, view)
        machine.commitBack()

        val before = machine.snapshot()
        val errors = mutableListOf<Throwable>()
        val committed = machine.attempt(
            flush = { throw IllegalStateException("save refused") },
            onError = { errors.add(it) },
            commit = { machine.commitGo(Route.Files) },
        )

        assertFalse(committed)
        assertEquals(1, errors.size)
        val after = machine.snapshot()
        assertEquals(before.tab, after.tab)
        assertEquals(before.stacks, after.stacks)
        assertEquals(before.futures, after.futures)
        assertEquals(before.views, after.views)
        assertEquals(before.tab.rootRoute(), after.stacks[after.tab]?.lastOrNull()?.route)
        assertTrue(after.futures[after.tab].orEmpty().any { it.id == pageVisit.id })
        assertEquals(view, after.views[pageVisit.id])
        assertEquals(before.taskFilter, after.taskFilter)
    }

    @Test
    fun readingPositionsLeaveWithTheVisitsThatHeldThem() {
        val machine = NavMachine(initialTab = Tab.Home)
        repeat(100) { index ->
            val visit = machine.commitPushPage("page-$index", null, null, fresh = false)
            machine.putView(visit.id, NavView(scrollTop = index.toFloat()))
        }
        machine.commitBack()

        val snapshot = machine.snapshot()
        val held = (snapshot.stacks.values.flatten() + snapshot.futures.values.flatten()).map { it.id }.toSet()
        assertTrue(snapshot.views.keys.all { it in held })
        assertTrue(snapshot.views.size <= 33)
        assertEquals(98f, snapshot.views[machine.current.id]?.scrollTop)
    }

    @Test
    fun successfulSwitchAndRestoreKeepsVisitWithLocation() = runBlocking {
        val machine = NavMachine(initialTab = Tab.Home)
        val pageVisit = machine.commitPushPage("page-one", "needle", "block-two", fresh = false)
        val view = NavView(scrollTop = 320f, selectionFrom = 2, selectionTo = 8)
        machine.putView(pageVisit.id, view)

        val switched = machine.attempt(
            flush = {},
            onError = { throw AssertionError(it) },
            commit = { machine.commitShowTasks(TaskFilter(), personalId = null) },
        )
        assertTrue(switched)
        assertEquals(Tab.Tasks, machine.tab)

        val restored = NavMachine()
        restored.restore(machine.snapshot())
        assertEquals(Tab.Tasks, restored.tab)

        restored.commitSelect(Tab.Home)
        assertEquals(pageVisit.id, restored.current.id)
        assertEquals(Route.Page("page-one", "needle", "block-two"), restored.current.route)
        assertEquals(view, restored.snapshot().views[pageVisit.id])
        assertTrue(restored.canGoBack)
    }
}
