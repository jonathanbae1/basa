package dev.basa.android.calendar

import dev.basa.android.app.Workspace
import uniffi.basa_ffi.FfiAssistantEvent

class CalendarStore(workspace: Workspace) {
    val generation: Long get() = 0L
    fun resume() = Unit
    suspend fun assistantEvents(): List<FfiAssistantEvent> = error("Calendar unavailable")
}
