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
import uniffi.basa_ffi.FfiAssistantExchangeState
import uniffi.basa_ffi.FfiAssistantFiling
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

    val provisional: String get() = run.provisional
    val liveSteps get() = run.steps
    var submitted by mutableStateOf<Sent?>(null)
        private set
    internal var accountGeneration: ULong = 0uL
        private set

    private suspend fun writeDraft(chat: AssistantConversation) {
        historyGate.withLock {
            if (chat.who != identityWho || identityWho.isEmpty() || chat.deleted) return
            val previous = chat.lastDraft
            val input = chat.draftInput() ?: return
            val owner = config
            val generation = accountGeneration
            try {
                val saved = workspace.perform { it.assistantSaveDraft(input, owner, generation) }
                check(saved || input.text.isEmpty()) { "A newer draft exists. Reopen the conversation." }
                chat.updatedAt = System.currentTimeMillis()
            } catch (error: Throwable) {
                chat.lastDraft = previous
                throw error
            }
        }
    }

    internal suspend fun flushDraft(chat: AssistantConversation = current) {
        try {
            writeDraft(chat)
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (error: Throwable) {
            historyFailure = AssistantFailure(AssistantFailureKind.HISTORY_FAILED, sanitizeDetail(error.message, null))
            workspace.report(error)
        }
    }

    internal suspend fun leaveVault() {
        stopAndSettle()
        writeDraft(current)
    }

    internal fun queueFlush(chat: AssistantConversation = current) {
        workspace.scope.launch { flushDraft(chat) }
    }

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
        if (!conversation.worthKeeping && submitted?.conversationId != conversation.id) return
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
                val legacy = withContext(Dispatchers.IO) { history.load() }
                val problems = legacy.problems.toMutableList()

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

                accountGeneration = accountNumber(generation)
                val account = accountGeneration
                val old = legacy.conversations.associateBy { it.id }
                val restored = historyGate.withLock {
                    workspace.perform { vault ->
                        for (chat in legacy.conversations.asReversed()) {
                            try {
                                vault.assistantImportConversation(chat.importRecord())
                            } catch (cancel: CancellationException) {
                                throw cancel
                            } catch (error: Throwable) {
                                problems += "${chat.id}: ${sanitizeDetail(error.message, null).orEmpty()}"
                            }
                        }
                        val history = vault.assistantHistory(valid, account)
                        problems += history.problems
                        val drafts = history.drafts.associateBy { it.conversationId }
                        val summaries = history.conversations.associateBy { it.id }
                        (summaries.keys + drafts.keys).mapNotNull { id ->
                            try {
                                val record = if (id in summaries) vault.assistantConversation(id, valid, account) else null
                                if (record == null && id !in drafts) null
                                else restoreConversation(record, drafts[id], nextWho, old[id])
                            } catch (cancel: CancellationException) {
                                throw cancel
                            } catch (error: Throwable) {
                                problems += "$id: ${sanitizeDetail(error.message, null).orEmpty()}"
                                null
                            }
                        }
                    }
                }
                if (identityWho != nextWho) return
                val merged = (restored + earlier).distinctBy { it.id }.sortedByDescending { it.timestamp }
                if (!loadedOnce && !current.worthKeeping && current.selection == null && !run.busy) {
                    val draft = merged.firstOrNull { it.draft.isNotEmpty() && !it.foreign }
                    if (draft != null) {
                        draft.pageId = current.pageId
                        current = draft
                    }
                }
                earlier = merged.filterNot { it.id == current.id || it.deleted }
                for (conversation in earlier + current) {
                    conversation.refreshForeign(identityWho)
                    conversation.readOnly = { workspace.readOnly }
                }
                if (problem != null) {
                    blockSends(problem, problemDetail)
                } else if (settingsProblem != AssistantSettingsProblem.KEY_RESTORE_FAILED) {
                    clearSettingsProblem()
                }
                historyFailure = if (problems.isEmpty()) {
                    null
                } else {
                    AssistantFailure(AssistantFailureKind.HISTORY_FAILED, problems.joinToString("\n").take(1200))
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
        flushDraft(previous)
        accountGeneration = accountNumber(keyGeneration)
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
        val keyGeneration = when (val state = keys.inspect(approved.baseUrl)) {
            is AssistantKeyState.Present -> state.generation
            AssistantKeyState.Absent -> "none"
            is AssistantKeyState.Mismatch -> throw AssistantInputException(AssistantFailure(AssistantFailureKind.KEY_MISMATCH))
            is AssistantKeyState.Unreadable -> throw AssistantInputException(AssistantFailure(AssistantFailureKind.KEY_UNAVAILABLE))
        }
        if (assistantIdentityWho(approved, keyGeneration) != expectedWho) {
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
        if (current.pageId != pageId || prompt != null || selection != null) {
            if (busy) stop()
            queueFlush()
            current.searchWorkspace = false
            current.pendingPages = (current.pendingPages + current.connections).distinct()
            current.pendingOpenPage = current.pageId?.takeIf { current.includePage && current.draft.isNotEmpty() }
            current.connections = emptyList()
            if (current.draft.isNotEmpty()) current.includePage = false
        }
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
        queueFlush(old)
        if (old.worthKeeping) archiveConversation(old)
        val pageId = old.pageId
        current = freshConversation(pageId = pageId)
        returnTo = null
        failure = null
    }

    fun resume(id: String) {
        if (run.busy || saving) return
        if (current.id == id) return
        val target = earlier.firstOrNull { it.id == id } ?: return
        queueFlush()
        if (current.worthKeeping) archiveConversation(current)
        earlier = earlier.filterNot { it.id == id }
        target.mode = AssistantEditMode.ANSWERS
        target.nextMode = null
        target.searchWorkspace = false
        target.includeCalendar = false
        target.pendingPages = (target.pendingPages + target.connections).distinct()
        if (target.draft.isNotEmpty() && target.includePage) target.pendingOpenPage = target.pageId
        target.connections = emptyList()
        target.filing = false
        target.useEarlier = false
        target.includePage = false
        target.pageId = current.pageId
        target.selection = null
        target.includeSelection = false
        target.refreshForeign(identityWho)
        target.readOnly = { workspace.readOnly }
        current = target
        returnTo = null
        failure = null
    }

    fun forget(id: String) {
        if (run.busy || saving) return
        val chat = (earlier + current).firstOrNull { it.id == id } ?: return
        enterSaving()
        workspace.scope.launch {
            try {
                historyGate.withLock {
                    workspace.perform { it.assistantDeleteConversation(id) }
                    chat.deleted = true
                    if (current.id == id) current = freshConversation(pageId = current.pageId)
                    if (returnTo?.id == id) returnTo = null
                    earlier = earlier.filterNot { it.id == id }
                    withContext(Dispatchers.IO) { history.forget(id) }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                historyFailure = AssistantFailure(
                    AssistantFailureKind.HISTORY_FAILED,
                    sanitizeDetail(error.message, null),
                )
                workspace.report(error)
            } finally {
                leaveSaving()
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
        if (busy) stop()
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
        if (run.busy || saving || loading) return AssistantFailure(AssistantFailureKind.BUSY)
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
        if (last.filing || last.shownOnly || (last.uncertain && last.editIds.isNotEmpty())) return false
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
        val mode = if (askAgain) AssistantEditMode.ANSWERS else current.editMode
        val allowEdits = mode != AssistantEditMode.ANSWERS
        val proposeOnly = mode != AssistantEditMode.SAVE_TEXT || current.pageOrigin || workspace.readOnly
        val quoteFingerprint = selectionFingerprint(selection)
        val reference = if (replaceLast) last?.id else current.replyTo
        return Sent(
            prompt = prompt,
            scope = scope,
            events = eventsSnapshot,
            localDate = todayLocalDate(),
            pageId = pageId,
            addedPageIds = connections.toList(),
            selection = selection,
            accountGeneration = accountGeneration,
            replyTo = reference,
            replyPrompt = current.exchanges.firstOrNull { it.id == reference }?.prompt,
            allowEdits = allowEdits,
            proposeOnly = proposeOnly,
            conversationId = current.id,
            replaceLast = replaceLast,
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
        if (sent.prompt.isBlank() || current.field.composition != null) {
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

        val target = current
        val requestId = UUID.randomUUID().toString()
        submitted = sent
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
                writeDraft(target)
                if (run.stopping || target !== current || target.draft != sent.controls.draft ||
                    target.field.composition != null || workspace.generation != sent.generation ||
                    (sent.calendarGeneration != null && sent.calendarGeneration != workspace.calendar.generation)
                ) throw AssistantInputException(AssistantFailure(AssistantFailureKind.STALE_CONFIG))
                val ffiRequest = request(id, sent, target.lastDraft?.generation?.takeIf { target.draft.isNotEmpty() })
                target.submitted()
                val reply = workspace.perform { it.assistantAsk(sent.config, ffiRequest, secretHolder[0]) }
                submitted = null
                for (edit in reply.edits.reversed()) review.update(edit)
                target.answered(exchangeFromReply(id, sent.prompt, reply, sent.context(), System.currentTimeMillis(), filing = sent.filing))
                committed = true
            },
            onFailure = { failureValue ->
                if (current === target) this.failure = failureValue
            },
            onFinally = {
                secretHolder[0] = null
                submitted = null
                if (!committed) {
                    try {
                        val record = workspace.perform { it.assistantConversation(target.id, sent.config, sent.accountGeneration) }
                        val turn = record?.exchanges?.firstOrNull { it.requestId == requestId }
                        if (turn != null) {
                            target.answered(exchangeFromReply(requestId, sent.prompt, turn.reply, sent.context(), turn.askedMs.toLong()))
                            if (turn.state == FfiAssistantExchangeState.ANSWERED && current === target) failure = null
                        } else if (target.draft.isEmpty() && sent.controls.draft.isNotEmpty()) {
                            target.draft = sent.prompt
                            target.replyTo = sent.replyTo
                            flushDraft(target)
                        }
                    } catch (cancel: CancellationException) {
                        throw cancel
                    } catch (error: Throwable) {
                        historyFailure = error.toAssistantFailure()
                        workspace.report(error)
                    }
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
            submitted = null
            failure = AssistantFailure(AssistantFailureKind.BUSY)
        }
    }

    fun stop() {
        run.stop()
        upkeep.stop()
    }

    internal suspend fun filingPreview(all: Boolean): List<FfiAssistantFiling> {
        val chats = if (all) earlier + current else listOf(current)
        val ids = chats.filter { !it.foreign && it.unsaved }.map { it.id }.distinct()
        return workspace.perform { vault -> ids.map { vault.assistantFilingPreview(it) } }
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
            for (conversation in targets) {
                try {
                    val page = workspace.perform { vault ->
                        vault.assistantSaveConversation(conversation.id, date)
                    }
                    conversation.savedPageId = page
                    conversation.savedCount = conversation.exchanges.size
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
        if (provider == null && config?.usable() != true) return
        workspace.flushEditor()
        val targets = (earlier + current)
            .filter { !it.foreign && it.unsaved && it.exchanges.isNotEmpty() }
            .distinctBy { it.id }
        if (targets.isEmpty()) return
        val date = todayLocalDate()
        for (conversation in targets) {
            val page = workspace.perform { vault ->
                vault.assistantSaveConversation(conversation.id, date)
            }
            conversation.savedPageId = page
            conversation.savedCount = conversation.exchanges.size
        }
    }

    internal fun forgetEdit(id: String) {
        current.forgetEdit(id)
        for (chat in earlier) chat.forgetEdit(id)
    }

    fun clearFailure() {
        failure = null
    }
}

internal fun accountNumber(generation: String): ULong = if (generation == "none") 0uL else
    requireNotNull(selectionFingerprint(generation)).take(16).toULong(16)
