package dev.basa.android.editor

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.MediaStore
import android.provider.OpenableColumns
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import dev.basa.android.R
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject

private sealed interface PickOutcome {
    data object Cancelled : PickOutcome
    data class Camera(val file: File) : PickOutcome
    data class Uris(val uris: List<Uri>) : PickOutcome
}

private data class StagedPick(val file: File, val name: String, val mimeType: String)

/**
 * The editor's own file picker. Web file inputs are caught by the document-start shim and arrive here instead of
 * through `onShowFileChooser`, so the chooser result always belongs to the main frame. Chosen files are copied into
 * a private staging folder under the cache and handed back as one-shot URLs on the files origin; no content URI or
 * vault path ever reaches script.
 */
internal class EditorPicker(
    private val contextProvider: () -> Context?,
    private val notice: (String) -> Unit,
    private val message: (Throwable) -> String,
    private val registerPick: (file: File, name: String, mimeType: String) -> String?,
    private val beginImport: (Int) -> String,
    private val endImport: (String) -> Unit,
) {
    private var activityLauncher: ((Intent) -> Unit)? = null
    private var permissionLauncher: ((String) -> Unit)? = null
    private var pending: CompletableDeferred<PickOutcome>? = null
    private var permissionPending: CompletableDeferred<Boolean>? = null
    private var cameraFile: File? = null
    private var cameraUri: Uri? = null
    private var pendingMultiple = false
    private var awaitingResult = false
    private var permissionRequested = false
    private var generation = 0L
    private var active = false
    private var closed = false

    fun attach(launch: (Intent) -> Unit, requestPermission: (String) -> Unit) {
        activityLauncher = launch
        permissionLauncher = requestPermission
    }

    fun detach() {
        activityLauncher = null
        permissionLauncher = null
    }

    fun onActivityResult(resultCode: Int, data: Intent?) {
        if (awaitingResult) awaitingResult = false else if (pending == null) return
        val deferred = pending ?: return
        val hadCamera = cameraUri != null
        val chosenCamera = cameraFile
        val outcome = when {
            resultCode != Activity.RESULT_OK -> {
                chosenCamera?.delete()
                PickOutcome.Cancelled
            }
            hadCamera -> {
                if (chosenCamera != null && chosenCamera.isFile && chosenCamera.length() > 0L) {
                    PickOutcome.Camera(chosenCamera)
                } else {
                    chosenCamera?.delete()
                    PickOutcome.Cancelled
                }
            }
            else -> {
                val uris = ArrayList<Uri>()
                val clip = data?.clipData
                if (clip != null) {
                    for (index in 0 until clip.itemCount) {
                        clip.getItemAt(index).uri?.let { uris.add(it) }
                    }
                }
                data?.data?.let { uri -> if (uri !in uris) uris.add(0, uri) }
                PickOutcome.Uris(if (pendingMultiple) uris else uris.take(1))
            }
        }
        revokeCameraGrant()
        cameraFile = null
        cameraUri = null
        pendingMultiple = false
        if (deferred.isActive) deferred.complete(outcome)
    }

    fun onPermissionResult(granted: Boolean) {
        if (!permissionRequested) return
        permissionRequested = false
        val deferred = permissionPending
        permissionPending = null
        if (deferred?.isActive == true) deferred.complete(granted)
    }

    suspend fun pick(accept: String, multiple: Boolean, capture: Boolean, viewGen: Int): JSONArray = withContext(Dispatchers.Main.immediate) {
        if (closed) return@withContext JSONArray()
        if (active || awaitingResult || permissionRequested) return@withContext JSONArray()
        val context = contextProvider() ?: return@withContext JSONArray()
        val launcher = activityLauncher ?: return@withContext JSONArray()
        active = true
        generation += 1L
        val myGeneration = generation
        val deferred = CompletableDeferred<PickOutcome>()
        pending = deferred
        pendingMultiple = multiple
        var launchedCamera = false
        if (capture && acceptsImages(accept)) {
            val allowed = hasCameraPermission(context) || requestCameraPermission()
            if (generation != myGeneration) {
                if (pending === deferred) pending = null
                return@withContext JSONArray()
            }
            if (allowed) launchedCamera = launchCamera(context, launcher)
        }
        if (!launchedCamera) {
            val launched = launchDocuments(context, accept, multiple, launcher)
            if (!launched) {
                if (pending === deferred) pending = null
                if (generation == myGeneration) active = false
                return@withContext JSONArray()
            }
        }
        val outcome = try {
            deferred.await()
        } finally {
            if (pending === deferred) pending = null
            if (generation == myGeneration) active = false
        }
        if (generation != myGeneration) return@withContext JSONArray()
        if (outcome is PickOutcome.Cancelled) return@withContext JSONArray()
        val importId = beginImport(viewGen)
        val entries = try {
            withContext(Dispatchers.IO) { stage(context, outcome) }
        } catch (error: Throwable) {
            endImport(importId)
            throw error
        }
        if (entries.length() == 0) {
            endImport(importId)
            return@withContext entries
        }
        for (index in 0 until entries.length()) {
            entries.optJSONObject(index)?.put("importId", importId)
        }
        entries
    }

    fun cancel() {
        generation += 1L
        pending?.let { if (it.isActive) it.complete(PickOutcome.Cancelled) }
        pending = null
        pendingMultiple = false
        permissionPending?.let { if (it.isActive) it.complete(false) }
        permissionPending = null
        revokeCameraGrant()
        cameraFile?.delete()
        cameraFile = null
        cameraUri = null
        active = false
    }

    fun close() {
        closed = true
        cancel()
    }

    private fun revokeCameraGrant() {
        val uri = cameraUri ?: return
        val context = contextProvider() ?: return
        try {
            context.revokeUriPermission(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: Exception) {
            // The grant was only for the camera activity and expires with its result either way.
        }
    }

    private suspend fun requestCameraPermission(): Boolean {
        val launcher = permissionLauncher ?: return false
        val deferred = CompletableDeferred<Boolean>()
        permissionPending = deferred
        try {
            permissionRequested = true
            launcher(Manifest.permission.CAMERA)
        } catch (_: Exception) {
            permissionRequested = false
            if (permissionPending === deferred) permissionPending = null
            return false
        }
        return try {
            withTimeoutOrNull(120_000L) { deferred.await() } ?: false
        } finally {
            if (permissionPending === deferred) permissionPending = null
        }
    }

    private fun hasCameraPermission(context: Context): Boolean =
        ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    @SuppressLint("QueryPermissionsNeeded")
    private fun launchCamera(context: Context, launcher: (Intent) -> Unit): Boolean {
        val dir = File(context.applicationContext.cacheDir, "camera")
        if (!dir.exists() && !dir.mkdirs()) return false
        val file = File(dir, "${UUID.randomUUID()}.jpg")
        val uri = try {
            FileProvider.getUriForFile(context, "${context.applicationContext.packageName}.files", file)
        } catch (_: Exception) {
            return false
        }
        val intent = Intent(MediaStore.ACTION_IMAGE_CAPTURE).apply {
            putExtra(MediaStore.EXTRA_OUTPUT, uri)
            addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            clipData = ClipData.newRawUri("", uri)
        }
        return try {
            cameraFile = file
            cameraUri = uri
            awaitingResult = true
            launcher(intent)
            true
        } catch (_: ActivityNotFoundException) {
            awaitingResult = false
            file.delete()
            cameraFile = null
            cameraUri = null
            false
        } catch (_: SecurityException) {
            awaitingResult = false
            file.delete()
            cameraFile = null
            cameraUri = null
            false
        }
    }

    private fun launchDocuments(context: Context, accept: String, multiple: Boolean, launcher: (Intent) -> Unit): Boolean {
        val mimes = mimeTypesFor(accept)
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            if (multiple) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
            when (mimes.size) {
                0 -> type = "*/*"
                1 -> type = mimes[0]
                else -> {
                    type = "*/*"
                    putExtra(Intent.EXTRA_MIME_TYPES, mimes.toTypedArray())
                }
            }
        }
        return try {
            awaitingResult = true
            launcher(intent)
            true
        } catch (_: ActivityNotFoundException) {
            awaitingResult = false
            notice(context.getString(R.string.foundation_picker_unavailable))
            pending?.let { if (it.isActive) it.complete(PickOutcome.Cancelled) }
            false
        } catch (_: SecurityException) {
            awaitingResult = false
            notice(context.getString(R.string.foundation_picker_unavailable))
            pending?.let { if (it.isActive) it.complete(PickOutcome.Cancelled) }
            false
        }
    }

    private fun stage(context: Context, outcome: PickOutcome): JSONArray {
        val entries = JSONArray()
        when (outcome) {
            PickOutcome.Cancelled -> Unit
            is PickOutcome.Camera -> {
                val name = "IMG_${System.currentTimeMillis()}.jpg"
                val mime = "image/jpeg"
                val url = registerPick(outcome.file, name, mime)
                if (url != null) {
                    entries.put(JSONObject().put("url", url).put("name", name).put("type", mime))
                } else {
                    outcome.file.delete()
                }
            }
            is PickOutcome.Uris -> {
                for (uri in outcome.uris) {
                    if (!uri.scheme.equals("content", true)) continue
                    try {
                        val staged = stageUri(context, uri) ?: continue
                        val url = registerPick(staged.file, staged.name, staged.mimeType)
                        if (url != null) {
                            entries.put(
                                JSONObject()
                                    .put("url", url)
                                    .put("name", staged.name)
                                    .put("type", staged.mimeType),
                            )
                        } else {
                            staged.file.delete()
                        }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        notice(message(error))
                    }
                }
            }
        }
        return entries
    }

    private fun stageUri(context: Context, uri: Uri): StagedPick? {
        val resolver = context.contentResolver
        val display = try {
            var value: String? = null
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst() && !cursor.isNull(0)) value = cursor.getString(0)
            }
            value
        } catch (_: Throwable) {
            null
        }
        val fallback = uri.lastPathSegment?.substringAfterLast('/').orEmpty()
        val name = sanitizeFileName(display ?: fallback, context.getString(R.string.foundation_page))
        val knownSize = try {
            var size: Long? = null
            resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst() && !cursor.isNull(0)) size = cursor.getLong(0)
            }
            size
        } catch (_: Throwable) {
            null
        }
        if (knownSize != null && knownSize > MAX_ATTACHMENT_BYTES) {
            notice(context.getString(R.string.foundation_failure_invalid_argument, name))
            return null
        }
        val dir = File(context.applicationContext.cacheDir, "pick/${UUID.randomUUID()}")
        if (!dir.exists() && !dir.mkdirs()) throw IOException(context.getString(R.string.foundation_preview_failed))
        val target = File(dir, name)
        try {
            val input = resolver.openInputStream(uri) ?: throw IOException(context.getString(R.string.foundation_preview_failed))
            input.use { stream ->
                FileOutputStream(target).use { output ->
                    val buffer = ByteArray(16 * 1024)
                    var total = 0L
                    while (true) {
                        val read = stream.read(buffer)
                        if (read < 0) break
                        total += read
                        if (total > MAX_ATTACHMENT_BYTES) {
                            throw IOException(context.getString(R.string.foundation_failure_invalid_argument, name))
                        }
                        output.write(buffer, 0, read)
                    }
                }
            }
        } catch (error: Throwable) {
            target.delete()
            dir.deleteRecursively()
            throw error
        }
        val mime = try {
            resolver.getType(uri)
        } catch (_: Throwable) {
            null
        }?.takeIf { it.isNotBlank() } ?: mimeForFileName(name)
        return StagedPick(target, name, mime)
    }

    private fun mimeTypesFor(accept: String): List<String> {
        val tokens = accept.split(',').map { it.trim().lowercase() }.filter { it.isNotEmpty() }
        if (tokens.isEmpty()) return emptyList()
        if (tokens.any { it == "*/*" || it == "*" }) return emptyList()
        val out = LinkedHashSet<String>()
        for (token in tokens) {
            when {
                token.contains('/') -> out.add(token)
                token.startsWith('.') -> androidMimeType(token.substring(1))?.let { out.add(it) }
                else -> androidMimeType(token)?.let { out.add(it) }
            }
        }
        return out.toList()
    }

    private fun acceptsImages(accept: String): Boolean {
        val tokens = accept.split(',').map { it.trim().lowercase() }.filter { it.isNotEmpty() }
        if (tokens.isEmpty()) return true
        return tokens.any { token ->
            token == "*/*" || token == "*" || token == "image/*" || token.startsWith("image/") ||
                IMAGE_EXTENSIONS.any { extension -> token == ".$extension" }
        }
    }

    private companion object {
        val IMAGE_EXTENSIONS = setOf("jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif")
    }
}
