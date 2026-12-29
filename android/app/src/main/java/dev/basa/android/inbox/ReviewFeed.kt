package dev.basa.android.inbox

import uniffi.basa_ffi.FfiAgentChange
import uniffi.basa_ffi.FfiReviewId
import uniffi.basa_ffi.FfiReviewItem
import uniffi.basa_ffi.FfiReviewMarkResult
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

fun unreadCount(items: List<FfiReviewItem>): Int = items.count { it.mark == FfiInboxState.UNREAD }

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

internal data class ReviewItem(val row: FfiReviewItem) {
    val id: FfiReviewId get() = row.id
    val key: String get() = when (val tag = id) {
        is FfiReviewId.AssistantAction -> "action:${tag.id}"
        is FfiReviewId.JournalChange -> "revision:${tag.key}"
    }
    val title: String get() = row.title.ifEmpty { row.path ?: row.action?.summary.orEmpty() }
    val state: FfiInboxState get() = row.mark
    val needsReview: Boolean get() = state == FfiInboxState.UNREAD
}

internal data class ReviewGroup(val items: List<ReviewItem>) {
    val first: ReviewItem get() = items.first()
    val pageId: String? get() = first.row.pageId
    val unreadKeys: List<FfiReviewId> get() = items.filter { it.needsReview }.map { it.id }
}

internal sealed interface ReviewScope {
    data object AllChanges : ReviewScope
    data class Page(val filter: ReviewFilter?, val pageId: String) : ReviewScope
    data class Run(val agent: String, val start: Double, val finish: Double) : ReviewScope
    data object Invalid : ReviewScope

    fun matches(change: FfiReviewItem): Boolean = when (this) {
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

internal fun buildFeed(changes: List<FfiReviewItem>, route: String?): List<ReviewItem> {
    val scope = parseScope(route)
    val filter = scope.filter()
    val seen = HashSet<FfiReviewId>()
    return changes.mapNotNull { row ->
        if (!scope.matches(row) || !seen.add(row.id)) null else ReviewItem(row).takeUnless { filter?.includes(it) == false }
    }
}

internal fun groupByPage(items: List<ReviewItem>): List<ReviewGroup> = items
    .groupBy { item -> item.row.pageId?.let { "page:$it" } ?: item.key }
    .values.map(::ReviewGroup)

/** Only successful state transitions belong to this clear's inverse. */
internal fun clearedGroups(results: List<FfiReviewMarkResult>): Map<FfiInboxState, List<FfiReviewId>> =
    results.filter { it.error == null && it.previous != FfiInboxState.CLEARED }
        .groupBy({ it.previous }, { it.id })
