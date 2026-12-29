package dev.basa.android.home

import dev.basa.android.app.Workspace
import dev.basa.android.calendar.Agenda
import dev.basa.android.calendar.DayItem
import dev.basa.android.tasks.TaskItem
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.ZoneId
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo

internal sealed interface HomeAgendaState {
    data object Loading : HomeAgendaState
    data class Failed(val message: String?) : HomeAgendaState
    data class Ready(val agenda: Agenda) : HomeAgendaState
}

internal data class HomeDayTally(val events: Int = 0, val due: Int = 0, val overdue: Int = 0) {
    val total: Int get() = events + due + overdue
}

internal fun dayItemDue(item: DayItem): String? = when (item) {
    is DayItem.Task -> when (val task = item.item) {
        is TaskItem.Page -> task.task.due
        is TaskItem.Own -> task.task.due
    }
    else -> null
}

internal fun plannerItemsForDay(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
    agenda: Agenda,
    day: LocalDate,
    today: LocalDate,
): List<DayItem> {
    val base = agenda.items(day).filter { it is DayItem.Event || it is DayItem.Task }
    if (day != today) return base
    val overdue = overdueTasks(personal, pageTasks, today).map { DayItem.Task(it) }
    val events = base.filter { it is DayItem.Event }
    val tasks = base.filter { it is DayItem.Task }
    return events + overdue + tasks
}

internal fun plannerItemsForDay(
    workspace: Workspace,
    agenda: Agenda,
    day: LocalDate,
    today: LocalDate,
): List<DayItem> = plannerItemsForDay(workspace.personal, workspace.tasks, agenda, day, today)

internal fun allItemsForDay(
    workspace: Workspace,
    agenda: Agenda,
    day: LocalDate,
    today: LocalDate,
): List<DayItem> {
    if (day != today) return agenda.items(day)
    val overdue = overdueTasks(workspace, today).map { DayItem.Task(it) }
    return overdue + agenda.items(day)
}

internal fun tallyOf(items: List<DayItem>, day: LocalDate, today: LocalDate): HomeDayTally {
    val todayKey = today.toString()
    var events = 0
    var due = 0
    var overdue = 0
    for (item in items) {
        when (item) {
            is DayItem.Event -> events++
            is DayItem.Task -> {
                val taskDue = dayItemDue(item)
                if (day == today && taskDue != null && taskDue < todayKey) overdue++ else due++
            }
            is DayItem.Page -> Unit
        }
    }
    return HomeDayTally(events, due, overdue)
}

internal fun weekTallies(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
    agenda: Agenda,
    today: LocalDate,
): List<HomeDayTally> = (0..6).map { offset ->
    val day = today.plusDays(offset.toLong())
    tallyOf(plannerItemsForDay(personal, pageTasks, agenda, day, today), day, today)
}

internal fun weekTallies(
    workspace: Workspace,
    agenda: Agenda,
    today: LocalDate,
): List<HomeDayTally> = weekTallies(workspace.personal, workspace.tasks, agenda, today)

internal fun focusParts(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
    agenda: Agenda,
    today: LocalDate,
): Pair<List<DayItem>, List<DayItem>> {
    val items = plannerItemsForDay(personal, pageTasks, agenda, today, today)
    val tasks = items.filter { it is DayItem.Task }
    val events = items.filter { it is DayItem.Event }
    return tasks to events
}

internal fun focusParts(
    workspace: Workspace,
    agenda: Agenda,
    today: LocalDate,
): Pair<List<DayItem>, List<DayItem>> = focusParts(workspace.personal, workspace.tasks, agenda, today)

internal fun briefTasks(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
    agenda: Agenda,
    day: LocalDate,
    today: LocalDate,
): List<DayItem> = plannerItemsForDay(personal, pageTasks, agenda, day, today)
    .sortedBy { it is DayItem.Event }

internal fun briefTasks(
    workspace: Workspace,
    agenda: Agenda,
    day: LocalDate,
    today: LocalDate,
): List<DayItem> = briefTasks(workspace.personal, workspace.tasks, agenda, day, today)

internal fun briefShare(limit: Int, todayCount: Int, tomorrowCount: Int): Pair<Int, Int> {
    val reserved = minOf(tomorrowCount, maxOf(1, limit / 3))
    val first = minOf(todayCount, limit - reserved)
    val second = minOf(tomorrowCount, limit - first)
    return first to second
}

internal fun outlookAhead(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
    agenda: Agenda,
    today: LocalDate,
    zone: ZoneId,
    through: LocalDate = today.plusDays(6),
): List<DayItem> {
    val result = ArrayList<DayItem>()
    val seenEvents = HashSet<String>()
    var day = today.plusDays(1)
    while (!day.isAfter(through)) {
        for (item in plannerItemsForDay(personal, pageTasks, agenda, day, today)) {
            when (item) {
                is DayItem.Event -> {
                    val start = agendaEventStartDay(item.start, item.allDay, zone)
                    if (!start.isAfter(today)) continue
                    if (!seenEvents.add(item.id)) continue
                }
                is DayItem.Task -> {
                    val due = dayItemDue(item) ?: continue
                    if (due <= today.toString()) continue
                }
                is DayItem.Page -> continue
            }
            result.add(item)
        }
        day = day.plusDays(1)
    }
    return result
}

internal fun outlookAhead(
    workspace: Workspace,
    agenda: Agenda,
    today: LocalDate,
    zone: ZoneId,
    through: LocalDate = today.plusDays(6),
): List<DayItem> = outlookAhead(workspace.personal, workspace.tasks, agenda, today, zone, through)

internal data class BalanceCounts(
    val overdue: Int,
    val today: Int,
    val week: Int,
    val later: Int,
    val undated: Int,
    val open: Int,
) {
    fun groupValues(combineLater: Boolean): List<Int> =
        if (combineLater) listOf(overdue, today, week, later + undated)
        else listOf(overdue, today, week, later, undated)
}

internal fun balanceCounts(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
    today: LocalDate,
): BalanceCounts {
    val todayKey = today.toString()
    val weekEnd = today.plusDays(6).toString()
    var overdue = 0
    var dueToday = 0
    var week = 0
    var later = 0
    var undated = 0
    fun add(due: String?) {
        when {
            due == null -> undated++
            due < todayKey -> overdue++
            due == todayKey -> dueToday++
            due <= weekEnd -> week++
            else -> later++
        }
    }
    for (todo in personal.tasks) if (!todo.done) add(todo.due)
    for (task in pageTasks) if (!task.checked) add(task.due)
    return BalanceCounts(overdue, dueToday, week, later, undated, overdue + dueToday + week + later + undated)
}

internal fun balanceCounts(workspace: Workspace, today: LocalDate): BalanceCounts =
    balanceCounts(workspace.personal, workspace.tasks, today)

internal fun tasksForPage(
    tasks: List<FfiTask>,
    pageId: String,
): List<FfiTask> = tasks.filter { it.pageId == pageId }

internal fun personalForPage(
    todos: List<FfiTodo>,
    pageId: String,
): List<FfiTodo> = todos.filter { pageId in it.pages }

internal fun weekStart(day: LocalDate, start: DayOfWeek): LocalDate {
    val diff = (day.dayOfWeek.value - start.value + 7) % 7
    return day.minusDays(diff.toLong())
}
