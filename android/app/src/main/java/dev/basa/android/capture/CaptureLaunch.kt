package dev.basa.android.capture

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import dev.basa.android.R
import dev.basa.android.app.captureIntent

private const val SHORTCUT_NOTE = "capture_note"
private const val SHORTCUT_TASK = "capture_task"

/** Publishes the launcher shortcuts; safe to call on every foreground and locale change. */
fun publishCaptureShortcuts(context: Context) {
    val manager = context.getSystemService(ShortcutManager::class.java) ?: return
    val noteLabel = context.getString(R.string.assist_quick_capture)
    val taskLabel = context.getString(R.string.assist_new_task)
    val icon = Icon.createWithResource(context, R.drawable.assist_capture)
    val desired = listOf(
        shortcut(context, SHORTCUT_NOTE, noteLabel, task = false, icon = icon, rank = 0),
        shortcut(context, SHORTCUT_TASK, taskLabel, task = true, icon = icon, rank = 1),
    )
    val existing = try {
        manager.dynamicShortcuts
    } catch (error: RuntimeException) {
        if (error is kotlinx.coroutines.CancellationException) throw error
        CaptureQueue.report(context, error)
        return
    }
    if (existing.size == desired.size && desired.all { wanted ->
            existing.any { current ->
                current.id == wanted.id && current.shortLabel == wanted.shortLabel && current.longLabel == wanted.longLabel
            }
        }
    ) {
        return
    }
    try {
        manager.setDynamicShortcuts(desired)
    } catch (error: RuntimeException) {
        if (error is kotlinx.coroutines.CancellationException) throw error
        CaptureQueue.report(context, error)
    }
}

private fun shortcut(context: Context, id: String, label: String, task: Boolean, icon: Icon, rank: Int): ShortcutInfo {
    return ShortcutInfo.Builder(context, id)
        .setShortLabel(label)
        .setLongLabel(label)
        .setIcon(icon)
        .setIntent(captureIntent(context, task).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        .setRank(rank)
        .build()
}

internal fun capturePendingIntent(context: Context, task: Boolean, requestCode: Int): PendingIntent {
    val intent = captureIntent(context, task).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    return PendingIntent.getActivity(
        context,
        requestCode,
        intent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
}
