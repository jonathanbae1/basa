package dev.basa.android.shell

import android.os.Bundle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.tasks.TaskFilter
import dev.basa.android.tasks.TaskScope
import java.time.LocalDate
import java.util.UUID
import kotlinx.coroutines.CancellationException

internal data class NavView(
    val scrollTop: Float = 0f,
    val selectionFrom: Int? = null,
    val selectionTo: Int? = null,
)

internal data class NavSnapshot(
    val tab: Tab = Tab.Home,
    val stacks: Map<Tab, List<Visit>> = emptyMap(),
    val futures: Map<Tab, List<Visit>> = emptyMap(),
    val freshVisits: Set<String> = emptySet(),
    val sheet: Sheet? = null,
    val drawerOpen: Boolean = false,
    val editingFolderNote: Boolean = false,
    val folderTitlePassed: Boolean = false,
    val revealTask: TaskTarget? = null,
    val revealPersonal: String? = null,
    val taskFilter: TaskFilter = TaskFilter(),
    val calendarDay: LocalDate? = null,
    val searchQuery: String = "",
    val views: Map<String, NavView> = emptyMap(),
)

internal class NavMachine(
    initialTab: Tab = Tab.Home,
    private val newId: () -> String = { UUID.randomUUID().toString() },
) {
    private var stacks by mutableStateOf(emptyMap<Tab, List<Visit>>())
    private var futures by mutableStateOf(emptyMap<Tab, List<Visit>>())
    var tab by mutableStateOf(initialTab)
        private set
    var sheet by mutableStateOf<Sheet?>(null)
    var navigating by mutableStateOf(false)
    var drawerOpen by mutableStateOf(false)
    var editingFolderNote by mutableStateOf(false)
    var folderTitlePassed by mutableStateOf(false)
    var revealTask by mutableStateOf<TaskTarget?>(null)
    var revealPersonal by mutableStateOf<String?>(null)
    var taskFilter by mutableStateOf(TaskFilter())
    var calendarDay by mutableStateOf<LocalDate?>(null)
    var searchQuery by mutableStateOf("")
    var freshVisits by mutableStateOf(emptySet<String>())
    var views by mutableStateOf(emptyMap<String, NavView>())
    private var draftKeys by mutableStateOf(emptySet<String>())
    private var dirtyKeys by mutableStateOf(emptySet<String>())
    private var pendingArrival: (() -> Unit)? = null

    init {
        stacks = Tab.values().associateWith { listOf(Visit(newId(), it.rootRoute())) }
        futures = Tab.values().associateWith { emptyList() }
    }

    val current: Visit
        get() {
            val list = stacks[tab].orEmpty()
            return list.lastOrNull() ?: getRoot(tab)
        }
    val route: Route get() = current.route

    private fun getRoot(tab: Tab): Visit {
        val existing = stacks[tab]?.firstOrNull()
        if (existing != null && existing.route == tab.rootRoute()) return existing
        return Visit(newId(), tab.rootRoute())
    }

    private fun ensureRoot(tab: Tab) {
        val list = stacks[tab]
        if (list.isNullOrEmpty() || list.first().route != tab.rootRoute()) {
            stacks = stacks + (tab to (listOf(getRoot(tab)) + list.orEmpty().filter { it.route != tab.rootRoute() }))
        }
        if (!futures.containsKey(tab)) futures = futures + (tab to emptyList())
    }

    fun stack(tab: Tab): List<Visit> {
        val list = stacks[tab]
        return if (list.isNullOrEmpty()) listOf(getRoot(tab)) else list
    }

    val canGoBack: Boolean get() = stack(tab).size > 1
    val canGoForward: Boolean get() = futures[tab].orEmpty().isNotEmpty()
    val canDismissSheet: Boolean get() = dirtyKeys.isEmpty()
    val hasHeldDrafts: Boolean get() = draftKeys.isNotEmpty()
    val hasDirtyDrafts: Boolean get() = dirtyKeys.isNotEmpty()
    val hasPendingArrival: Boolean get() = pendingArrival != null

    fun beginTransition(): Boolean {
        if (navigating) return false
        navigating = true
        return true
    }

    fun endTransition() {
        navigating = false
        drainArrival()
    }

    suspend fun attempt(
        flush: suspend () -> Unit,
        onError: (Throwable) -> Unit,
        commit: () -> Unit,
    ): Boolean {
        if (!beginTransition()) return false
        return try {
            flush()
            commit()
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            onError(error)
            false
        } finally {
            endTransition()
        }
    }

    fun commitSelect(target: Tab) {
        if (target == tab) {
            val root = getRoot(target)
            stacks = stacks + (target to listOf(root))
            futures = futures + (target to emptyList())
        } else {
            ensureRoot(target)
            tab = target
        }
        resetPageState()
    }

    fun commitGo(target: Route) {
        val targetTab = target.rootTab()
        if (targetTab != null) {
            if (targetTab == tab && target == route) return
            tab = targetTab
            val root = getRoot(targetTab)
            stacks = stacks + (targetTab to listOf(root))
            futures = futures + (targetTab to emptyList())
            resetPageState()
            return
        }
        if (target == route) return
        push(target)
    }

    fun commitPushPage(pageId: String, find: String?, anchor: String?, fresh: Boolean): Visit {
        val target = Route.Page(pageId, find, anchor)
        if (target == route) {
            if (fresh) freshVisits = freshVisits + current.id
            return current
        }
        val visit = push(target)
        if (fresh) freshVisits = freshVisits + visit.id
        return visit
    }

    fun commitOpenTask(pageId: String, index: UInt) {
        val pageRoute = Route.Page(pageId)
        if (route is Route.Page && (route as Route.Page).pageId == pageId) {
            revealTask = TaskTarget(pageId, index)
            return
        }
        val visit = push(pageRoute)
        revealTask = TaskTarget(pageId, index)
        freshVisits = freshVisits - visit.id
    }

    private fun push(target: Route): Visit {
        val visit = Visit(newId(), target)
        val bounded = boundStack(stack(tab) + visit)
        stacks = stacks + (tab to bounded)
        futures = futures + (tab to emptyList())
        resetPageState()
        return visit
    }

    private fun boundStack(list: List<Visit>): List<Visit> {
        if (list.size <= 33) return list
        return listOf(list.first()) + list.takeLast(32)
    }

    private fun boundFuture(list: List<Visit>): List<Visit> =
        if (list.size <= 32) list else list.takeLast(32)

    fun commitShowTasks(filter: TaskFilter, personalId: String?) {
        taskFilter = filter
        if (personalId != null) revealPersonal = personalId
        val targetTab = Tab.Tasks
        if (route != Route.Tasks) {
            tab = targetTab
            val root = getRoot(targetTab)
            stacks = stacks + (targetTab to listOf(root))
            futures = futures + (targetTab to emptyList())
            resetPageState()
        }
    }

    fun commitShowCalendar(day: LocalDate?) {
        calendarDay = day
        if (route != Route.Calendar) {
            push(Route.Calendar)
        }
    }

    fun commitEditFolderNote(editing: Boolean) {
        editingFolderNote = editing
        if (!editing) folderTitlePassed = false
    }

    fun commitBack() {
        val list = stack(tab)
        if (list.size <= 1) return
        val leaving = list.last()
        stacks = stacks + (tab to list.dropLast(1))
        futures = futures + (tab to boundFuture(futures[tab].orEmpty() + leaving))
        resetPageState()
    }

    fun commitForward(valid: (Route) -> Boolean): Boolean {
        val future = futures[tab].orEmpty().toMutableList()
        while (future.isNotEmpty()) {
            val next = future.removeAt(future.lastIndex)
            if (!valid(next.route)) continue
            futures = futures + (tab to future.toList())
            val nextStack = boundStack(stack(tab) + next)
            stacks = stacks + (tab to nextStack)
            resetPageState()
            return true
        }
        futures = futures + (tab to future.toList())
        return false
    }

    private fun resetPageState() {
        editingFolderNote = false
        folderTitlePassed = false
        revealTask = null
        forgetLeftVisits()
    }

    /** A visit that has left every stack cannot be returned to, so what was kept for it goes with it. */
    private fun forgetLeftVisits() {
        val held = (stacks.values.flatten() + futures.values.flatten()).mapTo(HashSet()) { it.id }
        if (views.keys.any { it !in held }) views = views.filterKeys { it in held }
        if (freshVisits.any { it !in held }) freshVisits = freshVisits.filterTo(HashSet()) { it in held }
    }

    fun consumeTask(target: TaskTarget) {
        if (revealTask == target) revealTask = null
    }

    fun consumePersonal(id: String) {
        if (revealPersonal == id) revealPersonal = null
    }

    fun consumeFresh(visitId: String): Boolean {
        if (visitId !in freshVisits) return false
        freshVisits = freshVisits - visitId
        return true
    }

    fun show(sheet: Sheet) {
        this.sheet = sheet
        drawerOpen = false
    }

    fun dismiss() {
        if (sheet != null) sheet = null
        drainArrival()
    }

    fun openDrawer() {
        drawerOpen = true
    }

    fun closeDrawer() {
        drawerOpen = false
        drainArrival()
    }

    fun arrive(action: () -> Unit) {
        pendingArrival = action
        drainArrival()
    }

    fun drainArrival() {
        if (pendingArrival == null || navigating || draftKeys.isNotEmpty()) return
        val action = pendingArrival ?: return
        pendingArrival = null
        sheet = null
        drawerOpen = false
        action()
        drainArrival()
    }

    fun holdDraft(key: String, dirty: Boolean) {
        draftKeys = draftKeys + key
        dirtyKeys = if (dirty) dirtyKeys + key else dirtyKeys - key
    }

    fun releaseDraft(key: String) {
        draftKeys = draftKeys - key
        dirtyKeys = dirtyKeys - key
        drainArrival()
    }

    fun prune(ids: Set<String>, keepCurrent: Boolean): Boolean {
        if (ids.isEmpty()) return false
        fun removed(visit: Visit): Boolean = when (val r = visit.route) {
            is Route.Page -> r.pageId in ids
            is Route.History -> r.pageId in ids
            else -> false
        }
        val currentVisit = current
        val currentRemoved = removed(currentVisit)
        var changed = false
        val nextStacks = stacks.toMutableMap()
        val nextFutures = futures.toMutableMap()
        for (t in Tab.values()) {
            val list = stacks[t].orEmpty()
            val filtered = list.filterNot { visit ->
                if (keepCurrent && t == tab && visit.id == currentVisit.id) false else removed(visit)
            }.let { remaining ->
                if (remaining.isEmpty() || remaining.first().route.rootTab() != t) {
                    listOf(getRootFor(remaining, t)) + remaining
                } else remaining
            }
            if (filtered != list) changed = true
            nextStacks[t] = filtered
            val future = futures[t].orEmpty()
            val filteredFuture = future.filterNot(::removed)
            if (filteredFuture != future) changed = true
            nextFutures[t] = filteredFuture
        }
        stacks = nextStacks
        futures = nextFutures
        val remainingVisits = (stacks.values.flatten() + futures.values.flatten()).map { it.id }.toSet()
        val nextViews = views.filterKeys { it in remainingVisits }
        if (nextViews != views) views = nextViews
        val nextFresh = freshVisits.filterTo(mutableSetOf()) { it in remainingVisits }
        if (nextFresh != freshVisits) freshVisits = nextFresh
        val oldTask = revealTask
        if (oldTask != null && oldTask.pageId in ids) {
            revealTask = null
            changed = true
        }
        if (currentRemoved && !keepCurrent) {
            resetPageState()
            changed = true
        } else if (currentRemoved) {
            editingFolderNote = false
            folderTitlePassed = false
        }
        return changed
    }

    private fun getRootFor(remaining: List<Visit>, tab: Tab): Visit =
        remaining.firstOrNull { it.route == tab.rootRoute() } ?: Visit(newId(), tab.rootRoute())

    fun putView(visitId: String, view: NavView) {
        if (views[visitId] == view) return
        views = views + (visitId to view)
    }

    fun snapshot(): NavSnapshot = NavSnapshot(
        tab = tab,
        stacks = stacks.mapValues { (_, list) -> boundStack(list) },
        futures = futures.mapValues { (_, list) -> boundFuture(list) },
        freshVisits = freshVisits,
        sheet = sheet,
        drawerOpen = drawerOpen,
        editingFolderNote = editingFolderNote,
        folderTitlePassed = folderTitlePassed,
        revealTask = revealTask,
        revealPersonal = revealPersonal,
        taskFilter = taskFilter,
        calendarDay = calendarDay,
        searchQuery = searchQuery,
        views = views,
    )

    fun restore(snapshot: NavSnapshot, valid: (Route) -> Boolean = { true }) {
        val nextStacks = mutableMapOf<Tab, List<Visit>>()
        val nextFutures = mutableMapOf<Tab, List<Visit>>()
        for (t in Tab.values()) {
            val root = snapshot.stacks[t]?.firstOrNull { it.route == t.rootRoute() }
                ?: Visit(newId(), t.rootRoute())
            val older = snapshot.stacks[t].orEmpty().filter { it.route != t.rootRoute() && valid(it.route) }
            nextStacks[t] = listOf(root) + older
            nextFutures[t] = snapshot.futures[t].orEmpty().filter { valid(it.route) }
        }
        stacks = nextStacks
        futures = nextFutures
        tab = snapshot.tab
        ensureRoot(tab)
        val keptVisits = (nextStacks.values.flatten() + nextFutures.values.flatten()).map { it.id }.toSet()
        freshVisits = snapshot.freshVisits.intersect(keptVisits)
        sheet = snapshot.sheet
        drawerOpen = snapshot.drawerOpen
        editingFolderNote = snapshot.editingFolderNote && snapshot.stacks[tab]?.lastOrNull()?.id == nextStacks[tab]?.lastOrNull()?.id
        folderTitlePassed = snapshot.folderTitlePassed && editingFolderNote
        revealTask = snapshot.revealTask?.takeIf { target -> valid(Route.Page(target.pageId)) }
        revealPersonal = snapshot.revealPersonal
        taskFilter = snapshot.taskFilter
        calendarDay = snapshot.calendarDay
        searchQuery = snapshot.searchQuery
        views = snapshot.views.filterKeys { it in keptVisits }
    }
}

internal fun NavSnapshot.toBundle(): Bundle {
    val bundle = Bundle()
    bundle.putInt("version", 1)
    bundle.putString("tab", tab.name)
    for (t in Tab.values()) {
        val prefix = t.name.lowercase()
        val list = (stacks[t] ?: emptyList()).let { if (it.size <= 33) it else listOf(it.first()) + it.takeLast(32) }
        putVisits(bundle, prefix, list)
        val future = futures[t] ?: emptyList()
        putVisits(bundle, "${prefix}_future", future.takeLast(32))
    }
    bundle.putStringArrayList("fresh", ArrayList(freshVisits))
    bundle.putBoolean("drawer", drawerOpen)
    bundle.putBoolean("editing_folder", editingFolderNote)
    bundle.putBoolean("title_passed", folderTitlePassed)
    revealTask?.let {
        bundle.putString("reveal_page", it.pageId)
        bundle.putInt("reveal_index", it.index.toInt())
    }
    revealPersonal?.let { bundle.putString("reveal_personal", it) }
    bundle.putString("filter_scope", taskFilter.scope.name)
    taskFilter.list?.let { bundle.putString("filter_list", it) }
    taskFilter.tag?.let { bundle.putString("filter_tag", it) }
    bundle.putString("filter_query", taskFilter.query)
    calendarDay?.let { bundle.putString("calendar_day", it.toString()) }
    bundle.putString("search", searchQuery)
    sheet?.let { bundle.putBundle("sheet", sheetToBundle(it)) }
    val viewList = ArrayList<Bundle>()
    for ((id, view) in views) {
        viewList.add(
            Bundle().apply {
                putString("id", id)
                putFloat("scroll", view.scrollTop)
                view.selectionFrom?.let { putInt("from", it) }
                view.selectionTo?.let { putInt("to", it) }
            },
        )
    }
    bundle.putParcelableArrayList("views", viewList)
    return bundle
}

private fun putVisits(bundle: Bundle, prefix: String, visits: List<Visit>) {
    val ids = ArrayList<String>()
    val kinds = ArrayList<String>()
    val a1 = ArrayList<String>()
    val a2 = ArrayList<String>()
    val a3 = ArrayList<String>()
    for (visit in visits) {
        ids.add(visit.id)
        when (val route = visit.route) {
            Route.Home -> { kinds.add("home"); a1.add(""); a2.add(""); a3.add("") }
            Route.Tasks -> { kinds.add("tasks"); a1.add(""); a2.add(""); a3.add("") }
            Route.Inbox -> { kinds.add("inbox"); a1.add(""); a2.add(""); a3.add("") }
            Route.Search -> { kinds.add("search"); a1.add(""); a2.add(""); a3.add("") }
            Route.Templates -> { kinds.add("templates"); a1.add(""); a2.add(""); a3.add("") }
            Route.Trash -> { kinds.add("trash"); a1.add(""); a2.add(""); a3.add("") }
            Route.Files -> { kinds.add("files"); a1.add(""); a2.add(""); a3.add("") }
            Route.Tags -> { kinds.add("tags"); a1.add(""); a2.add(""); a3.add("") }
            Route.Calendar -> { kinds.add("calendar"); a1.add(""); a2.add(""); a3.add("") }
            Route.Meetings -> { kinds.add("meetings"); a1.add(""); a2.add(""); a3.add("") }
            is Route.Graph -> { kinds.add("graph"); a1.add(route.focus ?: ""); a2.add(""); a3.add("") }
            is Route.Page -> {
                kinds.add("page"); a1.add(route.pageId); a2.add(route.find ?: ""); a3.add(route.anchor ?: "")
            }
            is Route.History -> { kinds.add("history"); a1.add(route.pageId); a2.add(""); a3.add("") }
            is Route.Run -> { kinds.add("run"); a1.add(route.runId); a2.add(""); a3.add("") }
            is Route.Tag -> { kinds.add("tag"); a1.add(route.tag); a2.add(""); a3.add("") }
        }
    }
    bundle.putStringArrayList("${prefix}_ids", ids)
    bundle.putStringArrayList("${prefix}_kinds", kinds)
    bundle.putStringArrayList("${prefix}_a1", a1)
    bundle.putStringArrayList("${prefix}_a2", a2)
    bundle.putStringArrayList("${prefix}_a3", a3)
}

private fun getVisits(bundle: Bundle, prefix: String): List<Visit> {
    val ids = bundle.getStringArrayList("${prefix}_ids") ?: return emptyList()
    val kinds = bundle.getStringArrayList("${prefix}_kinds") ?: return emptyList()
    val a1 = bundle.getStringArrayList("${prefix}_a1") ?: return emptyList()
    val a2 = bundle.getStringArrayList("${prefix}_a2") ?: return emptyList()
    val a3 = bundle.getStringArrayList("${prefix}_a3") ?: return emptyList()
    val count = minOf(ids.size, kinds.size, a1.size, a2.size, a3.size)
    val visits = ArrayList<Visit>(count)
    for (i in 0 until count) {
        val route = when (kinds[i]) {
            "home" -> Route.Home
            "tasks" -> Route.Tasks
            "inbox" -> Route.Inbox
            "search" -> Route.Search
            "templates" -> Route.Templates
            "trash" -> Route.Trash
            "files" -> Route.Files
            "tags" -> Route.Tags
            "calendar" -> Route.Calendar
            "meetings" -> Route.Meetings
            "graph" -> Route.Graph(a1[i].ifEmpty { null })
            "page" -> Route.Page(a1[i], a2[i].ifEmpty { null }, a3[i].ifEmpty { null })
            "history" -> Route.History(a1[i])
            "run" -> Route.Run(a1[i])
            "tag" -> Route.Tag(a1[i])
            else -> continue
        }
        visits.add(Visit(ids[i], route))
    }
    return visits
}

internal fun bundleToSnapshot(bundle: Bundle): NavSnapshot? {
    if (bundle.getInt("version") != 1) return null
    val tab = runCatching { Tab.valueOf(bundle.getString("tab") ?: "") }.getOrNull() ?: Tab.Home
    val stacks = mutableMapOf<Tab, List<Visit>>()
    val futures = mutableMapOf<Tab, List<Visit>>()
    for (t in Tab.values()) {
        val prefix = t.name.lowercase()
        stacks[t] = getVisits(bundle, prefix)
        futures[t] = getVisits(bundle, "${prefix}_future")
    }
    val sheet = bundle.getBundle("sheet")?.let { sheetFromBundle(it) }
    val views = mutableMapOf<String, NavView>()
    bundle.getParcelableArrayList<Bundle>("views")?.forEach { item ->
        val id = item.getString("id") ?: return@forEach
        val from = if (item.containsKey("from")) item.getInt("from") else null
        val to = if (item.containsKey("to")) item.getInt("to") else null
        views[id] = NavView(item.getFloat("scroll"), from, to)
    }
    val scope = runCatching { TaskScope.valueOf(bundle.getString("filter_scope") ?: "") }.getOrNull() ?: TaskScope.Open
    val filter = TaskFilter(
        scope = scope,
        list = bundle.getString("filter_list"),
        tag = bundle.getString("filter_tag"),
        query = bundle.getString("filter_query") ?: "",
    )
    val revealTask = bundle.getString("reveal_page")?.let { page ->
        TaskTarget(page, bundle.getInt("reveal_index").toUInt())
    }
    return NavSnapshot(
        tab = tab,
        stacks = stacks,
        futures = futures,
        freshVisits = bundle.getStringArrayList("fresh")?.toSet() ?: emptySet(),
        sheet = sheet,
        drawerOpen = bundle.getBoolean("drawer"),
        editingFolderNote = bundle.getBoolean("editing_folder"),
        folderTitlePassed = bundle.getBoolean("title_passed"),
        revealTask = revealTask,
        revealPersonal = bundle.getString("reveal_personal"),
        taskFilter = filter,
        calendarDay = bundle.getString("calendar_day")?.let { runCatching { LocalDate.parse(it) }.getOrNull() },
        searchQuery = bundle.getString("search") ?: "",
        views = views,
    )
}

private fun sheetToBundle(sheet: Sheet): Bundle {
    val b = Bundle()
    when (sheet) {
        is Sheet.Capture -> { b.putString("type", "capture"); b.putString("arg", sheet.id) }
        is Sheet.Settings -> { b.putString("type", "settings"); b.putString("arg", sheet.section.name) }
        Sheet.Workspaces -> b.putString("type", "workspaces")
        Sheet.Guide -> b.putString("type", "guide")
        Sheet.Meeting -> b.putString("type", "meeting")
        Sheet.Assistant -> b.putString("type", "assistant")
        Sheet.Appearance -> b.putString("type", "appearance")
        Sheet.HomeSections -> b.putString("type", "home_sections")
        is Sheet.Move -> { b.putString("type", "move"); b.putStringArrayList("arg", ArrayList(sheet.ids)) }
        is Sheet.Icon -> { b.putString("type", "icon"); b.putString("arg", sheet.pageId) }
        is Sheet.Cover -> { b.putString("type", "cover"); b.putString("arg", sheet.pageId) }
        is Sheet.Properties -> { b.putString("type", "properties"); b.putString("arg", sheet.pageId) }
        is Sheet.Backlinks -> { b.putString("type", "backlinks"); b.putString("arg", sheet.pageId) }
        is Sheet.NewFromTemplate -> { b.putString("type", "new_from_template"); b.putString("arg", sheet.parentId ?: "") }
        is Sheet.Fill -> { b.putString("type", "fill"); b.putString("arg", sheet.pageId) }
        is Sheet.Rename -> { b.putString("type", "rename"); b.putString("arg", sheet.pageId) }
        is Sheet.NewFolder -> { b.putString("type", "new_folder"); b.putString("arg", sheet.parentId ?: "") }
        is Sheet.Trash -> { b.putString("type", "trash"); b.putStringArrayList("arg", ArrayList(sheet.ids)) }
        is Sheet.Export -> { b.putString("type", "export"); b.putString("arg", sheet.pageId) }
        is Sheet.Document -> { b.putString("type", "document"); b.putString("arg", sheet.path) }
        is Sheet.ConflictCopy -> { b.putString("type", "conflict_copy"); b.putString("arg", sheet.path) }
        is Sheet.NewPersonal -> { b.putString("type", "new_personal"); b.putString("arg", sheet.pageId) }
    }
    return b
}

private fun sheetFromBundle(b: Bundle): Sheet? {
    val arg = b.getString("arg")
    val ids = b.getStringArrayList("arg") ?: emptyList()
    return when (b.getString("type")) {
        "capture" -> arg?.let { Sheet.Capture(it) }
        "settings" -> Sheet.Settings(runCatching { SettingsSection.valueOf(arg ?: "") }.getOrNull() ?: SettingsSection.Root)
        "workspaces" -> Sheet.Workspaces
        "guide" -> Sheet.Guide
        "meeting" -> Sheet.Meeting
        "assistant" -> Sheet.Assistant
        "appearance" -> Sheet.Appearance
        "home_sections" -> Sheet.HomeSections
        "move" -> Sheet.Move(ids)
        "icon" -> arg?.let { Sheet.Icon(it) }
        "cover" -> arg?.let { Sheet.Cover(it) }
        "properties" -> arg?.let { Sheet.Properties(it) }
        "backlinks" -> arg?.let { Sheet.Backlinks(it) }
        "new_from_template" -> Sheet.NewFromTemplate(arg?.ifEmpty { null })
        "fill" -> arg?.let { Sheet.Fill(it) }
        "rename" -> arg?.let { Sheet.Rename(it) }
        "new_folder" -> Sheet.NewFolder(arg?.ifEmpty { null })
        "trash" -> Sheet.Trash(ids)
        "export" -> arg?.let { Sheet.Export(it) }
        "document" -> arg?.let { Sheet.Document(it) }
        "conflict_copy" -> arg?.let { Sheet.ConflictCopy(it) }
        "new_personal" -> arg?.let { Sheet.NewPersonal(it) }
        else -> null
    }
}
