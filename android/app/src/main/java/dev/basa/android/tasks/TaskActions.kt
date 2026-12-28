package dev.basa.android.tasks

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.applyCommands
import dev.basa.android.app.command
import dev.basa.android.ui.Feedback
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlinx.coroutines.CancellationException
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.personalNew
import uniffi.basa_ffi.personalRescheduled
import uniffi.basa_ffi.personalToggled
import uniffi.basa_ffi.taskInstant

sealed interface ReminderSubject {
    data class Own(val id: String, val due: String?, val reminder: Long) : ReminderSubject
    data class Page(val pageId: String, val index: UInt, val text: String, val due: String, val time: String) : ReminderSubject
}

class TaskActions(private val workspace: Workspace) {
    internal data class Completion(val token: Long, val message: String)

    private sealed interface UndoSnapshot {
        data class Page(val task: FfiTask) : UndoSnapshot
        data class Own(val before: FfiTodo, val after: FfiTodo) : UndoSnapshot
    }

    internal var lastCompletion: Completion? by mutableStateOf(null)
        private set
    internal var busyKey: String? by mutableStateOf(null)
        private set
    private var undoSnapshot: UndoSnapshot? = null
    private var nextToken = 1L

    suspend fun draft(title: String, day: String?, time: String?, filter: TaskFilter): FfiTodo {
        val zone = java.time.ZoneId.systemDefault()
        val today = LocalDate.now(zone)
        val base = workspace.perform { personalNew(title) }
        val order = (workspace.personal.tasks.maxOfOrNull { it.order } ?: -1L) + 1L
        var task = base.copy(order = order)
        val tag = filter.tag
        if (tag != null) task = task.copy(tags = listOf(tag))
        val chosenDay = day ?: when (filter.scope) {
            TaskScope.Today -> today.format(ISO_DAY)
            TaskScope.Upcoming -> today.plusDays(1).format(ISO_DAY)
            else -> null
        }
        task = task.copy(due = chosenDay, time = time)
        if (filter.scope == TaskScope.List && !filter.list.isNullOrEmpty()) {
            task = task.copy(list = filter.list)
        }
        if (chosenDay != null && time != null) {
            val instant = workspace.perform { taskInstant(chosenDay, time, false) }
                ?: throw VaultException.WriteRefused(workspace.application.getString(R.string.tasks_date_invalid_time))
            if (instant > System.currentTimeMillis()) task = task.copy(reminder = instant)
        }
        return task
    }

    suspend fun toggle(item: TaskItem) {
        if (busyKey != null) return
        busyKey = item.id
        try {
            when (item) {
                is TaskItem.Page -> {
                    val completed = item.task.copy(checked = !item.task.checked)
                    val ok = updatePageTask(item.task, "task.setChecked", JSONObject().put("checked", completed.checked))
                    if (!ok) return
                    if (!item.task.checked) {
                        val name = completed.text.ifEmpty { workspace.application.getString(R.string.tasks_untitled) }
                        setCompletion(
                            workspace.application.getString(R.string.tasks_completed_message, name),
                            UndoSnapshot.Page(completed),
                        )
                    } else {
                        clearCompletion()
                    }
                    feedback(if (item.task.checked) Feedback.Selection else Feedback.Snap)
                }
                is TaskItem.Own -> {
                    val next = workspace.perform { personalToggled(item.task) }
                    val ok = savePersonalQuiet(item.task, next)
                    if (!ok) return
                    if (!item.task.done) {
                        setCompletion(ownCompletionMessage(next), UndoSnapshot.Own(item.task, next))
                    } else {
                        clearCompletion()
                    }
                    feedback(if (item.task.done) Feedback.Selection else Feedback.Snap)
                }
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
        } finally {
            busyKey = null
        }
    }

    suspend fun undo() {
        if (busyKey != null) return
        val snapshot = undoSnapshot ?: return
        clearCompletion()
        busyKey = when (snapshot) {
            is UndoSnapshot.Page -> "page.${snapshot.task.pageId}.${snapshot.task.index}"
            is UndoSnapshot.Own -> "own.${snapshot.after.id}"
        }
        try {
            when (snapshot) {
                is UndoSnapshot.Page -> {
                    val ok = updatePageTask(snapshot.task, "task.setChecked", JSONObject().put("checked", false))
                    if (ok) feedback(Feedback.Selection)
                }
                is UndoSnapshot.Own -> {
                    val (before, after) = completionSwap(snapshot.before, snapshot.after)
                    try {
                        workspace.storePersonal(before, after)
                        feedback(Feedback.Selection)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                }
            }
        } finally {
            busyKey = null
        }
    }

    /** `day` null removes the date, time, repeat and reminder; a null time still keeps the stored clock. */
    suspend fun move(item: TaskItem, day: String?, time: String?) {
        if (busyKey != null) return
        busyKey = item.id
        try {
            when (item) {
                is TaskItem.Page -> {
                    setPageDue(item.task, day, if (day == null) null else time)
                }
                is TaskItem.Own -> {
                    val minutes = time?.let { parseMinutes(it) }
                    val next = workspace.perform { personalRescheduled(item.task, day, minutes) }
                    val ok = savePersonalQuiet(item.task, next)
                    if (ok) feedback(if (day == null) Feedback.Warning else Feedback.Success)
                }
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
        } finally {
            busyKey = null
        }
    }

    suspend fun save(before: FfiPersonalTasks, after: FfiPersonalTasks) {
        workspace.storePersonal(before, after)
    }

    suspend fun completeReminder(subject: ReminderSubject) {
        when (subject) {
            is ReminderSubject.Own -> {
                val fresh = workspace.perform { vault -> vault.personalTasks() }
                val current = fresh.tasks.firstOrNull { it.id == subject.id }
                if (current == null) {
                    throw VaultException.WriteRefused(workspace.application.getString(R.string.tasks_reminder_stale))
                }
                if (current.done) return
                if (current.due != subject.due || current.reminder != subject.reminder) {
                    throw VaultException.WriteRefused(workspace.application.getString(R.string.tasks_reminder_stale))
                }
                val next = workspace.perform { personalToggled(current) }
                workspace.storePersonal(
                    FfiPersonalTasks(listOf(current), emptyList()),
                    FfiPersonalTasks(listOf(next), emptyList()),
                )
            }
            is ReminderSubject.Page -> {
                workspace.pageAction {
                    workspace.perform { vault ->
                        val fresh = vault.reminders()
                        val matches = fresh.filter {
                            it.pageId == subject.pageId && it.text == subject.text &&
                                it.due == subject.due && it.remindAt == subject.time
                        }
                        val match = matches.firstOrNull { it.index == subject.index }
                            ?: when (matches.size) {
                                1 -> matches[0]
                                0 -> null
                                else -> throw VaultException.WriteRefused(
                                    workspace.application.getString(R.string.tasks_reminder_ambiguous),
                                )
                            }
                        if (match == null) {
                            val done = vault.tasks().any {
                                it.pageId == subject.pageId && it.text == subject.text &&
                                    it.due == subject.due && it.remindAt == subject.time && it.checked
                            }
                            if (done) return@perform
                            throw VaultException.WriteRefused(workspace.application.getString(R.string.tasks_reminder_stale))
                        }
                        val checked = command(
                            "task.setChecked",
                            JSONObject()
                                .put("pageId", match.pageId)
                                .put("index", match.index.toLong())
                                .put("checked", true),
                        )
                        val revision = vault.taskRevision(match)
                        if (revision != null) {
                            vault.applyCommands(listOf(checked), mapOf(match.pageId to revision))
                        } else {
                            val generation = vault.indexGeneration()
                            val mirror = vault.mirrorJson()
                            if (vault.indexGeneration() != generation) {
                                throw VaultException.WriteRefused(workspace.application.getString(R.string.tasks_reminder_stale))
                            }
                            val mirrorRevision = mirrorRevision(mirror, match.pageId)
                                ?: throw VaultException.WriteRefused(workspace.application.getString(R.string.tasks_reminder_stale))
                            val pageRevision = vault.readPage(match.pageId).revision
                            if (pageRevision != mirrorRevision) {
                                throw VaultException.WriteRefused(workspace.application.getString(R.string.tasks_reminder_stale))
                            }
                            vault.applyCommands(listOf(checked), mapOf(match.pageId to pageRevision))
                        }
                    }
                }
            }
        }
    }

    internal suspend fun setPageDue(task: FfiTask, due: String?, remindAt: String?): Boolean {
        if (due != null && remindAt != null) {
            val unchanged = task.due == due && task.remindAt == remindAt
            val instant = workspace.perform { taskInstant(due, remindAt, false) }
            if (instant == null) {
                workspace.report(IllegalStateException(workspace.application.getString(R.string.tasks_date_invalid_time)))
                return false
            }
            if (!unchanged && instant <= System.currentTimeMillis()) {
                workspace.report(IllegalStateException(workspace.application.getString(R.string.tasks_reminder_past)))
                return false
            }
        }
        val fields = JSONObject()
            .put("due", due ?: JSONObject.NULL)
            .put("remindAt", if (due == null) JSONObject.NULL else remindAt ?: JSONObject.NULL)
        val ok = updatePageTask(task, "task.setDue", fields)
        if (ok) feedback(if (due == null) Feedback.Warning else Feedback.Success)
        return ok
    }

    internal suspend fun moveToList(task: FfiTodo, list: String): Boolean {
        if (task.list == list) return true
        if (busyKey != null) return false
        busyKey = "own.${task.id}"
        return try {
            workspace.storePersonal(
                FfiPersonalTasks(listOf(task), emptyList()),
                FfiPersonalTasks(listOf(task.copy(list = list)), emptyList()),
            )
            feedback(Feedback.Success)
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            false
        } finally {
            busyKey = null
        }
    }

    internal suspend fun deleteTodo(task: FfiTodo): Boolean {
        if (busyKey != null) return false
        busyKey = "own.${task.id}"
        return try {
            workspace.storePersonal(
                FfiPersonalTasks(listOf(task), emptyList()),
                FfiPersonalTasks(emptyList(), emptyList()),
            )
            feedback(Feedback.Warning)
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            false
        } finally {
            busyKey = null
        }
    }

    /** The first future time of a task without a reminder seeds one; later changes leave it alone. */
    internal fun seedFirstReminder(before: FfiTodo, next: FfiTodo, instantMs: Long?): FfiTodo {
        if (before.time == null && next.time != null && before.reminder == null && before.done == next.done) {
            if (instantMs != null && instantMs > System.currentTimeMillis()) return next.copy(reminder = instantMs)
        }
        return next
    }

    internal fun dismissCompletion(token: Long? = null) {
        if (token != null && lastCompletion?.token != token) return
        clearCompletion()
    }

    private fun clearCompletion() {
        lastCompletion = null
        undoSnapshot = null
    }

    private fun setCompletion(message: String, snapshot: UndoSnapshot) {
        undoSnapshot = snapshot
        lastCompletion = Completion(nextToken++, message)
    }

    private fun ownCompletionMessage(after: FfiTodo): String {
        val name = after.title.ifEmpty { workspace.application.getString(R.string.tasks_untitled) }
        val due = after.due
        if (!after.done && due != null) {
            return workspace.application.getString(R.string.tasks_completed_next, name, relativeDay(due))
        }
        return workspace.application.getString(R.string.tasks_completed_message, name)
    }

    private fun relativeDay(day: String): String {
        val app = workspace.application
        val zone = java.time.ZoneId.systemDefault()
        val today = LocalDate.now(zone)
        val date = runCatching { LocalDate.parse(day, ISO_DAY) }.getOrNull() ?: return day
        return when (date) {
            today -> app.getString(R.string.tasks_due_today)
            today.plusDays(1) -> app.getString(R.string.tasks_due_tomorrow)
            today.minusDays(1) -> app.getString(R.string.tasks_due_yesterday)
            else -> {
                val locale = app.resources.configuration.locales[0] ?: Locale.getDefault()
                val pattern = app.getString(R.string.tasks_date_pattern_month_day)
                date.format(DateTimeFormatter.ofPattern(pattern, locale))
            }
        }
    }

    private fun parseMinutes(time: String): Int? {
        val clock = runCatching { LocalTime.parse(time, CLOCK) }.getOrNull() ?: return null
        return clock.hour * 60 + clock.minute
    }

    private fun feedback(kind: Feedback) {
        workspace.application.emitFeedback(kind)
    }

    private suspend fun savePersonalQuiet(before: FfiTodo, after: FfiTodo): Boolean {
        return try {
            workspace.storePersonal(
                FfiPersonalTasks(listOf(before), emptyList()),
                FfiPersonalTasks(listOf(after), emptyList()),
            )
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            false
        }
    }

    private suspend fun updatePageTask(task: FfiTask, type: String, fields: JSONObject): Boolean {
        return try {
            workspace.pageAction {
                workspace.perform { vault ->
                    val revision = vault.taskRevision(task)
                        ?: throw VaultException.WriteRefused(workspace.application.getString(R.string.tasks_stale))
                    val payload = JSONObject()
                    payload.put("pageId", task.pageId)
                    payload.put("index", task.index.toLong())
                    for (key in fields.keys()) payload.put(key, fields.get(key))
                    vault.applyCommands(listOf(command(type, payload)), mapOf(task.pageId to revision))
                }
            }
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            false
        }
    }

    private fun mirrorRevision(mirror: String, pageId: String): String? {
        return try {
            val array = JSONArray(mirror)
            for (index in 0 until array.length()) {
                val item = array.optJSONObject(index) ?: continue
                if (item.optString("id") != pageId) continue
                if (item.isNull("revision")) return null
                return item.optString("revision").takeIf { it.isNotEmpty() }
            }
            null
        } catch (_: Exception) {
            null
        }
    }

    private companion object {
        val ISO_DAY: DateTimeFormatter = DateTimeFormatter.ofPattern("uuuu-MM-dd")
        val CLOCK: DateTimeFormatter = DateTimeFormatter.ofPattern("HH:mm")
    }
}
