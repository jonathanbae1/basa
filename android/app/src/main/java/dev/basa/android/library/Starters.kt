package dev.basa.android.library

import android.content.Context
import android.content.res.AssetManager
import android.util.Log
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.applyCommands
import dev.basa.android.app.command
import dev.basa.android.app.newPageId
import java.io.File
import java.io.IOException
import java.util.TimeZone
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiPageNode
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.VaultHandle

internal data class StarterDefinition(
    val id: String,
    val nameRes: Int,
    val summaryRes: Int,
    val iconRes: Int,
)

internal data class StarterEntry(
    val id: String,
    val category: String,
    val categoryName: String,
    val name: String,
    val summary: String,
    val order: Int,
    val iconRes: Int,
)

internal data class PersonalTemplate(
    val page: FfiPageNode,
    val databaseId: String?,
) {
    val id: String get() = page.id
}

internal data class StarterSnapshot(
    val root: String,
    val pages: List<FfiPageNode>,
    val mirror: String,
    val loads: Map<String, String>,
)

private val starterDefinitions = listOf(
    StarterDefinition(
        "Daily journal",
        R.string.library_starter_daily_journal,
        R.string.library_starter_daily_journal_summary,
        R.drawable.library_ic_starter_daily_journal,
    ),
    StarterDefinition(
        "Project brief",
        R.string.library_starter_project_brief,
        R.string.library_starter_project_brief_summary,
        R.drawable.library_ic_starter_project_brief,
    ),
    StarterDefinition(
        "Meeting notes",
        R.string.library_starter_meeting_notes,
        R.string.library_starter_meeting_notes_summary,
        R.drawable.library_ic_starter_meeting_notes,
    ),
    StarterDefinition(
        "Personal budget",
        R.string.library_starter_personal_budget,
        R.string.library_starter_personal_budget_summary,
        R.drawable.library_ic_starter_personal_budget,
    ),
    StarterDefinition(
        "Habit tracker",
        R.string.library_starter_habit_tracker,
        R.string.library_starter_habit_tracker_summary,
        R.drawable.library_ic_starter_habit_tracker,
    ),
    StarterDefinition(
        "Reading list",
        R.string.library_starter_reading_list,
        R.string.library_starter_reading_list_summary,
        R.drawable.library_ic_starter_reading_list,
    ),
    StarterDefinition(
        "Recipe book",
        R.string.library_starter_recipe_book,
        R.string.library_starter_recipe_book_summary,
        R.drawable.library_ic_starter_recipe_book,
    ),
    StarterDefinition(
        "Travel planner",
        R.string.library_starter_travel_planner,
        R.string.library_starter_travel_planner_summary,
        R.drawable.library_ic_starter_travel_planner,
    ),
    StarterDefinition(
        "Job tracker",
        R.string.library_starter_job_tracker,
        R.string.library_starter_job_tracker_summary,
        R.drawable.library_ic_starter_job_tracker,
    ),
    StarterDefinition(
        "CRM",
        R.string.library_starter_crm,
        R.string.library_starter_crm_summary,
        R.drawable.library_ic_starter_crm,
    ),
    StarterDefinition(
        "Roadmap",
        R.string.library_starter_roadmap,
        R.string.library_starter_roadmap_summary,
        R.drawable.library_ic_starter_roadmap,
    ),
)

private val starterDefinitionById: Map<String, StarterDefinition> = starterDefinitions.associateBy { it.id }

internal fun starterDisplayName(context: Context, starterId: String): String =
    starterDefinitionById[starterId]?.let { context.getString(it.nameRes) } ?: starterId

internal fun starterSummary(context: Context, starterId: String): String =
    starterDefinitionById[starterId]?.let { context.getString(it.summaryRes) } ?: ""

internal fun starterCategoryName(context: Context, category: String): String = when (category) {
    "Home" -> context.getString(R.string.library_starter_category_home)
    "Personal" -> context.getString(R.string.library_starter_category_personal)
    "Work" -> context.getString(R.string.library_starter_category_work)
    else -> category
}

private class StarterManifest(val category: String, val summary: String, val order: Int)

internal suspend fun starterCatalog(context: Context): List<StarterEntry> = withContext(Dispatchers.IO) {
    val assets = context.assets
    try {
        val names = assets.list(CATALOG_ROOT) ?: throw IOException("Starters missing")
        val folders = names.filter { it.isNotEmpty() && !it.startsWith(".") }
        if (folders.isEmpty()) throw IOException("Starters empty")
        val entries = ArrayList<StarterEntry>(folders.size)
        for (folder in folders) {
            val definition = starterDefinitionById[folder] ?: throw IOException("Unknown starter $folder")
            val manifest = readManifest(assets, folder)
            entries.add(
                StarterEntry(
                    id = definition.id,
                    category = manifest.category,
                    categoryName = starterCategoryName(context, manifest.category),
                    name = context.getString(definition.nameRes),
                    summary = context.getString(definition.summaryRes),
                    order = manifest.order,
                    iconRes = definition.iconRes,
                ),
            )
        }
        entries.sortedWith(compareBy<StarterEntry> { it.order }.thenBy { it.id })
    } catch (error: CancellationException) {
        throw error
    } catch (error: Exception) {
        throw IllegalStateException(context.getString(R.string.library_starter_catalog_error), error)
    }
}

private fun readManifest(assets: AssetManager, folder: String): StarterManifest {
    val raw = assets.open("$CATALOG_ROOT/$folder/starter.json").use { it.readBytes().toString(Charsets.UTF_8) }
    val json = JSONObject(raw)
    if (!json.has("category") || !json.has("summary") || !json.has("order")) {
        throw JSONException("starter.json is incomplete")
    }
    val category = json.getString("category")
    val summary = json.getString("summary")
    val order = json.getInt("order")
    if (category.isBlank()) throw JSONException("starter.json has no category")
    return StarterManifest(category, summary, order)
}

internal suspend fun starterFiles(context: Context, starterId: String): JSONArray = withContext(Dispatchers.IO) {
    if (!starterDefinitionById.containsKey(starterId)) {
        throw IllegalArgumentException(context.getString(R.string.library_starter_not_found))
    }
    val assets = context.assets
    val folderPath = "$CATALOG_ROOT/$starterId"
    if (assets.list(folderPath).isNullOrEmpty()) {
        throw IllegalArgumentException(context.getString(R.string.library_starter_not_found))
    }
    val files = JSONArray()
    try {
        collectStarterFiles(assets, folderPath, "", files)
    } catch (error: CancellationException) {
        throw error
    } catch (error: IOException) {
        throw IllegalStateException(context.getString(R.string.library_starter_catalog_error), error)
    }
    files
}

private fun collectStarterFiles(assets: AssetManager, dirPath: String, prefix: String, out: JSONArray) {
    val names = assets.list(dirPath) ?: return
    for (name in names.sorted()) {
        if (name.isEmpty() || name.startsWith(".")) continue
        val relative = if (prefix.isEmpty()) name else "$prefix/$name"
        val full = "$dirPath/$name"
        if (name.endsWith(".md", ignoreCase = true)) {
            val text = assets.open(full).use { it.readBytes().toString(Charsets.UTF_8) }
            out.put(JSONObject().put("path", relative).put("text", text))
        } else {
            val children = assets.list(full)
            if (!children.isNullOrEmpty()) collectStarterFiles(assets, full, relative, out)
        }
    }
}

suspend fun starterFields(context: Context, starter: String): JSONObject {
    val files = starterFiles(context, starter)
    return JSONObject().put("folderFiles", files)
}

private fun starterTzOffsetMinutes(nowMs: Long): Int =
    TimeZone.getDefault().getOffset(nowMs) / 60_000

private suspend fun starterCreateCommand(
    context: Context,
    starterId: String,
    parentId: String?,
): Pair<String, JSONObject> {
    val files = starterFiles(context, starterId)
    val id = newPageId()
    val now = System.currentTimeMillis()
    val fields = JSONObject()
        .put("id", id)
        .put("parentId", parentId ?: JSONObject.NULL)
        .put("files", files)
        .put("tzOffsetMinutes", starterTzOffsetMinutes(now))
    return id to command("page.createFromFolder", fields)
}

internal suspend fun createStarter(
    workspace: Workspace,
    context: Context,
    starterId: String,
    parentId: String?,
): String {
    val (id, cmd) = starterCreateCommand(context, starterId, parentId)
    workspace.execute(listOf(cmd))
    return id
}

internal suspend fun starterPreview(context: Context, starterId: String): StarterSnapshot = withContext(Dispatchers.IO) {
    val scratch = File(context.cacheDir, "starter-preview-${UUID.randomUUID()}")
    val pagesRoot = scratch.resolve("pages")
    val stateRoot = scratch.resolve("state")
    if (!pagesRoot.mkdirs() || !stateRoot.mkdirs()) {
        throw IOException(context.getString(R.string.library_starter_catalog_error))
    }
    var vault: VaultHandle? = null
    try {
        val files = starterFiles(context, starterId)
        val root = newPageId()
        val now = System.currentTimeMillis()
        val cmd = command(
            "page.createFromFolder",
            JSONObject()
                .put("id", root)
                .put("parentId", JSONObject.NULL)
                .put("files", files)
                .put("tzOffsetMinutes", starterTzOffsetMinutes(now)),
        )
        val opened = VaultHandle.openIn(pagesRoot.path, stateRoot.path)
        vault = opened
        opened.applyCommands(listOf(cmd))
        val pages = opened.pageTree().filter { it.hasFile && it.kind != FfiPageKind.TEMPLATES }
        val mirror = opened.mirrorJson()
        val loads = LinkedHashMap<String, String>()
        for (page in pages) {
            val session = opened.openPage(page.id)
            try {
                val load = JSONObject(session.load())
                load.put("readOnly", true)
                load.put(
                    "restore",
                    JSONObject().put("scrollTop", 0).put("selection", JSONObject.NULL),
                )
                loads[page.id] = load.toString()
            } finally {
                session.close()
            }
        }
        if (!loads.containsKey(root)) {
            throw IllegalStateException(context.getString(R.string.library_starter_preview_failure))
        }
        StarterSnapshot(root, pages, mirror, loads)
    } catch (error: CancellationException) {
        throw error
    } catch (error: VaultException) {
        throw error
    } catch (error: JSONException) {
        throw IllegalStateException(context.getString(R.string.library_starter_preview_failure), error)
    } finally {
        try {
            vault?.close()
        } catch (error: Throwable) {
            // The scratch vault is being discarded; no page data is lost if its close fails.
            Log.w("Basa", "Closing a starter preview vault failed", error)
        }
        withContext(NonCancellable + Dispatchers.IO) {
            if (!scratch.deleteRecursively()) {
                Log.w("Basa", "A starter preview scratch folder could not be removed: ${scratch.path}")
            }
        }
    }
}

internal fun personalTemplates(vault: VaultHandle): List<PersonalTemplate> {
    val pages = vault.pageTree()
    val root = pages.firstOrNull { it.parentId == null && it.kind == FfiPageKind.TEMPLATES } ?: return emptyList()
    val templates = pages.filter { it.parentId == root.id && it.hasFile }
    if (templates.isEmpty()) return emptyList()
    val mirror = JSONArray(vault.mirrorJson())
    val targets = HashMap<String, String>()
    for (i in 0 until mirror.length()) {
        val record = mirror.optJSONObject(i) ?: continue
        val id = record.optString("id")
        if (id.isEmpty()) continue
        val database = record.optJSONObject("extra")?.optString("templateFor")?.takeIf { it.isNotEmpty() }
        if (database != null) targets[id] = database
    }
    return templates.map { PersonalTemplate(it, targets[it.id]) }
}

private const val CATALOG_ROOT = "Starters"
