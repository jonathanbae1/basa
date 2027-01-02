package dev.basa.android.meetings

import android.content.Context
import java.io.EOFException
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.nio.file.AtomicMoveNotSupportedException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.Locale
import java.util.zip.GZIPInputStream
import java.util.zip.ZipException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

internal const val MODEL_HOST = "huggingface.co"
internal const val MODEL_REVISION = "7a22af6ecb5b28aab96afb92be6b528b079a4d7d"
private const val MODEL_BASE_URL =
    "https://huggingface.co/TelegramMessenger/TinyASR/resolve/$MODEL_REVISION/models"

private const val MAX_REDIRECTS = 5
private const val PROGRESS_STEP = 256 * 1024L
private const val COPY_BUFFER = 64 * 1024

internal data class SpeechFile(
    val name: String,
    val url: String,
    val downloadName: String,
    val downloadBytes: Long,
    val downloadSha256: String,
    val unpackedName: String,
    val unpackedBytes: Long,
    val unpackedSha256: String,
)

private fun speechFile(downloadName: String, unpackedName: String, downloadBytes: Long, downloadSha256: String, unpackedBytes: Long, unpackedSha256: String) =
    SpeechFile(
        name = unpackedName,
        url = "$MODEL_BASE_URL/$downloadName",
        downloadName = downloadName,
        downloadBytes = downloadBytes,
        downloadSha256 = downloadSha256,
        unpackedName = unpackedName,
        unpackedBytes = unpackedBytes,
        unpackedSha256 = unpackedSha256,
    )

internal val SPEECH_VAD_FILE = speechFile(
    downloadName = "silero_vad.onnx.gz",
    unpackedName = "silero_vad.onnx",
    downloadBytes = 1_936_861L,
    downloadSha256 = "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
    unpackedBytes = 2_204_103L,
    unpackedSha256 = "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31",
)

internal val SPEECH_LANGUAGE_FILES: Map<String, SpeechFile> = mapOf(
    "ko" to speechFile(
        downloadName = "ko.tzf.gz",
        unpackedName = "ko.tzf",
        downloadBytes = 37_771_646L,
        downloadSha256 = "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0",
        unpackedBytes = 42_241_406L,
        unpackedSha256 = "e35c44fd5da9f41daed7a7a2f18ef5cf3c00946a828de698258a28dce367dc4b",
    ),
    "en" to speechFile(
        downloadName = "en-es-it-pt.tzf.gz",
        unpackedName = "en-es-it-pt.tzf",
        downloadBytes = 32_201_841L,
        downloadSha256 = "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20",
        unpackedBytes = 36_923_569L,
        unpackedSha256 = "93d31b5893148bc52012611ad0075fd84d1b51eee5b32bac8fca39fa1c8afdf3",
    ),
)

internal val SPEECH_LANGUAGES: List<String> = listOf("ko", "en")

internal fun normalizedSpeechLanguage(language: String): String? {
    val code = language.trim().lowercase(Locale.ROOT).substringBefore('-').substringBefore('_')
    return code.takeIf { it in SPEECH_LANGUAGES }
}

private class SpeechAssets(
    private val model: SpeechFile,
    private val vad: SpeechFile,
    private val root: File,
    private val downloadLock: Mutex,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val ops = Mutex()
    private val guard = Any()

    private val _state = MutableStateFlow<ModelState>(ModelState.Checking)
    val state: StateFlow<ModelState> = _state.asStateFlow()

    val modelFile = File(root, model.unpackedName)
    val vadFile = File(root, vad.unpackedName)

    private val modelGzPart = File(root, "${model.downloadName}.part")
    private val modelUnpackedPart = File(root, "${model.unpackedName}.part")
    private val vadGzPart = File(root, "${vad.downloadName}.part")
    private val vadUnpackedPart = File(root, "${vad.unpackedName}.part")

    private var leases = 0
    private var removing = false
    private var verified = false
    private var releaseListener: (() -> Unit)? = null

    init {
        scope.launch {
            ops.withLock {
                if (!verified) {
                    verifyNow()
                    verified = true
                }
            }
        }
    }

    fun setReleaseListener(listener: () -> Unit) {
        synchronized(guard) { releaseListener = listener }
    }

    suspend fun <T> withLease(block: suspend () -> T): T {
        state.first { it !is ModelState.Checking }
        val failure = synchronized(guard) {
            if (removing) {
                SpeechFailure.NOT_INSTALLED
            } else if (state.value is ModelState.Ready) {
                leases += 1
                null
            } else {
                SpeechFailure.NOT_INSTALLED
            }
        }
        if (failure != null) throw SpeechException(failure)
        try {
            return block()
        } finally {
            synchronized(guard) { leases -= 1 }
        }
    }

    suspend fun refresh() {
        ops.withLock {
            val leased = synchronized(guard) { leases > 0 || removing }
            if (!leased) {
                withContext(Dispatchers.IO) {
                    verifyNow()
                    verified = true
                }
            }
        }
    }

    suspend fun download() {
        downloadLock.withLock {
            ops.withLock {
                if (!verified) {
                    withContext(Dispatchers.IO) {
                        verifyNow()
                        verified = true
                    }
                }
                if (_state.value is ModelState.Ready) return
                val previous = _state.value
                val total = model.downloadBytes + vad.downloadBytes
                try {
                    withContext(Dispatchers.IO) {
                        currentCoroutineContext().ensureActive()
                        if (!root.isDirectory && !root.mkdirs() && !root.isDirectory) {
                            throw SpeechException(SpeechFailure.STORAGE)
                        }
                        val required = model.downloadBytes + model.unpackedBytes +
                            vad.downloadBytes + vad.unpackedBytes
                        if (root.usableSpace < required) throw SpeechException(SpeechFailure.STORAGE)
                        cleanupParts()
                        _state.value = ModelState.Downloading(0L, total)
                        downloadOne(model, modelGzPart, modelUnpackedPart, modelFile, 0L, total)
                        downloadOne(vad, vadGzPart, vadUnpackedPart, vadFile, model.downloadBytes, total)
                        _state.value = ModelState.Ready
                    }
                } catch (cancel: CancellationException) {
                    cleanupParts()
                    _state.value = previous
                    throw cancel
                } catch (error: SpeechException) {
                    cleanupParts()
                    _state.value = ModelState.Failed(error.failure)
                    throw error
                } catch (_: IOException) {
                    cleanupParts()
                    _state.value = ModelState.Failed(SpeechFailure.NETWORK)
                    throw SpeechException(SpeechFailure.NETWORK)
                }
            }
        }
    }

    private suspend fun downloadOne(
        spec: SpeechFile,
        gzPart: File,
        unpackedPart: File,
        target: File,
        baseBytes: Long,
        total: Long,
    ) {
        val digest = MessageDigest.getInstance("SHA-256")
        var written = 0L
        var reported = 0L
        var url = URL(spec.url)
        var redirects = 0
        var connection: HttpURLConnection? = null
        val cancel = currentCoroutineContext()[Job]?.invokeOnCompletion { cause ->
            if (cause != null) runCatching { connection?.disconnect() }
        }
        try {
            while (true) {
                currentCoroutineContext().ensureActive()
                val conn = (url.openConnection() as? HttpURLConnection)
                    ?: throw SpeechException(SpeechFailure.NETWORK)
                connection = conn
                conn.instanceFollowRedirects = false
                conn.connectTimeout = 15_000
                conn.readTimeout = 30_000
                conn.requestMethod = "GET"
                val code = conn.responseCode
                if (code in 300..399) {
                    val location = conn.getHeaderField("Location")
                        ?: throw SpeechException(SpeechFailure.NETWORK)
                    conn.disconnect()
                    connection = null
                    redirects += 1
                    if (redirects > MAX_REDIRECTS) throw SpeechException(SpeechFailure.NETWORK)
                    val next = URL(url, location)
                    if (!next.protocol.equals("https", ignoreCase = true)) {
                        throw SpeechException(SpeechFailure.NETWORK)
                    }
                    url = next
                    continue
                }
                if (code != HttpURLConnection.HTTP_OK) throw SpeechException(SpeechFailure.NETWORK)
                val declared = conn.contentLengthLong
                if (declared >= 0L && declared != spec.downloadBytes) {
                    throw SpeechException(SpeechFailure.INVALID_FILE)
                }
                try {
                    FileOutputStream(gzPart, false).use { out ->
                        conn.inputStream.use { input ->
                            val buffer = ByteArray(COPY_BUFFER)
                            while (true) {
                                currentCoroutineContext().ensureActive()
                                val read = try {
                                    input.read(buffer)
                                } catch (error: IOException) {
                                    currentCoroutineContext().ensureActive()
                                    throw SpeechException(SpeechFailure.NETWORK)
                                }
                                if (read < 0) break
                                if (read == 0) continue
                                written += read
                                if (written > spec.downloadBytes) {
                                    throw SpeechException(SpeechFailure.INVALID_FILE)
                                }
                                digest.update(buffer, 0, read)
                                try {
                                    out.write(buffer, 0, read)
                                } catch (_: IOException) {
                                    throw SpeechException(SpeechFailure.STORAGE)
                                }
                                if (written - reported >= PROGRESS_STEP || written == spec.downloadBytes) {
                                    reported = written
                                    _state.value = ModelState.Downloading(baseBytes + written, total)
                                }
                            }
                        }
                        try {
                            out.flush()
                            out.fd.sync()
                        } catch (_: IOException) {
                            throw SpeechException(SpeechFailure.STORAGE)
                        }
                    }
                } catch (error: IOException) {
                    currentCoroutineContext().ensureActive()
                    throw SpeechException(SpeechFailure.STORAGE)
                }
                break
            }
            if (written != spec.downloadBytes) throw SpeechException(SpeechFailure.INVALID_FILE)
            if (hex(digest.digest()) != spec.downloadSha256) throw SpeechException(SpeechFailure.INVALID_FILE)
            unpack(spec, gzPart, unpackedPart, target)
            gzPart.delete()
        } finally {
            cancel?.dispose()
            connection?.disconnect()
        }
    }

    private suspend fun unpack(spec: SpeechFile, gz: File, part: File, target: File) {
        val digest = MessageDigest.getInstance("SHA-256")
        var written = 0L
        try {
            GZIPInputStream(FileInputStream(gz)).use { input ->
                FileOutputStream(part, false).use { out ->
                    val buffer = ByteArray(COPY_BUFFER)
                    while (true) {
                        val read = try {
                            input.read(buffer)
                        } catch (_: IOException) {
                            throw SpeechException(SpeechFailure.INVALID_FILE)
                        }
                        if (read < 0) break
                        if (read == 0) continue
                        written += read
                        if (written > spec.unpackedBytes) throw SpeechException(SpeechFailure.INVALID_FILE)
                        digest.update(buffer, 0, read)
                        out.write(buffer, 0, read)
                    }
                    out.flush()
                    out.fd.sync()
                }
            }
        } catch (error: SpeechException) {
            part.delete()
            throw error
        } catch (_: EOFException) {
            part.delete()
            throw SpeechException(SpeechFailure.INVALID_FILE)
        } catch (_: ZipException) {
            part.delete()
            throw SpeechException(SpeechFailure.INVALID_FILE)
        } catch (_: IOException) {
            part.delete()
            throw SpeechException(SpeechFailure.STORAGE)
        }
        if (written != spec.unpackedBytes || hex(digest.digest()) != spec.unpackedSha256) {
            part.delete()
            throw SpeechException(SpeechFailure.INVALID_FILE)
        }
        try {
            moveAtomically(part, target)
        } catch (_: IOException) {
            part.delete()
            throw SpeechException(SpeechFailure.STORAGE)
        }
    }

    suspend fun remove() {
        downloadLock.withLock {
            ops.withLock {
                val blocked = synchronized(guard) {
                    if (leases > 0) {
                        true
                    } else {
                        removing = true
                        false
                    }
                }
                if (blocked) throw SpeechException(SpeechFailure.LEASED)
                try {
                    withContext(Dispatchers.IO) {
                        if (modelFile.exists() && !modelFile.delete()) {
                            throw SpeechException(SpeechFailure.STORAGE)
                        }
                        cleanupParts()
                        verified = true
                        _state.value = ModelState.Absent
                        synchronized(guard) { releaseListener }?.invoke()
                    }
                } finally {
                    synchronized(guard) { removing = false }
                }
            }
        }
    }

    private fun verifyNow() {
        _state.value = ModelState.Checking
        cleanupModelParts()
        if (!modelFile.isFile || !vadFile.isFile) {
            _state.value = ModelState.Absent
            return
        }
        if (modelFile.length() != model.unpackedBytes || vadFile.length() != vad.unpackedBytes) {
            _state.value = ModelState.Failed(SpeechFailure.INVALID_FILE)
            return
        }
        _state.value = try {
            if (sha256(modelFile) == model.unpackedSha256 && sha256(vadFile) == vad.unpackedSha256) {
                ModelState.Ready
            } else {
                ModelState.Failed(SpeechFailure.INVALID_FILE)
            }
        } catch (_: IOException) {
            ModelState.Failed(SpeechFailure.STORAGE)
        }
    }

    private fun cleanupModelParts() {
        modelGzPart.delete()
        modelUnpackedPart.delete()
    }

    /** The voice-detection parts are shared by every language, so only the holder of [downloadLock] removes them. */
    private fun cleanupParts() {
        cleanupModelParts()
        vadGzPart.delete()
        vadUnpackedPart.delete()
    }

    private fun sha256(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        FileInputStream(file).use { input ->
            val buffer = ByteArray(COPY_BUFFER)
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                digest.update(buffer, 0, read)
            }
        }
        return hex(digest.digest())
    }

    private fun moveAtomically(from: File, to: File) {
        try {
            Files.move(from.toPath(), to.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } catch (_: AtomicMoveNotSupportedException) {
            Files.move(from.toPath(), to.toPath(), StandardCopyOption.REPLACE_EXISTING)
        }
    }

    private fun hex(bytes: ByteArray): String = buildString(bytes.size * 2) {
        for (byte in bytes) {
            val value = byte.toInt() and 0xff
            append("0123456789abcdef"[value ushr 4])
            append("0123456789abcdef"[value and 0x0f])
        }
    }
}

/** Shares the per-language verified model files, the voice-detection file and their states across the process. */
private class SpeechCatalog(private val root: File) {
    private val downloadLock = Mutex()
    private val assets: Map<String, SpeechAssets> = SPEECH_LANGUAGES.associateWith { language ->
        SpeechAssets(
            model = SPEECH_LANGUAGE_FILES.getValue(language),
            vad = SPEECH_VAD_FILE,
            root = root,
            downloadLock = downloadLock,
        )
    }
    private val unsupported = MutableStateFlow<ModelState>(ModelState.Failed(SpeechFailure.UNSUPPORTED_LANGUAGE))

    val languages: List<String> = SPEECH_LANGUAGES

    val vadFile: File get() = File(root, SPEECH_VAD_FILE.unpackedName)

    fun asset(language: String): SpeechAssets? = normalizedSpeechLanguage(language)?.let { assets[it] }

    fun state(language: String): StateFlow<ModelState> =
        normalizedSpeechLanguage(language)?.let { assets.getValue(it).state } ?: unsupported.asStateFlow()

    fun bytes(language: String): Long {
        val code = normalizedSpeechLanguage(language) ?: return 0L
        val model = SPEECH_LANGUAGE_FILES.getValue(code)
        return model.downloadBytes + SPEECH_VAD_FILE.downloadBytes
    }

    suspend fun download(language: String) {
        val code = normalizedSpeechLanguage(language) ?: throw SpeechException(SpeechFailure.UNSUPPORTED_LANGUAGE)
        assets.getValue(code).download()
    }

    suspend fun remove(language: String) {
        val code = normalizedSpeechLanguage(language) ?: throw SpeechException(SpeechFailure.UNSUPPORTED_LANGUAGE)
        assets.getValue(code).remove()
        // The voice-detection file is shared; keep it while another language is installed.
        downloadLock.withLock {
            // A model still being checked counts: it may turn out to be installed.
            val anyReady = SPEECH_LANGUAGES.any { other ->
                assets.getValue(other).state.first { it !is ModelState.Checking } is ModelState.Ready
            }
            if (!anyReady && vadFile.exists() && !vadFile.delete()) {
                throw SpeechException(SpeechFailure.STORAGE)
            }
        }
    }

    suspend fun refresh() {
        for (asset in assets.values) asset.refresh()
    }

    companion object {
        @Volatile
        private var shared: SpeechCatalog? = null

        fun shared(context: Context): SpeechCatalog {
            shared?.let { return it }
            return synchronized(this) {
                shared ?: run {
                    val root = File(context.noBackupFilesDir, "speech")
                    SpeechCatalog(root).also { shared = it }
                }
            }
        }
    }
}

/** Owns the verified per-language speech models and voice-detection file under private no-backup storage. */
class SpeechModel(context: Context) {
    private val catalog: SpeechCatalog = SpeechCatalog.shared(context.applicationContext)

    val languages: List<String> get() = catalog.languages
    val host: String get() = MODEL_HOST

    fun state(language: String): StateFlow<ModelState> = catalog.state(language)
    fun bytes(language: String): Long = catalog.bytes(language)

    internal fun file(language: String): File {
        val code = normalizedSpeechLanguage(language) ?: throw SpeechException(SpeechFailure.UNSUPPORTED_LANGUAGE)
        return catalog.asset(code)?.modelFile ?: throw SpeechException(SpeechFailure.UNSUPPORTED_LANGUAGE)
    }

    internal fun vadFile(): File = catalog.vadFile

    suspend fun refresh() = catalog.refresh()
    suspend fun download(language: String) = catalog.download(language)
    suspend fun remove(language: String) = catalog.remove(language)

    internal suspend fun <T> withLease(language: String, block: suspend () -> T): T {
        val code = normalizedSpeechLanguage(language) ?: throw SpeechException(SpeechFailure.UNSUPPORTED_LANGUAGE)
        val asset = catalog.asset(code) ?: throw SpeechException(SpeechFailure.UNSUPPORTED_LANGUAGE)
        return asset.withLease(block)
    }

    internal fun setReleaseListener(language: String, listener: () -> Unit) {
        val code = normalizedSpeechLanguage(language) ?: return
        catalog.asset(code)?.setReleaseListener(listener)
    }

    companion object {
        const val HOST: String = MODEL_HOST
    }
}
