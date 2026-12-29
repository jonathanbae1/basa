package dev.basa.android.folders

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet
import dev.basa.android.tasks.TaskCheck
import dev.basa.android.tasks.TaskItem
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.feedback
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo

internal data class FolderTaskRow(
    val item: TaskItem,
    val name: String,
    val place: String?,
    val done: Boolean,
    val due: String?,
    val time: String?,
)

/**
 * The folder's tasks: its own and its descendants' page to-dos, plus the person's linked tasks once.
 * Sorted by due then time, undated last, with personal tasks before page tasks on a tie.
 */
internal fun folderTaskRows(
    pageTasks: List<FfiTask>,
    personal: FfiPersonalTasks?,
    insideIds: Set<String>,
): List<FolderTaskRow> {
    val own = personal?.tasks.orEmpty().filter { todo ->
        todo.pages.isNotEmpty() && todo.pages.any { it in insideIds }
    }
    val rows = mutableListOf<FolderTaskRow>()
    for (todo in own) {
        rows.add(
            FolderTaskRow(
                item = TaskItem.Own(todo),
                name = todo.title,
                place = todo.list.ifEmpty { null },
                done = todo.done,
                due = todo.due,
                time = todo.time,
            ),
        )
    }
    for (task in pageTasks) {
        if (task.pageId !in insideIds) continue
        rows.add(
            FolderTaskRow(
                item = TaskItem.Page(task),
                name = task.text,
                place = task.pageTitle.takeIf { it != task.text && it.isNotEmpty() },
                done = task.checked,
                due = task.due,
                time = task.remindAt,
            ),
        )
    }
    return rows.sortedWith(
        compareBy<FolderTaskRow>(
            { it.due ?: "~" },
            { it.time ?: "~" },
        ),
    )
}

internal fun relativeDay(day: String, today: String = LocalDate.now().toString()): String? {
    val date = try {
        LocalDate.parse(day)
    } catch (_: Exception) {
        return null
    }
    val now = try {
        LocalDate.parse(today)
    } catch (_: Exception) {
        return null
    }
    return when (date) {
        now -> "today"
        now.plusDays(1) -> "tomorrow"
        now.minusDays(1) -> "yesterday"
        else -> date.format(abbreviatedDate(date.year != now.year))
    }
}

private fun abbreviatedDate(includeYear: Boolean): DateTimeFormatter {
    val locale = Locale.getDefault()
    val pattern = if (includeYear) "MMM d, yyyy" else "MMM d"
    return DateTimeFormatter.ofPattern(pattern, locale)
}

private fun displayTime(time: String): String = try {
    LocalTime.parse(time).format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(Locale.getDefault()))
} catch (_: Exception) {
    time
}

@Composable
internal fun FolderTaskRowView(workspace: Workspace, navigator: Navigator, row: FolderTaskRow) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    val today = LocalDate.now().toString()
    val name = row.name.ifEmpty { stringResource(R.string.home_folder_untitled_task) }
    val dueText = row.due?.let { due ->
        val relative = relativeDay(due, today)
        val label = when (relative) {
            "today" -> stringResource(R.string.home_folder_task_today)
            "tomorrow" -> stringResource(R.string.home_folder_task_tomorrow)
            "yesterday" -> stringResource(R.string.home_folder_task_yesterday)
            else -> relative ?: due
        }
        val time = row.time?.let { " " + displayTime(it) }.orEmpty()
        label + time
    }
    val overdue = !row.done && row.due != null && row.due < today
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        // The check's glyph, not its touch target, lines up with the card's padding and the gap to the text.
        Box(Modifier.size(width = 24.dp, height = 48.dp), contentAlignment = Alignment.Center) {
            Box(Modifier.requiredSize(48.dp)) { TaskCheck(workspace, row.item) }
        }
        Column(
            modifier = Modifier
                .weight(1f)
                .heightIn(min = 48.dp)
                .clickable {
                    view.feedback(Feedback.Selection)
                    openTaskRow(navigator, row)
                }
                .padding(vertical = Space.row),
            verticalArrangement = Arrangement.spacedBy(Space.line),
        ) {
            Text(
                text = name,
                color = if (row.done) colors.secondary else colors.ink,
                textDecoration = if (row.done) TextDecoration.LineThrough else TextDecoration.None,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
            row.place?.let { place ->
                Text(
                    text = place,
                    color = colors.secondary,
                    style = MaterialTheme.typography.bodySmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            dueText?.let { label ->
                Text(
                    text = label,
                    color = if (overdue) colors.danger else colors.secondary,
                    style = MaterialTheme.typography.labelMedium,
                )
            }
        }
    }
}

private fun openTaskRow(navigator: Navigator, row: FolderTaskRow) {
    when (val item = row.item) {
        is TaskItem.Page -> navigator.openTask(item.task.pageId, item.task.index)
        is TaskItem.Own -> navigator.showTasks(personalId = item.task.id)
    }
}
