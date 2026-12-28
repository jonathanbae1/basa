package dev.basa.android.app

import android.animation.ValueAnimator
import android.app.NotificationManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.SharedPreferences
import android.os.Looper
import android.view.accessibility.AccessibilityManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.assistant.AssistantSession
import dev.basa.android.calendar.CalendarStore
import dev.basa.android.capture.CaptureQueue
import dev.basa.android.editor.FileExchange
import dev.basa.android.inbox.unreadCount
import dev.basa.android.meetings.MeetingSession
import dev.basa.android.settings.currentLanguage
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.shell.Sheet
import dev.basa.android.sync.HubSync
import dev.basa.android.tasks.Reminders
import dev.basa.android.tasks.TaskActions
import dev.basa.android.ui.Feedback
import java.io.File
import java.time.LocalDate
import java.util.UUID
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.max
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiAgentChange
import uniffi.basa_ffi.FfiChangeEvent
import uniffi.basa_ffi.FfiChangeOrigin
import uniffi.basa_ffi.FfiInboxEntry
import uniffi.basa_ffi.FfiPageNode
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiWorkspaceSettings
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.VaultHandle
import uniffi.basa_ffi.VaultSubscriber

data class SavedCapture(val id: String, val destination: String)

internal data class NoticeMessage(
    val id: Long,
    val message: String,
    val actionLabel: String?,
    val onAction: (() -> Unit)?,
)

internal fun vaultErrorMessage(application: BasaApplication, error: Throwable): String = when (error) {
    is VaultException.Io -> application.getString(dev.basa.android.R.string.foundation_failure_io, error.detail)
    is VaultException.InvalidArgument -> application.getString(dev.basa.android.R.string.foundation_failure_invalid_argument, error.detail)
    is VaultException.WriteRefused -> application.getString(dev.basa.android.R.string.foundation_failure_write_refused, error.detail)
    is VaultException.PageNotFound -> application.getString(dev.basa.android.R.string.foundation_failure_page_not_found)
    is VaultException.NotADirectory -> application.getString(dev.basa.android.R.string.foundation_failure_not_a_directory)
    is VaultException.Internal -> application.getString(dev.basa.android.R.string.foundation_failure_internal)
    is CancellationException -> application.getString(dev.basa.android.R.string.foundation_failure_generic)
    else -> {
        val raw = error.message
        if (raw.isNullOrBlank() || raw == "Unavailable" || raw == "Not open" || raw == "Not loaded" || raw == "Not mounted") {
            application.getString(dev.basa.android.R.string.foundation_failure_unavailable)
        } else {
            raw
        }
    }
}

class Workspace internal constructor(
    val application: BasaApplication, val workspaceId: String, val root: File,
    val stateKey: String, private val vault: VaultHandle
) {
    val scope: CoroutineScope = CoroutineScope(
        application.processScope.coroutineContext +
            SupervisorJob(application.processScope.coroutineContext[Job]) +
            Dispatchers.Main.immediate,
    )

    val navigator: Navigator by lazy { Navigator(this) }
    val sync: HubSync by lazy { HubSync(this) }
    val deviceSettings get() = application.deviceSettings
    val taskActions: TaskActions by lazy { TaskActions(this) }
    val taskPrefs: SharedPreferences get() = application.getSharedPreferences("tasks", Context.MODE_PRIVATE)
    val reminders: Reminders by lazy { Reminders(this) }
    val calendar: CalendarStore by lazy { CalendarStore(this) }
    val meetings: MeetingSession by lazy { MeetingSession(this) }
    val assistant: AssistantSession by lazy { AssistantSession(this) }

    private val lifecycleLock = Any()
    @Volatile private var closed = false
    private var editorAttached = false
    private var activeOperations = 0

    private var _generation by mutableStateOf(0uL)
    val generation: ULong get() = _generation
    private var _sharedGeneration by mutableStateOf(0L)
    val sharedGeneration: Long get() = _sharedGeneration

    private val eventFlow = MutableSharedFlow<FfiChangeEvent>(extraBufferCapacity = 64)
    val events: Flow<FfiChangeEvent> get() = eventFlow.asSharedFlow()

    private var _pages by mutableStateOf<List<FfiPageNode>>(emptyList())
    val pages: List<FfiPageNode> get() = _pages
    private var _favorites by mutableStateOf<List<String>>(emptyList())
    val favorites: List<String> get() = _favorites
    private var _recent by mutableStateOf<List<String>>(emptyList())
    val recent: List<String> get() = _recent
    private var _focusedFolder by mutableStateOf<String?>(null)
    val focusedFolder: String? get() = _focusedFolder

    private var _tasks by mutableStateOf<List<FfiTask>>(emptyList())
    val tasks: List<FfiTask> get() = _tasks
    private var _tasksFailure by mutableStateOf<String?>(null)
    val tasksFailure: String? get() = _tasksFailure

    private var _personal by mutableStateOf(FfiPersonalTasks(emptyList(), emptyList()))
    val personal: FfiPersonalTasks get() = _personal
    private var _personalReady by mutableStateOf(false)
    val personalReady: Boolean get() = _personalReady
    private var _personalFailure by mutableStateOf<String?>(null)
    val personalFailure: String? get() = _personalFailure

    private var _settings by mutableStateOf(FfiWorkspaceSettings(null, null, null, emptyList()))
    val settings: FfiWorkspaceSettings get() = _settings
    private var _settingsFailure by mutableStateOf<String?>(null)
    val settingsFailure: String? get() = _settingsFailure

    private var _agentChanges by mutableStateOf<List<FfiAgentChange>>(emptyList())
    val agentChanges: List<FfiAgentChange> get() = _agentChanges
    private var _inboxState by mutableStateOf<List<FfiInboxEntry>>(emptyList())
    val inboxState: List<FfiInboxEntry> get() = _inboxState
    private var _inboxReady by mutableStateOf(false)
    val inboxReady: Boolean get() = _inboxReady
    private var _inboxFailure by mutableStateOf<String?>(null)
    val inboxFailure: String? get() = _inboxFailure
    val unreadInbox: Int get() = if (_inboxReady) unreadCount(_agentChanges, _inboxState) else 0

    private var _working by mutableStateOf(false)
    val working: Boolean get() = _working
    private var _errorMessage by mutableStateOf<String?>(null)
    val errorMessage: String? get() = _errorMessage
    private val errorQueue = ArrayDeque<String>()

    private var _meetingNotesParent by mutableStateOf<String?>(null)
    val meetingNotesParent: String? get() = _meetingNotesParent
    private var _savedCapture by mutableStateOf<SavedCapture?>(null)
    val savedCapture: SavedCapture? get() = _savedCapture
    private var _readOnly by mutableStateOf(false)
    val readOnly: Boolean get() = _readOnly
    private var _preferencesVersion by mutableStateOf(0L)
    val preferencesVersion: Long get() = _preferencesVersion
    private var _editor by mutableStateOf<EditorPort?>(null)
    val editor: EditorPort? get() = _editor
    val editorPageId: String? get() = _editor?.pageId

    internal var activeNotice by mutableStateOf<NoticeMessage?>(null)
        private set
    private var captureNoticeId: Long? = null
    private val noticeIds = AtomicLong(0)

    private val mutationGate = Mutex()
    private data class FlushOperation(val port: EditorPort, val done: CompletableDeferred<Unit>)

    private val flushTask = mutableStateOf<FlushOperation?>(null)
    private var activationTask: CompletableDeferred<Unit>? = null
    private val refreshGate = Mutex()
    private val refreshRequested = AtomicLong(0)
    private val refreshCompleted = AtomicLong(0)
    private val refreshSignals = Channel<Unit>(Channel.CONFLATED)
    private val eventChannel = Channel<FfiChangeEvent>(Channel.UNLIMITED)
    private var subscriptionToken: ULong? = null

    private val subscriber = object : VaultSubscriber {
        override fun onEvent(event: FfiChangeEvent) {
            if (closed) return
            eventChannel.trySend(event)
        }
    }

    init {
        loadFoundationState()
        scope.launch {
            for (event in eventChannel) {
                handleEvent(event)
            }
        }
        scope.launch {
            for (signal in refreshSignals) {
                try {
                    refresh()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    report(error)
                }
            }
        }
    }

    internal fun foundationPrefs(): SharedPreferences = application.getSharedPreferences("foundation", Context.MODE_PRIVATE)

    private fun loadFoundationState() {
        val prefs = foundationPrefs()
        val rawRecent = prefs.getString("recent.$stateKey", null)
        if (rawRecent != null) {
            try {
                val array = JSONArray(rawRecent)
                val items = ArrayList<String>(array.length())
                for (i in 0 until array.length()) {
                    val value = array.optString(i)
                    if (value.isNotEmpty() && value !in items) items.add(value)
                }
                _recent = items.take(20)
            } catch (_: Exception) {
                // A lost recent list changes no note and is rebuilt as pages open.
            }
        }
        _focusedFolder = prefs.getString("focus.$stateKey", null)?.takeIf { it.isNotEmpty() }
        _meetingNotesParent = prefs.getString("meetingNotesParent.$stateKey", null)?.takeIf { it.isNotEmpty() }
    }

    private fun persistFoundation(key: String, value: String?) {
        scope.launch {
            val ok = withContext(Dispatchers.IO) {
                val editor = foundationPrefs().edit()
                if (value == null) editor.remove(key) else editor.putString(key, value)
                editor.commit()
            }
            if (!ok) {
                report(IllegalStateException(application.getString(dev.basa.android.R.string.foundation_save_confirm)))
            }
        }
    }

    private fun persistRecent() {
        val array = JSONArray()
        for (id in _recent) array.put(id)
        persistFoundation("recent.$stateKey", array.toString())
    }

    internal fun onVisitChanged() {
        onMainNow {
            _savedCapture = null
            val captureId = captureNoticeId
            if (captureId != null && activeNotice?.id == captureId) activeNotice = null
            captureNoticeId = null
        }
    }

    internal fun recordRecent(pageId: String) {
        onMainNow {
            if (page(pageId) == null) return@onMainNow
            val next = listOf(pageId) + _recent.filter { it != pageId }
            val bounded = next.take(20)
            if (bounded != _recent) {
                _recent = bounded
                persistRecent()
            }
        }
    }

    private fun onMainNow(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) block() else scope.launch { block() }
    }

    private fun enterOperation(): Boolean = synchronized(lifecycleLock) {
        if (closed) false else {
            activeOperations++
            true
        }
    }

    private fun leaveOperation() {
        synchronized(lifecycleLock) { activeOperations-- }
        application.maybeRetire(this)
    }

    /** Keeps the vault open while a write the editor accepted is still on its way to Rust. */
    internal fun enterEditorWrite(): Boolean = enterOperation()

    internal fun leaveEditorWrite() = leaveOperation()

    internal fun beginRetireIfIdle(): Boolean = synchronized(lifecycleLock) {
        if (closed || activeOperations > 0 || editorAttached) false else {
            closed = true
            true
        }
    }

    internal fun retire() {
        scope.cancel()
        application.processScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    subscriptionToken?.let { vault.unsubscribe(it) }
                    vault.close()
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                // The workspace is already gone from the UI; log for diagnosis and lose no data.
                android.util.Log.e("Basa", "Closing a workspace failed", error)
            }
        }
    }

    internal companion object {
        suspend fun open(application: BasaApplication, workspaceId: String, root: File, stateRoot: File): Workspace {
            val (vault, key) = withContext(Dispatchers.IO) {
                val opened = VaultHandle.openIn(root.path, stateRoot.path)
                opened to opened.stateKey()
            }
            val workspace = withContext(Dispatchers.Main.immediate) {
                Workspace(application, workspaceId, root, key, vault)
            }
            withContext(Dispatchers.IO) { workspace.startOnIo() }
            return workspace
        }
    }

    private data class Snapshot(
        val generation: ULong,
        val pages: List<FfiPageNode>,
        val favorites: List<String>,
        val tasks: List<FfiTask>?,
        val tasksFailure: String?,
        val personal: FfiPersonalTasks?,
        val personalFailure: String?,
        val settings: FfiWorkspaceSettings?,
        val settingsFailure: String?,
        val changes: List<FfiAgentChange>?,
        val inboxEntries: List<FfiInboxEntry>?,
        val inboxFailure: String?,
    )

    private suspend fun startOnIo() {
        subscriptionToken = vault.subscribe(subscriber)
        var snapshot = readSnapshot()
        var attempts = 0
        while (snapshot.generation != vault.indexGeneration() && attempts < 4) {
            snapshot = readSnapshot()
            attempts++
        }
        withContext(Dispatchers.Main.immediate) { publishSnapshot(snapshot) }
    }

    private fun readSnapshot(): Snapshot {
        val generation = vault.indexGeneration()
        val pages = vault.pageTree()
        val favorites = vault.favorites().map { it.id }
        var tasksFailure: String? = null
        val tasks = try {
            vault.tasks()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            tasksFailure = vaultErrorMessage(application, error)
            null
        }
        var personalFailure: String? = null
        val personal = try {
            vault.personalTasks()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            personalFailure = vaultErrorMessage(application, error)
            null
        }
        var settingsFailure: String? = null
        val settings = try {
            vault.workspaceSettings()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            settingsFailure = vaultErrorMessage(application, error)
            null
        }
        var inboxFailure: String? = null
        val changes = try {
            vault.agentChanges(0uL)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            inboxFailure = vaultErrorMessage(application, error)
            null
        }
        val entries = if (changes == null) {
            null
        } else {
            try {
                vault.inboxState()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                inboxFailure = vaultErrorMessage(application, error)
                null
            }
        }
        return Snapshot(
            generation, pages, favorites, tasks, tasksFailure,
            personal, personalFailure, settings, settingsFailure, changes, entries, inboxFailure,
        )
    }

    private fun publishSnapshot(snapshot: Snapshot) {
        val oldIds = _pages.map { it.id }.toSet()
        val newIds = snapshot.pages.map { it.id }.toSet()
        val sharedChanged =
            (snapshot.personal != null && snapshot.personal != _personal) ||
                (snapshot.settings != null && snapshot.settings != _settings) ||
                (snapshot.changes != null && snapshot.inboxEntries != null &&
                    (_agentChanges != snapshot.changes || _inboxState != snapshot.inboxEntries))
        _generation = snapshot.generation
        _pages = snapshot.pages
        _favorites = snapshot.favorites
        if (snapshot.tasks != null) _tasks = snapshot.tasks
        _tasksFailure = snapshot.tasksFailure
        if (snapshot.personal != null) {
            _personal = snapshot.personal
            _personalFailure = null
            _personalReady = true
        } else {
            _personalFailure = snapshot.personalFailure
            _personalReady = false
        }
        if (snapshot.settings != null) {
            _settings = snapshot.settings
            _settingsFailure = null
        } else {
            _settingsFailure = snapshot.settingsFailure
        }
        if (snapshot.changes != null && snapshot.inboxEntries != null) {
            _agentChanges = snapshot.changes
            _inboxState = snapshot.inboxEntries
            _inboxFailure = null
            _inboxReady = true
        } else {
            _inboxFailure = snapshot.inboxFailure
            _inboxReady = false
        }
        if (sharedChanged) _sharedGeneration += 1

        val nextRecent = _recent.filter { it in newIds }
        if (nextRecent != _recent) {
            _recent = nextRecent
            persistRecent()
        }
        val nextFocus = _focusedFolder?.takeIf { id -> snapshot.pages.any { it.id == id && it.isFolder } }
        if (nextFocus != _focusedFolder) {
            _focusedFolder = nextFocus
            persistFoundation("focus.$stateKey", nextFocus)
        }
        val nextParent = _meetingNotesParent?.takeIf { id -> snapshot.pages.any { it.id == id } }
        if (nextParent != _meetingNotesParent) {
            _meetingNotesParent = nextParent
            persistFoundation("meetingNotesParent.$stateKey", nextParent)
        }
        val removed = oldIds - newIds
        if (removed.isNotEmpty()) {
            navigator.prunePages(removed)
            pruneForRemoved(removed)
        }
    }

    private fun pruneForRemoved(removed: Set<String>) {
        if (_focusedFolder in removed) {
            _focusedFolder = null
            persistFoundation("focus.$stateKey", null)
        }
        if (_meetingNotesParent in removed) {
            _meetingNotesParent = null
            persistFoundation("meetingNotesParent.$stateKey", null)
        }
        val nextRecent = _recent.filterNot { it in removed }
        if (nextRecent != _recent) {
            _recent = nextRecent
            persistRecent()
        }
        if (_savedCapture?.id in removed) _savedCapture = null
    }

    private fun requestRefresh() {
        refreshSignals.trySend(Unit)
    }

    private suspend fun handleEvent(event: FfiChangeEvent) {
        if (event.generation > _generation) _generation = event.generation
        if (event.removed.isNotEmpty()) {
            val removed = event.removed.toSet()
            navigator.prunePages(removed)
            pruneForRemoved(removed)
        }
        _editor?.changed(event)
        try {
            eventFlow.emit(event)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            report(error)
        }
        requestRefresh()
        reminders.schedule()
        if (event.origin != FfiChangeOrigin.SYNC) scheduleSync()
    }

    suspend fun <T> perform(work: (VaultHandle) -> T): T {
        if (!enterOperation()) throw IllegalStateException(application.getString(dev.basa.android.R.string.foundation_workspace_unavailable))
        try {
            return withContext(Dispatchers.IO) { work(vault) }
        } finally {
            leaveOperation()
        }
    }

    suspend fun refresh() {
        val target = refreshRequested.incrementAndGet()
        while (refreshCompleted.get() < target) {
            refreshGate.withLock {
                if (refreshCompleted.get() >= target) return
                val request = refreshRequested.get()
                val snapshot = try {
                    withContext(Dispatchers.IO) { readSnapshot() }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    refreshCompleted.set(request)
                    report(error)
                    return
                }
                withContext(Dispatchers.Main.immediate) { publishSnapshot(snapshot) }
                refreshCompleted.set(request)
            }
        }
    }

    suspend fun reloadShared() {
        val personalResult = withContext(Dispatchers.IO) {
            try {
                Result.success(vault.personalTasks())
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                Result.failure<FfiPersonalTasks>(error)
            }
        }
        val settingsResult = withContext(Dispatchers.IO) {
            try {
                Result.success(vault.workspaceSettings())
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                Result.failure<FfiWorkspaceSettings>(error)
            }
        }
        withContext(Dispatchers.Main.immediate) {
            personalResult.fold(
                onSuccess = {
                    _personal = it
                    _personalFailure = null
                    _personalReady = true
                },
                onFailure = {
                    _personalFailure = vaultErrorMessage(application, it)
                    _personalReady = false
                },
            )
            settingsResult.fold(
                onSuccess = {
                    _settings = it
                    _settingsFailure = null
                },
                onFailure = { _settingsFailure = vaultErrorMessage(application, it) },
            )
            _sharedGeneration += 1
        }
        reminders.schedule()
    }

    suspend fun reloadInbox() {
        val result = withContext(Dispatchers.IO) {
            try {
                val changes = vault.agentChanges(0uL)
                val entries = vault.inboxState()
                Result.success(changes to entries)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                Result.failure<Pair<List<FfiAgentChange>, List<FfiInboxEntry>>>(error)
            }
        }
        withContext(Dispatchers.Main.immediate) {
            result.fold(
                onSuccess = { (changes, entries) ->
                    _agentChanges = changes
                    _inboxState = entries
                    _inboxFailure = null
                    _inboxReady = true
                },
                onFailure = {
                    _inboxFailure = vaultErrorMessage(application, it)
                    _inboxReady = false
                },
            )
            _sharedGeneration += 1
        }
    }

    suspend fun refreshAfterSync(inboxChanged: Boolean) {
        reloadShared()
        reloadInbox()
        refresh()
        withContext(Dispatchers.Main.immediate) { _editor?.reconcile() }
        reminders.settle()
    }

    suspend fun activate() {
        val started = CompletableDeferred<Unit>()
        val existing = withContext(Dispatchers.Main.immediate) {
            val current = activationTask
            if (current == null) {
                activationTask = started
                null
            } else {
                current
            }
        }
        if (existing != null) {
            existing.await()
            return
        }
        try {
            try {
                sync.initialize()
                CaptureQueue.activate(this, navigator)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                report(error)
            }
            calendar.resume()
            sync.foreground(true)
            reloadShared()
            var exchangeError: Throwable? = null
            try {
                sync.synchronize()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                exchangeError = error
            }
            var refreshError: Throwable? = null
            try {
                refreshAfterSync(true)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                refreshError = error
            }
            try {
                reminders.settle()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                report(error)
            }
            exchangeError?.let { report(it) }
            refreshError?.let { report(it) }
            started.complete(Unit)
        } catch (error: CancellationException) {
            started.completeExceptionally(error)
            throw error
        } catch (error: Throwable) {
            report(error)
            started.completeExceptionally(error)
            throw error
        } finally {
            withContext(NonCancellable + Dispatchers.Main.immediate) {
                if (activationTask === started) activationTask = null
            }
        }
    }

    fun scheduleSync() {
        sync.edited()
    }

    fun report(error: Throwable) {
        if (error is CancellationException) throw error
        val text = message(error)
        onMainNow {
            application.emitFeedback(Feedback.Error)
            if (_errorMessage == null) {
                _errorMessage = text
            } else if (_errorMessage != text && errorQueue.lastOrNull() != text) {
                errorQueue.addLast(text)
            }
        }
    }

    fun message(error: Throwable): String = vaultErrorMessage(application, error)

    fun dismissError() {
        onMainNow {
            _errorMessage = if (errorQueue.isEmpty()) null else errorQueue.removeFirst()
        }
    }

    fun notice(message: String, actionLabel: String? = null, durationMs: Long = 4000L, onAction: (() -> Unit)? = null) {
        showNotice(message, actionLabel, durationMs, onAction, captureId = null)
    }

    private fun showNotice(
        message: String,
        actionLabel: String?,
        durationMs: Long,
        onAction: (() -> Unit)?,
        captureId: String?,
    ) {
        val id = noticeIds.incrementAndGet()
        val accessible = (application.getSystemService(Context.ACCESSIBILITY_SERVICE) as? AccessibilityManager)
            ?.let { it.isEnabled && it.isTouchExplorationEnabled } == true
        val duration = if (accessible) max(durationMs, if (durationMs <= 4000L) 8000L else 20000L) else durationMs
        onMainNow {
            activeNotice = NoticeMessage(id, message, actionLabel, onAction)
            if (captureId != null) captureNoticeId = id else if (captureNoticeId != null) captureNoticeId = null
        }
        scope.launch {
            delay(duration)
            if (activeNotice?.id == id) {
                activeNotice = null
                if (captureNoticeId == id) {
                    if (_savedCapture?.id == captureId) _savedCapture = null
                    captureNoticeId = null
                }
            }
        }
    }

    internal fun dismissNotice(id: Long) {
        onMainNow {
            if (activeNotice?.id == id) activeNotice = null
            if (captureNoticeId == id) {
                _savedCapture = null
                captureNoticeId = null
            }
        }
    }

    fun captureSaved(id: String, destination: String) {
        onMainNow { _savedCapture = SavedCapture(id, destination) }
        val text = application.getString(dev.basa.android.R.string.foundation_capture_saved, destination)
        val action = application.getString(dev.basa.android.R.string.foundation_open)
        showNotice(
            text, action, 3000L,
            onAction = {
                if (_savedCapture?.id == id) _savedCapture = null
                navigator.arrive { navigator.open(id) }
            },
            captureId = id,
        )
    }

    fun focus(folderId: String?) {
        val valid = if (folderId == null) null else page(folderId)?.takeIf { it.isFolder }?.id
        onMainNow {
            if (_focusedFolder == valid) return@onMainNow
            _focusedFolder = valid
            persistFoundation("focus.$stateKey", valid)
        }
    }

    fun setMeetingNotesParent(parentId: String?) {
        val valid = if (parentId == null) null else page(parentId)?.id
        onMainNow {
            if (_meetingNotesParent == valid) return@onMainNow
            _meetingNotesParent = valid
            persistFoundation("meetingNotesParent.$stateKey", valid)
        }
    }

    fun page(id: String?): FfiPageNode? = if (id == null) null else _pages.firstOrNull { it.id == id }

    fun title(id: String): String =
        page(id)?.title?.takeIf { it.isNotBlank() } ?: application.getString(dev.basa.android.R.string.foundation_page_untitled)

    fun ancestors(id: String): List<FfiPageNode> {
        val list = _pages
        val index = list.indexOfFirst { it.id == id }
        if (index < 0) return emptyList()
        var parent = list[index].parentId
        val result = ArrayList<FfiPageNode>()
        for (i in index - 1 downTo 0) {
            val candidate = list[i]
            if (candidate.id == parent) {
                result.add(candidate)
                parent = candidate.parentId
            }
            if (parent == null) break
        }
        result.reverse()
        return result
    }

    fun descendants(id: String): List<FfiPageNode> {
        val list = _pages
        val index = list.indexOfFirst { it.id == id }
        if (index < 0) return emptyList()
        val depth = list[index].depth
        val result = ArrayList<FfiPageNode>()
        for (i in index + 1 until list.size) {
            if (list[i].depth <= depth) break
            result.add(list[i])
        }
        return result
    }

    fun outermost(ids: List<String>): List<String> {
        if (ids.isEmpty()) return emptyList()
        val chosen = ids.toSet()
        val result = ArrayList<String>()
        for (node in _pages) {
            if (node.id !in chosen) continue
            if (ancestors(node.id).none { it.id in chosen }) result.add(node.id)
        }
        return result
    }

    fun attachEditor(port: EditorPort) {
        onMainNow {
            if (_editor === port) return@onMainNow
            synchronized(lifecycleLock) { editorAttached = true }
            _editor = port
        }
    }

    fun detachEditor(port: EditorPort) {
        onMainNow {
            if (_editor !== port) return@onMainNow
            _editor = null
            synchronized(lifecycleLock) { editorAttached = false }
            application.maybeRetire(this@Workspace)
        }
    }

    suspend fun flushEditor() {
        while (true) {
            var join: CompletableDeferred<Unit>? = null
            var waitFor: CompletableDeferred<Unit>? = null
            var started: CompletableDeferred<Unit>? = null
            var port: EditorPort? = null
            withContext(Dispatchers.Main.immediate) {
                val active = _editor ?: return@withContext
                val existing = flushTask.value
                if (existing != null) {
                    if (existing.port === active) join = existing.done else waitFor = existing.done
                    return@withContext
                }
                val done = CompletableDeferred<Unit>()
                flushTask.value = FlushOperation(active, done)
                started = done
                port = active
            }
            val joined = join
            if (joined != null) {
                joined.await()
                return
            }
            val other = waitFor
            if (other != null) {
                runCatching { other.await() }
                continue
            }
            val job = started ?: return
            val target = port ?: return
            if (!enterOperation()) {
                withContext(Dispatchers.Main.immediate) { if (flushTask.value?.done === job) flushTask.value = null }
                job.completeExceptionally(
                    IllegalStateException(application.getString(dev.basa.android.R.string.foundation_workspace_unavailable)),
                )
                job.await()
                return
            }
            application.processScope.launch {
                try {
                    target.flush()
                    job.complete(Unit)
                } catch (error: CancellationException) {
                    job.completeExceptionally(error)
                    throw error
                } catch (error: Throwable) {
                    job.completeExceptionally(error)
                } finally {
                    leaveOperation()
                    withContext(NonCancellable + Dispatchers.Main.immediate) {
                        if (flushTask.value?.done === job) flushTask.value = null
                    }
                }
            }
            job.await()
            return
        }
    }

    suspend fun selectedText(pageId: String): String? {
        val port = withContext(Dispatchers.Main.immediate) { _editor }
        if (port == null || port.pageId != pageId) return null
        return port.selectedText()?.takeIf { it.isNotBlank() }
    }

    suspend fun insertMarkdown(pageId: String, markdown: String): Boolean {
        val port = withContext(Dispatchers.Main.immediate) { _editor }
        if (port == null || port.pageId != pageId) return false
        val current = navigator.route as? Route.Page
        if (current?.pageId != pageId) return false
        val inserted = port.insertMarkdown(markdown)
        if (inserted) flushEditor()
        return inserted
    }

    private fun requireEditor(pageId: String): EditorPort {
        val current = navigator.route as? Route.Page
        val port = _editor
        if (current?.pageId != pageId || port == null || port.pageId != pageId) {
            throw VaultException.WriteRefused(application.getString(dev.basa.android.R.string.foundation_editor_not_current))
        }
        return port
    }

    suspend fun fillPage(pageId: String, fields: JSONObject) {
        pageAction {
            val port = withContext(Dispatchers.Main.immediate) { requireEditor(pageId) }
            port.fill(fields)
        }
    }

    suspend fun printPage(pageId: String, title: String) {
        pageAction {
            val port = withContext(Dispatchers.Main.immediate) { requireEditor(pageId) }
            port.print(title)
        }
    }

    suspend fun revealProperties(pageId: String) {
        val route = navigator.route
        if (route !is Route.Page || route.pageId != pageId || navigator.editingFolderNote) {
            if (navigator.editingFolderNote) navigator.editFolderNote(false)
            if (route !is Route.Page || route.pageId != pageId) navigator.open(pageId)
        }
        val found = withTimeoutOrNull(5000L) {
            while (true) {
                val port = withContext(Dispatchers.Main.immediate) { _editor }
                if (port != null && port.pageId == pageId) {
                    port.scrollToTop()
                    return@withTimeoutOrNull true
                }
                delay(50L)
            }
            @Suppress("UNREACHABLE_CODE")
            false
        }
        if (found == null) {
            throw VaultException.WriteRefused(application.getString(dev.basa.android.R.string.foundation_editor_not_ready))
        }
    }

    private suspend fun deviceId(): String = withContext(Dispatchers.IO) {
        val prefs = foundationPrefs()
        prefs.getString("device_id", null)?.takeIf { it.isNotBlank() } ?: run {
            val id = UUID.randomUUID().toString()
            if (!prefs.edit().putString("device_id", id).commit()) {
                throw VaultException.WriteRefused(application.getString(dev.basa.android.R.string.foundation_save_confirm))
            }
            id
        }
    }

    private suspend fun buildPreferences(stored: JSONObject?): JSONObject {
        val merged = mergeEditorPreferences(defaultEditorPreferences(), stored ?: JSONObject())
        val look = deviceSettings.look.value
        merged.put("theme", look.mode)
        val palette = look.active
        if (palette == null) {
            merged.put("colorTheme", JSONObject.NULL)
        } else {
            val tokens = JSONObject()
            for ((key, value) in palette.tokens) tokens.put(key, value)
            merged.put(
                "colorTheme",
                JSONObject()
                    .put("id", palette.id)
                    .put("name", palette.name)
                    .put("appearance", palette.appearance)
                    .put("tokens", tokens),
            )
        }
        val language = currentLanguage()
        val locale = if (language == "system") {
            val configurationLocale = application.resources.configuration.locales[0]
            if (configurationLocale.language == "ko") "ko" else "en"
        } else if (language == "ko") "ko" else "en"
        merged.put("locale", locale)
        merged.put("localeSystem", language == "system")
        merged.put("vaultKey", stateKey)
        merged.put("canOpenPageInNewTab", false)
        merged.put("reduceMotion", !ValueAnimator.areAnimatorsEnabled())
        merged.put("deviceId", deviceId())
        val notifications = application.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        merged.put("notificationsAllowed", notifications?.areNotificationsEnabled() ?: false)
        _readOnly = merged.optBoolean("readingMode", false)
        return merged
    }

    suspend fun editorPreferences(): JSONObject {
        val stored = deviceSettings.editorValues(stateKey)
        return buildPreferences(stored)
    }

    suspend fun setEditorPreferences(patch: JSONObject): JSONObject {
        val filtered = JSONObject()
        val keys = patch.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            if (key in hostOnlyPreferenceKeys) {
                throw VaultException.WriteRefused(application.getString(dev.basa.android.R.string.foundation_failure_host_preference))
            }
            filtered.put(key, patch.get(key))
        }
        val previousReadOnly = _readOnly
        val stored = deviceSettings.patchEditor(stateKey, filtered)
        val result = buildPreferences(stored)
        withContext(Dispatchers.Main.immediate) {
            _preferencesVersion += 1
            if (previousReadOnly != _readOnly) _editor?.updateAppearance()
        }
        return result
    }

    suspend fun preferencesChanged() {
        withContext(Dispatchers.Main.immediate) {
            _preferencesVersion += 1
            _editor?.updateAppearance()
        }
    }

    suspend fun propertyTypes(): Map<String, String> =
        readPropertyTypes(root.path, application.getString(dev.basa.android.R.string.foundation_failure_corrupt_properties))

    suspend fun writePropertyTypes(types: Map<String, String>) {
        writePropertyTypes(root.path, types, application.getString(dev.basa.android.R.string.foundation_failure_corrupt_properties))
        scheduleSync()
    }

    suspend fun <T> pageAction(work: suspend () -> T): T {
        if (!mutationGate.tryLock()) {
            throw VaultException.WriteRefused(application.getString(dev.basa.android.R.string.foundation_failure_busy))
        }
        withContext(Dispatchers.Main.immediate) { _working = true }
        var value: Any? = null
        var primary: Throwable? = null
        try {
            flushEditor()
            value = work()
        } catch (error: Throwable) {
            primary = error
        }
        try {
            settle()
        } catch (error: CancellationException) {
            if (primary == null) primary = error
        } catch (error: Throwable) {
            if (primary == null) primary = error else report(error)
        }
        withContext(NonCancellable) {
            withContext(Dispatchers.Main.immediate) {
                _working = false
                mutationGate.unlock()
            }
        }
        application.maybeRetire(this)
        primary?.let { throw it }
        @Suppress("UNCHECKED_CAST")
        return value as T
    }

    suspend fun execute(commands: List<JSONObject>, bases: Map<String, String?> = emptyMap()): JSONObject =
        pageAction { perform { it.applyCommands(commands, bases) } }

    suspend fun settle() {
        refresh()
        withContext(Dispatchers.Main.immediate) { _editor?.reconcile() }
    }

    suspend fun storePersonal(before: FfiPersonalTasks, after: FfiPersonalTasks) {
        var failure: Throwable? = null
        try {
            pageAction { perform { it.personalSave(before, after) } }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            failure = error
        }
        reloadShared()
        if (failure != null) throw failure
        scheduleSync()
    }

    suspend fun storeSettings(before: FfiWorkspaceSettings, after: FfiWorkspaceSettings) {
        if (before == after) return
        var failure: Throwable? = null
        try {
            pageAction { perform { it.saveWorkspaceSettings(before, after) } }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            failure = error
        }
        reloadShared()
        if (failure != null) throw failure
        application.updateWorkspaceName(workspaceId, _settings.name ?: application.getString(dev.basa.android.R.string.foundation_workspace_default_name))
        scheduleSync()
    }

    suspend fun movePages(ids: List<String>, parentId: String?) {
        val roots = outermost(ids)
        if (roots.isEmpty()) return
        if (parentId != null && (parentId in roots || roots.any { rootId -> descendants(rootId).any { it.id == parentId } })) {
            throw VaultException.WriteRefused(application.getString(dev.basa.android.R.string.foundation_failure_move_self))
        }
        val commands = roots.map { id -> moveCommand(id, parentId) }
        pageAction { perform { it.applyCommands(commands) } }
    }

    private fun unlockAndRetire() {
        _working = false
        mutationGate.unlock()
        application.maybeRetire(this)
    }

    fun act(action: suspend () -> Unit) {
        if (!mutationGate.tryLock()) return
        onMainNow { _working = true }
        scope.launch {
            var primary: Throwable? = null
            try {
                flushEditor()
                action()
            } catch (error: CancellationException) {
                primary = error
                throw error
            } catch (error: Throwable) {
                primary = error
                report(error)
            } finally {
                try {
                    settle()
                } catch (error: CancellationException) {
                    if (primary == null) primary = error
                } catch (error: Throwable) {
                    if (primary == null) primary = error else report(error)
                }
                unlockAndRetire()
            }
        }
    }

    fun change(
        commands: List<JSONObject>,
        feedback: ChangeFeedback = ChangeFeedback.Success,
        after: () -> Unit = {},
    ) {
        if (!mutationGate.tryLock()) return
        onMainNow { _working = true }
        scope.launch {
            var success = false
            var primary: Throwable? = null
            try {
                flushEditor()
                perform { it.applyCommands(commands) }
                success = true
            } catch (error: CancellationException) {
                primary = error
                throw error
            } catch (error: Throwable) {
                primary = error
                report(error)
            } finally {
                try {
                    settle()
                } catch (error: CancellationException) {
                    if (primary == null) primary = error
                } catch (error: Throwable) {
                    if (primary == null) primary = error else report(error)
                }
                unlockAndRetire()
            }
            if (success) {
                application.emitFeedback(feedback.toUi())
                try {
                    after()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    report(error)
                }
            }
        }
    }

    private fun <T> launchAction(after: (T) -> Unit = {}, action: suspend () -> T) {
        if (!mutationGate.tryLock()) return
        onMainNow { _working = true }
        scope.launch {
            var result: T? = null
            var success = false
            var primary: Throwable? = null
            try {
                flushEditor()
                result = action()
                success = true
            } catch (error: CancellationException) {
                primary = error
                throw error
            } catch (error: Throwable) {
                primary = error
                report(error)
            } finally {
                try {
                    settle()
                } catch (error: CancellationException) {
                    if (primary == null) primary = error
                } catch (error: Throwable) {
                    if (primary == null) primary = error else report(error)
                }
                unlockAndRetire()
            }
            if (success) {
                @Suppress("UNCHECKED_CAST")
                try {
                    after(result as T)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    report(error)
                }
            }
        }
    }

    private fun ChangeFeedback.toUi(): Feedback = when (this) {
        ChangeFeedback.Selection -> Feedback.Selection
        ChangeFeedback.Success -> Feedback.Success
        ChangeFeedback.Warning -> Feedback.Warning
        ChangeFeedback.Snap -> Feedback.Snap
    }

    fun rename(id: String, title: String) {
        change(listOf(renameCommand(id, title)), ChangeFeedback.Selection)
    }

    fun duplicate(id: String) {
        val copy = newPageId()
        change(listOf(duplicateCommand(id, copy)), ChangeFeedback.Success) { navigator.open(copy) }
    }

    fun shift(id: String, step: Int) {
        val target = page(id) ?: return
        val siblings = _pages.filter { it.parentId == target.parentId }
        val index = siblings.indexOfFirst { it.id == id }
        if (index < 0 || index + step !in siblings.indices) return
        launchAction(after = { application.emitFeedback(Feedback.Selection) }) {
            perform { it.reorder(id, (index + step).toUInt()) }
        }
    }

    fun reorder(id: String, newIndex: Int) {
        val target = page(id) ?: return
        val siblings = _pages.filter { it.parentId == target.parentId }
        if (newIndex !in siblings.indices) return
        launchAction(after = { application.emitFeedback(Feedback.Selection) }) {
            perform { it.reorder(id, newIndex.toUInt()) }
        }
    }

    fun trash(ids: List<String>) {
        val roots = outermost(ids)
        if (roots.isEmpty()) return
        val gone = mutableSetOf<String>()
        for (id in roots) {
            gone.add(id)
            for (node in descendants(id)) gone.add(node.id)
        }
        change(roots.map(::trashCommand), ChangeFeedback.Warning) {
            if (_focusedFolder in gone) focus(null)
            if (_meetingNotesParent in gone) setMeetingNotesParent(null)
            navigator.forcePrunePages(gone)
        }
    }

    fun pin(ids: List<String>, pinned: Boolean) {
        if (ids.isEmpty()) return
        change(ids.map { favoriteCommand(it, pinned) }, ChangeFeedback.Selection)
    }

    fun toggleFavorite(id: String) {
        pin(listOf(id), id !in _favorites)
    }

    fun setFolder(id: String, folder: Boolean) {
        change(listOf(folderCommand(id, folder))) {
            if (!folder && _focusedFolder == id) focus(null)
        }
    }

    fun setIcon(id: String, icon: String?) {
        change(listOf(iconCommand(id, icon)), ChangeFeedback.Selection)
    }

    fun setCover(id: String, cover: String?) {
        change(listOf(coverCommand(id, cover)), ChangeFeedback.Selection)
    }

    fun newPage(parentId: String? = null) {
        val id = newPageId()
        change(
            listOf(command("page.create", JSONObject().put("id", id).put("parentId", parentId ?: JSONObject.NULL))),
        ) { navigator.open(id, fresh = true) }
    }

    fun newDatabase(parentId: String? = null) {
        val id = newPageId()
        val title = application.getString(dev.basa.android.R.string.foundation_new_database_title)
        val viewName = application.getString(dev.basa.android.R.string.foundation_new_database_view)
        change(listOf(databaseCreateCommand(id, parentId, title, viewName))) {
            navigator.open(id)
        }
    }

    fun newFolder(title: String, parentId: String? = null) {
        val id = newPageId()
        val commands = listOf(
            command(
                "page.create",
                JSONObject().put("id", id).put("parentId", parentId ?: JSONObject.NULL).put("title", title),
            ),
            command("page.setFolder", JSONObject().put("id", id).put("folder", true)),
        )
        change(commands) { navigator.open(id) }
    }

    fun today() {
        dailyNote(LocalDate.now().toString())
    }

    fun dailyNote(date: String) {
        launchAction(after = { pageId: String -> navigator.open(pageId) }) {
            perform { it.today(date).pageId }
        }
    }

    fun saveAsTemplate(id: String) {
        val copy = newPageId()
        change(listOf(templateCommand(copy, id))) { navigator.go(Route.Templates) }
    }

    private fun copyToClipboard(label: String, text: String) {
        val manager = application.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        manager.setPrimaryClip(ClipData.newPlainText(label, text))
    }

    fun copyLink(id: String) {
        onMainNow {
            copyToClipboard(application.getString(dev.basa.android.R.string.foundation_link_label), "basa://page/$id")
            application.emitFeedback(Feedback.Success)
        }
    }

    fun copyMarkdown(id: String) {
        launchAction {
            val body = perform { it.pageMarkdown(id) }
            withContext(Dispatchers.Main.immediate) {
                copyToClipboard(application.getString(dev.basa.android.R.string.foundation_page), body)
                application.emitFeedback(Feedback.Success)
            }
        }
    }

    fun shareText(id: String) {
        launchAction {
            val body = perform { it.pageMarkdown(id) }
            val heading = title(id)
            val text = if (body.isEmpty()) heading else "$heading\n\n$body"
            FileExchange.shareText(application, text)
        }
    }

    fun exportMarkdown(id: String) {
        launchAction {
            val file = FileExchange.exportMarkdown(this@Workspace, id)
            FileExchange.shareFile(application, file)
        }
    }

    fun exportPdf(id: String) {
        launchAction {
            val port = withContext(Dispatchers.Main.immediate) { requireEditor(id) }
            port.print(title(id))
        }
    }

    fun askAssistant(pageId: String? = null) {
        if (mutationGate.isLocked || navigator.navigating || navigator.sheet is Sheet.Assistant) return
        scope.launch {
            val selection = if (pageId == null) null else selectedText(pageId)
            if (!mutationGate.tryLock()) return@launch
            _working = true
            var primary: Throwable? = null
            try {
                flushEditor()
                assistant.open(pageId, selection, null)
                navigator.show(Sheet.Assistant)
            } catch (error: CancellationException) {
                primary = error
                throw error
            } catch (error: Throwable) {
                primary = error
                report(error)
            } finally {
                try {
                    settle()
                } catch (error: CancellationException) {
                    if (primary == null) primary = error
                } catch (error: Throwable) {
                    if (primary == null) primary = error else report(error)
                }
                unlockAndRetire()
            }
        }
    }

    fun askAssistant(pageId: String, prompt: String, context: JSONObject) {
        if (mutationGate.isLocked || navigator.navigating || navigator.sheet is Sheet.Assistant) return
        val current = navigator.route
        if (current !is Route.Page || current.pageId != pageId) return
        val attached = try {
            when {
                context.length() == 0 -> null
                context.length() == 1 && context.opt("selection") is String ->
                    context.optString("selection").takeIf { it.isNotBlank() }
                else -> sortedIndentedJson(context)
            }
        } catch (error: Throwable) {
            report(error)
            return
        }
        launchAction {
            assistant.open(pageId, attached, prompt)
            navigator.show(Sheet.Assistant)
        }
    }

    fun recordMeeting() {
        if (mutationGate.isLocked || navigator.navigating) return
        navigator.openRouteThenShow(Route.Meetings, Sheet.Meeting)
    }
}
