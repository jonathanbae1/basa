package dev.basa.android.app

import android.app.Application
import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.basa.android.R
import dev.basa.android.capture.CaptureQueue
import dev.basa.android.settings.DeviceSettings
import dev.basa.android.sync.SyncStore
import dev.basa.android.ui.Feedback
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.VaultHandle

data class WorkspaceInfo(val id: String, val name: String, val lastOpenedMs: Long)

val Context.basaApplication: BasaApplication
    get() = applicationContext as BasaApplication

class BasaApplication : Application() {
    val processScope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    internal val screen = ScreenPresence()

    /** True once, on the first run of a fresh install, when the introduction should open. */
    internal fun takeGuidePending(): Boolean {
        val prefs = getSharedPreferences("foundation", Context.MODE_PRIVATE)
        if (!prefs.getBoolean(WorkspaceRegistry.GUIDE_PENDING, false)) return false
        prefs.edit().remove(WorkspaceRegistry.GUIDE_PENDING).apply()
        return true
    }

    private var _workspace by mutableStateOf<Workspace?>(null)
    val workspace: Workspace? get() = _workspace
    private var _openingFailure by mutableStateOf<String?>(null)
    val openingFailure: String? get() = _openingFailure
    private var _workspaces by mutableStateOf<List<WorkspaceInfo>>(emptyList())
    val workspaces: List<WorkspaceInfo> get() = _workspaces

    val syncStore: SyncStore by lazy { SyncStore(this) }
    val deviceSettings: DeviceSettings by lazy { DeviceSettings(syncStore, this) }

    internal val feedbackEvents = MutableSharedFlow<Feedback>(extraBufferCapacity = 16)
    internal fun emitFeedback(kind: Feedback) {
        feedbackEvents.tryEmit(kind)
    }

    internal var pendingNavState: Bundle? = null
    internal var fullyDrawnReported: Boolean = false
    private val pendingArrivals = ArrayDeque<Intent>()
    private var pendingError: Throwable? = null

    internal fun queueArrival(intent: Intent) {
        pendingArrivals.addLast(intent)
        _workspace?.let { deliverPending(it) }
    }

    internal fun reportWhenReady(error: Throwable) {
        val live = _workspace
        if (live != null) live.report(error) else pendingError = error
    }

    private fun deliverPending(workspace: Workspace) {
        pendingNavState?.let { state ->
            pendingNavState = null
            workspace.navigator.restore(state)
        }
        pendingError?.let { error ->
            pendingError = null
            workspace.report(error)
        }
        while (pendingArrivals.isNotEmpty()) {
            handleArrival(pendingArrivals.removeFirst(), workspace)
        }
    }

    private class OpenEntry(val workspace: Workspace) {
        var leases: Int = 0
        var foreground: Boolean = false
    }

    private val registry = WorkspaceRegistry(this)
    private val entriesLock = Any()
    private val entries = mutableMapOf<String, OpenEntry>()
    private val opening = mutableMapOf<String, CompletableDeferred<Workspace>>()
    private val activeOpenLock = Any()
    private var activeOpen: Deferred<Workspace>? = null
    private val switchLock = Mutex()

    override fun onCreate() {
        super.onCreate()
        CaptureQueue.init(this)
        processScope.launch {
            try {
                awaitWorkspace()
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                // openingFailure is the state the launcher shows with Retry.
            }
        }
    }

    suspend fun awaitWorkspace(): Workspace {
        _workspace?.let { return it }
        val job = synchronized(activeOpenLock) {
            val existing = activeOpen
            if (existing != null && existing.isActive) {
                existing
            } else {
                processScope.async { openActiveInternal() }.also { activeOpen = it }
            }
        }
        return try {
            job.await()
        } finally {
            synchronized(activeOpenLock) { if (activeOpen === job) activeOpen = null }
        }
    }

    private suspend fun openActiveInternal(): Workspace {
        try {
            deviceSettings.load()
            val currentRegistry = loadRegistry()
            val activeId = currentRegistry.active
            val entry = currentRegistry.entries.firstOrNull { it.id == activeId }
                ?: throw IllegalStateException(getString(R.string.foundation_workspace_corrupt))
            val lease = acquire(entry, foreground = true)
            try {
                updateRegistry { latest ->
                    latest.copy(
                        entries = latest.entries.map {
                            if (it.id == activeId) it.copy(lastOpenedMs = System.currentTimeMillis()) else it
                        },
                        recent = (listOf(activeId) + latest.recent).distinct().take(20),
                    )
                }
            } catch (error: Throwable) {
                releaseLease(activeId, foreground = true)
                throw error
            }
            withContext(Dispatchers.Main.immediate) {
                _workspace = lease.workspace
                _openingFailure = null
                deliverPending(lease.workspace)
            }
            activateForeground(lease.workspace)
            return lease.workspace
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            val text = failureText(error)
            withContext(Dispatchers.Main.immediate) { _openingFailure = text }
            throw error
        }
    }

    suspend fun <T> withWorkspace(workspaceId: String, work: suspend (Workspace) -> T): T {
        val currentRegistry = loadRegistry()
        val entry = currentRegistry.entries.firstOrNull { it.id == workspaceId }
            ?: throw IllegalStateException(getString(R.string.foundation_workspace_unavailable))
        val lease = acquire(entry, foreground = false)
        return try {
            work(lease.workspace)
        } finally {
            releaseLease(workspaceId, foreground = false)
        }
    }

    suspend fun createWorkspace(name: String): String {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) throw IllegalStateException(getString(R.string.foundation_workspace_name_required))
        loadRegistry()
        val id = UUID.randomUUID().toString()
        val root = registry.rootFor(id)
        val parent = root.parentFile
        if (parent != null && !parent.exists() && !parent.mkdirs()) {
            throw IllegalStateException(getString(R.string.foundation_workspace_failed))
        }
        if (!root.mkdir()) throw IllegalStateException(getString(R.string.foundation_workspace_failed))
        try {
            withContext(Dispatchers.IO) {
                val vault = VaultHandle.openIn(root.path, registry.stateRoot().path)
                try {
                    val before = vault.workspaceSettings()
                    vault.saveWorkspaceSettings(before, before.copy(name = trimmed))
                } finally {
                    vault.close()
                }
            }
            updateRegistry { latest ->
                latest.copy(
                    entries = latest.entries + RegisteredWorkspace(id, trimmed, System.currentTimeMillis()),
                    recent = (listOf(id) + latest.recent).distinct().take(20),
                )
            }
            return id
        } catch (error: Throwable) {
            root.deleteRecursively()
            throw error
        }
    }

    suspend fun switchWorkspace(workspaceId: String) {
        processScope.async {
            switchLock.withLock { switchWorkspaceLocked(workspaceId) }
        }.await()
    }

    private suspend fun switchWorkspaceLocked(workspaceId: String) {
        val currentRegistry = loadRegistry()
        val targetEntry = currentRegistry.entries.firstOrNull { it.id == workspaceId }
            ?: throw IllegalStateException(getString(R.string.foundation_workspace_unavailable))
        val current = withContext(Dispatchers.Main.immediate) { _workspace }
        if (current?.workspaceId == workspaceId) return
        if (current != null) {
            val blocked = withContext(Dispatchers.Main.immediate) {
                current.working || current.meetings.isActive || current.meetings.starting ||
                    current.meetings.busy || current.navigator.hasDirtyDrafts || current.navigator.navigating
            }
            if (blocked) throw IllegalStateException(getString(R.string.foundation_workspace_switching_busy))
            withContext(Dispatchers.Main.immediate) { current.assistant.leaveVault() }
            current.flushEditor()
        }
        val target = acquire(targetEntry, foreground = true)
        try {
            updateRegistry { latest ->
                latest.copy(
                    active = workspaceId,
                    entries = latest.entries.map {
                        if (it.id == workspaceId) it.copy(lastOpenedMs = System.currentTimeMillis()) else it
                    },
                    recent = (listOf(workspaceId) + latest.recent).distinct().take(20),
                )
            }
        } catch (error: Throwable) {
            releaseLease(workspaceId, foreground = true)
            throw error
        }
        withContext(Dispatchers.Main.immediate) {
            _workspace = target.workspace
            _openingFailure = null
            deliverPending(target.workspace)
        }
        if (current != null) {
            withContext(NonCancellable) {
                try {
                    current.sync.retire()
                } catch (error: CancellationException) {
                    // The switch is committed; finish releasing the old lease below.
                } catch (error: Throwable) {
                    current.report(error)
                } finally {
                    releaseLease(current.workspaceId, foreground = true)
                }
            }
        }
        activateForeground(target.workspace)
    }

    private fun activateForeground(workspace: Workspace) {
        processScope.launch {
            try {
                workspace.sync.initialize()
                workspace.activate()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    fun retryOpen() {
        _openingFailure = null
        processScope.launch {
            try {
                awaitWorkspace()
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                // openingFailure is updated by the open attempt and shown with Retry.
            }
        }
    }

    internal fun updateWorkspaceName(workspaceId: String, name: String) {
        if (registry.peek() == null) return
        processScope.launch {
            try {
                updateRegistry { latest ->
                    latest.copy(entries = latest.entries.map { if (it.id == workspaceId) it.copy(name = name) else it })
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                _workspace?.report(error)
            }
        }
    }

    internal fun maybeRetire(workspace: Workspace) {
        val retire = synchronized(entriesLock) {
            val entry = entries[workspace.workspaceId]
            if (entry?.workspace === workspace) {
                if (entry.leases <= 0 && !entry.foreground) {
                    entries.remove(workspace.workspaceId)
                    true
                } else {
                    false
                }
            } else {
                true
            }
        }
        if (retire && workspace.beginRetireIfIdle()) workspace.retire()
    }

    private suspend fun acquire(entry: RegisteredWorkspace, foreground: Boolean): OpenEntry {
        var pending: CompletableDeferred<Workspace>? = null
        var owner = false
        var reused: OpenEntry? = null
        synchronized(entriesLock) {
            val existing = entries[entry.id]
            if (existing != null) {
                existing.leases++
                if (foreground) existing.foreground = true
                reused = existing
            } else {
                val inflight = opening[entry.id]
                if (inflight != null) {
                    pending = inflight
                } else {
                    val created = CompletableDeferred<Workspace>()
                    opening[entry.id] = created
                    pending = created
                    owner = true
                }
            }
        }
        reused?.let { return it }
        val wait = pending ?: throw IllegalStateException(getString(R.string.foundation_workspace_failed))
        if (!owner) {
            val workspace = wait.await()
            return synchronized(entriesLock) {
                val created = entries[entry.id]
                if (created != null) {
                    created.leases++
                    if (foreground) created.foreground = true
                    created
                } else {
                    OpenEntry(workspace).also {
                        it.leases = 1
                        it.foreground = foreground
                        entries[entry.id] = it
                    }
                }
            }
        }
        try {
            val root = registry.rootFor(entry.id)
            if (!root.exists() || !root.isDirectory) {
                throw IllegalStateException(getString(R.string.foundation_workspace_missing))
            }
            val workspace = Workspace.open(this, entry.id, root, registry.stateRoot())
            val open = OpenEntry(workspace).apply {
                leases = 1
                this.foreground = foreground
            }
            synchronized(entriesLock) {
                entries[entry.id] = open
                opening.remove(entry.id)
            }
            wait.complete(workspace)
            return open
        } catch (error: Throwable) {
            synchronized(entriesLock) { opening.remove(entry.id) }
            wait.completeExceptionally(error)
            throw error
        }
    }

    private fun releaseLease(entryId: String, foreground: Boolean) {
        var toCheck: Workspace? = null
        synchronized(entriesLock) {
            val entry = entries[entryId]
            if (entry != null) {
                if (entry.leases > 0) entry.leases--
                if (foreground) entry.foreground = false
                if (entry.leases <= 0 && !entry.foreground) {
                    entries.remove(entryId)
                    toCheck = entry.workspace
                }
            }
        }
        toCheck?.let { maybeRetire(it) }
    }

    private suspend fun loadRegistry(): RegistryState {
        val loaded = registry.load()
        withContext(Dispatchers.Main.immediate) { publishWorkspaces(loaded) }
        return loaded
    }

    private suspend fun updateRegistry(change: (RegistryState) -> RegistryState) {
        registry.update(change)
        withContext(Dispatchers.Main.immediate) { publishWorkspaces(checkNotNull(registry.peek())) }
    }

    private fun publishWorkspaces(value: RegistryState) {
        _workspaces = value.entries
            .map { WorkspaceInfo(it.id, it.name, it.lastOpenedMs) }
            .sortedByDescending { it.lastOpenedMs }
    }

    private fun failureText(error: Throwable): String = when (error) {
        is VaultException -> vaultErrorMessage(this, error)
        else -> error.message?.takeIf { it.isNotBlank() }
            ?: getString(R.string.foundation_workspace_failed)
    }
}
