package dev.basa.android.meetings

import android.Manifest
import android.app.NotificationManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import androidx.core.content.ContextCompat
import dev.basa.android.R
import dev.basa.android.app.BasaApplication
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

enum class CapturePhase { Idle, Starting, Running, PersonPaused, SystemPaused, Finishing, Finished, Error }

enum class CaptureReason {
    Permission, StartRejected, Microphone, Route, Storage, Dead, Saturated, Agreement, Call, Silenced, Mute, RouteLost
}

data class CaptureState(
    val phase: CapturePhase = CapturePhase.Idle,
    val draft: Draft? = null,
    val frames: Long = 0L,
    val agreed: Boolean = false,
    val reason: CaptureReason? = null,
    val makeNote: Boolean = false,
    val token: Long = 0L,
    val silentInput: Boolean = false,
)

/** One process-wide recording: the state machine that outlives the activity and its service. */
object Recording {
    private val _state = MutableStateFlow(CaptureState())
    val state: StateFlow<CaptureState> = _state.asStateFlow()

    /** Live loudness of the written sound while a recording exists, for the waveform. */
    val meter: MeetingMeter?
        get() = currentSession?.capture?.meter

    private val mainHandler = Handler(Looper.getMainLooper())
    private val ioScope = CoroutineScope(SupervisorJob() + Dispatchers.IO.limitedParallelism(1))
    private val pendingAgreement = HashSet<String>()
    private var pendingStart: PendingStart? = null
    private var currentSession: Session? = null
    private var tokenCounter = System.currentTimeMillis()
    private var resumeGeneration = 0L
    private var alertGeneration = 0
    private var alertRunnable: Runnable? = null
    private var alertContext: Context? = null

    private class PendingStart(
        val token: Long,
        val draft: Draft,
        val workspaceId: String,
        val context: Context,
    )

    private class Session(
        val token: Long,
        val draft: Draft,
        val workspaceId: String,
        val store: MeetingStore,
        val gate: CaptureGate,
        val context: Context,
        val serviceStartId: Int,
    ) {
        @Volatile var capture: PcmCapture? = null
        @Volatile var cancelled = false
        var startingFailure: CaptureReason? = null
    }

    fun start(context: Context, draft: Draft) = onMain { doStart(context, draft) }

    fun agree(id: String, on: Boolean) = onMain { doAgree(id, on) }

    fun pause(id: String) = onMain { doPause(id) }

    fun resume(id: String) = onMain { doResume(id) }

    fun stop(id: String, makeNote: Boolean) = onMain { doStop(id, makeNote) }

    fun consume(id: String) = onMain { doConsume(id) }

    internal fun workspaceIdFor(token: Long): String? =
        pendingStart?.takeIf { it.token == token }?.workspaceId
            ?: currentSession?.takeIf { it.token == token }?.workspaceId

    private fun onMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else mainHandler.post(block)
    }

    private fun nextToken(): Long {
        tokenCounter = maxOf(tokenCounter + 1L, System.currentTimeMillis())
        return tokenCounter
    }

    private fun publish(state: CaptureState) {
        _state.value = state
    }

    private fun doStart(context: Context, draft: Draft) {
        if (_state.value.phase != CapturePhase.Idle) return
        val token = nextToken()
        val app = context.applicationContext
        if (!pendingAgreement.remove(draft.id)) {
            publishErrorOnly(draft, CaptureReason.Agreement, token)
            return
        }
        if (app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            publishErrorOnly(draft, CaptureReason.Permission, token)
            return
        }
        val workspaceId = (app as? BasaApplication)?.workspace?.workspaceId
        if (workspaceId == null) {
            publishErrorOnly(draft, CaptureReason.StartRejected, token)
            return
        }
        val request = PendingStart(token, draft, workspaceId, app)
        pendingStart = request
        publish(
            CaptureState(
                phase = CapturePhase.Starting,
                draft = draft,
                frames = 0L,
                agreed = true,
                reason = null,
                makeNote = false,
                token = token,
                silentInput = false,
            )
        )
        try {
            ContextCompat.startForegroundService(app, RecorderService.startIntent(app, token))
        } catch (_: SecurityException) {
            if (pendingStart === request) pendingStart = null
            publishErrorOnly(draft, CaptureReason.StartRejected, token)
        } catch (_: IllegalStateException) {
            if (pendingStart === request) pendingStart = null
            publishErrorOnly(draft, CaptureReason.StartRejected, token)
        }
    }

    private fun publishErrorOnly(draft: Draft, reason: CaptureReason, token: Long) {
        publish(
            CaptureState(
                phase = CapturePhase.Error,
                draft = draft,
                frames = 0L,
                agreed = false,
                reason = reason,
                makeNote = false,
                token = token,
                silentInput = false,
            )
        )
    }

    internal fun onServiceStart(service: RecorderService, token: Long, startId: Int) {
        onMain {
            val request = pendingStart
            val current = _state.value
            if (request == null || request.token != token || current.phase != CapturePhase.Starting || current.token != token) {
                val session = currentSession
                if (session != null && session.token == current.token && current.token == token) {
                    // Duplicate delivery of this recording's own start: keep the notification and go on.
                    service.updateOngoing(current, session.workspaceId)
                } else if (currentSession != null && current.token != token) {
                    // Stale start from an older recording while a newer one is active: leave the new one alone.
                    service.updateOngoing(current, currentSession!!.workspaceId)
                } else {
                    service.stopStale(startId)
                }
                return@onMain
            }
            pendingStart = null
            val store = MeetingStore(request.context, request.draft.vaultKey)
            val gate = CaptureGate()
            val session = Session(token, request.draft, request.workspaceId, store, gate, request.context, startId)
            currentSession = session
            ioScope.launch {
                if (session.cancelled) {
                    cancelStarted(session, capture = null)
                    return@launch
                }
                try {
                    store.saveNow(request.draft)
                } catch (_: Throwable) {
                    if (session.cancelled) cancelStarted(session, capture = null)
                    else onMain { handleStartFailure(session, CaptureReason.Storage) }
                    return@launch
                }
                if (session.cancelled) {
                    cancelStarted(session, capture = null)
                    return@launch
                }
                gate.begin(true)
                if (session.cancelled) {
                    cancelStarted(session, capture = null)
                    return@launch
                }
                val capture = PcmCapture(
                    request.context,
                    store.audio(request.draft.id),
                    gate,
                    { event -> onMain { handleEvent(session, event) } },
                    { session.cancelled },
                )
                session.capture = capture
                val result = try {
                    capture.start()
                } catch (_: Throwable) {
                    InputStart(false, CaptureReason.StartRejected)
                }
                if (session.cancelled) {
                    cancelStarted(session, capture)
                    return@launch
                }
                if (!result.started) {
                    var finalReason = result.reason ?: CaptureReason.Storage
                    try {
                        capture.finish()
                    } catch (_: Throwable) {
                        finalReason = CaptureReason.Storage
                    }
                    try {
                        store.delete(request.draft.id)
                    } catch (_: Throwable) {
                        finalReason = CaptureReason.Storage
                    }
                    onMain { handleStartFailure(session, finalReason) }
                } else {
                    onMain { handleStarted(session, capture, result) }
                }
            }
        }
    }

    internal fun onServiceStartFailed(service: RecorderService, token: Long, reason: CaptureReason, startId: Int) {
        onMain {
            val request = pendingStart
            if (request != null && request.token == token) {
                pendingStart = null
                val current = _state.value
                if (current.token == token && current.phase == CapturePhase.Starting && current.draft != null) {
                    publishErrorOnly(current.draft, reason, token)
                }
            }
            service.stopSelf(startId)
        }
    }

    internal fun onServiceCommand(service: RecorderService, command: RecorderService.Command, token: Long) {
        onMain {
            val current = _state.value
            val session = currentSession
            if (session == null || session.token != token || current.token != token || current.draft == null) {
                if (currentSession == null) service.stopIdle()
                return@onMain
            }
            when (command) {
                RecorderService.Command.Pause -> {
                    if (current.phase == CapturePhase.Running || current.phase == CapturePhase.SystemPaused) doPause(current.draft.id)
                }
                RecorderService.Command.StopKeep -> {
                    if (current.phase == CapturePhase.Starting) {
                        session.cancelled = true
                    } else if (current.phase == CapturePhase.Running ||
                        current.phase == CapturePhase.PersonPaused ||
                        current.phase == CapturePhase.SystemPaused
                    ) {
                        beginFinish(session, makeNote = false, failureReason = null, stoppedAlert = false)
                    }
                }
            }
        }
    }

    internal fun onServiceDestroyed(service: RecorderService) {
        onMain {
            val session = currentSession ?: return@onMain
            if (session.serviceStartId == 0) return@onMain
            val current = _state.value
            if (session.token != current.token) return@onMain
            if (current.phase == CapturePhase.Finishing || current.phase == CapturePhase.Finished || current.phase == CapturePhase.Error) return@onMain
            beginFinish(session, makeNote = false, failureReason = null, stoppedAlert = false)
        }
    }

    private fun handleStartFailure(session: Session, reason: CaptureReason) {
        if (currentSession !== session) return
        val current = _state.value
        if (current.token != session.token) return
        currentSession = null
        session.capture = null
        cancelPausedAlert()
        publish(
            CaptureState(
                phase = CapturePhase.Error,
                draft = session.draft,
                frames = 0L,
                agreed = false,
                reason = reason,
                makeNote = false,
                token = session.token,
                silentInput = false,
            )
        )
        RecorderService.current?.finishFromRecording()
    }

    /** Finishes capture and removes metadata for a start cancelled before Running was published. */
    private suspend fun cancelStarted(session: Session, capture: PcmCapture?) {
        val result = try {
            capture?.finish() ?: FinishResult(0L, null)
        } catch (_: Throwable) {
            FinishResult(capture?.committedFrames ?: 0L, CaptureReason.Storage)
        }
        val finalFrames = result.frames
        var reason = result.failure
        val draft = session.draft.copy(frames = finalFrames)
        if (finalFrames == 0L) {
            try {
                session.store.delete(draft.id)
            } catch (_: Throwable) {
                if (reason == null) reason = CaptureReason.Storage
            }
        } else {
            try {
                session.store.saveNow(draft)
            } catch (_: Throwable) {
                if (reason == null) reason = CaptureReason.Storage
            }
        }
        onMain {
            if (currentSession !== session) return@onMain
            currentSession = null
            session.capture = null
            session.gate.stop()
            cancelPausedAlert()
            publish(
                CaptureState(
                    phase = if (reason != null) CapturePhase.Error else CapturePhase.Finished,
                    draft = draft,
                    frames = finalFrames,
                    agreed = false,
                    reason = reason,
                    makeNote = false,
                    token = session.token,
                    silentInput = false,
                )
            )
            RecorderService.current?.finishFromRecording()
            if (reason != null) showStoppedAlert(session)
        }
    }

    private fun handleStarted(session: Session, capture: PcmCapture, result: InputStart) {
        val current = _state.value
        if (session.cancelled) {
            ioScope.launch { cancelStarted(session, capture) }
            return
        }
        if (currentSession !== session || current.token != session.token || current.phase != CapturePhase.Starting) {
            ioScope.launch {
                try {
                    capture.finish()
                } catch (_: Throwable) {
                }
                try {
                    session.store.delete(session.draft.id)
                } catch (_: Throwable) {
                }
            }
            return
        }
        val failure = session.startingFailure
        if (failure != null) {
            beginFinish(session, makeNote = false, failureReason = failure, stoppedAlert = true)
            return
        }
        for (kind in result.initialKinds) session.gate.interrupt(kind)
        val frames = capture.committedFrames
        if (session.gate.started()) {
            cancelPausedAlert()
            publish(
                CaptureState(
                    phase = CapturePhase.Running,
                    draft = session.draft,
                    frames = frames,
                    agreed = true,
                    reason = null,
                    makeNote = false,
                    token = session.token,
                    silentInput = capture.silentInput,
                )
            )
            capture.setActive(true)
            RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
        } else {
            publish(
                CaptureState(
                    phase = CapturePhase.SystemPaused,
                    draft = session.draft,
                    frames = frames,
                    agreed = true,
                    reason = session.gate.reason ?: CaptureReason.Silenced,
                    makeNote = false,
                    token = session.token,
                    silentInput = capture.silentInput,
                )
            )
            capture.setActive(false)
            RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
            schedulePausedAlert(session)
        }
    }

    private fun handleEvent(session: Session, event: CaptureEvent) {
        if (currentSession !== session) return
        val current = _state.value
        if (current.token != session.token) return
        val capture = session.capture ?: return
        if (current.phase == CapturePhase.Starting) {
            when (event) {
                is CaptureEvent.Frames -> Unit
                is CaptureEvent.Interrupted -> session.gate.interrupt(event.kind)
                is CaptureEvent.Cleared -> session.gate.clear(event.kind, event.permissionOk, event.routeOk)
                is CaptureEvent.Failure -> if (session.startingFailure == null) session.startingFailure = event.reason
            }
            return
        }
        when (event) {
            is CaptureEvent.Frames -> {
                if (current.phase == CapturePhase.Running ||
                    (current.phase == CapturePhase.PersonPaused && event.frames >= current.frames)
                ) {
                    if (current.frames != event.frames || current.silentInput != event.silent) {
                        publish(current.copy(frames = event.frames, silentInput = event.silent))
                    }
                } else if (current.silentInput != event.silent) {
                    publish(current.copy(silentInput = event.silent))
                }
            }
            is CaptureEvent.Interrupted -> {
                when (current.phase) {
                    CapturePhase.Running, CapturePhase.SystemPaused, CapturePhase.PersonPaused -> {
                        session.gate.interrupt(event.kind)
                        val frames = maxOf(current.frames, capture.committedFrames)
                        if (current.phase == CapturePhase.PersonPaused) {
                            val reason = if (session.gate.reason == CaptureReason.Mute || session.gate.reason == CaptureReason.RouteLost) {
                                session.gate.reason
                            } else {
                                current.reason
                            }
                            if (reason != current.reason) publish(current.copy(reason = reason))
                        } else {
                            val wasRunning = current.phase == CapturePhase.Running
                            publish(
                                current.copy(
                                    phase = CapturePhase.SystemPaused,
                                    frames = frames,
                                    reason = session.gate.reason,
                                    silentInput = capture.silentInput,
                                )
                            )
                            capture.setActive(false)
                            capture.pauseSync()
                            RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
                            if (wasRunning) schedulePausedAlert(session)
                        }
                    }
                    else -> Unit
                }
            }
            is CaptureEvent.Cleared -> {
                when (current.phase) {
                    CapturePhase.SystemPaused -> {
                        val resumed = session.gate.clear(event.kind, event.permissionOk, event.routeOk)
                        if (resumed) {
                            cancelPausedAlert()
                            publish(
                                current.copy(
                                    phase = CapturePhase.Running,
                                    frames = capture.committedFrames,
                                    reason = null,
                                    agreed = true,
                                    silentInput = capture.silentInput,
                                )
                            )
                            capture.setActive(true)
                            RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
                        } else {
                            val reason = session.gate.reason
                            if (reason != current.reason) publish(current.copy(reason = reason))
                        }
                    }
                    CapturePhase.PersonPaused -> {
                        session.gate.clear(event.kind, event.permissionOk, event.routeOk)
                    }
                    else -> Unit
                }
            }
            is CaptureEvent.Failure -> {
                if (current.phase == CapturePhase.Running ||
                    current.phase == CapturePhase.PersonPaused ||
                    current.phase == CapturePhase.SystemPaused
                ) {
                    beginFinish(session, makeNote = false, failureReason = event.reason, stoppedAlert = true)
                }
            }
        }
    }

    private fun beginFinish(
        session: Session,
        makeNote: Boolean,
        failureReason: CaptureReason?,
        stoppedAlert: Boolean,
    ) {
        if (currentSession !== session) return
        val current = _state.value
        if (current.token != session.token) return
        if (current.phase == CapturePhase.Finishing || current.phase == CapturePhase.Finished || current.phase == CapturePhase.Error) return
        resumeGeneration += 1
        cancelPausedAlert()
        val capture = session.capture
        capture?.beginDrain()
        session.gate.stop()
        capture?.pauseSync()
        val startFrames = maxOf(current.frames, capture?.committedFrames ?: current.frames)
        publish(
            current.copy(
                phase = CapturePhase.Finishing,
                frames = startFrames,
                reason = failureReason,
                makeNote = makeNote,
            )
        )
        ioScope.launch {
            val result = try {
                capture?.finish() ?: FinishResult(startFrames, failureReason)
            } catch (_: Throwable) {
                FinishResult(capture?.committedFrames ?: startFrames, failureReason ?: CaptureReason.Storage)
            }
            val finalFrames = result.frames
            var reason = failureReason ?: result.failure
            val draft = session.draft.copy(frames = finalFrames)
            if (finalFrames == 0L) {
                try {
                    session.store.delete(draft.id)
                } catch (_: Throwable) {
                    if (reason == null) reason = CaptureReason.Storage
                }
            } else {
                try {
                    session.store.saveNow(draft)
                } catch (_: Throwable) {
                    if (reason == null) reason = CaptureReason.Storage
                }
            }
            onMain {
                if (currentSession !== session) return@onMain
                currentSession = null
                session.capture = null
                session.gate.stop()
                val terminalMakeNote = if (finalFrames == 0L) false else makeNote
                if (reason != null) {
                    publish(
                        CaptureState(
                            phase = CapturePhase.Error,
                            draft = draft,
                            frames = finalFrames,
                            agreed = false,
                            reason = reason,
                            makeNote = terminalMakeNote,
                            token = session.token,
                            silentInput = false,
                        )
                    )
                } else {
                    publish(
                        CaptureState(
                            phase = CapturePhase.Finished,
                            draft = draft,
                            frames = finalFrames,
                            agreed = false,
                            reason = null,
                            makeNote = terminalMakeNote,
                            token = session.token,
                            silentInput = false,
                        )
                    )
                }
                RecorderService.current?.finishFromRecording()
                if (reason != null) showStoppedAlert(session)
            }
        }
    }

    private fun doAgree(id: String, on: Boolean) {
        if (id.isEmpty()) return
        val current = _state.value
        val session = currentSession
        val active = session != null &&
            current.token == session.token &&
            current.draft?.id == id &&
            (current.phase == CapturePhase.Starting ||
                current.phase == CapturePhase.Running ||
                current.phase == CapturePhase.PersonPaused ||
                current.phase == CapturePhase.SystemPaused)
        if (!active) {
            if (on) pendingAgreement.add(id) else pendingAgreement.remove(id)
            return
        }
        session!!
        if (on) {
            session.gate.agree(true)
            if (!current.agreed) publish(current.copy(agreed = true))
            return
        }
        if (current.phase == CapturePhase.Starting) {
            pendingStart = null
            session.cancelled = true
            currentSession = null
            resumeGeneration += 1
            session.gate.stop()
            cancelPausedAlert()
            publishErrorOnly(current.draft!!, CaptureReason.Agreement, current.token)
            RecorderService.current?.finishFromRecording()
            return
        }
        resumeGeneration += 1
        val closed = session.gate.agree(false)
        cancelPausedAlert()
        val capture = session.capture
        val frames = maxOf(current.frames, capture?.committedFrames ?: 0L)
        publish(
            current.copy(
                phase = CapturePhase.PersonPaused,
                frames = frames,
                agreed = false,
                reason = CaptureReason.Agreement,
                makeNote = false,
                silentInput = capture?.silentInput ?: current.silentInput,
            )
        )
        if (closed || current.phase != CapturePhase.PersonPaused) {
            ioScope.launch {
                capture?.stopInput()
                capture?.pauseSync()
                capture?.setActive(false)
            }
        }
        RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
    }

    private fun doPause(id: String) {
        val current = _state.value
        val session = currentSession ?: return
        if (current.token != session.token || current.draft?.id != id) return
        if (current.phase != CapturePhase.Running && current.phase != CapturePhase.SystemPaused) return
        resumeGeneration += 1
        session.gate.personPause()
        cancelPausedAlert()
        val capture = session.capture
        val frames = maxOf(current.frames, capture?.committedFrames ?: 0L)
        publish(
            current.copy(
                phase = CapturePhase.PersonPaused,
                frames = frames,
                reason = null,
                makeNote = false,
                silentInput = capture?.silentInput ?: current.silentInput,
            )
        )
        ioScope.launch {
            capture?.stopInput()
            capture?.pauseSync()
            capture?.setActive(false)
        }
        RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
    }

    private fun doResume(id: String) {
        val session = currentSession ?: return
        val current = _state.value
        if (current.token != session.token || current.draft?.id != id) return
        if (current.phase != CapturePhase.PersonPaused && current.phase != CapturePhase.SystemPaused) return
        val context = session.context
        if (!current.agreed || context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            publish(current.copy(reason = CaptureReason.Permission))
            return
        }
        val capture = session.capture ?: return
        val generation = ++resumeGeneration
        val beforePhase = current.phase
        val beforeReason = current.reason
        ioScope.launch {
            val result = try {
                capture.resumeInput()
            } catch (_: Throwable) {
                InputStart(false, CaptureReason.Microphone)
            }
            onMain {
                if (currentSession !== session || _state.value.token != session.token) {
                    capture.stopInput()
                    return@onMain
                }
                val latest = _state.value
                if (generation != resumeGeneration) {
                    // A pause, agreement change, stop or newer resume already took over the input.
                    if (latest.phase != CapturePhase.Running &&
                        latest.phase != CapturePhase.PersonPaused &&
                        latest.phase != CapturePhase.SystemPaused
                    ) {
                        capture.stopInput()
                    }
                    return@onMain
                }
                if (latest.phase != CapturePhase.PersonPaused && latest.phase != CapturePhase.SystemPaused) {
                    if (latest.phase != CapturePhase.Running) capture.stopInput()
                    return@onMain
                }
                if (latest.phase != beforePhase || latest.reason != beforeReason || !latest.agreed) {
                    capture.stopInput()
                    capture.setActive(false)
                    if (latest.phase == CapturePhase.PersonPaused && !latest.agreed) {
                        publish(latest.copy(reason = CaptureReason.Agreement))
                    }
                    RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
                    return@onMain
                }
                if (!result.started) {
                    capture.setActive(false)
                    publish(latest.copy(phase = CapturePhase.SystemPaused, reason = result.reason ?: CaptureReason.Microphone))
                    RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
                    return@onMain
                }
                if (result.reason != null) {
                    for (kind in result.initialKinds) session.gate.interrupt(kind)
                    capture.setActive(false)
                    publish(
                        latest.copy(
                            phase = CapturePhase.SystemPaused,
                            reason = result.reason,
                            frames = maxOf(latest.frames, capture.committedFrames),
                            silentInput = capture.silentInput,
                        )
                    )
                    RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
                    return@onMain
                }
                if (!session.gate.manualResume(permission = true, routeOk = true)) {
                    capture.stopInput()
                    capture.setActive(false)
                    publish(latest.copy(phase = CapturePhase.SystemPaused, reason = session.gate.reason ?: CaptureReason.Call))
                    RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
                    return@onMain
                }
                cancelPausedAlert()
                publish(
                    latest.copy(
                        phase = CapturePhase.Running,
                        reason = null,
                        agreed = true,
                        frames = maxOf(latest.frames, capture.committedFrames),
                        silentInput = capture.silentInput,
                    )
                )
                capture.setActive(true)
                RecorderService.current?.updateOngoing(_state.value, session.workspaceId)
            }
        }
    }

    private fun doStop(id: String, makeNote: Boolean) {
        val current = _state.value
        if (current.draft?.id != id) return
        when (current.phase) {
            CapturePhase.Starting -> {
                pendingStart = null
                val session = currentSession?.takeIf { it.token == current.token }
                if (session != null) {
                    session.cancelled = true
                    return
                }
                resumeGeneration += 1
                cancelPausedAlert()
                publish(
                    CaptureState(
                        phase = CapturePhase.Finished,
                        draft = current.draft,
                        frames = 0L,
                        agreed = false,
                        reason = null,
                        makeNote = false,
                        token = current.token,
                        silentInput = false,
                    )
                )
                RecorderService.current?.finishFromRecording()
            }
            CapturePhase.Running, CapturePhase.PersonPaused, CapturePhase.SystemPaused -> {
                val session = currentSession ?: return
                beginFinish(session, makeNote, failureReason = null, stoppedAlert = false)
            }
            else -> Unit
        }
    }

    private fun doConsume(id: String) {
        val current = _state.value
        if (current.draft?.id != id) return
        if (current.phase != CapturePhase.Finished && current.phase != CapturePhase.Error) return
        pendingAgreement.remove(id)
        resumeGeneration += 1
        currentSession = null
        publish(CaptureState())
    }

    private fun schedulePausedAlert(session: Session) {
        cancelPausedAlert()
        val generation = ++alertGeneration
        alertContext = session.context
        val runnable = Runnable {
            if (generation != alertGeneration) return@Runnable
            val current = _state.value
            if (current.phase != CapturePhase.SystemPaused || current.token != session.token) return@Runnable
            sendAlert(session.context, R.string.meetings_alert_paused_title, R.string.meetings_alert_paused_body, session.workspaceId)
        }
        alertRunnable = runnable
        mainHandler.postDelayed(runnable, 5000L)
    }

    private fun cancelPausedAlert() {
        alertGeneration += 1
        alertRunnable?.let { mainHandler.removeCallbacks(it) }
        alertRunnable = null
        alertContext?.let { context ->
            context.getSystemService(NotificationManager::class.java)?.cancel(MeetingNotifications.ALERT_ID)
        }
    }

    private fun showStoppedAlert(session: Session) {
        alertContext = session.context
        sendAlert(session.context, R.string.meetings_alert_stopped_title, R.string.meetings_alert_stopped_body, session.workspaceId)
    }

    private fun sendAlert(context: Context, titleRes: Int, bodyRes: Int, workspaceId: String) {
        if (!MeetingNotifications.alertsAllowed(context)) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        try {
            manager.notify(
                MeetingNotifications.ALERT_ID,
                MeetingNotifications.alert(context, titleRes, bodyRes, workspaceId),
            )
        } catch (_: SecurityException) {
        }
    }
}
