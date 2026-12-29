package dev.basa.android.tasks

import android.Manifest
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner
import dev.basa.android.R
import dev.basa.android.app.Workspace
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.text.font.FontWeight
import dev.basa.android.ui.BasaSwitch
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import kotlinx.coroutines.CancellationException

private const val KEY_EXACT_PROMPTED = "reminders.exactPrompted"

private fun hasNotificationPermission(context: Context): Boolean =
    Build.VERSION.SDK_INT < 33 ||
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

@Composable
fun TaskReminderSettings(workspace: Workspace) {
    val context = LocalContext.current
    val reminders = workspace.reminders

    var enabled by remember { mutableStateOf(reminders.enabled) }
    var allowed by remember { mutableStateOf(reminders.notificationsAllowed) }
    var exact by remember { mutableStateOf(reminders.exactAllowed()) }
    var appNotificationsOn by remember { mutableStateOf(true) }
    var channelBlocked by remember { mutableStateOf(false) }
    var permissionGranted by remember { mutableStateOf(hasNotificationPermission(context)) }
    var requesting by remember { mutableStateOf(false) }
    var denied by remember { mutableStateOf(false) }
    var askExact by remember { mutableStateOf(false) }

    fun refresh() {
        enabled = reminders.enabled
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        appNotificationsOn = manager?.areNotificationsEnabled() ?: false
        channelBlocked = manager?.getNotificationChannel(REMINDER_CHANNEL_ID)?.importance == NotificationManager.IMPORTANCE_NONE
        allowed = reminders.notificationsAllowed
        exact = reminders.exactAllowed()
        permissionGranted = hasNotificationPermission(context)
        if (permissionGranted && allowed) denied = false
    }

    fun enableReminders() {
        val firstEnable = !workspace.taskPrefs.getBoolean(KEY_EXACT_PROMPTED, false)
        if (firstEnable) workspace.taskPrefs.edit().putBoolean(KEY_EXACT_PROMPTED, true).apply()
        reminders.setEnabled(true)
        refresh()
        askExact = firstEnable && !reminders.exactAllowed()
    }

    fun disableReminders() {
        reminders.setEnabled(false)
        refresh()
    }

    fun openSettings(intent: Intent) {
        try {
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
        }
    }

    fun openAppNotificationSettings() {
        openSettings(
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName),
        )
    }

    fun openChannelSettings() {
        openSettings(
            Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                .putExtra(Settings.EXTRA_CHANNEL_ID, REMINDER_CHANNEL_ID),
        )
    }

    fun openExactAlarmSettings() {
        openSettings(
            Intent(
                Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM,
                Uri.parse("package:${context.packageName}"),
            ),
        )
    }

    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        requesting = false
        if (granted) {
            denied = false
            enableReminders()
        } else {
            denied = true
            refresh()
        }
    }

    fun requestNotificationPermission() {
        if (Build.VERSION.SDK_INT >= 33 && !permissionGranted) {
            requesting = true
            permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            if (channelBlocked) openChannelSettings() else openAppNotificationSettings()
        }
    }

    LaunchedEffect(Unit) {
        ensureReminderChannel(context)
        refresh()
    }

    val lifecycleOwner = context as? LifecycleOwner
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                refresh()
                if (reminders.enabled) reminders.schedule()
            }
        }
        lifecycleOwner?.lifecycle?.addObserver(observer)
        onDispose { lifecycleOwner?.lifecycle?.removeObserver(observer) }
    }

    val toggleLabel = stringResource(R.string.tasks_reminder_toggle)
    val sectionTitle = stringResource(R.string.tasks_reminder_settings_title)

    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        Text(
            sectionTitle,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            color = colors.ink,
            modifier = Modifier.semantics { heading() },
        )
        FormCard {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .padding(horizontal = Space.card, vertical = Space.row),
                horizontalArrangement = Arrangement.spacedBy(Space.inline),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                    Text(toggleLabel, style = MaterialTheme.typography.bodyLarge, color = colors.ink)
                    Text(
                        stringResource(R.string.tasks_reminder_enabled_explain),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                }
                BasaSwitch(
                    checked = enabled,
                    onCheckedChange = { checked ->
                        if (!requesting) {
                            if (!checked) {
                                disableReminders()
                            } else if (Build.VERSION.SDK_INT >= 33 && !hasNotificationPermission(context)) {
                                requesting = true
                                permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                            } else {
                                enableReminders()
                            }
                        }
                    },
                    enabled = !requesting,
                    modifier = Modifier.semantics { contentDescription = toggleLabel },
                )
            }
            // A row that ends in a text button takes its room below from the button's own target.
            val buttonRow = Modifier.fillMaxWidth().padding(start = Space.card, top = Space.row, end = Space.card, bottom = Space.line)
            val showBlocked = !allowed || (denied && !permissionGranted)
            if (showBlocked) {
                FormDivider()
                Column(buttonRow, verticalArrangement = Arrangement.spacedBy(Space.line)) {
                    Text(
                        stringResource(R.string.tasks_reminder_permission_title),
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.ink,
                    )
                    val blockedMessage = when {
                        channelBlocked -> R.string.tasks_reminder_channel_blocked
                        !permissionGranted -> R.string.tasks_reminder_permission_blocked
                        !appNotificationsOn -> R.string.tasks_reminder_blocked
                        else -> R.string.tasks_reminder_permission_restricted
                    }
                    Text(
                        stringResource(blockedMessage),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.danger,
                    )
                    if (!permissionGranted) {
                        Text(
                            stringResource(R.string.tasks_reminder_permission_explain),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                        TextButton(
                            onClick = { requestNotificationPermission() },
                            enabled = !requesting,
                            contentPadding = PaddingValues(),
                            modifier = Modifier.heightIn(min = 48.dp),
                        ) {
                            Text(stringResource(R.string.tasks_reminder_permission_allow))
                        }
                    }
                    TextButton(
                        onClick = { if (channelBlocked) openChannelSettings() else openAppNotificationSettings() },
                        contentPadding = PaddingValues(),
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.tasks_reminder_open_settings))
                    }
                }
            }
            if (enabled && allowed && !exact) {
                FormDivider()
                Column(buttonRow, verticalArrangement = Arrangement.spacedBy(Space.line)) {
                    Text(
                        stringResource(R.string.tasks_reminder_approximate),
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.ink,
                    )
                    Text(
                        stringResource(R.string.tasks_reminder_approximate_explain),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                    TextButton(
                        onClick = { openExactAlarmSettings() },
                        contentPadding = PaddingValues(),
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.tasks_reminder_allow_exact))
                    }
                }
            } else if (enabled && allowed && exact) {
                FormDivider()
                Text(
                    stringResource(R.string.tasks_reminder_exact),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                    modifier = Modifier.padding(horizontal = Space.card, vertical = Space.row),
                )
            }
        }
        FormFooter(stringResource(R.string.tasks_reminder_footer))
    }

    if (askExact) {
        AlertDialog(
            onDismissRequest = { askExact = false },
            title = { Text(stringResource(R.string.tasks_reminder_exact_prompt_title)) },
            text = { Text(stringResource(R.string.tasks_reminder_exact_prompt)) },
            confirmButton = {
                TextButton(onClick = {
                    askExact = false
                    openExactAlarmSettings()
                }) {
                    Text(stringResource(R.string.tasks_reminder_allow_exact))
                }
            },
            dismissButton = {
                TextButton(onClick = { askExact = false }) {
                    Text(stringResource(R.string.tasks_reminder_exact_not_now))
                }
            },
        )
    }
}
