package dev.basa.android.meetings

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.IBinder
import dev.basa.android.R
import dev.basa.android.app.meetingIntent

/** The one microphone foreground service. It only acts on a request already held in memory. */
class RecorderService : Service() {
    private var lastStartId = 0

    override fun onCreate() {
        super.onCreate()
        current = this
        MeetingNotifications.ensureChannels(this)
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        val action = intent?.action
        when (action) {
            actionStart(this) -> {
                val token = intent.getLongExtra(EXTRA_TOKEN, 0L)
                val state = Recording.state.value
                val workspaceId = Recording.workspaceIdFor(token)
                val notification = MeetingNotifications.ongoing(this, state, workspaceId, token)
                val promoted = try {
                    startForeground(
                        MeetingNotifications.ONGOING_ID,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE,
                    )
                    true
                } catch (_: SecurityException) {
                    false
                } catch (_: RuntimeException) {
                    false
                }
                if (!promoted) {
                    Recording.onServiceStartFailed(this, token, CaptureReason.StartRejected, startId)
                    stopSelf(startId)
                    return START_NOT_STICKY
                }
                Recording.onServiceStart(this, token, startId)
            }
            actionPause(this) -> Recording.onServiceCommand(this, Command.Pause, intent?.getLongExtra(EXTRA_TOKEN, 0L) ?: 0L)
            actionStopKeep(this) -> Recording.onServiceCommand(this, Command.StopKeep, intent?.getLongExtra(EXTRA_TOKEN, 0L) ?: 0L)
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        if (current === this) current = null
        Recording.onServiceDestroyed(this)
        super.onDestroy()
    }

    internal fun updateOngoing(state: CaptureState, workspaceId: String?) {
        MeetingNotifications.ensureChannels(this)
        val manager = getSystemService(NotificationManager::class.java) ?: return
        try {
            manager.notify(
                MeetingNotifications.ONGOING_ID,
                MeetingNotifications.ongoing(this, state, workspaceId, state.token),
            )
        } catch (_: SecurityException) {
        }
    }

    internal fun stopStale(startId: Int) {
        if (current === this && lastStartId == startId) {
            try {
                stopForeground(STOP_FOREGROUND_REMOVE)
            } catch (_: Exception) {
            }
        }
        stopSelf(startId)
    }

    internal fun stopIdle() {
        if (lastStartId != 0) stopSelf(lastStartId) else stopSelf()
    }

    internal fun finishFromRecording() {
        try {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } catch (_: Exception) {
        }
        getSystemService(NotificationManager::class.java)?.cancel(MeetingNotifications.ONGOING_ID)
        if (lastStartId != 0) stopSelf(lastStartId) else stopSelf()
    }

    internal enum class Command { Pause, StopKeep }

    internal companion object {
        internal var current: RecorderService? = null
        private const val EXTRA_TOKEN = "token"

        internal fun actionStart(context: Context) = "${context.packageName}.meetings.START"
        internal fun actionPause(context: Context) = "${context.packageName}.meetings.PAUSE"
        internal fun actionStopKeep(context: Context) = "${context.packageName}.meetings.STOP_KEEP"

        internal fun startIntent(context: Context, token: Long): Intent =
            Intent(context, RecorderService::class.java)
                .setAction(actionStart(context))
                .putExtra(EXTRA_TOKEN, token)

        internal fun commandIntent(context: Context, action: String, token: Long): Intent =
            Intent(context, RecorderService::class.java)
                .setAction(action)
                .setData(Uri.parse("basa-meeting://command/$action/$token"))
                .putExtra(EXTRA_TOKEN, token)
    }
}

internal object MeetingNotifications {
    const val ONGOING_ID = 0x4D47
    const val ALERT_ID = 0x4D48
    const val RECORDING_CHANNEL = "meetings_recording"
    const val ALERTS_CHANNEL = "meetings_alerts"

    fun ensureChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (manager.getNotificationChannel(RECORDING_CHANNEL) == null) {
            val channel = NotificationChannel(
                RECORDING_CHANNEL,
                context.getString(R.string.meetings_channel_recording_name),
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = context.getString(R.string.meetings_channel_recording_description)
                setShowBadge(false)
                lockscreenVisibility = Notification.VISIBILITY_PRIVATE
                setSound(null, null)
                enableVibration(false)
            }
            manager.createNotificationChannel(channel)
        }
        if (manager.getNotificationChannel(ALERTS_CHANNEL) == null) {
            val channel = NotificationChannel(
                ALERTS_CHANNEL,
                context.getString(R.string.meetings_channel_alerts_name),
                NotificationManager.IMPORTANCE_DEFAULT,
            ).apply {
                description = context.getString(R.string.meetings_channel_alerts_description)
                lockscreenVisibility = Notification.VISIBILITY_PRIVATE
            }
            manager.createNotificationChannel(channel)
        }
    }

    fun ongoing(context: Context, state: CaptureState, workspaceId: String?, token: Long): Notification {
        ensureChannels(context)
        val paused = state.phase == CapturePhase.PersonPaused || state.phase == CapturePhase.SystemPaused
        val builder = Notification.Builder(context, RECORDING_CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(context.getString(R.string.meetings_notification_recording_title))
            .setContentText(context.getString(if (paused) R.string.meetings_notification_paused_text else R.string.meetings_notification_recording_text))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
        if (!workspaceId.isNullOrEmpty()) {
            builder.setContentIntent(
                PendingIntent.getActivity(
                    context,
                    0,
                    meetingIntent(context, workspaceId),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                ),
            )
        }
        if (state.phase == CapturePhase.Running) {
            val pause = PendingIntent.getService(
                context,
                1,
                RecorderService.commandIntent(context, RecorderService.actionPause(context), token),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            builder.addAction(
                Notification.Action.Builder(
                    Icon.createWithResource(context, R.drawable.meetings_ic_pause),
                    context.getString(R.string.meetings_notification_action_pause),
                    pause,
                ).build(),
            )
        }
        if (state.phase == CapturePhase.Running || paused || state.phase == CapturePhase.Starting) {
            val stop = PendingIntent.getService(
                context,
                2,
                RecorderService.commandIntent(context, RecorderService.actionStopKeep(context), token),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            builder.addAction(
                Notification.Action.Builder(
                    Icon.createWithResource(context, R.drawable.meetings_ic_stop),
                    context.getString(R.string.meetings_notification_action_stop),
                    stop,
                ).build(),
            )
        }
        return builder.build()
    }

    fun alert(context: Context, titleRes: Int, bodyRes: Int, workspaceId: String): Notification {
        ensureChannels(context)
        val builder = Notification.Builder(context, ALERTS_CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(context.getString(titleRes))
            .setContentText(context.getString(bodyRes))
            .setAutoCancel(true)
            .setCategory(Notification.CATEGORY_STATUS)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setContentIntent(
                PendingIntent.getActivity(
                    context,
                    3,
                    meetingIntent(context, workspaceId),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                ),
            )
        return builder.build()
    }

    fun alertsAllowed(context: Context): Boolean {
        ensureChannels(context)
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        if (!manager.areNotificationsEnabled()) return false
        val channel = manager.getNotificationChannel(ALERTS_CHANNEL) ?: return true
        return channel.importance != NotificationManager.IMPORTANCE_NONE
    }
}
