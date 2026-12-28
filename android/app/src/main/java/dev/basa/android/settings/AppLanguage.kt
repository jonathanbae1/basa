package dev.basa.android.settings

import dev.basa.android.app.Workspace

fun currentLanguage(): String = "system"
suspend fun changeLanguage(workspace: Workspace, tag: String): Unit = error("Unavailable")
