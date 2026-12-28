package dev.basa.android.calendar

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color as AndroidColor
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.BasaIconButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.launch

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

internal fun sourceColor(color: UInt): Color = Color(0xFF000000L or (color.toLong() and 0xFFFFFFL))

/** Connect, retry or explain why device events are missing. Still renders vault rows around it. */
@Composable
internal fun CalendarConnectionCard(workspace: Workspace) {
    val store = workspace.calendar
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val prefs = workspace.taskPrefs
    val launcher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        val read = ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CALENDAR) == PackageManager.PERMISSION_GRANTED
        if (read) {
            scope.launch { store.connect() }
        } else {
            val activity = context.findActivity()
            val asked = prefs.getBoolean(KEY_ASKED, false)
            val canAsk = activity?.shouldShowRequestPermissionRationale(Manifest.permission.READ_CALENDAR) == true
            store.permissionRefused(restricted = asked && !canAsk)
        }
    }

    fun requestAccess() {
        val read = ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CALENDAR) == PackageManager.PERMISSION_GRANTED
        if (read) {
            scope.launch { store.connect() }
        } else {
            prefs.edit().putBoolean(KEY_ASKED, true).apply()
            launcher.launch(arrayOf(Manifest.permission.READ_CALENDAR, Manifest.permission.WRITE_CALENDAR))
        }
    }

    if (store.connected && store.failure == null) return
    val failure = store.failure
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .surfaceCard(14.dp)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val message = when {
            failure != null -> stringResource(failure.messageRes)
            else -> stringResource(R.string.tasks_calendar_disconnected_body)
        }
        if (failure == null) {
            Text(
                text = stringResource(R.string.tasks_calendar_disconnected_title),
                style = MaterialTheme.typography.titleMedium,
                color = colors.ink,
            )
        }
        Text(
            text = message,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
        )
        when {
            failure == null -> {
                Text(
                    text = stringResource(R.string.tasks_calendar_permission_explain),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                Button(
                    onClick = { requestAccess() },
                    enabled = !store.connecting,
                    modifier = Modifier.heightIn(min = 48.dp),
                ) {
                    if (store.connecting) {
                        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                    } else {
                        Text(stringResource(R.string.tasks_calendar_connect))
                    }
                }
            }
            else -> {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = { requestAccess() },
                        enabled = !store.connecting,
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        if (store.connecting) {
                            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                        } else {
                            Text(stringResource(R.string.tasks_calendar_retry))
                        }
                    }
                    if (failure.inSettings) {
                        OutlinedButton(
                            onClick = {
                                val intent = Intent(
                                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                    Uri.fromParts("package", context.packageName, null),
                                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                try {
                                    context.startActivity(intent)
                                } catch (_: Exception) {
                                    workspace.notice(workspace.application.getString(R.string.tasks_calendar_settings))
                                }
                            },
                            modifier = Modifier.heightIn(min = 48.dp),
                        ) {
                            Text(stringResource(R.string.tasks_calendar_settings))
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun CalendarSourceList(workspace: Workspace, onBack: () -> Unit) {
    val store = workspace.calendar
    val colors = LocalBasaColors.current
    var confirmDisconnect by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { store.refreshSources() }
    Column(Modifier.fillMaxSize().canvasBackground()) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasaIconButton(
                icon = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                label = stringResource(R.string.foundation_accessibility_back),
                onClick = onBack,
            )
            Text(
                text = stringResource(R.string.tasks_calendar_sources),
                style = MaterialTheme.typography.titleLarge,
                color = colors.ink,
            )
        }
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            CalendarConnectionCard(workspace)
            val accounts = store.calendars.groupBy { it.account }.toSortedMap()
            if (accounts.isEmpty() && store.connected && store.failure == null) {
                Text(
                    text = stringResource(R.string.tasks_calendar_no_calendars),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
            for ((account, list) in accounts) {
                Text(
                    text = if (account.isEmpty()) stringResource(R.string.tasks_calendar_sources) else account,
                    style = MaterialTheme.typography.titleSmall,
                    color = colors.secondary,
                    modifier = Modifier.padding(top = 8.dp),
                )
                for (source in list.sortedWith(compareBy<CalendarSource> { it.title }.thenBy { it.id })) {
                    val shown = source.id !in store.hidden
                    val label = stringResource(
                        if (shown) R.string.tasks_calendar_hide_calendar else R.string.tasks_calendar_show_calendar,
                        source.title,
                    )
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 48.dp)
                            .toggleable(
                                value = shown,
                                role = Role.Switch,
                                onValueChange = { store.setHidden(source.id, !it) },
                            )
                            .semantics { contentDescription = label }
                            .padding(horizontal = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(
                            Modifier
                                .size(12.dp)
                                .background(sourceColor(source.color), CircleShape),
                        )
                        Spacer(Modifier.width(10.dp))
                        Text(
                            text = source.title,
                            style = MaterialTheme.typography.bodyLarge,
                            color = colors.ink,
                            modifier = Modifier.weight(1f),
                        )
                        Switch(checked = shown, onCheckedChange = null)
                    }
                }
            }
            if (store.connected) {
                TextButton(
                    onClick = { confirmDisconnect = true },
                    modifier = Modifier.heightIn(min = 48.dp),
                ) {
                    Text(stringResource(R.string.tasks_calendar_disconnect), color = colors.danger)
                }
            }
        }
    }
    if (confirmDisconnect) {
        AlertDialog(
            onDismissRequest = { confirmDisconnect = false },
            title = { Text(stringResource(R.string.tasks_calendar_disconnect_confirm_title)) },
            text = { Text(stringResource(R.string.tasks_calendar_disconnect_confirm_body)) },
            confirmButton = {
                TextButton(onClick = { confirmDisconnect = false; store.disconnect() }) {
                    Text(stringResource(R.string.tasks_calendar_disconnect), color = colors.danger)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmDisconnect = false }) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            },
        )
    }
}

private const val KEY_ASKED = "calendar.asked"
