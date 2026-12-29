package dev.basa.android.meetings

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.RandomAccessFile
import java.nio.file.AtomicMoveNotSupportedException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.text.BreakIterator
import java.util.Locale
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

enum class SpeechFailure {
    NETWORK,
    STORAGE,
    INVALID_FILE,
    LEASED,
    ENGINE,
    NOT_INSTALLED,
    UNSUPPORTED_LANGUAGE,
    NO_SPEECH,
}

class SpeechException(val failure: SpeechFailure) : Exception(failure.name)

sealed interface ModelState {
    data object Checking : ModelState
    data object Absent : ModelState
    data class Downloading(val bytes: Long, val total: Long) : ModelState
    data object Ready : ModelState
    data class Failed(val reason: SpeechFailure) : ModelState
}

interface MeetingSpeech {
    val languages: List<String>
    fun model(language: String): StateFlow<ModelState>
    suspend fun download(language: String)
    suspend fun remove(language: String)
    suspend fun preview(file: File, language: String, endFrame: Long): String
    suspend fun transcribe(file: File, language: String, checkpoint: File, progress: (Float) -> Unit): List<Line>
}

internal const val SPEECH_SAMPLE_RATE = 16_000
internal const val FRAMES_PER_CENTISECOND = 160L
internal const val MAX_WINDOW_FRAMES = 30L * SPEECH_SAMPLE_RATE
internal const val MIN_CORE_FRAMES = 25L * SPEECH_SAMPLE_RATE
internal const val MAX_CORE_FRAMES = 28L * SPEECH_SAMPLE_RATE
internal const val CONTEXT_FRAMES = 1L * SPEECH_SAMPLE_RATE
internal const val JOIN_GAP_FRAMES = 2L * SPEECH_SAMPLE_RATE
internal const val MAX_LINE_GRAPHEMES = 400
internal const val PREVIEW_FRAMES = 8L * SPEECH_SAMPLE_RATE
internal const val CUT_STEP_FRAMES = 1600L
internal const val CHECKPOINT_VERSION = 1

// -66 dBFS: below this the window is digital silence or a muted microphone, not speech.
internal const val SILENCE_MEAN_SQUARE = 2.5e-7

internal fun speechModelId(language: String): String = "tinyasr-0.1.0-$language"
internal val SPEECH_MODEL_ID: String = speechModelId("ko")

internal fun isSpeechWhitespace(codePoint: Int): Boolean =
    Character.isWhitespace(codePoint) || Character.isSpaceChar(codePoint)

internal fun trimSpeech(text: String): String {
    var start = 0
    var end = text.length
    while (start < end) {
        val codePoint = text.codePointAt(start)
        if (!isSpeechWhitespace(codePoint)) break
        start += Character.charCount(codePoint)
    }
    while (end > start) {
        val codePoint = text.codePointBefore(end)
        if (!isSpeechWhitespace(codePoint)) break
        end -= Character.charCount(codePoint)
    }
    return text.substring(start, end)
}

internal fun collapseWhitespace(text: String): String {
    val words = ArrayList<String>()
    var index = 0
    while (index < text.length) {
        val codePoint = text.codePointAt(index)
        if (isSpeechWhitespace(codePoint)) {
            index += Character.charCount(codePoint)
            continue
        }
        val start = index
        while (index < text.length) {
            val next = text.codePointAt(index)
            if (isSpeechWhitespace(next)) break
            index += Character.charCount(next)
        }
        words.add(text.substring(start, index))
    }
    return words.joinToString(" ")
}

internal fun isAllWhitespace(text: String): Boolean {
    var index = 0
    while (index < text.length) {
        val codePoint = text.codePointAt(index)
        if (!isSpeechWhitespace(codePoint)) return false
        index += Character.charCount(codePoint)
    }
    return true
}

internal fun graphemeCount(text: String): Int {
    if (text.isEmpty()) return 0
    val iterator = BreakIterator.getCharacterInstance(Locale.ROOT)
    iterator.setText(text)
    var count = 0
    while (iterator.next() != BreakIterator.DONE) count++
    return count
}

internal fun joinPhrase(previous: String, rawText: String, phrase: String): String {
    val leading = rawText.isNotEmpty() && isSpeechWhitespace(rawText.codePointAt(0))
    val previousAscii = previous.isNotEmpty() && previous.codePointBefore(previous.length) < 128
    val first = phrase.codePointAt(0)
    val nextHangul = first in 0xAC00..0xD7A3
    return previous + (if (leading || previousAscii || nextHangul) " " else "") + phrase
}

internal data class DecodedSegment(val startFrame: Long, val endFrame: Long, val text: String)

internal fun absoluteSegment(
    windowStart: Long,
    t0Centiseconds: Long,
    t1Centiseconds: Long,
    totalFrames: Long,
    text: String,
): DecodedSegment {
    val rawStart = windowStart + FRAMES_PER_CENTISECOND * t0Centiseconds
    val rawEnd = windowStart + FRAMES_PER_CENTISECOND * t1Centiseconds
    val start = rawStart.coerceIn(0L, totalFrames)
    val end = rawEnd.coerceIn(start, totalFrames)
    return DecodedSegment(start, end, text)
}

internal class TranscriptAccumulator(
    val totalFrames: Long,
    val language: String,
    val model: String,
    completedFrames: Long = 0L,
    lastEndFrame: Long = 0L,
    lines: List<Line> = emptyList(),
) {
    private val items: MutableList<Line> = lines.toMutableList()
    val lines: List<Line> get() = items

    var completedFrames: Long = completedFrames
        private set

    private var lastEndFrame: Long = lastEndFrame
    private var lastStartFrame: Long = items.lastOrNull()?.startFrame ?: 0L

    fun accept(windowStart: Long, coreStart: Long, coreEnd: Long, segments: List<DecodedSegment>) {
        for (segment in segments) {
            val start = segment.startFrame.coerceIn(0L, totalFrames)
            val end = segment.endFrame.coerceIn(start, totalFrames)
            val midpoint = start + (end - start) / 2
            if (midpoint < coreStart || midpoint >= coreEnd) continue
            append(segment)
        }
        complete(coreEnd)
    }

    /** Appends one finished piece from a streaming decoder and advances the resume boundary. */
    fun appendStreamed(segment: DecodedSegment, positionFrame: Long) {
        append(segment)
        complete(positionFrame)
    }

    private fun append(segment: DecodedSegment) {
        val start = segment.startFrame.coerceIn(0L, totalFrames)
        val end = segment.endFrame.coerceIn(start, totalFrames)
        val monotonicStart = maxOf(start, lastStartFrame)
        val monotonicEnd = maxOf(end, monotonicStart)
        val priorEnd = lastEndFrame
        val phrase = trimSpeech(segment.text)
        if (phrase.isNotEmpty()) {
            val last = items.lastOrNull()
            if (last != null && monotonicStart - priorEnd < JOIN_GAP_FRAMES && graphemeCount(last.text) < MAX_LINE_GRAPHEMES) {
                items[items.size - 1] = Line(last.startFrame, joinPhrase(last.text, segment.text, phrase))
            } else {
                items.add(Line(monotonicStart, phrase))
                lastStartFrame = monotonicStart
            }
        }
        lastEndFrame = maxOf(lastEndFrame, monotonicEnd)
    }

    fun complete(coreEnd: Long) {
        completedFrames = maxOf(completedFrames, coreEnd)
    }

    fun checkpoint(): TranscriptCheckpoint = TranscriptCheckpoint(
        version = CHECKPOINT_VERSION,
        fileFrames = totalFrames,
        language = language,
        model = model,
        completedFrames = completedFrames,
        lastEndFrame = lastEndFrame,
        lines = items.toList(),
    )

    companion object {
        fun resume(
            saved: TranscriptCheckpoint?,
            totalFrames: Long,
            language: String,
            model: String,
        ): TranscriptAccumulator {
            if (saved == null) return TranscriptAccumulator(totalFrames, language, model)
            val valid = saved.version == CHECKPOINT_VERSION &&
                saved.fileFrames == totalFrames &&
                saved.language == language &&
                saved.model == model &&
                saved.completedFrames in 0..totalFrames &&
                saved.lines.all { it.startFrame in 0..totalFrames } &&
                saved.lines.zipWithNext().all { (first, second) -> first.startFrame <= second.startFrame }
            if (!valid) return TranscriptAccumulator(totalFrames, language, model)
            return TranscriptAccumulator(
                totalFrames = totalFrames,
                language = language,
                model = model,
                completedFrames = saved.completedFrames,
                lastEndFrame = saved.lastEndFrame,
                lines = saved.lines,
            )
        }
    }
}

internal data class TranscriptCheckpoint(
    val version: Int,
    val fileFrames: Long,
    val language: String,
    val model: String,
    val completedFrames: Long,
    val lastEndFrame: Long,
    val lines: List<Line>,
) {
    fun encode(): String {
        val root = JSONObject()
        root.put("version", version)
        root.put("fileFrames", fileFrames)
        root.put("language", language)
        root.put("model", model)
        root.put("completedFrames", completedFrames)
        root.put("lastEndFrame", lastEndFrame)
        val array = JSONArray()
        for (line in lines) {
            array.put(JSONObject().put("startFrame", line.startFrame).put("text", line.text))
        }
        root.put("lines", array)
        return root.toString()
    }

    companion object {
        fun decode(text: String): TranscriptCheckpoint? = try {
            val root = JSONObject(text)
            val array = root.getJSONArray("lines")
            val lines = ArrayList<Line>(array.length())
            for (index in 0 until array.length()) {
                val item = array.getJSONObject(index)
                lines.add(Line(item.getLong("startFrame"), item.getString("text")))
            }
            TranscriptCheckpoint(
                version = root.getInt("version"),
                fileFrames = root.getLong("fileFrames"),
                language = root.getString("language"),
                model = root.getString("model"),
                completedFrames = root.getLong("completedFrames"),
                lastEndFrame = root.getLong("lastEndFrame"),
                lines = lines,
            )
        } catch (_: JSONException) {
            null
        }
    }
}

internal fun readCheckpoint(file: File): TranscriptCheckpoint? {
    if (!file.isFile) return null
    return try {
        TranscriptCheckpoint.decode(file.readText(Charsets.UTF_8))
    } catch (_: IOException) {
        null
    }
}

internal fun writeCheckpoint(file: File, checkpoint: TranscriptCheckpoint) {
    val target = file.absoluteFile
    val parent = target.parentFile
    if (parent != null && !parent.isDirectory && !parent.mkdirs() && !parent.isDirectory) {
        throw IOException("Could not create checkpoint directory")
    }
    val temp = File(parent, target.name + ".tmp")
    try {
        FileOutputStream(temp, false).use { out ->
            out.write(checkpoint.encode().toByteArray(Charsets.UTF_8))
            out.flush()
            out.fd.sync()
        }
        try {
            Files.move(temp.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } catch (_: AtomicMoveNotSupportedException) {
            Files.move(temp.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING)
        }
    } catch (error: IOException) {
        temp.delete()
        throw error
    }
}

/** Positional PCM16 reader; independent of the recorder's writer and never shares its position. */
internal fun readPcmFloats(file: File, startFrame: Long, endFrame: Long): FloatArray {
    val actualFrames = file.length() / 2
    val from = startFrame.coerceAtLeast(0L)
    val until = minOf(endFrame, actualFrames)
    if (until <= from) return FloatArray(0)
    val count = (until - from).toInt()
    val bytes = ByteArray(count * 2)
    RandomAccessFile(file, "r").use { input ->
        input.seek(from * 2)
        var offset = 0
        while (offset < bytes.size) {
            val read = input.read(bytes, offset, bytes.size - offset)
            if (read < 0) break
            offset += read
        }
    }
    val samples = FloatArray(count)
    for (index in 0 until count) {
        val low = bytes[index * 2].toInt() and 0xff
        val high = bytes[index * 2 + 1].toInt()
        val sample = ((high shl 8) or low).toShort()
        samples[index] = sample / 32768f
    }
    return samples
}

internal fun meanSquare(samples: FloatArray, from: Int = 0, until: Int = samples.size): Double {
    if (until <= from) return 0.0
    var sum = 0.0
    for (index in from until until) {
        val value = samples[index].toDouble()
        sum += value * value
    }
    return sum / (until - from)
}

internal fun isSilent(samples: FloatArray, from: Int = 0, until: Int = samples.size): Boolean =
    meanSquare(samples, from, until) < SILENCE_MEAN_SQUARE

internal data class SpeechWindow(
    val coreStart: Long,
    val coreEnd: Long,
    val start: Long,
    val end: Long,
)

/**
 * Bounded decode window: up to 30 s with at most 1 s of context each side. The core ends near a quiet
 * 100 ms block between 25 and 28 s unless the whole remaining tail fits.
 */
internal fun planSpeechWindow(
    totalFrames: Long,
    coreStart: Long,
    energy: (Long, Long) -> Double,
): SpeechWindow {
    require(coreStart >= 0L && coreStart < totalFrames)
    val before = if (coreStart == 0L) 0L else minOf(CONTEXT_FRAMES, coreStart)
    val remaining = totalFrames - coreStart
    val coreEnd = if (remaining + before <= MAX_WINDOW_FRAMES) {
        totalFrames
    } else {
        val low = coreStart + MIN_CORE_FRAMES
        val high = minOf(coreStart + MAX_CORE_FRAMES, totalFrames)
        var bestStart = low
        var bestEnergy = Double.POSITIVE_INFINITY
        var position = low
        while (position + CUT_STEP_FRAMES <= high) {
            val value = energy(position, position + CUT_STEP_FRAMES)
            if (value < bestEnergy) {
                bestEnergy = value
                bestStart = position
            }
            position += CUT_STEP_FRAMES
        }
        (bestStart + CUT_STEP_FRAMES / 2).coerceIn(low, high)
    }
    val after = minOf(CONTEXT_FRAMES, totalFrames - coreEnd)
    return SpeechWindow(coreStart, coreEnd, coreStart - before, coreEnd + after)
}
