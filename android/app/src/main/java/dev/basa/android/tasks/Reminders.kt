package dev.basa.android.tasks

import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.net.Uri
import androidx.compose.runtime.snapshotFlow
import dev.basa.android.R
import dev.basa.android.app.MainActivity
import dev.basa.android.app.Workspace
import dev.basa.android.app.reminderIntent
import dev.basa.android.shell.Navigator
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.VaultException
import uniffi.basa_ffi.resetTaskClock
import uniffi.basa_ffi.taskInstant

internal const val REMINDER_CHANNEL_ID = "task_reminders"
private const val DEBOUNCE_MS = 500L
private const val EARLY_TOLERANCE_MS = 1_500L
private const val MAX_SCHEDULED = 60
private val workspaceIdPattern = Regex("[A-Za-z0-9_-]{1,64}")
private val tokenPattern = Regex("[A-Za-z0-9_-]{16,64}")

internal data class ReminderData(val workspaceId: String, val token: String)

internal fun parseReminderUri(uri: Uri?): ReminderData? {
    if (uri == null) return null
    if (uri.scheme != "basa" || uri.host != "workspace" || uri.userInfo != null || uri.port != -1) return null
    val segments = uri.pathSegments
    if (segments.size != 3 || segments[1] != "reminder") return null
    val workspaceId = segments[0]
    val token = segments[2]
    if (!workspaceIdPattern.matches(workspaceId) || !tokenPattern.matches(token)) return null
    return ReminderData(workspaceId, token)
}

internal fun reminderDataUri(workspaceId: String, token: String): Uri = Uri.Builder()
    .scheme("basa")
    .authority("workspace")
    .appendPath(workspaceId)
    .appendPath("reminder")
    .appendPath(token)
    .build()

internal fun ensureReminderChannel(context: Context) {
    val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
    val channel = NotificationChannel(
        REMINDER_CHANNEL_ID,
        context.getString(R.string.tasks_reminder_channel_name),
        NotificationManager.IMPORTANCE_HIGH,
    ).apply {
        description = context.getString(R.string.tasks_reminder_channel_description)
    }
    manager.createNotificationChannel(channel)
}

internal fun notificationsAllowed(context: Context): Boolean {
    val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return false
    if (!manager.areNotificationsEnabled()) return false
    val channel = manager.getNotificationChannel(REMINDER_CHANNEL_ID)
    return channel == null || channel.importance != NotificationManager.IMPORTANCE_NONE
}

private fun notificationId(key: String): Int = key.hashCode()

private fun failureTag(token: String?): String = if (token == null) "failure" else "failure.$token"

private fun publicNotification(context: Context): Notification =
    Notification.Builder(context, REMINDER_CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(context.getString(R.string.foundation_app_name))
        .setContentText(context.getString(R.string.tasks_reminder_private_text))
        .build()

private fun launchIntent(context: Context): Intent =
    Intent(context, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)

internal fun postReminderFailure(
    context: Context,
    workspaceId: String?,
    token: String?,
    title: String,
    message: String,
    openLabel: String?,
) {
    val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
    ensureReminderChannel(context)
    val tag = failureTag(token)
    val target = if (workspaceId != null && token != null) reminderIntent(context, workspaceId, token) else launchIntent(context)
    val tap = PendingIntent.getActivity(
        context, 0, target, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    val builder = Notification.Builder(context, REMINDER_CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_notification)
        .setContentTitle(title)
        .setContentText(message)
        .setStyle(Notification.BigTextStyle().bigText(message))
        .setCategory(Notification.CATEGORY_ERROR)
        .setVisibility(Notification.VISIBILITY_PRIVATE)
        .setPublicVersion(publicNotification(context))
        .setContentIntent(tap)
        .setAutoCancel(true)
        .setOnlyAlertOnce(true)
    if (openLabel != null) {
        builder.addAction(
            Notification.Action.Builder(
                Icon.createWithResource(context, R.drawable.ic_notification), openLabel, tap,
            ).build(),
        )
    }
    manager.notify(tag, notificationId(tag), builder.build())
}

class Reminders(workspace: Workspace) {
    private val workspace = workspace
    private val context: Context get() = workspace.application
    private val stateKey: String = workspace.stateKey
    private val workspaceId: String = workspace.workspaceId
    private val prefs get() = workspace.taskPrefs
    private val scope get() = workspace.scope
    private val ledgerKey: String get() = "reminders.ledger.$stateKey"

    private var debounce: Job? = null
    private var requestedSerial: Long = 0L
    // Android drops an app's alarms when it is force-stopped and tells nobody, so the ledger alone cannot say that they
    // are still set. The first pass of every process sets them again.
    private var pendingForce: Boolean = true

    init {
        ensureReminderChannel(context)
        scope.launch {
            snapshotFlow { workspace.preferencesVersion }
                .drop(1)
                .collect { schedule() }
        }
    }

    val enabled: Boolean get() = prefs.getBoolean(KEY_ENABLED, false)

    val notificationsAllowed: Boolean get() = notificationsAllowed(context)

    internal fun exactAllowed(): Boolean =
        (context.getSystemService(Context.ALARM_SERVICE) as? AlarmManager)?.canScheduleExactAlarms() ?: false

    internal fun setEnabled(value: Boolean) {
        prefs.edit().putBoolean(KEY_ENABLED, value).apply()
        schedule(force = true)
    }

    fun schedule(force: Boolean = false) {
        scope.launch {
            requestedSerial += 1
            if (force) pendingForce = true
            debounce?.cancel()
            debounce = scope.launch {
                delay(DEBOUNCE_MS)
                debounce = null
                val runForce = pendingForce
                pendingForce = false
                lockFor(stateKey).withLock { reconcileLocked(runForce) }
            }
        }
    }

    suspend fun settle() {
        withContext(Dispatchers.Main.immediate) {
            requestedSerial += 1
            debounce?.cancel()
            debounce = null
        }
        while (true) {
            currentCoroutineContext().ensureActive()
            val serial = withContext(Dispatchers.Main.immediate) { requestedSerial }
            val runForce = withContext(Dispatchers.Main.immediate) {
                debounce?.cancel()
                debounce = null
                val flag = pendingForce
                pendingForce = false
                flag
            }
            lockFor(stateKey).withLock { reconcileLocked(runForce) }
            val after = withContext(Dispatchers.Main.immediate) { requestedSerial }
            if (after == serial) break
        }
    }

    internal suspend fun recover(resetClock: Boolean, force: Boolean): Throwable? {
        var failure: Throwable? = null
        if (resetClock) {
            try {
                withContext(Dispatchers.IO) { resetTaskClock() }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                failure = error
            }
        }
        withContext(Dispatchers.Main.immediate) {
            requestedSerial += 1
            debounce?.cancel()
            debounce = null
            if (force) pendingForce = true
        }
        while (true) {
            currentCoroutineContext().ensureActive()
            val serial = withContext(Dispatchers.Main.immediate) { requestedSerial }
            val runForce = withContext(Dispatchers.Main.immediate) {
                debounce?.cancel()
                debounce = null
                val flag = pendingForce
                pendingForce = false
                flag
            }
            val runFailure = lockFor(stateKey).withLock { reconcileLocked(runForce) }
            if (failure == null) failure = runFailure
            val after = withContext(Dispatchers.Main.immediate) { requestedSerial }
            if (after == serial) break
        }
        return failure
    }

    suspend fun receive(intent: Intent) {
        val action = intent.action ?: return
        val data = parseReminderUri(intent.data) ?: return
        if (data.workspaceId != workspaceId) return
        when (action) {
            ReminderReceiver.ACTION_FIRE -> handleFire(data.token)
            ReminderReceiver.ACTION_COMPLETE -> handleComplete(data.token)
        }
    }

    suspend fun open(intent: Intent, navigator: Navigator): Boolean {
        val data = parseReminderUri(intent.data) ?: return false
        if (data.workspaceId != workspaceId) return false
        val ledger = try {
            loadLedger()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            return false
        }
        val record = (ledger.delivered + ledger.pending).firstOrNull { it.token == data.token }
        if (record == null) {
            workspace.notice(context.getString(R.string.tasks_reminder_failed))
            return false
        }
        return when (val target = record.target) {
            is ReminderTarget.Own -> {
                val personal = try {
                    workspace.perform { it.personalTasks() }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                    workspace.notice(context.getString(R.string.tasks_reminder_failed))
                    return false
                }
                if (personal.tasks.none { it.id == target.id }) {
                    workspace.notice(context.getString(R.string.tasks_reminder_failed))
                    return false
                }
                navigator.showTasks(filter = TaskFilter(), personalId = target.id)
                true
            }
            is ReminderTarget.Page -> {
                if (workspace.page(target.pageId) == null) {
                    workspace.notice(context.getString(R.string.tasks_reminder_failed))
                    return false
                }
                val page = readPageOccurrences()
                if (page.isFailure) {
                    val error = page.exceptionOrNull() ?: IllegalStateException()
                    workspace.report(error)
                    workspace.notice(context.getString(R.string.tasks_reminder_failed))
                    return false
                }
                val index = when (val match = matchOccurrence(target, page.getOrThrow())) {
                    is TargetMatch.One -> (match.occurrence.target as? ReminderTarget.Page)?.index ?: target.index
                    is TargetMatch.Ambiguous, TargetMatch.None -> null
                }
                if (index != null) navigator.openTask(target.pageId, index) else navigator.open(target.pageId)
                true
            }
            is ReminderTarget.Mention -> {
                if (workspace.page(target.pageId) == null) {
                    workspace.notice(context.getString(R.string.tasks_reminder_failed))
                    return false
                }
                navigator.open(target.pageId)
                true
            }
        }
    }

    private suspend fun reconcileLocked(force: Boolean): Throwable? {
        val now = System.currentTimeMillis()
        val generation = workspace.generation
        var failure: Throwable? = null
        val ledger = try {
            loadLedger()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            failure = error
            ReminderLedger()
        }
        if (!notificationsAllowed) {
            val plan = planReminders(
                ledger = ledger,
                stateKey = stateKey,
                page = SideRead.Unreadable,
                personal = SideRead.Unreadable,
                mentions = SideRead.Unreadable,
                now = now,
                exactAllowed = exactAllowed(),
                force = force,
                cap = MAX_SCHEDULED,
                enabled = false,
                allowed = false,
            )
            val applyFailure = applyPlan(plan, ledger)
            return failure ?: applyFailure
        }
        val pageResult = if (enabled) readPageOccurrences() else Result.success(emptyList())
        val personalResult = if (enabled) readPersonalOccurrences() else Result.success(emptyList())
        val mentionResult = readMentionOccurrences()
        pageResult.exceptionOrNull()?.let { workspace.report(it); if (failure == null) failure = it }
        personalResult.exceptionOrNull()?.let { workspace.report(it); if (failure == null) failure = it }
        mentionResult.exceptionOrNull()?.let { workspace.report(it); if (failure == null) failure = it }
        if (workspace.generation != generation) {
            schedule(force = force)
            return failure
        }
        val plan = planReminders(
            ledger = ledger,
            stateKey = stateKey,
            page = pageResult.fold(onSuccess = { SideRead.of(it) }, onFailure = { SideRead.Unreadable }),
            personal = personalResult.fold(onSuccess = { SideRead.of(it) }, onFailure = { SideRead.Unreadable }),
            mentions = mentionResult.fold(onSuccess = { SideRead.of(it) }, onFailure = { SideRead.Unreadable }),
            now = now,
            exactAllowed = exactAllowed(),
            force = force,
            cap = MAX_SCHEDULED,
            enabled = enabled,
        )
        val applyFailure = applyPlan(plan, ledger)
        return failure ?: applyFailure
    }

    private suspend fun applyPlan(plan: ReminderPlan, previous: ReminderLedger): Throwable? {
        var failure: Throwable? = null
        val alarmManager = context.getSystemService(Context.ALARM_SERVICE) as? AlarmManager
        for (token in plan.alarmsToCancel) cancelAlarm(alarmManager, token)
        val actualModes = mutableMapOf<String, AlarmMode>()
        val failed = mutableSetOf<String>()
        for (entry in plan.alarmsToSet) {
            try {
                actualModes[entry.token] = setAlarm(alarmManager, entry.token, entry.stamp)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                failed.add(entry.token)
                workspace.report(error)
                if (failure == null) failure = error
            }
        }
        var ledger = plan.ledger
        if (failed.isNotEmpty()) {
            ledger = ledger.copy(pending = ledger.pending.filterNot { it.token in failed })
        }
        if (actualModes.isNotEmpty()) {
            ledger = ledger.copy(
                pending = ledger.pending.map { entry ->
                    actualModes[entry.token]?.let { entry.copy(mode = it) } ?: entry
                },
            )
        }
        for (token in plan.notificationsToCancel) {
            cancelNotification(token)
            cancelFailureNotification(token)
        }
        for (token in plan.alarmsToCancel) cancelFailureNotification(token)
        if (ledger != previous) {
            try {
                saveLedger(ledger)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                return failure ?: error
            }
        }
        for (delivery in plan.deliveries) {
            try {
                postReminder(delivery.entry, delivery.occurrence)
                cancelFailureNotification(delivery.entry.token)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                if (failure == null) failure = error
                postReminderFailure(
                    context, workspaceId, delivery.entry.token,
                    context.getString(R.string.tasks_reminder_fire_failed),
                    workspace.message(error),
                    openLabel(delivery.entry.target),
                )
            }
        }
        return failure
    }

    private suspend fun handleFire(token: String) {
        withContext(Dispatchers.Main.immediate) {
            requestedSerial += 1
            lockFor(stateKey).withLock {
                val ledger = try {
                    loadLedger()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                    postReminderFailure(
                        context, workspaceId, token,
                        context.getString(R.string.tasks_reminder_fire_failed),
                        workspace.message(error), null,
                    )
                    return@withLock
                }
                val record = ledger.pending.firstOrNull { it.token == token } ?: return@withLock
                val now = System.currentTimeMillis()
                if (now < record.stamp - EARLY_TOLERANCE_MS) {
                    try {
                        setAlarm(context.getSystemService(Context.ALARM_SERVICE) as? AlarmManager, token, record.stamp)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                    return@withLock
                }
                val needsTaskOptIn = record.target !is ReminderTarget.Mention
                if (!notificationsAllowed || (needsTaskOptIn && !enabled)) {
                    try {
                        saveLedger(ledger.copy(pending = ledger.pending.filterNot { it.token == token }))
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                    cancelAlarm(context.getSystemService(Context.ALARM_SERVICE) as? AlarmManager, token)
                    reconcileLocked(false)
                    return@withLock
                }
                val sideResult = when (record.target) {
                    is ReminderTarget.Page -> readPageOccurrences()
                    is ReminderTarget.Own -> readPersonalOccurrences()
                    is ReminderTarget.Mention -> readMentionOccurrences()
                }
                if (sideResult.isFailure) {
                    val error = sideResult.exceptionOrNull() ?: IllegalStateException()
                    workspace.report(error)
                    postReminderFailure(
                        context, workspaceId, token,
                        context.getString(R.string.tasks_reminder_fire_failed),
                        workspace.message(error),
                        openLabel(record.target),
                    )
                    enqueueReminderRecovery(context, resetClock = false, force = false)
                    return@withLock
                }
                when (val match = matchOccurrence(record.target, sideResult.getOrThrow())) {
                    is TargetMatch.One -> {
                        val occurrence = match.occurrence
                        if (occurrence.stamp > now) {
                            val updated = record.copy(target = occurrence.target, stamp = occurrence.stamp)
                            val next = ledger.copy(
                                pending = ledger.pending.map { if (it.token == token) updated else it },
                            )
                            try {
                                saveLedger(next)
                            } catch (error: CancellationException) {
                                throw error
                            } catch (error: Throwable) {
                                workspace.report(error)
                                postReminderFailure(
                                    context, workspaceId, token,
                                    context.getString(R.string.tasks_reminder_fire_failed),
                                    workspace.message(error), openLabel(updated.target),
                                )
                                return@withLock
                            }
                            try {
                                setAlarm(context.getSystemService(Context.ALARM_SERVICE) as? AlarmManager, token, occurrence.stamp)
                            } catch (error: CancellationException) {
                                throw error
                            } catch (error: Throwable) {
                                workspace.report(error)
                            }
                        } else {
                            val entry = record.copy(target = occurrence.target, stamp = occurrence.stamp)
                            val next = ledger.copy(
                                pending = ledger.pending.filterNot { it.token == token },
                                delivered = ledger.delivered.filterNot { it.token == token } + entry,
                            )
                            try {
                                saveLedger(next)
                            } catch (error: CancellationException) {
                                throw error
                            } catch (error: Throwable) {
                                workspace.report(error)
                                postReminderFailure(
                                    context, workspaceId, token,
                                    context.getString(R.string.tasks_reminder_fire_failed),
                                    workspace.message(error), openLabel(entry.target),
                                )
                                return@withLock
                            }
                            try {
                                postReminder(entry, occurrence)
                                cancelFailureNotification(token)
                            } catch (error: CancellationException) {
                                throw error
                            } catch (error: Throwable) {
                                workspace.report(error)
                                postReminderFailure(
                                    context, workspaceId, token,
                                    context.getString(R.string.tasks_reminder_fire_failed),
                                    workspace.message(error), openLabel(entry.target),
                                )
                            }
                        }
                    }
                    is TargetMatch.Ambiguous, TargetMatch.None -> {
                        try {
                            saveLedger(ledger.copy(pending = ledger.pending.filterNot { it.token == token }))
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Throwable) {
                            workspace.report(error)
                        }
                        cancelAlarm(context.getSystemService(Context.ALARM_SERVICE) as? AlarmManager, token)
                    }
                }
                if (workspace.application.workspace === workspace) {
                    reconcileLocked(false)
                } else {
                    enqueueReminderRecovery(context, resetClock = false, force = false)
                }
            }
        }
    }

    private suspend fun handleComplete(token: String) {
        val record = withContext(Dispatchers.Main.immediate) {
            requestedSerial += 1
            lockFor(stateKey).withLock {
                val ledger = try {
                    loadLedger()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                    postReminderFailure(
                        context, workspaceId, token,
                        context.getString(R.string.tasks_reminder_complete_failed),
                        workspace.message(error), null,
                    )
                    return@withLock null
                }
                ledger.delivered.firstOrNull { it.token == token }
                    ?: ledger.pending.firstOrNull { it.token == token }
            }
        } ?: return
        val subject = when (val target = record.target) {
            is ReminderTarget.Own -> ReminderSubject.Own(target.id, target.due, target.reminder)
            is ReminderTarget.Page -> ReminderSubject.Page(target.pageId, target.index, target.text, target.due, target.time)
            is ReminderTarget.Mention -> return
        }
        try {
            workspace.taskActions.completeReminder(subject)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            val message = (error as? VaultException.WriteRefused)?.detail ?: workspace.message(error)
            postReminderFailure(
                context, workspaceId, token,
                context.getString(R.string.tasks_reminder_complete_failed),
                message,
                openLabel(record.target),
            )
            return
        }
        withContext(Dispatchers.Main.immediate) {
            lockFor(stateKey).withLock {
                val ledger = try {
                    loadLedger()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                    postReminderFailure(
                        context, workspaceId, token,
                        context.getString(R.string.tasks_reminder_complete_failed),
                        workspace.message(error), openLabel(record.target),
                    )
                    return@withLock
                }
                cancelNotification(token)
                cancelFailureNotification(token)
                val next = ledger.copy(
                    pending = ledger.pending.filterNot { it.token == token },
                    delivered = ledger.delivered.filterNot { it.token == token },
                )
                try {
                    saveLedger(next)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                    postReminderFailure(
                        context, workspaceId, token,
                        context.getString(R.string.tasks_reminder_complete_failed),
                        workspace.message(error), openLabel(record.target),
                    )
                    return@withLock
                }
                if (workspace.application.workspace === workspace) {
                    reconcileLocked(false)
                } else {
                    enqueueReminderRecovery(context, resetClock = false, force = false)
                }
            }
        }
    }

    private fun openLabel(target: ReminderTarget): String = when (target) {
        is ReminderTarget.Own -> context.getString(R.string.tasks_reminder_open_task)
        is ReminderTarget.Page, is ReminderTarget.Mention -> context.getString(R.string.tasks_reminder_open_page)
    }

    private suspend fun loadLedger(): ReminderLedger = withContext(Dispatchers.IO) {
        val text = prefs.getString(ledgerKey, null)
        try {
            decodeLedger(text)
        } catch (error: Exception) {
            throw IllegalStateException(context.getString(R.string.tasks_reminder_failed), error)
        }
    }

    private suspend fun saveLedger(ledger: ReminderLedger) {
        withContext(NonCancellable + Dispatchers.IO) {
            val saved = prefs.edit().putString(ledgerKey, encodeLedger(ledger)).commit()
            if (!saved) throw IllegalStateException(context.getString(R.string.tasks_reminder_failed))
        }
    }

    private suspend fun readPageOccurrences(): Result<List<LiveOccurrence>> = try {
        val occurrences = workspace.perform { vault ->
            vault.taskHistory().mapNotNull { task ->
                val due = task.due ?: return@mapNotNull null
                val time = task.remindAt ?: return@mapNotNull null
                val stamp = taskInstant(due, time, true) ?: return@mapNotNull null
                LiveOccurrence(
                    target = ReminderTarget.Page(task.pageId, task.index, task.text, due, time),
                    stamp = stamp,
                    title = task.pageTitle,
                    body = task.text,
                    checked = task.checked,
                )
            }
        }
        Result.success(occurrences)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        Result.failure(error)
    }

    private suspend fun readPersonalOccurrences(): Result<List<LiveOccurrence>> = try {
        val locale = appLocale()
        val occurrences = workspace.perform { vault ->
            vault.personalTasks().tasks.filter { !it.done && it.reminder != null }.map { todo ->
                val stamp = todo.reminder!!
                val dueLabel = todo.due?.let { reminderDateLabel(it, todo.time, locale) }
                val dueText = dueLabel?.let { context.getString(R.string.tasks_reminder_notification_due, it) }
                val body = when {
                    dueText != null && todo.list.isNotEmpty() ->
                        context.getString(R.string.tasks_reminder_notification_own, dueText, todo.list)
                    dueText != null -> dueText
                    todo.list.isNotEmpty() -> todo.list
                    else -> ""
                }
                LiveOccurrence(
                    target = ReminderTarget.Own(todo.id, todo.due, stamp),
                    stamp = stamp,
                    title = todo.title,
                    body = body,
                )
            }
        }
        Result.success(occurrences)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        Result.failure(error)
    }

    private suspend fun readMentionOccurrences(): Result<List<LiveOccurrence>> = try {
        val prefs = workspace.editorPreferences()
        val array = prefs.optJSONArray("reminders")
        val pages = withContext(Dispatchers.Main.immediate) { workspace.pages.associateBy { it.id } }
        val locale = appLocale()
        val occurrences = mutableListOf<LiveOccurrence>()
        if (array != null) {
            for (i in 0 until array.length()) {
                val item = array.optJSONObject(i) ?: continue
                val id = item.optString("id")
                val pageId = item.optString("pageId")
                val date = item.optString("date")
                val at = item.optLong("at", Long.MIN_VALUE)
                if (id.isEmpty() || pageId.isEmpty() || date.isEmpty() || at == Long.MIN_VALUE) continue
                val page = pages[pageId] ?: continue
                val time = Instant.ofEpochMilli(at)
                    .atZone(ZoneId.systemDefault())
                    .format(DateTimeFormatter.ofPattern("HH:mm", Locale.ROOT))
                val title = page.title.takeIf { it.isNotBlank() }
                    ?: context.getString(R.string.tasks_reminder_notification_title)
                val body = reminderDateLabel(date, time, locale) ?: date
                occurrences.add(
                    LiveOccurrence(
                        target = ReminderTarget.Mention(pageId, date, at, id),
                        stamp = at,
                        title = title,
                        body = body,
                    ),
                )
            }
        }
        Result.success(occurrences)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Throwable) {
        Result.failure(error)
    }

    private fun appLocale(): Locale {
        val locales = context.resources.configuration.locales
        return if (locales.isEmpty) Locale.getDefault() else locales[0]
    }

    private fun reminderDateLabel(day: String, time: String?, locale: Locale): String? {
        val date = try {
            LocalDate.parse(day)
        } catch (_: Exception) {
            return null
        }
        val dateText = date.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale))
        if (time == null) return dateText
        val clock = try {
            LocalTime.parse(time)
        } catch (_: Exception) {
            return dateText
        }
        val timeText = clock.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale))
        return "$dateText · $timeText"
    }

    private fun postReminder(entry: LedgerEntry, occurrence: LiveOccurrence) {
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        ensureReminderChannel(context)
        val tap = PendingIntent.getActivity(
            context,
            0,
            reminderIntent(context, workspaceId, entry.token),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val title = occurrence.title.takeIf { it.isNotBlank() }
            ?: context.getString(R.string.tasks_reminder_notification_title)
        val builder = Notification.Builder(context, REMINDER_CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(occurrence.body)
            .setStyle(Notification.BigTextStyle().bigText(occurrence.body))
            .setCategory(Notification.CATEGORY_REMINDER)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(publicNotification(context))
            .setContentIntent(tap)
            .setAutoCancel(true)
            .setWhen(entry.stamp)
            .setShowWhen(true)
            .setOnlyAlertOnce(false)
        if (occurrence.target !is ReminderTarget.Mention) {
            val complete = PendingIntent.getBroadcast(
                context,
                0,
                Intent(context, ReminderReceiver::class.java)
                    .setAction(ReminderReceiver.ACTION_COMPLETE)
                    .setData(reminderDataUri(workspaceId, entry.token)),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            builder.addAction(
                Notification.Action.Builder(
                    Icon.createWithResource(context, R.drawable.ic_notification),
                    context.getString(R.string.tasks_reminder_complete),
                    complete,
                ).setAuthenticationRequired(true).build(),
            )
        }
        manager.notify(entry.token, notificationId(entry.token), builder.build())
    }

    private fun cancelNotification(token: String) {
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        manager.cancel(token, notificationId(token))
    }

    private fun cancelFailureNotification(token: String) {
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        val tag = failureTag(token)
        manager.cancel(tag, notificationId(tag))
    }

    private fun setAlarm(manager: AlarmManager?, token: String, atMs: Long): AlarmMode {
        if (manager == null) throw IllegalStateException(context.getString(R.string.tasks_reminder_failed))
        val intent = Intent(context, ReminderReceiver::class.java)
            .setAction(ReminderReceiver.ACTION_FIRE)
            .setData(reminderDataUri(workspaceId, token))
        val pendingIntent = PendingIntent.getBroadcast(
            context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        if (manager.canScheduleExactAlarms()) {
            return try {
                manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atMs, pendingIntent)
                AlarmMode.Exact
            } catch (_: SecurityException) {
                manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atMs, pendingIntent)
                AlarmMode.Approx
            }
        }
        manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atMs, pendingIntent)
        return AlarmMode.Approx
    }

    private fun cancelAlarm(manager: AlarmManager?, token: String) {
        if (manager == null) return
        val intent = Intent(context, ReminderReceiver::class.java)
            .setAction(ReminderReceiver.ACTION_FIRE)
            .setData(reminderDataUri(workspaceId, token))
        val pendingIntent = PendingIntent.getBroadcast(
            context, 0, intent, PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE,
        ) ?: return
        manager.cancel(pendingIntent)
        pendingIntent.cancel()
    }

    private companion object {
        const val KEY_ENABLED = "reminders.enabled"
        val locks = ConcurrentHashMap<String, Mutex>()
        fun lockFor(stateKey: String): Mutex = locks.computeIfAbsent(stateKey) { Mutex() }
    }
}
