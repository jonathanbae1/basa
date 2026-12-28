package dev.basa.android.meetings

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.basa.android.R
import dev.basa.android.ui.BasaIconButton
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

enum class PlaybackError { Unavailable, Failed }

data class Playback(
    val loaded: Boolean = false,
    val totalFrames: Long = 0L,
    val frame: Long = 0L,
    val playing: Boolean = false,
    val ended: Boolean = false,
    val error: PlaybackError? = null,
)

/**
 * Streams one local recording through AudioTrack. Position comes from played frames plus the seek base, never
 * bytes written. It has no background mode: focus loss, headphones leaving, the UI leaving and close() all pause.
 */
class MeetingPlayer(context: Context) {
    private val appContext = context.applicationContext
    private val _state = MutableStateFlow(Playback())
    val state: StateFlow<Playback> = _state.asStateFlow()
    private val mainHandler = Handler(Looper.getMainLooper())
    private val lock = Object()
    private var generation = 0L
    private var closed = false
    private var desiredPlaying = false
    private var seekRequested = false
    private var seekTarget = 0L
    private var worker: Thread? = null
    private var requestGeneration = 0L
    private var focusRequest: AudioFocusRequest? = null
    private var focusListener: AudioManager.OnAudioFocusChangeListener? = null
    private var noisyReceiver: BroadcastReceiver? = null
    private var receiverRegistered = false
    private var currentTotal = 0L

    fun open(file: File) {
        val generation: Long
        synchronized(lock) {
            closed = false
            desiredPlaying = false
            seekRequested = false
            generation = ++requestGeneration
            this.generation = generation
            worker = null
        }
        abandonFocus()
        unregisterNoisy()
        if (!file.exists() || file.length() < 2L) {
            _state.value = Playback(error = PlaybackError.Unavailable)
            return
        }
        _state.value = Playback(loaded = false)
        val thread = Thread({ runWorker(generation, file) }, "basa-meeting-player")
        synchronized(lock) {
            if (this.generation == generation) worker = thread
        }
        thread.start()
    }

    fun play() {
        synchronized(lock) {
            if (closed || worker == null) return
            if (desiredPlaying) return
            desiredPlaying = true
        }
        requestFocus()
        registerNoisy()
    }

    fun pause() {
        val wasPlaying: Boolean
        synchronized(lock) {
            wasPlaying = desiredPlaying
            desiredPlaying = false
        }
        if (wasPlaying) {
            abandonFocus()
            unregisterNoisy()
        }
    }

    fun seek(frame: Long) {
        synchronized(lock) {
            if (closed || worker == null) return
            seekTarget = if (frame < 0L) 0L else frame
            seekRequested = true
            if (currentTotal > 0L) seekTarget = min(seekTarget, currentTotal)
        }
    }

    fun close() {
        val thread: Thread?
        synchronized(lock) {
            closed = true
            desiredPlaying = false
            requestGeneration += 1
            generation = requestGeneration
            seekRequested = false
            thread = worker
            worker = null
            currentTotal = 0L
        }
        abandonFocus()
        unregisterNoisy()
        _state.value = Playback()
        if (thread != null && thread !== Thread.currentThread()) {
            // The worker stops its track and closes the file on its next loop; never block the caller.
            mainHandler.post { }
        }
    }

    private fun publish(generation: Long, snapshot: Playback) {
        mainHandler.post {
            val current = synchronized(lock) { this.generation == generation && !closed }
            if (current) {
                if (snapshot.loaded) synchronized(lock) { currentTotal = snapshot.totalFrames }
                _state.value = snapshot
            }
        }
    }

    private fun runWorker(generation: Long, file: File) {
        if (isStale(generation)) return
        var raf: RandomAccessFile? = null
        var track: AudioTrack? = null
        var totalFrames = 0L
        var sessionStartFrame = 0L
        var fileFrame = 0L
        var sessionHeadBase = 0
        var writtenInSession = 0L
        var playing = false
        var ended = false
        var trackPaused = true
        var lastPublishedMs = 0L
        var lastPublishedFrame = -1L
        var lastPublishedPlaying = false
        try {
            raf = RandomAccessFile(file, "r")
            totalFrames = (raf.length() / 2L).coerceAtLeast(0L)
            val minBuffer = AudioTrack.getMinBufferSize(
                16_000,
                AudioFormat.CHANNEL_OUT_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
            )
            if (minBuffer <= 0) throw IOException("Unsupported audio format")
            val chunkBytes = 1280 // 40 ms
            val bufferBytes = max(minBuffer, chunkBytes * 4)
            val attributes = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                .build()
            val format = AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(16_000)
                .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                .build()
            track = AudioTrack.Builder()
                .setAudioAttributes(attributes)
                .setAudioFormat(format)
                .setTransferMode(AudioTrack.MODE_STREAM)
                .setBufferSizeInBytes(bufferBytes)
                .build()
            if (track.state != AudioTrack.STATE_INITIALIZED) throw IOException("AudioTrack not initialized")
            publish(generation, Playback(loaded = true, totalFrames = totalFrames, frame = 0L))
            val bytes = ByteArray(chunkBytes)
            while (true) {
                var wantPlay = false
                var seek: Long? = null
                synchronized(lock) {
                    if (closed || this.generation != generation) return
                    wantPlay = desiredPlaying
                    if (seekRequested) {
                        seek = seekTarget
                        seekRequested = false
                    }
                }
                if (seek != null) {
                    if (!trackPaused) {
                        track.pause()
                        trackPaused = true
                    }
                    track.flush()
                    val target = seek.coerceIn(0L, totalFrames)
                    sessionStartFrame = target
                    fileFrame = target
                    writtenInSession = 0L
                    sessionHeadBase = track.playbackHeadPosition
                    playing = false
                    ended = target >= totalFrames
                    if (ended) {
                        synchronized(lock) { desiredPlaying = false }
                        wantPlay = false
                    }
                    val currentPlay = wantPlay && !ended
                    if (currentPlay) {
                        track.play()
                        trackPaused = false
                        playing = true
                    }
                    lastPublishedFrame = target
                    lastPublishedMs = System.currentTimeMillis()
                    lastPublishedPlaying = playing
                    publish(generation, Playback(true, totalFrames, target, playing, ended, null))
                    if (ended) continue
                }
                if (ended && wantPlay) {
                    // Replay from the start when the play button is tapped after the end.
                    synchronized(lock) {
                        seekTarget = 0L
                        seekRequested = true
                    }
                    continue
                }
                if (wantPlay != playing || (wantPlay && trackPaused) || (!wantPlay && !trackPaused)) {
                    if (wantPlay && !ended) {
                        if (trackPaused) {
                            track.play()
                            trackPaused = false
                        }
                        playing = true
                    } else {
                        if (!trackPaused) {
                            track.pause()
                            trackPaused = true
                        }
                        playing = false
                    }
                }
                if (playing && !ended) {
                    if (fileFrame < totalFrames) {
                        raf.seek(fileFrame * 2L)
                        val wantBytes = min(chunkBytes.toLong(), (totalFrames - fileFrame) * 2L).toInt()
                        val read = raf.read(bytes, 0, wantBytes)
                        if (read > 0) {
                            val frameCount = read / 2
                            val writeBytes = frameCount * 2
                            var offset = 0
                            var spins = 0
                            while (offset < writeBytes) {
                                if (isStale(generation)) return
                                val written = track.write(bytes, offset, writeBytes - offset, AudioTrack.WRITE_BLOCKING)
                                if (written < 0) throw IOException("AudioTrack write failed")
                                if (written == 0) {
                                    spins += 1
                                    if (spins > 200) throw IOException("AudioTrack stalled")
                                    Thread.sleep(2)
                                } else {
                                    spins = 0
                                    offset += written
                                }
                            }
                            fileFrame += frameCount
                            writtenInSession += frameCount
                        } else {
                            // Reached the file end.
                            fileFrame = totalFrames
                        }
                    }
                    val head = track.playbackHeadPosition
                    val relative = (head - sessionHeadBase).coerceAtLeast(0)
                    val position = (sessionStartFrame + relative).coerceIn(0L, totalFrames)
                    val now = System.currentTimeMillis()
                    if (playing != lastPublishedPlaying || (position != lastPublishedFrame && now - lastPublishedMs >= 100L)) {
                        lastPublishedFrame = position
                        lastPublishedMs = now
                        lastPublishedPlaying = playing
                        publish(generation, Playback(true, totalFrames, position, playing, false, null))
                    }
                    if (fileFrame >= totalFrames && relative >= writtenInSession) {
                        if (!trackPaused) {
                            track.pause()
                            trackPaused = true
                        }
                        playing = false
                        ended = true
                        synchronized(lock) { desiredPlaying = false }
                        abandonFocusOnMain()
                        unregisterNoisy()
                        lastPublishedFrame = totalFrames
                        lastPublishedPlaying = false
                        publish(generation, Playback(true, totalFrames, totalFrames, false, true, null))
                    }
                } else {
                    val head = track.playbackHeadPosition
                    val relative = (head - sessionHeadBase).coerceAtLeast(0)
                    val position = (sessionStartFrame + relative).coerceIn(0L, totalFrames)
                    val now = System.currentTimeMillis()
                    if (playing != lastPublishedPlaying || (position != lastPublishedFrame && now - lastPublishedMs >= 100L)) {
                        lastPublishedFrame = position
                        lastPublishedMs = now
                        lastPublishedPlaying = playing
                        publish(generation, Playback(true, totalFrames, position, playing, ended, null))
                    }
                    Thread.sleep(20L)
                }
            }
        } catch (_: IOException) {
            if (!isStale(generation)) publish(generation, Playback(false, 0L, 0L, false, false, PlaybackError.Failed))
        } catch (_: IllegalStateException) {
            if (!isStale(generation)) publish(generation, Playback(false, 0L, 0L, false, false, PlaybackError.Failed))
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        } finally {
            try {
                track?.pause()
            } catch (_: Exception) {
            }
            try {
                track?.flush()
            } catch (_: Exception) {
            }
            try {
                track?.release()
            } catch (_: Exception) {
            }
            try {
                raf?.close()
            } catch (_: Exception) {
            }
            synchronized(lock) {
                if (worker === Thread.currentThread()) worker = null
            }
        }
    }

    private fun isStale(generation: Long): Boolean = synchronized(lock) {
        closed || this.generation != generation
    }

    private fun requestFocus() {
        val run = Runnable {
            val manager = appContext.getSystemService(AudioManager::class.java) ?: return@Runnable
            val listener = AudioManager.OnAudioFocusChangeListener { change ->
                if (change == AudioManager.AUDIOFOCUS_LOSS ||
                    change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT ||
                    change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK
                ) {
                    pause()
                }
            }
            val attributes = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                .build()
            val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(attributes)
                .setOnAudioFocusChangeListener(listener, mainHandler)
                .setWillPauseWhenDucked(true)
                .build()
            focusListener = listener
            focusRequest = request
            try {
                manager.requestAudioFocus(request)
            } catch (_: SecurityException) {
            }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) run.run() else mainHandler.post(run)
    }

    private fun abandonFocus() {
        val run = Runnable {
            val request = focusRequest ?: return@Runnable
            focusRequest = null
            focusListener = null
            try {
                appContext.getSystemService(AudioManager::class.java)?.abandonAudioFocusRequest(request)
            } catch (_: Exception) {
            }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) run.run() else mainHandler.post(run)
    }

    private fun abandonFocusOnMain() {
        val run = Runnable {
            val request = focusRequest ?: return@Runnable
            focusRequest = null
            focusListener = null
            try {
                appContext.getSystemService(AudioManager::class.java)?.abandonAudioFocusRequest(request)
            } catch (_: Exception) {
            }
        }
        mainHandler.post(run)
    }

    private fun registerNoisy() {
        val run = Runnable {
            if (receiverRegistered) return@Runnable
            val receiver = noisyReceiver ?: object : BroadcastReceiver() {
                override fun onReceive(context: Context?, intent: Intent?) {
                    if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) pause()
                }
            }.also { noisyReceiver = it }
            try {
                ContextCompat.registerReceiver(
                    appContext,
                    receiver,
                    IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
                    ContextCompat.RECEIVER_NOT_EXPORTED,
                )
                receiverRegistered = true
            } catch (_: Exception) {
            }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) run.run() else mainHandler.post(run)
    }

    private fun unregisterNoisy() {
        val run = Runnable {
            val receiver = noisyReceiver ?: return@Runnable
            if (!receiverRegistered) return@Runnable
            receiverRegistered = false
            try {
                appContext.unregisterReceiver(receiver)
            } catch (_: Exception) {
            }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) run.run() else mainHandler.post(run)
    }
}

@Composable
fun PlaybackControls(player: MeetingPlayer, modifier: Modifier = Modifier) {
    val state by player.state.collectAsState()
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, player) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_STOP) player.pause()
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            player.pause()
        }
    }
    var scrubbing by remember(player, state.totalFrames) { mutableStateOf<Float?>(null) }
    val error = state.error
    when {
        error == PlaybackError.Unavailable -> {
            Text(
                text = stringResource(R.string.meetings_playback_unavailable),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = modifier,
            )
            return
        }
        error == PlaybackError.Failed -> {
            Text(
                text = stringResource(R.string.meetings_playback_failed),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.error,
                modifier = modifier,
            )
            return
        }
        !state.loaded -> {
            Column(modifier = modifier) {
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                Text(
                    text = stringResource(R.string.meetings_playback_loading),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
            return
        }
    }
    val total = state.totalFrames.coerceAtLeast(1L)
    val shownFrame = (scrubbing?.toLong() ?: state.frame).coerceIn(0L, state.totalFrames.coerceAtLeast(0L))
    val positionLabel = stringResource(R.string.meetings_playback_position)
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val icon = when {
            state.ended -> R.drawable.meetings_ic_replay
            state.playing -> R.drawable.meetings_ic_pause
            else -> R.drawable.meetings_ic_play
        }
        val label = stringResource(
            when {
                state.ended -> R.string.meetings_replay
                state.playing -> R.string.meetings_pause
                else -> R.string.meetings_play
            }
        )
        BasaIconButton(
            icon = ImageVector.vectorResource(icon),
            label = label,
            onClick = {
                when {
                    state.ended -> {
                        scrubbing = null
                        player.seek(0L)
                        player.play()
                    }
                    state.playing -> player.pause()
                    else -> player.play()
                }
            },
        )
        Column(modifier = Modifier.weight(1f)) {
            Slider(
                value = shownFrame.toFloat(),
                valueRange = 0f..total.toFloat(),
                onValueChange = { scrubbing = it },
                onValueChangeFinished = {
                    val target = scrubbing?.toLong()
                    scrubbing = null
                    if (target != null) player.seek(target)
                },
                modifier = Modifier.fillMaxWidth().semantics { contentDescription = positionLabel },
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = meetingClock(shownFrame),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = meetingClock(state.totalFrames),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}
