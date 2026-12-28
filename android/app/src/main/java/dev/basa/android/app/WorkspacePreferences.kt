package dev.basa.android.app

import java.io.File
import java.io.FileOutputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.vaultOwnFileToRead
import uniffi.basa_ffi.vaultOwnFileToWrite

internal val hostOnlyPreferenceKeys: Set<String> = setOf(
    "theme", "colorTheme", "locale", "localeSystem", "vaultKey", "canOpenPageInNewTab",
    "reduceMotion", "deviceId", "notificationsAllowed",
)

internal fun defaultEditorPreferences(): JSONObject = JSONObject()
    .put("theme", "system")
    .put("font", "sans")
    .put("width", "comfortable")
    .put("accent", "sage")
    .put("colorful", true)
    .put("readingMode", false)
    .put("codeLanguage", "")
    .put("spellcheck", true)
    .put("typography", true)
    .put("reminders", JSONArray())
    .put("lastColor", JSONObject.NULL)

internal fun mergeEditorPreferences(base: JSONObject, patch: JSONObject): JSONObject {
    val result = copyJsonObject(base)
    val keys = patch.keys()
    while (keys.hasNext()) {
        val key = keys.next()
        result.put(key, patch.get(key))
    }
    return result
}

internal fun copyJsonObject(source: JSONObject): JSONObject {
    val copy = JSONObject()
    val keys = source.keys()
    while (keys.hasNext()) {
        val key = keys.next()
        copy.put(key, source.get(key))
    }
    return copy
}

internal fun sortedIndentedJson(value: Any?, indent: String = ""): String {
    val next = "$indent  "
    return when (value) {
        null, JSONObject.NULL -> "null"
        is JSONObject -> {
            val keys = value.keys().asSequence().toList().sorted()
            if (keys.isEmpty()) return "{}"
            keys.joinToString(",\n", "{\n", "\n$indent}") { key ->
                "$next${JSONObject.quote(key)}: ${sortedIndentedJson(value.opt(key), next)}"
            }
        }
        is JSONArray -> {
            if (value.length() == 0) return "[]"
            (0 until value.length()).joinToString(",\n", "[\n", "\n$indent]") { index ->
                "$next${sortedIndentedJson(value.opt(index), next)}"
            }
        }
        is String -> JSONObject.quote(value)
        is Boolean, is Number -> value.toString()
        else -> JSONObject.quote(value.toString())
    }
}

private const val PROPERTY_TYPES_FILE = "property-types.json"
private val propertyTypesMutex = Mutex()

private fun readPropertyTypesLocked(rootPath: String, corruptMessage: String): Map<String, String> {
    val file = File(vaultOwnFileToRead(rootPath, PROPERTY_TYPES_FILE))
    if (!file.exists()) return emptyMap()
    val text = file.readText(Charsets.UTF_8)
    val objectValue = try {
        JSONObject(text)
    } catch (_: Exception) {
        throw VaultException.WriteRefused(corruptMessage)
    }
    val types = objectValue.optJSONObject("types") ?: throw VaultException.WriteRefused(corruptMessage)
    val result = mutableMapOf<String, String>()
    val keys = types.keys()
    while (keys.hasNext()) {
        val key = keys.next()
        val value = types.opt(key)
        if (value !is String) throw VaultException.WriteRefused(corruptMessage)
        result[key] = value
    }
    return result
}

internal suspend fun readPropertyTypes(rootPath: String, corruptMessage: String): Map<String, String> =
    withContext(Dispatchers.IO) {
        propertyTypesMutex.withLock { readPropertyTypesLocked(rootPath, corruptMessage) }
    }

internal suspend fun writePropertyTypes(rootPath: String, types: Map<String, String>, corruptMessage: String) {
    withContext(Dispatchers.IO) {
        propertyTypesMutex.withLock {
            val existing = File(vaultOwnFileToRead(rootPath, PROPERTY_TYPES_FILE))
            if (existing.exists()) readPropertyTypesLocked(rootPath, corruptMessage)
            val target = File(vaultOwnFileToWrite(rootPath, PROPERTY_TYPES_FILE))
            target.parentFile?.mkdirs()
            val text = buildString {
                append("{\"types\":{")
                append(
                    types.keys.sorted().joinToString(",") { key ->
                        "${JSONObject.quote(key)}:${JSONObject.quote(types.getValue(key))}"
                    },
                )
                append("}}\n")
            }
            val temp = File(target.parentFile, ".${target.name}.${UUID.randomUUID()}.tmp")
            try {
                FileOutputStream(temp).use { stream ->
                    stream.write(text.toByteArray(Charsets.UTF_8))
                    stream.fd.sync()
                }
                Files.move(temp.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
            } finally {
                if (temp.exists()) temp.delete()
            }
        }
    }
}
