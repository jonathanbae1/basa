package dev.basa.android.editor

import android.net.Uri
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import org.json.JSONObject

interface EditorServices {
    val filesBase: String
    val embedBase: String
    val pendingImports: Int
    val importRevision: Long
    fun endImport(importId: String)
    fun intercept(request: WebResourceRequest): WebResourceResponse?
    fun allowFrame(uri: Uri): Boolean
    /** `live` says whether the page that asked is still on screen; a sheet or chooser is shown only while it is. */
    suspend fun request(type: String, body: JSONObject, generation: Int, live: () -> Boolean): Any?
    fun positionPlayer(body: JSONObject)
    fun reset()
    fun detachActivity()
    fun close()
}
interface EditorMetrics { suspend fun getMetrics(): JSONObject }
