package dev.basa.android.editor

import android.net.Uri
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import org.json.JSONObject

interface EditorServices {
    val filesBase: String
    val embedBase: String
    val pendingImports: Int
    fun endImport(importId: String)
    fun intercept(request: WebResourceRequest): WebResourceResponse?
    fun allowFrame(uri: Uri): Boolean
    suspend fun request(type: String, body: JSONObject, generation: Int): Any?
    fun positionPlayer(body: JSONObject)
    fun reset()
    fun close()
}
interface EditorMetrics { suspend fun getMetrics(): JSONObject }
