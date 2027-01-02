package dev.basa.android.app

import android.content.Context
import android.content.SharedPreferences
import dev.basa.android.R
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.VaultHandle

internal data class RegisteredWorkspace(val id: String, val name: String, val lastOpenedMs: Long)
internal data class RegistryState(val entries: List<RegisteredWorkspace>, val active: String, val recent: List<String>)

internal class WorkspaceRegistry(private val application: BasaApplication) {
    private val mutex = Mutex()
    @Volatile private var cached: RegistryState? = null

    fun stateRoot(): File = File(application.filesDir, "state")

    fun rootFor(id: String): File =
        if (id == DEFAULT_ID) File(application.filesDir, "workspace") else File(application.filesDir, "workspaces/$id")

    fun validId(id: String): Boolean =
        id == DEFAULT_ID || (id.length in 1..64 && id.all { it.isLetterOrDigit() || it == '-' || it == '_' })

    fun peek(): RegistryState? = cached

    suspend fun load(): RegistryState {
        cached?.let { return it }
        return mutex.withLock {
            cached?.let { return@withLock it }
            val loaded = withContext(Dispatchers.IO) {
                val raw = prefs().getString("registry", null)
                if (raw == null) createDefault() else parse(raw)
            }
            cached = loaded
            loaded
        }
    }

    /**
     * Changes the registry as it stands now: the read and the write happen under one lock, so a change made from an
     * older reading cannot undo one made in between. Call after [load].
     */
    suspend fun update(change: (RegistryState) -> RegistryState) {
        mutex.withLock {
            val current = checkNotNull(cached)
            val next = change(current)
            if (next == current) return@withLock
            withContext(Dispatchers.IO) { writeOnIo(next) }
            cached = next
        }
    }

    private fun prefs(): SharedPreferences =
        application.getSharedPreferences("foundation", Context.MODE_PRIVATE)

    private fun createDefault(): RegistryState {
        val root = rootFor(DEFAULT_ID)
        val existed = root.exists()
        if (!existed && !root.mkdirs()) {
            throw IllegalStateException(application.getString(R.string.foundation_workspace_failed))
        }
        if (!existed) {
            // Only a fresh install has no workspace yet: it gets the introduction once.
            prefs().edit().putBoolean(GUIDE_PENDING, true).apply()
            val vault = VaultHandle.openIn(root.path, stateRoot().path)
            try {
                val before = vault.workspaceSettings()
                vault.saveWorkspaceSettings(
                    before,
                    before.copy(name = application.getString(R.string.foundation_workspace_default_name)),
                )
            } finally {
                vault.close()
            }
        }
        val name = application.getString(R.string.foundation_workspace_default_name)
        val now = System.currentTimeMillis()
        val created = RegistryState(
            entries = listOf(RegisteredWorkspace(DEFAULT_ID, name, now)),
            active = DEFAULT_ID,
            recent = listOf(DEFAULT_ID),
        )
        writeOnIo(created)
        return created
    }

    private fun parse(raw: String): RegistryState {
        val corrupt = application.getString(R.string.foundation_workspace_corrupt)
        val objectValue = try {
            JSONObject(raw)
        } catch (_: Exception) {
            throw IllegalStateException(corrupt)
        }
        if (objectValue.optInt("version", 0) != 1) throw IllegalStateException(corrupt)
        val array = objectValue.optJSONArray("entries") ?: throw IllegalStateException(corrupt)
        val entries = ArrayList<RegisteredWorkspace>()
        val ids = mutableSetOf<String>()
        for (i in 0 until array.length()) {
            val item = array.optJSONObject(i) ?: throw IllegalStateException(corrupt)
            val id = item.optString("id")
            if (!validId(id) || !ids.add(id)) throw IllegalStateException(corrupt)
            val name = item.optString("name")
            if (name.isBlank()) throw IllegalStateException(corrupt)
            val lastOpened = item.optLong("lastOpenedMs", 0L)
            entries.add(RegisteredWorkspace(id, name, lastOpened))
        }
        if (entries.isEmpty()) throw IllegalStateException(corrupt)
        val active = objectValue.optString("active")
        if (entries.none { it.id == active }) throw IllegalStateException(corrupt)
        val recentArray = objectValue.optJSONArray("recent") ?: JSONArray()
        val recent = ArrayList<String>()
        for (i in 0 until recentArray.length()) {
            val id = recentArray.optString(i)
            if (id in ids && id !in recent) recent.add(id)
        }
        return RegistryState(entries, active, recent)
    }

    private fun registryJson(value: RegistryState): String {
        val entriesArray = JSONArray()
        for (entry in value.entries) {
            entriesArray.put(
                JSONObject()
                    .put("id", entry.id)
                    .put("name", entry.name)
                    .put("lastOpenedMs", entry.lastOpenedMs),
            )
        }
        val recentArray = JSONArray()
        for (id in value.recent) recentArray.put(id)
        return JSONObject()
            .put("version", 1)
            .put("entries", entriesArray)
            .put("active", value.active)
            .put("recent", recentArray)
            .toString()
    }

    private fun writeOnIo(value: RegistryState) {
        val ok = prefs().edit().putString("registry", registryJson(value)).commit()
        if (!ok) throw IllegalStateException(application.getString(R.string.foundation_save_confirm))
    }

    companion object {
        const val DEFAULT_ID = "default"
        const val GUIDE_PENDING = "guide_pending"
    }
}
