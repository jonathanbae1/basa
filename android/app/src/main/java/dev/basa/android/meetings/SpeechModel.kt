package dev.basa.android.meetings

import android.content.Context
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

internal const val MODEL_URL =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/f281eb45af861ab5e5297d23694b7d46e090c02c/ggml-small-q5_1.bin"
internal const val MODEL_SHA256 = "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb"
internal const val MODEL_BYTES = 190_085_487L
internal const val MODEL_HOST = "huggingface.co"
internal const val MODEL_FILE_NAME = "ggml-small-q5_1.bin"

private const val MAX_REDIRECTS = 5
private const val PROGRESS_STEP = 256 * 1024L
private const val COPY_BUFFER = 64 * 1024

private class SpeechAssets(val file: File, val part: File) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val ops = Mutex()
    private val guard = Any()

    private val _state = MutableStateFlow<ModelState>(ModelState.Checking)
    val state: StateFlow<ModelState> = _state.asStateFlow()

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
        ops.withLock {
            if (!verified) {
                withContext(Dispatchers.IO) {
                    verifyNow()
                    verified = true
                }
            }
            if (_state.value is ModelState.Ready) return
            val previous = _state.value
            val parent = file.absoluteFile.parentFile
            try {
                withContext(Dispatchers.IO) {
                    ensureActive()
                    if (parent == null || (!parent.isDirectory && !parent.mkdirs() && !parent.isDirectory)) {
                        throw SpeechException(SpeechFailure.STORAGE)
                    }
                    if (parent.usableSpace < MODEL_BYTES) throw SpeechException(SpeechFailure.STORAGE)
                    part.delete()
                    _state.value = ModelState.Downloading(0L, MODEL_BYTES)
                    val digest = MessageDigest.getInstance("SHA-256")
                    var written = 0L
                    var reported = 0L
                    var url = URL(MODEL_URL)
                    var redirects = 0
                    var connection: HttpURLConnection? = null
                    val cancel = currentCoroutineContext()[Job]?.invokeOnCompletion { cause ->
                        if (cause != null) runCatching { connection?.disconnect() }
                    }
                    try {
                        while (true) {
                            ensureActive()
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
                            if (declared >= 0L && declared != MODEL_BYTES) {
                                throw SpeechException(SpeechFailure.INVALID_FILE)
                            }
                            try {
                                FileOutputStream(part, false).use { out ->
                                    conn.inputStream.use { input ->
                                        val buffer = ByteArray(COPY_BUFFER)
                                        while (true) {
                                            ensureActive()
                                            val read = try {
                                                input.read(buffer)
                                            } catch (error: IOException) {
                                                ensureActive()
                                                throw SpeechException(SpeechFailure.NETWORK)
                                            }
                                            if (read < 0) break
                                            if (read == 0) continue
                                            written += read
                                            if (written > MODEL_BYTES) {
                                                throw SpeechException(SpeechFailure.INVALID_FILE)
                                            }
                                            digest.update(buffer, 0, read)
                                            try {
                                                out.write(buffer, 0, read)
                                            } catch (_: IOException) {
                                                throw SpeechException(SpeechFailure.STORAGE)
                                            }
                                            if (written - reported >= PROGRESS_STEP || written == MODEL_BYTES) {
                                                reported = written
                                                _state.value = ModelState.Downloading(written, MODEL_BYTES)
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
                                ensureActive()
                                throw SpeechException(SpeechFailure.STORAGE)
                            }
                            break
                        }
                        if (written != MODEL_BYTES) throw SpeechException(SpeechFailure.INVALID_FILE)
                        if (hex(digest.digest()) != MODEL_SHA256) throw SpeechException(SpeechFailure.INVALID_FILE)
                        try {
                            moveAtomically(part, file)
                        } catch (_: IOException) {
                            throw SpeechException(SpeechFailure.STORAGE)
                        }
                        _state.value = ModelState.Ready
                    } finally {
                        cancel?.dispose()
                        connection?.disconnect()
                    }
                }
            } catch (cancel: CancellationException) {
                part.delete()
                _state.value = previous
                throw cancel
            } catch (error: SpeechException) {
                part.delete()
                _state.value = ModelState.Failed(error.failure)
                throw error
            } catch (_: IOException) {
                part.delete()
                _state.value = ModelState.Failed(SpeechFailure.NETWORK)
                throw SpeechException(SpeechFailure.NETWORK)
            }
        }
    }

    suspend fun remove() {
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
                    if (file.exists() && !file.delete()) throw SpeechException(SpeechFailure.STORAGE)
                    part.delete()
                    verified = true
                    _state.value = ModelState.Absent
                    synchronized(guard) { releaseListener }?.invoke()
                }
            } finally {
                synchronized(guard) { removing = false }
            }
        }
    }

    private fun verifyNow() {
        _state.value = ModelState.Checking
        part.delete()
        if (!file.isFile) {
            _state.value = ModelState.Absent
            return
        }
        if (file.length() != MODEL_BYTES) {
            _state.value = ModelState.Failed(SpeechFailure.INVALID_FILE)
            return
        }
        _state.value = try {
            if (sha256(file) == MODEL_SHA256) ModelState.Ready else ModelState.Failed(SpeechFailure.INVALID_FILE)
        } catch (_: IOException) {
            ModelState.Failed(SpeechFailure.STORAGE)
        }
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

/** Owns the verified shared speech asset under the app's private no-backup storage, outside any vault. */
class SpeechModel(context: Context) {
    private val assets: SpeechAssets = shared(context.applicationContext)

    val state: StateFlow<ModelState> get() = assets.state
    val bytes: Long get() = MODEL_BYTES
    val host: String get() = MODEL_HOST

    internal val file: File get() = assets.file

    suspend fun refresh() = assets.refresh()
    suspend fun download() = assets.download()
    suspend fun remove() = assets.remove()

    internal suspend fun <T> withLease(block: suspend () -> T): T = assets.withLease(block)
    internal fun setReleaseListener(listener: () -> Unit) = assets.setReleaseListener(listener)

    companion object {
        const val BYTES: Long = MODEL_BYTES
        const val HOST: String = MODEL_HOST

        @Volatile
        private var sharedAssets: SpeechAssets? = null

        private fun shared(context: Context): SpeechAssets {
            sharedAssets?.let { return it }
            return synchronized(this) {
                sharedAssets ?: run {
                    val root = File(context.noBackupFilesDir, "speech")
                    SpeechAssets(File(root, MODEL_FILE_NAME), File(root, "$MODEL_FILE_NAME.part")).also {
                        sharedAssets = it
                    }
                }
            }
        }
    }
}
