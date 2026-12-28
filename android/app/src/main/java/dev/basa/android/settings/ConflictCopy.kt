package dev.basa.android.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Route
import dev.basa.android.sync.HubFailure
import dev.basa.android.sync.HubProblem
import dev.basa.android.sync.HubStatus
import dev.basa.android.sync.SyncResult
import dev.basa.android.sync.Trigger
import dev.basa.android.sync.hubProblemLabel
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.BasaIconButton
import dev.basa.android.ui.LocalBasaColors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.VaultException

private sealed interface CopyState {
    data object Loading : CopyState
    data class NeedsDownload(val size: ULong) : CopyState
    data object Missing : CopyState
    data object Failed : CopyState
    data class Ready(val text: String) : CopyState
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConflictCopy(workspace: Workspace, path: String, onClose: () -> Unit) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val navigator = workspace.navigator
    val hubState by workspace.sync.state.collectAsState()
    var state by remember(path) { mutableStateOf<CopyState>(CopyState.Loading) }
    var reload by remember { mutableIntStateOf(0) }
    var syncBusy by remember { mutableStateOf(false) }
    var showMetered by remember { mutableStateOf(false) }
    var meteredSize by remember { mutableStateOf<ULong?>(null) }
    var syncError by remember { mutableStateOf<String?>(null) }
    val originalPath = remember(path) { originalPathForCopy(path) }
    val pages = workspace.pages
    val originalPage = remember(originalPath, pages) {
        originalPath?.let { target -> pages.firstOrNull { it.path == target } }
    }
    val deferredSize = hubState.largeFiles.firstOrNull { it.path == path && !it.downloaded }?.size
    val sheetLocked = syncBusy || showMetered

    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { value -> value != SheetValue.Hidden || !sheetLocked },
    )

    LaunchedEffect(path, reload, deferredSize) {
        if (deferredSize != null) {
            state = CopyState.NeedsDownload(deferredSize)
            return@LaunchedEffect
        }
        state = CopyState.Loading
        state = try {
            CopyState.Ready(workspace.perform { it.readConflictCopy(path) })
        } catch (error: CancellationException) {
            throw error
        } catch (_: VaultException.PageNotFound) {
            CopyState.Missing
        } catch (_: Throwable) {
            CopyState.Failed
        }
    }

    fun download(allowMetered: Boolean, size: ULong) {
        if (syncBusy) return
        syncBusy = true
        syncError = null
        scope.launch {
            try {
                workspace.sync.download(path, allowMetered)
                reload += 1
            } catch (error: CancellationException) {
                throw error
            } catch (error: HubFailure) {
                if (!allowMetered && error.problem == HubProblem.METERED) {
                    meteredSize = size
                    showMetered = true
                } else {
                    syncError = context.getString(hubProblemLabel(error.problem))
                }
            } catch (_: Throwable) {
                syncError = context.getString(R.string.settings_hub_generic_failure)
            } finally {
                syncBusy = false
            }
        }
    }

    fun syncAgain(allowMetered: Boolean) {
        if (syncBusy) return
        syncBusy = true
        syncError = null
        scope.launch {
            try {
                val result = workspace.sync.synchronize(Trigger.MANUAL, allowMetered)
                if (!allowMetered && result == SyncResult.WAITING &&
                    workspace.sync.state.value.status == HubStatus.METERED
                ) {
                    meteredSize = null
                    showMetered = true
                } else {
                    reload += 1
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: HubFailure) {
                if (!allowMetered && error.problem == HubProblem.METERED) {
                    meteredSize = null
                    showMetered = true
                } else {
                    syncError = context.getString(hubProblemLabel(error.problem))
                }
            } catch (_: Throwable) {
                syncError = context.getString(R.string.settings_hub_generic_failure)
            } finally {
                syncBusy = false
            }
        }
    }

    fun openOriginal() {
        val target = originalPath
        onClose()
        if (target != null && originalPage != null) {
            navigator.open(originalPage.id)
        } else {
            navigator.go(Route.Files)
        }
    }

    ModalBottomSheet(
        onDismissRequest = { if (!sheetLocked) onClose() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().fillMaxHeight(0.92f).padding(horizontal = 16.dp),
        ) {
            // Content is inset so sheet edges stay clear of system gestures.
            Row(
                modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BasaIconButton(
                    icon = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                    label = stringResource(R.string.foundation_accessibility_back),
                    enabled = !sheetLocked,
                    onClick = onClose,
                )
                Spacer(Modifier.width(4.dp))
                Text(
                    text = stringResource(R.string.settings_conflict_copy_title),
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
            }
            Text(
                text = path,
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
            Text(
                text = stringResource(R.string.settings_conflict_copy_hint),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(horizontal = 4.dp, vertical = 4.dp),
            )
            Spacer(Modifier.height(8.dp))
            Box(Modifier.fillMaxWidth().weight(1f)) {
                when (val current = state) {
                    CopyState.Loading -> {
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                            horizontalArrangement = Arrangement.Center,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            ActivityMark(ActivityKind.Checking, Modifier.size(22.dp))
                            Spacer(Modifier.width(10.dp))
                            Text(
                                stringResource(R.string.foundation_loading),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.secondary,
                            )
                        }
                    }

                    is CopyState.NeedsDownload -> {
                        Column(
                            modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Text(
                                text = stringResource(R.string.settings_conflict_download_required),
                                style = MaterialTheme.typography.bodyLarge,
                                color = colors.ink,
                                textAlign = TextAlign.Center,
                            )
                            Button(
                                onClick = { download(false, current.size) },
                                enabled = !syncBusy,
                            ) {
                                Text(stringResource(R.string.settings_conflict_download))
                            }
                        }
                    }

                    CopyState.Missing, CopyState.Failed -> {
                        Column(
                            modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Text(
                                text = stringResource(
                                    if (current == CopyState.Missing) {
                                        R.string.settings_conflict_copy_missing
                                    } else {
                                        R.string.settings_conflict_copy_failed
                                    },
                                ),
                                style = MaterialTheme.typography.bodyLarge,
                                color = colors.ink,
                                textAlign = TextAlign.Center,
                            )
                            TextButton(
                                onClick = { syncAgain(false) },
                                enabled = !syncBusy,
                            ) {
                                Text(stringResource(R.string.settings_conflict_sync_again))
                            }
                            if (current == CopyState.Failed) {
                                TextButton(onClick = { reload += 1 }, enabled = !syncBusy) {
                                    Text(stringResource(R.string.foundation_retry))
                                }
                            }
                        }
                    }

                    is CopyState.Ready -> {
                        if (current.text.isEmpty()) {
                            Text(
                                text = stringResource(R.string.settings_conflict_copy_empty),
                                style = MaterialTheme.typography.bodyLarge,
                                color = colors.secondary,
                                modifier = Modifier.fillMaxWidth().padding(top = 24.dp),
                                textAlign = TextAlign.Center,
                            )
                        } else {
                            val contentScroll = rememberScrollState()
                            Box(
                                Modifier.fillMaxWidth().verticalScroll(contentScroll)
                                    .padding(start = 4.dp, end = 4.dp, bottom = 16.dp),
                            ) {
                                SelectionContainer {
                                    Text(
                                        text = current.text,
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = colors.ink,
                                        modifier = Modifier.fillMaxWidth(),
                                    )
                                }
                            }
                        }
                    }
                }
            }
            syncError?.let { text ->
                Text(
                    text = text,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.danger,
                    modifier = Modifier.padding(horizontal = 4.dp, vertical = 4.dp),
                )
            }
            Row(
                modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (syncBusy) {
                    ActivityMark(ActivityKind.Transfer, Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(
                        stringResource(R.string.settings_hub_busy),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
                Spacer(Modifier.weight(1f))
                TextButton(
                    onClick = { openOriginal() },
                    enabled = originalPath != null && !sheetLocked,
                ) {
                    Text(stringResource(R.string.settings_conflict_open_original))
                }
            }
        }
        if (showMetered) {
            MeteredConsent(
                sizeBytes = meteredSize,
                onConfirm = {
                    val size = meteredSize
                    val pendingSync = state is CopyState.Missing || state is CopyState.Failed
                    showMetered = false
                    if (pendingSync) syncAgain(true) else if (size != null) download(true, size)
                },
                onDismiss = { showMetered = false },
            )
        }
    }
}

/** The page a conflict copy belongs beside; follows the copy naming used by the vault. */
fun originalPathForCopy(copyPath: String): String? {
    val slash = copyPath.lastIndexOf('/')
    val dir = if (slash >= 0) copyPath.substring(0, slash) else ""
    val name = if (slash >= 0) copyPath.substring(slash + 1) else copyPath
    if (!name.endsWith(".md")) return null
    val stem = name.dropLast(3)
    val marker = stem.lastIndexOf(" (conflict ")
    if (marker <= 0) return null
    val original = stem.substring(0, marker) + ".md"
    return if (dir.isEmpty()) original else "$dir/$original"
}
