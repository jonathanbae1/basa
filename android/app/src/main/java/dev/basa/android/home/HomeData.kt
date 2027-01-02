package dev.basa.android.home

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiPageNode
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiTask
import dev.basa.android.tasks.TaskItem

internal const val HOME_MIRROR_WEEKS = 26

internal data class HomePageMirror(
    val edited: Map<LocalDate, Int>,
    val created: Map<LocalDate, Int>,
    val notes: Map<LocalDate, Int>,
    val updatedAt: Map<String, Long>,
    val dailyNotes: Map<LocalDate, String>,
) {
    fun counts(metric: HomeMetric): Map<LocalDate, Int> = when (metric) {
        HomeMetric.EDITED -> edited
        HomeMetric.CREATED -> created
        HomeMetric.NOTES -> notes
    }
}

internal fun parseMirrorPages(
    json: String,
    zone: ZoneId = ZoneId.systemDefault(),
    today: LocalDate = LocalDate.now(zone),
): HomePageMirror {
    val edited = HashMap<LocalDate, Int>()
    val created = HashMap<LocalDate, Int>()
    val notes = HashMap<LocalDate, Int>()
    val updatedAt = HashMap<String, Long>()
    val dailyNotes = HashMap<LocalDate, String>()
    val earliest = today.minusDays(HOME_MIRROR_WEEKS * 7L)
    val array = JSONArray(json)
    for (index in 0 until array.length()) {
        val page = array.optJSONObject(index) ?: continue
        if (!page.isNull("trashedAt")) continue
        if (page.optString("kind") == "templates") continue
        val id = page.optString("id")
        val createdMs = positiveMillis(page, "createdAt")
        if (createdMs != null) {
            val day = Instant.ofEpochMilli(createdMs).atZone(zone).toLocalDate()
            if (!day.isBefore(earliest) && !day.isAfter(today)) {
                created[day] = (created[day] ?: 0) + 1
            }
        }
        val updatedMs = positiveMillis(page, "updatedAt")
        if (updatedMs != null) {
            val day = Instant.ofEpochMilli(updatedMs).atZone(zone).toLocalDate()
            if (!day.isBefore(earliest) && !day.isAfter(today)) {
                edited[day] = (edited[day] ?: 0) + 1
            }
            if (id.isNotEmpty()) updatedAt[id] = updatedMs
        }
        val daily = page.optString("dailyDate")
        if (daily.isNotEmpty()) {
            val day = runCatching { LocalDate.parse(daily) }.getOrNull()
            if (day != null) {
                if (id.isNotEmpty() && !day.isAfter(today)) dailyNotes.putIfAbsent(day, id)
                if (!day.isBefore(earliest) && !day.isAfter(today)) {
                    notes[day] = (notes[day] ?: 0) + 1
                }
            }
        }
    }
    return HomePageMirror(edited, created, notes, updatedAt, dailyNotes)
}

private fun positiveMillis(page: JSONObject, key: String): Long? {
    val raw = page.opt(key) ?: return null
    if (raw == JSONObject.NULL) return null
    val value = when (raw) {
        is Number -> raw.toDouble()
        is String -> raw.toDoubleOrNull()
        else -> null
    } ?: return null
    if (!value.isFinite() || value <= 0.0) return null
    return value.toLong()
}

internal fun docExcerpt(docJson: String, limit: Int = 140): String? {
    val root = try {
        JSONObject(docJson)
    } catch (_: Exception) {
        return null
    }
    val content = root.optJSONArray("content") ?: return null
    var heading: String? = null
    for (index in 0 until content.length()) {
        val block = content.optJSONObject(index) ?: continue
        val type = block.optString("type")
        if (type == "codeBlock" || type == "code" || type == "html" || type == "htmlBlock") continue
        val text = cleanInline(block)
        if (text.isEmpty()) continue
        if (type == "paragraph") return truncateExcerpt(text, limit)
        if (type == "heading" && heading == null) heading = text
    }
    return heading?.let { truncateExcerpt(it, limit) }
}

private fun cleanInline(block: JSONObject): String {
    val builder = StringBuilder()
    fun walk(node: JSONObject) {
        val type = node.optString("type")
        if (type == "codeBlock" || type == "html" || type == "htmlBlock") return
        if (type == "text") {
            builder.append(node.optString("text"))
            return
        }
        if (type == "hardBreak") {
            builder.append(' ')
            return
        }
        if (type == "pageLink") {
            val attrs = node.optJSONObject("attrs")
            val label = attrs?.optString("alias")?.takeIf { it.isNotEmpty() }
                ?: attrs?.optString("label")?.takeIf { it.isNotEmpty() }
            if (!label.isNullOrEmpty()) builder.append(label)
            return
        }
        val content = node.optJSONArray("content")
        if (content != null) {
            for (i in 0 until content.length()) {
                val child = content.optJSONObject(i) ?: continue
                walk(child)
            }
        } else if (node.has("text")) {
            builder.append(node.optString("text"))
        }
    }
    walk(block)
    return builder.toString().replace(Regex("\\s+"), " ").trim()
}

private fun truncateExcerpt(text: String, limit: Int): String? {
    if (text.isEmpty() || limit <= 0) return null
    val points = text.codePointCount(0, text.length)
    if (points <= limit) return text
    val take = (limit - 1).coerceAtLeast(0)
    val end = text.offsetByCodePoints(0, take)
    val prefix = text.substring(0, end).trimEnd()
    return if (prefix.isEmpty()) "…" else "$prefix…"
}

internal fun openTaskCounts(tasks: List<FfiTask>): Map<String, Int> {
    val counts = HashMap<String, Int>()
    for (task in tasks) {
        if (task.checked) continue
        counts[task.pageId] = (counts[task.pageId] ?: 0) + 1
    }
    return counts
}

internal fun directChildCounts(pages: List<FfiPageNode>): Map<String, Int> {
    val counts = HashMap<String, Int>()
    for (page in pages) {
        val parent = page.parentId ?: continue
        counts[parent] = (counts[parent] ?: 0) + 1
    }
    return counts
}

internal fun TaskItem.pageId(): String = when (this) {
    is TaskItem.Page -> task.pageId
    is TaskItem.Own -> task.pages.firstOrNull().orEmpty()
}

internal fun TaskItem.isDone(): Boolean = when (this) {
    is TaskItem.Page -> task.checked
    is TaskItem.Own -> task.done
}

internal fun TaskItem.dueDay(): String? = when (this) {
    is TaskItem.Page -> task.due
    is TaskItem.Own -> task.due
}

internal fun TaskItem.taskTitle(untitled: String): String = when (this) {
    is TaskItem.Page -> task.text.ifBlank { untitled }
    is TaskItem.Own -> task.title.ifBlank { untitled }
}

internal fun TaskItem.timeLabel(): String? = when (this) {
    is TaskItem.Page -> task.remindAt
    is TaskItem.Own -> task.time
}

internal fun overdueTasks(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
    today: LocalDate,
): List<TaskItem> {
    val todayKey = today.toString()
    val result = ArrayList<TaskItem>()
    for (todo in personal.tasks) {
        if (todo.done) continue
        val due = todo.due ?: continue
        if (due < todayKey) result.add(TaskItem.Own(todo))
    }
    for (task in pageTasks) {
        if (task.checked) continue
        val due = task.due ?: continue
        if (due < todayKey) result.add(TaskItem.Page(task))
    }
    return result
}

internal fun overdueTasks(
    workspace: dev.basa.android.app.Workspace,
    today: LocalDate,
): List<TaskItem> = overdueTasks(workspace.personal, workspace.tasks, today)

internal fun undatedTasks(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
): List<TaskItem> {
    val result = ArrayList<TaskItem>()
    for (todo in personal.tasks) {
        if (!todo.done && todo.due == null) result.add(TaskItem.Own(todo))
    }
    for (task in pageTasks) {
        if (!task.checked && task.due == null) result.add(TaskItem.Page(task))
    }
    return result
}

internal fun undatedTasks(
    workspace: dev.basa.android.app.Workspace,
): List<TaskItem> = undatedTasks(workspace.personal, workspace.tasks)

internal fun laterTasks(
    personal: FfiPersonalTasks,
    pageTasks: List<FfiTask>,
    today: LocalDate,
): List<TaskItem> {
    // "Later" is everything past this week, on the same boundary the balance counts use.
    val cutoff = today.plusDays(6).toString()
    val result = ArrayList<TaskItem>()
    for (todo in personal.tasks) {
        if (!todo.done && (todo.due ?: "") > cutoff) result.add(TaskItem.Own(todo))
    }
    for (task in pageTasks) {
        if (!task.checked && (task.due ?: "") > cutoff) result.add(TaskItem.Page(task))
    }
    return result
}

internal fun laterTasks(
    workspace: dev.basa.android.app.Workspace,
    today: LocalDate,
): List<TaskItem> = laterTasks(workspace.personal, workspace.tasks, today)

internal fun agendaEventStartDay(
    start: Instant,
    allDay: Boolean,
    zone: ZoneId,
): LocalDate = if (allDay) start.atZone(ZoneOffset.UTC).toLocalDate() else start.atZone(zone).toLocalDate()

internal fun relativeTimeParts(thenMs: Long, nowMs: Long): RelativeTime? {
    if (thenMs <= 0L) return null
    val diff = (nowMs - thenMs).coerceAtLeast(0L)
    val seconds = diff / 1000L
    return when {
        seconds < 60L -> RelativeTime.Now
        seconds < 3600L -> RelativeTime.Minutes((seconds / 60L).toInt())
        seconds < 86_400L -> RelativeTime.Hours((seconds / 3600L).toInt())
        seconds < 30L * 86_400L -> RelativeTime.Days((seconds / 86_400L).toInt())
        else -> RelativeTime.Months((seconds / (30L * 86_400L)).toInt())
    }
}

internal sealed interface RelativeTime {
    data object Now : RelativeTime
    data class Minutes(val count: Int) : RelativeTime
    data class Hours(val count: Int) : RelativeTime
    data class Days(val count: Int) : RelativeTime
    data class Months(val count: Int) : RelativeTime
}
