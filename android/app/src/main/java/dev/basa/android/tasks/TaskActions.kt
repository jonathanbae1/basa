package dev.basa.android.tasks

import dev.basa.android.app.Workspace
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiTodo

sealed interface ReminderSubject {
    data class Own(val id: String, val due: String?, val reminder: Long) : ReminderSubject
    data class Page(val pageId: String, val index: UInt, val text: String, val due: String, val time: String) : ReminderSubject
}
class TaskActions(workspace: Workspace) {
    suspend fun draft(title: String, day: String?, time: String?, filter: TaskFilter): FfiTodo = error("Unavailable")
    suspend fun toggle(item: TaskItem): Unit = error("Unavailable")
    suspend fun undo(): Unit = error("Unavailable")
    suspend fun move(item: TaskItem, day: String?, time: String?): Unit = error("Unavailable")
    suspend fun save(before: FfiPersonalTasks, after: FfiPersonalTasks): Unit = error("Unavailable")
    suspend fun completeReminder(subject: ReminderSubject): Unit = error("Unavailable")
}
