package dev.basa.android.editor

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipDescription
import android.content.ContentResolver
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.FileProvider
import dev.basa.android.R
import dev.basa.android.app.Workspace
import java.io.BufferedOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.util.UUID
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** Largest attachment the editor and file import accept from the UI. */
internal const val MAX_ATTACHMENT_BYTES: Long = 100L * 1024L * 1024L

private const val SHARE_DIR = "share"
private const val CAMERA_DIR = "camera"
private const val SHARE_STALE_MS = 24L * 60L * 60L * 1000L
private const val SHARE_TEXT_LIMIT_BYTES = 100_000

internal tailrec fun Context.findActivityContext(): Activity? = when (this) {
    is Activity -> this
    else -> (this as? ContextWrapper)?.baseContext?.findActivityContext()
}

/** Starts an activity from an Activity when there is one, otherwise from the application with NEW_TASK. */
internal fun Context.launchInHost(intent: Intent) {
    if (findActivityContext() == null) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    startActivity(intent)
}

/** Reduces any display name to one safe file name, keeping its extension and Unicode letters. */
internal fun sanitizeFileName(raw: String?, fallback: String): String {
    val candidate = raw.orEmpty()
        .substringAfterLast('/')
        .substringAfterLast('\\')
        .replace("\u0000", "")
        .filter { it != '\n' && it != '\r' && it.code >= 0x20 && it.code != 0x7F && it != ':' }
        .trim()
    val cleaned = candidate.trim('.', ' ')
    if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") return fallback
    val limited = cleaned.take(120).trimEnd('.', ' ')
    return limited.ifEmpty { fallback }
}

internal fun isSingleFileName(name: String): Boolean {
    if (name.isEmpty() || name.length > 255) return false
    if (name == "." || name == ".." || name.startsWith(".")) return false
    for (c in name) {
        if (c == '/' || c == '\\' || c == ':' || c == '\u0000' || c.code < 0x20 || c.code == 0x7F) return false
    }
    return true
}

internal fun mimeForFileName(name: String): String = mimeForName(name, ::androidMimeType)

private fun shareRoot(context: Context): File = File(context.applicationContext.cacheDir, SHARE_DIR)

private fun cameraRoot(context: Context): File = File(context.applicationContext.cacheDir, CAMERA_DIR)

/** Creates a fresh private `cacheDir/share/<uuid>` folder, sweeping old completed share copies first. */
internal fun freshShareDir(context: Context): File {
    val root = shareRoot(context)
    if (!root.exists() && !root.mkdirs()) throw IOException(context.getString(R.string.foundation_failure_generic))
    val now = System.currentTimeMillis()
    root.listFiles()?.forEach { entry ->
        if (now - entry.lastModified() > SHARE_STALE_MS) {
            // Old share copies are only ever read by a chooser that already copied them; stale ones are safe to remove.
            entry.deleteRecursively()
        }
    }
    val dir = File(root, UUID.randomUUID().toString())
    if (!dir.mkdirs()) throw IOException(context.getString(R.string.foundation_failure_generic))
    return dir
}

private fun canonicalRoots(context: Context): List<File> = listOf(shareRoot(context), cameraRoot(context)).map { root ->
    try {
        root.canonicalFile
    } catch (_: IOException) {
        root.absoluteFile
    }
}

internal fun isProviderFile(context: Context, file: File): Boolean {
    val canonical = try {
        file.canonicalFile
    } catch (_: IOException) {
        return false
    }
    if (!canonical.isFile) return false
    return canonicalRoots(context).any { root ->
        canonical.path.startsWith(root.path + File.separator)
    }
}

/** Copies a vault or export file into the private share folder; files already there are returned unchanged. */
internal suspend fun shareableCopy(context: Context, file: File, name: String? = null): File {
    if (isProviderFile(context, file)) return file
    return withContext(Dispatchers.IO) {
        val targetName = sanitizeFileName(name ?: file.name, context.getString(R.string.foundation_page))
        val dir = freshShareDir(context)
        val target = File(dir, targetName)
        try {
            file.inputStream().use { input ->
                target.outputStream().use { output -> input.copyTo(output) }
            }
        } catch (error: CancellationException) {
            target.delete()
            throw error
        } catch (error: Throwable) {
            target.delete()
            throw IOException(context.getString(R.string.foundation_preview_failed), error)
        }
        target
    }
}

internal fun fileProviderUri(context: Context, file: File): Uri =
    FileProvider.getUriForFile(context, "${context.applicationContext.packageName}.files", file)

/** Relative identity of a private export inside the share folder, safe to keep through Activity recreation. */
internal fun exportFileIdentifier(context: Context, file: File): String? {
    val root = try { shareRoot(context).canonicalFile } catch (_: IOException) { shareRoot(context).absoluteFile }
    val source = try { file.canonicalFile } catch (_: IOException) { file.absoluteFile }
    if (!source.isFile || !source.path.startsWith(root.path + File.separator)) return null
    return source.relativeTo(root).invariantSeparatorsPath
}

/** Resolves an identifier written by [exportFileIdentifier] back to the file, or null when it is gone. */
internal fun resolveExportFile(context: Context, identifier: String): File? {
    if (identifier.isEmpty() || identifier.startsWith("/") || identifier.split('/').any { it == ".." || it.isEmpty() }) return null
    val root = try { shareRoot(context).canonicalFile } catch (_: IOException) { shareRoot(context).absoluteFile }
    val candidate = try { File(shareRoot(context), identifier).canonicalFile } catch (_: IOException) { return null }
    if (!candidate.isFile || !candidate.path.startsWith(root.path + File.separator)) return null
    return candidate
}

internal fun clipForUri(name: String, mimeType: String, uri: Uri): ClipData =
    ClipData(ClipDescription(name, arrayOf(mimeType)), ClipData.Item(uri))

class BasaFileProvider : FileProvider()

object FileExchange {
    suspend fun importAttachment(workspace: Workspace, resolver: ContentResolver, uri: Uri): JSONObject {
        val context = workspace.application
        if (!uri.scheme.equals("content", true)) {
            throw IOException(context.getString(R.string.foundation_preview_failed))
        }
        return withContext(Dispatchers.IO) {
            val display = try {
                var value: String? = null
                resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                    if (cursor.moveToFirst() && !cursor.isNull(0)) value = cursor.getString(0)
                }
                value
            } catch (error: CancellationException) {
                throw error
            } catch (_: Throwable) {
                null
            }
            val fallback = uri.lastPathSegment?.substringAfterLast('/').orEmpty()
            val name = sanitizeFileName(display ?: fallback, context.getString(R.string.foundation_page))
            val bytes = try {
                resolver.openInputStream(uri)?.use { it.readBytes() }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                throw IOException(context.getString(R.string.foundation_preview_failed), error)
            }
            if (bytes == null) throw IOException(context.getString(R.string.foundation_preview_failed))
            workspace.storeAttachment(name, bytes)
        }
    }

    /**
     * Exports a page into a fresh private folder outside the vault: a single `.md`, or a ZIP of the returned folder
     * (page Markdown plus its attachments) preserving relative names and never following symlinks. The caller runs
     * this inside its own single page action, so there is no second flush here.
     */
    suspend fun exportMarkdown(workspace: Workspace, pageId: String): File {
        return withContext(Dispatchers.IO) {
            val context = workspace.application
            val destination = freshShareDir(context)
            val exported = File(workspace.perform { vault -> vault.exportMarkdown(pageId, destination.path) })
            val canonicalDestination = try {
                destination.canonicalFile
            } catch (_: IOException) {
                destination.absoluteFile
            }
            val canonicalExport = try {
                exported.canonicalFile
            } catch (_: IOException) {
                exported.absoluteFile
            }
            if (!canonicalExport.path.startsWith(canonicalDestination.path + File.separator)) {
                throw IOException(context.getString(R.string.foundation_failure_internal))
            }
            if (canonicalExport.isDirectory) {
                val baseName = sanitizeFileName(canonicalExport.name, context.getString(R.string.foundation_page))
                val zip = File(destination, "$baseName.zip")
                zipDirectory(canonicalExport, zip)
                canonicalExport.deleteRecursively()
                zip
            } else {
                canonicalExport
            }
        }
    }

    private fun zipDirectory(source: File, zip: File) {
        ZipOutputStream(BufferedOutputStream(FileOutputStream(zip))).use { output ->
            fun add(directory: File, prefix: String) {
                val children = directory.listFiles()?.sortedBy { it.name } ?: return
                for (child in children) {
                    if (Files.isSymbolicLink(child.toPath())) continue
                    val entry = if (prefix.isEmpty()) child.name else "$prefix/${child.name}"
                    if (child.isDirectory) {
                        add(child, entry)
                    } else if (child.isFile) {
                        output.putNextEntry(ZipEntry(entry.replace(File.separatorChar, '/')))
                        child.inputStream().use { input -> input.copyTo(output) }
                        output.closeEntry()
                    }
                }
            }
            add(source, "")
        }
    }

    suspend fun saveCopy(context: Context, file: File, destination: Uri) {
        withContext(Dispatchers.IO) {
            val output = try {
                context.contentResolver.openOutputStream(destination, "w")
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                throw IOException(context.getString(R.string.foundation_failure_generic), error)
            } ?: throw IOException(context.getString(R.string.foundation_failure_generic))
            try {
                output.use { stream -> file.inputStream().use { input -> input.copyTo(stream) } }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                if (error is IOException) throw error
                throw IOException(context.getString(R.string.foundation_failure_generic), error)
            }
        }
    }

    suspend fun shareFile(context: Context, file: File, mimeType: String? = null) {
        val shared = shareableCopy(context, file)
        val mime = mimeType?.takeIf { it.isNotBlank() } ?: mimeForFileName(shared.name)
        withContext(Dispatchers.Main.immediate) {
            val uri = fileProviderUri(context, shared)
            val send = Intent(Intent.ACTION_SEND).apply {
                type = mime
                putExtra(Intent.EXTRA_STREAM, uri)
                clipData = clipForUri(shared.name, mime, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            val chooser = Intent.createChooser(send, null).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            try {
                context.launchInHost(chooser)
            } catch (error: ActivityNotFoundException) {
                throw IOException(context.getString(R.string.foundation_failure_unavailable), error)
            }
        }
    }

    suspend fun shareText(context: Context, text: String) {
        val bytes = text.toByteArray(Charsets.UTF_8)
        if (bytes.size > SHARE_TEXT_LIMIT_BYTES) {
            val file = withContext(Dispatchers.IO) {
                val name = sanitizeFileName(context.getString(R.string.foundation_page), "page") + ".txt"
                val target = File(freshShareDir(context), name)
                try {
                    target.writeBytes(bytes)
                } catch (error: CancellationException) {
                    target.delete()
                    throw error
                } catch (error: Throwable) {
                    target.delete()
                    throw IOException(context.getString(R.string.foundation_preview_failed), error)
                }
                target
            }
            shareFile(context, file, "text/plain")
            return
        }
        withContext(Dispatchers.Main.immediate) {
            val label = context.getString(R.string.foundation_page)
            val send = Intent(Intent.ACTION_SEND).apply {
                type = "text/plain"
                putExtra(Intent.EXTRA_TEXT, text)
                clipData = ClipData.newPlainText(label, text)
            }
            val chooser = Intent.createChooser(send, null)
            try {
                context.launchInHost(chooser)
            } catch (error: ActivityNotFoundException) {
                throw IOException(context.getString(R.string.foundation_failure_unavailable), error)
            }
        }
    }

    suspend fun openExternalFile(context: Context, file: File, mimeType: String) {
        val shared = shareableCopy(context, file)
        val mime = mimeType.takeIf { it.isNotBlank() } ?: mimeForFileName(shared.name)
        withContext(Dispatchers.Main.immediate) {
            val uri = fileProviderUri(context, shared)
            val view = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                clipData = clipForUri(shared.name, mime, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            try {
                context.launchInHost(view)
            } catch (error: ActivityNotFoundException) {
                throw IOException(context.getString(R.string.foundation_preview_failed), error)
            }
        }
    }

    fun openLink(context: Context, href: String): Boolean {
        if (href.isEmpty() || href.length > 16_384) return false
        if (href.any { it.code < 0x20 || it.code == 0x7F }) return false
        val uri = try {
            Uri.parse(href)
        } catch (_: Exception) {
            return false
        }
        val scheme = uri.scheme?.lowercase() ?: return false
        val allowed = when (scheme) {
            "http", "https" -> !uri.host.isNullOrBlank()
            "mailto" -> {
                val recipient = uri.schemeSpecificPart?.substringBefore('?')?.trim().orEmpty()
                recipient.isNotEmpty()
            }
            else -> false
        }
        if (!allowed) return false
        val intent = Intent(Intent.ACTION_VIEW, uri)
        return try {
            context.launchInHost(intent)
            true
        } catch (_: ActivityNotFoundException) {
            false
        } catch (_: SecurityException) {
            false
        } catch (_: IllegalArgumentException) {
            false
        }
    }
}
