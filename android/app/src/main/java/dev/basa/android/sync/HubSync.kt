package dev.basa.android.sync

import androidx.annotation.StringRes
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import dev.basa.android.R
import dev.basa.android.app.Workspace
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.FfiHubConfig
import uniffi.basa_ffi.FfiLargeFile
import uniffi.basa_ffi.FfiSyncConflict
import uniffi.basa_ffi.FfiSyncHold
import uniffi.basa_ffi.FfiSyncReport
import uniffi.basa_ffi.VaultException

enum class Trigger { RETURN, POLL, EDIT, NETWORK, MANUAL, WORKER }
enum class SyncResult { DONE, LOCAL, WAITING, HELD, PENDING, RETRY, ATTENTION }
enum class HubStatus { LOADING, LOCAL, UPDATING, ATTENTION, HELD, OFFLINE, METERED, CONNECTED, PENDING, SYNCED }
enum class HubProblem { CREDENTIAL, ADDRESS, UNLOCK, CONFIGURATION, CONNECTION, STORAGE, INBOX, STALE_HOLD, STALE_FILE, TRANSFER, METERED, OFFLINE }

class HubFailure(val problem: HubProblem) : Exception()

data class HubState(
    val configuration: FfiHubConfig? = null,
    val connected: Boolean = false,
    val busy: Boolean = false,
    val status: HubStatus = HubStatus.LOADING,
    val problem: HubProblem? = null,
    val report: FfiSyncReport? = null,
    val hold: FfiSyncHold? = null,
    val conflicts: List<FfiSyncConflict> = emptyList(),
    val largeFiles: List<FfiLargeFile> = emptyList(),
    val catalogueConfirmed: Boolean = false,
    val inboxGeneration: Long = 0L,
)

@StringRes
fun hubStatusLabel(status: HubStatus): Int = when (status) {
    HubStatus.LOADING -> R.string.sync_status_loading
    HubStatus.LOCAL -> R.string.sync_status_local
    HubStatus.UPDATING -> R.string.sync_status_updating
    HubStatus.ATTENTION -> R.string.sync_status_attention
    HubStatus.HELD -> R.string.sync_status_held
    HubStatus.OFFLINE -> R.string.sync_status_offline
    HubStatus.METERED -> R.string.sync_status_metered
    HubStatus.CONNECTED -> R.string.sync_status_connected
    HubStatus.PENDING -> R.string.sync_status_pending
    HubStatus.SYNCED -> R.string.sync_status_synced
}

@StringRes
fun hubProblemLabel(problem: HubProblem): Int = when (problem) {
    HubProblem.CREDENTIAL -> R.string.sync_problem_credential
    HubProblem.ADDRESS -> R.string.sync_problem_address
    HubProblem.UNLOCK -> R.string.sync_problem_unlock
    HubProblem.CONFIGURATION -> R.string.sync_problem_configuration
    HubProblem.CONNECTION -> R.string.sync_problem_connection
    HubProblem.STORAGE -> R.string.sync_problem_storage
    HubProblem.INBOX -> R.string.sync_problem_inbox
    HubProblem.STALE_HOLD -> R.string.sync_problem_stale_hold
    HubProblem.STALE_FILE -> R.string.sync_problem_stale_file
    HubProblem.TRANSFER -> R.string.sync_problem_transfer
    HubProblem.METERED -> R.string.sync_problem_metered
    HubProblem.OFFLINE -> R.string.sync_problem_offline
}

class HubSync(private val workspace: Workspace) {
    private val app get() = workspace.application
    private val store: SyncStore get() = app.syncStore
    private val credential = HubCredential(store, workspace.stateKey)
    private val network = SyncNetwork(app)
    private val gate = SyncGate()
    private val initMutex = Mutex()
    private val transferLock = Any()
    private val downloads = mutableMapOf<String, CompletableDeferred<Unit>>()
    private val busyOps = AtomicInteger(0)

    private val _state = MutableStateFlow(HubState())
    val state: StateFlow<HubState> = _state

    @Volatile private var initialized = false
    @Volatile private var workDirty = true
    @Volatile private var foregroundActive = false
    @Volatile private var returnPending = false
    @Volatile private var retired = false
    private val disconnecting = SyncPause()
    @Volatile private var access = Access.OFFLINE
    @Volatile private var validated = false
    @Volatile private var autoEligibleNow = false
    @Volatile private var waitingForSync = false
    @Volatile private var networkWait: HubStatus? = null
    private var pollJob: Job? = null
    private var observeHandle: AutoCloseable? = null

    private val queue = SyncQueue(
        gate = gate,
        scope = workspace.scope,
        debounceMs = DEBOUNCE_MS,
        onError = { error -> reportUnexpected(error) },
        run = { trigger, allowMetered, generation -> executeCycle(trigger, allowMetered, generation) },
    )

    private val problemKey = stringPreferencesKey("sync.problem.${workspace.stateKey}")

    private data class NetState(val access: Access, val validated: Boolean)

    private class ConfigureVerifyMismatch : Exception()

    suspend fun initialize() {
        initMutex.withLock {
            if (initialized) return@withLock
            retired = false
            queue.open()
            loadLocal()
            workDirty = true
            if (reconcileWork()) workDirty = false
        }
    }

    fun foreground(active: Boolean) {
        if (active) {
            if (foregroundActive || retired) return
            foregroundActive = true
            returnPending = true
            queue.setForeground(true)
            refreshAccess()
            startNetworkObservation()
            startPoll()
            workspace.scope.launch {
                try {
                    ensureInitialized(forWorker = false)
                    if (!retired && foregroundActive && !disconnecting.active) runRequest(Trigger.RETURN, false)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    reportUnexpected(error)
                }
            }
        } else {
            if (!foregroundActive) return
            foregroundActive = false
            returnPending = false
            queue.setForeground(false)
            stopPoll()
            stopNetworkObservation()
        }
    }

    fun edited() {
        if (retired || disconnecting.active) return
        waitingForSync = true
        queue.edited()
        mutate { it }
        if (!foregroundActive) {
            workspace.scope.launch {
                try {
                    ensureInitialized(forWorker = false)
                    if (!foregroundActive && !retired && !disconnecting.active && _state.value.connected) {
                        SyncWork(app).catchUp(workspace.stateKey)
                    }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    reportUnexpected(error)
                }
            }
        }
    }

    suspend fun leaving() {
        queue.cancelDebounce()
        workspace.flushEditor()
        if (!foregroundActive && !retired && !disconnecting.active) {
            ensureInitialized(forWorker = false)
            if (_state.value.connected) {
                try {
                    SyncWork(app).catchUp(workspace.stateKey)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    reportLocalized(HubProblem.STORAGE)
                }
            }
        }
    }

    suspend fun retire() {
        retired = true
        foregroundActive = false
        queue.setForeground(false)
        queue.close()
        stopPoll()
        stopNetworkObservation()
        try {
            SyncWork(app).cancel(workspace.stateKey)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportLocalized(HubProblem.STORAGE)
        }
        try {
            gate.exclusive { }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportUnexpected(error)
        }
    }

    suspend fun synchronize(trigger: Trigger = Trigger.MANUAL, allowMetered: Boolean = false): SyncResult {
        val effective = if (trigger == Trigger.MANUAL && !allowMetered && returnPending) {
            Trigger.RETURN
        } else {
            trigger
        }
        return runRequest(effective, allowMetered)
    }

    private suspend fun runRequest(trigger: Trigger, allowMetered: Boolean): SyncResult {
        if (retired || disconnecting.active) return SyncResult.LOCAL
        ensureInitialized(forWorker = trigger == Trigger.WORKER)
        val allow = trigger == Trigger.MANUAL && allowMetered
        return busy { queue.request(trigger, allow) }
    }

    suspend fun connect(address: String, device: String, token: String, allowMetered: Boolean = false) {
        ensureInitialized(forWorker = false)
        val url = try {
            normalizeHub(address, store.allowTestLoopback)
        } catch (error: IllegalArgumentException) {
            throw HubFailure(HubProblem.ADDRESS)
        }
        val name = device.trim()
        val secret = token.trim()
        if (name.isEmpty() || name.any { it.isISOControl() } || secret.isEmpty() ||
            secret.any { it.isWhitespace() || it.isISOControl() }
        ) {
            throw HubFailure(HubProblem.CREDENTIAL)
        }
        busy {
            gate.exclusive {
                if (retired) throw HubFailure(HubProblem.CONFIGURATION)
                val net = refreshAccess()
                if (net.access == Access.OFFLINE) throw HubFailure(HubProblem.OFFLINE)
                if (net.access == Access.METERED && !allowMetered) throw HubFailure(HubProblem.METERED)
                try {
                    workspace.perform { it.syncCheckDevice(url, secret) }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    throw HubFailure(HubProblem.CREDENTIAL)
                }
                val before = try {
                    workspace.perform { it.syncConfig() }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    throw HubFailure(HubProblem.CONFIGURATION)
                }
                val target = FfiHubConfig(url, name)
                try {
                    credential.replace(target, secret) {
                        configureAndVerify(target, before)
                    }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: HubFailure) {
                    refreshAfterConnectFailure()
                    throw error
                } catch (error: VaultException.InvalidArgument) {
                    refreshAfterConnectFailure()
                    throw HubFailure(HubProblem.ADDRESS)
                } catch (error: VaultException.Io) {
                    refreshAfterConnectFailure()
                    throw HubFailure(HubProblem.CONFIGURATION)
                } catch (error: Throwable) {
                    refreshAfterConnectFailure()
                    throw HubFailure(HubProblem.CONFIGURATION)
                }
                queue.invalidate()
                networkWait = null
                waitingForSync = true
                // Launch the first exchange before publishing the new configuration: a setup surface
                // observing it may leave composition and cancel this caller's coroutine.
                val launchConsent = allowMetered
                workspace.scope.launch {
                    try {
                        ensureInitialized(forWorker = false)
                        if (!retired && !disconnecting.active) runRequest(Trigger.MANUAL, launchConsent)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        reportUnexpected(error)
                    }
                }
                withContext(NonCancellable) {
                    mutate {
                        it.copy(
                            configuration = target,
                            connected = true,
                            problem = null,
                            report = null,
                            conflicts = emptyList(),
                            catalogueConfirmed = false,
                        )
                    }
                    refreshAccess()
                    storeProblem(null)
                    workDirty = true
                    if (reconcileWork()) workDirty = false
                }
            }
        }
    }

    suspend fun disconnect() {
        ensureInitialized(forWorker = false)
        disconnecting.during {
            queue.invalidate()
            busy {
                gate.exclusive {
                    val removalError: HubFailure? = try {
                        credential.remove()
                        null
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: HubFailure) {
                        error
                    } catch (error: Throwable) {
                        HubFailure(HubProblem.STORAGE)
                    }
                    if (removalError != null) {
                        mutate { it.copy(problem = removalError.problem) }
                        storeProblem(removalError.problem)
                        throw removalError
                    }
                    var workError: Throwable? = null
                    try {
                        SyncWork(app).cancel(workspace.stateKey)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workError = error
                    }
                    if (workError != null) {
                        mutate {
                            it.copy(
                                connected = false,
                                problem = HubProblem.STORAGE,
                                report = null,
                                conflicts = emptyList(),
                                catalogueConfirmed = false,
                            )
                        }
                        storeProblem(HubProblem.STORAGE)
                        throw HubFailure(HubProblem.STORAGE)
                    }
                    networkWait = null
                    waitingForSync = false
                    workDirty = false
                    mutate {
                        it.copy(
                            connected = false,
                            problem = null,
                            report = null,
                            conflicts = emptyList(),
                            catalogueConfirmed = false,
                        )
                    }
                    storeProblem(null)
                }
            }
        }
    }

    suspend fun release(hold: FfiSyncHold) {
        ensureInitialized(forWorker = false)
        busy {
            gate.exclusive {
                val remaining = try {
                    workspace.perform { it.syncRelease(hold.holder, hold.takenMs) }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: VaultException.WriteRefused) {
                    val current = try {
                        workspace.perform { it.syncHold() }
                    } catch (ce: CancellationException) {
                        throw ce
                    } catch (_: Throwable) {
                        null
                    }
                    mutate { it.copy(hold = current, problem = HubProblem.STALE_HOLD) }
                    storeProblem(HubProblem.STALE_HOLD)
                    throw HubFailure(HubProblem.STALE_HOLD)
                } catch (error: VaultException.Io) {
                    mutate { it.copy(problem = HubProblem.STORAGE) }
                    throw HubFailure(HubProblem.STORAGE)
                } catch (error: Throwable) {
                    throw HubFailure(HubProblem.CONNECTION)
                }
                mutate { it.copy(hold = remaining, problem = null) }
                storeProblem(null)
            }
        }
        try {
            synchronize(Trigger.MANUAL)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportUnexpected(error)
        }
    }

    suspend fun download(path: String, allowMetered: Boolean = false) {
        if (retired || disconnecting.active) throw HubFailure(HubProblem.CREDENTIAL)
        ensureInitialized(forWorker = false)
        val deferred: CompletableDeferred<Unit>
        val owner: Boolean
        synchronized(transferLock) {
            val existing = downloads[path]
            if (existing != null) {
                deferred = existing
                owner = false
            } else {
                deferred = CompletableDeferred()
                downloads[path] = deferred
                owner = true
            }
        }
        if (!owner) {
            deferred.await()
            return
        }
        try {
            busy {
                gate.exclusive { downloadLocked(path, allowMetered) }
            }
            deferred.complete(Unit)
        } catch (error: CancellationException) {
            deferred.completeExceptionally(error)
            throw error
        } catch (error: Throwable) {
            deferred.completeExceptionally(error)
            throw error
        } finally {
            synchronized(transferLock) {
                if (downloads[path] === deferred) downloads.remove(path)
            }
        }
    }

    suspend fun evict(path: String) {
        if (retired || disconnecting.active) throw HubFailure(HubProblem.CREDENTIAL)
        ensureInitialized(forWorker = false)
        busy {
            gate.exclusive {
                var primary: Throwable? = null
                try {
                    val files = try {
                        workspace.perform { it.syncLargeFiles() }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        throw HubFailure(HubProblem.STORAGE)
                    }
                    mutate { it.copy(largeFiles = files) }
                    val entry = files.firstOrNull { it.path == path }
                        ?: throw HubFailure(HubProblem.STALE_FILE)
                    if (!entry.downloaded) return@exclusive
                    if (!_state.value.catalogueConfirmed) throw HubFailure(HubProblem.STALE_FILE)
                    val hold = try {
                        workspace.perform { it.syncHold() }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (_: Throwable) {
                        null
                    }
                    if (hold != null) {
                        mutate { it.copy(hold = hold) }
                        throw HubFailure(HubProblem.STALE_HOLD)
                    }
                    try {
                        workspace.perform { it.syncEvict(path) }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        throw HubFailure(HubProblem.STALE_FILE)
                    }
                } catch (error: CancellationException) {
                    primary = error
                    throw error
                } catch (error: Throwable) {
                    primary = error
                    throw error
                } finally {
                    try {
                        val files = workspace.perform { it.syncLargeFiles() }
                        mutate { it.copy(largeFiles = files) }
                    } catch (error: CancellationException) {
                        if (primary == null) throw error
                    } catch (error: Throwable) {
                        if (primary == null) throw HubFailure(HubProblem.STORAGE)
                        reportLocalized(HubProblem.STORAGE)
                    }
                }
            }
        }
    }

    private suspend fun downloadLocked(path: String, allowMetered: Boolean) {
        if (retired || disconnecting.active) throw HubFailure(HubProblem.CREDENTIAL)
        val net = refreshAccess()
        if (net.access == Access.OFFLINE) throw HubFailure(HubProblem.OFFLINE)
        if (net.access == Access.METERED && !allowMetered) throw HubFailure(HubProblem.METERED)
        val config = try {
            workspace.perform { it.syncConfig() }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw HubFailure(HubProblem.CONFIGURATION)
        } ?: throw HubFailure(HubProblem.CREDENTIAL)
        val token = try {
            credential.read(config)
        } catch (error: CancellationException) {
            throw error
        } catch (error: HubFailure) {
            mutate { it.copy(connected = false, problem = error.problem) }
            throw error
        } catch (error: Throwable) {
            throw HubFailure(HubProblem.STORAGE)
        } ?: throw HubFailure(HubProblem.CREDENTIAL)
        mutate { it.copy(configuration = config, connected = true, problem = null) }
        var primary: Throwable? = null
        try {
            val (filesBefore, hold) = try {
                val listed = workspace.perform { it.syncLargeFiles() }
                val held = workspace.perform { it.syncHold() }
                listed to held
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                throw HubFailure(HubProblem.STORAGE)
            }
            mutate { it.copy(largeFiles = filesBefore, hold = hold) }
            val entry = filesBefore.firstOrNull { it.path == path }
                ?: throw HubFailure(HubProblem.STALE_FILE)
            if (entry.downloaded) return
            if (hold != null) throw HubFailure(HubProblem.STALE_HOLD)
            val recheck = refreshAccess()
            if (recheck.access == Access.OFFLINE) throw HubFailure(HubProblem.OFFLINE)
            if (recheck.access == Access.METERED && !allowMetered) throw HubFailure(HubProblem.METERED)
            // Recheck the credential immediately before the transfer.
            val again = try {
                credential.read(config)
            } catch (error: CancellationException) {
                throw error
            } catch (error: HubFailure) {
                mutate { it.copy(connected = false, problem = error.problem) }
                throw error
            } catch (error: Throwable) {
                throw HubFailure(HubProblem.STORAGE)
            }
            if (again != token) throw HubFailure(HubProblem.CREDENTIAL)
            try {
                workspace.perform { it.syncDownload(config.url, token, path) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: VaultException.InvalidArgument) {
                throw HubFailure(HubProblem.CREDENTIAL)
            } catch (error: Throwable) {
                throw HubFailure(HubProblem.TRANSFER)
            }
        } catch (error: CancellationException) {
            primary = error
            throw error
        } catch (error: Throwable) {
            primary = error
            throw error
        } finally {
            try {
                val files = workspace.perform { it.syncLargeFiles() }
                mutate { it.copy(largeFiles = files) }
            } catch (error: CancellationException) {
                if (primary == null) throw error
            } catch (error: Throwable) {
                if (primary == null) throw HubFailure(HubProblem.STORAGE)
                reportLocalized(HubProblem.STORAGE)
            }
        }
    }

    private suspend fun executeCycle(trigger: Trigger, allowMetered: Boolean, generation: Long): SyncResult {
        return busy {
            returnPending = false
            ensureInitialized(forWorker = trigger == Trigger.WORKER)
            if (retired || disconnecting.active) return@busy SyncResult.LOCAL
            val config = try {
                workspace.perform { it.syncConfig() }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                return@busy failCycle(trigger, HubProblem.CONFIGURATION, SyncResult.ATTENTION, connected = false)
            }
            val token = try {
                credential.read(config)
            } catch (error: CancellationException) {
                throw error
            } catch (error: HubFailure) {
                return@busy failCycle(trigger, error.problem, SyncResult.ATTENTION, connected = false)
            } catch (error: Throwable) {
                return@busy failCycle(trigger, HubProblem.STORAGE, SyncResult.ATTENTION, connected = false)
            }
            if (token == null) {
                storeProblem(null)
                mutate {
                    it.copy(
                        configuration = config,
                        connected = false,
                        problem = null,
                        report = null,
                        conflicts = emptyList(),
                    )
                }
                return@busy SyncResult.LOCAL
            }
            val hub = config
                ?: return@busy failCycle(trigger, HubProblem.CREDENTIAL, SyncResult.ATTENTION, connected = false)
            mutate { it.copy(configuration = hub, connected = true, problem = null) }
            storeProblem(null)

            val current = refreshAccess()
            val manual = trigger == Trigger.MANUAL
            if (current.access == Access.OFFLINE) {
                networkWait = null
                waitingForSync = true
                mutate { it }
                return@busy SyncResult.WAITING
            }
            if (current.access == Access.METERED && !(manual && allowMetered)) {
                networkWait = null
                waitingForSync = true
                mutate { it }
                return@busy SyncResult.WAITING
            }
            if (!manual && !current.validated && !isTestLoopback(hub.url)) {
                networkWait = HubStatus.OFFLINE
                waitingForSync = true
                mutate { it }
                return@busy SyncResult.WAITING
            }
            networkWait = null
            if (retired || disconnecting.active) return@busy SyncResult.LOCAL

            val report: FfiSyncReport = try {
                workspace.perform { it.syncMobile(hub.url, token) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: VaultException.InvalidArgument) {
                return@busy failCycle(trigger, HubProblem.CONFIGURATION, SyncResult.ATTENTION, connected = true)
            } catch (error: VaultException.Io) {
                return@busy failCycle(trigger, HubProblem.STORAGE, SyncResult.ATTENTION, connected = true)
            } catch (error: Throwable) {
                return@busy failCycle(trigger, HubProblem.CONNECTION, SyncResult.RETRY, connected = true)
            }

            mutate {
                it.copy(
                    report = report,
                    catalogueConfirmed = if (report.errors.isEmpty()) {
                        report.complete
                    } else {
                        it.catalogueConfirmed
                    },
                )
            }
            accumulateConflicts(report.conflicts)
            report.held?.let { held -> mutate { it.copy(hold = held) } }

            var inboxChanged = false
            var inboxProblem: HubProblem? = null
            var inboxSkippedForNetwork = false
            if (report.errors.isEmpty()) {
                if (retired || disconnecting.active) {
                    inboxSkippedForNetwork = true
                } else {
                    val after = refreshAccess()
                    val eligible = after.access != Access.OFFLINE &&
                        (after.access == Access.UNMETERED || (manual && allowMetered)) &&
                        (manual || after.validated || isTestLoopback(hub.url))
                    if (!eligible) {
                        inboxSkippedForNetwork = true
                    } else {
                        val credentialProblem: HubProblem? = try {
                            val check = credential.read(hub)
                            if (check == token) null else HubProblem.CREDENTIAL
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: HubFailure) {
                            error.problem
                        } catch (error: Throwable) {
                            HubProblem.STORAGE
                        }
                        if (credentialProblem != null) {
                            inboxProblem = credentialProblem
                        } else {
                            try {
                                val changed = workspace.perform { it.inboxSyncFor(hub.url, token) }
                                if (changed) {
                                    inboxChanged = true
                                    mutate { it.copy(inboxGeneration = it.inboxGeneration + 1) }
                                }
                            } catch (error: CancellationException) {
                                throw error
                            } catch (error: Throwable) {
                                inboxProblem = HubProblem.INBOX
                            }
                        }
                    }
                }
            }

            var result: SyncResult
            var problem: HubProblem?
            when {
                inboxProblem != null -> {
                    problem = inboxProblem
                    result = if (inboxProblem == HubProblem.INBOX) SyncResult.RETRY else SyncResult.ATTENTION
                }
                report.errors.isNotEmpty() -> {
                    problem = HubProblem.CONNECTION
                    result = SyncResult.RETRY
                }
                report.held != null -> {
                    problem = null
                    result = SyncResult.HELD
                }
                inboxSkippedForNetwork -> {
                    problem = null
                    result = SyncResult.WAITING
                }
                reportHasPending(report) -> {
                    problem = null
                    result = SyncResult.PENDING
                }
                else -> {
                    problem = null
                    result = SyncResult.DONE
                }
            }

            var refreshFailed = false
            try {
                val files = workspace.perform { it.syncLargeFiles() }
                val currentHold = workspace.perform { it.syncHold() }
                mutate { it.copy(largeFiles = files, hold = currentHold) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                refreshFailed = true
                reportLocalized(HubProblem.STORAGE)
            }
            try {
                workspace.refreshAfterSync(inboxChanged)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                refreshFailed = true
                reportLocalized(HubProblem.STORAGE)
            }
            if (refreshFailed && problem == null) {
                problem = HubProblem.STORAGE
                if (result == SyncResult.DONE || result == SyncResult.PENDING || result == SyncResult.HELD) {
                    result = SyncResult.ATTENTION
                }
            }

            waitingForSync = when {
                result == SyncResult.DONE || result == SyncResult.PENDING -> false
                result == SyncResult.WAITING || result == SyncResult.RETRY || result == SyncResult.ATTENTION -> true
                else -> waitingForSync
            }
            mutate {
                it.copy(
                    connected = true,
                    problem = problem,
                )
            }
            if (problem != null) {
                storeProblem(problem)
                if (trigger == Trigger.MANUAL) reportLocalized(problem)
            } else if (result == SyncResult.DONE || result == SyncResult.PENDING ||
                result == SyncResult.HELD || result == SyncResult.LOCAL
            ) {
                storeProblem(null)
            }
            return@busy result
        }
    }

    private suspend fun failCycle(
        trigger: Trigger,
        problem: HubProblem,
        result: SyncResult,
        connected: Boolean,
    ): SyncResult {
        mutate { it.copy(connected = connected, problem = problem) }
        storeProblem(problem)
        if (trigger == Trigger.MANUAL) reportLocalized(problem)
        return result
    }

    private suspend fun configureAndVerify(target: FfiHubConfig, before: FfiHubConfig?) {
        try {
            workspace.perform { it.syncConfigure(target.url, target.device) }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            val after = try {
                workspace.perform { it.syncConfig() }
            } catch (ce: CancellationException) {
                throw ce
            } catch (_: Throwable) {
                throw error
            }
            if (after == before) throw ConfigureUnchanged(error) else throw error
        }
        val saved = try {
            workspace.perform { it.syncConfig() }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw error
        }
        if (saved?.url != target.url || saved.device != target.device) {
            throw ConfigureVerifyMismatch()
        }
    }

    private suspend fun refreshAfterConnectFailure() {
        try {
            val config = workspace.perform { it.syncConfig() }
            val existingProblem = _state.value.problem
            val token = try {
                credential.read(config)
            } catch (error: CancellationException) {
                throw error
            } catch (error: HubFailure) {
                mutate {
                    it.copy(
                        configuration = config,
                        connected = false,
                        problem = error.problem,
                        catalogueConfirmed = false,
                    )
                }
                return
            } catch (_: Throwable) {
                mutate {
                    it.copy(
                        configuration = config,
                        connected = false,
                        problem = HubProblem.STORAGE,
                        catalogueConfirmed = false,
                    )
                }
                return
            }
            mutate {
                it.copy(
                    configuration = config,
                    connected = token != null,
                    problem = if (token != null) existingProblem?.takeIf { p ->
                        p == HubProblem.CONNECTION || p == HubProblem.INBOX
                    } else null,
                    catalogueConfirmed = false,
                )
            }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            // The connect failure itself is what the caller reports.
        }
    }

    private suspend fun loadLocal() {
        var configLoaded = false
        var config: FfiHubConfig? = null
        var problem: HubProblem? = null
        var hold: FfiSyncHold? = null
        var files: List<FfiLargeFile> = emptyList()
        var token: String? = null

        try {
            config = workspace.perform { it.syncConfig() }
            configLoaded = true
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            problem = HubProblem.CONFIGURATION
        }
        if (problem == null) {
            try {
                token = credential.read(config)
            } catch (error: CancellationException) {
                throw error
            } catch (error: HubFailure) {
                problem = error.problem
            } catch (_: Throwable) {
                problem = HubProblem.STORAGE
            }
        }
        try {
            hold = workspace.perform { it.syncHold() }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            if (problem == null) problem = HubProblem.STORAGE
        }
        try {
            files = workspace.perform { it.syncLargeFiles() }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            if (problem == null) problem = HubProblem.STORAGE
        }
        if (problem == null && configLoaded && config != null && token != null) {
            val saved = readStoredProblem()
            if (saved.isSuccess) {
                val value = saved.getOrNull()
                if (value != null) problem = runCatching { HubProblem.valueOf(value) }.getOrNull()
            } else {
                problem = HubProblem.STORAGE
            }
        }
        refreshAccess()
        networkWait = null
        waitingForSync = false
        initialized = true
        mutate {
            it.copy(
                configuration = if (configLoaded) config else it.configuration,
                connected = configLoaded && config != null && token != null,
                problem = problem,
                report = null,
                hold = hold,
                conflicts = emptyList(),
                largeFiles = files,
                catalogueConfirmed = false,
                busy = busyOps.get() > 0,
            )
        }
        refreshAccess()
        mutate { it }
    }

    private suspend fun ensureInitialized(forWorker: Boolean) {
        if (!initialized) {
            initMutex.withLock {
                if (!initialized) {
                    loadLocal()
                    workDirty = true
                }
            }
        }
        if (!forWorker && workDirty) {
            initMutex.withLock {
                if (workDirty && reconcileWork()) workDirty = false
            }
        }
    }

    private suspend fun reconcileWork(): Boolean {
        return try {
            if (_state.value.connected && !disconnecting.active) {
                SyncWork(app).schedule(workspace.stateKey)
            } else {
                SyncWork(app).cancel(workspace.stateKey)
            }
            true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportLocalized(HubProblem.STORAGE)
            false
        }
    }

    private suspend fun readStoredProblem(): Result<String?> {
        return try {
            val prefs = store.data.data.first()
            Result.success(prefs[problemKey])
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            Result.failure(error)
        }
    }

    private suspend fun storeProblem(problem: HubProblem?) {
        try {
            store.data.edit { prefs ->
                if (problem == null) prefs.remove(problemKey) else prefs[problemKey] = problem.name
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportLocalized(HubProblem.STORAGE)
        }
    }

    private fun reportLocalized(problem: HubProblem) {
        workspace.report(IllegalStateException(app.getString(hubProblemLabel(problem))))
    }

    private fun reportUnexpected(error: Throwable) {
        if (error is CancellationException) throw error
        when (error) {
            is HubFailure -> reportLocalized(error.problem)
            is VaultException -> reportLocalized(HubProblem.CONNECTION)
            else -> workspace.report(error)
        }
    }

    private fun accumulateConflicts(items: List<FfiSyncConflict>) {
        if (items.isEmpty()) return
        mutate { current ->
            val existing = current.conflicts.toMutableList()
            for (item in items) {
                if (item !in existing) existing.add(item)
            }
            current.copy(conflicts = existing)
        }
    }

    private fun reportHasPending(report: FfiSyncReport): Boolean =
        !report.complete ||
            report.rejected.isNotEmpty() ||
            report.deferred.isNotEmpty() ||
            report.excluded.isNotEmpty() ||
            report.incompleteLocal.isNotEmpty() ||
            report.incompleteHub.isNotEmpty() ||
            report.warnings.isNotEmpty() ||
            report.errors.isNotEmpty()

    private fun isTestLoopback(url: String?): Boolean =
        store.allowTestLoopback && url != null && url.startsWith("http://127.0.0.1:")

    private fun refreshAccess(): NetState {
        val current = network.current()
        val isValidated = network.validated()
        access = current
        validated = isValidated
        val usable = isValidated || isTestLoopback(_state.value.configuration?.url)
        autoEligibleNow = current == Access.UNMETERED && usable
        return NetState(current, isValidated)
    }

    private fun startNetworkObservation() {
        stopNetworkObservation()
        try {
            observeHandle = network.observe { _ -> onAccessChanged() }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportUnexpected(error)
        }
    }

    private fun stopNetworkObservation() {
        val handle = observeHandle ?: return
        observeHandle = null
        try {
            handle.close()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            reportUnexpected(error)
        }
    }

    private fun onAccessChanged() {
        val wasEligible = autoEligibleNow
        val now = refreshAccess()
        if (autoEligibleNow) networkWait = null
        mutate { it }
        if (foregroundActive && !retired && !disconnecting.active && autoEligibleNow && !wasEligible &&
            _state.value.connected
        ) {
            workspace.scope.launch {
                try {
                    synchronize(Trigger.NETWORK)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    reportUnexpected(error)
                }
            }
        }
    }

    private fun startPoll() {
        stopPoll()
        pollJob = workspace.scope.launch {
            while (currentCoroutineContext().isActive && foregroundActive) {
                delay(POLL_MS)
                if (foregroundActive && !retired && !disconnecting.active && _state.value.connected) {
                    try {
                        synchronize(Trigger.POLL)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        reportUnexpected(error)
                    }
                }
            }
        }
    }

    private fun stopPoll() {
        pollJob?.cancel()
        pollJob = null
    }

    private fun beginBusy() {
        if (busyOps.incrementAndGet() == 1) {
            _state.update { it.copy(busy = true).recomputed() }
        }
    }

    private fun endBusy() {
        if (busyOps.decrementAndGet() == 0) {
            _state.update { it.copy(busy = false).recomputed() }
        }
    }

    private suspend fun <T> busy(block: suspend () -> T): T {
        beginBusy()
        try {
            return block()
        } finally {
            endBusy()
        }
    }

    private fun mutate(transform: (HubState) -> HubState) {
        _state.update { current -> transform(current).recomputed() }
    }

    private fun HubState.recomputed(): HubState {
        // Read once: the network callback clears it on its own thread.
        val waiting = networkWait
        val wanted = when {
            !initialized -> HubStatus.LOADING
            busy -> HubStatus.UPDATING
            problem != null -> HubStatus.ATTENTION
            !connected -> HubStatus.LOCAL
            hold != null -> HubStatus.HELD
            waiting != null -> waiting
            access == Access.OFFLINE -> HubStatus.OFFLINE
            access == Access.METERED && waitingForSync -> HubStatus.METERED
            report == null -> HubStatus.CONNECTED
            reportHasPending(report) -> HubStatus.PENDING
            else -> HubStatus.SYNCED
        }
        return copy(status = wanted)
    }

    private companion object {
        const val DEBOUNCE_MS = 2_000L
        const val POLL_MS = 60_000L
    }
}
