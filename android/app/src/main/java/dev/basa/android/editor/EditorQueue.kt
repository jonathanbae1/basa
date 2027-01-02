package dev.basa.android.editor

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import org.json.JSONObject

/**
 * Snapshot of one page session's write state. Kept free of Android and native types so the leave,
 * conflict and rejected-draft rules can be exercised as plain JSON messages.
 */
internal data class EditConflict(val file: String, val request: String, val saved: Boolean)

/** The new copy named by a refused "Use mine" (`conflict: <file>`), if that is what `detail` says. */
internal fun replacedConflictCopy(detail: String): String? =
    detail.removePrefix("conflict: ").takeIf { it != detail && it.endsWith(".md") }

/** The conflict copies a `loadPage` message lists. */
internal fun conflictCopiesOf(load: JSONObject): Set<String> {
    val copies = load.optJSONArray("conflictCopies") ?: return emptySet()
    return (0 until copies.length()).mapNotNull { copies.opt(it) as? String }.toSet()
}

internal data class DraftIdentity(val savedAt: Long, val digest: String)

internal sealed interface FlushVerdict {
    data object Clean : FlushVerdict
    data object LeaveWithDraft : FlushVerdict
    data class Retry(val checkedKeptDraft: Boolean) : FlushVerdict
    data class Refuse(val message: String) : FlushVerdict
}

internal sealed interface FlushStep {
    data object Saved : FlushStep
    data object LeaveWithLocalDraft : FlushStep
    data class Retry(val checkedKeptDraft: Boolean) : FlushStep
    data class Refuse(val message: String) : FlushStep
}

/**
 * Leaving with a verified local draft is a choice the person makes with the explicit action; every
 * ordinary flush (navigation, backgrounding, retry) refuses while the newest text lives only there.
 */
internal fun flushStep(
    verdict: FlushVerdict,
    explicitLeave: Boolean,
    failure: String?,
    fallback: String,
): FlushStep = when (verdict) {
    FlushVerdict.Clean -> FlushStep.Saved
    FlushVerdict.LeaveWithDraft ->
        if (explicitLeave) FlushStep.LeaveWithLocalDraft else FlushStep.Refuse(failure ?: fallback)
    is FlushVerdict.Retry -> FlushStep.Retry(verdict.checkedKeptDraft)
    is FlushVerdict.Refuse -> FlushStep.Refuse(verdict.message)
}

internal data class PatchDecision(val applied: Boolean, val reloadOwed: Boolean)

/**
 * Holds a page session and the workspace open while a native mutation the editor accepted may still
 * be running. Releasing it stops new mutations and closes the session only after every accepted
 * mutation has settled.
 */
internal class EditorLifetime(
    private val enterWorkspace: () -> Boolean,
    private val leaveWorkspace: () -> Unit,
    private val closeSession: () -> Unit,
) {
    private var accepting = true
    private var pending = 0
    private var closed = false

    fun accept(): Boolean {
        if (!accepting || closed) return false
        if (!enterWorkspace()) return false
        pending += 1
        return true
    }

    fun settled() {
        if (pending <= 0) return
        pending -= 1
        closeWhenDrained()
        leaveWorkspace()
    }

    fun release() {
        accepting = false
        closeWhenDrained()
    }

    private fun closeWhenDrained() {
        if (!accepting && pending == 0 && !closed) {
            closed = true
            closeSession()
        }
    }
}

/** Tracks import starts and completions so a flush probe can tell whether the editor changed since asking. */
internal class ImportActivity {
    private val revision = java.util.concurrent.atomic.AtomicLong(0)

    val current: Long get() = revision.get()

    fun started() {
        revision.incrementAndGet()
    }

    fun finished() {
        revision.incrementAndGet()
    }

    fun cleared() {
        revision.incrementAndGet()
    }
}

internal data class AckScope(val generation: Int, val page: String, val requestId: String)

internal fun ackScopeMatches(
    expected: AckScope,
    expectedSession: Any?,
    currentSession: Any?,
    generation: Int,
    page: String?,
    requestId: String?,
): Boolean = expectedSession === currentSession && expected.generation == generation &&
    expected.page == page && expected.requestId == requestId

/** Delays a screen or view teardown until every hold on it has been released. */
internal class ReleaseGate {
    private val lock = Any()
    private var holds = 0
    private var released = false
    private var closed = false

    val isClosed: Boolean get() = synchronized(lock) { closed }
    val isReleaseRequested: Boolean get() = synchronized(lock) { released }

    fun hold(): Boolean = synchronized(lock) {
        if (closed || released) return@synchronized false
        holds += 1
        true
    }

    /** Returns true when this was the last hold after release was requested. */
    fun releaseHold(): Boolean = synchronized(lock) {
        if (holds > 0) holds -= 1
        finish()
    }

    /** Returns true when nothing holds the resource and the close can run now. */
    fun release(): Boolean = synchronized(lock) {
        released = true
        finish()
    }

    private fun finish(): Boolean {
        if (closed || !released || holds > 0) return false
        closed = true
        return true
    }
}

internal fun patchDecision(reply: JSONObject?): PatchDecision {
    if (reply?.opt("applied") == true) return PatchDecision(true, false)
    val reason = reply?.opt("reason") as? String ?: return PatchDecision(false, true)
    return when (reason) {
        "inflight", "dirty_target", "composing" -> PatchDecision(false, false)
        "stale" -> PatchDecision(false, true)
        else -> PatchDecision(false, true)
    }
}

internal class EditState {
    var serial: Long = 0L
        private set
    var pending: Int = 0
        private set
    var needsReload: Boolean = false
    var keptDraft: Boolean = false
    var draftId: DraftIdentity? = null
    var verifiedDraft: String? = null
    var verifiedDraftId: DraftIdentity? = null
    var verifiedSerial: Long = 0L
        private set
    var saveFailure: String? = null
    var conflict: EditConflict? = null
    var commandFailure: String? = null

    fun enqueued(): Long {
        serial += 1
        pending += 1
        return serial
    }

    fun settled() {
        if (pending > 0) pending -= 1
    }

    fun snapshot(): Long = serial

    fun isIdle(): Boolean = pending == 0

    /** Applies an ack. Returns false when the reply is not an ack for this write. */
    fun applyAck(ack: JSONObject, expectedRequest: String, defaultError: String): Boolean {
        if (ack.optString("type") != "ack") return false
        val request = ack.opt("requestId") as? String ?: return false
        if (request.isEmpty()) return false
        if (expectedRequest.isNotEmpty() && request != expectedRequest) return false
        val outcome = ack.opt("outcome") as? String ?: return false
        if (outcome !in KNOWN_OUTCOMES) return false
        val kept = ack.opt("keptAside") as? Boolean == true
        val updated = ack.opt("keptAsideUpdated") as? Boolean == false
        val keptAt = if (kept) ack.optLong("keptAsideAt", 0L).takeIf { it > 0L } else null
        val digest = if (kept) (ack.opt("keptAsideDigest") as? String)?.takeIf { it.isNotEmpty() } else null
        val identity = if (kept && keptAt != null && digest != null) DraftIdentity(keptAt, digest) else null
        keptDraft = kept
        draftId = if (kept) identity else null
        verifiedDraft = if (kept && updated && identity != null) request else null
        verifiedDraftId = if (kept && updated) identity else null
        verifiedSerial = if (kept && updated) serial else 0L
        when (outcome) {
            "applied", "merged" -> {
                saveFailure = null
                keptDraft = false
                draftId = null
                verifiedDraft = null
                verifiedDraftId = null
                verifiedSerial = 0L
            }
            "conflict" -> {
                val file = (ack.optJSONObject("conflict")?.opt("file") as? String).orEmpty()
                conflict = EditConflict(file, request, false)
                saveFailure = null
                keptDraft = false
                draftId = null
                verifiedDraft = null
                verifiedDraftId = null
                verifiedSerial = 0L
            }
            "rejected" -> saveFailure = ack.optString("error").ifEmpty { defaultError }
        }
        return true
    }

    fun conflictCopyMatches(requestId: String, file: String? = null): Boolean {
        val live = conflict ?: return false
        if (live.file.isEmpty() || live.request.isEmpty() || live.request != requestId) return false
        return file == null || live.file == file
    }

    /** The vault replaced the conflict copy of `requestId` with `file`; resolution now works on that one. */
    fun replaceConflictCopy(requestId: String, file: String) {
        val live = conflict ?: return
        if (live.request == requestId) conflict = live.copy(file = file)
    }

    fun markConflictSaved(requestId: String): Boolean {
        val live = conflict ?: return false
        if (live.file.isEmpty() || live.request != requestId) return false
        conflict = live.copy(saved = true)
        return true
    }

    fun resolveAllowed(requestId: String): Boolean {
        val live = conflict ?: return false
        return live.saved && live.file.isNotEmpty() && live.request.isNotEmpty() && live.request == requestId
    }

    fun flushVerdict(
        reply: JSONObject,
        beforeSerial: Long,
        checkedKeptDraft: Boolean,
        malformed: String,
        conflictSaved: String,
        conflictPending: String,
    ): FlushVerdict {
        val dirty = reply.opt("dirty") as? Boolean ?: return FlushVerdict.Refuse(malformed)
        val requestId = if (!reply.has("requestId") || reply.isNull("requestId")) {
            null
        } else {
            reply.opt("requestId") as? String ?: return FlushVerdict.Refuse(malformed)
        }
        commandFailure?.let { message ->
            return FlushVerdict.Refuse(message)
        }
        saveFailure?.let { failure ->
            if (keptDraft && requestId != null) {
                if (verifiedDraft == requestId && pending == 0 && serial == verifiedSerial) {
                    return FlushVerdict.LeaveWithDraft
                }
                if (checkedKeptDraft) return FlushVerdict.Refuse(failure)
                return FlushVerdict.Retry(true)
            }
            return FlushVerdict.Refuse(failure)
        }
        conflict?.let { live ->
            return FlushVerdict.Refuse(if (live.saved) conflictSaved else conflictPending)
        }
        if (!dirty && requestId == null && serial == beforeSerial && pending == 0) return FlushVerdict.Clean
        return FlushVerdict.Retry(checkedKeptDraft)
    }

    private companion object {
        val KNOWN_OUTCOMES = setOf("applied", "merged", "conflict", "rejected")
    }
}

/** Main-thread FIFO: sequence and pending count are assigned before any suspension. */
internal class EditorQueue(
    private val scope: CoroutineScope,
    private val state: EditState,
    private val describe: (Throwable) -> String = { it.message.orEmpty() },
    private val onFailure: (error: Throwable, lostChange: Boolean) -> Unit,
) {
    private var tail: CompletableDeferred<Unit>? = null

    fun snapshot(): Long = state.snapshot()

    val pending: Int get() = state.pending

    /** Queues upkeep, such as a patch or a reload: its failure loses nothing the user typed. */
    fun enqueue(work: suspend () -> Unit) = add(false, work)

    /** Queues a task that carries the user's change: its failure leaves the page with a save that did not happen. */
    fun enqueueChange(work: suspend () -> Unit) = add(true, work)

    private fun add(change: Boolean, work: suspend () -> Unit) {
        state.enqueued()
        val previous = tail
        val done = CompletableDeferred<Unit>()
        tail = done
        scope.launch {
            previous?.await()
            try {
                work()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (change) state.saveFailure = describe(error)
                onFailure(error, change)
            } finally {
                state.settled()
                if (tail === done) tail = null
                done.complete(Unit)
            }
        }
    }

    suspend fun <T> submit(work: suspend () -> T): T {
        state.enqueued()
        val previous = tail
        val done = CompletableDeferred<Unit>()
        val result = CompletableDeferred<T>()
        tail = done
        scope.launch {
            previous?.await()
            try {
                result.complete(work())
            } catch (error: CancellationException) {
                result.completeExceptionally(error)
                throw error
            } catch (error: Throwable) {
                result.completeExceptionally(error)
            } finally {
                state.settled()
                if (tail === done) tail = null
                done.complete(Unit)
            }
        }
        return result.await()
    }

    suspend fun awaitIdle() {
        while (true) {
            val current = tail ?: return
            current.await()
            if (tail == null) return
        }
    }
}
