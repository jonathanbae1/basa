package dev.basa.android.assistant

import dev.basa.android.app.Workspace
import uniffi.basa_ffi.FfiAssistantConfig

class AssistantSession(workspace: Workspace) {
    val config: FfiAssistantConfig? get() = null
    val busy: Boolean get() = false
    suspend fun load() = Unit
    fun open(pageId: String?, selection: String?, prompt: String?) = Unit
    fun stop() = Unit
}
