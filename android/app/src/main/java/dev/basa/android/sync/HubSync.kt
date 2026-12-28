package dev.basa.android.sync

import dev.basa.android.app.Workspace
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.basa_ffi.*

enum class Trigger { RETURN, POLL, EDIT, NETWORK, MANUAL, WORKER }
enum class SyncResult { DONE, LOCAL, WAITING, HELD, PENDING, RETRY, ATTENTION }
enum class HubStatus { LOADING, LOCAL, UPDATING, ATTENTION, HELD, OFFLINE, METERED, CONNECTED, PENDING, SYNCED }
enum class HubProblem { CREDENTIAL, ADDRESS, UNLOCK, CONFIGURATION, CONNECTION, STORAGE, INBOX, STALE_HOLD, STALE_FILE, TRANSFER, METERED, OFFLINE }
class HubFailure(val problem: HubProblem) : Exception()
data class HubState(
    val configuration: FfiHubConfig? = null, val connected: Boolean = false,
    val busy: Boolean = false, val status: HubStatus = HubStatus.LOADING,
    val problem: HubProblem? = null, val report: FfiSyncReport? = null,
    val hold: FfiSyncHold? = null, val conflicts: List<FfiSyncConflict> = emptyList(),
    val largeFiles: List<FfiLargeFile> = emptyList(), val inboxGeneration: Long = 0L
)
class HubSync(workspace: Workspace) {
    val state: StateFlow<HubState> = MutableStateFlow(HubState())
    suspend fun initialize() = Unit
    fun foreground(active: Boolean) = Unit
    fun edited() = Unit
    suspend fun leaving() = Unit
    suspend fun retire() = Unit
    suspend fun synchronize(trigger: Trigger = Trigger.MANUAL, allowMetered: Boolean = false): SyncResult = SyncResult.ATTENTION
    suspend fun connect(address: String, device: String, token: String, allowMetered: Boolean = false): Unit = error("Unavailable")
    suspend fun disconnect(): Unit = error("Unavailable")
    suspend fun release(hold: FfiSyncHold): Unit = error("Unavailable")
    suspend fun download(path: String, allowMetered: Boolean = false): Unit = error("Unavailable")
    suspend fun evict(path: String): Unit = error("Unavailable")
}
