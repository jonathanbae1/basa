package dev.basa.android.settings

import android.content.Context
import android.net.Uri
import dev.basa.android.sync.SyncStore
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONObject

class DeviceSettings(store: SyncStore, context: Context) {
    val look: StateFlow<Look> = MutableStateFlow(Look())
    suspend fun load() = Unit
    suspend fun setAppearance(mode: String): Unit = error("Unavailable")
    suspend fun selectTheme(id: String?): Unit = error("Unavailable")
    suspend fun importTheme(uri: Uri): List<String> = error("Unavailable")
    suspend fun removeTheme(id: String): Unit = error("Unavailable")
    suspend fun editorValues(key: String): JSONObject = JSONObject()
    suspend fun patchEditor(key: String, patch: JSONObject): JSONObject = error("Unavailable")
}
