package dev.basa.android.assistant

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.app.Workspace
import java.io.File
import java.security.MessageDigest
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantEvent
import uniffi.basa_ffi.FfiAssistantScope
import uniffi.basa_ffi.FfiUpkeepReport

class AssistantSession internal constructor(val workspace: Workspace) {
    private val keys: AssistantKeys by lazy { AssistantKeys(workspace) }
    private val rootHash: String by lazy {
        val digest = MessageDigest.getInstance("SHA-256").digest(workspace.stateKey.toByteArray(Charsets.UTF_8))
        digest.joinToString("") { "%02x".format(it) }
    }
    private val history: AssistantHistory by lazy {
        AssistantHistory(File(workspace.application.noBackupFilesDir, "assistant/$rootHash"))
    }
    private val historyGate = Mutex()
    private val loadGate = Mutex()
    private val run = AssistantRun(workspace)

    val settings: AssistantSettingsStore by lazy { AssistantSettingsStore(this) }
    val review: AssistantReview by lazy { AssistantReview(workspace) }
    val upkeep: AssistantRules by lazy { AssistantRules(workspace, this) }
    val report: FfiUpkeepReport? get() = upkeep.report

    private var loadedOnce = false
    private var savingDepth = 0
    private var returnTo: AssistantConversation? = null
    private var pendingReplacement: PendingReplacement? = null

    internal var identityWho: String = ""
        private set

    var config: FfiAssistantConfig? by mutableStateOf(null)
        private set
    var current: AssistantConversation by mutableStateOf(freshConversation())
        private set
    var earlier: List<AssistantConversation> by mutableStateOf(emptyList())
        private set
    var loading: Boolean by mutableStateOf(false)
        private set
    var saving: Boolean by mutableStateOf(false)
        private set
    var failure: AssistantFailure? by mutableStateOf(null)
    var historyFailure: AssistantFailure? by mutableStateOf(null)
        private set
    var settingsProblem: AssistantSettingsProblem? by mutableStateOf(null)
        private set
    var settingsProblemDetail: String? by mutableStateOf(null)
        private set

    val provider: FfiAssistantConfig?
        get() = if (settingsProblem != null) null else config?.takeIf { it.usable() }
    val busy: Boolean get() = run.busy
    val stopping: Boolean get() = run.stopping
    val progress: String? get() = run.progress

    private data class PendingReplacement(
        val original: AssistantConversation?,
        val originalExchanges: List<AssistantExchange>,
        val originalSavedPageId: String?,
        val originalSavedCount: Int,
        val originalId: String,
        val targetId: String,
        val forked: Boolean,
    )

    private fun freshConversation(
        pageId: String? = null,
        pageOrigin: Boolean = false,
        pagePrompt: String? = null,
        draft: String = pagePrompt ?: "",
        selection: String? = null,
    ): AssistantConversation {
        val now = System.currentTimeMillis()
        return AssistantConversation(
            id = UUID.randomUUID().toString(),
            pageOrigin = pageOrigin,
            pagePrompt = pagePrompt,
            draft = draft,
            pageId = pageId,
            selection = selection,
            model = config?.model.orEmpty(),
            who = identityWho,
            createdAt = now,
            updatedAt = now,
        ).also { it.readOnly = { workspace.readOnly } }
    }

    private fun copyConversation(
        source: AssistantConversation,
        id: String,
        exchanges: List<AssistantExchange> = source.exchanges,
        savedPageId: String? = source.savedPageId,
        savedCount: Int = source.savedCount,
    ): AssistantConversation {
        val copy = AssistantConversation(
            id = id,
            pageOrigin = source.pageOrigin,
            pagePrompt = source.pagePrompt,
            draft = source.draft,
            pageId = source.pageId,
            selection = source.selection,
            exchanges = exchanges,
            savedPageId = savedPageId,
            savedCount = savedCount,
            model = source.model,
            who = source.who,
            createdAt = source.createdAt,
            updatedAt = source.updatedAt,
            foreign = source.foreign,
            includePage = source.includePage,
            includeSelection = source.includeSelection,
            searchWorkspace = source.searchWorkspace,
            includeCalendar = source.includeCalendar,
            connections = source.connections,
            filing = source.filing,
        )
        copy.mode = source.mode
        copy.nextMode = null
        copy.readOnly = source.readOnly
        return copy
    }

    internal fun enterSaving() {
        savingDepth += 1
        saving = true
    }

    internal fun leaveSaving() {
        savingDepth = (savingDepth - 1).coerceAtLeast(0)
        if (savingDepth == 0) saving = false
    }

    internal fun blockSends(problem: AssistantSettingsProblem, detail: String?) {
        settingsProblem = problem
        settingsProblemDetail = detail
    }

    internal fun clearSettingsProblem() {
        settingsProblem = null
        settingsProblemDetail = null
    }

    private fun reconcileForeign() {
        for (conversation in earlier) conversation.refreshForeign(identityWho)
        current.refreshForeign(identityWho)
    }

    private fun archiveConversation(conversation: AssistantConversation) {
        if (conversation.exchanges.isEmpty() && conversation.draft.isBlank()) return
        earlier = listOf(conversation) + earlier.filterNot { it.id == conversation.id }
    }

    suspend fun load() {
        loadGate.withLock {
            loading = true
            try {
                settings.recoverPending()
                var raw: FfiAssistantConfig? = null
                var rawProblem: AssistantSettingsException? = null
                try {
                    raw = workspace.perform { vault -> vault.assistantConfig() }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    rawProblem = AssistantSettingsException(
                        AssistantSettingsProblem.FAILED,
                        sanitizeDetail(error.message, null),
                    )
                }
                var valid: FfiAssistantConfig? = null
                if (raw != null && rawProblem == null) {
                    try {
                        valid = validatedAssistantConfig(raw, requireModel = true)
                    } catch (error: AssistantSettingsException) {
                        rawProblem = error
                    }
                }
                val generation: String
                var problem: AssistantSettingsProblem? = null
                var problemDetail: String? = null
                if (valid == null) {
                    generation = "none"
                    if (rawProblem != null) {
                        problem = rawProblem.problem
                        problemDetail = rawProblem.detail
                    }
                } else {
                    val state = keys.inspect(valid.baseUrl)
                    when (state) {
                        is AssistantKeyState.Present -> generation = state.generation
                        is AssistantKeyState.Mismatch -> {
                            generation = "none"
                            problem = AssistantSettingsProblem.KEY_MISMATCH
                        }
                        is AssistantKeyState.Unreadable -> {
                            generation = "none"
                            problem = AssistantSettingsProblem.KEY_UNAVAILABLE
                            problemDetail = state.detail
                        }
                        AssistantKeyState.Absent -> generation = "none"
                    }
                }
                val nextWho = if (valid == null) "" else assistantIdentityWho(valid, generation)
                val loaded = withContext(Dispatchers.IO) { history.load() }

                if (identityWho.isEmpty()) {
                    identityWho = nextWho
                    config = valid
                    current.who = nextWho
                    current.model = valid?.model.orEmpty()
                    current.readOnly = { workspace.readOnly }
                } else if (identityWho != nextWho || config != valid) {
                    applyConfig(valid, generation)
                } else {
                    config = valid
                }

                val activeId = current.id
                val existingIds = earlier.map { it.id }.toSet()
                val merged = ArrayList<AssistantConversation>()
                merged.addAll(earlier)
                for (conversation in loaded.conversations) {
                    if (conversation.id == activeId || conversation.id in existingIds) continue
                    merged.add(conversation)
                }
                merged.sortWith(compareByDescending<AssistantConversation> { it.timestamp })
                earlier = merged
                for (conversation in earlier) {
                    conversation.refreshForeign(identityWho)
                    conversation.readOnly = { workspace.readOnly }
                }
                current.refreshForeign(identityWho)
                if (problem != null) {
                    blockSends(problem, problemDetail)
                } else if (settingsProblem != AssistantSettingsProblem.KEY_RESTORE_FAILED) {
                    clearSettingsProblem()
                }
                historyFailure = if (loaded.problems.isEmpty()) {
                    null
                } else {
                    AssistantFailure(AssistantFailureKind.HISTORY_FAILED, loaded.problems.joinToString("\n").take(1200))
                }
                loadedOnce = true
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                val detail = sanitizeDetail(error.message, null)
                failure = AssistantFailure(AssistantFailureKind.GENERIC, detail)
                historyFailure = AssistantFailure(AssistantFailureKind.HISTORY_FAILED, detail)
            } finally {
                loading = false
            }
        }
    }

    internal suspend fun applyConfig(next: FfiAssistantConfig?, keyGeneration: String) {
        val nextWho = if (next == null) "" else assistantIdentityWho(next, keyGeneration)
        val nextModel = next?.model.orEmpty()
        val changed = nextWho != identityWho || next != config
        if (!changed) {
            config = next
            current.readOnly = { workspace.readOnly }
            return
        }
        stopAndSettle()
        val previous = current
        if (previous.worthKeeping) {
            previous.foreign = identityWho.isNotEmpty() && identityWho != nextWho
            archiveConversation(previous)
        }
        identityWho = nextWho
        config = next
        val pageId = previous.pageId
        current = freshConversation().also {
            it.pageId = pageId
            it.model = nextModel
            it.who = nextWho
            it.readOnly = { workspace.readOnly }
        }
        reconcileForeign()
        upkeep.clearReport()
        returnTo = null
        failure = null
    }

    internal suspend fun stopAndSettle() {
        run.stop()
        upkeep.stop()
        run.awaitIdle()
        upkeep.awaitIdle()
    }

    internal suspend fun prepareApprovedRun(approved: FfiAssistantConfig, expectedWho: String): String? {
        workspace.flushEditor()
        settings.recoverPending()
        if (settingsProblem != null) {
            val kind = when (settingsProblem) {
                AssistantSettingsProblem.KEY_MISMATCH -> AssistantFailureKind.KEY_MISMATCH
                AssistantSettingsProblem.KEY_UNAVAILABLE -> AssistantFailureKind.KEY_UNAVAILABLE
                AssistantSettingsProblem.KEY_RESTORE_FAILED -> AssistantFailureKind.KEY_RESTORE_FAILED
                else -> AssistantFailureKind.NOT_SET_UP
            }
            throw AssistantInputException(AssistantFailure(kind, settingsProblemDetail))
        }
        val stored = workspace.perform { vault -> vault.assistantConfig() }
        if (stored == null || stored != approved || identityWho != expectedWho) {
            throw AssistantInputException(AssistantFailure(AssistantFailureKind.STALE_CONFIG))
        }
        val secret = try {
            keys.read(approved.baseUrl)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw AssistantInputException(
                AssistantFailure(AssistantFailureKind.KEY_UNAVAILABLE, sanitizeDetail(error.message, null)),
            )
        }
        if (assistantEndpointProblem(approved.baseUrl, secret != null) != null) {
            throw AssistantInputException(AssistantFailure(AssistantFailureKind.NOT_SET_UP))
        }
        if (AssistantService.matching(approved.baseUrl).first.isHosted && secret == null) {
            throw AssistantInputException(AssistantFailure(AssistantFailureKind.NOT_SET_UP))
        }
        return secret
    }

    fun open(pageId: String?, selection: String?, prompt: String?) {
        val retain = current.worthKeeping || run.busy
        if (prompt != null) {
            if (retain) {
                archiveConversation(current)
                returnTo = current
            } else {
                returnTo = null
            }
            current = freshConversation(
                pageId = pageId,
                pageOrigin = true,
                pagePrompt = prompt,
                draft = prompt,
                selection = selection,
            )
            failure = null
            return
        }
        if (current.pageOrigin && !retain) {
            val restored = returnTo
            if (restored != null) {
                earlier = earlier.filterNot { it.id == restored.id }
                current = restored
            } else {
                current = freshConversation()
            }
            returnTo = null
        }
        val samePage = current.pageId == pageId
        if (selection != null || !samePage) {
            current.selection = selection
            current.includeSelection = true
        }
        current.pageId = pageId
    }

    fun newChat() {
        if (run.busy || saving) return
        val old = current
        if (old.exchanges.isNotEmpty()) archiveConversation(old)
        val pageId = old.pageId
        current = freshConversation(pageId = pageId)
        returnTo = null
        failure = null
    }

    fun resume(id: String) {
        if (run.busy || saving) return
        if (current.id == id) return
        val target = earlier.firstOrNull { it.id == id } ?: return
        if (current.worthKeeping) archiveConversation(current)
        earlier = earlier.filterNot { it.id == id }
        target.mode = AssistantEditMode.ANSWERS
        target.nextMode = null
        target.searchWorkspace = false
        target.includeCalendar = false
        target.connections = emptyList()
        target.filing = false
        target.pageId = target.pageId?.takeIf { workspace.page(it) != null }
        target.refreshForeign(identityWho)
        target.readOnly = { workspace.readOnly }
        current = target
        returnTo = null
        failure = null
    }

    fun forget(id: String) {
        if (run.busy || saving) return
        earlier = earlier.filterNot { it.id == id }
        if (current.id == id) {
            val pageId = current.pageId
            current = freshConversation(pageId = pageId)
            returnTo = null
        }
        workspace.scope.launch {
            try {
                withContext(Dispatchers.IO) { history.forget(id) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                historyFailure = AssistantFailure(
                    AssistantFailureKind.HISTORY_FAILED,
                    sanitizeDetail(error.message, null),
                )
                workspace.report(error)
            }
        }
    }

    fun setEditMode(mode: AssistantEditMode, once: Boolean = false) {
        current.chooseMode(mode, once)
    }

    fun addConnection(id: String): Boolean {
        if (run.busy || saving) return false
        if (id in current.connections) return false
        if (current.connections.size >= 6) return false
        if (workspace.page(id) == null) return false
        current.connections = current.connections + id
        return true
    }

    fun removeConnection(id: String) {
        current.connections = current.connections.filterNot { it == id }
    }

    fun missingConnections(): List<String> =
        current.connections.filter { workspace.page(it) == null }

    fun validationFailure(): AssistantFailure? {
        if (provider == null) {
            return if (config == null) AssistantFailure(AssistantFailureKind.NO_MODEL)
            else AssistantFailure(AssistantFailureKind.NOT_SET_UP, settingsProblemDetail)
        }
        if (current.foreign) return AssistantFailure(AssistantFailureKind.FOREIGN)
        if (run.busy || saving) return AssistantFailure(AssistantFailureKind.BUSY)
        val roots = current.connections
        if (roots.size > 6 || roots.distinct().size != roots.size) {
            return AssistantFailure(AssistantFailureKind.GENERIC)
        }
        if (missingConnections().isNotEmpty()) return AssistantFailure(AssistantFailureKind.MISSING_ROOT)
        val open = current.pageId
        if (current.includePage && open != null && workspace.page(open) == null) {
            return AssistantFailure(AssistantFailureKind.MISSING_ROOT)
        }
        return null
    }

    fun canReplace(): Boolean {
        if (current.foreign || run.busy || saving) return false
        val last = current.exchanges.lastOrNull() ?: return false
        if (last.filing || last.uncertain) return false
        if (last.editIds.any { id ->
                val edit = review.items.firstOrNull { it.id == id }
                edit == null || edit.state != uniffi.basa_ffi.FfiAssistantEditState.UNDONE
            }
        ) {
            return false
        }
        if (last.context.quoteFingerprint != null && last.context.selection == null) return false
        return true
    }

    fun editLastQuestion(): Boolean {
        if (!canReplace()) return false
        if (current.draft.isNotBlank()) return false
        val last = current.exchanges.lastOrNull() ?: return false
        val lastPage = last.context.pageId?.takeIf { workspace.page(it) != null }
        if (lastPage == null || current.pageId != lastPage) current.includePage = false
        if (lastPage == null || current.pageId != lastPage || last.context.selection == null ||
            current.selection != last.context.selection
        ) {
            current.includeSelection = false
        }
        current.draft = last.prompt
        current.consumeNextMode()
        current.filing = false
        return true
    }

    suspend fun preview(
        events: List<FfiAssistantEvent>,
        replaceLast: Boolean = false,
        calendarGeneration: Long? = null,
    ): Sent {
        if (!loadedOnce) load()
        validationFailure()?.let { throw AssistantInputException(it) }
        val activeConfig = provider ?: throw AssistantInputException(AssistantFailure(AssistantFailureKind.NO_MODEL))
        if (replaceLast && !canReplace()) {
            throw AssistantInputException(AssistantFailure(AssistantFailureKind.REPLACE_NOT_ALLOWED))
        }
        val askAgain = replaceLast && current.draft.isBlank()
        val last = current.exchanges.lastOrNull()
        if (replaceLast && askAgain && last == null) {
            throw AssistantInputException(AssistantFailure(AssistantFailureKind.REPLACE_NOT_ALLOWED))
        }
        val prompt: String
        val pageId: String?
        val selection: String?
        val connections: List<String>
        val scope: FfiAssistantScope
        val eventsSnapshot: List<FfiAssistantEvent>
        if (replaceLast && askAgain && last != null) {
            prompt = last.prompt
            val retry = retryScope(
                last = last.context,
                currentPageId = current.pageId,
                includePage = current.includePage,
                currentSelection = current.selection,
                includeSelection = current.includeSelection,
                currentConnections = current.connections,
                searchWorkspace = current.searchWorkspace,
                exists = { workspace.page(it) != null },
            )
            pageId = retry.pageId
            selection = retry.selection
            connections = retry.connections
            scope = retry.scope
            eventsSnapshot = emptyList()
        } else {
            prompt = current.draft
            val includedPage = current.pageId?.takeIf { current.includePage && workspace.page(it) != null }
            pageId = includedPage
            selection = if (pageId != null && current.includeSelection) current.selection else null
            connections = current.connections.distinct().take(6)
            scope = if (current.searchWorkspace) FfiAssistantScope.WORKSPACE else FfiAssistantScope.PROVIDED
            eventsSnapshot = if (scope == FfiAssistantScope.WORKSPACE && current.includeCalendar) {
                events.map { it.copy() }
            } else {
                emptyList()
            }
        }
        val calendarIncluded = scope == FfiAssistantScope.WORKSPACE && current.includeCalendar &&
            !(replaceLast && askAgain)
        if (prompt.isBlank()) throw AssistantInputException(AssistantFailure(AssistantFailureKind.GENERIC))
        if (selection != null && pageId == null) {
            throw AssistantInputException(AssistantFailure(AssistantFailureKind.GENERIC))
        }
        val mode = current.editMode
        val allowEdits = mode != AssistantEditMode.ANSWERS
        val proposeOnly = mode != AssistantEditMode.SAVE_TEXT || current.pageOrigin || workspace.readOnly
        val quoteFingerprint = selectionFingerprint(selection)
        val boundary = AssistantSentContext(
            scope = scope,
            pageId = pageId,
            addedPageIds = connections,
            quoteFingerprint = quoteFingerprint,
            calendar = eventsSnapshot.isNotEmpty(),
            selection = selection,
        )
        val exchangesForHistory = if (replaceLast) current.exchanges.dropLast(1) else current.exchanges
        val (history, omitted) = eligibleHistory(exchangesForHistory, boundary)
        return Sent(
            prompt = prompt,
            scope = scope,
            events = eventsSnapshot,
            localDate = todayLocalDate(),
            pageId = pageId,
            addedPageIds = connections.toList(),
            selection = selection,
            history = history.map { it.copy() },
            allowEdits = allowEdits,
            proposeOnly = proposeOnly,
            conversationId = current.id,
            replaceLast = replaceLast,
            historyOmitted = omitted,
            filing = current.filing,
            editMode = mode,
            config = activeConfig.copy(),
            identity = identityWho,
            quoteFingerprint = quoteFingerprint,
            calendarIncluded = eventsSnapshot.isNotEmpty(),
            pageIncluded = pageId != null,
            pageOrigin = current.pageOrigin,
            controls = current.controlState(),
            generation = workspace.generation,
            calendarGeneration = if (calendarIncluded) calendarGeneration else null,
        )
    }

    fun send(sent: Sent) {
        if (run.busy) {
            failure = AssistantFailure(AssistantFailureKind.BUSY)
            return
        }
        if (saving) {
            failure = AssistantFailure(AssistantFailureKind.BUSY)
            return
        }
        val activeConfig = provider
        if (activeConfig == null) {
            failure = AssistantFailure(AssistantFailureKind.NO_MODEL)
            return
        }
        if (current.foreign || conversationIsForeign(current, identityWho)) {
            failure = AssistantFailure(AssistantFailureKind.FOREIGN)
            return
        }
        if (sent.conversationId != current.id || sent.identity != identityWho || sent.config != activeConfig) {
            failure = AssistantFailure(AssistantFailureKind.STALE_CONFIG)
            return
        }
        if (settingsProblem != null) {
            failure = AssistantFailure(AssistantFailureKind.NOT_SET_UP, settingsProblemDetail)
            return
        }
        if ((workspace.readOnly || current.pageOrigin) && !sent.proposeOnly) {
            failure = AssistantFailure(AssistantFailureKind.STALE_CONFIG)
            return
        }
        if (sent.generation != workspace.generation) {
            failure = AssistantFailure(AssistantFailureKind.STALE_CONFIG)
            return
        }
        if (sent.calendarGeneration != null && workspace.calendar.generation != sent.calendarGeneration) {
            failure = AssistantFailure(AssistantFailureKind.STALE_CONFIG)
            return
        }
        if (sent.prompt.isBlank()) {
            failure = AssistantFailure(AssistantFailureKind.GENERIC)
            return
        }
        if (sent.selection != null && sent.pageId == null) {
            failure = AssistantFailure(AssistantFailureKind.STALE_CONFIG)
            return
        }
        if (sent.pageId != null && workspace.page(sent.pageId) == null) {
            failure = AssistantFailure(AssistantFailureKind.MISSING_ROOT)
            return
        }
        if (sent.addedPageIds.any { workspace.page(it) == null } || sent.addedPageIds.size > 6 ||
            sent.addedPageIds.distinct().size != sent.addedPageIds.size
        ) {
            failure = AssistantFailure(AssistantFailureKind.MISSING_ROOT)
            return
        }
        if (sent.replaceLast && !canReplace()) {
            failure = AssistantFailure(AssistantFailureKind.REPLACE_NOT_ALLOWED)
            return
        }
        val claimed = synchronized(current) { current.claimSend(sent.controls) }
        if (!claimed) {
            failure = AssistantFailure(AssistantFailureKind.STALE_CONFIG)
            return
        }
        current.includeCalendar = false

        failure = null

        var target: AssistantConversation = current
        var pending: PendingReplacement? = null
        if (sent.replaceLast) {
            val original = current
            val lastSaved = original.savedCount > original.exchanges.size - 1
            if (lastSaved) {
                val forked = copyConversation(
                    original,
                    id = UUID.randomUUID().toString(),
                    exchanges = original.exchanges.dropLast(1),
                    savedPageId = null,
                    savedCount = 0,
                )
                pending = PendingReplacement(
                    original = original,
                    originalExchanges = original.exchanges,
                    originalSavedPageId = original.savedPageId,
                    originalSavedCount = original.savedCount,
                    originalId = original.id,
                    targetId = forked.id,
                    forked = true,
                )
                earlier = listOf(original) + earlier.filterNot { it.id == original.id }
                original.foreign = false
                current = forked
                target = forked
            } else {
                pending = PendingReplacement(
                    original = null,
                    originalExchanges = original.exchanges,
                    originalSavedPageId = original.savedPageId,
                    originalSavedCount = original.savedCount,
                    originalId = original.id,
                    targetId = original.id,
                    forked = false,
                )
                original.exchanges = original.exchanges.dropLast(1)
                target = original
            }
            pendingReplacement = pending
        }

        val requestId = UUID.randomUUID().toString()
        val ffiRequest = request(requestId, sent)
        val secretHolder = arrayOfNulls<String>(1)
        var committed = false
        val started = run.start(
            requestId = requestId,
            prepare = { _ ->
                if ((workspace.readOnly || sent.pageOrigin) && !sent.proposeOnly) {
                    throw AssistantInputException(AssistantFailure(AssistantFailureKind.STALE_CONFIG))
                }
                val secret = prepareApprovedRun(sent.config, sent.identity)
                secretHolder[0] = secret
                AssistantRun.PreparedKey(secret)
            },
            work = { id ->
                val secret = secretHolder[0]
                val reply = workspace.perform { vault -> vault.assistantAsk(sent.config, ffiRequest, secret) }
                for (edit in reply.edits.reversed()) review.update(edit)
                val now = System.currentTimeMillis()
                val exchange = AssistantExchange(
                    id = newExchangeId(),
                    prompt = sent.prompt,
                    answer = reply.text,
                    pages = reply.pagesRead.map { it.copy() },
                    editIds = reply.edits.map { it.id },
                    notices = reply.notices.toList(),
                    lookups = reply.lookups.toList(),
                    drafts = reply.calendarDrafts.map { it.copy() },
                    plainText = reply.plainText,
                    allowEdits = sent.allowEdits,
                    uncertain = reply.notices.isNotEmpty(),
                    filing = sent.filing,
                    atMs = now,
                    context = sent.context(),
                )
                val conversation = if (current.id == target.id) current else earlier.firstOrNull { it.id == target.id }
                if (conversation != null) {
                    conversation.answered(sent.prompt, exchange)
                    committed = true
                    pendingReplacement = null
                    persistConversation(conversation)
                    if (pending?.forked == true) {
                        pending?.original?.let { original -> persistConversation(original) }
                    }
                } else {
                    committed = true
                    pendingReplacement = null
                }
            },
            onFailure = { failureValue ->
                this.failure = failureValue
            },
            onFinally = {
                secretHolder[0] = null
                val pendingNow = pendingReplacement
                if (!committed && pendingNow != null) {
                    restoreReplacement(pendingNow)
                    pendingReplacement = null
                }
                try {
                    workspace.refresh()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
                try {
                    review.load(null)
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                    // AssistantReview surfaces its own failure.
                }
            },
        )
        if (!started) {
            this.failure = AssistantFailure(AssistantFailureKind.BUSY)
            val pendingNow = pendingReplacement
            if (pendingNow != null) {
                restoreReplacement(pendingNow)
                pendingReplacement = null
            }
        }
    }

    private fun restoreReplacement(pending: PendingReplacement) {
        if (pending.forked) {
            val original = pending.original ?: return
            val activeIsTarget = current.id == pending.targetId
            earlier = earlier.filterNot { it.id == pending.targetId || it.id == pending.originalId }
            original.exchanges = pending.originalExchanges
            original.savedPageId = pending.originalSavedPageId
            original.savedCount = pending.originalSavedCount
            if (activeIsTarget) {
                current = original
            } else {
                original.foreign = conversationIsForeign(original, identityWho)
                earlier = listOf(original) + earlier
            }
        } else {
            val conversation = if (current.id == pending.targetId) current else earlier.firstOrNull { it.id == pending.targetId }
            if (conversation != null) {
                conversation.exchanges = pending.originalExchanges
                conversation.savedPageId = pending.originalSavedPageId
                conversation.savedCount = pending.originalSavedCount
            }
        }
    }

    fun stop() {
        run.stop()
        upkeep.stop()
    }

    suspend fun save(all: Boolean) {
        if (run.busy) {
            failure = AssistantFailure(AssistantFailureKind.BUSY)
            return
        }
        if (saving) return
        val activeConfig = provider ?: config?.takeIf { it.usable() }
        if (activeConfig == null) {
            failure = AssistantFailure(AssistantFailureKind.NO_MODEL)
            return
        }
        if (!all && current.foreign) {
            failure = AssistantFailure(AssistantFailureKind.FOREIGN)
            return
        }
        val targets = if (all) {
            (earlier + current).filter { !it.foreign && it.unsaved && it.exchanges.isNotEmpty() }.distinctBy { it.id }
        } else {
            listOfNotNull(current.takeIf { !it.foreign && it.unsaved && it.exchanges.isNotEmpty() })
        }
        if (targets.isEmpty()) return
        failure = null
        enterSaving()
        try {
            try {
                workspace.flushEditor()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                failure = AssistantFailure(AssistantFailureKind.SAVE_FAILED, sanitizeDetail(error.message, null))
                return
            }
            val failures = ArrayList<Throwable>()
            val date = todayLocalDate()
            val model = activeConfig.model
            for (conversation in targets) {
                try {
                    val turns = conversation.history.map { it.copy() }
                    val page = workspace.perform { vault ->
                        vault.assistantSaveConversation(conversation.id, date, model, turns)
                    }
                    conversation.savedPageId = page
                    conversation.savedCount = conversation.exchanges.size
                    persistConversation(conversation)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    failures.add(error)
                }
            }
            if (failures.isNotEmpty()) {
                val details = failures.mapNotNull { sanitizeDetail(it.message, null) }.joinToString("\n")
                failure = AssistantFailure(
                    AssistantFailureKind.SAVE_FAILED,
                    details.ifBlank { null },
                )
            }
            try {
                workspace.refresh()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        } finally {
            leaveSaving()
        }
    }

    internal suspend fun saveAllForSwitch() {
        val activeConfig = provider ?: config?.takeIf { it.usable() } ?: return
        workspace.flushEditor()
        val targets = (earlier + current)
            .filter { !it.foreign && it.unsaved && it.exchanges.isNotEmpty() }
            .distinctBy { it.id }
        if (targets.isEmpty()) return
        val date = todayLocalDate()
        val model = activeConfig.model
        for (conversation in targets) {
            val turns = conversation.history.map { it.copy() }
            val page = workspace.perform { vault ->
                vault.assistantSaveConversation(conversation.id, date, model, turns)
            }
            conversation.savedPageId = page
            conversation.savedCount = conversation.exchanges.size
            persistConversation(conversation)
        }
    }

    private suspend fun persistConversation(conversation: AssistantConversation) {
        if (conversation.exchanges.isEmpty()) return
        try {
            val at = conversation.updatedAt.takeIf { it > 0L } ?: System.currentTimeMillis()
            conversation.updatedAt = at
            if (conversation.createdAt <= 0L) conversation.createdAt = at
            val text = encodeConversation(conversation, at)
            historyGate.withLock {
                withContext(Dispatchers.IO) { history.keepEncoded(conversation.id, text.toByteArray(Charsets.UTF_8)) }
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            historyFailure = AssistantFailure(
                AssistantFailureKind.HISTORY_FAILED,
                sanitizeDetail(error.message, null),
            )
            workspace.report(error)
        }
    }

    internal suspend fun forgetEdit(id: String) {
        if (current.forgetEdit(id) && current.exchanges.isNotEmpty()) {
            persistConversation(current)
        }
        for (conversation in earlier) {
            if (conversation.forgetEdit(id) && conversation.exchanges.isNotEmpty()) {
                persistConversation(conversation)
            }
        }
    }

    fun clearFailure() {
        failure = null
    }
}
