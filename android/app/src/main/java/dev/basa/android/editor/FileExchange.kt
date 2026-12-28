package dev.basa.android.editor

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import androidx.core.content.FileProvider
import dev.basa.android.app.Workspace
import java.io.File
import org.json.JSONObject

class BasaFileProvider : FileProvider()

object FileExchange {
    suspend fun importAttachment(workspace: Workspace, resolver: ContentResolver, uri: Uri): JSONObject = error("Unavailable")
    suspend fun exportMarkdown(workspace: Workspace, pageId: String): File = error("Unavailable")
    suspend fun saveCopy(context: Context, file: File, destination: Uri): Unit = error("Unavailable")
    suspend fun shareFile(context: Context, file: File, mimeType: String? = null): Unit = error("Unavailable")
    suspend fun shareText(context: Context, text: String): Unit = error("Unavailable")
    suspend fun openExternalFile(context: Context, file: File, mimeType: String): Unit = error("Unavailable")
    fun openLink(context: Context, href: String): Boolean = false
}
