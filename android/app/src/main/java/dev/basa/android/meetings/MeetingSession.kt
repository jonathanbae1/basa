package dev.basa.android.meetings

import dev.basa.android.app.Workspace

class MeetingSession(workspace: Workspace) {
    val isActive: Boolean get() = false
    val starting: Boolean get() = false
    val isRecording: Boolean get() = false
    val busy: Boolean get() = false
    fun prepare() = Unit
    suspend fun putAside(): Boolean = false
}
