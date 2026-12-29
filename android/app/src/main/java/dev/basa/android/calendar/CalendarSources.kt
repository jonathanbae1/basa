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
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.BasaSwitch
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassIconButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.Space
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
@OptIn(ExperimentalLayoutApi::class)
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
            .surfaceCard()
            .padding(Space.card),
        verticalArrangement = Arrangement.spacedBy(Space.group),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.line)) {
            if (failure == null) {
                Text(
                    text = stringResource(R.string.tasks_calendar_disconnected_title),
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.ink,
                )
            }
            Text(
                text = if (failure != null) {
                    stringResource(failure.messageRes)
                } else {
                    stringResource(R.string.tasks_calendar_disconnected_body) + " " +
                        stringResource(R.string.tasks_calendar_permission_explain)
                },
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
        }
        // This card is part of the screen the glass samples, so its buttons cannot sample it.
        CompositionLocalProvider(LocalGlassBackdrop provides null) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(Space.inline),
                verticalArrangement = Arrangement.spacedBy(Space.inline),
            ) {
                GlassButton(
                    text = stringResource(
                        if (failure == null) R.string.tasks_calendar_connect else R.string.tasks_calendar_retry,
                    ),
                    prominent = failure == null,
                    enabled = !store.connecting,
                    onClick = { requestAccess() },
                )
                if (failure?.inSettings == true) {
                    GlassButton(text = stringResource(R.string.tasks_calendar_settings)) {
                        val intent = Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.fromParts("package", context.packageName, null),
                        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        try {
                            context.startActivity(intent)
                        } catch (_: Exception) {
                            workspace.notice(workspace.application.getString(R.string.tasks_calendar_settings))
                        }
                    }
                }
                if (store.connecting) {
                    CircularProgressIndicator(
                        Modifier.size(18.dp).align(Alignment.CenterVertically),
                        strokeWidth = 2.dp,
                    )
                }
            }
        }
    }
}

/** The calendar list as a panel of its own, with a way back. */
@Composable
fun CalendarSourceList(workspace: Workspace, onBack: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(Modifier.fillMaxSize().canvasBackground()) {
        // Placed like a sheet header: the 44 dp glass of the 48 dp button ends on the margin.
        Box(Modifier.fillMaxWidth().padding(start = Space.screen - 2.dp, end = Space.screen, bottom = Space.group)) {
            CompositionLocalProvider(LocalGlassBackdrop provides null) {
                GlassIconButton(
                    icon = R.drawable.foundation_ic_back,
                    label = stringResource(R.string.foundation_accessibility_back),
                    modifier = Modifier.align(Alignment.CenterStart),
                    onClick = onBack,
                )
            }
            Text(
                text = stringResource(R.string.tasks_calendar_sources),
                modifier = Modifier.align(Alignment.Center).padding(horizontal = 48.dp).semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
                textAlign = TextAlign.Center,
            )
        }
        CalendarSourceRows(workspace)
    }
}

/** Which calendars are shown, grouped by account. */
@Composable
internal fun CalendarSourceRows(workspace: Workspace) {
    val store = workspace.calendar
    val colors = LocalBasaColors.current
    var confirmDisconnect by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { store.refreshSources() }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
        verticalArrangement = Arrangement.spacedBy(Space.section),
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
            Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                Text(
                    text = if (account.isEmpty()) stringResource(R.string.tasks_calendar_sources) else account,
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                    modifier = Modifier.semantics { heading() },
                )
                Column(Modifier.fillMaxWidth().surfaceCard().clip(RoundedCornerShape(18.dp))) {
                    list.sortedWith(compareBy<CalendarSource> { it.title }.thenBy { it.id }).forEachIndexed { index, source ->
                        val shown = source.id !in store.hidden
                        val label = stringResource(
                            if (shown) R.string.tasks_calendar_hide_calendar else R.string.tasks_calendar_show_calendar,
                            source.title,
                        )
                        if (index > 0) {
                            // Starts where the titles do, past the colour dot.
                            HorizontalDivider(
                                Modifier.padding(start = Space.card + 12.dp + Space.inline),
                                thickness = 0.5.dp,
                                color = colors.line,
                            )
                        }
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
                                .padding(horizontal = Space.card, vertical = Space.line),
                            horizontalArrangement = Arrangement.spacedBy(Space.inline),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Box(
                                Modifier
                                    .size(12.dp)
                                    .background(sourceColor(source.color), CircleShape),
                            )
                            Text(
                                text = source.title,
                                style = MaterialTheme.typography.bodyLarge,
                                color = colors.ink,
                                modifier = Modifier.weight(1f),
                            )
                            BasaSwitch(checked = shown, onCheckedChange = null)
                        }
                    }
                }
            }
        }
        if (store.connected) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .surfaceCard()
                    .clip(RoundedCornerShape(18.dp))
                    .clickable(role = Role.Button) { confirmDisconnect = true }
                    .heightIn(min = 48.dp)
                    .padding(horizontal = Space.card, vertical = Space.row),
                contentAlignment = Alignment.CenterStart,
            ) {
                Text(
                    text = stringResource(R.string.tasks_calendar_disconnect),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.danger,
                )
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
