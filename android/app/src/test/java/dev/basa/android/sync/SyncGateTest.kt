package dev.basa.android.sync

import java.util.Collections
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SyncGateTest {
    @Test
    fun cancellationKeepsGateUntilBlockingCallReturns() = runBlocking {
        val gate = SyncGate()
        val entered = CompletableDeferred<Unit>()
        val release = CompletableDeferred<Unit>()
        val secondEntered = CompletableDeferred<Unit>()
        val activeLock = Any()
        var active = 0
        var maxActive = 0

        val first = launch(Dispatchers.IO) {
            gate.exclusive {
                synchronized(activeLock) {
                    active++
                    maxActive = maxOf(maxActive, active)
                }
                entered.complete(Unit)
                runBlocking { release.await() }
                synchronized(activeLock) { active-- }
            }
        }
        entered.await()
        first.cancel()

        val second = launch(Dispatchers.IO) {
            gate.exclusive {
                synchronized(activeLock) {
                    active++
                    maxActive = maxOf(maxActive, active)
                }
                secondEntered.complete(Unit)
                synchronized(activeLock) { active-- }
            }
        }

        assertNull(withTimeoutOrNull(150) { secondEntered.await() })
        release.complete(Unit)
        withTimeout(2000) { secondEntered.await() }
        withTimeout(2000) { first.join() }
        withTimeout(2000) { second.join() }
        assertEquals(1, maxActive)
    }

    @Test
    fun requestsDuringWorkJoinWithoutNewerEdit() = runBlocking {
        val scope = CoroutineScope(Dispatchers.Default + SupervisorJob())
        try {
            val gate = SyncGate()
            val runs = Collections.synchronizedList(mutableListOf<Long>())
            var active = 0
            var maxActive = 0
            val activeLock = Any()
            val entered = CompletableDeferred<Unit>()
            val release = CompletableDeferred<Unit>()
            val queue = SyncQueue(
                gate = gate,
                scope = scope,
                debounceMs = 50,
                onError = { throw AssertionError(it) },
                run = { _, _, generation ->
                    synchronized(activeLock) {
                        active++
                        maxActive = maxOf(maxActive, active)
                    }
                    runs.add(generation)
                    if (runs.size == 1) {
                        entered.complete(Unit)
                        release.await()
                    }
                    synchronized(activeLock) { active-- }
                    SyncResult.DONE
                },
            )
            queue.open()
            queue.setForeground(true)

            val worker = async(Dispatchers.Default) { queue.request(Trigger.WORKER, false) }
            entered.await()
            val manual = async(Dispatchers.Default) { queue.request(Trigger.MANUAL, false) }
            delay(60)
            release.complete(Unit)

            assertEquals(SyncResult.DONE, worker.await())
            assertEquals(SyncResult.DONE, manual.await())
            assertEquals(1, runs.size)
            assertEquals(1, maxActive)
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun newerEditGetsOneTrailingRunAfterDebounce() = runBlocking {
        val scope = CoroutineScope(Dispatchers.Default + SupervisorJob())
        try {
            val gate = SyncGate()
            val runs = Collections.synchronizedList(mutableListOf<Long>())
            var active = 0
            var maxActive = 0
            val activeLock = Any()
            val entered = CompletableDeferred<Unit>()
            val release = CompletableDeferred<Unit>()
            val queue = SyncQueue(
                gate = gate,
                scope = scope,
                debounceMs = 60,
                onError = { throw AssertionError(it) },
                run = { _, _, generation ->
                    synchronized(activeLock) {
                        active++
                        maxActive = maxOf(maxActive, active)
                    }
                    runs.add(generation)
                    if (runs.size == 1) {
                        entered.complete(Unit)
                        release.await()
                    }
                    synchronized(activeLock) { active-- }
                    SyncResult.DONE
                },
            )
            queue.open()
            queue.setForeground(true)

            val worker = async(Dispatchers.Default) { queue.request(Trigger.WORKER, false) }
            entered.await()
            queue.edited()
            val manual = async(Dispatchers.Default) { queue.request(Trigger.MANUAL, false) }
            delay(100)
            release.complete(Unit)

            assertEquals(SyncResult.DONE, worker.await())
            assertEquals(SyncResult.DONE, manual.await())
            assertEquals(2, runs.size)
            assertEquals(0L, runs[0])
            assertTrue(runs[1] >= 1L)
            assertEquals(1, maxActive)
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun invalidationDropsQueuedTrailingRun() = runBlocking {
        val scope = CoroutineScope(Dispatchers.Default + SupervisorJob())
        try {
            val gate = SyncGate()
            val runs = Collections.synchronizedList(mutableListOf<Long>())
            val entered = CompletableDeferred<Unit>()
            val release = CompletableDeferred<Unit>()
            val queue = SyncQueue(
                gate = gate,
                scope = scope,
                debounceMs = 30,
                onError = { throw AssertionError(it) },
                run = { _, _, generation ->
                    runs.add(generation)
                    if (runs.size == 1) {
                        entered.complete(Unit)
                        release.await()
                    }
                    SyncResult.DONE
                },
            )
            queue.open()
            queue.setForeground(true)

            val first = async(Dispatchers.Default) { queue.request(Trigger.WORKER, false) }
            entered.await()
            queue.edited()
            val queued = async(Dispatchers.Default) { queue.request(Trigger.MANUAL, false) }
            delay(50)
            queue.invalidate()
            assertEquals(SyncResult.LOCAL, queued.await())
            release.complete(Unit)
            assertEquals(SyncResult.DONE, first.await())
            delay(80)
            assertEquals(1, runs.size)
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun aFailedDisconnectLeavesSyncRunning() = runBlocking {
        val pause = SyncPause()
        val failure = runCatching {
            pause.during {
                assertTrue(pause.active)
                throw IllegalStateException("the keystore is locked")
            }
        }
        assertTrue(failure.isFailure)
        assertFalse(pause.active)
    }

    @Test
    fun meteredConsentGivenDuringAnotherCycleIsHonoured() = runBlocking {
        val scope = CoroutineScope(Dispatchers.Default + SupervisorJob())
        try {
            val entered = CompletableDeferred<Unit>()
            val release = CompletableDeferred<Unit>()
            val queue = SyncQueue(
                gate = SyncGate(),
                scope = scope,
                debounceMs = 60,
                onError = { throw AssertionError(it) },
                run = { _, allowMetered, _ ->
                    if (!entered.isCompleted) {
                        entered.complete(Unit)
                        release.await()
                    }
                    if (allowMetered) SyncResult.DONE else SyncResult.WAITING
                },
            )
            queue.open()
            queue.setForeground(true)

            val poll = async(Dispatchers.Default) { queue.request(Trigger.POLL, false) }
            entered.await()
            val manual = async(Dispatchers.Default) { queue.request(Trigger.MANUAL, true) }
            delay(100)
            release.complete(Unit)

            assertEquals(SyncResult.WAITING, withTimeout(2000) { poll.await() })
            assertEquals(SyncResult.DONE, withTimeout(2000) { manual.await() })
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun meteredConsentDoesNotCarryToATrailingEdit() = runBlocking {
        val scope = CoroutineScope(Dispatchers.Default + SupervisorJob())
        try {
            val gate = SyncGate()
            val runs = Collections.synchronizedList(mutableListOf<Pair<Trigger, Boolean>>())
            val entered = CompletableDeferred<Unit>()
            val release = CompletableDeferred<Unit>()
            val queue = SyncQueue(
                gate = gate,
                scope = scope,
                debounceMs = 60,
                onError = { throw AssertionError(it) },
                run = { trigger, allowMetered, _ ->
                    runs.add(trigger to allowMetered)
                    if (runs.size == 1) {
                        entered.complete(Unit)
                        release.await()
                    }
                    SyncResult.DONE
                },
            )
            queue.open()
            queue.setForeground(true)

            val manual = async(Dispatchers.Default) { queue.request(Trigger.MANUAL, true) }
            entered.await()
            queue.edited()
            release.complete(Unit)

            assertEquals(SyncResult.DONE, manual.await())
            assertEquals(2, runs.size)
            assertEquals(Trigger.MANUAL to true, runs[0])
            assertEquals(false, runs[1].second)
        } finally {
            scope.cancel()
        }
    }
}
