package dev.basa.android.app

import dev.basa.android.ui.ScrollChrome
import org.json.JSONObject
import uniffi.basa_ffi.FfiChangeEvent

interface EditorPort {
    val visitId: String
    val pageId: String
    val scroll: ScrollChrome
    suspend fun flush()
    suspend fun selectedText(): String?
    suspend fun insertMarkdown(markdown: String): Boolean
    suspend fun fill(fields: JSONObject)
    suspend fun print(title: String)
    fun scrollToTop()
    fun revealTask(index: UInt)
    fun changed(event: FfiChangeEvent)
    fun reconcile()
    fun updateAppearance()
    fun release()
}
