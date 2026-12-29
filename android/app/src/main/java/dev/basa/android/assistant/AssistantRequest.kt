package dev.basa.android.assistant

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import java.security.MessageDigest
import java.time.LocalDate
import java.util.UUID
import uniffi.basa_ffi.AssistantTurnEvent
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantDraftInput
import uniffi.basa_ffi.FfiAssistantEvent
import uniffi.basa_ffi.FfiAssistantOutcome
import uniffi.basa_ffi.FfiAssistantRequest
import uniffi.basa_ffi.FfiAssistantScope
import uniffi.basa_ffi.FfiPageRef

enum class AssistantEditMode { ANSWERS, REVIEW, SAVE_TEXT }

enum class AssistantFailureKind {
    CANCELLED,
    EDIT_NOT_FOUND,
    NOT_SET_UP,
    PROVIDER,
    STALE,
    VAULT,
    STALE_CONFIG,
    MISSING_ROOT,
    NO_MODEL,
    FOREIGN,
    BUSY,
    REPLACE_NOT_ALLOWED,
    KEY_UNAVAILABLE,
    KEY_MISMATCH,
    KEY_RESTORE_FAILED,
    HISTORY_FAILED,
    SAVE_FAILED,
    GENERIC,
}

data class AssistantFailure(val kind: AssistantFailureKind, val detail: String? = null)

class AssistantInputException(val failure: AssistantFailure) : Exception(failure.detail ?: failure.kind.name)

internal fun sanitizeDetail(text: String?, secret: String?): String? {
    if (text.isNullOrBlank()) return null
    var out = text
    if (!secret.isNullOrEmpty()) out = out.replace(secret, "••••")
    out = out.replace(Regex("(?i)bearer\\s+[A-Za-z0-9._~+/=-]+"), "Bearer ••••")
    out = out.replace(Regex("\\bsk-[A-Za-z0-9_-]{8,}"), "sk-••••")
    out = out.filter { it == '\n' || it == '\t' || !it.isISOControl() }.trim()
    return out.take(1200).ifBlank { null }
}

internal fun selectionFingerprint(text: String?): String? {
    if (text == null) return null
    val digest = MessageDigest.getInstance("SHA-256").digest(text.toByteArray(Charsets.UTF_8))
    return digest.joinToString("") { "%02x".format(it) }
}

internal fun todayLocalDate(): String = LocalDate.now().toString()

data class AssistantSentContext(
    val scope: FfiAssistantScope?,
    val pageId: String?,
    val addedPageIds: List<String>,
    val quoteFingerprint: String?,
    val calendar: Boolean,
    val selection: String? = null,
)

internal data class AssistantControlState(
    val editMode: AssistantEditMode,
    val grantId: String?,
    val pageId: String?,
    val includePage: Boolean,
    val selection: String?,
    val includeSelection: Boolean,
    val connections: List<String>,
    val searchWorkspace: Boolean,
    val includeCalendar: Boolean,
    val filing: Boolean,
    val draft: String,
    val replyTo: String?,
    val useEarlier: Boolean,
    val excludedFacts: List<String>,
)

data class AssistantExchange(
    val id: String,
    val prompt: String,
    val answer: String,
    val pages: List<FfiPageRef>,
    val editIds: List<String>,
    val notices: List<String>,
    val lookups: List<String>,
    val drafts: List<FfiAssistantEvent>,
    val outcome: FfiAssistantOutcome,
    val steps: List<AssistantTurnEvent> = emptyList(),
    val citations: List<FfiPageRef> = emptyList(),
    val shownOnly: Boolean = false,
    val interrupted: Boolean = false,
    val allowEdits: Boolean,
    val uncertain: Boolean,
    val filing: Boolean,
    val atMs: Long,
    internal val context: AssistantSentContext,
)

/**
 * The conversation shown in the assistant sheet. Its fields are read directly by Compose; the
 * session owns identity, persistence and sending.
 */
class AssistantConversation internal constructor(
    val id: String,
    val pageOrigin: Boolean = false,
    val pagePrompt: String? = null,
    draft: String = pagePrompt ?: "",
    pageId: String? = null,
    selection: String? = null,
    exchanges: List<AssistantExchange> = emptyList(),
    savedPageId: String? = null,
    savedCount: Int = 0,
    model: String = "",
    who: String = "",
    createdAt: Long = 0L,
    updatedAt: Long = 0L,
    foreign: Boolean = false,
    includePage: Boolean = true,
    includeSelection: Boolean = true,
    searchWorkspace: Boolean = false,
    includeCalendar: Boolean = false,
    connections: List<String> = emptyList(),
    filing: Boolean = false,
) {
    var exchanges: List<AssistantExchange> by mutableStateOf(exchanges)
        internal set
    var savedPageId: String? by mutableStateOf(savedPageId)
        internal set
    var savedCount: Int by mutableStateOf(savedCount)
        internal set
    var field by mutableStateOf(TextFieldValue(draft, TextRange(draft.length)))
    var draft: String
        get() = this.field.text
        set(value) { this.field = TextFieldValue(value, TextRange(value.length)) }
    var replyTo by mutableStateOf<String?>(null)
    var useEarlier by mutableStateOf(false)
    var excludedFacts by mutableStateOf<List<String>>(emptyList())
    var pendingPages by mutableStateOf<List<String>>(emptyList())
    var pendingOpenPage by mutableStateOf<String?>(null)
    internal var draftGeneration = 0uL
    internal var lastDraft: FfiAssistantDraftInput? = null
    internal var sentGeneration: ULong? = null
    internal var deleted = false

    internal fun draftInput(): FfiAssistantDraftInput? {
        if (foreign || deleted || field.composition != null) return null
        val input = FfiAssistantDraftInput(
            conversationId = id, generation = draftGeneration, text = draft,
            selectionStart = field.selection.start.toUInt(), selectionEnd = field.selection.end.toUInt(),
            replyTo = replyTo, pageAuthored = pageOrigin,
            openPageId = if (draft.isEmpty()) null else pageId?.takeIf { includePage } ?: pendingOpenPage,
            attachedPageIds = if (draft.isEmpty()) emptyList() else (connections + pendingPages).distinct(),
        )
        if ((input == lastDraft && sentGeneration != draftGeneration) || (draft.isEmpty() && (lastDraft == null || sentGeneration == draftGeneration))) return null
        draftGeneration = maxOf(draftGeneration + 1uL, System.currentTimeMillis().toULong())
        return input.copy(generation = draftGeneration).also { lastDraft = it }
    }

    internal fun submitted() {
        sentGeneration = draftGeneration
        field = TextFieldValue()
        replyTo = null
        excludedFacts = emptyList()
        pendingPages = emptyList()
        pendingOpenPage = null
        selection = null
        includeSelection = true
        filing = false
    }
    var pageId: String? by mutableStateOf(pageId)
    var selection: String? by mutableStateOf(selection)
    var includePage: Boolean by mutableStateOf(includePage)
    var includeSelection: Boolean by mutableStateOf(includeSelection)
    var connections: List<String> by mutableStateOf(connections.toList())
    var filing: Boolean by mutableStateOf(filing)
    var foreign: Boolean by mutableStateOf(foreign)
        internal set

    var model: String = model
        internal set
    internal var who: String = who
    internal var createdAt: Long = createdAt
    internal var updatedAt: Long = updatedAt

    val timestamp: Long get() = updatedAt

    private var _searchWorkspace by mutableStateOf(searchWorkspace)
    var searchWorkspace: Boolean
        get() = _searchWorkspace
        set(value) {
            _searchWorkspace = value
            if (!value) _includeCalendar = false
        }

    private var _includeCalendar by mutableStateOf(includeCalendar && searchWorkspace)
    var includeCalendar: Boolean
        get() = _includeCalendar
        set(value) {
            _includeCalendar = value && _searchWorkspace
        }

    private var _mode by mutableStateOf(AssistantEditMode.ANSWERS)
    var mode: AssistantEditMode
        get() = _mode
        set(value) {
            _mode = clamp(value)
        }

    private var _nextMode by mutableStateOf<AssistantEditMode?>(null)
    internal var nextMode: AssistantEditMode?
        get() = _nextMode
        set(value) {
            _nextMode = value?.let(::clamp)
            _grantId = if (_nextMode == null) null else (_grantId ?: UUID.randomUUID().toString())
        }

    private var _grantId by mutableStateOf<String?>(null)
    internal val grantId: String? get() = _grantId

    internal var readOnly: () -> Boolean = { false }

    private fun clamp(value: AssistantEditMode): AssistantEditMode =
        if (value == AssistantEditMode.SAVE_TEXT && (pageOrigin || readOnly())) AssistantEditMode.REVIEW else value

    val editMode: AssistantEditMode
        get() {
            val chosen = _nextMode ?: _mode
            return if (chosen == AssistantEditMode.SAVE_TEXT && (pageOrigin || readOnly())) {
                AssistantEditMode.REVIEW
            } else {
                chosen
            }
        }

    val allowEdits: Boolean get() = editMode != AssistantEditMode.ANSWERS
    val proposeOnly: Boolean get() = editMode != AssistantEditMode.SAVE_TEXT
    val unsaved: Boolean get() = exchanges.size > savedCount
    val worthKeeping: Boolean
        get() = exchanges.isNotEmpty() || draft.isNotEmpty()

    internal fun chooseMode(mode: AssistantEditMode, once: Boolean) {
        if (once) {
            if (_mode == AssistantEditMode.SAVE_TEXT) _mode = AssistantEditMode.REVIEW
            _nextMode = clamp(mode)
            _grantId = if (_nextMode == null) null else UUID.randomUUID().toString()
        } else {
            _mode = clamp(mode)
            _nextMode = null
            _grantId = null
        }
    }

    internal fun consumeNextMode() {
        _nextMode = null
        _grantId = null
    }

    internal fun controlState(): AssistantControlState = AssistantControlState(
        editMode = editMode,
        grantId = _grantId,
        pageId = pageId,
        includePage = includePage,
        selection = selection,
        includeSelection = includeSelection,
        connections = connections.toList(),
        searchWorkspace = searchWorkspace,
        includeCalendar = includeCalendar,
        filing = filing,
        draft = draft,
        replyTo = replyTo,
        useEarlier = useEarlier,
        excludedFacts = excludedFacts,
    )

    /** Atomically checks the exact controls a preview was made from and consumes any one-send grant. */
    internal fun claimSend(controls: AssistantControlState): Boolean = synchronized(this) {
        if (controlState() != controls) return false
        consumeNextMode()
        true
    }

    internal fun refreshForeign(identityWho: String) {
        foreign = conversationIsForeign(this, identityWho)
        if (foreign) {
            mode = AssistantEditMode.ANSWERS
            nextMode = null
        }
    }

    internal fun answered(exchange: AssistantExchange) {
        exchanges = exchanges + exchange
        updatedAt = exchange.atMs
        if (exchange.outcome == FfiAssistantOutcome.NEEDS_SCOPE && draft.isEmpty()) replyTo = exchange.id
    }

    internal fun forgetEdit(id: String): Boolean {
        var changed = false
        exchanges = exchanges.map { exchange ->
            if (id in exchange.editIds) {
                changed = true
                exchange.copy(editIds = exchange.editIds.filter { it != id })
            } else {
                exchange
            }
        }
        return changed
    }
}

class Sent internal constructor(
    val prompt: String,
    val scope: FfiAssistantScope,
    val events: List<FfiAssistantEvent>,
    val localDate: String,
    val pageId: String?,
    val addedPageIds: List<String>,
    val selection: String?,
    val accountGeneration: ULong,
    val replyTo: String?,
    val replyPrompt: String?,
    val allowEdits: Boolean,
    val proposeOnly: Boolean,
    val conversationId: String,
    val replaceLast: Boolean,
    val filing: Boolean,
    val editMode: AssistantEditMode,
    internal val config: FfiAssistantConfig,
    internal val identity: String,
    internal val quoteFingerprint: String?,
    internal val calendarIncluded: Boolean,
    internal val pageIncluded: Boolean,
    internal val pageOrigin: Boolean,
    internal val controls: AssistantControlState,
    internal val generation: ULong,
    internal val calendarGeneration: Long?,
) {
    internal fun context(): AssistantSentContext = AssistantSentContext(
        scope = scope,
        pageId = pageId,
        addedPageIds = addedPageIds.toList(),
        quoteFingerprint = quoteFingerprint,
        calendar = calendarIncluded,
        selection = selection,
    )
}

internal fun request(id: String, sent: Sent, draftGeneration: ULong? = null): FfiAssistantRequest = FfiAssistantRequest(
    requestId = id,
    draftGeneration = draftGeneration,
    scope = sent.scope,
    events = if (sent.scope == FfiAssistantScope.WORKSPACE) sent.events.map { it.copy() } else emptyList(),
    localDate = sent.localDate,
    prompt = sent.prompt,
    pageId = sent.pageId,
    addedPageIds = sent.addedPageIds.toList(),
    selection = sent.selection,
    conversationId = sent.conversationId,
    replyTo = sent.replyTo,
    accountGeneration = sent.accountGeneration,
    useEarlier = sent.controls.useEarlier && !sent.replaceLast,
    pageAuthored = sent.pageOrigin,
    excludedFactIds = sent.controls.excludedFacts,
    allowEdits = sent.allowEdits,
    proposeOnly = sent.proposeOnly,
)

internal fun newExchangeId(): String = UUID.randomUUID().toString()

internal fun conversationIsForeign(conversation: AssistantConversation, identityWho: String): Boolean =
    identityWho.isEmpty() || conversation.who != identityWho

internal data class RetryScope(
    val pageId: String?,
    val selection: String?,
    val connections: List<String>,
    val scope: FfiAssistantScope,
)

/** Intersects the previous request's context with the grants the conversation still has. */
internal fun retryScope(
    last: AssistantSentContext,
    currentPageId: String?,
    includePage: Boolean,
    currentSelection: String?,
    includeSelection: Boolean,
    currentConnections: List<String>,
    searchWorkspace: Boolean,
    exists: (String) -> Boolean,
): RetryScope {
    val live = currentConnections.filter(exists).toSet()
    val pageId = last.pageId?.takeIf { exists(it) && includePage && it == currentPageId }
    val selection = if (pageId != null && includeSelection && last.selection != null &&
        currentSelection == last.selection
    ) {
        last.selection
    } else {
        null
    }
    val connections = last.addedPageIds.filter { it in live }.distinct().take(6)
    val scope = if (last.scope == FfiAssistantScope.WORKSPACE && searchWorkspace) {
        FfiAssistantScope.WORKSPACE
    } else {
        FfiAssistantScope.PROVIDED
    }
    return RetryScope(pageId, selection, connections, scope)
}
