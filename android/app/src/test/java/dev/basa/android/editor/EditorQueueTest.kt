package dev.basa.android.editor

import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EditorQueueTest {
    private fun ack(
        requestId: String,
        outcome: String,
        ok: Boolean = outcome != "rejected" && outcome != "conflict",
        error: String? = null,
        keptAside: Boolean? = null,
        keptAsideUpdated: Boolean? = null,
        keptAsideDigest: String = "draft-digest",
        conflictFile: String? = null,
    ): JSONObject = JSONObject()
        .put("type", "ack")
        .put("requestId", requestId)
        .put("ok", ok)
        .put("outcome", outcome)
        .apply {
            if (error != null) put("error", error)
            if (keptAside != null) put("keptAside", keptAside)
            if (keptAsideUpdated != null) put("keptAsideUpdated", keptAsideUpdated)
            if (keptAside == true) {
                put("keptAsideAt", 42L)
                put("keptAsideDigest", keptAsideDigest)
            }
            if (outcome == "conflict") {
                put("conflict", JSONObject().put("file", conflictFile ?: JSONObject.NULL))
            }
        }

    private fun flush(dirty: Boolean, requestId: String? = null): JSONObject = JSONObject()
        .put("dirty", dirty)
        .put("requestId", requestId ?: JSONObject.NULL)

    private fun verdict(state: EditState, reply: JSONObject, before: Long, checked: Boolean = false): FlushVerdict =
        state.flushVerdict(
            reply = reply,
            beforeSerial = before,
            checkedKeptDraft = checked,
            malformed = "malformed",
            conflictSaved = "conflict saved",
            conflictPending = "conflict pending",
        )

    @Test
    fun flushEmitsTitleBodyAndLaterEditDoesNotReleaseEarly() {
        val state = EditState()
        val firstBefore = state.snapshot()
        assertEquals(
            FlushVerdict.Retry(false),
            verdict(state, flush(dirty = true, requestId = "w-title"), firstBefore),
        )
        state.enqueued() // title execute
        state.enqueued() // body write
        state.enqueued() // later edit before the ack settles
        val earlyClean = verdict(state, flush(dirty = false), firstBefore)
        assertTrue(earlyClean is FlushVerdict.Retry)

        assertTrue(state.applyAck(ack("w-body", "merged"), "w-body", "failed"))
        state.settled()
        assertTrue(state.applyAck(ack("w-later", "merged"), "w-later", "failed"))
        state.settled()
        state.settled()
        assertTrue(state.isIdle())
        val before = state.snapshot()
        assertEquals(FlushVerdict.Clean, verdict(state, flush(dirty = false), before))
        assertTrue(state.applyAck(ack("w-more", "merged"), "w-more", "failed"))
        assertTrue(
            patchDecision(JSONObject().put("applied", false).put("reason", "dirty_target")).let {
                !it.applied && !it.reloadOwed
            },
        )
        assertTrue(patchDecision(JSONObject().put("applied", false).put("reason", "stale")).reloadOwed)
        assertTrue(patchDecision(JSONObject().put("applied", true)).applied)
    }

    @Test
    fun earlyCleanReplyDoesNotReleaseAndRejectedLastWriteRefuses() {
        val state = EditState()
        state.enqueued()
        val before = state.snapshot()
        assertTrue(verdict(state, flush(dirty = false), before) is FlushVerdict.Retry)
        assertTrue(state.applyAck(ack("w1", "rejected", error = "disk full"), "w1", "failed"))
        state.settled()
        assertEquals("disk full", state.saveFailure)
        assertEquals(FlushVerdict.Refuse("disk full"), verdict(state, flush(dirty = false), before))

        val mismatched = EditState()
        mismatched.enqueued()
        assertFalse(mismatched.applyAck(ack("other", "rejected", error = "no"), "w1", "failed"))
        assertFalse(mismatched.applyAck(ack("w1", "unknown", error = "no"), "w1", "failed"))
        assertNull(mismatched.saveFailure)
    }

    @Test
    fun conflictNeedsMatchingRequestAndSavedCopy() {
        val state = EditState()
        assertTrue(state.applyAck(ack("c1", "conflict", conflictFile = "P (conflict).md"), "c1", "failed"))
        assertFalse(state.conflictCopyMatches("c2"))
        assertTrue(state.conflictCopyMatches("c1"))
        assertTrue(state.conflictCopyMatches("c1", "P (conflict).md"))
        assertFalse(state.markConflictSaved("c2"))
        assertFalse(state.resolveAllowed("c1"))
        assertTrue(state.markConflictSaved("c1"))
        assertFalse(state.resolveAllowed("c2"))
        assertTrue(state.resolveAllowed("c1"))
        assertEquals(
            FlushVerdict.Refuse("conflict saved"),
            state.flushVerdict(flush(true, "c1"), 0L, false, "malformed", "conflict saved", "conflict pending"),
        )
    }

    @Test
    fun draftLeaveNeedsFreshVerifiedRequestAndDrainedQueue() {
        val state = EditState()
        state.enqueued()
        assertTrue(state.applyAck(ack("w9", "rejected", error = "read only", keptAside = true, keptAsideUpdated = false), "w9", "failed"))
        state.settled()
        assertEquals("w9", state.verifiedDraft)
        val before = state.snapshot()

        assertEquals(FlushVerdict.Retry(true), verdict(state, flush(dirty = true, requestId = "w8"), before))
        assertEquals(FlushVerdict.Refuse("read only"), verdict(state, flush(dirty = true, requestId = "w8"), before, checked = true))

        state.enqueued()
        assertEquals(FlushVerdict.Retry(true), verdict(state, flush(dirty = true, requestId = "w9"), before))
        assertEquals(FlushVerdict.Refuse("read only"), verdict(state, flush(dirty = true, requestId = "w9"), before, checked = true))
        state.settled()
        assertTrue(verdict(state, flush(dirty = true, requestId = "w9"), before) is FlushVerdict.Retry)

        val fresh = EditState()
        fresh.enqueued()
        assertTrue(fresh.applyAck(ack("w10", "rejected", error = "read only", keptAside = true, keptAsideUpdated = false), "w10", "failed"))
        assertTrue(verdict(fresh, flush(dirty = true, requestId = "w10"), 0L) is FlushVerdict.Retry)
        fresh.settled()
        assertEquals(FlushVerdict.LeaveWithDraft, verdict(fresh, flush(dirty = true, requestId = "w10"), 0L))

        val applied = EditState()
        assertTrue(applied.applyAck(ack("w2", "applied", keptAside = false, keptAsideUpdated = false), "w2", "failed"))
        assertFalse(applied.keptDraft)
        assertNull(applied.verifiedDraft)
        assertNull(applied.saveFailure)
    }

    @Test
    fun acceptedWritesKeepTheSessionOpenUntilTheySettle() {
        var closed = 0
        var held = 0
        val writes = EditorLifetime(
            enterWorkspace = { held += 1; true },
            leaveWorkspace = { held -= 1 },
            closeSession = { closed += 1 },
        )
        assertTrue(writes.accept())
        assertTrue(writes.accept())
        assertEquals(2, held)
        writes.release()
        assertFalse("a released session accepts no further writes", writes.accept())
        assertEquals(0, closed)
        writes.settled()
        assertEquals("one accepted write is still running", 0, closed)
        assertEquals(1, held)
        writes.settled()
        assertEquals("the session closes after the last accepted write settles", 1, closed)
        assertEquals(0, held)
        writes.settled()
        assertEquals("the session closes once", 1, closed)
        assertEquals(0, held)
    }

    @Test
    fun releasingASessionWithoutAcceptedWritesClosesItImmediately() {
        var closed = 0
        val writes = EditorLifetime(
            enterWorkspace = { true },
            leaveWorkspace = {},
            closeSession = { closed += 1 },
        )
        writes.release()
        assertEquals(1, closed)
        assertFalse(writes.accept())
        writes.release()
        assertEquals(1, closed)
    }

    @Test
    fun aSeatReleaseWaitsForItsHolds() {
        val gate = ReleaseGate()
        assertTrue(gate.hold())
        assertTrue(gate.hold())
        assertFalse(gate.release())
        assertFalse(gate.releaseHold())
        assertTrue(gate.releaseHold())
        assertFalse(gate.releaseHold())
        assertFalse("a closed seat accepts no further holds", gate.hold())

        val immediate = ReleaseGate()
        assertTrue(immediate.release())
        assertFalse(immediate.hold())
    }

    @Test
    fun anAcceptedMutationRefusesWhenTheWorkspaceCannotBeHeld() {
        var closed = 0
        var held = 0
        val writes = EditorLifetime(
            enterWorkspace = { held += 1; false },
            leaveWorkspace = { held -= 1 },
            closeSession = { closed += 1 },
        )
        assertFalse(writes.accept())
        assertEquals(1, held)
        writes.release()
        assertEquals(1, closed)
    }

    @Test
    fun aFlushHoldKeepsTheSeatAndViewUntilTheFlushReadsTheEditor() {
        val gate = ReleaseGate()
        assertTrue(gate.hold())
        assertFalse("destroy waits for the flush hold", gate.release())
        assertTrue(gate.isReleaseRequested)
        assertFalse(gate.isClosed)
        assertFalse("a released gate accepts no further hold", gate.hold())
        assertTrue("destroy runs once the flush releases", gate.releaseHold())
        assertTrue(gate.isClosed)
        assertFalse("the gate closes once", gate.releaseHold())
        assertFalse(gate.release())
    }

    @Test
    fun releasingAnUnheldSeatClosesItImmediately() {
        val gate = ReleaseGate()
        assertTrue(gate.release())
        assertTrue(gate.isClosed)
        assertFalse(gate.release())
    }

    @Test(timeout = 5_000)
    fun queueClearsTailBeforeWakingIdleWaiters() {
        val inline = object : CoroutineDispatcher() {
            override fun dispatch(context: CoroutineContext, block: Runnable) = block.run()
        }
        val scope = CoroutineScope(SupervisorJob() + inline)
        val state = EditState()
        val failures = ArrayList<Throwable>()
        val queue = EditorQueue(scope, state) { error, _ -> failures.add(error) }
        val gate = CompletableDeferred<Unit>()
        queue.enqueue { gate.await() }
        var parked = true
        scope.launch {
            queue.awaitIdle()
            parked = false
        }
        assertTrue("awaitIdle waits for the running item", parked)
        gate.complete(Unit)
        assertFalse("awaitIdle must wake after the tail is cleared", parked)
        assertTrue(state.isIdle())
        assertTrue(failures.isEmpty())
    }

    @Test
    fun leavingWithAVerifiedDraftNeedsTheExplicitAction() {
        val state = EditState()
        state.enqueued()
        assertTrue(
            state.applyAck(
                ack("w9", "rejected", error = "read only", keptAside = true, keptAsideUpdated = false),
                "w9",
                "failed",
            ),
        )
        state.settled()
        val reply = flush(dirty = true, requestId = "w9")
        val verdict = verdict(state, reply, state.snapshot())
        assertEquals(FlushVerdict.LeaveWithDraft, verdict)
        assertEquals(
            FlushStep.Refuse("read only"),
            flushStep(verdict, explicitLeave = false, failure = state.saveFailure, fallback = "failed"),
        )
        assertEquals(
            FlushStep.Refuse("failed"),
            flushStep(verdict, explicitLeave = false, failure = null, fallback = "failed"),
        )
        assertEquals(
            FlushStep.LeaveWithLocalDraft,
            flushStep(verdict, explicitLeave = true, failure = state.saveFailure, fallback = "failed"),
        )
        assertEquals(
            FlushStep.Saved,
            flushStep(FlushVerdict.Clean, explicitLeave = false, failure = null, fallback = "failed"),
        )
        assertEquals(
            FlushStep.Refuse("command refused"),
            flushStep(FlushVerdict.Refuse("command refused"), explicitLeave = true, failure = null, fallback = "failed"),
        )
        assertEquals(
            FlushStep.Retry(true),
            flushStep(FlushVerdict.Retry(true), explicitLeave = true, failure = null, fallback = "failed"),
        )
    }

    @Test
    fun aFirstRejectionKeepsItsIdentityForConfirmedDiscard() {
        val state = EditState()
        state.enqueued()
        assertTrue(
            state.applyAck(
                ack("w1", "rejected", error = "read only", keptAside = true, keptAsideUpdated = true),
                "w1",
                "failed",
            ),
        )
        state.settled()
        assertEquals(DraftIdentity(42L, "draft-digest"), state.draftId)
        assertNull("the first rejection is not yet verified for leaving", state.verifiedDraft)
        assertNull(state.verifiedDraftId)
        assertTrue(state.keptDraft)
        assertEquals(
            FlushStep.Refuse("read only"),
            flushStep(FlushVerdict.Refuse("read only"), explicitLeave = false, failure = state.saveFailure, fallback = "failed"),
        )
    }

    @Test
    fun importActivityMarksAFlushProbeStaleWhenAnImportStartsOrFinishes() {
        val activity = ImportActivity()
        val snapshot = activity.current
        assertFalse(snapshot != activity.current)
        activity.started()
        assertTrue("an import starting after the probe makes the reply stale", snapshot != activity.current)
        val second = activity.current
        activity.finished()
        assertTrue("an import finishing after the probe makes the reply stale", second != activity.current)
        val third = activity.current
        activity.cleared()
        assertTrue("clearing pending imports makes the reply stale", third != activity.current)
    }

    @Test
    fun anAcknowledgementBelongsToItsSessionGenerationAndRequest() {
        val session = Any()
        val other = Any()
        val scope = AckScope(generation = 2, page = "p1", requestId = "w7")
        assertTrue(ackScopeMatches(scope, session, session, 2, "p1", "w7"))
        assertFalse("another session cannot receive the ack", ackScopeMatches(scope, session, other, 2, "p1", "w7"))
        assertFalse("another generation cannot receive the ack", ackScopeMatches(scope, session, session, 3, "p1", "w7"))
        assertFalse("another page cannot receive the ack", ackScopeMatches(scope, session, session, 2, "p2", "w7"))
        assertFalse("another request cannot receive the ack", ackScopeMatches(scope, session, session, 2, "p1", "w8"))
    }

    @Test(timeout = 5_000)
    fun onlyAFailedChangeKeepsACleanPageFromBeingLeft() {
        val inline = object : CoroutineDispatcher() {
            override fun dispatch(context: CoroutineContext, block: Runnable) = block.run()
        }
        val state = EditState()
        val queue = EditorQueue(CoroutineScope(SupervisorJob() + inline), state) { _, _ -> }

        queue.enqueue { throw IllegalStateException("the editor took too long to answer a patch") }
        assertEquals(FlushVerdict.Clean, verdict(state, flush(dirty = false), state.snapshot()))

        queue.enqueueChange { throw IllegalStateException("the write did not reach the vault") }
        assertEquals(
            FlushVerdict.Refuse("the write did not reach the vault"),
            verdict(state, flush(dirty = false), state.snapshot()),
        )
    }

    @Test
    fun useMineFollowsTheCopyASecondChangeProduced() {
        val state = EditState()
        assertTrue(state.applyAck(ack("w1", "conflict", conflictFile = "a (conflict 1).md"), "w1", "failed"))
        assertTrue(state.markConflictSaved("w1"))

        val replaced = replacedConflictCopy("conflict: a (conflict 2).md")!!
        state.replaceConflictCopy("w1", replaced)

        assertTrue(state.conflictCopyMatches("w1", "a (conflict 2).md"))
        assertNull(replacedConflictCopy("conflict: no conflict copy"))
        assertNull(replacedConflictCopy("rejected read_only: no"))
    }

    @Test
    fun aRestoreThatConflictedNamesTheNewCopy() {
        val before = conflictCopiesOf(JSONObject().put("conflictCopies", JSONArray(listOf("a (conflict 1).md"))))
        val after = conflictCopiesOf(
            JSONObject().put("conflictCopies", JSONArray(listOf("a (conflict 1).md", "a (conflict 2).md"))),
        )
        assertEquals(setOf("a (conflict 2).md"), after - before)
    }

    @Test
    fun failedCommandBlocksLeavingUntilCleared() {
        val state = EditState()
        state.commandFailure = "command refused"
        assertEquals(
            FlushVerdict.Refuse("command refused"),
            verdict(state, flush(dirty = false), state.snapshot()),
        )
        assertEquals("command refused", state.commandFailure)
        state.commandFailure = null
        assertEquals(FlushVerdict.Clean, verdict(state, flush(dirty = false), state.snapshot()))
    }
}
