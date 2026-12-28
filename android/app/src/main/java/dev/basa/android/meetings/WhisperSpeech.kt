package dev.basa.android.meetings

import android.content.Context
import android.os.Build
import java.io.File
import java.io.IOException
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

private const val LIVE_THREADS = 2

private data class RawSegment(val t0: Long, val t1: Long, val text: String)

private external fun nativeLoad(path: String): Long

private external fun nativeFree(handle: Long)

private external fun nativeAbort(handle: Long)

private external fun nativeDecode(
    handle: Long,
    samples: FloatArray,
    threads: Int,
    language: String,
): Array<String>?

private external fun nativeLanguages(): Array<String>?

private object Engine {
    private val lock = Mutex()
    private val guard = Any()

    /** The arm64 build uses dot-product and fp16 vector kernels; refuse them on CPUs without those features. */
    private val cpuSupported: Boolean by lazy {
        if (Build.SUPPORTED_ABIS.firstOrNull() != "arm64-v8a") return@lazy false
        val features = try {
            File("/proc/cpuinfo").readLines()
                .filter { it.startsWith("Features") }
                .flatMap { it.substringAfter(':').trim().split(Regex("\\s+")) }
                .toSet()
        } catch (_: Throwable) {
            return@lazy false
        }
        features.contains("asimddp") && features.contains("asimdhp")
    }

    private fun requireCpu() {
        if (!cpuSupported) throw SpeechException(SpeechFailure.ENGINE)
    }

    @Volatile
    private var libraryLoaded = false

    @Volatile
    private var loadedLanguages: List<String>? = null

    private var handle = 0L

    private fun ensureLibrary() {
        if (libraryLoaded) return
        synchronized(guard) {
            if (libraryLoaded) return
            try {
                System.loadLibrary("basa_whisper")
                libraryLoaded = true
            } catch (_: LinkageError) {
                throw SpeechException(SpeechFailure.ENGINE)
            }
        }
    }

    fun languagesOrEmpty(): List<String> = try {
        languages()
    } catch (_: SpeechException) {
        // The engine is unavailable; callers show speech as unsupported and recording stays independent.
        emptyList()
    }

    fun languages(): List<String> {
        synchronized(guard) {
            requireCpu()
            ensureLibrary()
            loadedLanguages?.let { return it }
            val raw = try {
                nativeLanguages()
            } catch (_: LinkageError) {
                throw SpeechException(SpeechFailure.ENGINE)
            }
            val list = raw?.map { it.trim() }?.filter { it.isNotEmpty() } ?: throw SpeechException(SpeechFailure.ENGINE)
            loadedLanguages = list
            return list
        }
    }

    suspend fun load(file: File): Long = lock.withLock {
        if (handle != 0L) return@withLock handle
        requireCpu()
        ensureLibrary()
        if (!file.isFile) throw SpeechException(SpeechFailure.NOT_INSTALLED)
        val loaded = try {
            nativeLoad(file.absolutePath)
        } catch (_: LinkageError) {
            throw SpeechException(SpeechFailure.ENGINE)
        }
        if (loaded == 0L) throw SpeechException(SpeechFailure.ENGINE)
        handle = loaded
        loaded
    }

    suspend fun decode(handle: Long, samples: FloatArray, threads: Int, language: String): List<RawSegment>? =
        lock.withLock {
            if (handle == 0L || handle != this.handle) return@withLock null
            val items = try {
                nativeDecode(handle, samples, threads, language)
            } catch (_: LinkageError) {
                throw SpeechException(SpeechFailure.ENGINE)
            }
            items?.map { parseRawSegment(it) }
        }

    fun releaseBlocking() {
        runBlocking {
            lock.withLock {
                if (handle != 0L) {
                    val current = handle
                    handle = 0L
                    nativeFree(current)
                }
            }
        }
    }

    private fun parseRawSegment(item: String): RawSegment {
        val first = item.indexOf('\t')
        val second = if (first >= 0) item.indexOf('\t', first + 1) else -1
        if (first < 0 || second < 0) throw SpeechException(SpeechFailure.ENGINE)
        val t0 = item.substring(0, first).toLongOrNull() ?: throw SpeechException(SpeechFailure.ENGINE)
        val t1 = item.substring(first + 1, second).toLongOrNull() ?: throw SpeechException(SpeechFailure.ENGINE)
        return RawSegment(t0, t1, item.substring(second + 1))
    }
}

class WhisperSpeech(context: Context) : MeetingSpeech {
    private val assets = SpeechModel(context)

    override val languages: List<String> get() = Engine.languagesOrEmpty()

    override val model: StateFlow<ModelState> get() = assets.state

    init {
        assets.setReleaseListener { Engine.releaseBlocking() }
    }

    override suspend fun download() = assets.download()

    override suspend fun remove() = assets.remove()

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
            assets.withLease {
                val handle = Engine.load(assets.file)
                val segments = decode(handle, samples, LIVE_THREADS, code)
                joinPreview(segments)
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
        assets.withLease {
            val saved = readCheckpoint(checkpoint)
            val accumulator = TranscriptAccumulator.resume(saved, totalFrames, code, SPEECH_MODEL_ID)
            val handle = Engine.load(assets.file)
            val threads = Runtime.getRuntime().availableProcessors().coerceIn(1, 4)
            progress(accumulator.completedFrames.toFloat() / totalFrames)
            while (accumulator.completedFrames < totalFrames) {
                currentCoroutineContext().ensureActive()
                val coreStart = accumulator.completedFrames
                val window = try {
                    planNextWindow(file, totalFrames, coreStart)
                } catch (_: IOException) {
                    throw SpeechException(SpeechFailure.ENGINE)
                }
                val samples = try {
                    readPcmFloats(file, window.start, window.end)
                } catch (_: IOException) {
                    throw SpeechException(SpeechFailure.ENGINE)
                }
                val before = (window.coreStart - window.start).toInt().coerceAtLeast(0)
                val coreUntil = (before + (window.coreEnd - window.coreStart)).toInt().coerceAtMost(samples.size)
                if (coreUntil > before && isSilent(samples, before, coreUntil)) {
                    accumulator.complete(window.coreEnd)
                } else {
                    val decoded = decode(handle, samples, threads, code)
                    val segments = decoded.map { segment ->
                        absoluteSegment(window.start, segment.t0, segment.t1, totalFrames, segment.text)
                    }
                    accumulator.accept(window.start, window.coreStart, window.coreEnd, segments)
                    accumulator.complete(window.coreEnd)
                }
                try {
                    writeCheckpoint(checkpoint, accumulator.checkpoint())
                } catch (_: IOException) {
                    throw SpeechException(SpeechFailure.STORAGE)
                }
                progress(accumulator.completedFrames.toFloat() / totalFrames)
            }
            if (accumulator.lines.isEmpty()) throw SpeechException(SpeechFailure.NO_SPEECH)
            progress(1f)
            accumulator.lines.toList()
        }
    }

    private fun normalizedLanguage(language: String): String {
        val code = language.trim().lowercase(Locale.ROOT).substringBefore('-').substringBefore('_')
        val supported = Engine.languages()
        if (code.isEmpty() || code !in supported) throw SpeechException(SpeechFailure.UNSUPPORTED_LANGUAGE)
        return code
    }

    private suspend fun decode(handle: Long, samples: FloatArray, threads: Int, language: String): List<RawSegment> {
        val context = currentCoroutineContext()
        context.ensureActive()
        val abort = context[Job]?.invokeOnCompletion { cause -> if (cause != null) nativeAbort(handle) }
        try {
            context.ensureActive()
            val raw = Engine.decode(handle, samples, threads, language)
            context.ensureActive()
            if (raw == null) throw SpeechException(SpeechFailure.ENGINE)
            return raw
        } finally {
            abort?.dispose()
        }
    }

    private fun planNextWindow(file: File, totalFrames: Long, coreStart: Long): SpeechWindow {
        val before = if (coreStart == 0L) 0L else minOf(CONTEXT_FRAMES, coreStart)
        val remaining = totalFrames - coreStart
        if (remaining + before <= MAX_WINDOW_FRAMES) {
            return planSpeechWindow(totalFrames, coreStart) { _, _ -> 0.0 }
        }
        val low = coreStart + MIN_CORE_FRAMES
        val high = minOf(coreStart + MAX_CORE_FRAMES, totalFrames)
        val slice = readPcmFloats(file, low, high)
        return planSpeechWindow(totalFrames, coreStart) { from, to ->
            val start = (from - low).toInt().coerceIn(0, slice.size)
            val end = (to - low).toInt().coerceIn(start, slice.size)
            meanSquare(slice, start, end)
        }
    }

    private fun joinPreview(segments: List<RawSegment>): String {
        var text = ""
        for (segment in segments) {
            val phrase = trimSpeech(segment.text)
            if (phrase.isEmpty()) continue
            text = if (text.isEmpty()) phrase else joinPhrase(text, segment.text, phrase)
        }
        return text
    }
}
