package dev.basa.android.app

import java.security.SecureRandom
import java.util.Base64
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.VaultHandle

enum class ChangeFeedback { Selection, Success, Warning, Snap }

private val secureRandom = SecureRandom()

fun newPageId(): String {
    val bytes = ByteArray(12)
    secureRandom.nextBytes(bytes)
    return Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
}

fun command(type: String, fields: JSONObject = JSONObject()): JSONObject {
    val result = JSONObject()
    val keys = fields.keys()
    while (keys.hasNext()) {
        val key = keys.next()
        result.put(key, fields.get(key))
    }
    result.put("type", type)
    result.put("now", System.currentTimeMillis())
    return result
}

internal fun databaseCreateCommand(id: String, parentId: String?, title: String, viewName: String): JSONObject {
    val views = JSONArray().put(
        JSONObject().put("id", newPageId()).put("name", viewName).put("type", "table"),
    )
    val database = JSONObject().put("properties", JSONArray()).put("views", views)
    return command(
        "page.create",
        JSONObject()
            .put("id", id)
            .put("parentId", parentId ?: JSONObject.NULL)
            .put("title", title)
            .put("kind", "database")
            .put("database", database),
    )
}

fun VaultHandle.applyCommands(commands: List<JSONObject>, bases: Map<String, String?> = emptyMap()): JSONObject {
    val commandId = UUID.randomUUID().toString()
    val request = JSONObject()
        .put("type", "execute")
        .put("commandId", commandId)
        .put("commands", JSONArray(commands))
    val encodedBases = JSONObject()
    for ((path, revision) in bases) encodedBases.put(path, revision ?: JSONObject.NULL)
    request.put("bases", encodedBases)

    val reply = execute(request.toString())
    val decoded = try {
        JSONTokener(reply).nextValue() as? JSONObject
    } catch (_: Exception) {
        null
    } ?: throw VaultException.Internal("Unexpected response from the workspace.")
    if (decoded.optString("type") != "commandResult" || decoded.optString("commandId") != commandId) {
        throw VaultException.Internal("Unexpected response from the workspace.")
    }
    val ok = decoded.opt("ok") as? Boolean ?: throw VaultException.Internal("Unexpected response from the workspace.")
    if (!ok) {
        val error = decoded.opt("error") as? String ?: "The workspace refused the change."
        throw VaultException.WriteRefused(error)
    }
    return decoded
}

fun VaultHandle.createBlankPage(parentId: String?): String {
    val id = newPageId()
    applyCommands(
        listOf(
            command(
                "page.create",
                JSONObject()
                    .put("id", id)
                    .put("parentId", parentId ?: JSONObject.NULL),
            ),
        ),
    )
    return id
}

fun VaultHandle.createFolder(title: String, parentId: String?): String {
    val id = newPageId()
    applyCommands(
        listOf(
            command(
                "page.create",
                JSONObject()
                    .put("id", id)
                    .put("parentId", parentId ?: JSONObject.NULL)
                    .put("title", title),
            ),
            command("page.setFolder", JSONObject().put("id", id).put("folder", true)),
        ),
    )
    return id
}

fun VaultHandle.createDatabase(parentId: String?, title: String, viewName: String): String {
    val id = newPageId()
    applyCommands(listOf(databaseCreateCommand(id, parentId, title, viewName)))
    return id
}
