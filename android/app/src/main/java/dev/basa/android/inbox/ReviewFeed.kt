package dev.basa.android.inbox

import uniffi.basa_ffi.FfiAgentChange
import uniffi.basa_ffi.FfiInboxEntry
import uniffi.basa_ffi.FfiInboxState

/**
 * A run route selects one writer over an inclusive millisecond window. Page ids never contain a colon,
 * so a writer may keep colons of its own after the third separator.
 */
fun runRoute(agent: String, start: Double, finish: Double): String? {
    if (agent.isEmpty()) return null
    if (!start.isFinite() || !finish.isFinite()) return null
    if (start < 0.0 || finish < 0.0 || start > finish) return null
    return "run:$start:$finish:$agent"
}

/** Unique unread changes that still have a revision to review, for the tab badge. */
fun unreadCount(changes: List<FfiAgentChange>, states: List<FfiInboxEntry>): Int {
    val byKey = states.associate { it.key to it.state }
    val seen = HashSet<String>()
    var count = 0
    for (change in changes) {
        val key = changeKey(change)
        if (!seen.add(key)) continue
        if (change.newRevision == null) continue
        if ((byKey[key] ?: FfiInboxState.UNREAD) == FfiInboxState.UNREAD) count++
    }
    return count
}

internal enum class ReviewFilter(val routeName: String) {
    All("All"),
    Unread("Unread"),
    Cleared("Cleared");

    fun includes(item: ReviewItem): Boolean = when (this) {
        All -> item.state != FfiInboxState.CLEARED
        Unread -> item.needsReview
        Cleared -> item.state == FfiInboxState.CLEARED
    }

    companion object {
        fun fromRoute(name: String): ReviewFilter? = entries.firstOrNull { it.routeName == name }
    }
}

internal enum class ReviewAction { Removed, Created, Merged, Edited }

internal data class ReviewItem(val change: FfiAgentChange, val state: FfiInboxState) {
    val key: String get() = changeKey(change)
    val needsReview: Boolean get() = state == FfiInboxState.UNREAD && change.newRevision != null
    val action: ReviewAction get() = actionOf(change)
}

internal data class ReviewGroup(val pageId: String, val items: List<ReviewItem>) {
    val first: ReviewItem get() = items.first()
    val unreadKeys: List<String> get() = items.filter { it.needsReview }.map { it.key }
}

internal sealed interface ReviewScope {
    data object AllChanges : ReviewScope
    data class Page(val filter: ReviewFilter?, val pageId: String) : ReviewScope
    data class Run(val agent: String, val start: Double, val finish: Double) : ReviewScope
    data object Invalid : ReviewScope

    fun matches(change: FfiAgentChange): Boolean = when (this) {
        AllChanges -> true
        Invalid -> false
        is Page -> change.pageId == pageId
        is Run -> {
            val ms = change.tMs.toDouble()
            change.writer == agent && ms >= start && ms <= finish
        }
    }

    fun filter(): ReviewFilter? = when (this) {
        is Page -> filter
        else -> null
    }
}

internal fun changeKey(change: FfiAgentChange): String =
    "${change.pageId}@${change.newRevision ?: "removed-${change.tMs}"}"

internal fun actionOf(change: FfiAgentChange): ReviewAction = when {
    change.newRevision == null -> ReviewAction.Removed
    change.oldRevision == null -> ReviewAction.Created
    change.kind == "merged" -> ReviewAction.Merged
    else -> ReviewAction.Edited
}

internal fun parseScope(route: String?): ReviewScope {
    if (route == null) return ReviewScope.AllChanges
    if (route.startsWith("run:")) {
        val parts = route.split(":", limit = 4)
        if (parts.size != 4 || parts[0] != "run") return ReviewScope.Invalid
        val start = parts[1].toDoubleOrNull() ?: return ReviewScope.Invalid
        val finish = parts[2].toDoubleOrNull() ?: return ReviewScope.Invalid
        val agent = parts[3]
        if (agent.isEmpty()) return ReviewScope.Invalid
        if (!start.isFinite() || !finish.isFinite()) return ReviewScope.Invalid
        if (start < 0.0 || finish < 0.0 || start > finish) return ReviewScope.Invalid
        return ReviewScope.Run(agent, start, finish)
    }
    val parts = route.split(":", limit = 2)
    if (parts.size == 2) {
        val filter = ReviewFilter.fromRoute(parts[0]) ?: return ReviewScope.Invalid
        if (parts[1].isEmpty()) return ReviewScope.Invalid
        return ReviewScope.Page(filter, parts[1])
    }
    if (route.isEmpty()) return ReviewScope.Invalid
    return ReviewScope.Page(null, route)
}

internal fun buildFeed(
    changes: List<FfiAgentChange>,
    states: List<FfiInboxEntry>,
    route: String?,
): List<ReviewItem> {
    val scope = parseScope(route)
    if (scope is ReviewScope.Invalid) return emptyList()
    val byKey = states.associate { it.key to it.state }
    val seen = HashSet<String>()
    val items = ArrayList<ReviewItem>()
    for (change in changes) {
        if (!scope.matches(change)) continue
        val key = changeKey(change)
        if (!seen.add(key)) continue
        val item = ReviewItem(change, byKey[key] ?: FfiInboxState.UNREAD)
        val filter = scope.filter()
        if (filter != null && !filter.includes(item)) continue
        items.add(item)
    }
    return items
}

internal fun groupByPage(items: List<ReviewItem>): List<ReviewGroup> {
    val order = ArrayList<String>()
    val grouped = HashMap<String, MutableList<ReviewItem>>()
    for (item in items) {
        val id = item.change.pageId
        val list = grouped[id]
        if (list == null) {
            order.add(id)
            grouped[id] = mutableListOf(item)
        } else {
            list.add(item)
        }
    }
    return order.map { ReviewGroup(it, grouped.getValue(it)) }
}

internal fun pageTitle(change: FfiAgentChange): String =
    change.title.ifEmpty { change.path }
