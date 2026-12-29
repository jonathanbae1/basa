package dev.basa.android.editor

import dev.basa.android.R
import dev.basa.android.app.Workspace
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import org.json.JSONTokener

private val attachmentDownloads = ConcurrentHashMap<String, CompletableDeferred<Unit>>()

/**
 * Downloads one absent vault attachment under the sync policy, sharing a single in-flight request per workspace and
 * path so the editor and other native callers never start duplicate transfers.
 */
internal suspend fun Workspace.downloadAttachment(path: String, allowMetered: Boolean) {
    val key = "$workspaceId\u0000$path"
    val created = CompletableDeferred<Unit>()
    val existing = attachmentDownloads.putIfAbsent(key, created)
    if (existing != null) {
        existing.await()
        return
    }
    try {
        sync.download(path, allowMetered)
        created.complete(Unit)
    } catch (error: Throwable) {
        created.completeExceptionally(error)
        throw error
    } finally {
        attachmentDownloads.remove(key, created)
    }
}

private fun Workspace.attachmentFailure(): String =
    application.getString(R.string.foundation_preview_failed)

/**
 * Resolves a vault-relative attachment to its local file. Lists and thumbnails pass `download = false` and only look
 * at what is already on disk; an explicit open passes `download = true` so an absent file may be fetched under the
 * on-demand sync policy (and revalidated after the download). Forbidden or malformed paths never download.
 */
suspend fun Workspace.attachment(path: String, download: Boolean = false, allowMetered: Boolean = false): File {
    return withContext(Dispatchers.IO) {
        val marker = VaultPaths.tempMarker()
        fun lookup(target: String): Confined {
            val segments = plainSegments(target) ?: return Confined.Forbidden(null)
            if (vaultInternal(target, marker)) return Confined.Forbidden(target)
            return confine(root, segments, marker)
        }
        when (val first = lookup(path)) {
            is Confined.Found -> first.file
            is Confined.Forbidden -> throw FileNotFoundException(attachmentFailure())
            is Confined.Missing -> {
                if (!download) throw FileNotFoundException(attachmentFailure())
                try {
                    downloadAttachment(path, allowMetered)
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                    throw FileNotFoundException(attachmentFailure())
                }
                when (val after = lookup(path)) {
                    is Confined.Found -> after.file
                    is Confined.Missing, is Confined.Forbidden -> throw FileNotFoundException(attachmentFailure())
                }
            }
        }
    }
}

/** Stores bytes as a vault attachment through the core and returns the parsed file metadata object. */
suspend fun Workspace.storeAttachment(name: String, bytes: ByteArray): JSONObject {
    val raw = perform { vault -> vault.storeFile(name, bytes) }
    val parsed = try {
        JSONTokener(raw).nextValue() as? JSONObject
    } catch (_: Exception) {
        null
    }
    return parsed ?: throw IOException(attachmentFailure())
}
