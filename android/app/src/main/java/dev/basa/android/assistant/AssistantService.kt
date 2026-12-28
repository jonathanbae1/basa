package dev.basa.android.assistant

import dev.basa.android.app.Workspace
import uniffi.basa_ffi.FfiAssistantConfig

fun assistantServiceNames(): List<String> = emptyList()
suspend fun Workspace.writeAssistantText(config: FfiAssistantConfig, requestId: String, rules: String, text: String): String = error("Unavailable")
