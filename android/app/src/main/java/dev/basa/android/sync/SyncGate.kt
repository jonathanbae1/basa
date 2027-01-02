package dev.basa.android.sync

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

class SyncGate {
    private val mutex = Mutex()

    suspend fun <T> exclusive(block: suspend () -> T): T = mutex.withLock { block() }
}

/** Keeps sync quiet while some work runs, and lifts that however the work ends, failure included. */
internal class SyncPause {
    @Volatile
    var active = false
        private set

    suspend fun <T> during(block: suspend () -> T): T {
        active = true
        try {
            return block()
        } finally {
            active = false
        }
    }
}

internal class SyncQueue(
    private val gate: SyncGate,
    private val scope: CoroutineScope,
    private val debounceMs: Long,
    private val onError: (Throwable) -> Unit,
    private val run: suspend (trigger: Trigger, allowMetered: Boolean, generation: Long) -> SyncResult,
) {
    private val lock = Any()
    private var editGeneration = 0L
    private var invalidatedGeneration = -1L
    private var epoch = 0L
    private var current: Cycle? = null
    private var trailing: Cycle? = null
    private var debounceJob: Job? = null
    private var debounceToken = 0L
    private var foreground = false
    private var closed = false

    private class Cycle(var trigger: Trigger, var allowMetered: Boolean) {
        var startGeneration: Long = -1L
        var started: Boolean = false
        var epoch: Long = 0L
        val result = CompletableDeferred<SyncResult>()
    }

    private fun newCycle(trigger: Trigger, allowMetered: Boolean): Cycle =
        Cycle(trigger, allowMetered).also { it.epoch = epoch }

    fun open() {
        synchronized(lock) {
            closed = false
            invalidatedGeneration = editGeneration
        }
    }

    fun setForeground(active: Boolean) {
        synchronized(lock) {
            if (foreground == active) return
            foreground = active
            if (!active) cancelDebounceLocked()
        }
    }

    fun edited() {
        synchronized(lock) {
            if (closed) return
            editGeneration++
            if (foreground) scheduleDebounceLocked()
        }
    }

    fun cancelDebounce() {
        synchronized(lock) { cancelDebounceLocked() }
    }

    fun invalidate() {
        val waiter = synchronized(lock) {
            epoch++
            invalidatedGeneration = editGeneration
            cancelDebounceLocked()
            val pending = trailing
            trailing = null
            pending?.result
        }
        waiter?.complete(SyncResult.LOCAL)
    }

    fun close() {
        val waiter = synchronized(lock) {
            closed = true
            cancelDebounceLocked()
            val pending = trailing
            trailing = null
            pending?.result
        }
        waiter?.complete(SyncResult.LOCAL)
    }

    suspend fun request(trigger: Trigger, allowMetered: Boolean): SyncResult {
        var allowPending = trigger == Trigger.MANUAL && allowMetered
        val requestEpoch = synchronized(lock) { epoch }
        var retries = 0
        while (true) {
            var cycle: Cycle
            var startInline = false
            var waitThenRetry = false
            synchronized(lock) {
                if (closed || requestEpoch != epoch) return SyncResult.LOCAL
                val active = current
                if (active != null && active.epoch != epoch) {
                    cycle = active
                    waitThenRetry = true
                } else if (active != null) {
                    val dirty = cycleIsDirtyLocked(active)
                    // Consent to use mobile data goes with a cycle that has not started yet; one already running
                    // without it cannot take it, so the request gets a cycle of its own.
                    val lacksConsent = allowPending && !active.allowMetered
                    if (lacksConsent && !active.started) {
                        active.trigger = Trigger.MANUAL
                        active.allowMetered = true
                    }
                    if (dirty || (lacksConsent && active.started) || trailing != null) {
                        val t = if (trailing != null) trailing!! else newCycle(trigger, allowPending).also { trailing = it }
                        if (trigger == Trigger.MANUAL) t.trigger = Trigger.MANUAL
                        if (allowPending) t.allowMetered = true
                        cycle = t
                    } else {
                        cycle = active
                    }
                } else {
                    val existing = trailing
                    if (existing != null) {
                        if (trigger == Trigger.MANUAL) existing.trigger = Trigger.MANUAL
                        if (allowPending) existing.allowMetered = true
                        if (debounceJob == null) {
                            trailing = null
                            current = existing
                            startInline = true
                        }
                        cycle = existing
                    } else {
                        if (trigger != Trigger.EDIT) cancelDebounceLocked()
                        val created = newCycle(trigger, allowPending)
                        current = created
                        startInline = true
                        cycle = created
                    }
                }
            }
            val outcome: SyncResult = try {
                if (startInline) execute(cycle)
                cycle.result.await()
            } catch (error: CancellationException) {
                currentCoroutineContext().ensureActive()
                retries++
                if (retries > 3) throw error
                continue
            }
            if (waitThenRetry) continue
            if (!startInline && synchronized(lock) { closed || requestEpoch != epoch }) return SyncResult.LOCAL
            val captured = synchronized(lock) { cycle.startGeneration }
            val dirtyAfter = synchronized(lock) {
                captured >= 0 && editGeneration > maxOf(captured, invalidatedGeneration)
            }
            if (dirtyAfter && (trigger == Trigger.WORKER || trigger == Trigger.MANUAL)) {
                // The exchange this consent covered has started; newer edits follow normal network policy.
                allowPending = false
                continue
            }
            return outcome
        }
    }

    private fun scheduleDebounceLocked() {
        debounceJob?.cancel()
        val token = ++debounceToken
        debounceJob = scope.launch {
            delay(debounceMs)
            fireDebounce(token)
        }
    }

    private fun cancelDebounceLocked() {
        debounceJob?.cancel()
        debounceJob = null
        debounceToken++
    }

    private fun fireDebounce(token: Long) {
        var start: Cycle? = null
        synchronized(lock) {
            if (closed || token != debounceToken) return
            debounceJob = null
            if (current != null) {
                if (trailing == null) trailing = newCycle(Trigger.EDIT, false)
            } else {
                val pending = trailing
                if (pending != null) {
                    trailing = null
                    current = pending
                    start = pending
                } else {
                    val created = newCycle(Trigger.EDIT, false)
                    current = created
                    start = created
                }
            }
        }
        start?.let { launchCycle(it) }
    }

    private fun launchCycle(cycle: Cycle) {
        scope.launch {
            try {
                execute(cycle)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                onError(error)
            }
        }
    }

    private suspend fun execute(cycle: Cycle) {
        val result: SyncResult
        try {
            result = gate.exclusive {
                val captured = synchronized(lock) {
                    if (closed || cycle.epoch != epoch) {
                        cycle.startGeneration = editGeneration
                        cycle.started = true
                        null
                    } else {
                        cycle.startGeneration = editGeneration
                        cycle.started = true
                        editGeneration
                    }
                }
                if (captured == null) {
                    SyncResult.LOCAL
                } else {
                    run(cycle.trigger, synchronized(lock) { cycle.allowMetered }, captured)
                }
            }
        } catch (error: CancellationException) {
            abandon(cycle, error)
            throw error
        } catch (error: Throwable) {
            abandon(cycle, error)
            throw error
        }
        val next = synchronized(lock) { finishLocked(cycle) }
        cycle.result.complete(result)
        next?.let { launchCycle(it) }
    }

    private fun abandon(cycle: Cycle, error: Throwable) {
        synchronized(lock) {
            if (current === cycle) current = null
            cycle.result.completeExceptionally(error)
            val pending = trailing
            if (pending != null) {
                trailing = null
                pending.result.completeExceptionally(error)
            }
        }
    }

    private fun cycleIsDirtyLocked(cycle: Cycle): Boolean =
        cycle.started && editGeneration > maxOf(cycle.startGeneration, invalidatedGeneration)

    private fun finishLocked(cycle: Cycle): Cycle? {
        if (current !== cycle) return null
        current = null
        if (closed) return null
        val dirty = editGeneration > maxOf(cycle.startGeneration, invalidatedGeneration)
        if (dirty && trailing == null) {
            trailing = newCycle(Trigger.EDIT, false)
        }
        val ready = trailing
        if (ready != null && debounceJob == null) {
            trailing = null
            current = ready
            return ready
        }
        return null
    }
}
