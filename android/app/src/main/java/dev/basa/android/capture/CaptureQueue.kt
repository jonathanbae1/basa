package dev.basa.android.capture

import android.content.Context
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator

object CaptureQueue {
    fun init(context: Context) = Unit
    fun begin(task: Boolean): String = error("Unavailable")
    suspend fun activate(workspace: Workspace, navigator: Navigator) = Unit
}
