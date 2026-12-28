package dev.basa.android.shell

import android.os.Bundle
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.tasks.TaskFilter
import java.time.LocalDate
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.basa_ffi.FfiTask

class Navigator internal constructor(private val workspace: Workspace) {
    private val core = NavMachine()

    val tab: Tab get() = core.tab
    val current: Visit get() = core.current
    val route: Route get() = core.route
    val sheet: Sheet? get() = core.sheet
    val navigating: Boolean get() = core.navigating
    val canGoBack: Boolean get() = core.canGoBack
    val canGoForward: Boolean get() = core.canGoForward
    val drawerOpen: Boolean get() = core.drawerOpen
    val editingFolderNote: Boolean get() = core.editingFolderNote
    val folderTitlePassed: Boolean get() = core.folderTitlePassed
    val revealTask: TaskTarget? get() = core.revealTask
    val revealPersonal: String? get() = core.revealPersonal
    var taskFilter: TaskFilter
        get() = core.taskFilter
        set(value) { core.taskFilter = value }
    var calendarDay: LocalDate?
        get() = core.calendarDay
        set(value) { core.calendarDay = value }
    var searchQuery: String
        get() = core.searchQuery
        set(value) { core.searchQuery = value }
    internal val canDismissSheet: Boolean get() = core.canDismissSheet
    internal val hasHeldDrafts: Boolean get() = core.hasHeldDrafts
    internal val hasDirtyDrafts: Boolean get() = core.hasDirtyDrafts
    internal val hasPendingArrival: Boolean get() = core.hasPendingArrival

    init {
        loadViews()
    }

    private fun prefs() = workspace.foundationPrefs()

    private fun viewKey(): String = "view.${workspace.stateKey}"

    private fun loadViews() {
        val raw = prefs().getString(viewKey(), null) ?: return
        try {
            val root = JSONObject(raw)
            val next = mutableMapOf<String, NavView>()
            for (id in root.keys()) {
                val item = root.optJSONObject(id) ?: continue
                val from = if (item.has("from")) item.optInt("from") else null
                val to = if (item.has("to")) item.optInt("to") else null
                next[id] = NavView(item.optDouble("scrollTop", 0.0).toFloat().takeIf { it.isFinite() } ?: 0f, from, to)
            }
            core.views = next
        } catch (_: Exception) {
            // A lost reading position changes no note; it is simply forgotten.
        }
    }

    internal fun persistView() {
        val json = JSONObject()
        for ((id, view) in core.views) {
            val item = JSONObject()
            item.put("scrollTop", view.scrollTop)
            view.selectionFrom?.let { item.put("from", it) }
            view.selectionTo?.let { item.put("to", it) }
            json.put(id, item)
        }
        val text = json.toString()
        workspace.scope.launch {
            val ok = withContext(Dispatchers.IO) {
                prefs().edit().putString(viewKey(), text).commit()
            }
            if (!ok) {
                workspace.report(IllegalStateException(workspace.application.getString(R.string.foundation_save_confirm)))
            }
        }
    }

    internal fun updateView(visitId: String, scrollTop: Float, selection: Pair<Int, Int>? = null) {
        if (!scrollTop.isFinite()) return
        val existing = core.views[visitId]
        val next = NavView(
            scrollTop = scrollTop.coerceAtLeast(0f),
            selectionFrom = selection?.first ?: existing?.selectionFrom,
            selectionTo = selection?.second ?: existing?.selectionTo,
        )
        core.putView(visitId, next)
    }

    internal fun viewFor(visitId: String): NavView? = core.views[visitId]

    fun stack(tab: Tab): List<Visit> = core.stack(tab)

    private fun routeValid(route: Route): Boolean = when (route) {
        is Route.Page -> workspace.page(route.pageId) != null
        is Route.History -> workspace.page(route.pageId) != null
        else -> true
    }

    private fun onNavigated() {
        workspace.onVisitChanged()
        val currentRoute = route
        if (currentRoute is Route.Page) workspace.recordRecent(currentRoute.pageId)
    }

    private data class PendingDeparture(val afterNavigation: Boolean, val commit: () -> Unit)

    private var pendingDeparture: PendingDeparture? = null

    private fun transition(afterNavigation: Boolean = true, commit: () -> Unit) {
        if (!core.beginTransition()) return
        workspace.scope.launch {
            var changed = false
            var flushed = false
            try {
                workspace.flushEditor()
                flushed = true
                pendingDeparture = null
                commit()
                changed = afterNavigation
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (!flushed) pendingDeparture = PendingDeparture(afterNavigation, commit)
                workspace.report(error)
            } finally {
                if (changed) onNavigated()
                core.endTransition()
            }
        }
    }

    internal fun resumePendingDeparture(): Boolean {
        val pending = pendingDeparture ?: return false
        pendingDeparture = null
        transition(pending.afterNavigation, pending.commit)
        return true
    }

    fun select(tab: Tab) {
        if (this.tab == tab && route == tab.rootRoute()) return
        if (core.navigating) return
        transition { core.commitSelect(tab) }
    }

    fun go(route: Route) {
        if (route == this.route && route.isRootTab()) return
        if (route == this.route) return
        if (core.navigating) return
        transition { core.commitGo(route) }
    }

    fun open(pageId: String, find: String? = null, anchor: String? = null, fresh: Boolean = false) {
        if (core.navigating) return
        val target = Route.Page(pageId, find, anchor)
        if (target == route) return
        transition { core.commitPushPage(pageId, find, anchor, fresh) }
    }

    fun open(task: FfiTask) = openTask(task.pageId, task.index)

    fun openTask(pageId: String, index: UInt) {
        if (core.navigating) return
        val same = (route as? Route.Page)?.pageId == pageId
        transition(afterNavigation = !same) {
            if (same) {
                val target = TaskTarget(pageId, index)
                core.revealTask = target
                if (workspace.editorPageId == pageId) workspace.editor?.revealTask(index)
            } else {
                core.commitOpenTask(pageId, index)
            }
        }
    }

    fun showTasks(filter: TaskFilter = TaskFilter(), personalId: String? = null) {
        if (core.navigating) return
        if (route == Route.Tasks && this.taskFilter == filter && personalId == null) return
        val sameRoute = route == Route.Tasks
        transition(afterNavigation = !sameRoute) { core.commitShowTasks(filter, personalId) }
    }

    fun showCalendar(day: LocalDate? = null) {
        if (core.navigating) return
        if (route == Route.Calendar && this.calendarDay == day) return
        val sameRoute = route == Route.Calendar
        transition(afterNavigation = !sameRoute) { core.commitShowCalendar(day) }
    }

    fun consumeTask(target: TaskTarget) = core.consumeTask(target)
    fun consumePersonal(id: String) = core.consumePersonal(id)
    fun consumeFresh(visitId: String): Boolean = core.consumeFresh(visitId)

    fun back() {
        if (core.sheet != null) {
            if (core.canDismissSheet) dismiss()
            return
        }
        if (drawerOpen) {
            closeDrawer()
            return
        }
        if (!canGoBack || core.navigating) return
        transition { core.commitBack() }
    }

    fun forward() {
        if (!canGoForward || core.navigating) return
        transition {
            if (!core.commitForward(::routeValid)) {
                // Nothing valid ahead; state is unchanged.
            }
        }
    }

    fun show(sheet: Sheet) {
        if (core.navigating) return
        core.show(sheet)
    }

    fun dismiss() {
        core.dismiss()
    }

    fun openDrawer() {
        core.openDrawer()
    }

    fun closeDrawer() {
        core.closeDrawer()
    }

    fun editFolderNote(editing: Boolean) {
        if (core.editingFolderNote == editing || core.navigating) return
        transition(afterNavigation = false) { core.commitEditFolderNote(editing) }
    }

    fun titlePassed(pageId: String, passed: Boolean) {
        val current = route as? Route.Page ?: return
        if (current.pageId != pageId) return
        if (workspace.page(pageId)?.isFolder != true) return
        core.folderTitlePassed = passed
    }

    fun arrive(action: () -> Unit) {
        core.arrive(action)
    }

    fun holdDraft(key: String, dirty: Boolean) {
        core.holdDraft(key, dirty)
    }

    fun releaseDraft(key: String) {
        core.releaseDraft(key)
    }

    fun prunePages(ids: Set<String>) {
        if (ids.isEmpty()) return
        val currentRoute = route
        val keepCurrent = currentRoute is Route.Page && currentRoute.pageId in ids &&
            workspace.editor?.visitId == current.id
        val changed = core.prune(ids, keepCurrent)
        if (changed) onNavigated()
    }

    internal fun forcePrunePages(ids: Set<String>) {
        if (ids.isEmpty()) return
        val changed = core.prune(ids, keepCurrent = false)
        if (changed) onNavigated()
    }

    fun save(): Bundle = core.snapshot().toBundle()

    fun restore(state: Bundle) {
        val snapshot = bundleToSnapshot(state) ?: return
        core.restore(snapshot, ::routeValid)
    }

    internal fun openRouteThenShow(route: Route, sheet: Sheet) {
        if (core.navigating) return
        transition {
            core.commitGo(route)
            core.show(sheet)
        }
    }
}

@Composable
fun HoldArrival(navigator: Navigator, dirty: Boolean) {
    val key = remember { UUID.randomUUID().toString() }
    DisposableEffect(key) {
        navigator.holdDraft(key, dirty)
        onDispose { navigator.releaseDraft(key) }
    }
    SideEffect { navigator.holdDraft(key, dirty) }
}
