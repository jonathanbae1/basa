package dev.basa.android.tasks

import java.util.Locale
import org.json.JSONArray
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiPageNode
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiSubtask
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo

enum class TaskScope { Open, Today, Upcoming, Overdue, NoDate, Completed, Inbox, List }
data class TaskFilter(
    val scope: TaskScope = TaskScope.Open,
    val list: String? = null,
    val tag: String? = null,
    val query: String = "",
)
sealed interface TaskItem {
    data class Page(val task: FfiTask) : TaskItem
    data class Own(val task: FfiTodo) : TaskItem
}

enum class TaskOrder { Due, Priority, Title, Manual }
enum class TaskGrouping { Page, Tag, Due, None }

enum class SectionKind { Page, List, Inbox, Tag, Untagged, DueOverdue, DueToday, DueUpcoming, DueUndated, Flat }
data class TaskSection(
    val key: String,
    val kind: SectionKind,
    val label: String,
    val items: List<TaskItem>,
    val collapsible: Boolean,
)

val TaskItem.id: String
    get() = when (this) {
        is TaskItem.Page -> "page.${task.pageId}.${task.index}"
        is TaskItem.Own -> "own.${task.id}"
    }

/** The stored text, without the localized fallback for an untitled task. */
val TaskItem.rawName: String
    get() = when (this) {
        is TaskItem.Page -> task.text
        is TaskItem.Own -> task.title
    }

val TaskItem.done: Boolean
    get() = when (this) {
        is TaskItem.Page -> task.checked
        is TaskItem.Own -> task.done
    }

val TaskItem.due: String?
    get() = when (this) {
        is TaskItem.Page -> task.due
        is TaskItem.Own -> task.due
    }

val TaskItem.time: String?
    get() = when (this) {
        is TaskItem.Page -> task.remindAt
        is TaskItem.Own -> task.time
    }

val TaskItem.repeat: String
    get() = when (this) {
        is TaskItem.Own -> task.repeat
        is TaskItem.Page -> ""
    }

val TaskItem.tags: List<String>
    get() = when (this) {
        is TaskItem.Page -> task.tags
        is TaskItem.Own -> task.tags
    }

/** The page the to-do is written in, unless named after it, or the list of an own task. */
val TaskItem.place: String?
    get() = when (this) {
        is TaskItem.Page -> task.pageTitle.takeIf { it.isNotEmpty() && it != task.text }
        is TaskItem.Own -> task.list.takeIf { it.isNotEmpty() }
    }

internal val TaskItem.priority: Int
    get() = when (this) {
        is TaskItem.Own -> task.priority.toInt()
        is TaskItem.Page -> 0
    }

internal val TaskItem.position: Long
    get() = when (this) {
        is TaskItem.Own -> task.order
        is TaskItem.Page -> Long.MAX_VALUE
    }

internal val TaskItem.subtasks: List<FfiSubtask>
    get() = when (this) {
        is TaskItem.Own -> task.subtasks
        is TaskItem.Page -> emptyList()
    }

internal val TaskItem.list: String
    get() = when (this) {
        is TaskItem.Own -> task.list
        is TaskItem.Page -> ""
    }

private fun TaskItem.matches(term: String): Boolean {
    val needle = term.lowercase(Locale.ROOT)
    val texts = when (this) {
        is TaskItem.Page -> listOf(task.text, task.pageTitle)
        is TaskItem.Own -> listOf(task.title, task.notes) + task.subtasks.map { it.title }
    }
    return (texts + tags.map { "#$it" }).any { it.lowercase(Locale.ROOT).contains(needle) }
}

/** A disappeared list filters as Inbox so a synced list removal never leaves an unreachable view. */
fun TaskFilter.resolved(lists: List<String>): TaskFilter {
    if (scope != TaskScope.List) return this
    val name = list
    return if (name == null || name !in lists) copy(scope = TaskScope.Inbox, list = null) else this
}

fun TaskFilter.includes(item: TaskItem, today: String): Boolean {
    if (item.done != (scope == TaskScope.Completed)) return false
    if (tag != null && item.tags.none { it == tag }) return false
    val term = query.trim()
    if (term.isNotEmpty() && !item.matches(term)) return false
    return when (scope) {
        TaskScope.Open, TaskScope.Completed -> true
        TaskScope.Today -> item.due?.let { it <= today } ?: false
        TaskScope.Upcoming -> item.due?.let { it > today } ?: false
        TaskScope.Overdue -> item.due?.let { it < today } ?: false
        TaskScope.NoDate -> item.due == null
        TaskScope.Inbox -> item is TaskItem.Own && item.task.list.isEmpty()
        TaskScope.List -> item is TaskItem.Own && item.task.list == list
    }
}

fun arrange(items: List<TaskItem>, order: TaskOrder): List<TaskItem> = when (order) {
    TaskOrder.Due -> items.sortedWith(
        compareBy<TaskItem>({ it.due ?: "\uFFFF" }, { it.time ?: "\uFFFF" }, { it.position }),
    )
    TaskOrder.Priority -> items.sortedWith(
        compareByDescending<TaskItem> { it.priority }.thenBy { it.position },
    )
    TaskOrder.Title -> items.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.rawName })
    TaskOrder.Manual -> items
}

/**
 * Groups arranged items for the Tasks screen. Page grouping keeps page tasks and personal lists in separate key
 * namespaces; tag keys fold case while the first spelling is shown; due groups omit empty buckets.
 */
fun sections(
    items: List<TaskItem>,
    grouping: TaskGrouping,
    order: TaskOrder,
    scope: TaskScope,
    today: String,
): List<TaskSection> {
    if (grouping == TaskGrouping.None || order == TaskOrder.Manual || scope == TaskScope.Completed) {
        return listOf(TaskSection("flat", SectionKind.Flat, "", items, false))
    }
    return when (grouping) {
        TaskGrouping.Page -> {
            val sections = LinkedHashMap<String, MutableList<TaskItem>>()
            val kinds = HashMap<String, Pair<SectionKind, String>>()
            for (item in items) {
                val (key, kind, label) = when (item) {
                    is TaskItem.Page -> Triple("page:${item.task.pageId}", SectionKind.Page, item.task.pageTitle)
                    is TaskItem.Own -> if (item.task.list.isEmpty()) {
                        Triple("own:", SectionKind.Inbox, "")
                    } else {
                        Triple("own:${item.task.list}", SectionKind.List, item.task.list)
                    }
                }
                sections.getOrPut(key) { mutableListOf() }.add(item)
                kinds.putIfAbsent(key, kind to label)
            }
            sections.map { (key, list) ->
                val (kind, label) = kinds.getValue(key)
                TaskSection(key, kind, label, list, collapsible = true)
            }
        }
        TaskGrouping.Tag -> {
            val keys = LinkedHashMap<String, MutableList<TaskItem>>()
            val labels = HashMap<String, String>()
            for (item in items) {
                val tag = when (item) {
                    is TaskItem.Page -> item.task.ownTags.firstOrNull() ?: item.task.pageTags.firstOrNull()
                    is TaskItem.Own -> item.task.tags.firstOrNull()
                }
                val key = tag?.lowercase(Locale.ROOT) ?: ""
                if (tag != null) labels.putIfAbsent(key, tag)
                keys.getOrPut(key) { mutableListOf() }.add(item)
            }
            keys.map { (key, list) ->
                if (key.isEmpty()) {
                    TaskSection("tag:", SectionKind.Untagged, "", list, false)
                } else {
                    TaskSection("tag:$key", SectionKind.Tag, labels[key] ?: key, list, false)
                }
            }
        }
        TaskGrouping.Due -> {
            val overdue = mutableListOf<TaskItem>()
            val todayItems = mutableListOf<TaskItem>()
            val upcoming = mutableListOf<TaskItem>()
            val undated = mutableListOf<TaskItem>()
            for (item in items) {
                val due = item.due
                when {
                    due == null -> undated.add(item)
                    due < today -> overdue.add(item)
                    due == today -> todayItems.add(item)
                    else -> upcoming.add(item)
                }
            }
            buildList {
                if (overdue.isNotEmpty()) add(TaskSection("due:overdue", SectionKind.DueOverdue, "", overdue, false))
                if (todayItems.isNotEmpty()) add(TaskSection("due:today", SectionKind.DueToday, "", todayItems, false))
                if (upcoming.isNotEmpty()) add(TaskSection("due:upcoming", SectionKind.DueUpcoming, "", upcoming, false))
                if (undated.isNotEmpty()) add(TaskSection("due:undated", SectionKind.DueUndated, "", undated, false))
            }
        }
        TaskGrouping.None -> listOf(TaskSection("flat", SectionKind.Flat, "", items, false))
    }
}

/** Tags split on commas or whitespace, strip leading #, drop empties and duplicates keeping first spelling/order. */
fun parseTags(text: String): List<String> {
    val seen = LinkedHashSet<String>()
    for (part in text.split(Regex("[,\\s]+"))) {
        val tag = part.trimStart('#')
        if (tag.isNotEmpty()) seen.add(tag)
    }
    return seen.toList()
}

/** The task a form saves: trimmed title, parsed tags, the unsent step appended once, blank steps discarded. */
fun resolveEditorTask(task: FfiTodo, tagsText: String, pendingSubtask: String): FfiTodo {
    val steps = task.subtasks.filter { it.title.trim().isNotEmpty() }.toMutableList()
    val last = pendingSubtask.trim()
    if (last.isNotEmpty()) steps.add(FfiSubtask(last, false))
    return task.copy(
        title = task.title.trim(),
        tags = parseTags(tagsText),
        subtasks = steps,
    )
}

/** The order slots a manual move deals to the visible own rows, leaving hidden rows' slots untouched. */
fun moveOwnSlots(visible: List<FfiTodo>, from: Int, to: Int): Pair<List<FfiTodo>, List<FfiTodo>>? {
    if (visible.isEmpty() || from !in visible.indices) return null
    val moved = visible.toMutableList()
    val target = to.coerceIn(0, visible.size)
    val taken = moved.removeAt(from)
    moved.add(target.coerceAtMost(moved.size), taken)
    val places = visible.map { it.order }.toMutableList()
    for (index in 1 until places.size) {
        if (places[index] <= places[index - 1]) places[index] = places[index - 1] + 1
    }
    val after = moved.mapIndexed { index, task -> task.copy(order = places[index]) }
    return visible to after
}

/** Swapping the saved images back restores a personal completion without toggling a repeating task twice. */
fun completionSwap(before: FfiTodo, after: FfiTodo): Pair<FfiPersonalTasks, FfiPersonalTasks> =
    FfiPersonalTasks(listOf(after), emptyList()) to FfiPersonalTasks(listOf(before), emptyList())

/** Every row in the removed list — completed ones too — moves to Inbox in the same save. */
fun listRemoval(beforeTasks: List<FfiTodo>, lists: List<String>, removed: String): Pair<FfiPersonalTasks, FfiPersonalTasks> {
    val affected = beforeTasks.filter { it.list == removed }
    val afterTasks = affected.map { it.copy(list = "") }
    val afterLists = lists.filter { it != removed }
    return FfiPersonalTasks(affected, lists) to FfiPersonalTasks(afterTasks, afterLists)
}

/** Renaming a list relists its completed rows as well as its open ones. */
fun listRename(beforeTasks: List<FfiTodo>, lists: List<String>, from: String, to: String): Pair<FfiPersonalTasks, FfiPersonalTasks> {
    val affected = beforeTasks.filter { it.list == from }
    val afterTasks = affected.map { it.copy(list = to) }
    val afterLists = lists.map { if (it == from) to else it }
    return FfiPersonalTasks(affected, lists) to FfiPersonalTasks(afterTasks, afterLists)
}

/** Adds, renames or removes a list and moves the named rows in one save. Reordering only changes the list array. */
fun listSave(
    beforeTasks: List<FfiTodo>,
    lists: List<String>,
    afterTasks: List<FfiTodo>,
    afterLists: List<String>,
): Pair<FfiPersonalTasks, FfiPersonalTasks> =
    FfiPersonalTasks(beforeTasks, lists) to FfiPersonalTasks(afterTasks, afterLists)

/** The page IDs whose own `hideTasks` flag is true in the index mirror. */
fun hiddenFromMirror(json: String): Set<String> {
    val hidden = LinkedHashSet<String>()
    val array = JSONArray(json)
    for (index in 0 until array.length()) {
        val item = array.optJSONObject(index) ?: continue
        if (item.optBoolean("hideTasks", false)) item.optString("id").takeIf { it.isNotEmpty() }?.let { hidden.add(it) }
    }
    return hidden
}

data class PageTaskRow(
    val page: FfiPageNode,
    val off: Boolean,
    val inherited: Boolean,
    val disabled: Boolean,
)

/**
 * Tree rows for the page chooser. Templates are omitted and their descendants stay off; an off page takes its
 * subtree with it until the next page at the same or shallower depth.
 */
fun pageTaskRows(pages: List<FfiPageNode>, hidden: Set<String>): List<PageTaskRow> {
    var coveredDepth: UInt? = null
    val rows = ArrayList<PageTaskRow>()
    for (page in pages) {
        val covered = coveredDepth
        if (covered != null && page.depth <= covered) coveredDepth = null
        val inherited = coveredDepth != null
        if (!inherited && (page.id in hidden || page.kind == FfiPageKind.TEMPLATES)) {
            coveredDepth = page.depth
        }
        if (page.kind == FfiPageKind.TEMPLATES) continue
        val off = inherited || page.id in hidden
        rows.add(PageTaskRow(page, off, inherited, inherited || !page.hasFile))
    }
    return rows
}
