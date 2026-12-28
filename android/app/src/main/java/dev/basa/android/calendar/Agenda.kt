package dev.basa.android.calendar

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.tasks.TaskItem
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate

sealed interface DayItem {
    data class Event(val id: String, val title: String, val calendar: String, val start: Instant, val end: Instant, val allDay: Boolean) : DayItem
    data class Page(val pageId: String, val propertyId: String, val title: String, val first: LocalDate, val last: LocalDate) : DayItem
    data class Task(val item: TaskItem) : DayItem
}
class Agenda(val connected: Boolean, val failure: String?, val weekStart: DayOfWeek, val notes: Map<LocalDate, String>, private val rows: Map<LocalDate, List<DayItem>>) {
    fun items(day: LocalDate): List<DayItem> = rows[day].orEmpty()
}
suspend fun agenda(workspace: Workspace, first: LocalDate, endExclusive: LocalDate): Agenda = error("Unavailable")
@Composable fun DayItemRow(workspace: Workspace, navigator: Navigator, item: DayItem) = Unit
