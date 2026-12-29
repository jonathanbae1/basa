package dev.basa.android.tasks

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import dev.basa.android.R
import dev.basa.android.app.BasaApplication
import dev.basa.android.app.WorkspaceRegistry
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

class ReminderReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action ?: return
        val app = context.applicationContext as? BasaApplication ?: return
        when (action) {
            ACTION_FIRE, ACTION_COMPLETE -> {
                val data = parseReminderUri(intent.data) ?: return
                val pendingResult = goAsync()
                app.processScope.launch {
                    try {
                        app.withWorkspace(data.workspaceId) { workspace ->
                            workspace.reminders.receive(intent)
                        }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        val title = if (action == ACTION_COMPLETE) {
                            context.getString(R.string.tasks_reminder_complete_failed)
                        } else {
                            context.getString(R.string.tasks_reminder_fire_failed)
                        }
                        val message = error.message?.takeIf { it.isNotBlank() }
                            ?: context.getString(R.string.tasks_reminder_failed)
                        postReminderFailure(context, data.workspaceId, data.token, title, message, null)
                    } finally {
                        pendingResult.finish()
                    }
                }
            }
            Intent.ACTION_BOOT_COMPLETED,
            Intent.ACTION_MY_PACKAGE_REPLACED,
            Intent.ACTION_TIME_CHANGED,
            Intent.ACTION_TIMEZONE_CHANGED,
            ACTION_EXACT_ALARM_PERMISSION_STATE_CHANGED -> {
                val resetClock = action == Intent.ACTION_TIMEZONE_CHANGED
                val force = action == Intent.ACTION_BOOT_COMPLETED ||
                    action == Intent.ACTION_MY_PACKAGE_REPLACED ||
                    action == ACTION_EXACT_ALARM_PERMISSION_STATE_CHANGED
                enqueueReminderRecovery(app, resetClock = resetClock, force = force)
            }
        }
    }

    companion object {
        const val ACTION_FIRE = "dev.basa.android.action.REMINDER_FIRE"
        const val ACTION_COMPLETE = "dev.basa.android.action.REMINDER_COMPLETE"
        const val ACTION_EXACT_ALARM_PERMISSION_STATE_CHANGED =
            "android.app.action.SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED"
    }
}

private const val RECOVERY_WORK_NAME = "basa-reminder-recovery"
private const val MAX_RECOVERY_ATTEMPTS = 3

internal fun enqueueReminderRecovery(context: Context, resetClock: Boolean, force: Boolean) {
    val request = OneTimeWorkRequestBuilder<ReminderRecoveryWorker>()
        .setInputData(
            workDataOf(
                ReminderRecoveryWorker.KEY_RESET_CLOCK to resetClock,
                ReminderRecoveryWorker.KEY_FORCE to force,
            ),
        )
        .addTag(RECOVERY_WORK_NAME)
        .build()
    WorkManager.getInstance(context).enqueueUniqueWork(RECOVERY_WORK_NAME, ExistingWorkPolicy.APPEND_OR_REPLACE, request)
}

class ReminderRecoveryWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val app = applicationContext as? BasaApplication ?: return Result.failure()
        val resetClock = inputData.getBoolean(KEY_RESET_CLOCK, false)
        val force = inputData.getBoolean(KEY_FORCE, false)
        try {
            try {
                app.awaitWorkspace()
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                // The registry is loaded before opening the active workspace; fall through to load it directly.
            }
            var ids = app.workspaces.map { it.id }
            if (ids.isEmpty()) {
                ids = try {
                    WorkspaceRegistry(app).load().entries.map { it.id }
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                    emptyList()
                }
            }
            var failed = false
            var failure: Throwable? = null
            for (id in ids) {
                try {
                    val error = app.withWorkspace(id) { workspace -> workspace.reminders.recover(resetClock, force) }
                    if (error != null) {
                        failed = true
                        failure = error
                    }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    failed = true
                    failure = error
                }
            }
            if (!failed) return Result.success()
            if (runAttemptCount + 1 < MAX_RECOVERY_ATTEMPTS) return Result.retry()
            val message = failure?.message?.takeIf { it.isNotBlank() }
                ?: applicationContext.getString(R.string.tasks_reminder_failed)
            postReminderFailure(
                applicationContext, null, null,
                applicationContext.getString(R.string.tasks_reminder_failed),
                message, null,
            )
            return Result.failure()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            if (runAttemptCount + 1 < MAX_RECOVERY_ATTEMPTS) return Result.retry()
            val message = error.message?.takeIf { it.isNotBlank() }
                ?: applicationContext.getString(R.string.tasks_reminder_failed)
            postReminderFailure(
                applicationContext, null, null,
                applicationContext.getString(R.string.tasks_reminder_failed),
                message, null,
            )
            return Result.failure()
        }
    }

    companion object {
        const val KEY_RESET_CLOCK = "resetClock"
        const val KEY_FORCE = "force"
    }
}
