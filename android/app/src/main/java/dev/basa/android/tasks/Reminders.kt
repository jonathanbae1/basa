package dev.basa.android.tasks

import android.content.Intent
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator

class Reminders(workspace: Workspace) {
    val enabled: Boolean get() = false
    val notificationsAllowed: Boolean get() = false
    fun schedule(force: Boolean = false) = Unit
    suspend fun settle() = Unit
    suspend fun receive(intent: Intent): Unit = error("Unavailable")
    suspend fun open(intent: Intent, navigator: Navigator): Boolean = false
}
