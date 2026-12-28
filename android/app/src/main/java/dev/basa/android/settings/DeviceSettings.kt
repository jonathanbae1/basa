package dev.basa.android.settings

import android.content.Context
import android.net.Uri
import androidx.annotation.StringRes
import androidx.core.content.ContextCompat
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import dev.basa.android.R
import dev.basa.android.app.hostOnlyPreferenceKeys
import dev.basa.android.sync.SyncStore
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlin.coroutines.coroutineContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import uniffi.basa_ffi.VaultException

private val ModeKey = stringPreferencesKey("look.mode")
private val ActiveKey = stringPreferencesKey("look.active")
private val ImportsKey = stringPreferencesKey("look.imports")
private val LegacyEditorKey = stringPreferencesKey("editor.legacy")
private fun editorKey(stateKey: String) = stringPreferencesKey("editor.$stateKey")

private val APPEARANCE_MODES = setOf("system", "light", "dark")
private const val MAX_THEME_BYTES = 1024 * 1024
private const val LEGACY_PREFERENCES = "editor"
private const val LEGACY_VALUES_KEY = "values"

private val BUNDLED_FILES = listOf(
    "catppuccin-frappe", "catppuccin-latte", "catppuccin-macchiato", "catppuccin-mocha",
    "dracula-alucard", "dracula", "gruvbox-dark", "gruvbox-light", "nord",
    "rose-pine-dawn", "rose-pine-moon", "rose-pine", "solarized-dark", "solarized-light",
    "banana-smoothie", "seoul-blossom", "tokyo-night-light", "tokyo-night-storm", "tokyo-night",
)

class DeviceSettings(store: SyncStore, context: Context) {
    private val appContext = context.applicationContext
    private val data = store.data
    private val lookMutex = Mutex()
    private val _look = MutableStateFlow(Look())

    @Volatile private var bundledCache: List<Palette>? = null
    val look: StateFlow<Look> = _look.asStateFlow()

    suspend fun load() {
        withContext(Dispatchers.IO) {
            val bundledThemes = bundledThemes()
            migratePrototypeEditor()
            val prefs = data.data.first()
            val mode = prefs[ModeKey] ?: "system"
            if (mode !in APPEARANCE_MODES) throw corruptThemeError()
            val imports = parseStoredImports(prefs[ImportsKey], bundledThemes)
            val themes = bundledThemes + imports
            val activeId = prefs[ActiveKey]
            val active = if (activeId == null) null else themes.firstOrNull { it.id == activeId } ?: throw corruptThemeError()
            _look.value = Look(mode, active, themes)
        }
    }

    suspend fun setAppearance(mode: String) {
        require(mode in APPEARANCE_MODES) { "Unsupported appearance" }
        withContext(Dispatchers.IO) {
            lookMutex.withLock {
                val saved = data.edit { it[ModeKey] = mode }
                _look.value = _look.value.copy(mode = saved[ModeKey] ?: mode)
            }
        }
    }

    suspend fun selectTheme(id: String?) {
        withContext(Dispatchers.IO) {
            lookMutex.withLock {
                val current = _look.value
                if (id != null && current.themes.none { it.id == id }) {
                    throw IllegalStateException(localized(R.string.settings_theme_error_unknown_theme))
                }
                val saved = data.edit { prefs ->
                    if (id == null) prefs.remove(ActiveKey) else prefs[ActiveKey] = id
                }
                val activeId = saved[ActiveKey]
                val active = activeId?.let { chosen -> current.themes.firstOrNull { it.id == chosen } }
                _look.value = current.copy(mode = saved[ModeKey] ?: current.mode, active = active)
            }
        }
    }

    suspend fun importTheme(uri: Uri): List<String> {
        val bundledThemes = bundledThemes()
        val json = readThemeJson(uri)
        return withContext(Dispatchers.IO) {
            lookMutex.withLock {
                val current = _look.value
                val (nextLook, warnings) = try {
                    current.importedTheme(json, bundledThemes)
                } catch (error: ThemeValidationException) {
                    throw IllegalStateException(themeErrorMessage(error))
                }
                val imports = nextLook.themes.filterNot { it.bundled }
                val activeId = nextLook.active?.id ?: throw corruptThemeError()
                data.edit { prefs ->
                    prefs[ImportsKey] = importsJson(imports)
                    prefs[ActiveKey] = activeId
                }
                _look.value = nextLook.copy(mode = current.mode)
                warnings
            }
        }
    }

    suspend fun removeTheme(id: String) {
        withContext(Dispatchers.IO) {
            val bundledThemes = bundledThemes()
            lookMutex.withLock {
                val current = _look.value
                if (current.themes.none { it.id == id && !it.bundled }) {
                    throw IllegalStateException(localized(R.string.settings_theme_error_unknown_theme))
                }
                val saved = data.edit { prefs ->
                    val imports = parseStoredImports(prefs[ImportsKey], bundledThemes)
                    val next = imports.filterNot { it.id == id }
                    prefs[ImportsKey] = importsJson(next)
                    if (prefs[ActiveKey] == id) prefs.remove(ActiveKey)
                }
                val imports = parseStoredImports(saved[ImportsKey], bundledThemes)
                val themes = bundledThemes + imports
                val activeId = saved[ActiveKey]
                val active = activeId?.let { chosen -> themes.firstOrNull { it.id == chosen } }
                _look.value = Look(saved[ModeKey] ?: current.mode, active, themes)
            }
        }
    }

    suspend fun editorValues(key: String): JSONObject = withContext(Dispatchers.IO) {
        parseEditorObject(readEditorString(key))
    }

    suspend fun patchEditor(key: String, patch: JSONObject): JSONObject {
        val accepted = JSONObject()
        val names = patch.keys()
        while (names.hasNext()) {
            val name = names.next()
            if (name in hostOnlyPreferenceKeys) {
                throw VaultException.WriteRefused(localized(R.string.foundation_failure_host_preference))
            }
            accepted.put(name, patch.get(name))
        }
        return withContext(Dispatchers.IO) {
            val saved = data.edit { prefs ->
                val legacy = prefs[LegacyEditorKey]
                val stored = prefs[editorKey(key)] ?: legacy
                val merged = parseEditorObject(stored)
                val patchNames = accepted.keys()
                while (patchNames.hasNext()) {
                    val name = patchNames.next()
                    merged.put(name, accepted.get(name))
                }
                prefs[editorKey(key)] = merged.toString()
                if (legacy != null) prefs.remove(LegacyEditorKey)
            }
            parseEditorObject(saved[editorKey(key)])
        }
    }

    private suspend fun readEditorString(key: String): String? {
        val first = data.data.first()
        if (first[LegacyEditorKey] == null) return first[editorKey(key)]
        val saved = data.edit { prefs ->
            val legacy = prefs[LegacyEditorKey]
            if (legacy != null) {
                if (prefs[editorKey(key)] == null) prefs[editorKey(key)] = legacy
                prefs.remove(LegacyEditorKey)
            }
        }
        return saved[editorKey(key)]
    }

    private fun parseEditorObject(raw: String?): JSONObject {
        if (raw == null) return JSONObject()
        return try {
            JSONObject(raw)
        } catch (_: JSONException) {
            throw IllegalStateException(localized(R.string.settings_editor_corrupt))
        }
    }

    private suspend fun migratePrototypeEditor() {
        val legacy = appContext.getSharedPreferences(LEGACY_PREFERENCES, Context.MODE_PRIVATE)
        if (!legacy.contains(LEGACY_VALUES_KEY)) return
        val migrated = legacy.getString(LEGACY_VALUES_KEY, null)?.let { raw ->
            try {
                val source = JSONObject(raw)
                val filtered = JSONObject()
                val keys = source.keys()
                while (keys.hasNext()) {
                    val key = keys.next()
                    if (key !in hostOnlyPreferenceKeys) filtered.put(key, source.get(key))
                }
                if (filtered.length() == 0) null else filtered.toString()
            } catch (_: JSONException) {
                // The prototype stored only editor display preferences; each one has a default.
                null
            }
        }
        if (migrated != null) {
            data.edit { prefs ->
                if (prefs[LegacyEditorKey] == null) prefs[LegacyEditorKey] = migrated
            }
        }
        if (!legacy.edit().remove(LEGACY_VALUES_KEY).commit()) {
            throw IllegalStateException(localized(R.string.settings_editor_corrupt))
        }
    }

    private suspend fun bundledThemes(): List<Palette> {
        bundledCache?.let { return it }
        return withContext(Dispatchers.IO) {
            bundledCache?.let { return@withContext it }
            val assets = appContext.assets
            val raw = BUNDLED_FILES.map { id ->
                val text = try {
                    assets.open("$id.json").use { stream -> String(stream.readBytes(), Charsets.UTF_8) }
                } catch (_: IOException) {
                    throw IllegalStateException(localized(R.string.settings_theme_error_unreadable))
                }
                try {
                    JSONObject(text)
                } catch (_: JSONException) {
                    throw IllegalStateException(localized(R.string.settings_theme_error_json))
                }
            }
            val built = try {
                buildBundledThemes(raw)
            } catch (error: ThemeValidationException) {
                throw IllegalStateException(themeErrorMessage(error))
            }
            bundledCache = built
            built
        }
    }

    private suspend fun readThemeJson(uri: Uri): JSONObject = withContext(Dispatchers.IO) {
        val stream = try {
            appContext.contentResolver.openInputStream(uri)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            null
        } ?: throw IllegalStateException(localized(R.string.settings_theme_error_unreadable))
        val bytes = try {
            stream.use { input ->
                val output = ByteArrayOutputStream()
                val buffer = ByteArray(8192)
                while (true) {
                    coroutineContext.ensureActive()
                    val count = input.read(buffer)
                    if (count < 0) break
                    output.write(buffer, 0, count)
                    if (output.size() > MAX_THEME_BYTES) {
                        throw IllegalStateException(localized(R.string.settings_theme_error_too_large))
                    }
                }
                output.toByteArray()
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: IllegalStateException) {
            throw error
        } catch (_: Exception) {
            throw IllegalStateException(localized(R.string.settings_theme_error_unreadable))
        }
        try {
            JSONObject(String(bytes, Charsets.UTF_8))
        } catch (_: JSONException) {
            throw IllegalStateException(localized(R.string.settings_theme_error_json))
        }
    }

    private fun parseStoredImports(raw: String?, bundled: List<Palette>): List<Palette> {
        if (raw == null) return emptyList()
        return try {
            val array = JSONArray(raw)
            val seen = HashSet<String>()
            val imports = ArrayList<Palette>(array.length())
            for (index in 0 until array.length()) {
                val item = array.optJSONObject(index) ?: throw corruptThemeError()
                val palette = parseTheme(item, bundled)
                if (!seen.add(palette.id)) throw corruptThemeError()
                imports += palette
            }
            imports
        } catch (_: JSONException) {
            throw corruptThemeError()
        } catch (_: ThemeValidationException) {
            throw corruptThemeError()
        }
    }

    private fun importsJson(imports: List<Palette>): String =
        JSONArray().apply { imports.forEach { put(it.storeJson()) } }.toString()

    private fun themeErrorMessage(error: ThemeValidationException): String = when (error.problem) {
        ThemeProblem.FORMAT -> localized(R.string.settings_theme_error_format)
        ThemeProblem.ID -> localized(R.string.settings_theme_error_id)
        ThemeProblem.BUNDLED_ID -> localized(R.string.settings_theme_error_bundled_id, error.detail.orEmpty())
        ThemeProblem.NAME -> localized(R.string.settings_theme_error_name)
        ThemeProblem.APPEARANCE -> localized(R.string.settings_theme_error_appearance)
        ThemeProblem.SHELL -> localized(R.string.settings_theme_error_shell, error.detail.orEmpty())
        ThemeProblem.ORIGIN -> localized(R.string.settings_theme_error_origin, error.detail.orEmpty())
        ThemeProblem.TOKENS -> localized(R.string.settings_theme_error_tokens)
        ThemeProblem.MISSING_TOKEN -> localized(R.string.settings_theme_error_missing_token, error.detail.orEmpty())
        ThemeProblem.UNKNOWN_TOKEN -> localized(R.string.settings_theme_error_unknown_token, error.detail.orEmpty())
        ThemeProblem.SHADOW -> localized(R.string.settings_theme_error_shadow)
        ThemeProblem.COLOR -> localized(R.string.settings_theme_error_color, error.detail.orEmpty())
    }

    private fun corruptThemeError(): IllegalStateException =
        IllegalStateException(localized(R.string.foundation_failure_corrupt_data))

    private fun localized(@StringRes id: Int, vararg args: Any): String =
        ContextCompat.getContextForLanguage(appContext).getString(id, *args)
}
