package dev.basa.android.assistant

import java.io.File
import java.io.FileOutputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantEvent
import uniffi.basa_ffi.FfiAssistantScope
import uniffi.basa_ffi.FfiPageRef

internal const val HISTORY_KEPT = 50
private const val HISTORY_VERSION = 1
private val safeId = Regex("^[A-Za-z0-9_-]{1,80}$")

internal data class HistoryLoad(
    val conversations: List<AssistantConversation>,
    val problems: List<String>,
)

/**
 * Conversations kept privately for one vault, outside the pages and backup. The newest
 * [HISTORY_KEPT] completed chats are read back; a file that cannot be read is left in place
 * and reported without hiding the others.
 */
internal class AssistantHistory(root: File) {
    private val folder = File(root, "conversations")

    fun load(): HistoryLoad {
        val entries = try {
            folder.listFiles()
        } catch (error: Throwable) {
            return HistoryLoad(emptyList(), listOf(error.message ?: "Could not read earlier conversations."))
        } ?: return HistoryLoad(emptyList(), emptyList())
        val problems = ArrayList<String>()
        val conversations = ArrayList<AssistantConversation>()
        for (entry in entries) {
            if (!entry.isFile || !entry.name.endsWith(".json")) continue
            try {
                val expectedId = entry.name.removeSuffix(".json")
                if (!safeId.matches(expectedId)) {
                    problems.add("${entry.name}: invalid conversation name")
                    continue
                }
                val decoded = decodeConversation(entry.readText(Charsets.UTF_8), expectedId)
                conversations.add(decoded)
            } catch (error: Throwable) {
                problems.add("${entry.name}: ${error.message ?: "unreadable"}")
            }
        }
        conversations.sortWith(compareByDescending<AssistantConversation> { it.timestamp })
        if (conversations.size > HISTORY_KEPT) {
            for (old in conversations.drop(HISTORY_KEPT)) {
                try {
                    forget(old.id)
                } catch (error: Throwable) {
                    problems.add("${old.id}.json: ${error.message ?: "could not remove old conversation"}")
                }
            }
            conversations.subList(HISTORY_KEPT, conversations.size).clear()
        }
        return HistoryLoad(conversations, problems)
    }

    fun keep(conversation: AssistantConversation) {
        if (conversation.exchanges.isEmpty()) return
        if (!safeId.matches(conversation.id)) throw IllegalArgumentException("Invalid conversation id.")
        val at = conversation.updatedAt.takeIf { it > 0L } ?: System.currentTimeMillis()
        conversation.updatedAt = at
        if (conversation.createdAt <= 0L) conversation.createdAt = at
        val bytes = encodeConversation(conversation, at).toByteArray(Charsets.UTF_8)
        keepEncoded(conversation.id, bytes)
    }

    fun keepEncoded(id: String, bytes: ByteArray) {
        if (!safeId.matches(id)) throw IllegalArgumentException("Invalid conversation id.")
        if (!folder.exists() && !folder.mkdirs()) throw IllegalStateException("Could not create the conversation folder.")
        val target = File(folder, "$id.json")
        val temp = File(folder, "$id.${UUID.randomUUID()}.tmp")
        try {
            FileOutputStream(temp).use { out ->
                out.write(bytes)
                out.flush()
                out.fd.sync()
            }
            Files.move(
                temp.toPath(),
                target.toPath(),
                StandardCopyOption.ATOMIC_MOVE,
                StandardCopyOption.REPLACE_EXISTING,
            )
        } finally {
            if (temp.exists()) temp.delete()
        }
    }

    fun forget(id: String) {
        if (!safeId.matches(id)) return
        Files.deleteIfExists(File(folder, "$id.json").toPath())
    }
}

internal fun encodeConversation(conversation: AssistantConversation, at: Long = conversation.timestamp): String {
    val json = JSONObject()
    json.put("version", HISTORY_VERSION)
    json.put("id", conversation.id)
    json.put("at", at)
    json.put("who", conversation.who)
    json.put("model", conversation.model)
    json.put("pageOrigin", conversation.pageOrigin)
    json.put("createdAt", conversation.createdAt)
    json.put("savedPageId", conversation.savedPageId ?: JSONObject.NULL)
    json.put("savedCount", conversation.savedCount)
    val exchanges = JSONArray()
    for (exchange in conversation.exchanges) {
        exchanges.put(exchangeToJson(exchange))
    }
    json.put("exchanges", exchanges)
    return json.toString()
}

internal fun decodeConversation(text: String, expectedId: String? = null): AssistantConversation {
    val json = JSONObject(text)
    if (json.optInt("version", 0) != HISTORY_VERSION) throw IllegalArgumentException("unsupported version")
    val id = json.optString("id", "")
    if (id.isEmpty() || !safeId.matches(id)) throw IllegalArgumentException("invalid id")
    if (expectedId != null && id != expectedId) throw IllegalArgumentException("wrong file name")
    val at = json.optLong("at", 0L)
    val exchanges = ArrayList<AssistantExchange>()
    val array = json.optJSONArray("exchanges") ?: JSONArray()
    for (index in 0 until array.length()) {
        val objectValue = array.optJSONObject(index) ?: throw IllegalArgumentException("invalid exchange")
        exchanges.add(exchangeFromJson(objectValue, at))
    }
    val savedPageId = if (json.isNull("savedPageId")) null else json.optString("savedPageId", "").ifBlank { null }
    val savedCount = if (savedPageId == null) 0 else json.optInt("savedCount", 0).coerceIn(0, exchanges.size)
    return AssistantConversation(
        id = id,
        pageOrigin = json.optBoolean("pageOrigin", false),
        pagePrompt = null,
        draft = "",
        pageId = null,
        selection = null,
        exchanges = exchanges,
        savedPageId = savedPageId,
        savedCount = savedCount,
        model = json.optString("model", ""),
        who = json.optString("who", ""),
        createdAt = json.optLong("createdAt", at),
        updatedAt = at,
        foreign = false,
        includePage = true,
        includeSelection = true,
        searchWorkspace = false,
        includeCalendar = false,
        connections = emptyList(),
        filing = false,
    )
}

private fun exchangeToJson(exchange: AssistantExchange): JSONObject {
    val json = JSONObject()
    json.put("id", exchange.id)
    json.put("prompt", exchange.prompt)
    json.put("answer", exchange.answer)
    json.put("atMs", exchange.atMs)
    val context = exchange.context
    json.put("scope", context.scope?.name ?: JSONObject.NULL)
    json.put("pageId", context.pageId ?: JSONObject.NULL)
    json.put("addedPageIds", JSONArray(context.addedPageIds))
    json.put("quoteFingerprint", context.quoteFingerprint ?: JSONObject.NULL)
    json.put("calendar", context.calendar)
    json.put("editIds", JSONArray(exchange.editIds))
    json.put("notices", JSONArray(exchange.notices))
    json.put("lookups", JSONArray(exchange.lookups))
    val pages = JSONArray()
    for (page in exchange.pages) {
        pages.put(
            JSONObject()
                .put("id", page.id)
                .put("title", page.title)
                .put("icon", page.icon ?: JSONObject.NULL)
                .put("path", JSONArray(page.path))
                .put("updatedAt", page.updatedAt),
        )
    }
    json.put("pages", pages)
    val drafts = JSONArray()
    for (draft in exchange.drafts) {
        drafts.put(
            JSONObject()
                .put("title", draft.title)
                .put("start", draft.start)
                .put("end", draft.end)
                .put("calendar", draft.calendar),
        )
    }
    json.put("drafts", drafts)
    json.put("plainText", exchange.plainText)
    json.put("allowEdits", exchange.allowEdits)
    json.put("uncertain", exchange.uncertain)
    json.put("filing", exchange.filing)
    return json
}

private fun exchangeFromJson(json: JSONObject, fallbackAt: Long): AssistantExchange {
    val scopeName = if (json.isNull("scope")) null else json.optString("scope", "").ifBlank { null }
    val scope = scopeName?.let { name -> FfiAssistantScope.entries.firstOrNull { it.name == name } }
    val pageId = if (json.isNull("pageId")) null else json.optString("pageId", "").ifBlank { null }
    val added = strings(json.optJSONArray("addedPageIds"))
    val quoteFingerprint = if (json.isNull("quoteFingerprint")) null else json.optString("quoteFingerprint", "").ifBlank { null }
    val pagesArray = json.optJSONArray("pages") ?: JSONArray()
    val pages = ArrayList<FfiPageRef>(pagesArray.length())
    for (index in 0 until pagesArray.length()) {
        val page = pagesArray.optJSONObject(index) ?: continue
        val id = page.optString("id", "")
        if (id.isEmpty()) continue
        pages.add(
            FfiPageRef(
                id = id,
                title = page.optString("title", ""),
                icon = if (page.isNull("icon")) null else page.optString("icon", "").ifBlank { null },
                path = strings(page.optJSONArray("path")),
                updatedAt = page.optDouble("updatedAt", 0.0),
            ),
        )
    }
    val draftsArray = json.optJSONArray("drafts") ?: JSONArray()
    val drafts = ArrayList<FfiAssistantEvent>(draftsArray.length())
    for (index in 0 until draftsArray.length()) {
        val draft = draftsArray.optJSONObject(index) ?: continue
        drafts.add(
            FfiAssistantEvent(
                title = draft.optString("title", ""),
                start = draft.optString("start", ""),
                end = draft.optString("end", ""),
                calendar = draft.optString("calendar", ""),
            ),
        )
    }
    val atMs = json.optLong("atMs", fallbackAt)
    val id = json.optString("id", "").ifBlank { newExchangeId() }
    return AssistantExchange(
        id = id,
        prompt = json.optString("prompt", ""),
        answer = json.optString("answer", ""),
        pages = pages,
        editIds = strings(json.optJSONArray("editIds")),
        notices = strings(json.optJSONArray("notices")),
        lookups = strings(json.optJSONArray("lookups")),
        drafts = drafts,
        plainText = json.optBoolean("plainText", true),
        allowEdits = json.optBoolean("allowEdits", false),
        uncertain = json.optBoolean("uncertain", false),
        filing = json.optBoolean("filing", false),
        atMs = atMs,
        context = AssistantSentContext(
            scope = scope,
            pageId = pageId,
            addedPageIds = added,
            quoteFingerprint = quoteFingerprint,
            calendar = json.optBoolean("calendar", false),
            selection = null,
        ),
    )
}

private fun strings(array: JSONArray?): List<String> {
    if (array == null) return emptyList()
    val result = ArrayList<String>(array.length())
    for (index in 0 until array.length()) {
        val value = array.optString(index, "")
        if (value.isNotEmpty()) result.add(value)
    }
    return result
}

internal fun assistantIdentityWho(config: FfiAssistantConfig, keyGeneration: String): String {
    val material = "${config.provider.name}\u0000${config.baseUrl}\u0000${config.model}\u0000$keyGeneration"
    val digest = MessageDigest.getInstance("SHA-256").digest(material.toByteArray(Charsets.UTF_8))
    return digest.joinToString("") { "%02x".format(it) }
}
