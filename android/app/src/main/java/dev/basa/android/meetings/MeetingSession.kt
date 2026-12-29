package dev.basa.android.meetings

import android.Manifest
import android.app.Application
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import dev.basa.android.app.Workspace
import dev.basa.android.assistant.writeAssistantText
import java.io.IOException
import java.net.URI
import java.util.Locale
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantException
import uniffi.basa_ffi.FfiAssistantProvider
import uniffi.basa_ffi.VaultException

/** Steps of the meeting at hand; progress within a step is a field, not another phase. */
sealed interface MeetingPhase {
    data object Setup : MeetingPhase
    data object Recording : MeetingPhase
    data class Transcribing(val progress: Float) : MeetingPhase
    data object Summarizing : MeetingPhase
    data object Review : MeetingPhase
    /** Stopped and playable, with no note made yet. */
    data class Pending(val problem: MeetingProblem? = null) : MeetingPhase
    data class Stuck(val problem: MeetingProblem) : MeetingPhase
}

sealed interface MeetingProblem {
    data class Speech(val failure: SpeechFailure) : MeetingProblem
    data class Capture(val reason: CaptureReason) : MeetingProblem
    data class Message(val detail: String) : MeetingProblem
}

enum class SummaryProblem {
    MISSING_CONFIG,
    NOT_CONNECTED,
    MISSING_KEY,
    CANCELLED,
    OFFLINE,
    REFUSED,
    BAD_OUTPUT,
    NO_POINTS,
    LANGUAGE,
    FAILED,
}

sealed interface MeetingNotice {
    data object NothingRecorded : MeetingNotice
    data object DeleteFailed : MeetingNotice
    data object AudioUnavailable : MeetingNotice
    data class CaptureFailed(val reason: CaptureReason?) : MeetingNotice
    data class TranscribeFailed(val problem: MeetingProblem) : MeetingNotice
    data object SaveFailed : MeetingNotice
    data object SaveRefused : MeetingNotice
    data class Message(val detail: String) : MeetingNotice
}

sealed interface SaveProblem {
    data object Failed : SaveProblem
    data object Refused : SaveProblem
    data object InTrash : SaveProblem
    data class NeedsResolution(val pageId: String) : SaveProblem
    /** The note exists, but its local recording could not be removed yet. */
    data object Cleanup : SaveProblem
}

/** What the consent dialog shows before the transcript may leave the device. */
data class SummaryPrompt(
    val config: FfiAssistantConfig,
    val version: String,
    val clock: String,
    val provider: FfiAssistantProvider,
    val endpoint: String,
    val model: String,
)

private data class SummaryApproval(val config: FfiAssistantConfig, val draft: Draft)

private data class PendingStartCheck(val token: Long, val draft: Draft)

/**
 * The one meeting being recorded, turned into text, summarized or reviewed. It outlives the sheet, so the
 * person can use the rest of Basa meanwhile; every step is written to disk first.
 */
class MeetingSession(val workspace: Workspace) {
    private val app: Application = workspace.application
    private val prefs = app.getSharedPreferences("meetings", Context.MODE_PRIVATE)
    private val store = MeetingStore(app, workspace.stateKey)
    private val speech: MeetingSpeech = TinySpeech(app)
    private val assets = SpeechModel(app)

    val player = MeetingPlayer(app)
    val history = MeetingHistory()

    fun modelState(language: String?): StateFlow<ModelState> = assets.state(language.orEmpty())
    var languages by mutableStateOf<List<String>>(emptyList())
        private set
    var languagesLoaded by mutableStateOf(false)
        private set

    var phase by mutableStateOf<MeetingPhase>(MeetingPhase.Setup)
        private set
    var current by mutableStateOf<Draft?>(null)
        private set
    var pending by mutableStateOf<List<Draft>>(emptyList())
        private set
    var language by mutableStateOf<String?>(null)
        private set
    var microphoneDenied by mutableStateOf(false)
        private set
    var notice by mutableStateOf<MeetingNotice?>(null)
    var summaryProblem by mutableStateOf<SummaryProblem?>(null)
        private set
    var saving by mutableStateOf(false)
        private set
    var saved by mutableStateOf<SavedNote?>(null)
        private set
    var wanted by mutableStateOf<String?>(null)
        private set
    var captionsOn by mutableStateOf(false)
        private set
    var captionsText by mutableStateOf("")
        private set
    var captionsFailed by mutableStateOf(false)
        private set
    private var agreedState by mutableStateOf(false)
    val agreed: Boolean get() = agreedState
    var recordingFrames by mutableStateOf(0L)
        private set
    var recordingPaused by mutableStateOf(false)
        private set
    var recordingInterrupted by mutableStateOf(false)
        private set
    var recordingReason by mutableStateOf<CaptureReason?>(null)
        private set
    var silentInput by mutableStateOf(false)
        private set
    var alertsAllowed by mutableStateOf(false)
        private set
    var saveProblem by mutableStateOf<SaveProblem?>(null)
        private set
    /** Set when the UI must ask for the microphone; the value is the start token. */
    var permissionRequest by mutableStateOf<Long?>(null)
        private set

    private var startingFlag = false
    val starting: Boolean get() = startingFlag || Recording.state.value.phase == CapturePhase.Starting && Recording.state.value.draft?.vaultKey == workspace.stateKey

    val isActive: Boolean
        get() = phase != MeetingPhase.Setup || starting ||
            (Recording.state.value.draft?.vaultKey == workspace.stateKey &&
                Recording.state.value.phase != CapturePhase.Idle &&
                Recording.state.value.phase != CapturePhase.Finished &&
                Recording.state.value.phase != CapturePhase.Error)
    val isRecording: Boolean get() = phase == MeetingPhase.Recording
    val busy: Boolean
        get() = saving || starting || workJob?.isActive == true ||
            phase is MeetingPhase.Transcribing || phase == MeetingPhase.Summarizing ||
            (phase == MeetingPhase.Recording && Recording.state.value.phase == CapturePhase.Finishing)

    val canRecord: Boolean
        get() = phase == MeetingPhase.Setup && saved == null && agreed && !starting && !saving &&
            language != null && languagesLoaded && Recording.state.value.phase == CapturePhase.Idle

    val waiting: List<Draft> get() = if (isActive) pending.filter { it.id != current?.id } else pending

    private var open = false
    private var visible = false
    private var pendingStartToken: Long? = null
    private var deferredStartToken: Long? = null
    private var startCounter = 0L
    private var pendingDeleteId: String? = null
    private var seenTerminalToken: Long = -1L
    private var workJob: Job? = null
    private var captionsJob: Job? = null
    private var persistJob: Job? = null
    private val downloadJobs = mutableMapOf<String, Job>()
    private var approval: SummaryApproval? = null
    private val mainHandler = Handler(Looper.getMainLooper())
    private val scope get() = workspace.scope

    init {
        alertsAllowed = NotificationManagerCompat.from(app).areNotificationsEnabled()
        scope.launch(Dispatchers.Main.immediate) {
            Recording.state.collect { onCaptureState(it) }
        }
    }

    fun stateKey(): String = workspace.stateKey

    fun hasAudio(id: String): Boolean = store.audio(id).isFile

    val storeDirectory: java.io.File get() = store.directory
    fun speechBytes(language: String?): Long = assets.bytes(language.orEmpty())
    val speechHost: String get() = assets.host

    suspend fun downloadSpeech(language: String) = assets.download(language)
    suspend fun removeSpeech(language: String) = assets.remove(language)

    fun startDownload(language: String) {
        if (downloadJobs[language]?.isActive == true) return
        downloadJobs[language] = scope.launch(Dispatchers.Main.immediate) {
            try {
                assets.download(language)
            } catch (error: CancellationException) {
                throw error
            } catch (_: SpeechException) {
                // The model state flow already carries the failure.
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    fun cancelDownload(language: String) {
        downloadJobs[language]?.cancel()
    }

    fun clearSaveProblem() {
        if (saveProblem !is SaveProblem.Cleanup) saveProblem = null
    }

    /** Reconciles the languages, default language, model check and pending drafts. Never starts a recording. */
    fun prepare() {
        scope.launch(Dispatchers.Main.immediate) {
            loadLanguages()
            adoptActiveRecording()
            refreshPendingNow()
        }
    }

    /** Re-verifies the installed speech pack; used when settings open or the person returns. */
    fun refreshModel() {
        scope.launch(Dispatchers.Main.immediate) {
            refreshModelNow()
        }
    }

    private suspend fun loadLanguages() {
        val list = try {
            withContext(Dispatchers.IO) { speech.languages }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            emptyList()
        }
        languages = list
        languagesLoaded = true
        if (language == null) {
            language = defaultLanguage(list)
        } else if (list.isNotEmpty() && language !in list) {
            language = defaultLanguage(list)
        }
    }

    private fun defaultLanguage(available: List<String> = languages): String? {
        val saved = prefs.getString(KEY_LANGUAGE, null)
        if (saved != null && saved in available) return saved
        val device = Locale.getDefault().language
        if (device in available) return device
        if ("en" in available) return "en"
        return available.firstOrNull()
    }

    private suspend fun refreshModelNow() {
        try {
            assets.refresh()
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            // The model state flow carries the failure; nothing is lost here.
        }
    }

    fun chooseLanguage(tag: String) {
        if (languages.isNotEmpty() && tag !in languages) return
        language = tag
        prefs.edit().putString(KEY_LANGUAGE, tag).apply()
    }

    // region recording

    fun setAgreed(on: Boolean) {
        if (phase == MeetingPhase.Recording) {
            agreedState = on
            current?.id?.let { Recording.agree(it, on) }
            if (!on) {
                stopCaptions()
            } else {
                updateCaptions()
            }
            return
        }
        if (phase == MeetingPhase.Setup && saved == null) {
            agreedState = on
        }
    }

    fun requestStart() {
        if (!canRecord) return
        alertsAllowed = NotificationManagerCompat.from(app).areNotificationsEnabled()
        val token = ++startCounter
        pendingStartToken = token
        if (ContextCompat.checkSelfPermission(app, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            startingFlag = true
            confirmStart(token)
        } else {
            startingFlag = true
            permissionRequest = token
        }
    }

    fun onPermissionResult(token: Long, granted: Boolean) {
        if (permissionRequest == token) permissionRequest = null
        if (token != pendingStartToken) return
        if (!granted) {
            startingFlag = false
            pendingStartToken = null
            deferredStartToken = null
            microphoneDenied = true
            return
        }
        if (!canConfirmStart(token, requireVisible = false)) {
            startingFlag = false
            pendingStartToken = null
            deferredStartToken = null
            return
        }
        if (!visible) {
            // The dialog may answer just before the activity resumes; wait for the resume check.
            deferredStartToken = token
            return
        }
        deferredStartToken = null
        startingFlag = true
        confirmStart(token)
    }

    private fun canConfirmStart(token: Long, requireVisible: Boolean = true): Boolean {
        if (token != pendingStartToken) return false
        if (phase != MeetingPhase.Setup || !agreed || saving || language == null) return false
        if (requireVisible && (!open || !visible)) return false
        if (Recording.state.value.phase != CapturePhase.Idle) return false
        return ContextCompat.checkSelfPermission(app, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    }

    /** Closing setup or leaving the screen invalidates a start that has not reached capture yet. */
    fun cancelPendingStart() {
        if (!starting && pendingStartToken == null && permissionRequest == null && deferredStartToken == null) return
        pendingStartToken = null
        deferredStartToken = null
        permissionRequest = null
        startingFlag = false
        val draft = current
        val state = Recording.state.value
        val active = draft != null && state.draft?.id == draft.id &&
            state.phase != CapturePhase.Idle && state.phase != CapturePhase.Finished && state.phase != CapturePhase.Error
        if (active && draft != null) {
            pendingDeleteId = draft.id
            Recording.stop(draft.id, makeNote = false)
        } else if (draft != null && phase == MeetingPhase.Setup && !isActive) {
            current = null
            discardFiles(draft.id)
        }
        stopCaptions()
        agreedState = false
    }

    private fun confirmStart(token: Long) {
        val tag = language
        if (tag == null) {
            startingFlag = false
            pendingStartToken = null
            return
        }
        scope.launch(Dispatchers.Main.immediate) {
            val draft = store.newDraft(tag)
            try {
                store.save(draft)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                startingFlag = false
                pendingStartToken = null
                notice = MeetingNotice.CaptureFailed(CaptureReason.Storage)
                return@launch
            }
            if (!canConfirmStart(token) || current != null) {
                startingFlag = false
                pendingStartToken = null
                discardFiles(draft.id)
                return@launch
            }
            pendingStartToken = null
            current = draft
            recordingFrames = 0L
            recordingPaused = false
            recordingInterrupted = false
            recordingReason = null
            silentInput = false
            captionsOn = false
            stopCaptions()
            player.close()
            try {
                Recording.agree(draft.id, true)
                Recording.start(app, draft)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                startingFlag = false
                current = null
                notice = MeetingNotice.CaptureFailed(CaptureReason.StartRejected)
                discardFiles(draft.id)
            }
        }
    }

    fun togglePause() {
        val id = current?.id ?: return
        val state = Recording.state.value
        if (state.draft?.id != id) return
        when (state.phase) {
            CapturePhase.Running -> Recording.pause(id)
            CapturePhase.PersonPaused, CapturePhase.SystemPaused -> {
                if (agreed) Recording.resume(id)
            }
            else -> Unit
        }
    }

    fun stop() {
        val id = current?.id ?: return
        if (Recording.state.value.draft?.id == id) Recording.stop(id, makeNote = true)
    }

    fun stopAndKeep() {
        val id = current?.id ?: return
        if (Recording.state.value.draft?.id == id) Recording.stop(id, makeNote = false)
    }

    fun delete(id: String) {
        val state = Recording.state.value
        if (state.draft?.id == id && state.phase != CapturePhase.Idle &&
            state.phase != CapturePhase.Finished && state.phase != CapturePhase.Error
        ) {
            pendingDeleteId = id
            Recording.stop(id, makeNote = false)
            return
        }
        scope.launch(Dispatchers.Main.immediate) {
            if (current?.id == id) {
                workJob?.cancel()
                workJob = null
                persistJob?.cancel()
                player.close()
            }
            try {
                store.delete(id)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                log(error)
                notice = MeetingNotice.DeleteFailed
                return@launch
            }
            if (current?.id == id) {
                current = null
                approvedNoNote()
                if (saveProblem !is SaveProblem.Cleanup) saveProblem = null
                phase = MeetingPhase.Setup
            }
            if (saveProblem is SaveProblem.Cleanup && saved?.id == id) saveProblem = null
            refreshPendingNow()
        }
    }

    fun deleteCurrent() {
        val id = current?.id ?: return
        delete(id)
    }

    private fun approvedNoNote() {
        wanted = null
        summaryProblem = null
        approval = null
        agreedState = false
        captionsOn = false
        startingFlag = false
        pendingStartToken = null
        stopCaptions()
        recordingPaused = false
        recordingInterrupted = false
        recordingReason = null
        silentInput = false
    }

    private fun onCaptureState(state: CaptureState) {
        val draft = state.draft ?: return
        if (draft.vaultKey != workspace.stateKey) return
        when (state.phase) {
            CapturePhase.Starting -> {
                if (current?.id != draft.id) {
                    if (!startingFlag) current = draft else return
                }
                startingFlag = true
                val base = current ?: draft
                current = base.copy(frames = state.frames)
                recordingFrames = state.frames
                agreedState = state.agreed
            }
            CapturePhase.Running, CapturePhase.PersonPaused, CapturePhase.SystemPaused, CapturePhase.Finishing -> {
                if (current?.id != draft.id) {
                    if (!startingFlag && Recording.state.value.draft?.id == draft.id) {
                        // The service outlived the session (for example after the process kept it alive).
                        current = draft
                    } else {
                        return
                    }
                }
                startingFlag = false
                phase = MeetingPhase.Recording
                val base = current ?: draft
                current = base.copy(frames = state.frames)
                recordingFrames = state.frames
                recordingPaused = state.phase == CapturePhase.PersonPaused || state.phase == CapturePhase.SystemPaused
                recordingInterrupted = state.phase == CapturePhase.SystemPaused
                recordingReason = state.reason
                agreedState = state.agreed
                silentInput = state.silentInput
                updateCaptions()
            }
            CapturePhase.Finished -> handleFinished(state)
            CapturePhase.Error -> handleError(state)
            CapturePhase.Idle -> Unit
        }
    }

    private fun adoptActiveRecording() {
        val state = Recording.state.value
        val draft = state.draft ?: return
        if (draft.vaultKey != workspace.stateKey) return
        if (state.phase == CapturePhase.Starting || state.phase == CapturePhase.Running ||
            state.phase == CapturePhase.PersonPaused || state.phase == CapturePhase.SystemPaused ||
            state.phase == CapturePhase.Finishing
        ) {
            if (current == null) {
                current = draft.copy(frames = state.frames)
                startingFlag = state.phase == CapturePhase.Starting
                phase = if (startingFlag) MeetingPhase.Setup else MeetingPhase.Recording
                recordingFrames = state.frames
                recordingPaused = state.phase == CapturePhase.PersonPaused || state.phase == CapturePhase.SystemPaused
                recordingInterrupted = state.phase == CapturePhase.SystemPaused
                recordingReason = state.reason
                agreedState = state.agreed
                silentInput = state.silentInput
                updateCaptions()
            }
        }
    }

    private fun handleFinished(state: CaptureState) {
        val draft = state.draft ?: return
        if (state.token != 0L && state.token == seenTerminalToken) return
        seenTerminalToken = state.token
        Recording.consume(draft.id)
        val frames = state.frames
        val makeNote = state.makeNote && frames > 0L
        val deleting = pendingDeleteId == draft.id
        pendingDeleteId = null
        startingFlag = false
        agreedState = false
        captionsOn = false
        recordingPaused = false
        recordingInterrupted = false
        recordingReason = null
        silentInput = false
        stopCaptions()
        scope.launch(Dispatchers.Main.immediate) {
            if (deleting) {
                if (current?.id == draft.id) { current = null; phase = MeetingPhase.Setup }
                try {
                    store.delete(draft.id)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    log(error)
                    notice = MeetingNotice.DeleteFailed
                }
                approvedNoNote()
                refreshPendingNow()
                return@launch
            }
            val finalDraft = draft.copy(frames = frames)
            if (frames <= 0L) {
                try {
                    store.delete(finalDraft.id)
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                    // The service already removed an empty recording; a leftover row stays visible and retryable.
                }
                current = null
                approvedNoNote()
                phase = MeetingPhase.Setup
                notice = MeetingNotice.NothingRecorded
                refreshPendingNow()
                return@launch
            }
            try {
                store.save(finalDraft)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
            current = finalDraft
            recordingFrames = frames
            if (makeNote) {
                val tag = finalDraft.language.ifBlank { language ?: defaultLanguage().orEmpty() }
                val withTag = if (tag.isNotBlank() && tag != finalDraft.language) {
                    val updated = finalDraft.copy(language = tag)
                    try {
                        store.save(updated)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                    current = updated
                    updated
                } else {
                    finalDraft
                }
                val prepared = if (withTag.language.isBlank()) {
                    val tag2 = defaultLanguage().orEmpty()
                    if (tag2.isBlank()) {
                        phase = MeetingPhase.Stuck(MeetingProblem.Speech(SpeechFailure.UNSUPPORTED_LANGUAGE))
                        openPlayer(withTag)
                        refreshPendingNow()
                        return@launch
                    }
                    val tagged = withTag.copy(language = tag2)
                    try {
                        store.save(tagged)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                    current = tagged
                    tagged
                } else {
                    withTag
                }
                refreshPendingNow()
                runTranscribe(prepared, prepared.language, retranscribe = false)
            } else {
                phase = MeetingPhase.Pending(null)
                openPlayer(finalDraft)
                refreshPendingNow()
            }
        }
    }

    private fun handleError(state: CaptureState) {
        val draft = state.draft ?: return
        if (state.token != 0L && state.token == seenTerminalToken) return
        seenTerminalToken = state.token
        Recording.consume(draft.id)
        val frames = state.frames
        val reason = state.reason
        val deleting = pendingDeleteId == draft.id
        pendingDeleteId = null
        startingFlag = false
        agreedState = false
        captionsOn = false
        recordingPaused = false
        recordingInterrupted = false
        recordingReason = null
        silentInput = false
        stopCaptions()
        scope.launch(Dispatchers.Main.immediate) {
            if (deleting) {
                if (current?.id == draft.id) { current = null; phase = MeetingPhase.Setup }
                try {
                    store.delete(draft.id)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    log(error)
                    notice = MeetingNotice.DeleteFailed
                }
                approvedNoNote()
                refreshPendingNow()
                return@launch
            }
            val finalDraft = draft.copy(frames = frames)
            if (frames <= 0L) {
                try {
                    store.delete(finalDraft.id)
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                }
                current = null
                approvedNoNote()
                phase = MeetingPhase.Setup
                if (reason == CaptureReason.Permission) microphoneDenied = true
                notice = MeetingNotice.CaptureFailed(reason)
                refreshPendingNow()
                return@launch
            }
            try {
                store.save(finalDraft)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
            current = finalDraft
            recordingFrames = frames
            phase = MeetingPhase.Stuck(MeetingProblem.Capture(reason ?: CaptureReason.Dead))
            openPlayer(finalDraft)
            refreshPendingNow()
        }
    }

    // endregion

    // region pending, review and processing

    fun open(id: String) {
        if (busy) return
        if (isActive && current?.id != id) return
        val draft = current?.takeIf { it.id == id } ?: pending.firstOrNull { it.id == id } ?: return
        openDraft(draft)
    }

    private fun openDraft(draft: Draft) {
        current = draft
        wanted = null
        summaryProblem = null
        saveProblem = null
        saved = null
        approval = null
        agreedState = false
        persistJob?.cancel()
        phase = if (draft.lines != null) MeetingPhase.Review else MeetingPhase.Pending(null)
        openPlayer(draft)
        scope.launch(Dispatchers.Main.immediate) { refreshPendingNow() }
    }

    fun setDraftLanguage(id: String, tag: String) {
        if (languages.isNotEmpty() && tag !in languages) return
        val draft = current?.takeIf { it.id == id } ?: pending.firstOrNull { it.id == id } ?: return
        val updated = draft.copy(language = tag)
        if (current?.id == id) {
            current = updated
            approval = null
            persistSoon()
        }
        scope.launch(Dispatchers.Main.immediate) {
            try {
                store.save(updated)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
            refreshPendingNow()
        }
    }

    fun makeNote(id: String, language: String) {
        if (workJob?.isActive == true || saving || starting) return
        if (isActive && current?.id != id) return
        val draft = current?.takeIf { it.id == id } ?: pending.firstOrNull { it.id == id } ?: return
        val tag = language.ifBlank { draft.language.ifBlank { this.language ?: defaultLanguage().orEmpty() } }
        scope.launch(Dispatchers.Main.immediate) {
            if (tag.isBlank()) {
                current = draft
                phase = MeetingPhase.Stuck(MeetingProblem.Speech(SpeechFailure.UNSUPPORTED_LANGUAGE))
                return@launch
            }
            if (!store.audio(draft.id).isFile) {
                current = draft
                phase = if (draft.lines != null) MeetingPhase.Review else MeetingPhase.Pending(null)
                notice = MeetingNotice.AudioUnavailable
                return@launch
            }
            val updated = draft.copy(language = tag)
            try {
                store.save(updated)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                current = updated
                phase = MeetingPhase.Stuck(MeetingProblem.Message(workspace.message(error)))
                return@launch
            }
            current = updated
            wanted = null
            summaryProblem = null
            saveProblem = null
            approval = null
            notice = null
            player.pause()
            runTranscribe(updated, tag, retranscribe = false)
        }
    }

    fun transcribeAgain(tag: String) {
        if (phase != MeetingPhase.Review || workJob?.isActive == true || saving) return
        val draft = current ?: return
        if (languages.isNotEmpty() && tag !in languages) return
        val audio = store.audio(draft.id)
        if (!audio.isFile) {
            notice = MeetingNotice.AudioUnavailable
            return
        }
        persistJob?.cancel()
        scope.launch(Dispatchers.Main.immediate) {
            try {
                store.save(draft)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                return@launch
            }
            wanted = null
            summaryProblem = null
            approval = null
            player.pause()
            runTranscribe(draft, tag, retranscribe = true)
        }
    }

    private fun runTranscribe(draft: Draft, tag: String, retranscribe: Boolean) {
        phase = MeetingPhase.Transcribing(0f)
        player.close()
        val job = scope.launch(Dispatchers.Main.immediate, start = CoroutineStart.LAZY) {
            try {
                val state = assets.state(tag)
                val model = state.value
                val settled = if (model is ModelState.Checking) {
                    state.first { it !is ModelState.Checking }
                } else {
                    model
                }
                if (settled !is ModelState.Ready) {
                    if (current?.id == draft.id) {
                        val failure = (settled as? ModelState.Failed)?.reason ?: SpeechFailure.NOT_INSTALLED
                        onSpeechFailure(draft, tag, failure, retranscribe)
                    }
                    return@launch
                }
                val lines = withContext(Dispatchers.IO) {
                    speech.transcribe(store.audio(draft.id), tag, store.checkpoint(draft.id)) { fraction ->
                        postMain {
                            if (current?.id == draft.id && phase is MeetingPhase.Transcribing) {
                                phase = MeetingPhase.Transcribing(fraction.coerceIn(0f, 1f))
                            }
                        }
                    }
                }
                if (current?.id != draft.id) return@launch
                val base = current ?: return@launch
                val updated = if (retranscribe) {
                    base.copy(language = tag, lines = lines, stale = base.digest != null)
                } else {
                    base.copy(language = tag, lines = lines)
                }
                try {
                    store.save(updated)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
                if (current?.id != draft.id) return@launch
                current = updated
                wanted = null
                phase = MeetingPhase.Review
                openPlayer(updated)
                refreshPendingNow()
            } catch (error: CancellationException) {
                throw error
            } catch (error: SpeechException) {
                if (current?.id != draft.id) return@launch
                onSpeechFailure(draft, tag, error.failure, retranscribe)
            } catch (error: Throwable) {
                if (current?.id != draft.id) return@launch
                val problem = MeetingProblem.Message(workspace.message(error))
                if (retranscribe) {
                    phase = MeetingPhase.Review
                    notice = MeetingNotice.TranscribeFailed(problem)
                    current?.let { openPlayer(it) }
                } else {
                    phase = MeetingPhase.Stuck(problem)
                    current?.let { openPlayer(it) }
                }
            }
        }
        workJob = job
        job.start()
    }

    private fun onSpeechFailure(draft: Draft, tag: String, failure: SpeechFailure, retranscribe: Boolean) {
        val problem = MeetingProblem.Speech(failure)
        if (retranscribe) {
            phase = MeetingPhase.Review
            if (failure == SpeechFailure.NOT_INSTALLED) {
                wanted = tag
            } else {
                notice = MeetingNotice.TranscribeFailed(problem)
            }
            current?.let { openPlayer(it) }
        } else {
            phase = MeetingPhase.Stuck(problem)
            current?.let { openPlayer(it) }
        }
    }

    // endregion

    // region summary

    suspend fun assistantConfig(): FfiAssistantConfig? =
        try {
            workspace.perform { it.assistantConfig() }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            null
        }

    /** Prepares the exact transcript version and configuration the consent dialog asks about. */
    suspend fun prepareSummary(): SummaryPrompt? {
        if (phase != MeetingPhase.Review || workJob?.isActive == true || saving) return null
        val draft = current ?: return null
        val lines = draft.lines
        if (lines.isNullOrEmpty()) return null
        val config = assistantConfig()
        if (config == null) {
            summaryProblem = SummaryProblem.MISSING_CONFIG
            return null
        }
        if (config.provider != FfiAssistantProvider.OPEN_AI_COMPATIBLE || config.viaOrca ||
            config.model.isBlank() || config.baseUrl.isBlank()
        ) {
            summaryProblem = SummaryProblem.NOT_CONNECTED
            return null
        }
        val version = draftVersion(draft)
        if (current?.id != draft.id || current != draft) return null
        approval = SummaryApproval(config, draft)
        return SummaryPrompt(
            config = config,
            version = version,
            clock = meetingClock(draft.frames),
            provider = config.provider,
            endpoint = sanitizedEndpoint(config.baseUrl),
            model = config.model.trim(),
        )
    }

    fun clearApproval() {
        approval = null
    }

    /** Runs only after the consent dialog confirmed this exact draft version and configuration. */
    fun summarize(config: FfiAssistantConfig) {
        if (phase != MeetingPhase.Review || saving || workJob?.isActive == true) return
        val draft = current ?: return
        val lines = draft.lines ?: return
        val approved = approval
        approval = null
        if (approved == null || approved.config != config || approved.draft != draft) {
            summaryProblem = SummaryProblem.CANCELLED
            return
        }
        val tag = draft.language
        summaryProblem = null
        phase = MeetingPhase.Summarizing
        player.pause()
        val job = scope.launch(Dispatchers.Main.immediate, start = CoroutineStart.LAZY) {
            var failure: SummaryProblem? = null
            try {
                try {
                    store.save(draft)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
                val stored = workspace.perform { it.assistantConfig() }
                if (stored != config) {
                    failure = SummaryProblem.CANCELLED
                } else {
                    val summary = ProviderSummary { rules, text ->
                        workspace.writeAssistantText(config, UUID.randomUUID().toString(), rules, text)
                    }
                    val digest = summary.summarize(lines, tag)
                    if (current != draft) {
                        failure = SummaryProblem.CANCELLED
                    } else {
                        val updated = (current ?: draft).copy(digest = digest, stale = false)
                        try {
                            store.save(updated)
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Throwable) {
                            workspace.report(error)
                        }
                        current = updated
                        phase = MeetingPhase.Review
                        openPlayer(updated)
                        refreshPendingNow()
                        return@launch
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                failure = mapSummaryFailure(error)
            }
            if (current?.id == draft.id) {
                phase = MeetingPhase.Review
                summaryProblem = failure ?: SummaryProblem.FAILED
                current?.let { openPlayer(it) }
            }
        }
        workJob = job
        job.start()
    }

    /** Stops a request in flight and returns to the editable note unchanged. */
    fun cancelSummary() {
        if (phase != MeetingPhase.Summarizing) return
        workJob?.cancel()
        workJob = null
        phase = MeetingPhase.Review
        summaryProblem = SummaryProblem.CANCELLED
        current?.let { openPlayer(it) }
    }

    private fun mapSummaryFailure(error: Throwable): SummaryProblem = when (error) {
        is SummaryException -> when (error.failure) {
            SummaryFailure.EMPTY -> SummaryProblem.NO_POINTS
            SummaryFailure.INVALID -> SummaryProblem.BAD_OUTPUT
        }
        is FfiAssistantException.Cancelled -> SummaryProblem.CANCELLED
        is FfiAssistantException.NotSetUp -> {
            val detail = error.detail.lowercase(Locale.ROOT)
            when {
                detail.contains("key") -> SummaryProblem.MISSING_KEY
                detail.contains("model") || detail.contains("provider") || detail.contains("choose") -> SummaryProblem.NOT_CONNECTED
                else -> SummaryProblem.REFUSED
            }
        }
        is FfiAssistantException.Provider -> if (isOffline()) SummaryProblem.OFFLINE else SummaryProblem.REFUSED
        is FfiAssistantException.Vault -> SummaryProblem.FAILED
        is IOException -> if (isOffline()) SummaryProblem.OFFLINE else SummaryProblem.FAILED
        else -> if (isOffline()) SummaryProblem.OFFLINE else SummaryProblem.FAILED
    }

    private fun isOffline(): Boolean {
        val manager = app.getSystemService(ConnectivityManager::class.java) ?: return false
        val network = manager.activeNetwork ?: return true
        val caps = manager.getNetworkCapabilities(network) ?: return true
        return !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
    }

    // endregion

    // region editing the note

    fun updateTitle(value: String) {
        val draft = current ?: return
        if (phase != MeetingPhase.Review || saving) return
        current = draft.copy(title = value)
        approval = null
        persistSoon()
    }

    fun updateDigest(summary: String? = null, decisions: String? = null, actions: String? = null, questions: String? = null) {
        val draft = current ?: return
        if (phase != MeetingPhase.Review || saving) return
        val base = draft.digest ?: Digest("", "", "", "")
        val digest = base.copy(
            summary = summary ?: base.summary,
            decisions = decisions ?: base.decisions,
            actions = actions ?: base.actions,
            questions = questions ?: base.questions,
        )
        current = draft.copy(digest = digest)
        approval = null
        persistSoon()
    }

    fun clearDigest() {
        val draft = current ?: return
        if (phase != MeetingPhase.Review || saving) return
        current = draft.copy(digest = null, stale = false)
        summaryProblem = null
        approval = null
        persistSoon()
    }

    private fun persistSoon() {
        persistJob?.cancel()
        val draft = current ?: return
        persistJob = scope.launch(Dispatchers.Main.immediate) {
            delay(300)
            try {
                store.save(draft)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    private suspend fun refreshPendingNow() {
        val exclude = current?.id ?: if (saveProblem is SaveProblem.Cleanup) saved?.id else null
        try {
            pending = store.pending(exclude)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
        }
    }

    // endregion

    /** Keeps the cause of a failure the meeting screens describe themselves, without a second message for it. */
    private fun log(error: Throwable) {
        Log.w("Basa", "A meeting step failed", error)
    }

    // region saving and saved note

    fun save() {
        if (phase != MeetingPhase.Review || saving || workJob?.isActive == true) return
        val draft = current ?: return
        saving = true
        saveProblem = null
        persistJob?.cancel()
        scope.launch(Dispatchers.Main.immediate) {
            try {
                try {
                    store.save(draft)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    log(error)
                    saveProblem = SaveProblem.Failed
                    return@launch
                }
                val chosen = workspace.meetingNotesParent
                val note = try {
                    workspace.perform { vault -> saveMeeting(vault, draft, chosen) }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: MeetingSaveException.NoteInTrash) {
                    saveProblem = SaveProblem.InTrash
                    return@launch
                } catch (error: MeetingSaveException.NeedsResolution) {
                    saveProblem = SaveProblem.NeedsResolution(error.pageId)
                    return@launch
                } catch (error: VaultException.WriteRefused) {
                    saveProblem = SaveProblem.Refused
                    return@launch
                } catch (error: Throwable) {
                    log(error)
                    saveProblem = SaveProblem.Failed
                    return@launch
                }

                saved = note
                wanted = null
                summaryProblem = null
                approval = null
                try {
                    store.delete(draft.id)
                    saveProblem = null
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    log(error)
                    saveProblem = SaveProblem.Cleanup
                }
                current = null
                approvedNoNote()
                phase = MeetingPhase.Setup
                player.close()
                refreshPendingNow()
                try {
                    workspace.refresh()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
            } finally {
                saving = false
            }
        }
    }

    fun retryCleanup() {
        val note = saved ?: return
        if (saveProblem !is SaveProblem.Cleanup) return
        scope.launch(Dispatchers.Main.immediate) {
            try {
                store.delete(note.id)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                log(error)
                notice = MeetingNotice.DeleteFailed
                return@launch
            }
            saveProblem = null
            refreshPendingNow()
        }
    }

    fun moveSaved(parentId: String?) {
        val note = saved ?: return
        scope.launch(Dispatchers.Main.immediate) {
            try {
                workspace.movePages(listOf(note.id), parentId)
                workspace.setMeetingNotesParent(parentId)
                saved = note.copy(parent = parentId, chosenGone = false)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                log(error)
                notice = MeetingNotice.Message(workspace.message(error))
            }
        }
    }

    fun dismissSaved() {
        if (saveProblem is SaveProblem.Cleanup) return
        saved = null
        saveProblem = null
    }

    // endregion

    // region screen lifecycle, captions and player

    /** Stops working on the meeting at hand; it stays on this device with every finished step saved. */
    suspend fun putAside(): Boolean {
        if (isRecording || starting || saving) return false
        val active = Recording.state.value
        if (active.draft?.id == current?.id && active.phase != CapturePhase.Idle &&
            active.phase != CapturePhase.Finished && active.phase != CapturePhase.Error
        ) {
            return false
        }
        persistJob?.cancel()
        if (phase == MeetingPhase.Review) {
            val draft = current
            if (draft != null) {
                try {
                    store.save(draft)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    log(error)
                    notice = MeetingNotice.SaveFailed
                    return false
                }
            }
        }
        workJob?.cancel()
        workJob = null
        stopCaptions()
        player.pause()
        current = null
        wanted = null
        summaryProblem = null
        if (saveProblem !is SaveProblem.Cleanup) saveProblem = null
        approval = null
        agreedState = false
        startingFlag = false
        pendingStartToken = null
        deferredStartToken = null
        permissionRequest = null
        recordingPaused = false
        recordingInterrupted = false
        recordingReason = null
        silentInput = false
        phase = MeetingPhase.Setup
        refreshPendingNow()
        return true
    }

    fun screenOpened() {
        open = true
        visible = true
        alertsAllowed = NotificationManagerCompat.from(app).areNotificationsEnabled()
        prepare()
        updateCaptions()
    }

    fun screenClosed() {
        open = false
        visible = false
        stopCaptions()
        if (phase == MeetingPhase.Recording) {
            player.close()
        } else {
            player.pause()
        }
        if (starting || pendingStartToken != null || permissionRequest != null || deferredStartToken != null) {
            cancelPendingStart()
        }
        if (phase == MeetingPhase.Setup) {
            agreedState = false
            if (saveProblem !is SaveProblem.Cleanup) {
                saved = null
                saveProblem = null
            }
        }
    }

    fun onHostPause() {
        visible = false
        stopCaptions()
        player.pause()
        if (phase == MeetingPhase.Review) {
            val draft = current
            if (draft != null) {
                scope.launch(Dispatchers.Main.immediate) {
                    try {
                        store.save(draft)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                }
            }
        }
        if (permissionRequest == null && deferredStartToken == null &&
            (starting || pendingStartToken != null) && phase == MeetingPhase.Setup && !isRecording
        ) {
            cancelPendingStart()
        }
    }

    fun onHostResume() {
        visible = true
        val deferred = deferredStartToken
        if (deferred != null) {
            deferredStartToken = null
            if (canConfirmStart(deferred)) {
                startingFlag = true
                confirmStart(deferred)
            } else {
                startingFlag = false
                pendingStartToken = null
            }
        }
        updateCaptions()
    }

    fun setCaptions(on: Boolean) {
        captionsOn = on
        captionsFailed = false
        if (on) updateCaptions() else stopCaptions()
    }

    private fun stopCaptions() {
        captionsJob?.cancel()
        captionsJob = null
        captionsText = ""
        captionsFailed = false
    }

    private fun updateCaptions() {
        val state = Recording.state.value
        val draft = current
        val canRun = captionsOn && !captionsFailed && phase == MeetingPhase.Recording &&
            state.phase == CapturePhase.Running && !recordingPaused && !recordingInterrupted &&
            visible && draft != null && assets.state(draft.language).value is ModelState.Ready
        if (!canRun) {
            if (captionsJob != null || captionsText.isNotEmpty()) {
                captionsJob?.cancel()
                captionsJob = null
                captionsText = ""
            }
            return
        }
        if (captionsJob?.isActive == true) return
        val activeDraft = draft ?: return
        val job = scope.launch(Dispatchers.Main.immediate, start = CoroutineStart.LAZY) {
            var lastEnd = -1L
            try {
                while (isActive) {
                    val latest = Recording.state.value
                    if (!captionsOn || !visible || phase != MeetingPhase.Recording ||
                        latest.phase != CapturePhase.Running || latest.draft?.id != activeDraft.id
                    ) {
                        break
                    }
                    val end = latest.frames
                    if (end > 0 && end != lastEnd) {
                        lastEnd = end
                        try {
                            val text = withContext(Dispatchers.IO) {
                                speech.preview(store.audio(activeDraft.id), activeDraft.language, end)
                            }
                            if (captionsOn && visible && latest.draft?.id == activeDraft.id) {
                                captionsFailed = false
                                captionsText = text.takeLast(CAPTION_CHARS)
                            }
                        } catch (error: CancellationException) {
                            throw error
                        } catch (_: Throwable) {
                            captionsFailed = true
                            captionsText = ""
                            break
                        }
                    }
                    delay(PREVIEW_INTERVAL_MS)
                }
            } finally {
                if (captionsJob === coroutineContext[Job]) captionsJob = null
            }
        }
        captionsJob = job
        job.start()
    }

    private fun openPlayer(draft: Draft) {
        player.open(store.audio(draft.id))
    }

    // endregion

    private fun discardFiles(id: String) {
        scope.launch(Dispatchers.Main.immediate) {
            try {
                store.delete(id)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    private fun postMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else mainHandler.post(block)
    }

    private fun draftVersion(draft: Draft): String =
        "${draft.id}|${draft.language}|${draft.frames}|${draft.title}|${draft.frames}|${draft.lines?.size}|" +
            "${draft.lines?.hashCode()}|${draft.digest?.hashCode()}|${draft.stale}"

    companion object {
        private const val KEY_LANGUAGE = "language"
        private const val CAPTION_CHARS = 400
        private const val PREVIEW_INTERVAL_MS = 3_000L

        internal fun sanitizedEndpoint(baseUrl: String): String {
            val raw = baseUrl.trim()
            return try {
                val uri = URI(raw)
                val host = uri.host
                if (!host.isNullOrEmpty()) {
                    if (uri.port > 0) "$host:${uri.port}" else host
                } else {
                    raw.substringAfter("://").substringBefore("/").substringBefore("@")
                }
            } catch (_: Exception) {
                raw.substringAfter("://").substringBefore("/").substringBefore("@")
            }
        }
    }
}
