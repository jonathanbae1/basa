package dev.basa.android.assistant

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.app.Workspace
import kotlinx.coroutines.CancellationException
import uniffi.basa_ffi.FfiUpkeepReport
import uniffi.basa_ffi.FfiUpkeepRule
import uniffi.basa_ffi.FfiUpkeepScope

class AssistantRules internal constructor(
    private val workspace: Workspace,
    private val session: AssistantSession,
) {
    private val run = AssistantRun(workspace)
    private val gate = Any()
    private var loads = 0
    private var lastPageId: String? = null

    var rules: List<FfiUpkeepRule> by mutableStateOf(emptyList())
        private set
    var pageEnabled: Boolean by mutableStateOf(false)
        private set
    var loading: Boolean by mutableStateOf(false)
        private set
    var ready: Boolean by mutableStateOf(false)
        private set
    var failure: AssistantFailure? by mutableStateOf(null)
        private set
    var runFailure: AssistantFailure? by mutableStateOf(null)
        private set
    var report: FfiUpkeepReport? by mutableStateOf(null)
        private set

    val busy: Boolean get() = run.busy
    val stopping: Boolean get() = run.stopping
    val progress: String? get() = run.progress

    internal fun clearReport() {
        report = null
    }

    suspend fun load(pageId: String? = null) {
        val generation = synchronized(gate) {
            loads += 1
            loads
        }
        lastPageId = pageId
        loading = true
        try {
            val (loadedRules, enabled) = workspace.perform { vault ->
                val found = vault.assistantUpkeepRules()
                val on = if (pageId != null) vault.assistantUpkeepOn(pageId) else false
                found to on
            }
            if (generation != synchronized(gate) { loads }) return
            rules = loadedRules
            pageEnabled = enabled
            ready = true
            failure = null
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            if (generation == synchronized(gate) { loads }) {
                ready = false
                failure = error.toAssistantFailure()
            }
        } finally {
            if (generation == synchronized(gate) { loads }) loading = false
        }
    }

    suspend fun set(scope: FfiUpkeepScope, on: Boolean?) {
        loading = true
        failure = null
        try {
            workspace.perform { vault -> vault.assistantSetUpkeep(scope, on) }
            load(lastPageId)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            ready = false
            loading = false
            failure = error.toAssistantFailure()
        }
    }

    fun run() {
        if (run.busy) return
        val config = session.provider ?: run {
            runFailure = AssistantFailure(AssistantFailureKind.NO_MODEL)
            return
        }
        if (rules.none { it.on }) return
        val snapshot = config.copy()
        val expectedWho = session.identityWho
        val secretHolder = arrayOfNulls<String>(1)
        var result: FfiUpkeepReport? = null
        runFailure = null
        report = null
        val started = run.start(
            prepare = { id ->
                val secret = session.prepareApprovedRun(snapshot, expectedWho)
                secretHolder[0] = secret
                AssistantRun.PreparedKey(secret)
            },
            work = { id ->
                val secret = secretHolder[0]
                result = workspace.perform { vault -> vault.assistantUpkeepRun(snapshot, id, secret) }
            },
            onFailure = { failure ->
                runFailure = failure
                secretHolder[0] = null
            },
            onFinally = {
                secretHolder[0] = null
                result?.let { reportValue ->
                    for (proposal in reportValue.proposed.reversed()) session.review.update(proposal)
                    report = reportValue
                }
                try {
                    workspace.refresh()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
                try {
                    session.review.load(null)
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                    // AssistantReview surfaces its own failure.
                }
            },
        )
        if (!started) {
            runFailure = AssistantFailure(AssistantFailureKind.BUSY)
        }
    }

    fun stop() {
        run.stop()
    }

    internal suspend fun awaitIdle() {
        run.awaitIdle()
    }
}
