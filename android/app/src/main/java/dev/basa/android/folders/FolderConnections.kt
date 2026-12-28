package dev.basa.android.folders

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.LocalSecrets
import dev.basa.android.app.Workspace
import dev.basa.android.app.applyCommands
import dev.basa.android.app.command
import dev.basa.android.app.newPageId
import dev.basa.android.home.homePreferences
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.LocalBasaColors
import java.security.MessageDigest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiFolderConnection

internal enum class ConnectionKind(val wire: String) {
    Web("web"),
    Repo("repo"),
    Directory("directory"),
}

internal data class WebAddress(val url: String, val name: String)

internal data class LocalConnectionRecord(
    val folderId: String,
    val id: String,
    val kind: String,
    val name: String,
    val url: String?,
)

internal data class LocalConnectionState(
    val local: List<LocalConnectionRecord> = emptyList(),
    val bindings: Map<String, String> = emptyMap(),
) {
    fun encode(): String {
        val root = JSONObject()
        val localArray = JSONArray()
        for (record in local) {
            localArray.put(
                JSONObject()
                    .put("folder", record.folderId)
                    .put("id", record.id)
                    .put("kind", record.kind)
                    .put("name", record.name)
                    .put("url", if (record.url == null) JSONObject.NULL else record.url),
            )
        }
        val bindingObject = JSONObject()
        for ((key, value) in bindings) bindingObject.put(key, value)
        root.put("local", localArray)
        root.put("bindings", bindingObject)
        return root.toString()
    }

    companion object {
        fun parse(text: String): LocalConnectionState {
            if (text.isBlank()) return LocalConnectionState()
            val root = JSONObject(text)
            val local = mutableListOf<LocalConnectionRecord>()
            val array = root.optJSONArray("local") ?: JSONArray()
            for (index in 0 until array.length()) {
                val item = array.optJSONObject(index) ?: continue
                val folderId = item.optString("folder")
                val id = item.optString("id")
                val kind = item.optString("kind")
                val name = item.optString("name")
                if (folderId.isBlank() || id.isBlank() || name.isBlank()) continue
                if (kind != ConnectionKind.Web.wire && kind != ConnectionKind.Repo.wire && kind != ConnectionKind.Directory.wire) {
                    continue
                }
                val url = if (item.isNull("url")) null else item.optString("url")
                local.add(LocalConnectionRecord(folderId, id, kind, name, url))
            }
            val bindings = mutableMapOf<String, String>()
            val bindingObject = root.optJSONObject("bindings") ?: JSONObject()
            val keys = bindingObject.keys()
            while (keys.hasNext()) {
                val key = keys.next()
                val value = bindingObject.optString(key)
                if (key.isNotBlank() && value.isNotBlank()) bindings[key] = value
            }
            return LocalConnectionState(local, bindings)
        }
    }
}

internal enum class ConnectionError {
    InvalidAddress,
    Duplicate,
    KindMismatchRepo,
    KindMismatchDir,
    Unreadable,
    Permission,
    SaveFailed,
    RemovalFailed,
    OpenFailed,
}

internal class ConnectionFailure(val error: ConnectionError) : Exception(error.name)

internal fun connectionErrorMessage(context: Context, error: ConnectionError): String = context.getString(
    when (error) {
        ConnectionError.InvalidAddress -> R.string.home_folder_connect_website_invalid
        ConnectionError.Duplicate -> R.string.home_folder_connect_duplicate
        ConnectionError.KindMismatchRepo -> R.string.home_folder_connect_kind_mismatch_repo
        ConnectionError.KindMismatchDir -> R.string.home_folder_connect_kind_mismatch_dir
        ConnectionError.Unreadable -> R.string.home_folder_connect_unreadable
        ConnectionError.Permission -> R.string.home_folder_connect_permission_failed
        ConnectionError.SaveFailed -> R.string.home_folder_connect_failed
        ConnectionError.RemovalFailed -> R.string.home_folder_connection_removal_failed
        ConnectionError.OpenFailed -> R.string.home_folder_connection_open_failed
    },
)

@Composable
internal fun connectionErrorText(error: ConnectionError): String = stringResource(
    when (error) {
        ConnectionError.InvalidAddress -> R.string.home_folder_connect_website_invalid
        ConnectionError.Duplicate -> R.string.home_folder_connect_duplicate
        ConnectionError.KindMismatchRepo -> R.string.home_folder_connect_kind_mismatch_repo
        ConnectionError.KindMismatchDir -> R.string.home_folder_connect_kind_mismatch_dir
        ConnectionError.Unreadable -> R.string.home_folder_connect_unreadable
        ConnectionError.Permission -> R.string.home_folder_connect_permission_failed
        ConnectionError.SaveFailed -> R.string.home_folder_connect_failed
        ConnectionError.RemovalFailed -> R.string.home_folder_connection_removal_failed
        ConnectionError.OpenFailed -> R.string.home_folder_connection_open_failed
    },
)

/** Same normalization as the desktop: http or https only, a host, no credentials; a bare host gets https. */
internal fun normalizeWebAddress(input: String): WebAddress? {
    val trimmed = input.trim()
    if (trimmed.isEmpty() || trimmed.any { it.isWhitespace() || it.isISOControl() }) return null
    val url = if (trimmed.contains("://")) trimmed else "https://$trimmed"
    val split = url.indexOf("://")
    if (split <= 0) return null
    val scheme = url.substring(0, split)
    if (!scheme.equals("http", true) && !scheme.equals("https", true)) return null
    val rest = url.substring(split + 3)
    if (rest.isEmpty()) return null
    val cut = rest.indexOfFirst { it == '/' || it == '?' || it == '#' }
    val authority = if (cut < 0) rest else rest.substring(0, cut)
    if (authority.isEmpty() || authority.contains('@')) return null
    val portSplit = authority.lastIndexOf(':')
    val host = if (portSplit > 0 && authority.substring(portSplit + 1).all { it.isDigit() } && authority.substring(portSplit + 1).isNotEmpty()) {
        authority.substring(0, portSplit)
    } else {
        authority
    }
    if (host.isEmpty()) return null
    if (!host.all { it.isLetterOrDigit() || it == '-' || it == '.' || it == '_' }) return null
    val name = if (host.startsWith("www.")) host.removePrefix("www.") else host
    if (name.isEmpty()) return null
    return WebAddress(url, name)
}

internal fun baseWebAddress(url: String): String {
    val query = url.indexOf('?')
    val fragment = url.indexOf('#')
    val cut = listOf(query, fragment).filter { it >= 0 }.minOrNull() ?: url.length
    return url.substring(0, cut)
}

internal fun isPrivateAddress(url: String): Boolean = url.contains('?') || url.contains('#')

/** The URL a shared record may carry. A link with a query or fragment stays local to this device. */
internal fun sharedWebUrl(address: WebAddress): String? = if (isPrivateAddress(address.url)) null else address.url

internal fun sameTarget(a: String, b: String): Boolean =
    a.trimEnd('/', '\\') == b.trimEnd('/', '\\')

private fun sha256Hex(text: String): String {
    val digest = MessageDigest.getInstance("SHA-256").digest(text.toByteArray(Charsets.UTF_8))
    return digest.joinToString("") { "%02x".format(it) }
}

/**
 * The local key of a connection binding: workspace, folder, id, kind, name and shared url all take part,
 * so a record whose text changed on another device never inherits this device's access.
 */
internal fun recordKey(
    stateKey: String,
    folderId: String,
    id: String,
    kind: String,
    name: String,
    url: String?,
): String = sha256Hex(listOf(stateKey, folderId, id, kind, name, url.orEmpty()).joinToString("\u0000"))

internal data class FolderConnectionView(
    val record: FfiFolderConnection,
    val localOnly: Boolean,
    val displayUrl: String?,
    val treeUri: String?,
    val key: String,
) {
    val kind: ConnectionKind get() = ConnectionKind.entries.firstOrNull { it.wire == record.kind } ?: ConnectionKind.Directory
}

/** Storage key for one folder's binding, so workspace-wide local state can prune per folder. */
internal fun bindingMapKey(folderId: String, recordKey: String): String = "$folderId/$recordKey"

internal fun mergeConnections(
    stateKey: String,
    folderId: String,
    shared: List<FfiFolderConnection>,
    local: LocalConnectionState,
): List<FolderConnectionView> {
    val views = mutableListOf<FolderConnectionView>()
    for (record in shared) {
        val key = recordKey(stateKey, folderId, record.id, record.kind, record.name, record.url)
        views.add(
            FolderConnectionView(
                record = record,
                localOnly = false,
                displayUrl = if (record.kind == ConnectionKind.Web.wire) record.url else null,
                treeUri = local.bindings[bindingMapKey(folderId, key)],
                key = key,
            ),
        )
    }
    for (record in local.local) {
        if (record.folderId != folderId) continue
        val ff = FfiFolderConnection(record.id, record.kind, record.name, if (record.kind == ConnectionKind.Web.wire) record.url else null)
        val key = recordKey(stateKey, folderId, record.id, record.kind, record.name, record.url)
        views.add(
            FolderConnectionView(
                record = ff,
                localOnly = true,
                displayUrl = if (record.kind == ConnectionKind.Web.wire) record.url else null,
                treeUri = null,
                key = key,
            ),
        )
    }
    return views.sortedWith(compareBy({ it.record.name }, { it.record.id }))
}

internal fun duplicateWebsite(existing: List<FolderConnectionView>, candidate: String): Boolean {
    val target = candidate.trimEnd('/', '\\')
    return existing.any { view ->
        view.kind == ConnectionKind.Web && view.displayUrl != null && sameTarget(view.displayUrl, target)
    }
}

internal fun duplicateTree(existing: List<FolderConnectionView>, treeUri: String): Boolean =
    existing.any { view -> view.treeUri != null && sameTarget(view.treeUri, treeUri) }

internal class ConnectionsLocalException(cause: Throwable? = null) : Exception(cause)

internal class ConnectionsLocalStore(context: Context, private val stateKey: String) {
    private val prefs = homePreferences(context)
    private val key = "folders.connections.$stateKey"
    private val alias = "basa.folders.connections"
    private val binding = "folders.connections:$stateKey"

    suspend fun load(): LocalConnectionState = withContext(Dispatchers.IO) {
        val sealed = prefs.getString(key, null) ?: return@withContext LocalConnectionState()
        val json = try {
            LocalSecrets.unseal(alias, binding, sealed)
        } catch (error: Throwable) {
            throw ConnectionsLocalException(error)
        }
        try {
            LocalConnectionState.parse(json)
        } catch (error: Throwable) {
            throw ConnectionsLocalException(error)
        }
    }

    suspend fun save(state: LocalConnectionState) = withContext(Dispatchers.IO) {
        val sealed = try {
            LocalSecrets.seal(alias, binding, state.encode())
        } catch (error: Throwable) {
            throw ConnectionsLocalException(error)
        }
        if (!prefs.edit().putString(key, sealed).commit()) {
            throw ConnectionsLocalException(null)
        }
    }
}

/** Releases a tree grant only when no workspace's saved bindings still point at it. */
internal suspend fun releaseGrantIfUnused(context: Context, treeUri: String) {
    withContext(Dispatchers.IO) {
        val prefs = homePreferences(context)
        val keys = prefs.all.keys.filter { it.startsWith("folders.connections.") }
        var stillUsed = false
        for (key in keys) {
            val sealed = prefs.getString(key, null) ?: continue
            val stateKey = key.removePrefix("folders.connections.")
            val state = try {
                LocalConnectionState.parse(
                    LocalSecrets.unseal("basa.folders.connections", "folders.connections:$stateKey", sealed),
                )
            } catch (error: Throwable) {
                // A state this device cannot read may still reference the grant; keep it.
                stillUsed = true
                break
            }
            if (state.bindings.values.any { it == treeUri }) {
                stillUsed = true
                break
            }
        }
        if (!stillUsed) {
            TreeAccess.release(context.contentResolver, Uri.parse(treeUri))
        }
    }
}

internal suspend fun readFolderConnections(
    workspace: Workspace,
    folderId: String,
): Pair<List<FolderConnectionView>, LocalConnectionState> {
    val store = ConnectionsLocalStore(workspace.application, workspace.stateKey)
    val local = store.load()
    val shared = workspace.perform { it.folderConnections(folderId) }
    return mergeConnections(workspace.stateKey, folderId, shared, local) to local
}

private suspend fun publishSharedConnection(
    workspace: Workspace,
    folderId: String,
    hasFile: Boolean,
    connection: FfiFolderConnection,
) {
    try {
        workspace.pageAction {
            if (!hasFile) {
                val folderCommand = command(
                    "page.setFolder",
                    JSONObject().put("id", folderId).put("folder", true),
                )
                workspace.perform { it.applyCommands(listOf(folderCommand), mapOf(folderId to null)) }
            }
            workspace.perform { it.addFolderConnection(folderId, connection) }
        }
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.SaveFailed)
    }
}

internal suspend fun addWebsiteConnection(
    workspace: Workspace,
    folderId: String,
    hasFile: Boolean,
    address: WebAddress,
    existing: List<FolderConnectionView>,
) {
    if (duplicateWebsite(existing, address.url)) throw ConnectionFailure(ConnectionError.Duplicate)
    val id = newPageId()
    val sharedUrl = sharedWebUrl(address)
    if (sharedUrl == null) {
        val store = ConnectionsLocalStore(workspace.application, workspace.stateKey)
        val current = try {
            store.load()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw ConnectionFailure(ConnectionError.SaveFailed)
        }
        val next = current.copy(
            local = current.local + LocalConnectionRecord(folderId, id, ConnectionKind.Web.wire, address.name, address.url),
        )
        try {
            store.save(next)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw ConnectionFailure(ConnectionError.SaveFailed)
        }
    } else {
        publishSharedConnection(
            workspace,
            folderId,
            hasFile,
            FfiFolderConnection(id, ConnectionKind.Web.wire, address.name, sharedUrl),
        )
        try {
            workspace.reloadShared()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw ConnectionFailure(ConnectionError.SaveFailed)
        }
        workspace.scheduleSync()
    }
}

internal suspend fun addTreeConnection(
    workspace: Workspace,
    folderId: String,
    hasFile: Boolean,
    kind: ConnectionKind,
    name: String,
    treeUri: String,
    existing: List<FolderConnectionView>,
) {
    if (kind == ConnectionKind.Web) throw ConnectionFailure(ConnectionError.KindMismatchDir)
    if (duplicateTree(existing, treeUri)) throw ConnectionFailure(ConnectionError.Duplicate)
    val id = newPageId()
    val store = ConnectionsLocalStore(workspace.application, workspace.stateKey)
    val current = try {
        store.load()
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.SaveFailed)
    }
    val key = recordKey(workspace.stateKey, folderId, id, kind.wire, name, null)
    val next = current.copy(bindings = current.bindings + (bindingMapKey(folderId, key) to treeUri))
    try {
        store.save(next)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        releaseGrantIfUnused(workspace.application, treeUri)
        throw ConnectionFailure(ConnectionError.SaveFailed)
    }
    try {
        publishSharedConnection(
            workspace,
            folderId,
            hasFile,
            FfiFolderConnection(id, kind.wire, name, null),
        )
    } catch (error: CancellationException) {
        withContext(kotlinx.coroutines.NonCancellable) {
            var restored = false
            try {
                store.save(current)
                restored = true
            } catch (_: Throwable) {
                // The binding is left behind for a crash clean-up; the grant is kept.
            }
            if (restored) releaseGrantIfUnused(workspace.application, treeUri)
        }
        throw error
    } catch (error: Throwable) {
        try {
            store.save(current)
        } catch (_: Throwable) {
            // A stale binding is inert without its record.
        }
        releaseGrantIfUnused(workspace.application, treeUri)
        throw ConnectionFailure(ConnectionError.SaveFailed)
    }
    try {
        workspace.reloadShared()
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.SaveFailed)
    }
    workspace.scheduleSync()
}

internal suspend fun relocateConnection(
    workspace: Workspace,
    folderId: String,
    view: FolderConnectionView,
    newTreeUri: String,
) {
    if (view.kind == ConnectionKind.Web) return
    val store = ConnectionsLocalStore(workspace.application, workspace.stateKey)
    val current = try {
        store.load()
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.SaveFailed)
    }
    val storageKey = bindingMapKey(folderId, view.key)
    val oldUri = current.bindings[storageKey]
    val next = current.copy(bindings = current.bindings + (storageKey to newTreeUri))
    try {
        store.save(next)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.SaveFailed)
    }
    if (oldUri != null && oldUri != newTreeUri) {
        releaseGrantIfUnused(workspace.application, oldUri)
    }
}

internal suspend fun removeConnection(workspace: Workspace, folderId: String, view: FolderConnectionView) {
    val store = ConnectionsLocalStore(workspace.application, workspace.stateKey)
    if (view.localOnly) {
        val current = try {
            store.load()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw ConnectionFailure(ConnectionError.RemovalFailed)
        }
        val next = current.copy(local = current.local.filter { it.id != view.record.id })
        try {
            store.save(next)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            throw ConnectionFailure(ConnectionError.RemovalFailed)
        }
        return
    }
    try {
        workspace.pageAction {
            workspace.perform { it.removeFolderConnection(folderId, view.record) }
        }
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.RemovalFailed)
    }
    try {
        workspace.reloadShared()
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.RemovalFailed)
    }
    workspace.scheduleSync()
    val current = try {
        store.load()
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.RemovalFailed)
    }
    val storageKey = bindingMapKey(folderId, view.key)
    val uri = current.bindings[storageKey]
    val next = current.copy(bindings = current.bindings - storageKey)
    try {
        store.save(next)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        throw ConnectionFailure(ConnectionError.RemovalFailed)
    }
    if (uri != null) releaseGrantIfUnused(workspace.application, uri)
}

/** Drops bindings whose shared records are no longer in the folder and releases their unused grants. */
internal suspend fun pruneOrphanBindings(
    workspace: Workspace,
    folderId: String,
    shared: List<FfiFolderConnection>,
    local: LocalConnectionState,
): LocalConnectionState {
    val prefix = "$folderId/"
    val active = shared.map { record ->
        bindingMapKey(
            folderId,
            recordKey(workspace.stateKey, folderId, record.id, record.kind, record.name, record.url),
        )
    }.toSet()
    val orphanKeys = local.bindings.keys.filter { it.startsWith(prefix) && it !in active }
    if (orphanKeys.isEmpty()) return local
    val removedUris = orphanKeys.mapNotNull { local.bindings[it] }
    val next = local.copy(bindings = local.bindings.filterKeys { it !in orphanKeys })
    val store = ConnectionsLocalStore(workspace.application, workspace.stateKey)
    store.save(next)
    for (uri in removedUris) releaseGrantIfUnused(workspace.application, uri)
    return next
}

internal fun openWebsite(context: Context, url: String): Boolean {
    val normalized = normalizeWebAddress(url) ?: return false
    val parsed = Uri.parse(normalized.url)
    val scheme = parsed.scheme?.lowercase()
    if (scheme != "http" && scheme != "https" || parsed.host == null) return false
    return try {
        context.startActivity(Intent(Intent.ACTION_VIEW, parsed))
        true
    } catch (error: ActivityNotFoundException) {
        false
    } catch (error: SecurityException) {
        false
    }
}

private sealed interface ConnectMode {
    data object None : ConnectMode
    data object Web : ConnectMode
    data class Tree(val kind: ConnectionKind) : ConnectMode
}

private data class PickedTree(val kind: ConnectionKind, val name: String, val uri: String)

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun ConnectSheet(
    workspace: Workspace,
    navigator: Navigator,
    folderId: String,
    hasFile: Boolean,
    existing: List<FolderConnectionView>,
    onChanged: () -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    var mode by remember { mutableStateOf<ConnectMode>(ConnectMode.None) }
    var address by remember { mutableStateOf("") }
    var picked by remember { mutableStateOf<PickedTree?>(null) }
    var error by remember { mutableStateOf<ConnectionError?>(null) }
    var busy by remember { mutableStateOf(false) }
    var autoLaunched by remember { mutableStateOf(false) }
    HoldArrival(
        navigator,
        dirty = busy || mode != ConnectMode.None || picked != null || address.isNotEmpty(),
    )

    val treePicker = rememberTreePicker { uri ->
        if (uri == null) return@rememberTreePicker
        val currentMode = mode as? ConnectMode.Tree ?: return@rememberTreePicker
        scope.launch {
            busy = true
            error = null
            picked = null
            val resolver = context.contentResolver
            val persisted = withContext(Dispatchers.IO) { TreeAccess.persist(resolver, uri) }
            if (!persisted) {
                busy = false
                error = ConnectionError.Permission
                return@launch
            }
            val inspected = withContext(Dispatchers.IO) {
                try {
                    Triple(true, TreeAccess.hasGit(resolver, uri), TreeAccess.rootName(resolver, uri))
                } catch (error: TreeUnavailableException) {
                    Triple(false, false, "")
                } catch (error: SecurityException) {
                    Triple(false, false, "")
                } catch (error: IllegalArgumentException) {
                    Triple(false, false, "")
                }
            }
            busy = false
            val (ok, hasGit, name) = inspected
            if (!ok) {
                releaseGrantIfUnused(context, uri.toString())
                error = ConnectionError.Unreadable
                return@launch
            }
            if (currentMode.kind == ConnectionKind.Repo && !hasGit) {
                releaseGrantIfUnused(context, uri.toString())
                error = ConnectionError.KindMismatchDir
                return@launch
            }
            if (currentMode.kind == ConnectionKind.Directory && hasGit) {
                releaseGrantIfUnused(context, uri.toString())
                error = ConnectionError.KindMismatchRepo
                return@launch
            }
            if (duplicateTree(existing, uri.toString())) {
                releaseGrantIfUnused(context, uri.toString())
                error = ConnectionError.Duplicate
                return@launch
            }
            picked = PickedTree(currentMode.kind, name, uri.toString())
        }
    }

    LaunchedEffect(mode) {
        if (mode is ConnectMode.Tree && !autoLaunched) {
            autoLaunched = true
            treePicker()
        }
    }

    fun submitWebsite() {
        val normalized = normalizeWebAddress(address) ?: return
        if (busy) return
        busy = true
        error = null
        scope.launch {
            try {
                addWebsiteConnection(workspace, folderId, hasFile, normalized, existing)
                onChanged()
                onDismiss()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: ConnectionFailure) {
                error = failure.error
            } finally {
                busy = false
            }
        }
    }

    fun submitTree() {
        val tree = picked ?: return
        if (busy) return
        busy = true
        error = null
        scope.launch {
            try {
                addTreeConnection(workspace, folderId, hasFile, tree.kind, tree.name, tree.uri, existing)
                onChanged()
                onDismiss()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: ConnectionFailure) {
                error = failure.error
            } finally {
                busy = false
            }
        }
    }

    ModalBottomSheet(
        onDismissRequest = { if (!busy) onDismiss() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = stringResource(R.string.home_folder_connect_title),
                style = MaterialTheme.typography.titleLarge,
                color = colors.ink,
            )
            Text(
                text = stringResource(R.string.home_folder_connect_description),
                color = colors.secondary,
                style = MaterialTheme.typography.bodySmall,
            )
            error?.let {
                Text(
                    text = connectionErrorText(it),
                    color = colors.danger,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            when (val current = mode) {
                ConnectMode.None -> {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        OutlinedButton(
                            onClick = { error = null; mode = ConnectMode.Web },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_connect_website))
                        }
                        OutlinedButton(
                            onClick = { error = null; mode = ConnectMode.Tree(ConnectionKind.Repo) },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_connect_repository))
                        }
                        OutlinedButton(
                            onClick = {
                                error = null
                                mode = ConnectMode.Tree(ConnectionKind.Directory)
                            },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_connect_directory))
                        }
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                        horizontalArrangement = Arrangement.End,
                    ) {
                        TextButton(onClick = onDismiss, enabled = !busy) {
                            Text(stringResource(R.string.home_folder_cancel))
                        }
                    }
                }
                ConnectMode.Web -> {
                    val normalized = normalizeWebAddress(address)
                    val invalid = address.isNotBlank() && normalized == null
                    val duplicate = normalized != null && duplicateWebsite(existing, normalized.url)
                    OutlinedTextField(
                        value = address,
                        onValueChange = { address = it; if (error != null) error = null },
                        label = { Text(stringResource(R.string.home_folder_connect_website_title)) },
                        placeholder = { Text(stringResource(R.string.home_folder_connect_website_hint)) },
                        singleLine = true,
                        isError = invalid || duplicate,
                        enabled = !busy,
                        keyboardOptions = KeyboardOptions(
                            keyboardType = KeyboardType.Uri,
                            imeAction = ImeAction.Done,
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (invalid) {
                        Text(
                            text = stringResource(R.string.home_folder_connect_website_invalid),
                            color = colors.danger,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    } else if (duplicate) {
                        Text(
                            text = stringResource(R.string.home_folder_connect_duplicate),
                            color = colors.danger,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    } else if (normalized != null) {
                        Text(
                            text = stringResource(
                                if (isPrivateAddress(normalized.url)) {
                                    R.string.home_folder_connect_sync_private
                                } else {
                                    R.string.home_folder_connect_sync_shared
                                },
                            ),
                            color = colors.secondary,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End),
                    ) {
                        TextButton(
                            onClick = { error = null; mode = ConnectMode.None },
                            enabled = !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_cancel))
                        }
                        Button(
                            onClick = { submitWebsite() },
                            enabled = normalized != null && !duplicate && !busy,
                        ) {
                            Text(stringResource(R.string.home_folder_connect_confirm))
                        }
                    }
                }
                is ConnectMode.Tree -> {
                    val chosen = picked
                    if (chosen == null) {
                        Text(
                            text = stringResource(
                                if (current.kind == ConnectionKind.Repo) {
                                    R.string.home_folder_connect_choose_repository_button
                                } else {
                                    R.string.home_folder_connect_choose_directory_button
                                },
                            ),
                            color = colors.ink,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End),
                        ) {
                            TextButton(
                                onClick = { error = null; picked = null; mode = ConnectMode.None },
                                enabled = !busy,
                            ) {
                                Text(stringResource(R.string.home_folder_cancel))
                            }
                            OutlinedButton(
                                onClick = { if (!busy) treePicker() },
                                enabled = !busy,
                            ) {
                                Text(
                                    stringResource(
                                        if (current.kind == ConnectionKind.Repo) {
                                            R.string.home_folder_connect_choose_repository_button
                                        } else {
                                            R.string.home_folder_connect_choose_directory_button
                                        },
                                    ),
                                )
                            }
                        }
                    } else {
                        Text(chosen.name, style = MaterialTheme.typography.titleMedium, color = colors.ink)
                        Text(
                            text = stringResource(
                                if (chosen.kind == ConnectionKind.Repo) {
                                    R.string.home_folder_connect_kind_repository
                                } else {
                                    R.string.home_folder_connect_kind_directory
                                },
                            ),
                            color = colors.secondary,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                        Text(
                            text = stringResource(R.string.home_folder_connect_sync_shared),
                            color = colors.secondary,
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End),
                        ) {
                            TextButton(
                                onClick = { error = null; picked = null; if (!busy) treePicker() },
                                enabled = !busy,
                            ) {
                                Text(
                                    stringResource(
                                        if (chosen.kind == ConnectionKind.Repo) {
                                            R.string.home_folder_connect_choose_repository_button
                                        } else {
                                            R.string.home_folder_connect_choose_directory_button
                                        },
                                    ),
                                )
                            }
                            Button(
                                onClick = { submitTree() },
                                enabled = !busy,
                            ) {
                                Text(stringResource(R.string.home_folder_connect_confirm))
                            }
                        }
                    }
                }
            }
        }
    }
}
