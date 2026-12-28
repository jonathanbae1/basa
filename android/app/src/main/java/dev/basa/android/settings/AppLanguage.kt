package dev.basa.android.settings

import androidx.appcompat.app.AppCompatDelegate
import androidx.core.os.LocaleListCompat
import dev.basa.android.app.Workspace
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

fun currentLanguage(): String {
    val locales = AppCompatDelegate.getApplicationLocales()
    if (locales.isEmpty) return "system"
    return when (locales[0]?.language) {
        null -> "system"
        "ko" -> "ko"
        else -> "en"
    }
}

suspend fun changeLanguage(workspace: Workspace, tag: String) {
    val target = when (tag) {
        "system" -> LocaleListCompat.getEmptyLocaleList()
        "en" -> LocaleListCompat.forLanguageTags("en")
        "ko" -> LocaleListCompat.forLanguageTags("ko")
        else -> throw IllegalArgumentException("Unsupported language: $tag")
    }
    withContext(Dispatchers.Main.immediate) {
        workspace.flushEditor()
        AppCompatDelegate.setApplicationLocales(target)
        workspace.preferencesChanged()
    }
}
