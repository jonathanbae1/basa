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
        pollJob = workspace.scope.launch {
            var reported = false
            while (isActive && requestIdState == id) {
                delay(500L)
                if (requestIdState != id) break
                val line = try {
                    workspace.perform { vault -> vault.assistantProgress(id) }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    if (!reported) {
                        reported = true
                        workspace.report(error)
                    }
                    null
                }
                if (requestIdState == id && line != null) progressState = line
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
                if (requestIdState == id) {
                    requestIdState = null
                    stoppingState = false
                    progressState = null
                }
                secret = null
                try {
                    onFinally()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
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
