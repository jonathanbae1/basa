package dev.basa.android.shell

import dev.basa.android.tasks.TaskFilter
import java.io.Serializable
import java.time.LocalDate
import uniffi.basa_ffi.FfiTask

enum class Tab { Home, Tasks, Inbox, Search }

sealed interface Route : Serializable {
    data object Home : Route
    data object Tasks : Route
    data object Inbox : Route
    data object Search : Route
    data object Templates : Route
    data object Trash : Route
    data object Files : Route
    data object Tags : Route
    data object Calendar : Route
    data object Meetings : Route
    data class Graph(val focus: String? = null) : Route
    data class Page(val pageId: String, val find: String? = null, val anchor: String? = null) : Route
    data class History(val pageId: String) : Route
    data class Run(val runId: String) : Route
    data class Tag(val tag: String) : Route
}

data class Visit(val id: String, val route: Route) : Serializable
data class TaskTarget(val pageId: String, val index: UInt)
enum class SettingsSection { Root, Hub, Assistant, Meetings, Calendar, Licenses }
sealed interface Sheet : Serializable {
    data class Capture(val id: String) : Sheet
    data class Settings(val section: SettingsSection = SettingsSection.Root) : Sheet
    data object Workspaces : Sheet
    data object Meeting : Sheet
    data object Assistant : Sheet
    data object Appearance : Sheet
    data object HomeSections : Sheet
    data class Move(val ids: List<String>) : Sheet
    data class Icon(val pageId: String) : Sheet
    data class Cover(val pageId: String) : Sheet
    data class Properties(val pageId: String) : Sheet
    data class Backlinks(val pageId: String) : Sheet
    data class NewFromTemplate(val parentId: String?) : Sheet
    data class Fill(val pageId: String) : Sheet
    data class Rename(val pageId: String) : Sheet
    data class NewFolder(val parentId: String?) : Sheet
    data class Trash(val ids: List<String>) : Sheet
    data class Export(val pageId: String) : Sheet
    data class Document(val path: String) : Sheet
    data class ConflictCopy(val path: String) : Sheet
    data class NewPersonal(val pageId: String) : Sheet
    data object Guide : Sheet
}

internal fun Tab.rootRoute(): Route = when (this) {
    Tab.Home -> Route.Home
    Tab.Tasks -> Route.Tasks
    Tab.Inbox -> Route.Inbox
    Tab.Search -> Route.Search
}

internal fun Route.rootTab(): Tab? = when (this) {
    Route.Home -> Tab.Home
    Route.Tasks -> Tab.Tasks
    Route.Inbox -> Tab.Inbox
    Route.Search -> Tab.Search
    else -> null
}

internal fun Route.isRootTab(): Boolean = rootTab() != null

internal fun Route.isDetail(): Boolean = when (this) {
    is Route.Page, is Route.History, is Route.Run, is Route.Tag -> true
    is Route.Graph -> focus != null
    else -> false
}

internal fun TaskFilter.isDefault(): Boolean =
    scope == dev.basa.android.tasks.TaskScope.Open && list == null && tag == null && query.isEmpty()
