package dev.basa.android.tasks

import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo

enum class TaskScope { Open, Today, Upcoming, Overdue, NoDate, Completed, Inbox, List }
data class TaskFilter(val scope: TaskScope = TaskScope.Open, val list: String? = null, val tag: String? = null, val query: String = "")
sealed interface TaskItem {
    data class Page(val task: FfiTask) : TaskItem
    data class Own(val task: FfiTodo) : TaskItem
}
