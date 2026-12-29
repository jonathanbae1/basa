package dev.basa.android.settings

import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SecureTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.HoldArrival
import dev.basa.android.sync.HubFailure
import dev.basa.android.sync.HubProblem
import dev.basa.android.sync.HubStatus
import dev.basa.android.sync.hubProblemLabel
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiSyncHold
import uniffi.basa_ffi.FfiSyncReport

@Composable
fun MeteredConsent(sizeBytes: ULong?, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val sizeText = sizeBytes?.let { Formatter.formatShortFileSize(context, it.toLong()) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.settings_metered_title)) },
        text = {
            Text(
                if (sizeText != null) {
                    stringResource(R.string.settings_metered_download_message, sizeText)
                } else {
                    stringResource(R.string.settings_metered_sync_message)
                },
            )
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(stringResource(R.string.settings_metered_continue))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.foundation_cancel))
            }
        },
    )
}

@Composable
fun HubSettings(workspace: Workspace) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state by workspace.sync.state.collectAsState()
    var editing by rememberSaveable { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var actionError by remember { mutableStateOf<String?>(null) }
    var confirmDisconnect by remember { mutableStateOf(false) }
    var confirmHold by remember { mutableStateOf<FfiSyncHold?>(null) }
    LockSheet(busy)

    fun runAction(work: suspend () -> Unit) {
        if (busy) return
        busy = true
        actionError = null
        scope.launch {
            try {
                work()
            } catch (error: CancellationException) {
                throw error
            } catch (error: HubFailure) {
                actionError = context.getString(hubProblemLabel(error.problem))
            } catch (_: Throwable) {
                actionError = context.getString(R.string.settings_hub_generic_failure)
            } finally {
                busy = false
            }
        }
    }

    when {
        state.status == HubStatus.LOADING && state.configuration == null -> {
            Row(
                modifier = Modifier.fillMaxWidth().padding(vertical = Space.end),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ActivityMark(ActivityKind.Checking, Modifier.size(22.dp))
                Spacer(Modifier.width(Space.inline))
                Text(
                    stringResource(R.string.foundation_loading),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
        }

        editing -> HubSetup(workspace, onDone = { editing = false })

        state.configuration == null -> HubSetup(workspace, onDone = {})

        else -> {
            val config = state.configuration
            val hold = state.hold
            Column(
                modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = Space.end),
                verticalArrangement = Arrangement.spacedBy(Space.section),
            ) {
                if (config != null) {
                    SettingsGroup(footer = stringResource(R.string.settings_hub_token_note)) {
                        SettingsInfoRow(
                            title = stringResource(R.string.settings_hub_url),
                            value = config.url,
                        )
                        SettingsInfoRow(
                            title = stringResource(R.string.settings_hub_device),
                            value = config.device,
                        )
                        SettingsActionRow(
                            title = stringResource(
                                if (state.connected) R.string.settings_hub_update else R.string.settings_connect_hub,
                            ),
                            enabled = !state.busy && !busy,
                            onClick = { editing = true },
                        )
                    }
                }
                state.report?.let { report -> ReportDetails(report) }
                if (hold != null && state.problem == null) {
                    SettingsGroup(title = stringResource(R.string.settings_section_hold)) {
                        Column(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.card, vertical = Space.row),
                            verticalArrangement = Arrangement.spacedBy(Space.line),
                        ) {
                            Text(
                                text = stringResource(R.string.sync_hold_detail, hold.holder, hold.reason),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.ink,
                            )
                            Text(
                                text = if (hold.expired) {
                                    stringResource(R.string.sync_hold_expired)
                                } else {
                                    stringResource(
                                        R.string.sync_hold_expires,
                                        formatLocalDateTime(hold.expiresMs, context),
                                    )
                                },
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.secondary,
                            )
                        }
                        SettingsActionRow(
                            title = stringResource(R.string.settings_hub_release_hold),
                            enabled = !busy && !state.busy,
                            onClick = { confirmHold = hold },
                        )
                    }
                }
                if (state.connected || state.problem != null) {
                    SettingsGroup(footer = stringResource(R.string.settings_hub_disconnect_note)) {
                        SettingsActionRow(
                            title = stringResource(R.string.settings_hub_disconnect),
                            destructive = true,
                            enabled = !busy && !state.busy,
                            onClick = { confirmDisconnect = true },
                        )
                    }
                }
                if (busy) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ActivityMark(ActivityKind.Transfer, Modifier.size(20.dp))
                        Spacer(Modifier.width(Space.inline))
                        Text(
                            stringResource(R.string.settings_hub_busy),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    }
                }
                actionError?.let { text ->
                    Text(
                        text = text,
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.danger,
                    )
                }
            }

            if (confirmDisconnect) {
                AlertDialog(
                    onDismissRequest = { if (!busy) confirmDisconnect = false },
                    title = { Text(stringResource(R.string.settings_hub_disconnect_title)) },
                    text = { Text(stringResource(R.string.settings_hub_disconnect_message)) },
                    confirmButton = {
                        TextButton(
                            enabled = !busy,
                            onClick = {
                                confirmDisconnect = false
                                runAction { workspace.sync.disconnect() }
                            },
                        ) {
                            Text(stringResource(R.string.settings_hub_disconnect_confirm), color = colors.danger)
                        }
                    },
                    dismissButton = {
                        TextButton(enabled = !busy, onClick = { confirmDisconnect = false }) {
                            Text(stringResource(R.string.foundation_cancel))
                        }
                    },
                )
            }
            val pendingHold = confirmHold
            if (pendingHold != null) {
                AlertDialog(
                    onDismissRequest = { if (!busy) confirmHold = null },
                    title = { Text(stringResource(R.string.settings_hub_release_title)) },
                    text = {
                        Text(
                            stringResource(
                                if (pendingHold.expired) {
                                    R.string.sync_hold_expired_release_warning
                                } else {
                                    R.string.sync_hold_release_warning
                                },
                                pendingHold.holder,
                            ),
                        )
                    },
                    confirmButton = {
                        TextButton(
                            enabled = !busy,
                            onClick = {
                                confirmHold = null
                                runAction { workspace.sync.release(pendingHold) }
                            },
                        ) {
                            Text(stringResource(R.string.settings_hub_release_confirm), color = colors.danger)
                        }
                    },
                    dismissButton = {
                        TextButton(enabled = !busy, onClick = { confirmHold = null }) {
                            Text(stringResource(R.string.foundation_cancel))
                        }
                    },
                )
            }
        }
    }
}


@Composable
private fun ReportDetails(report: FfiSyncReport) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val folder = stringResource(R.string.settings_hub_workspace_folder)
    fun folderName(path: String): String = if (path.isEmpty() || path == ".") folder else path
    val rejected = report.rejected.map { it.path }
    val deferred = report.deferred.map { it.path }
    val excluded = report.excluded.map { it.item }
    val local = report.incompleteLocal.map { folderName(it) }
    val hub = report.incompleteHub.map { folderName(it) }
    val hasAny = rejected.isNotEmpty() || deferred.isNotEmpty() || excluded.isNotEmpty() ||
        local.isNotEmpty() || hub.isNotEmpty() || report.warnings.isNotEmpty()
    if (!hasAny) return
    SettingsGroup(title = stringResource(R.string.settings_section_last_sync)) {
        Text(
            text = context.getString(R.string.sync_last_completed, formatLocalDateTime(report.finishedMs, context)),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
            modifier = Modifier.padding(horizontal = Space.card, vertical = Space.row),
        )
        DetailGroup(stringResource(R.string.settings_hub_rejected), rejected)
        DetailGroup(stringResource(R.string.settings_hub_deferred), deferred)
        DetailGroup(stringResource(R.string.settings_hub_excluded), excluded)
        DetailGroup(stringResource(R.string.settings_hub_incomplete_local), local)
        DetailGroup(stringResource(R.string.settings_hub_incomplete_hub), hub)
        if (report.warnings.isNotEmpty()) {
            Text(
                text = stringResource(R.string.settings_hub_warnings),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(horizontal = Space.card, vertical = Space.row),
            )
        }
    }
}

@Composable
private fun DetailGroup(label: String, paths: List<String>) {
    if (paths.isEmpty()) return
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.card, vertical = Space.row),
        verticalArrangement = Arrangement.spacedBy(Space.line),
    ) {
        Text(label, style = MaterialTheme.typography.labelLarge, color = colors.secondary)
        for (path in paths) {
            Text(path, style = MaterialTheme.typography.bodyMedium, color = colors.ink)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HubSetup(workspace: Workspace, onDone: () -> Unit) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state by workspace.sync.state.collectAsState()
    val config = state.configuration
    var address by rememberSaveable { mutableStateOf(config?.url ?: "") }
    var device by rememberSaveable { mutableStateOf(config?.device ?: "android") }
    val tokenState = remember { TextFieldState() }
    var pendingSecret by remember { mutableStateOf("") }
    var connecting by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirmAddress by remember { mutableStateOf<String?>(null) }
    var showMetered by remember { mutableStateOf(false) }
    var refocusToken by remember { mutableStateOf(false) }
    val urlFocus = remember { FocusRequester() }
    val deviceFocus = remember { FocusRequester() }
    val tokenFocus = remember { FocusRequester() }
    val tokenText = tokenState.text.toString()
    val mutating = connecting || confirmAddress != null || showMetered
    LockSheet(mutating)
    HoldArrival(workspace.navigator, dirty = mutating || tokenText.isNotEmpty())

    DisposableEffect(Unit) {
        onDispose {
            tokenState.clearText()
            pendingSecret = ""
        }
    }
    LaunchedEffect(refocusToken) {
        if (refocusToken) {
            refocusToken = false
            tokenFocus.requestFocus()
        }
    }

    val canSubmit = !connecting && !state.busy && address.isNotBlank() && device.isNotBlank() && tokenText.isNotBlank()

    fun submit(allowMetered: Boolean) {
        if (connecting) return
        val secret = pendingSecret.ifEmpty { tokenState.text.toString().trim() }
        val targetAddress = address.trim()
        val targetDevice = device.trim()
        if (targetAddress.isEmpty() || targetDevice.isEmpty() || secret.isEmpty()) return
        pendingSecret = secret
        connecting = true
        error = null
        scope.launch {
            try {
                workspace.sync.connect(targetAddress, targetDevice, secret, allowMetered)
                pendingSecret = ""
                tokenState.clearText()
                onDone()
            } catch (failure: CancellationException) {
                throw failure
            } catch (failure: HubFailure) {
                if (failure.problem == HubProblem.METERED && !allowMetered) {
                    showMetered = true
                } else {
                    pendingSecret = ""
                    error = context.getString(hubProblemLabel(failure.problem))
                    refocusToken = true
                }
            } catch (_: Throwable) {
                pendingSecret = ""
                error = context.getString(R.string.settings_hub_generic_failure)
                refocusToken = true
            } finally {
                connecting = false
            }
        }
    }

    fun begin() {
        if (!canSubmit) return
        val trimmedAddress = address.trim()
        val secret = tokenState.text.toString().trim()
        pendingSecret = secret
        tokenState.clearText()
        error = null
        val currentUrl = config?.url
        if (currentUrl != null && trimmedAddress != currentUrl) {
            confirmAddress = trimmedAddress
        } else {
            submit(allowMetered = false)
        }
    }

    Column(
        modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = Space.end),
        verticalArrangement = Arrangement.spacedBy(Space.group),
    ) {
        BasaTextField(
            value = address,
            onValueChange = { next ->
                if (next != address) {
                    address = next
                    tokenState.clearText()
                    pendingSecret = ""
                    error = null
                }
            },
            modifier = Modifier.fillMaxWidth().focusRequester(urlFocus),
            enabled = !connecting,
            singleLine = true,
            label = { Text(stringResource(R.string.settings_hub_address)) },
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                keyboardType = KeyboardType.Uri,
                imeAction = ImeAction.Next,
            ),
            keyboardActions = KeyboardActions(onNext = { deviceFocus.requestFocus() }),
        )
        BasaTextField(
            value = device,
            onValueChange = { device = it },
            modifier = Modifier.fillMaxWidth().focusRequester(deviceFocus),
            enabled = !connecting,
            singleLine = true,
            label = { Text(stringResource(R.string.settings_hub_device_label)) },
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                imeAction = ImeAction.Next,
            ),
            keyboardActions = KeyboardActions(onNext = { tokenFocus.requestFocus() }),
        )
        // BasaTextField has no secure variant; this takes its filled, unlined look.
        SecureTextField(
            state = tokenState,
            modifier = Modifier.fillMaxWidth().focusRequester(tokenFocus),
            enabled = !connecting,
            shape = RoundedCornerShape(16.dp),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = colors.card,
                unfocusedContainerColor = colors.card,
                disabledContainerColor = colors.card.copy(alpha = 0.6f),
                focusedIndicatorColor = Color.Transparent,
                unfocusedIndicatorColor = Color.Transparent,
                disabledIndicatorColor = Color.Transparent,
                focusedLabelColor = colors.accent,
                unfocusedLabelColor = colors.secondary,
                cursorColor = colors.accent,
            ),
            label = { Text(stringResource(R.string.settings_hub_token_label)) },
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                keyboardType = KeyboardType.Password,
                imeAction = ImeAction.Done,
            ),
        )
        Text(
            text = stringResource(R.string.settings_hub_secure_hint),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
        error?.let { text ->
            Text(
                text = text,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.danger,
                )
        }
        if (connecting) {
            Row(
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ActivityMark(ActivityKind.Checking, Modifier.size(20.dp))
                Spacer(Modifier.width(Space.inline))
                Text(
                    stringResource(R.string.settings_hub_connecting),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
        } else {
            GlassButton(
                text = stringResource(R.string.settings_hub_connect_action),
                modifier = Modifier.fillMaxWidth(),
                prominent = true,
                enabled = canSubmit,
                minHeight = 48.dp,
                onClick = { begin() },
            )
        }
        Text(
            text = stringResource(R.string.settings_hub_share_hint),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
    }

    val destination = confirmAddress
    if (destination != null) {
        AlertDialog(
            onDismissRequest = {
                if (!connecting) {
                    confirmAddress = null
                    pendingSecret = ""
                    refocusToken = true
                }
            },
            title = { Text(stringResource(R.string.settings_hub_change_title)) },
            text = { Text(stringResource(R.string.settings_hub_change_message, destination)) },
            confirmButton = {
                TextButton(
                    enabled = !connecting,
                    onClick = {
                        confirmAddress = null
                        submit(allowMetered = false)
                    },
                ) {
                    Text(stringResource(R.string.settings_hub_change_confirm))
                }
            },
            dismissButton = {
                TextButton(
                    enabled = !connecting,
                    onClick = {
                        confirmAddress = null
                        pendingSecret = ""
                        refocusToken = true
                    },
                ) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            },
        )
    }
    if (showMetered) {
        MeteredConsent(
            sizeBytes = null,
            onConfirm = {
                showMetered = false
                submit(allowMetered = true)
            },
            onDismiss = {
                showMetered = false
                pendingSecret = ""
                refocusToken = true
            },
        )
    }
}
