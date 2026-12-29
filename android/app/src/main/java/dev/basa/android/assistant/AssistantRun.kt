package dev.basa.android.assistant

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.app.Workspace
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantException
import uniffi.basa_ffi.AssistantTurnEvent
import uniffi.basa_ffi.AssistantTurnEventKind

internal fun Throwable.toAssistantFailure(secret: String? = null): AssistantFailure = when (this) {
    is AssistantInputException -> failure
    is FfiAssistantException.Cancelled -> AssistantFailure(AssistantFailureKind.CANCELLED)
    is FfiAssistantException.EditNotFound -> AssistantFailure(AssistantFailureKind.EDIT_NOT_FOUND)
    is FfiAssistantException.NotSetUp -> AssistantFailure(AssistantFailureKind.NOT_SET_UP, sanitizeDetail(detail, secret))
    is FfiAssistantException.Provider -> AssistantFailure(AssistantFailureKind.PROVIDER, sanitizeDetail(detail, secret))
    is FfiAssistantException.Stale -> AssistantFailure(AssistantFailureKind.STALE, sanitizeDetail(detail, secret))
    is FfiAssistantException.Vault -> AssistantFailure(AssistantFailureKind.VAULT, sanitizeDetail(detail, secret))
    else -> AssistantFailure(AssistantFailureKind.GENERIC, sanitizeDetail(message, secret))
}

/**
 * One blocking provider request at a time. The provider call runs off the main thread; progress
 * is read from the core by request id and cancellation is sent on an independent lane so it
 * never queues behind the inference it stops.
 */
internal class AssistantRun(private val workspace: Workspace) {
    private var requestIdState by mutableStateOf<String?>(null)
    private var stoppingState by mutableStateOf(false)
    private var progressState by mutableStateOf<String?>(null)

    val requestId: String? get() = requestIdState
    val busy: Boolean get() = requestIdState != null
    val stopping: Boolean get() = stoppingState
    val progress: String? get() = progressState

    var provisional by mutableStateOf("")
        private set
    var steps by mutableStateOf<List<AssistantTurnEvent>>(emptyList())
        private set

    private var job: Job? = null
    private var pollJob: Job? = null
    private var stopJob: Job? = null

    fun start(
        requestId: String = UUID.randomUUID().toString(),
        prepare: suspend (String) -> PreparedKey?,
        work: suspend (String) -> Unit,
        onFailure: (AssistantFailure) -> Unit,
        onFinally: suspend () -> Unit,
    ): Boolean {
        if (busy) return false
        requestIdState = requestId
        stoppingState = false
        progressState = null
        val id = requestId
        provisional = ""
        steps = emptyList()
        pollJob = workspace.scope.launch {
            var reported = false
            var after = 0uL
            val buffer = StringBuilder()
            while (isActive && requestIdState == id) {
                delay(100L)
                if (requestIdState != id) break
                val events = try {
                    workspace.perform { vault -> vault.assistantEvents(id, after) }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    if (!reported) {
                        reported = true
                        workspace.report(error)
                    }
                    continue
                }
                if (requestIdState != id || stoppingState) break
                var changed = false
                for (event in events) {
                    if (event.seq <= after) continue
                    after = event.seq
                    when (event.kind) {
                        AssistantTurnEventKind.DELTA -> { buffer.append(event.text); changed = true }
                        AssistantTurnEventKind.RESET -> { buffer.clear().append(event.text); changed = true }
                        AssistantTurnEventKind.PHASE -> progressState = event.text
                        AssistantTurnEventKind.TOOL_STARTED -> { progressState = event.text; steps = steps + event }
                        AssistantTurnEventKind.TOOL_FINISHED, AssistantTurnEventKind.TOOL_ERROR -> steps = steps + event
                        AssistantTurnEventKind.USAGE -> Unit
                        AssistantTurnEventKind.FINISHED -> break
                    }
                }
                if (changed) provisional = buffer.toString()
            }
        }
        job = workspace.scope.launch {
            var secret: String? = null
            var failure: AssistantFailure? = null
            try {
                val prepared = try {
                    prepare(id)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    failure = error.toAssistantFailure()
                    null
                }
                if (failure == null && prepared != null && requestIdState == id && !stoppingState) {
                    secret = prepared.secret
                    try {
                        work(id)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        failure = error.toAssistantFailure(secret)
                    }
                }
                if (failure != null && requestIdState == id) {
                    onFailure(failure)
                }
            } finally {
                pollJob?.cancel()
                secret = null
                stopJob?.cancel()
                try {
                    onFinally()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                } finally {
                    if (requestIdState == id) {
                        requestIdState = null
                        stoppingState = false
                        progressState = null
                        provisional = ""
                        steps = emptyList()
                    }
                }
            }
        }
        return true
    }

    fun stop() {
        if (!busy || stoppingState) return
        val id = requestIdState ?: return
        stoppingState = true
        stopJob = workspace.scope.launch {
            while (isActive && requestIdState == id) {
                val cancelled = try {
                    workspace.perform { vault -> vault.assistantCancel(id) }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                    break
                }
                if (cancelled) break
                delay(100L)
            }
        }
    }

    suspend fun awaitIdle() {
        job?.join()
        stopJob?.join()
    }

    internal class PreparedKey(val secret: String?)
}

internal data class AssistantActivity(val searches: Int, val reads: Int, val other: Int, val errors: Int)

internal fun activityCounts(events: List<AssistantTurnEvent>): AssistantActivity {
    var searches = 0
    var reads = 0
    var other = 0
    var errors = 0
    for (event in events) {
        when (event.kind) {
            AssistantTurnEventKind.TOOL_FINISHED -> when {
                event.text.startsWith("Searching for ") -> searches++
                event.text.startsWith("Reading ") -> reads++
                else -> other++
            }
            AssistantTurnEventKind.TOOL_ERROR -> errors++
            else -> Unit
        }
    }
    return AssistantActivity(searches, reads, other, errors)
}
