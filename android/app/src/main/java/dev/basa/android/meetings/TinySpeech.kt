package dev.basa.android.meetings

import android.content.Context
import android.os.BatteryManager
import android.os.PowerManager
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

private const val LIVE_THREADS = 2
private const val SPEECH_BEAM = 4
private const val CHUNK_FRAMES = 16_000L

private external fun nativeLoad(asrPath: String, vadPath: String, threads: Int): Long

private external fun nativeFree(handle: Long)

private external fun nativeStart(handle: Long, language: String, beam: Int): Long

private external fun nativePush(stream: Long, samples: FloatArray): Boolean

private external fun nativeNext(stream: Long): String?

private external fun nativeFinish(stream: Long)

private external fun nativeClose(stream: Long)

private data class NativePiece(
    val startFrame: Long,
    val endFrame: Long,
    val positionFrame: Long,
    val text: String,
)

private fun parsePiece(raw: String): NativePiece {
    val first = raw.indexOf('\t')
    val second = if (first >= 0) raw.indexOf('\t', first + 1) else -1
    val third = if (second >= 0) raw.indexOf('\t', second + 1) else -1
    if (first < 0 || second < 0 || third < 0) throw SpeechException(SpeechFailure.ENGINE)
    val start = raw.substring(0, first).toLongOrNull() ?: throw SpeechException(SpeechFailure.ENGINE)
    val end = raw.substring(first + 1, second).toLongOrNull() ?: throw SpeechException(SpeechFailure.ENGINE)
    val position = raw.substring(second + 1, third).toLongOrNull() ?: throw SpeechException(SpeechFailure.ENGINE)
    return NativePiece(start, end, position, raw.substring(third + 1))
}

private object Engine {
    private val lock = Mutex()
    private val guard = Any()

    @Volatile
    private var libraryLoaded = false

    private fun ensureLibrary() {
        if (libraryLoaded) return
        synchronized(guard) {
            if (libraryLoaded) return
            try {
                System.loadLibrary("basa_speech")
                libraryLoaded = true
            } catch (_: LinkageError) {
                throw SpeechException(SpeechFailure.ENGINE)
            }
        }
    }

    /** One engine at a time; the model memory is released as soon as the operation finishes. */
    suspend fun <T> withEngine(
        assets: SpeechModel,
        language: String,
        threads: Int,
        block: suspend (Long) -> T,
    ): T = lock.withLock {
        ensureLibrary()
        val modelFile = assets.file(language)
        val vadFile = assets.vadFile()
        if (!modelFile.isFile || !vadFile.isFile) throw SpeechException(SpeechFailure.NOT_INSTALLED)
        val handle = try {
            nativeLoad(modelFile.absolutePath, vadFile.absolutePath, threads.coerceAtLeast(1))
        } catch (_: LinkageError) {
            throw SpeechException(SpeechFailure.ENGINE)
        }
        if (handle == 0L) throw SpeechException(SpeechFailure.ENGINE)
        try {
            block(handle)
        } finally {
            try {
                nativeFree(handle)
            } catch (_: LinkageError) {
                // The library is already unavailable; there is nothing left to free.
            }
        }
    }
}

class TinySpeech(context: Context) : MeetingSpeech {
    private val appContext = context.applicationContext
    private val assets = SpeechModel(appContext)

    override val languages: List<String> get() = assets.languages

    override fun model(language: String): StateFlow<ModelState> = assets.state(language)

    override suspend fun download(language: String) = assets.download(language)

    override suspend fun remove(language: String) = assets.remove(language)

    override suspend fun preview(file: File, language: String, endFrame: Long): String =
        withContext(Dispatchers.Default) {
            val code = normalizedLanguage(language)
            val actualFrames = file.length() / 2
            val end = minOf(endFrame, actualFrames)
            if (end <= 0L) return@withContext ""
            val start = maxOf(0L, end - PREVIEW_FRAMES)
            val samples = try {
                readPcmFloats(file, start, end)
            } catch (_: IOException) {
                throw SpeechException(SpeechFailure.ENGINE)
            }
            if (samples.isEmpty() || isSilent(samples)) return@withContext ""
            assets.withLease(code) {
                var text = ""
                Engine.withEngine(assets, code, LIVE_THREADS) { handle ->
                    val stream = startStream(handle, code)
                    try {
                        var offset = 0
                        while (offset < samples.size) {
                            currentCoroutineContext().ensureActive()
                            val until = minOf(offset + CHUNK_FRAMES.toInt(), samples.size)
                            val chunk = samples.copyOfRange(offset, until)
                            push(stream, chunk)
                            offset = until
                            while (true) {
                                currentCoroutineContext().ensureActive()
                                val raw = next(stream) ?: break
                                val piece = parsePiece(raw)
                                val phrase = trimSpeech(piece.text)
                                if (phrase.isNotEmpty()) {
                                    text = if (text.isEmpty()) {
                                        phrase
                                    } else {
                                        joinPhrase(text, piece.text, phrase)
                                    }
                                }
                            }
                        }
                        finish(stream)
                        while (true) {
                            currentCoroutineContext().ensureActive()
                            val raw = next(stream) ?: break
                            val piece = parsePiece(raw)
                            val phrase = trimSpeech(piece.text)
                            if (phrase.isNotEmpty()) {
                                text = if (text.isEmpty()) {
                                    phrase
                                } else {
                                    joinPhrase(text, piece.text, phrase)
                                }
                            }
                        }
                    } finally {
                        close(stream)
                    }
                }
                text
            }
        }

    override suspend fun transcribe(
        file: File,
        language: String,
        checkpoint: File,
        progress: (Float) -> Unit,
    ): List<Line> = withContext(Dispatchers.Default) {
        val code = normalizedLanguage(language)
        val totalFrames = file.length() / 2
        if (totalFrames <= 0L) throw SpeechException(SpeechFailure.NO_SPEECH)
        assets.withLease(code) {
            val saved = readCheckpoint(checkpoint)
            val accumulator = TranscriptAccumulator.resume(saved, totalFrames, code, speechModelId(code))
            val startFrame = accumulator.completedFrames
            if (startFrame >= totalFrames) {
                if (accumulator.lines.isEmpty()) throw SpeechException(SpeechFailure.NO_SPEECH)
                progress(1f)
                return@withLease accumulator.lines.toList()
            }
            progress(startFrame.toFloat() / totalFrames)
            Engine.withEngine(assets, code, finalThreads()) { handle ->
                val stream = startStream(handle, code)
                try {
                    var frame = startFrame
                    while (frame < totalFrames) {
                        currentCoroutineContext().ensureActive()
                        val until = minOf(frame + CHUNK_FRAMES, totalFrames)
                        val samples = try {
                            readPcmFloats(file, frame, until)
                        } catch (_: IOException) {
                            throw SpeechException(SpeechFailure.ENGINE)
                        }
                        if (samples.isNotEmpty()) push(stream, samples)
                        frame = until
                        drain(stream, startFrame, totalFrames, accumulator, checkpoint, progress)
                        progress(maxOf(frame.toFloat() / totalFrames, accumulator.completedFrames.toFloat() / totalFrames))
                    }
                    finish(stream)
                    drain(stream, startFrame, totalFrames, accumulator, checkpoint, progress)
                } finally {
                    close(stream)
                }
            }
            if (accumulator.lines.isEmpty()) throw SpeechException(SpeechFailure.NO_SPEECH)
            progress(1f)
            accumulator.lines.toList()
        }
    }

    private suspend fun drain(
        stream: Long,
        offsetFrame: Long,
        totalFrames: Long,
        accumulator: TranscriptAccumulator,
        checkpoint: File,
        progress: (Float) -> Unit,
    ) {
        while (true) {
            currentCoroutineContext().ensureActive()
            val raw = next(stream) ?: break
            val piece = parsePiece(raw)
            val start = (offsetFrame + piece.startFrame).coerceIn(0L, totalFrames)
            val end = (offsetFrame + piece.endFrame).coerceIn(start, totalFrames)
            val position = (offsetFrame + piece.positionFrame).coerceIn(0L, totalFrames)
            accumulator.appendStreamed(DecodedSegment(start, end, piece.text), position)
            try {
                writeCheckpoint(checkpoint, accumulator.checkpoint())
            } catch (_: IOException) {
                throw SpeechException(SpeechFailure.STORAGE)
            }
            progress(position.toFloat() / totalFrames)
        }
    }

    private fun normalizedLanguage(language: String): String =
        normalizedSpeechLanguage(language) ?: throw SpeechException(SpeechFailure.UNSUPPORTED_LANGUAGE)

    private fun startStream(handle: Long, language: String): Long {
        val stream = try {
            nativeStart(handle, language, SPEECH_BEAM)
        } catch (_: LinkageError) {
            throw SpeechException(SpeechFailure.ENGINE)
        }
        if (stream == 0L) throw SpeechException(SpeechFailure.ENGINE)
        return stream
    }

    private fun push(stream: Long, samples: FloatArray) {
        val pushed = try {
            nativePush(stream, samples)
        } catch (_: LinkageError) {
            throw SpeechException(SpeechFailure.ENGINE)
        }
        if (!pushed) throw SpeechException(SpeechFailure.ENGINE)
    }

    private fun next(stream: Long): String? = try {
        nativeNext(stream)
    } catch (_: LinkageError) {
        throw SpeechException(SpeechFailure.ENGINE)
    }

    private fun finish(stream: Long) {
        try {
            nativeFinish(stream)
        } catch (_: LinkageError) {
            throw SpeechException(SpeechFailure.ENGINE)
        }
    }

    private fun close(stream: Long) {
        try {
            nativeClose(stream)
        } catch (_: LinkageError) {
            // Nothing else can release the stream without the library.
        }
    }

    private fun finalThreads(): Int {
        val maximum = Runtime.getRuntime().availableProcessors().coerceIn(1, 4)
        val power = appContext.getSystemService(PowerManager::class.java)
        val battery = appContext.getSystemService(BatteryManager::class.java)
        val thermal = power?.currentThermalStatus ?: PowerManager.THERMAL_STATUS_NONE
        val charging = battery?.isCharging ?: true
        val capacity = battery?.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY) ?: Int.MIN_VALUE
        val lowBattery = !charging && capacity in 0..20
        return if (thermal >= PowerManager.THERMAL_STATUS_MODERATE || lowBattery) {
            minOf(maximum, 2)
        } else {
            maximum
        }
    }
}
