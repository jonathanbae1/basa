package dev.basa.android.meetings

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class RecordingTest {
    private fun tempStore(title: String = "Meeting test"): Pair<File, MeetingStore> {
        val root = Files.createTempDirectory("basa-meetings-test").toFile()
        return root to MeetingStore(File(root, "vault"), "vault", { title })
    }

    private fun pcm(id: String, frames: Int, extraBytes: Int = 0): ByteArray =
        ByteArray(frames * 2 + extraBytes) { index -> ((index % 251).toByte()) }

    @Test
    fun truncatedMidFrameAudioUsesRealPlayableFramesAndClock() = runBlocking {
        val (root, store) = tempStore()
        try {
            val draft = store.newDraft("en", 1_700_000_000_000L).copy(frames = 1_600_000L)
            store.save(draft)
            val bytes = pcm(draft.id, 48_000, extraBytes = 1)
            FileOutputStream(store.audio(draft.id)).use { it.write(bytes) }
            val pending = store.pending()
            assertEquals(1, pending.size)
            val restored = pending.single()
            assertEquals(48_000L, restored.frames)
            assertEquals(96_001L, store.audio(draft.id).length())
            assertEquals(47_999L, restored.frames - 1L)
            assertEquals("0:03", meetingClock(restored.frames))
            assertEquals("0:02", meetingClock(restored.frames - 1L))
            assertEquals("1:01:01", meetingClock(16_000L * 3661L))
            assertEquals(restored.frames, clampSeekFrame(99_999L, restored.frames))
            assertEquals(47_999L, clampSeekFrame(47_999L, restored.frames))
            assertEquals(0L, clampSeekFrame(-4L, restored.frames))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun pendingExcludesActiveRecordingAndRoundTripsLinesAndDigest() = runBlocking {
        val (root, store) = tempStore()
        try {
            val active = store.newDraft("en", 3_000L)
            store.save(active)
            val other = store.newDraft("ko", 2_000L).copy(
                frames = 32_000L,
                lines = listOf(Line(0L, "안녕"), Line(16_000L, "다음")),
                digest = Digest(
                    summary = "요약",
                    decisions = "",
                    actions = "할 일",
                    questions = "",
                    provenance = mapOf(
                        "Summary" to mapOf("요약" to listOf(Source("bmt-1", "0:00"))),
                    ),
                ),
                stale = true,
            )
            store.save(other)
            FileOutputStream(store.audio(other.id)).use { it.write(pcm(other.id, 32_000)) }

            val pending = store.pending(excludeId = active.id)
            assertEquals(1, pending.size)
            val restored = pending.single()
            assertEquals(other.id, restored.id)
            assertEquals(32_000L, restored.frames)
            assertEquals(listOf("안녕", "다음"), restored.lines?.map { it.text })
            assertEquals("요약", restored.digest?.summary)
            assertTrue(restored.stale)
            assertEquals("bmt-1", restored.digest?.provenance?.get("Summary")?.get("요약")?.single()?.blockId)
            assertTrue(store.audio(other.id).exists())
            assertTrue(store.pending(excludeId = other.id).none { it.id == other.id })
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun corruptMetadataIsIsolatedAndOrphanAudioIsOffered() = runBlocking {
        val (root, store) = tempStore()
        try {
            val id = "brokenrecord"
            store.directory.mkdirs()
            File(store.directory, "$id.json").writeText("{not valid json")
            FileOutputStream(store.audio(id)).use { it.write(pcm(id, 1_600)) }
            val pending = store.pending()
            val recovered = pending.singleOrNull { it.id == id }
            assertNotNull(recovered)
            assertEquals(1_600L, recovered!!.frames)
            assertEquals("", recovered.language)
            assertFalse(File(store.directory, "$id.json").exists())
            val badCount = store.directory.listFiles()!!.count { it.name.startsWith("$id") && it.name.endsWith(".bad.json") }
            assertEquals(1, badCount)
            assertTrue(store.audio(id).exists())
            // A second reconcile must not chew through the isolated copy or invent another draft.
            assertEquals(listOf(id), store.pending().map { it.id })
            assertEquals(1, store.directory.listFiles()!!.count { it.name.startsWith("$id") && it.name.endsWith(".bad.json") })
            store.save(recovered)
            assertEquals(1_600L, store.pending().single { it.id == id }.frames)
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun missingAudioKeepsTranscriptDraft() = runBlocking {
        val (root, store) = tempStore()
        try {
            val draft = store.newDraft("en", 9_000L).copy(
                frames = 16_000L,
                lines = listOf(Line(0L, "text stays")),
            )
            store.save(draft)
            val restored = store.pending().single()
            assertEquals(draft.id, restored.id)
            assertEquals(listOf("text stays"), restored.lines?.map { it.text })
            assertEquals(16_000L, restored.frames)
            assertFalse(store.audio(draft.id).exists())
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun deleteRemovesEverythingAndLeavesMetadataWhenAudioCannotBeUnlinked() = runBlocking {
        val (root, store) = tempStore()
        try {
            val draft = store.newDraft("en", 1_000L)
            store.save(draft)
            FileOutputStream(store.audio(draft.id)).use { it.write(ByteArray(640)) }
            store.checkpoint(draft.id).writeText("{}")
            store.delete(draft.id)
            assertFalse(store.audio(draft.id).exists())
            assertFalse(store.checkpoint(draft.id).exists())
            assertFalse(File(store.directory, "${draft.id}.json").exists())
            assertTrue(store.pending().isEmpty())

            val stuck = store.newDraft("en", 2_000L)
            store.save(stuck)
            val dirAudio = store.audio(stuck.id)
            dirAudio.mkdirs()
            File(dirAudio, "child").writeText("x")
            try {
                store.delete(stuck.id)
                fail("Deletion should fail when the audio cannot be removed")
            } catch (_: IOException) {
            }
            assertTrue(File(store.directory, "${stuck.id}.json").exists())
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun interruptionThenConsentWithdrawalLatchesPersonPauseAndLateUnsilenceDoesNotWriteOrResume() {
        val gate = CaptureGate()
        assertTrue(gate.begin(agreed = true))
        assertFalse(gate.writeOpen)
        assertTrue(gate.started())
        assertTrue(gate.writeOpen)
        assertTrue(gate.interrupt(Interrupt.Call))
        assertFalse(gate.writeOpen)
        assertEquals(GateMode.SystemPaused, gate.mode)
        assertTrue(gate.autoResume)

        gate.agree(false)
        assertEquals(GateMode.PersonPaused, gate.mode)
        assertFalse(gate.agreed)
        assertFalse(gate.autoResume)
        assertFalse(gate.writeOpen)

        gate.agree(true)
        assertEquals(GateMode.PersonPaused, gate.mode)
        assertTrue(gate.agreed)
        assertFalse(gate.writeOpen)

        assertFalse(gate.clear(Interrupt.Call, permission = true, routeOk = true))
        assertEquals(GateMode.PersonPaused, gate.mode)
        assertFalse(gate.writeOpen)

        assertFalse(gate.clear(Interrupt.Silenced, permission = true, routeOk = true))
        assertFalse(gate.writeOpen)

        assertFalse(gate.manualResume(permission = false, routeOk = true))
        assertFalse(gate.writeOpen)

        assertTrue(gate.manualResume(permission = true, routeOk = true))
        assertTrue(gate.writeOpen)
        assertEquals(GateMode.Running, gate.mode)
    }

    @Test
    fun systemPauseResumesOnlyWhenAllConditionsClearAndManualReasonsNeedResume() {
        val gate = CaptureGate()
        gate.begin(agreed = true)
        gate.started()
        assertTrue(gate.interrupt(Interrupt.Silenced))
        assertFalse(gate.clear(Interrupt.Silenced, permission = false, routeOk = true))
        assertFalse(gate.clear(Interrupt.Silenced, permission = true, routeOk = false))
        assertFalse(gate.writeOpen)
        assertTrue(gate.clear(Interrupt.Silenced, permission = true, routeOk = true))
        assertTrue(gate.writeOpen)

        assertTrue(gate.interrupt(Interrupt.Mute))
        assertFalse(gate.autoResume)
        assertFalse(gate.clear(Interrupt.Mute, permission = true, routeOk = true))
        assertFalse(gate.writeOpen)
        assertTrue(gate.manualResume(permission = true, routeOk = true))
        assertTrue(gate.writeOpen)

        assertTrue(gate.interrupt(Interrupt.RouteLost))
        assertFalse(gate.autoResume)
        gate.agree(false)
        assertEquals(GateMode.PersonPaused, gate.mode)
        assertFalse(gate.writeOpen)
    }

    @Test
    fun writerDrainsAcceptedSamplesAndIgnoresSamplesAfterPersonPause() {
        val root = Files.createTempDirectory("basa-meetings-writer").toFile()
        try {
            val file = File(root, "draft.pcm")
            val gate = CaptureGate()
            assertTrue(gate.begin(agreed = true))
            assertTrue(gate.started())
            val meter = MeetingMeter()
            var failures = 0
            val writer = PcmFileWriter(
                file = file,
                gate = gate,
                meter = meter,
                onProgress = { _, _ -> },
                onFailure = { failures += 1 },
            )
            assertEquals(null, writer.open())
            val samples = ShortArray(320) { 0x0102.toShort() }
            repeat(5) { assertTrue(writer.offer(samples, samples.size)) }
            gate.personPause()
            // Samples arriving after the gate closes are discarded, not queued.
            repeat(3) { assertTrue(writer.offer(samples, samples.size)) }
            val result = writer.stopAndClose()
            assertNull(result.failure)
            assertEquals(0, failures)
            assertEquals(1_600L, result.frames)
            assertEquals(3_200L, file.length())
            val bytes = file.readBytes()
            assertEquals(0x02, bytes[0].toInt() and 0xFF)
            assertEquals(0x01, bytes[1].toInt() and 0xFF)
            val values = Array(MeetingMeter.CAPACITY) { MeetingMeter.Bands(0f, 0f, 0f) }
            assertEquals(5, meter.read(values))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun writerKeepsEveryAcceptedSampleWhenStopClosesGateBeforeFinish() {
        val root = Files.createTempDirectory("basa-meetings-drain").toFile()
        try {
            val file = File(root, "draft.pcm")
            val gate = CaptureGate()
            assertTrue(gate.begin(agreed = true))
            assertTrue(gate.started())
            val writer = PcmFileWriter(
                file = file,
                gate = gate,
                meter = MeetingMeter(),
                onProgress = { _, _ -> },
                onFailure = { fail("Unexpected failure: $it") },
            )
            assertEquals(null, writer.open())
            val samples = ShortArray(320) { 0x0102.toShort() }
            repeat(5) { assertTrue(writer.offer(samples, samples.size)) }
            gate.stop()
            writer.requestSync()
            Thread.sleep(80)
            assertTrue(writer.offer(samples, samples.size))
            val result = writer.stopAndClose()
            assertNull(result.failure)
            assertEquals(1_600L, result.frames)
            assertEquals(3_200L, file.length())
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun gateStaysClosedUntilStartedAndLatchesStartingInterruptions() {
        val gate = CaptureGate()
        assertTrue(gate.begin(agreed = true))
        assertEquals(GateMode.Starting, gate.mode)
        assertFalse(gate.writeOpen)
        assertFalse(gate.interrupt(Interrupt.Call))
        assertEquals(CaptureReason.Call, gate.reason)
        assertFalse(gate.started())
        assertEquals(GateMode.SystemPaused, gate.mode)
        assertTrue(gate.autoResume)
        assertTrue(gate.clear(Interrupt.Call, permission = true, routeOk = true))
        assertTrue(gate.writeOpen)
    }

    @Test
    fun meterReportsSilenceAsDotsAndVoicedSoundAboveSilence() {
        val meter = MeetingMeter()
        val silent = ShortArray(320) { 0 }
        repeat(5) { meter.add(silent, silent.size) }
        val values = Array(MeetingMeter.CAPACITY) { MeetingMeter.Bands(0f, 0f, 0f) }
        var count = meter.read(values)
        assertEquals(5, count)
        assertTrue(values[MeetingMeter.CAPACITY - 1].max() <= 0.02f)

        val voiced = ShortArray(320) { index -> (sin(2.0 * PI * 440.0 * index / 16_000.0) * 16_000.0).toInt().toShort() }
        repeat(20) { meter.add(voiced, voiced.size) }
        count = meter.read(values)
        assertEquals(25, count)
        val newest = values[MeetingMeter.CAPACITY - 1]
        assertTrue("expected voiced level, got ${newest.max()}", newest.max() > 0.2f)
        assertTrue(newest.low in 0f..1f)
        assertTrue(newest.mid in 0f..1f)
        assertTrue(newest.high in 0f..1f)
        assertTrue(newest.low > 0.1f)

        repeat(60) { meter.add(silent, silent.size) }
        count = meter.read(values)
        assertEquals(85, count)
        val afterSilence = values[MeetingMeter.CAPACITY - 1]
        assertTrue("needle should fall towards silence, got ${afterSilence.max()}", afterSilence.max() < newest.max())
    }

    @Test
    fun resamplerKeepsPhaseAndHistoryAcrossBuffers() {
        val rate = 44_100
        val resampler = RationalResampler(rate, 16_000)
        val tone = ShortArray(rate) { index -> (sin(2.0 * PI * 440.0 * index / rate) * 12_000.0).toInt().toShort() }
        val whole = resampler.process(tone, tone.size)
        val wholeCount = whole.size
        assertTrue("44.1 kHz -> 16 kHz should yield roughly 16k frames, got $wholeCount", wholeCount in 15_900..16_100)

        resampler.reset()
        val parts = mutableListOf<Short>()
        var offset = 0
        while (offset < tone.size) {
            val size = minOf(882, tone.size - offset)
            val chunk = ShortArray(size) { tone[offset + it] }
            parts += resampler.process(chunk, size).toList()
            offset += size
        }
        assertTrue("chunked output should stay near one second, got ${parts.size}", parts.size in (wholeCount - 8)..(wholeCount + 8))
        val mismatch = (0 until minOf(parts.size, whole.size)).maxOfOrNull { index ->
            kotlin.math.abs(parts[index].toInt() - whole[index].toInt())
        } ?: 0
        assertTrue("continuing resampler should not glitch at buffer seams, mismatch=$mismatch", mismatch <= 64)

        resampler.reset()
        val first = resampler.process(ShortArray(882) { tone[it] }, 882)
        assertTrue(first.isNotEmpty())
    }
}
