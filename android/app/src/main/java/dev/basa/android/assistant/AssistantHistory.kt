package dev.basa.android.assistant

import java.io.File
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import uniffi.basa_ffi.FfiAssistantConversation
import uniffi.basa_ffi.FfiAssistantDraft
import uniffi.basa_ffi.FfiAssistantDraftInput
import uniffi.basa_ffi.FfiAssistantImport
import uniffi.basa_ffi.FfiAssistantImportTurn
import uniffi.basa_ffi.FfiAssistantOutcome
import uniffi.basa_ffi.FfiAssistantReply
import java.nio.file.Files
import java.security.MessageDigest
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantEvent
import uniffi.basa_ffi.FfiAssistantScope
import uniffi.basa_ffi.FfiPageRef

private const val HISTORY_VERSION = 1
private val safeId = Regex("^[A-Za-z0-9_-]{1,80}$")

internal data class HistoryLoad(
    val conversations: List<AssistantConversation>,
    val problems: List<String>,
)

/** Read-only legacy import. Never prune a source file before or after importing. */
internal class AssistantHistory(root: File) {
    private val folder = File(root, "conversations")

    fun load(): HistoryLoad {
        val entries = try {
            require(!Files.isSymbolicLink(folder.toPath())) { "Unsafe conversation folder" }
            folder.listFiles()
        } catch (error: Throwable) {
            return HistoryLoad(emptyList(), listOf(error.message ?: "Could not read earlier conversations."))
        } ?: return HistoryLoad(emptyList(), emptyList())
        val problems = ArrayList<String>()
        val conversations = ArrayList<AssistantConversation>()
        for (entry in entries) {
            if (Files.isSymbolicLink(entry.toPath()) || !entry.isFile || !entry.name.endsWith(".json")) continue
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
        return HistoryLoad(conversations, problems)
    }

    fun forget(id: String) {
        if (!safeId.matches(id)) return
        Files.deleteIfExists(File(folder, "$id.json").toPath())
    }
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
        outcome = FfiAssistantOutcome.ANSWERED,
        shownOnly = true,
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

internal fun AssistantConversation.importRecord() = FfiAssistantImport(
    conversationId = id,
    model = model,
    updatedMs = updatedAt.coerceAtLeast(0).toULong(),
    proposeOnly = pageOrigin,
    filedPageId = savedPageId,
    filedTurns = (2 * savedCount).toUInt(),
    turns = exchanges.flatMap { exchange ->
        val at = exchange.atMs.coerceAtLeast(0).toULong()
        listOf(FfiAssistantImportTurn(true, exchange.prompt, at), FfiAssistantImportTurn(false, exchange.answer, at))
    },
)

internal fun exchangeFromReply(
    id: String,
    prompt: String,
    reply: FfiAssistantReply?,
    context: AssistantSentContext,
    at: Long,
    shownOnly: Boolean = false,
    filing: Boolean = false,
): AssistantExchange {
    val outcome = reply?.outcome ?: FfiAssistantOutcome.FAILED
    return AssistantExchange(
        id = id, prompt = prompt, answer = reply?.text.orEmpty(), outcome = outcome,
        interrupted = reply == null, steps = reply?.steps.orEmpty(), citations = reply?.citations.orEmpty(),
        pages = reply?.pagesRead.orEmpty(), editIds = reply?.edits.orEmpty().map { it.id },
        notices = reply?.notices.orEmpty(), lookups = reply?.lookups.orEmpty(),
        drafts = reply?.calendarDrafts.orEmpty(), allowEdits = !reply?.edits.isNullOrEmpty(),
        uncertain = outcome == FfiAssistantOutcome.INCOMPLETE || outcome == FfiAssistantOutcome.PARTIAL,
        filing = filing, atMs = at, context = context, shownOnly = shownOnly,
    )
}

internal fun restoreConversation(
    record: FfiAssistantConversation?,
    draft: FfiAssistantDraft?,
    who: String,
    legacy: AssistantConversation?,
): AssistantConversation {
    val summary = record?.summary
    val foreign = summary?.sameProvider == false || draft?.otherProvider == true
    val exchanges = record?.exchanges.orEmpty().mapIndexed { index, turn ->
        val exchange = exchangeFromReply(
            turn.requestId, turn.prompt, turn.reply,
            AssistantSentContext(turn.scope, turn.openPageId, turn.addedPageIds, null, false),
            turn.askedMs.toLong(), turn.shownOnly,
        )
        // Only carry forward links to the original local actions, never old permissions or provider text.
        val prior = legacy?.exchanges?.getOrNull(index)
        if (turn.shownOnly && prior != null && prior.prompt == turn.prompt && prior.answer == exchange.answer) {
            exchange.copy(editIds = prior.editIds, filing = prior.filing)
        } else exchange
    }
    val chat = AssistantConversation(
        id = summary?.id ?: requireNotNull(draft).conversationId,
        pageOrigin = summary?.proposeOnly == true || draft?.pageAuthored == true,
        exchanges = exchanges, who = if (foreign) "" else who, model = summary?.model.orEmpty(),
        savedPageId = summary?.filedPageId, savedCount = (summary?.filedTurns?.toInt() ?: 0) / 2,
        updatedAt = maxOf(summary?.updatedMs ?: 0uL, draft?.updatedMs ?: 0uL).toLong(),
        foreign = foreign, includePage = false, includeSelection = false,
    )
    if (draft != null) {
        chat.field = TextFieldValue(draft.text, TextRange(
            draft.selectionStart.toInt().coerceIn(0, draft.text.length),
            draft.selectionEnd.toInt().coerceIn(0, draft.text.length),
        ))
        chat.draftGeneration = draft.generation
        chat.pendingOpenPage = draft.openPageId
        chat.pendingPages = draft.attachedPageIds
        chat.lastDraft = FfiAssistantDraftInput(
            conversationId = draft.conversationId, generation = draft.generation, text = draft.text,
            selectionStart = draft.selectionStart, selectionEnd = draft.selectionEnd, replyTo = draft.replyTo,
            pageAuthored = draft.pageAuthored, openPageId = draft.openPageId, attachedPageIds = draft.attachedPageIds,
        )
    }
    chat.replyTo = if (draft == null) summary?.pendingRequestId else draft.replyTo
    return chat
}
