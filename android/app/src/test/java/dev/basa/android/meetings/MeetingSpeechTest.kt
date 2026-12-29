package dev.basa.android.meetings

import java.io.File
import java.io.FileOutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class MeetingSpeechTest {
    @get:Rule
    val temp = TemporaryFolder()

    private val second = 16_000L
    private val total = 60L * second

    private fun frames(seconds: Double): Long = (seconds * second).toLong()

    @Test
    fun koreanPhraseCrossingWindowResumesExactlyOnce() {
        val checkpoint = File(temp.root, "draft.checkpoint.json")
        val first = TranscriptAccumulator(total, "ko", SPEECH_MODEL_ID)
        first.accept(
            windowStart = 0L,
            coreStart = 0L,
            coreEnd = 28L * second,
            segments = listOf(
                DecodedSegment(frames(24.0), frames(25.0), "지난 안건"),
                DecodedSegment(frames(27.2), frames(27.6), "오늘"),
            ),
        )
        writeCheckpoint(checkpoint, first.checkpoint())

        val saved = readCheckpoint(checkpoint)
        assertNotNull(saved)
        val resumed = TranscriptAccumulator.resume(saved, total, "ko", SPEECH_MODEL_ID)
        assertEquals(28L * second, resumed.completedFrames)
        assertEquals(listOf(Line(frames(24.0), "지난 안건"), Line(frames(27.2), "오늘")), resumed.lines)

        // The overlapping window repeats the previous phrase in its context; only the new core owns segments by midpoint.
        resumed.accept(
            windowStart = frames(27.0),
            coreStart = 28L * second,
            coreEnd = 56L * second,
            segments = listOf(
                DecodedSegment(frames(24.0), frames(25.0), "지난 안건"),
                DecodedSegment(frames(27.2), frames(27.6), "오늘"),
                DecodedSegment(frames(27.8), frames(28.4), "회의는"),
                DecodedSegment(frames(40.0), frames(41.0), "다음 안건"),
            ),
        )
        resumed.complete(56L * second)
        resumed.accept(
            windowStart = frames(55.0),
            coreStart = 56L * second,
            coreEnd = total,
            segments = listOf(
                DecodedSegment(frames(40.0), frames(41.0), "다음 안건"),
                DecodedSegment(frames(57.0), frames(58.0), "마무리"),
            ),
        )

        assertEquals(total, resumed.completedFrames)
        assertEquals(
            listOf(
                Line(frames(24.0), "지난 안건"),
                Line(frames(27.2), "오늘 회의는"),
                Line(frames(40.0), "다음 안건"),
                Line(frames(57.0), "마무리"),
            ),
            resumed.lines,
        )
        assertEquals(1, resumed.lines.count { it.text.contains("오늘") })
    }

    @Test
    fun shortFinalTailSurvivesCheckpointResume() {
        val tailFrames = frames(29.5)
        val coreBoundary = 28L * second
        val checkpoint = File(temp.root, "tail.checkpoint.json")
        val saved = TranscriptCheckpoint(
            version = CHECKPOINT_VERSION,
            fileFrames = tailFrames,
            language = "ko",
            model = SPEECH_MODEL_ID,
            completedFrames = coreBoundary,
            lastEndFrame = frames(27.5),
            lines = listOf(Line(0L, "앞부분")),
        )
        writeCheckpoint(checkpoint, saved)
        val resumed = TranscriptAccumulator.resume(readCheckpoint(checkpoint), tailFrames, "ko", SPEECH_MODEL_ID)
        val window = planSpeechWindow(tailFrames, coreBoundary) { _, _ -> 1.0 }
        assertEquals(coreBoundary, window.coreStart)
        assertEquals(tailFrames, window.coreEnd)
        assertEquals(coreBoundary - second, window.start)
        assertEquals(tailFrames, window.end)
        assertTrue(window.end - window.start <= MAX_WINDOW_FRAMES)

        resumed.accept(
            windowStart = window.start,
            coreStart = window.coreStart,
            coreEnd = window.coreEnd,
            segments = listOf(
                DecodedSegment(frames(27.0), frames(27.6), "앞부분"),
                DecodedSegment(frames(28.1), frames(28.6), "끝말"),
            ),
        )
        assertEquals(tailFrames, resumed.completedFrames)
        assertEquals(listOf(Line(0L, "앞부분 끝말")), resumed.lines)

        val separate = TranscriptAccumulator.resume(saved.copy(lastEndFrame = frames(20.0)), tailFrames, "ko", SPEECH_MODEL_ID)
        separate.accept(
            windowStart = window.start,
            coreStart = window.coreStart,
            coreEnd = window.coreEnd,
            segments = listOf(DecodedSegment(frames(28.1), frames(28.6), "끝말")),
        )
        assertEquals(listOf(Line(0L, "앞부분"), Line(frames(28.1), "끝말")), separate.lines)
    }

    @Test
    fun resumeRejectsChangedFileLanguageModelOrCorruptCheckpoint() {
        val checkpoint = File(temp.root, "keyed.checkpoint.json")
        val original = TranscriptAccumulator(total, "ko", SPEECH_MODEL_ID)
        original.accept(0L, 0L, 28L * second, listOf(DecodedSegment(frames(1.0), frames(2.0), "발화")))
        writeCheckpoint(checkpoint, original.checkpoint())
        val saved = readCheckpoint(checkpoint)
        assertNotNull(saved)

        for (resumed in listOf(
            TranscriptAccumulator.resume(saved, total + 1, "ko", SPEECH_MODEL_ID),
            TranscriptAccumulator.resume(saved, total, "en", SPEECH_MODEL_ID),
            TranscriptAccumulator.resume(saved, total, "ko", "another-model"),
        )) {
            assertEquals(0L, resumed.completedFrames)
            assertTrue(resumed.lines.isEmpty())
        }

        checkpoint.writeText("{not json")
        assertNull(readCheckpoint(checkpoint))
        val fresh = TranscriptAccumulator.resume(readCheckpoint(checkpoint), total, "ko", SPEECH_MODEL_ID)
        assertEquals(0L, fresh.completedFrames)
        assertFalse(fresh.lines.any { it.text.isNotEmpty() })
    }

    @Test
    fun windowPlanningStaysBoundedAndCutsAtQuietBlock() {
        val long = 90L * second
        val quietAt = 26L * second
        val first = planSpeechWindow(long, 0L) { from, until ->
            if (from >= quietAt && until <= quietAt + CUT_STEP_FRAMES) 0.01 else 1.0
        }
        assertEquals(quietAt + CUT_STEP_FRAMES / 2, first.coreEnd)
        assertEquals(0L, first.start)
        assertEquals(0L, first.coreStart)
        assertEquals(first.coreEnd + second, first.end)
        assertTrue(first.end - first.start <= MAX_WINDOW_FRAMES)
        assertTrue(first.coreEnd - first.coreStart in MIN_CORE_FRAMES..MAX_CORE_FRAMES)

        val next = planSpeechWindow(long, first.coreEnd) { _, _ -> 1.0 }
        assertEquals(first.coreEnd, next.coreStart)
        assertEquals(first.coreEnd - second, next.start)
        assertTrue(next.coreEnd - next.coreStart in MIN_CORE_FRAMES..MAX_CORE_FRAMES)
        assertTrue(next.end - next.start <= MAX_WINDOW_FRAMES)
        assertTrue(next.end - next.coreEnd <= CONTEXT_FRAMES)

        val last = planSpeechWindow(first.coreEnd + 20L * second, first.coreEnd) { _, _ -> 0.0 }
        assertEquals(first.coreEnd, last.coreStart)
        assertEquals(first.coreEnd + 20L * second, last.coreEnd)
        assertEquals(first.coreEnd - second, last.start)
        assertTrue(last.end - last.start <= MAX_WINDOW_FRAMES)
    }

    @Test
    fun phraseJoiningFollowsSpacingGapAndLengthRules() {
        val accumulator = TranscriptAccumulator(100L * second, "ko", SPEECH_MODEL_ID)
        accumulator.accept(
            0L,
            0L,
            100L * second,
            listOf(
                DecodedSegment(0L, second, "Hello"),
                DecodedSegment(second, 2L * second, " world "),
                DecodedSegment(2L * second, 3L * second, "안녕"),
                DecodedSegment(3L * second, 4L * second, "하세요"),
                DecodedSegment(6L * second, 7L * second, "새 문장"),
                DecodedSegment(7L * second, 8L * second, "中文"),
                DecodedSegment(8L * second, 9L * second, " 다음"),
            ),
        )
        assertEquals(
            listOf(
                Line(0L, "Hello world 안녕 하세요"),
                Line(6L * second, "새 문장中文 다음"),
            ),
            accumulator.lines,
        )

        val limited = TranscriptAccumulator(10L * second, "ko", SPEECH_MODEL_ID)
        limited.accept(
            0L,
            0L,
            10L * second,
            listOf(
                DecodedSegment(0L, second, "a".repeat(MAX_LINE_GRAPHEMES)),
                DecodedSegment(second, 2L * second, "b"),
            ),
        )
        assertEquals(2, limited.lines.size)
        assertEquals("b", limited.lines[1].text)
    }

    @Test
    fun positionalPcmReaderNormalizesAndIgnoresOddByte() {
        val file = File(temp.root, "samples.pcm")
        val samples = intArrayOf(0, 16384, -16384, -32768, 32767)
        FileOutputStream(file).use { out ->
            for (sample in samples) {
                out.write(sample and 0xff)
                out.write((sample shr 8) and 0xff)
            }
            out.write(0x7f)
        }
        val all = readPcmFloats(file, 0L, 100L)
        assertEquals(5, all.size)
        assertEquals(0f, all[0], 0.0001f)
        assertEquals(0.5f, all[1], 0.0001f)
        assertEquals(-0.5f, all[2], 0.0001f)
        assertEquals(-1f, all[3], 0.0001f)
        assertEquals(32767f / 32768f, all[4], 0.0001f)

        val slice = readPcmFloats(file, 1L, 3L)
        assertEquals(2, slice.size)
        assertEquals(0.5f, slice[0], 0.0001f)
        assertEquals(-0.5f, slice[1], 0.0001f)
        assertTrue(readPcmFloats(file, 10L, 12L).isEmpty())
    }
}
