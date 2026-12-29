package dev.basa.android.meetings

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.AudioRouting
import android.media.MediaRecorder
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

internal enum class Interrupt { Call, Silenced, Mute, RouteLost }

internal enum class GateMode { Idle, Starting, Running, PersonPaused, SystemPaused, Closed }

/**
 * Decides when samples may reach the file. Only the person's explicit resume, or a system pause that ends by
 * itself with agreement, a live permission and a verified room microphone, can open the gate again.
 */
internal class CaptureGate {
    var mode: GateMode = GateMode.Idle
        private set
    var agreed: Boolean = false
        private set
    var autoResume: Boolean = false
        private set
    var reason: CaptureReason? = null
        private set
    private val active = LinkedHashSet<Interrupt>()

    val writeOpen: Boolean get() = mode == GateMode.Running && agreed
    val draining: Boolean get() = mode == GateMode.SystemPaused

    fun begin(agreed: Boolean): Boolean {
        this.agreed = agreed
        active.clear()
        autoResume = false
        reason = null
        if (!agreed) {
            mode = GateMode.PersonPaused
            reason = CaptureReason.Agreement
            return false
        }
        mode = GateMode.Starting
        return true
    }

    /** Commits the hardware state observed while starting. The gate stays closed until this runs. */
    fun started(): Boolean {
        if (mode != GateMode.Starting) return false
        if (!agreed) {
            mode = GateMode.PersonPaused
            reason = CaptureReason.Agreement
            return false
        }
        if (active.isNotEmpty()) {
            mode = GateMode.SystemPaused
            autoResume = !active.contains(Interrupt.Mute) && !active.contains(Interrupt.RouteLost)
            reason = reasonFor(active)
            return false
        }
        mode = GateMode.Running
        autoResume = false
        reason = null
        return true
    }

    private fun reasonFor(kinds: Set<Interrupt>): CaptureReason = when {
        kinds.contains(Interrupt.Mute) -> CaptureReason.Mute
        kinds.contains(Interrupt.RouteLost) -> CaptureReason.RouteLost
        kinds.contains(Interrupt.Call) -> CaptureReason.Call
        else -> CaptureReason.Silenced
    }

    /** Returns true when the write gate just closed. Reagreeing never resumes. */
    fun agree(on: Boolean): Boolean {
        if (on) {
            agreed = true
            return false
        }
        agreed = false
        if (mode == GateMode.Starting) {
            mode = GateMode.PersonPaused
            autoResume = false
            reason = CaptureReason.Agreement
            return false
        }
        if (mode == GateMode.Running || mode == GateMode.SystemPaused) {
            mode = GateMode.PersonPaused
            autoResume = false
            reason = CaptureReason.Agreement
            return true
        }
        if (mode == GateMode.PersonPaused) reason = CaptureReason.Agreement
        return false
    }

    fun personPause(): Boolean {
        if (mode != GateMode.Running && mode != GateMode.SystemPaused) return false
        val wasOpen = writeOpen
        mode = GateMode.PersonPaused
        autoResume = false
        reason = null
        return wasOpen
    }

    /** Returns true when the write gate closed. Mute and route loss require a manual resume. */
    fun interrupt(kind: Interrupt): Boolean {
        if (mode == GateMode.Closed || mode == GateMode.Idle) return false
        active.add(kind)
        if (mode == GateMode.Starting) {
            autoResume = !active.contains(Interrupt.Mute) && !active.contains(Interrupt.RouteLost)
            reason = reasonFor(active)
            return false
        }
        if (mode == GateMode.PersonPaused) {
            if (kind == Interrupt.Mute) reason = CaptureReason.Mute
            else if (kind == Interrupt.RouteLost) reason = CaptureReason.RouteLost
            return false
        }
        val wasOpen = writeOpen
        if (kind == Interrupt.Mute || kind == Interrupt.RouteLost) {
            autoResume = false
        } else if (mode != GateMode.SystemPaused) {
            autoResume = true
        }
        mode = GateMode.SystemPaused
        reason = when {
            active.contains(Interrupt.Mute) -> CaptureReason.Mute
            active.contains(Interrupt.RouteLost) -> CaptureReason.RouteLost
            active.contains(Interrupt.Call) -> CaptureReason.Call
            else -> CaptureReason.Silenced
        }
        return wasOpen
    }

    /** An interruption ended. Returns true only if the gate re-opened by itself. */
    fun clear(kind: Interrupt, permission: Boolean, routeOk: Boolean): Boolean {
        active.remove(kind)
        if (mode == GateMode.Starting) {
            autoResume = active.isNotEmpty() && !active.contains(Interrupt.Mute) && !active.contains(Interrupt.RouteLost)
            reason = if (active.isEmpty()) null else reasonFor(active)
            return false
        }
        if (mode != GateMode.SystemPaused) return false
        if (!autoResume || !agreed || !permission || !routeOk) {
            if (active.contains(Interrupt.Mute)) reason = CaptureReason.Mute
            else if (active.contains(Interrupt.RouteLost)) reason = CaptureReason.RouteLost
            return false
        }
        if (active.isNotEmpty()) return false
        mode = GateMode.Running
        autoResume = false
        reason = null
        return true
    }

    /** The caller has verified permission, no call, no mute, no silencing and a built-in route. */
    fun manualResume(permission: Boolean, routeOk: Boolean): Boolean {
        if (mode != GateMode.PersonPaused && mode != GateMode.SystemPaused) return false
        if (!agreed || !permission || !routeOk) return false
        active.clear()
        autoResume = false
        reason = null
        mode = GateMode.Running
        return true
    }

    fun stop() {
        mode = GateMode.Closed
        autoResume = false
    }
}

/**
 * Continuous anti-aliased rational resampler from [inputRate] to [outputRate]. Filter history and phase carry
 * across buffers so no samples are lost at buffer boundaries; [reset] starts fresh on an input restart.
 */
internal class RationalResampler(inputRate: Int, outputRate: Int = 16_000) {
    private val step = inputRate.toDouble() / outputRate
    private val half = max(8, (step * 4).toInt())
    private val taps = half * 2 + 1
    private val phases = 256
    private val weights = Array(phases + 1) { DoubleArray(taps) }
    private val cutoff = 0.5 / step * 0.94
    private val historySize = half * 2
    private val history = DoubleArray(historySize)
    private var pos = historySize.toDouble()

    init {
        for (phase in 0..phases) {
            val frac = phase.toDouble() / phases
            var sum = 0.0
            for (k in 0 until taps) {
                val u = (k - half) - frac
                val value = weight(u)
                weights[phase][k] = value
                sum += value
            }
            if (sum != 0.0) for (k in 0 until taps) weights[phase][k] /= sum
        }
    }

    private fun weight(u: Double): Double {
        if (u <= -half || u >= half) return 0.0
        val r = u / half
        val window = 0.42 + 0.5 * cos(Math.PI * r) + 0.08 * cos(2.0 * Math.PI * r)
        val sinc = if (u == 0.0) 2.0 * cutoff else sin(2.0 * Math.PI * cutoff * u) / (Math.PI * u)
        return 2.0 * cutoff * sinc * window
    }

    fun reset() {
        history.fill(0.0)
        pos = historySize.toDouble()
    }

    fun process(input: ShortArray, count: Int): ShortArray {
        if (count <= 0) return ShortArray(0)
        val work = DoubleArray(historySize + count)
        for (i in 0 until historySize) work[i] = history[i]
        for (i in 0 until count) work[historySize + i] = input[i].toDouble()
        val capacity = (count / step).toInt() + 4
        val out = ShortArray(capacity)
        var outCount = 0
        var p = pos
        while (true) {
            val base = floor(p).toInt()
            if (base + half >= work.size) break
            val fracPosition = p - floor(p)
            val scaled = fracPosition * phases
            val phase = scaled.toInt().coerceIn(0, phases - 1)
            val blend = scaled - phase
            val low = weights[phase]
            val high = weights[phase + 1]
            var acc = 0.0
            for (k in 0 until taps) {
                val idx = base + k - half
                if (idx in 0 until work.size) {
                    acc += work[idx] * (low[k] * (1.0 - blend) + high[k] * blend)
                }
            }
            if (outCount < out.size) {
                out[outCount++] = acc.roundToInt().coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort()
            }
            p += step
        }
        for (i in 0 until historySize) history[i] = work[work.size - historySize + i]
        pos = p - (work.size - historySize)
        return out.copyOf(outCount)
    }
}

internal sealed interface CaptureEvent {
    data class Interrupted(val kind: Interrupt) : CaptureEvent
    data class Cleared(val kind: Interrupt, val permissionOk: Boolean, val routeOk: Boolean) : CaptureEvent
    data class Frames(val frames: Long, val silent: Boolean) : CaptureEvent
    data class Failure(val reason: CaptureReason) : CaptureEvent
}

internal data class InputStart(
    val started: Boolean,
    val reason: CaptureReason? = null,
    val initialKinds: Set<Interrupt> = emptySet(),
)

internal data class FinishResult(val frames: Long, val failure: CaptureReason?)

/** Bounded, preallocated ring buffer with one off-main writer. */
internal class PcmFileWriter(
    private val file: File,
    private val gate: CaptureGate,
    private val meter: MeetingMeter,
    private val onProgress: (frames: Long, silent: Boolean) -> Unit,
    private val onFailure: (CaptureReason) -> Unit,
) {
    private val lock = Object()
    private val capacity = 32_000 // two seconds at 16 kHz mono
    private val ring = ShortArray(capacity)
    private val chunk = ShortArray(maxChunk)
    private val bytes = ByteArray(maxChunk * 2)
    private var head = 0
    private var size = 0
    @Volatile var frames: Long = 0L
        private set
    @Volatile var silent: Boolean = false
        private set
    @Volatile private var stream: FileOutputStream? = null
    @Volatile private var channel: FileChannel? = null
    private var thread: Thread? = null
    private var stopping = false
    private var closed = false
    private var failure: CaptureReason? = null
    private var syncRequested = false
    private var lastSyncMs = 0L
    private var lastProgressSecond = -1L
    private var lastSilentSent = false
    private var zeroRun = 0L

    fun open(): CaptureReason? {
        return try {
            val parent = file.parentFile
            if (parent != null && !parent.exists() && !parent.mkdirs()) return CaptureReason.Storage
            if (file.exists()) return CaptureReason.Storage
            if (!file.createNewFile()) return CaptureReason.Storage
            val out = FileOutputStream(file, false)
            stream = out
            channel = out.channel
            lastSyncMs = System.currentTimeMillis()
            thread = Thread({ runWriter() }, "basa-meeting-writer").apply { start() }
            null
        } catch (_: IOException) {
            CaptureReason.Storage
        } catch (_: SecurityException) {
            CaptureReason.Storage
        }
    }

    /** Returns false only when the bounded queue is full: samples are never silently dropped. */
    /** Stops accepting new samples and drains every sample already queued. */
    fun beginDrain() {
        synchronized(lock) {
            if (stopping) return
            stopping = true
            lock.notifyAll()
        }
    }

    fun offer(samples: ShortArray, count: Int): Boolean {
        if (count <= 0) return true
        synchronized(lock) {
            if (failure != null || closed || stopping) return true
            if (!gate.writeOpen) return true
            if (size + count > capacity) return false
            if (count > capacity) return false
            var tail = (head + size) % capacity
            var offset = 0
            var remaining = count
            while (remaining > 0) {
                val part = min(remaining, capacity - tail)
                System.arraycopy(samples, offset, ring, tail, part)
                offset += part
                remaining -= part
                tail = (tail + part) % capacity
            }
            size += count
            lock.notifyAll()
        }
        return true
    }

    fun requestSync() {
        synchronized(lock) {
            syncRequested = true
            lock.notifyAll()
        }
    }

    fun stopAndClose(): FinishResult {
        synchronized(lock) {
            stopping = true
            lock.notifyAll()
        }
        val worker = thread
        if (worker != null) {
            try {
                worker.join(5000)
                if (worker.isAlive) {
                    try {
                        channel?.close()
                    } catch (_: IOException) {
                    }
                    worker.join(1000)
                }
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
        return FinishResult(frames, failure)
    }

    private fun runWriter() {
        try {
            while (true) {
                var toWrite = 0
                var shouldWrite = false
                var shouldSync = false
                var exit = false
                synchronized(lock) {
                    if (failure != null) {
                        exit = true
                    } else if (stopping) {
                        if (size == 0) {
                            exit = true
                        } else {
                            toWrite = extractLocked(min(size, maxChunk))
                            shouldWrite = true
                        }
                    } else if (!gate.writeOpen) {
                        if (gate.mode == GateMode.PersonPaused || gate.mode == GateMode.Closed || gate.mode == GateMode.Starting) {
                            // A pause, start or intentional finish keeps samples that were already read.
                            if (size > 0) {
                                toWrite = extractLocked(min(size, maxChunk))
                                shouldWrite = true
                            } else if (syncRequested) {
                                syncRequested = false
                                shouldSync = true
                            }
                        } else {
                            if (size > 0) {
                                discardLocked()
                                shouldSync = true
                            }
                            if (syncRequested) {
                                syncRequested = false
                                shouldSync = true
                            }
                        }
                    } else if (size > 0) {
                        toWrite = extractLocked(min(size, maxChunk))
                        shouldWrite = true
                    } else if (syncRequested) {
                        syncRequested = false
                        shouldSync = true
                    }
                    if (!exit && !shouldWrite && !shouldSync) {
                        try {
                            lock.wait(50)
                        } catch (_: InterruptedException) {
                            Thread.currentThread().interrupt()
                            exit = true
                        }
                    }
                }
                if (exit) break
                if (shouldSync) {
                    if (!syncFile()) break
                }
                if (shouldWrite) {
                    val stillOpen = synchronized(lock) {
                        stopping || gate.writeOpen ||
                            gate.mode == GateMode.PersonPaused ||
                            gate.mode == GateMode.Closed ||
                            gate.mode == GateMode.Starting
                    }
                    if (!stillOpen) continue
                    if (!writeChunk(toWrite)) break
                }
            }
        } finally {
            closeFile()
        }
    }

    private fun extractLocked(count: Int): Int {
        var offset = 0
        var remaining = count
        while (remaining > 0) {
            val part = min(remaining, capacity - head)
            System.arraycopy(ring, head, chunk, offset, part)
            offset += part
            remaining -= part
            head = (head + part) % capacity
        }
        size -= count
        return count
    }

    private fun discardLocked() {
        size = 0
        head = 0
    }

    private fun writeChunk(count: Int): Boolean {
        var index = 0
        for (i in 0 until count) {
            val sample = chunk[i].toInt()
            bytes[index++] = (sample and 0xFF).toByte()
            bytes[index++] = ((sample shr 8) and 0xFF).toByte()
        }
        val target = channel ?: return fail(CaptureReason.Storage)
        try {
            val buffer = ByteBuffer.wrap(bytes, 0, count * 2)
            var spins = 0
            while (buffer.hasRemaining()) {
                val written = target.write(buffer)
                if (written <= 0) {
                    spins += 1
                    if (spins > 100) throw IOException("Short write")
                    Thread.yield()
                } else {
                    spins = 0
                }
            }
        } catch (_: IOException) {
            return fail(CaptureReason.Storage)
        }
        frames += count
        meter.add(chunk, count)
        var quiet = true
        for (i in 0 until count) {
            if (chunk[i].toInt() != 0) {
                quiet = false
                break
            }
        }
        zeroRun = if (quiet) zeroRun + count else 0L
        val nowSilent = zeroRun >= 80_000L
        if (nowSilent != silent) {
            silent = nowSilent
            lastSilentSent = nowSilent
            onProgress(frames, silent)
        } else {
            val second = frames / 16_000L
            if (second != lastProgressSecond) {
                lastProgressSecond = second
                onProgress(frames, silent)
            }
        }
        val now = System.currentTimeMillis()
        if (now - lastSyncMs >= 2000L) {
            lastSyncMs = now
            if (!syncFile()) return false
        }
        return true
    }

    private fun syncFile(): Boolean {
        val target = channel ?: return failure == null
        return try {
            target.force(false)
            true
        } catch (_: IOException) {
            fail(CaptureReason.Storage)
        }
    }

    private fun fail(reason: CaptureReason): Boolean {
        val first = synchronized(lock) {
            if (failure == null) {
                failure = reason
                true
            } else {
                false
            }
        }
        if (first) onFailure(reason)
        return false
    }

    private fun closeFile() {
        val out = stream
        val target = channel
        stream = null
        channel = null
        try {
            target?.force(false)
        } catch (_: IOException) {
            synchronized(lock) { if (failure == null) failure = CaptureReason.Storage }
        }
        try {
            target?.close()
        } catch (_: IOException) {
        }
        try {
            out?.close()
        } catch (_: IOException) {
        }
        synchronized(lock) {
            closed = true
            if (failure == null && !stopping) failure = CaptureReason.Storage
        }
    }

    private companion object {
        const val maxChunk = 2048
    }
}

/** One AudioRecord session: verifies the built-in room microphone, observes interruptions and reads PCM. */
internal class PcmInput(
    private val context: Context,
    private val gate: CaptureGate,
    private val writer: PcmFileWriter,
    private val onEvent: (CaptureEvent) -> Unit,
    private val cancelled: () -> Boolean = { false },
) {
    private val manager: AudioManager? = context.getSystemService(AudioManager::class.java)
    private val lock = Any()
    private val interruptLock = Any()
    private val latched = LinkedHashSet<Interrupt>()
    @Volatile private var stopped = false
    private var record: AudioRecord? = null
    private var thread: Thread? = null
    private var sampleRate = 16_000
    private var resampler: RationalResampler? = null
    @Volatile private var silenced = false
    @Volatile private var routeOk = true
    @Volatile private var observing = false
    private val released = java.util.concurrent.atomic.AtomicBoolean(false)
    private var configCallback: AudioManager.AudioRecordingCallback? = null
    private var routingListener: AudioRouting.OnRoutingChangedListener? = null
    private var modeListener: AudioManager.OnModeChangedListener? = null
    private val mainHandler = Handler(Looper.getMainLooper())

    @SuppressLint("MissingPermission")
    fun start(): InputStart {
        if (cancelled()) return InputStart(false, CaptureReason.StartRejected)
        if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            return InputStart(false, CaptureReason.Permission)
        }
        val genre = AudioRecord.getMinBufferSize(16_000, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val minBuffer: Int
        when {
            genre > 0 -> {
                sampleRate = 16_000
                minBuffer = genre
                resampler = null
            }
            else -> {
                val fallback = AudioRecord.getMinBufferSize(44_100, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
                if (fallback <= 0) return InputStart(false, CaptureReason.Microphone)
                sampleRate = 44_100
                minBuffer = fallback
                resampler = RationalResampler(sampleRate, 16_000)
            }
        }
        val bufferBytes = max(minBuffer, sampleRate * 2 * 200 / 1000)
        if (cancelled()) return InputStart(false, CaptureReason.StartRejected)
        val built = try {
            AudioRecord.Builder()
                .setAudioSource(MediaRecorder.AudioSource.MIC)
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setSampleRate(sampleRate)
                        .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                        .build()
                )
                .setBufferSizeInBytes(bufferBytes)
                .build()
        } catch (_: Exception) {
            return InputStart(false, CaptureReason.Microphone)
        }
        if (built.state != AudioRecord.STATE_INITIALIZED) {
            built.release()
            return InputStart(false, CaptureReason.Microphone)
        }
        if (cancelled()) {
            built.release()
            return InputStart(false, CaptureReason.StartRejected)
        }
        val deviceManager = manager
        val builtin = deviceManager?.getDevices(AudioManager.GET_DEVICES_INPUTS)
            ?.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_MIC }
        if (builtin != null) built.setPreferredDevice(builtin)
        record = built
        routeOk = true
        val config = object : AudioManager.AudioRecordingCallback() {
            override fun onRecordingConfigChanged(configs: MutableList<AudioRecordingConfiguration>?) {
                val match = configs?.firstOrNull { it.clientAudioSessionId == built.audioSessionId } ?: return
                silenced = match.isClientSilenced
                val device = match.audioDevice
                if (device != null) routeOk = device.type == AudioDeviceInfo.TYPE_BUILTIN_MIC
                checkInterrupts()
            }
        }
        configCallback = config
        built.registerAudioRecordingCallback(context.mainExecutor, config)
        val routing = AudioRouting.OnRoutingChangedListener { router ->
            val device = router.routedDevice
            routeOk = device?.type == AudioDeviceInfo.TYPE_BUILTIN_MIC
            checkInterrupts()
        }
        routingListener = routing
        built.addOnRoutingChangedListener(routing, mainHandler)
        val mode = AudioManager.OnModeChangedListener { checkInterrupts() }
        modeListener = mode
        deviceManager?.addOnModeChangedListener(context.mainExecutor, mode)
        if (cancelled()) {
            releaseRecord(built)
            return InputStart(false, CaptureReason.StartRejected)
        }
        try {
            built.startRecording()
        } catch (_: SecurityException) {
            releaseRecord(built)
            return InputStart(false, CaptureReason.Permission)
        } catch (_: Exception) {
            releaseRecord(built)
            return InputStart(false, CaptureReason.Microphone)
        }
        if (cancelled()) {
            releaseRecord(built)
            return InputStart(false, CaptureReason.StartRejected)
        }
        if (built.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
            releaseRecord(built)
            return InputStart(false, CaptureReason.Microphone)
        }
        var route = built.routedDevice
        var tries = 0
        while (route == null && tries < 10 && !stopped) {
            tries += 1
            try {
                Thread.sleep(10L)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
                break
            }
            route = built.routedDevice
        }
        routeOk = route?.type == AudioDeviceInfo.TYPE_BUILTIN_MIC
        if (!routeOk) {
            releaseRecord(built)
            return InputStart(false, CaptureReason.Route)
        }
        val initial = initialInterrupt()
        synchronized(interruptLock) { latched.addAll(initial) }
        observing = true
        thread = Thread({ readLoop(built) }, "basa-meeting-reader").apply { start() }
        return InputStart(true, initialReason(initial), initial)
    }

    private fun initialInterrupt(): Set<Interrupt> {
        val result = LinkedHashSet<Interrupt>()
        val mode = manager?.mode ?: AudioManager.MODE_NORMAL
        if (mode == AudioManager.MODE_IN_CALL || mode == AudioManager.MODE_IN_COMMUNICATION) result.add(Interrupt.Call)
        if (silenced) result.add(Interrupt.Silenced)
        if (manager?.isMicrophoneMute == true) result.add(Interrupt.Mute)
        if (!routeOk) result.add(Interrupt.RouteLost)
        return result
    }

    private fun initialReason(kinds: Set<Interrupt>): CaptureReason? = when {
        kinds.contains(Interrupt.Mute) -> CaptureReason.Mute
        kinds.contains(Interrupt.RouteLost) -> CaptureReason.RouteLost
        kinds.contains(Interrupt.Call) -> CaptureReason.Call
        kinds.contains(Interrupt.Silenced) -> CaptureReason.Silenced
        else -> null
    }

    fun stop() {
        stopped = true
        observing = false
        val active = synchronized(lock) {
            val current = record
            record = null
            current
        }
        val worker = thread
        thread = null
        if (active != null) {
            try {
                active.stop()
            } catch (_: IllegalStateException) {
            }
        }
        if (worker != null && worker !== Thread.currentThread()) {
            try {
                worker.join(1000)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
        if (active != null) releaseRecord(active)
    }

    private fun readLoop(active: AudioRecord) {
        val readSamples = max(320, sampleRate / 50)
        val buffer = ShortArray(readSamples)
        var wasOpen = false
        try {
            while (!stopped) {
                checkInterrupts()
                val open = gate.writeOpen
                if (open && !wasOpen) resampler?.reset()
                wasOpen = open
                val count = try {
                    active.read(buffer, 0, readSamples, AudioRecord.READ_BLOCKING)
                } catch (_: IllegalStateException) {
                    if (stopped) break else -1
                }
                if (count < 0) {
                    if (!stopped) onEvent(CaptureEvent.Failure(CaptureReason.Dead))
                    break
                }
                if (count == 0) continue
                if (stopped) break
                if (active.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
                    if (!stopped) onEvent(CaptureEvent.Failure(CaptureReason.Dead))
                    break
                }
                if (gate.writeOpen) {
                    val resample = resampler
                    val accepted = if (resample != null) {
                        val out = resample.process(buffer, count)
                        writer.offer(out, out.size)
                    } else {
                        writer.offer(buffer, count)
                    }
                    if (!accepted) {
                        onEvent(CaptureEvent.Failure(CaptureReason.Saturated))
                        break
                    }
                }
            }
        } finally {
            val current = synchronized(lock) {
                if (record === active) record = null
                active
            }
            releaseRecord(current)
        }
    }

    private fun checkInterrupts() {
        if (!observing) return
        val mode = manager?.mode ?: AudioManager.MODE_NORMAL
        val call = mode == AudioManager.MODE_IN_CALL || mode == AudioManager.MODE_IN_COMMUNICATION
        val mute = manager?.isMicrophoneMute == true
        val silence = silenced
        val route = routeOk
        val permission = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        val now = LinkedHashSet<Interrupt>()
        if (call) now.add(Interrupt.Call)
        if (silence) now.add(Interrupt.Silenced)
        if (mute) now.add(Interrupt.Mute)
        if (!route) now.add(Interrupt.RouteLost)
        val closed: List<Interrupt>
        val opened: List<Interrupt>
        synchronized(interruptLock) {
            closed = latched.filter { it !in now }
            opened = now.filter { it !in latched }
            latched.clear()
            latched.addAll(now)
        }
        for (kind in opened) onEvent(CaptureEvent.Interrupted(kind))
        for (kind in closed) onEvent(CaptureEvent.Cleared(kind, permission, route && permission))
    }

    private fun releaseRecord(active: AudioRecord) {
        if (!released.compareAndSet(false, true)) return
        observing = false
        val config = configCallback
        val routing = routingListener
        val mode = modeListener
        configCallback = null
        routingListener = null
        modeListener = null
        if (config != null) try {
            active.unregisterAudioRecordingCallback(config)
        } catch (_: Exception) {
        }
        if (routing != null) try {
            active.removeOnRoutingChangedListener(routing)
        } catch (_: Exception) {
        }
        if (mode != null) try {
            manager?.removeOnModeChangedListener(mode)
        } catch (_: Exception) {
        }
        try {
            active.stop()
        } catch (_: Exception) {
        }
        try {
            active.release()
        } catch (_: Exception) {
        }
    }
}

/** Owns the audio file, input session and wake lock for one recording. */
internal class PcmCapture(
    private val context: Context,
    file: File,
    private val gate: CaptureGate,
    private val onEvent: (CaptureEvent) -> Unit,
    private val cancelled: () -> Boolean = { false },
) {
    val meter = MeetingMeter()
    private val writer = PcmFileWriter(
        file = file,
        gate = gate,
        meter = meter,
        onProgress = { frames, silent -> onEvent(CaptureEvent.Frames(frames, silent)) },
        onFailure = { reason -> onEvent(CaptureEvent.Failure(reason)) },
    )
    private val power: PowerManager? = context.getSystemService(PowerManager::class.java)
    private val mainHandler = Handler(Looper.getMainLooper())
    private var wakeLock: PowerManager.WakeLock? = null
    private var input: PcmInput? = null
    private var lastProgress = 0L
    private val renew = object : Runnable {
        override fun run() {
            val lock = wakeLock ?: return
            if (!lock.isHeld) return
            val now = writer.frames
            if (now > lastProgress) {
                lastProgress = now
                lock.acquire(10 * 60 * 1000L)
            }
            mainHandler.postDelayed(this, 5 * 60 * 1000L)
        }
    }

    val committedFrames: Long get() = writer.frames
    val silentInput: Boolean get() = writer.silent

    fun start(): InputStart {
        if (cancelled()) return InputStart(false, CaptureReason.StartRejected)
        val openFailure = writer.open()
        if (openFailure != null) return InputStart(false, openFailure)
        acquireWake()
        val session = PcmInput(context, gate, writer, onEvent, cancelled)
        val result = session.start()
        if (!result.started) {
            releaseWake()
            writer.stopAndClose()
            return result
        }
        input = session
        return result
    }

    fun stopInput() {
        input?.stop()
        input = null
    }

    fun resumeInput(): InputStart {
        stopInput()
        val session = PcmInput(context, gate, writer, onEvent, cancelled)
        val result = session.start()
        if (result.started) input = session
        return result
    }

    fun pauseSync() {
        writer.requestSync()
    }

    fun setActive(active: Boolean) {
        if (active) acquireWake() else releaseWake()
    }

    fun beginDrain() {
        writer.beginDrain()
    }

    fun finish(): FinishResult {
        stopInput()
        val result = writer.stopAndClose()
        releaseWake()
        return result
    }

    private fun acquireWake() {
        val manager = power ?: return
        val lock = wakeLock ?: manager.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Basa:meetingRecording").apply {
            setReferenceCounted(false)
            wakeLock = this
        }
        lastProgress = writer.frames
        lock.acquire(10 * 60 * 1000L)
        mainHandler.removeCallbacks(renew)
        mainHandler.postDelayed(renew, 5 * 60 * 1000L)
    }

    private fun releaseWake() {
        mainHandler.removeCallbacks(renew)
        val lock = wakeLock ?: return
        try {
            if (lock.isHeld) lock.release()
        } catch (_: Exception) {
        }
    }
}
