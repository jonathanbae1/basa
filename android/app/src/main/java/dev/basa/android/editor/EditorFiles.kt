package dev.basa.android.editor

import dev.basa.android.app.Workspace
import java.io.File
import org.json.JSONObject

suspend fun Workspace.attachment(path: String, download: Boolean = false, allowMetered: Boolean = false): File = error("Unavailable")
suspend fun Workspace.storeAttachment(name: String, bytes: ByteArray): JSONObject = error("Unavailable")
